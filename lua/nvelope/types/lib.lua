--- Checkers for LuaCATS types, one combinator per form an annotation can
--- write, and the registry that checks a value against a class by name. Each
--- check speaks in the annotation's words, such as
--- `.mode: expected 'n'|'v', got "x"`.
local M = {}

--- @class nvelope.types.Problem
--- @field path string such as `.list[1]`
--- @field message string

--- @class nvelope.types.Checker
--- @field text string the type as an annotation writes it
--- @field check fun(value: any, path: string, problems: nvelope.types.Problem[])
--- @field members? nvelope.types.Checker[] the alternatives of a union

--- @param value any
--- @return string
local function describe(value)
  local kind = type(value)
  if kind == 'string' then return ('%q'):format(value) end
  if kind == 'number' or kind == 'boolean' or kind == 'nil' then return tostring(value) end
  return kind
end

--- @param key any
--- @return string
local function key_path(key)
  if type(key) == 'string' and key:match '^[%a_][%w_]*$' then return '.' .. key end
  if type(key) == 'string' then return ('[%q]'):format(key) end
  if type(key) == 'number' or type(key) == 'boolean' then return '[' .. tostring(key) .. ']' end
  return '[' .. type(key) .. ']'
end

local KEY_ORDER = { boolean = 1, number = 2, string = 3 }

--- @param value table
--- @return any[]
local function sorted_keys(value)
  local keys = {}
  for key in pairs(value) do
    keys[#keys + 1] = key
  end
  table.sort(keys, function(a, b)
    local ta, tb = KEY_ORDER[type(a)] or 4, KEY_ORDER[type(b)] or 4
    if ta ~= tb then return ta < tb end
    if ta == 4 then return tostring(a) < tostring(b) end
    return a < b
  end)
  return keys
end

--- @param problems nvelope.types.Problem[]
--- @param path string
--- @param expected string
--- @param value any
local function mismatch(problems, path, expected, value)
  problems[#problems + 1] =
    { path = path, message = ('expected %s, got %s'):format(expected, describe(value)) }
end

--- @param checker nvelope.types.Checker
--- @return string
local function wrapped(checker)
  if checker.members then return '(' .. checker.text .. ')' end
  return checker.text
end

--- @param text string
--- @param test fun(value: any): boolean
--- @return nvelope.types.Checker
local function leaf(text, test)
  return {
    text = text,
    check = function(value, path, problems)
      if not test(value) then mismatch(problems, path, text, value) end
    end,
  }
end

--- @param lua_type string
--- @return fun(): nvelope.types.Checker
local function primitive(lua_type)
  return function()
    return leaf(lua_type, function(value) return type(value) == lua_type end)
  end
end

M.string = primitive 'string'
M.number = primitive 'number'
M.boolean = primitive 'boolean'
M.thread = primitive 'thread'
M.userdata = primitive 'userdata'
M.lightuserdata = function()
  return leaf('lightuserdata', function(value) return type(value) == 'userdata' end)
end
M['nil'] = function()
  return leaf('nil', function(value) return value == nil end)
end
M.any = function()
  return leaf('any', function() return true end)
end
M.unknown = function()
  return leaf('unknown', function() return true end)
end
M.integer = function()
  return leaf('integer', function(value) return type(value) == 'number' and value % 1 == 0 end)
end

--- `function`, or a `fun(...)` type, which only the value's type can check.
--- @param text? string such as `fun(x: integer): string`
--- @return nvelope.types.Checker
function M.fun(text)
  return leaf(text or 'function', function(value) return type(value) == 'function' end)
end

--- @param value string|number|boolean
--- @return nvelope.types.Checker
function M.literal(value)
  local text = type(value) == 'string' and "'" .. value:gsub("[\\']", '\\%0') .. "'"
    or tostring(value)
  return leaf(text, function(candidate) return candidate == value end)
end

--- @param text string
--- @param fields table<any, nvelope.types.Checker>
--- @param index? { key: nvelope.types.Checker, value: nvelope.types.Checker }
--- @param exact boolean
--- @return nvelope.types.Checker
local function table_checker(text, fields, index, exact)
  local keys = sorted_keys(fields)
  return {
    text = text,
    check = function(value, path, problems)
      if type(value) ~= 'table' then return mismatch(problems, path, text, value) end
      for _, key in ipairs(keys) do
        fields[key].check(value[key], path .. key_path(key), problems)
      end
      for _, key in ipairs(sorted_keys(value)) do
        if fields[key] == nil then
          local at = path .. key_path(key)
          if index then
            local key_problems = {}
            index.key.check(key, at, key_problems)
            if #key_problems > 0 then
              problems[#problems + 1] = {
                path = at,
                message = ('key expected %s, got %s'):format(index.key.text, describe(key)),
              }
            else
              index.value.check(value[key], at, problems)
            end
          elseif exact then
            problems[#problems + 1] = { path = at, message = 'unexpected key' }
          end
        end
      end
    end,
  }
end

--- `table`, or `table<K, V>` given the key and value types.
--- @param key? nvelope.types.Checker
--- @param value? nvelope.types.Checker
--- @return nvelope.types.Checker
function M.table(key, value)
  if not key or not value then return primitive 'table'() end
  local text = ('table<%s, %s>'):format(key.text, value.text)
  return table_checker(text, {}, { key = key, value = value }, false)
end

--- @param item nvelope.types.Checker
--- @return nvelope.types.Checker
function M.array(item)
  local text = wrapped(item) .. '[]'
  return {
    text = text,
    check = function(value, path, problems)
      if type(value) ~= 'table' then return mismatch(problems, path, text, value) end
      for i = 1, table.maxn(value) do
        item.check(value[i], path .. '[' .. i .. ']', problems)
      end
    end,
  }
end

--- @param ... nvelope.types.Checker
--- @return nvelope.types.Checker
function M.tuple(...)
  local items, texts = { ... }, {}
  for i, item in ipairs(items) do
    texts[i] = item.text
  end
  return table_checker('[' .. table.concat(texts, ', ') .. ']', items, nil, true)
end

--- A table literal type, such as `{ x: number, [string]: boolean }`.
--- @param fields table<string, nvelope.types.Checker>
--- @param key? nvelope.types.Checker the type of the other keys
--- @param value? nvelope.types.Checker the type of their values
--- @return nvelope.types.Checker
function M.shape(fields, key, value)
  local parts = {}
  for _, name in ipairs(sorted_keys(fields)) do
    parts[#parts + 1] = ('%s: %s'):format(name, fields[name].text)
  end
  if key and value then parts[#parts + 1] = ('[%s]: %s'):format(key.text, value.text) end
  local index = key and value and { key = key, value = value } or nil
  return table_checker('{ ' .. table.concat(parts, ', ') .. ' }', fields, index, false)
end

--- `T?`: nil, or what `T` accepts, which reports its own mismatch.
--- @param inner nvelope.types.Checker
--- @return nvelope.types.Checker
function M.optional(inner)
  return {
    text = wrapped(inner) .. '?',
    check = function(value, path, problems)
      if value ~= nil then inner.check(value, path, problems) end
    end,
  }
end

--- @param problems nvelope.types.Problem[]
--- @param path string
--- @return boolean
local function has_problem_at(problems, path)
  for _, problem in ipairs(problems) do
    if problem.path == path then return true end
  end
  return false
end

--- A failed union reports the problems of its one alternative whose problems
--- are inside the value, or of the class its discriminant picks. Otherwise it
--- reports the whole union.
--- @param members nvelope.types.Checker[]
--- @param discriminant? { key: string|number, members: table<any, nvelope.types.Checker> }
--- @return nvelope.types.Checker
local function union(members, discriminant)
  local texts = {}
  for i, member in ipairs(members) do
    texts[i] = member.text
  end
  local text = table.concat(texts, '|')
  return {
    text = text,
    members = members,
    check = function(value, path, problems)
      local candidates, only = 0, nil
      --- @type table<nvelope.types.Checker, nvelope.types.Problem[]>
      local found_by = {}
      for _, member in ipairs(members) do
        local found = {}
        member.check(value, path, found)
        if #found == 0 then return end
        found_by[member] = found
        if not has_problem_at(found, path) then
          candidates, only = candidates + 1, found
        end
      end
      local picked = discriminant
        and type(value) == 'table'
        and discriminant.members[value[discriminant.key]]
      if picked then
        candidates, only = 1, found_by[picked]
      end
      if candidates ~= 1 or not only then return mismatch(problems, path, text, value) end
      for _, problem in ipairs(only) do
        problems[#problems + 1] = problem
      end
    end,
  }
end

--- @param ... nvelope.types.Checker
--- @return nvelope.types.Checker
function M.union(...) return union { ... } end

--- A union of classes that each declare the field `key` as a different
--- literal: a table reports the problems of the class its `key` names.
--- @param key string|number
--- @param by_value table<string|number|boolean, nvelope.types.Checker>
--- @return nvelope.types.Checker
function M.tagged(key, by_value)
  local members = {}
  for _, tag in ipairs(sorted_keys(by_value)) do
    members[#members + 1] = by_value[tag]
  end
  return union(members, { key = key, members = by_value })
end

--- @class nvelope.types.ClassOptions
--- @field exact? boolean whether a key the class does not declare is a problem
--- @field key? nvelope.types.Checker the type of the other keys, for a `[K]: V` field
--- @field value? nvelope.types.Checker the type of their values

--- @param name string
--- @param fields table<any, nvelope.types.Checker> each declared field, its parents' included
--- @param opts? nvelope.types.ClassOptions
--- @return nvelope.types.Checker
function M.class(name, fields, opts)
  opts = opts or {}
  local index = opts.key and opts.value and { key = opts.key, value = opts.value } or nil
  return table_checker(name, fields, index, opts.exact or false)
end

--- @param name string
--- @param inner nvelope.types.Checker
--- @return nvelope.types.Checker
function M.alias(name, inner)
  local expected = ('%s (%s)'):format(name, inner.text)
  return {
    text = name,
    check = function(value, path, problems)
      local found = {}
      inner.check(value, path, found)
      if #found == 0 then return end
      if found[1].path == path then return mismatch(problems, path, expected, value) end
      for _, problem in ipairs(found) do
        problems[#problems + 1] = problem
      end
    end,
  }
end

--- A class or alias that cannot be checked, which fails each check that
--- reaches it.
--- @param message string why, such as `my/types.lua:1: my.Box is generic, ...`
--- @return nvelope.types.Checker
function M.invalid(message)
  return {
    text = '?',
    check = function() error({ invalid = message }, 0) end,
  }
end

--- @param name string
--- @param problems nvelope.types.Problem[]
--- @return string
local function report(name, problems)
  table.sort(problems, function(a, b) return a.path < b.path end)
  local function line(problem)
    if problem.path == '' then return problem.message end
    return problem.path .. ': ' .. problem.message
  end
  if #problems == 1 then return name .. ': ' .. line(problems[1]) end
  local lines = { ('%s: %d problems:'):format(name, #problems) }
  for _, problem in ipairs(problems) do
    lines[#lines + 1] = '  ' .. line(problem)
  end
  return table.concat(lines, '\n')
end

--- @alias nvelope.types.Ref fun(name: string): nvelope.types.Checker

--- @class nvelope.types.Registry
--- @field check fun(value: any, name: string, what?: string): any `value`, or an error that lists each mismatch, which starts with `what` or else `name`
--- @field check_list fun(value: any, name: string, what?: string): any[] `value`, when each item matches `name`, or an error that starts with `what` or else `name[]`
--- @field check_json fun(text: string?, name: string, what?: string): any the JSON `text`, with null as nil, checked as `check` does; text that is not JSON is an error of the same form
--- @field check_json_list fun(text: string?, name: string, what?: string): any[] the JSON `text`, with null as nil, checked as `check_list` does

--- The classes and aliases `load` returns, by name. `load` runs on the first
--- check, and again for a name it did not return. It receives `ref`, which
--- names another entry, so entries can refer to each other in any order.
--- @param module string the types module's id, which errors start with
--- @param load fun(ref: nvelope.types.Ref): table<string, nvelope.types.Checker>
--- @return nvelope.types.Registry
function M.registry(module, load)
  --- @type table<string, nvelope.types.Checker>?
  local entries

  --- @param name string
  --- @return nvelope.types.Checker
  local function ref(name)
    return {
      text = name,
      check = function(...) return assert(entries)[name].check(...) end,
    }
  end

  --- @param name string
  --- @return nvelope.types.Checker?
  local function lookup(name)
    if not entries then
      entries = load(ref)
      return entries[name]
    end
    if not entries[name] then entries = load(ref) end
    return entries[name]
  end

  --- @param name string
  --- @return nvelope.types.Checker
  local function resolve(name)
    local checker = lookup(name)
    if not checker then error(("%s: unknown class or alias '%s'"):format(module, name), 3) end
    return checker
  end

  --- @param checker nvelope.types.Checker
  --- @param value any
  --- @param label string
  local function verify(checker, value, label)
    local problems = {}
    local ok, err = pcall(checker.check, value, '', problems)
    if not ok then
      if type(err) == 'table' and err.invalid then error(module .. ': ' .. err.invalid, 3) end
      error(err, 0)
    end
    if #problems > 0 then error(report(label, problems), 3) end
  end

  --- @param text string?
  --- @param label string
  --- @return any
  local function parse(text, label)
    if type(text) ~= 'string' then
      error(('%s: expected JSON text, got %s'):format(label, vim.inspect(text)), 3)
    end
    local ok, value = pcall(vim.json.decode, text, { luanil = { object = true, array = true } })
    if not ok then error(('%s: invalid JSON: %s'):format(label, value), 3) end
    return value
  end

  return {
    check = function(value, name, what)
      verify(resolve(name), value, what or name)
      return value
    end,
    check_list = function(value, name, what)
      verify(M.array(resolve(name)), value, what or name .. '[]')
      return value
    end,
    check_json = function(text, name, what)
      local checker, label = resolve(name), what or name
      local value = parse(text, label)
      verify(checker, value, label)
      return value
    end,
    check_json_list = function(text, name, what)
      local checker, label = M.array(resolve(name)), what or name .. '[]'
      local value = parse(text, label)
      verify(checker, value, label)
      return value
    end,
  }
end

return M
