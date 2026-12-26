local Signals = require 'nvelope.check.pull-signal'
local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

--- A project in small: each file has a number, and uses other files, also in a
--- circle. An odd file reads the files that it uses.
--- @class spec.signal.Model
--- @field numbers table<string, integer>
--- @field uses table<string, string[]>

--- @param model spec.signal.Model
--- @return nvelope.check.Signals
local function signals_of(model)
  local signals --- @type nvelope.check.Signals
  signals = Signals.new {
    number = { is_input = true, compute = function(key) return model.numbers[key] end },
    is_odd = {
      same = rawequal,
      compute = function(key)
        return signals:get('number', key) --[[@as integer]] % 2 == 1
      end,
    },
    file = {
      compute = function(key, signal)
        local file = { is_odd = signals:get('is_odd', key) --[[@as boolean]] }
        signal.value = file
        for _, used in ipairs(file.is_odd and assert(model.uses[key]) or {}) do
          signals:get('file', used)
        end
        return file
      end,
    },
  }
  return signals
end

--- Whether each file is odd that `key` leads to.
--- @param signals nvelope.check.Signals
--- @param model spec.signal.Model
--- @param key string
--- @param found? table<string, boolean>
--- @return table<string, boolean>
local function reached(signals, model, key, found)
  found = found or {}
  if found[key] ~= nil then return found end
  local file = signals:get('file', key) --[[@as { is_odd: boolean }]]
  found[key] = file.is_odd
  for _, used in ipairs(file.is_odd and assert(model.uses[key]) or {}) do
    reached(signals, model, used, found)
  end
  return found
end

describe('pull signals', function()
  it('compute only what an edit changes', function()
    local model = { numbers = { a = 1, b = 1, c = 1 }, uses = { a = { 'b' }, b = {}, c = {} } }
    local signals = signals_of(model)
    reached(signals, model, 'a')
    reached(signals, model, 'c')

    --- @param key string
    --- @param number integer
    --- @return integer
    local function cost(key, number)
      model.numbers[key] = number
      signals:refresh()
      local before = signals.computed
      reached(signals, model, 'a')
      reached(signals, model, 'c')
      return signals.computed - before
    end
    assert.equal(cost('b', 1), 0)
    -- Another odd number: only `is_odd` of `b` computes, and it stays the same.
    assert.equal(cost('b', 3), 1)
    -- `is_odd` of `b`, `b`, and `a`, which uses it.
    assert.equal(cost('b', 2), 3)
  end)

  it('agree with new ones after each edit, also about files in a circle', function()
    math.randomseed(7)
    for _ = 1, 100 do
      local count = math.random(3, 14)
      local model = { numbers = {}, uses = {} } --- @type spec.signal.Model
      for i = 1, count do
        local uses = {} --- @type string[]
        for j = 1, math.random(0, 3) do
          uses[j] = tostring(math.random(count))
        end
        model.numbers[tostring(i)], model.uses[tostring(i)] = math.random(3), uses
      end
      local signals = signals_of(model)
      for _ = 1, 8 do
        model.numbers[tostring(math.random(count))] = math.random(3)
        signals:refresh()
        for _ = 1, 3 do
          local key = tostring(math.random(count))
          assert.deep_equal(reached(signals, model, key), reached(signals_of(model), model, key))
        end
      end
    end
  end)
end)
