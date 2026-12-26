--- Values that know what they were computed from. While a signal computes its
--- value, it records each signal that it reads. After an input changes, nothing
--- happens at first. When something asks for a signal, it computes again only if one
--- that it read has another value.

--- How the signals of one kind get their values.
--- @class nvelope.check.Rule
--- @field compute fun(key: string, signal: nvelope.check.Signal): unknown
--- @field same? fun(old: unknown, new: unknown): boolean whether readers can keep what they made from the old value. Signals with this may not read each other in a circle
--- @field is_input? boolean whether the value comes from outside the signals
--- @field stamp? fun(key: string): unknown for an input, something cheap that changes when the value may have changed

--- @class nvelope.check.Signal
--- @field rule nvelope.check.Rule
--- @field key string
--- @field value? unknown
--- @field changed integer the revision that gave the signal its value
--- @field checked integer the last revision in which the value was known to be right
--- @field running boolean
--- @field reads nvelope.check.Signal[]
--- @field versions table<nvelope.check.Signal, integer> `changed` of each signal in `reads` when this one read it
--- @field stamp? unknown

--- @class nvelope.check.Signals
--- @field rules table<string, nvelope.check.Rule>
--- @field signals table<string, table<string, nvelope.check.Signal>> by kind, then by key
--- @field inputs nvelope.check.Signal[]
--- @field revision integer
--- @field reader? nvelope.check.Signal the signal that gets what is read now
--- @field computed integer how many values it computed
local Signals = {}
Signals.__index = Signals

--- @param rules table<string, nvelope.check.Rule>
--- @return nvelope.check.Signals
function Signals.new(rules)
  local signals = {} --- @type table<string, table<string, nvelope.check.Signal>>
  for kind in pairs(rules) do
    signals[kind] = {}
  end
  return setmetatable({
    rules = rules,
    signals = signals,
    inputs = {},
    revision = 1,
    computed = 0,
  }, Signals)
end

--- @param kind string
--- @param key string
--- @return nvelope.check.Signal
function Signals:signal(kind, key)
  local signals, rule = assert(self.signals[kind]), assert(self.rules[kind])
  local known = signals[key]
  if known then return known end
  --- @type nvelope.check.Signal
  local signal = {
    rule = rule,
    key = key,
    changed = 0,
    checked = 0,
    running = false,
    reads = {},
    versions = {},
  }
  signals[key] = signal
  if rule.is_input then self.inputs[#self.inputs + 1] = signal end
  return signal
end

--- The value of a signal, which the signal that computes now then depends on. A signal
--- that is asked for its value while it computes gives what it has so far.
--- @param kind string
--- @param key string
--- @return unknown
function Signals:get(kind, key)
  local signal = self:signal(kind, key)
  if signal.checked ~= self.revision and not signal.running then self:update(signal) end
  local reader = self.reader
  if reader and reader ~= signal and not reader.versions[signal] then
    reader.versions[signal] = signal.changed
    reader.reads[#reader.reads + 1] = signal
  end
  return signal.value
end

--- Runs `fn`, and counts what it reads as read by `signal`. This is for a part of
--- a value that is computed after the rest, when something first needs it.
--- @generic T
--- @param signal nvelope.check.Signal
--- @param fn fun(): T
--- @return T
function Signals:within(signal, fn)
  local reader = self.reader
  self.reader = signal
  local result = fn()
  self.reader = reader
  return result
end

--- @param signal nvelope.check.Signal
function Signals:update(signal)
  if signal.changed > 0 and self:is_right(signal) then return end
  local rule, old, had_value = signal.rule, signal.value, signal.changed > 0
  local changed = signal.changed
  signal.running, signal.changed, signal.checked = true, self.revision, self.revision
  signal.reads, signal.versions = {}, {}
  if rule.is_input and rule.stamp then signal.stamp = rule.stamp(signal.key) end
  self.computed = self.computed + 1
  signal.value = self:within(signal, function() return rule.compute(signal.key, signal) end)
  signal.running = false
  if had_value and rule.same and rule.same(old, signal.value) then
    signal.value, signal.changed = old, changed
  end
end

--- Whether every signal that `first` read still has the value that it read. Signals can
--- read each other in a circle, so nothing counts as right before the walk ends.
--- @param first nvelope.check.Signal
--- @return boolean
function Signals:is_right(first)
  local seen = {} --- @type table<nvelope.check.Signal, true>
  --- @param signal nvelope.check.Signal
  --- @return boolean
  local function walk(signal)
    if signal.checked == self.revision or signal.running or seen[signal] then return true end
    seen[signal] = true
    for _, read in ipairs(signal.reads) do
      local is_plain = not read.rule.is_input and not read.rule.same
      if not is_plain and read.checked ~= self.revision then self:update(read) end
      if read.changed ~= signal.versions[read] or is_plain and not walk(read) then return false end
    end
    return true
  end
  if first.rule.is_input then return true end
  if not walk(first) then return false end
  for signal in pairs(seen) do
    signal.checked = self.revision
  end
  return true
end

--- Reads the inputs again. The other signals find out what that means for them
--- when something asks for them.
--- @return boolean changed whether an input has another value
function Signals:refresh()
  self.reader = nil
  self.revision = self.revision + 1
  local changed = false
  for _, signal in ipairs(self.inputs) do
    local rule = signal.rule
    local stamp = rule.stamp and rule.stamp(signal.key)
    if not rule.stamp or stamp ~= signal.stamp then
      local value = rule.compute(signal.key, signal)
      local same = rule.same or rawequal
      if not same(signal.value, value) then
        signal.value, signal.changed, changed = value, self.revision, true
      end
      signal.stamp = stamp
    end
    signal.checked = self.revision
  end
  return changed
end

return Signals
