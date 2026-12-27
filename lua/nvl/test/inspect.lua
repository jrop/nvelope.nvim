--- Writes a value as text for a failure. The text is the one that `vim.inspect` gives, so a
--- failure reads the same in every host.

local ESCAPES = {
  ['\a'] = '\\a',
  ['\b'] = '\\b',
  ['\f'] = '\\f',
  ['\n'] = '\\n',
  ['\r'] = '\\r',
  ['\t'] = '\\t',
  ['\v'] = '\\v',
}

local KEYWORDS = {} --- @type table<string, true>
for word in ('and break do else elseif end false for function goto if in local nil not or repeat return then true until while'):gmatch '%a+' do
  KEYWORDS[word] = true
end

--- @param text string
--- @return string
local function quote(text)
  -- A digit after a short escape such as `\1` would become part of it.
  local escaped = text
    :gsub('\\', '\\\\')
    :gsub(
      '(%c)(%f[%d])',
      function(char) return ESCAPES[char] or ('\\%03d'):format(assert(char:byte())) end
    )
  escaped = escaped:gsub(
    '%c',
    function(char) return ESCAPES[char] or '\\' .. assert(char:byte()) end
  )
  if escaped:find('"', 1, true) and not escaped:find("'", 1, true) then
    return "'" .. escaped .. "'"
  end
  return '"' .. escaped:gsub('"', '\\"') .. '"'
end

--- The place of each type in the order of a table's keys.
--- @type table<string, integer>
local ORDER =
  { number = 1, boolean = 2, string = 3, table = 4, ['function'] = 5, userdata = 6, thread = 7 }

--- @param a unknown
--- @param b unknown
--- @return boolean
local function is_before(a, b)
  if type(a) == 'number' and type(b) == 'number' then return a < b end
  if type(a) == 'string' and type(b) == 'string' then return a < b end
  return (ORDER[type(a)] or 8) < (ORDER[type(b)] or 8)
end

--- @class nvl.test.inspect.Writer
--- @field out string[]
--- @field level integer
--- @field seen table<table<unknown, unknown>, integer>  how often each table occurs
--- @field ids table<unknown, integer>  the number of each value that has one
--- @field last table<string, integer>  the last number that a type gave
local Writer = {}
Writer.__index = Writer

--- @param text string
function Writer:put(text) self.out[#self.out + 1] = text end

function Writer:line() self:put('\n' .. ('  '):rep(self.level)) end

--- @param value table|function|thread|userdata
--- @return integer
function Writer:id(value)
  local known = self.ids[value]
  if known then return known end
  local kind = type(value)
  local id = (self.last[kind] or 0) + 1
  self.ids[value], self.last[kind] = id, id
  return id
end

--- @param value unknown
function Writer:count(value)
  if type(value) ~= 'table' then return end
  local fields = value --- @type table<unknown, unknown>
  self.seen[fields] = (self.seen[fields] or 0) + 1
  if self.seen[fields] > 1 then return end
  for key, field in pairs(fields) do
    self:count(key)
    self:count(field)
  end
  self:count(getmetatable(value))
end

--- @param key unknown
function Writer:key(key)
  if type(key) == 'string' and key:find '^[%a_][%w_]*$' and not KEYWORDS[key] then
    return self:put(key)
  end
  self:put '['
  self:value(key)
  self:put ']'
end

--- @param value table<unknown, unknown>
function Writer:table(value)
  if (self.seen[value] or 0) > 1 then self:put(('<%d>'):format(self:id(value))) end
  local meta = getmetatable(value)
  if next(value) == nil and type(meta) == 'table' and rawget(meta, '__tostring') then
    return self:put(tostring(value))
  end

  local length = 0
  while rawget(value, length + 1) ~= nil do
    length = length + 1
  end
  local keys = {} --- @type unknown[]
  for key in pairs(value) do
    local is_item = type(key) == 'number' and key % 1 == 0 and key >= 1 and key <= length
    if not is_item then keys[#keys + 1] = key end
  end
  table.sort(keys, is_before)

  self:put '{'
  self.level = self.level + 1
  for i = 1, length do
    self:put(i > 1 and ', ' or ' ')
    self:value(rawget(value, i))
  end
  for i, key in ipairs(keys) do
    if length + i > 1 then self:put ',' end
    self:line()
    self:key(key)
    self:put ' = '
    self:value(rawget(value, key))
  end
  if type(meta) == 'table' then
    if length + #keys > 0 then self:put ',' end
    self:line()
    self:put '<metatable> = '
    self:value(meta)
  end
  self.level = self.level - 1
  if #keys > 0 or type(meta) == 'table' then
    self:line()
  elseif length > 0 then
    self:put ' '
  end
  self:put '}'
end

--- @param value unknown
function Writer:value(value)
  local kind = type(value)
  if type(value) == 'string' then return self:put(quote(value)) end
  if type(value) == 'table' and not self.ids[value] then return self:table(value) end
  if type(value) == 'table' or type(value) == 'function' or type(value) == 'thread' then
    return self:put(('<%s %d>'):format(kind, self:id(value)))
  end
  -- A host gives its own userdata a name, such as `vim.NIL`. Any other one prints an address,
  -- which differs from run to run.
  if type(value) == 'userdata' and tostring(value):find '^userdata: ' then
    return self:put(('<userdata %d>'):format(self:id(value)))
  end
  self:put(tostring(value))
end

--- @param value unknown
--- @return string
return function(value)
  local writer = setmetatable({ out = {}, level = 0, seen = {}, ids = {}, last = {} }, Writer)
  writer:count(value)
  writer:value(value)
  return table.concat(writer.out)
end
