--- Reads LuaCATS types, such as `string[]|{ x: number }`, into trees.
local M = {}

--- @class nvelope.types.Node
--- @field start integer where the type starts in its source
--- @field text string the type as written, on one line

--- @class nvelope.types.Name: nvelope.types.Node
--- @field kind 'name'
--- @field name string
--- @field args? nvelope.types.Type[] such as `string` and `T` in `table<string, T>`

--- A name in backticks: the class that a string argument names.
--- @class nvelope.types.Template: nvelope.types.Node
--- @field kind 'template'
--- @field name string

--- @class nvelope.types.Literal: nvelope.types.Node
--- @field kind 'literal'
--- @field value string|number|boolean

--- @class nvelope.types.Array: nvelope.types.Node
--- @field kind 'array'
--- @field item nvelope.types.Type

--- `T?`, `T...`, or `keyof T`.
--- @class nvelope.types.Wrapper: nvelope.types.Node
--- @field kind 'optional'|'variadic'|'keyof'
--- @field inner nvelope.types.Type

--- @class nvelope.types.Members: nvelope.types.Node
--- @field kind 'union'|'intersection'
--- @field members nvelope.types.Type[]

--- `T[K]`, the type of the field `K` of `T`.
--- @class nvelope.types.IndexedAccess: nvelope.types.Node
--- @field kind 'index'
--- @field object nvelope.types.Type
--- @field key nvelope.types.Type

--- @class nvelope.types.Tuple: nvelope.types.Node
--- @field kind 'tuple'
--- @field items nvelope.types.Type[]

--- @class nvelope.types.TableField
--- @field key? string|number|boolean the field's name or literal key; nil for an index field
--- @field key_type? nvelope.types.Type the type of an index field's keys, such as `string` in `[string]`
--- @field optional boolean
--- @field type nvelope.types.Type

--- @class nvelope.types.Table: nvelope.types.Node
--- @field kind 'table'
--- @field fields nvelope.types.TableField[]

--- `{ [K in keyof T]: V }`.
--- @class nvelope.types.Mapped: nvelope.types.Node
--- @field kind 'mapped'
--- @field name string
--- @field keys nvelope.types.Type
--- @field value nvelope.types.Type

--- @class nvelope.types.TypeParam
--- @field name string
--- @field bound? nvelope.types.Type such as `table` in `T: table`
--- @field variadic? true whether it stands for several types, as `R...` does

--- @class nvelope.types.Param
--- @field name string
--- @field optional boolean
--- @field type? nvelope.types.Type

--- @class nvelope.types.Return
--- @field name? string
--- @field type nvelope.types.Type

--- @class nvelope.types.Function: nvelope.types.Node
--- @field kind 'function'
--- @field async? boolean whether it may suspend the coroutine that calls it
--- @field type_params nvelope.types.TypeParam[]
--- @field params nvelope.types.Param[]
--- @field returns nvelope.types.Return[]

--- A text that is not a type.
--- @class nvelope.types.Invalid: nvelope.types.Node
--- @field kind 'invalid'
--- @field message string

--- @alias nvelope.types.Type nvelope.types.Name|nvelope.types.Template|nvelope.types.Literal|nvelope.types.Array|nvelope.types.Wrapper|nvelope.types.Members|nvelope.types.IndexedAccess|nvelope.types.Tuple|nvelope.types.Table|nvelope.types.Mapped|nvelope.types.Function|nvelope.types.Invalid

local NAME = '^[%a_][%w_]*'
local BRACKET =
  { ['('] = 1, ['['] = 1, ['{'] = 1, ['<'] = 1, [')'] = -1, [']'] = -1, ['}'] = -1, ['>'] = -1 }

--- @class nvelope.types.Reader
--- @field src string
--- @field pos integer
--- @field depth integer how many brackets are open
--- @field in_list boolean whether a comma separates the items of the innermost brackets
local Reader = {}
Reader.__index = Reader

--- @param src string
--- @param pos integer
--- @return nvelope.types.Reader
local function reader(src, pos)
  return setmetatable({ src = src, pos = pos, depth = 0, in_list = false }, Reader)
end

--- @param message string
--- @return never
function Reader:fail(message) error({ syntax = message }, 0) end

--- The next character that is not a space, or '' at the end of the type's
--- line. Inside brackets, a type goes on in the next comment line.
--- @return string
function Reader:peek()
  self.pos = self.src:match('^[ \t]*()', self.pos) --[[@as integer]]
  while self.depth > 0 do
    local next_line = self.src:match('^\r?\n[ \t]*%-%-%-[ \t]*()', self.pos)
    if not next_line then break end
    self.pos = next_line
  end
  return self.src:match('^[^\r\n]', self.pos) or ''
end

--- The text that matches `pattern` right here, which it moves past.
--- @param pattern string
--- @return string?
function Reader:take(pattern)
  local text = self.src:match(pattern, self.pos)
  if text then self.pos = self.pos + #text end
  return text
end

--- @param char string
--- @return boolean
function Reader:accept(char)
  if self:peek() ~= char then return false end
  self.pos = self.pos + 1
  self.depth = self.depth + (BRACKET[char] or 0)
  return true
end

--- @param char string
--- @param message? string
function Reader:expect(char, message)
  if not self:accept(char) then self:fail(message or ("expected '%s'"):format(char)) end
end

--- What `read` returns, for brackets whose commas separate items or not.
--- @generic T
--- @param in_list boolean
--- @param read fun(self: nvelope.types.Reader): T
--- @return T
function Reader:within(in_list, read)
  local outer = self.in_list
  self.in_list = in_list
  local result = read(self)
  self.in_list = outer
  return result
end

--- The items up to `close`, separated by commas.
--- @generic T
--- @param close string
--- @param item fun(self: nvelope.types.Reader): T
--- @return T[]
function Reader:list(close, item)
  local items = {}
  while not self:accept(close) do
    items[#items + 1] = self:within(true, item)
    if not self:accept ',' and self:peek() ~= close then
      self:fail(("expected ',' or '%s'"):format(close))
    end
  end
  return items
end

--- @param start integer
--- @param node table
--- @return nvelope.types.Type
function Reader:node(start, node)
  node.start = start
  node.text = self.src:sub(start, self.pos - 1):gsub('%s*\n[ \t]*%-*[ \t]*', ' ')
  return node
end

--- @return string? such as `my.Class` or `ffi.cdata*`
function Reader:dotted_name()
  local name = self:take(NAME)
  if not name then return nil end
  while self.src:match('^%.[%a_]', self.pos) do
    name = name .. assert(self:take '^%.[%w_]+')
  end
  return name .. (self:take '^%*' or '')
end

--- @return nvelope.types.TypeParam
function Reader:type_param()
  self:peek()
  local name = self:take(NAME) or self:fail 'expected a type parameter'
  local variadic = self:take '^%.%.%.' and true or nil
  return { name = name, variadic = variadic, bound = self:accept ':' and self:union() or nil }
end

--- @return nvelope.types.Param
function Reader:param()
  self:peek()
  local name = self:take '^%.%.%.' or self:take(NAME) or self:fail 'expected a parameter name'
  local optional = self:take '^%?' ~= nil
  return { name = name, optional = optional, type = self:accept ':' and self:union() or nil }
end

--- @return nvelope.types.Return
function Reader:named_return()
  self:peek()
  -- In `fun(): string? : Iterator over x`, the text after ` : ` is a description.
  local label = self:take '^[%a_][%w_]*%??:' or self:take '^%.%.%.[ \t]*:?'
  return { name = label and label:match '^[%w_%.]+', type = self:union() }
end

--- In a list, a comma after the return type separates the list's items, so
--- several returns need parentheses there.
--- @return nvelope.types.Return[]
function Reader:returns()
  local start = self.pos
  if self:accept '(' then
    local returns = self:list(')', self.named_return)
    local only = returns[1]
    if #returns ~= 1 or (only and only.name) then return returns end
    self.pos = start
  end
  local returns = { self:named_return() }
  while not self.in_list and self:accept ',' do
    returns[#returns + 1] = self:named_return()
  end
  return returns
end

--- @param start integer
--- @param is_async boolean
--- @return nvelope.types.Type
function Reader:function_type(start, is_async)
  local type_params = self:accept '<' and self:list('>', self.type_param) or {}
  self:expect '('
  local params = self:list(')', self.param)
  local returns = self:accept ':' and self:returns() or {}
  return self:node(start, {
    kind = 'function',
    type_params = type_params,
    params = params,
    returns = returns,
    async = is_async or nil,
  })
end

--- @return nvelope.types.TableField
function Reader:field()
  if self:accept '[' then
    local key = self:union()
    self:expect(']', "expected ']' after an index type")
    local optional = self:take '^%?' ~= nil
    self:expect(':', "expected ':' after a field name")
    local value = self:union()
    if key.kind == 'literal' then
      return {
        key = key.value,
        optional = optional,
        type = value,
      }
    end
    return { key_type = key, optional = optional, type = value }
  end
  local name = self:take(NAME) or self:fail 'expected a field name'
  local optional = self:take '^%?' ~= nil
  self:expect(':', "expected ':' after a field name")
  return { key = name, optional = optional, type = self:union() }
end

--- @param start integer
--- @return nvelope.types.Type
function Reader:table_type(start)
  self:expect '{'
  self:peek()
  local name = self.src:match('^%[[ \t]*([%a_][%w_]*)[ \t]+in[ \t]', self.pos)
  if name then
    self:accept '['
    self:peek()
    self:take '^[%a_][%w_]*[ \t]+in[ \t]'
    local keys = self:union()
    self:expect ']'
    self:expect ':'
    local value = self:union()
    self:expect '}'
    return self:node(start, { kind = 'mapped', name = name, keys = keys, value = value })
  end
  local fields = {}
  while not self:accept '}' do
    if self:peek() == '' then self:fail "expected '}'" end
    fields[#fields + 1] = self:within(true, self.field)
    if not self:accept ',' then self:accept ';' end
  end
  return self:node(start, { kind = 'table', fields = fields })
end

--- @return nvelope.types.Type
function Reader:primary()
  local char, start = self:peek(), self.pos
  if self:accept '(' then
    local inner = self:within(false, self.union)
    self:expect ')'
    return self:node(start, inner)
  end
  if char == '{' then return self:table_type(start) end
  if self:accept '[' then
    return self:node(start, { kind = 'tuple', items = self:list(']', self.union) })
  end
  if char == '"' or char == "'" then
    local quoted = self:take(('^%s[^%s\r\n]*%s'):format(char, char, char))
      or self:fail(('expected %s to close a string'):format(char))
    return self:node(start, { kind = 'literal', value = quoted:sub(2, -2) })
  end
  local template = self:take '^`[%w_]+`'
  if template then return self:node(start, { kind = 'template', name = template:sub(2, -2) }) end
  local number = self:take '^%-?%d+%.?%d*'
  if number then return self:node(start, { kind = 'literal', value = tonumber(number) }) end
  local is_async = self:take '^async[ \t]+%f[%a]fun%f[(<]' ~= nil
  if is_async or self:take '^fun%f[(<]' then return self:function_type(start, is_async) end
  if self:take '^keyof[ \t]+' then
    return self:node(start, { kind = 'keyof', inner = self:postfix() })
  end
  local name = self:dotted_name() or self:fail 'expected a type'
  if name == 'true' or name == 'false' then
    return self:node(start, { kind = 'literal', value = name == 'true' })
  end
  local has_args = self.src:sub(self.pos, self.pos) == '<' and self:accept '<'
  local args = has_args and self:list('>', self.union) or nil
  return self:node(start, { kind = 'name', name = name, args = args })
end

--- A type and what is written right after it, such as `[]` or `?`.
--- @return nvelope.types.Type
function Reader:postfix()
  self:peek()
  local start = self.pos
  local read = self:primary()
  while true do
    if self:take '^%[%]' then
      read = self:node(start, { kind = 'array', item = read })
    elseif self:take '^%?' then
      read = self:node(start, { kind = 'optional', inner = read })
    elseif self:take '^%.%.%.' then
      read = self:node(start, { kind = 'variadic', inner = read })
    elseif self.src:sub(self.pos, self.pos) == '[' then
      self:accept '['
      local key = self:union()
      self:expect ']'
      read = self:node(start, { kind = 'index', object = read, key = key })
    else
      return read
    end
  end
end

--- @param operator '|'|'&'
--- @param kind 'union'|'intersection'
--- @param member fun(self: nvelope.types.Reader): nvelope.types.Type
--- @return nvelope.types.Type
function Reader:members(operator, kind, member)
  self:peek()
  local start = self.pos
  local members = { member(self) }
  local stop = self.pos
  while self:accept(operator) do
    if self:peek() == '' then self:fail(("expected a type after '%s'"):format(operator)) end
    members[#members + 1] = member(self)
    stop = self.pos
  end
  self.pos = stop
  if #members == 1 then return members[1] end
  return self:node(start, { kind = kind, members = members })
end

--- @return nvelope.types.Type
function Reader:intersection() return self:members('&', 'intersection', self.postfix) end

--- @return nvelope.types.Type
function Reader:union() return self:members('|', 'union', self.intersection) end

--- The type at `pos`, which a description may follow, or an `invalid` node
--- that says why there is none.
--- @param src string
--- @param pos integer
--- @return nvelope.types.Type
--- @return integer next_pos
function M.parse(src, pos)
  local read = reader(src, pos)
  local ok, result = pcall(read.union, read)
  if ok then return result, read.pos end
  if type(result) ~= 'table' or not result.syntax then error(result, 0) end
  local line = src:match('^[^\r\n]*', pos) or ''
  local message = ("cannot read type '%s': %s"):format(vim.trim(line), result.syntax)
  --- @type nvelope.types.Invalid
  local invalid = { kind = 'invalid', start = pos, text = line, message = message }
  return invalid, pos + #line
end

--- The type parameters at `pos`, such as `T: table, U`.
--- @param src string
--- @param pos integer
--- @return nvelope.types.TypeParam[]
--- @return integer next_pos
function M.type_params(src, pos)
  local read = reader(src, pos)
  local params = {}
  local ok, err = pcall(function()
    repeat
      params[#params + 1] = read:type_param()
    until not read:accept ','
  end)
  if not ok and (type(err) ~= 'table' or not err.syntax) then error(err, 0) end
  return params, read.pos
end

--- Calls `visit` with each type that `part` holds, itself included, in no
--- fixed order.
--- @param part table a type, or a part of one such as its fields
--- @param visit fun(node: nvelope.types.Type)
function M.each(part, visit)
  if part.kind then
    visit(part --[[@as nvelope.types.Type]])
  end
  for _, child in pairs(part --[[@as table<unknown, unknown>]]) do
    if type(child) == 'table' then M.each(child, visit) end
  end
end

return M
