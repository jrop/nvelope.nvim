--- @diagnostic disable: unused-function -- only the entries that `nvl build` writes use them

--- Checkers for LuaCATS types, one combinator per form an annotation can
--- write, and the functions that check a value against a class by name. Each
--- check speaks in the annotation's words, such as
--- `.mode: expected 'n'|'v', got "x"`.
local M = {}

--- @class nvelope.types.Problem
--- @field path string such as `.list[1]`
--- @field message string
--- @field literal_at? string the path of the table whose literal field this is

--- @class nvelope.types.Checker
--- @field text string the type as an annotation writes it
--- @field check fun(value: unknown, path: string, problems: nvelope.types.Problem[])
--- @field members? nvelope.types.Checker[] the alternatives of a union
--- @field literal? true whether it accepts one literal value

--- @param value unknown
--- @return string
local function describe(value)
  local kind = type(value)
  if kind == 'string' then return ('%q'):format(value) end
  if kind == 'number' or kind == 'boolean' or kind == 'nil' then return tostring(value) end
  return kind
end

--- @param key unknown
--- @return string
local function key_path(key)
  if type(key) == 'string' and key:match '^[%a_][%w_]*$' then return '.' .. key end
  if type(key) == 'string' then return ('[%q]'):format(key) end
  if type(key) == 'number' or type(key) == 'boolean' then return '[' .. tostring(key) .. ']' end
  return '[' .. type(key) .. ']'
end

local KEY_ORDER = { boolean = 1, number = 2, string = 3 }

--- @param value table<unknown, unknown>
--- @return unknown[]
local function sorted_keys(value)
  local keys = {}
  for key in pairs(value) do
    keys[#keys + 1] = key
  end
  table.sort(keys, function(a, b)
    local ta, tb = KEY_ORDER[type(a)] or 4, KEY_ORDER[type(b)] or 4
    if ta ~= tb then return ta < tb end
    if type(a) == 'number' and type(b) == 'number' then return a < b end
    return tostring(a) < tostring(b)
  end)
  return keys
end

--- @param problems nvelope.types.Problem[]
--- @param path string
--- @param expected string
--- @param value unknown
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
--- @param test fun(value: unknown): boolean
--- @return nvelope.types.Checker
local function leaf(text, test)
  return {
    text = text,
    check = function(value, path, problems)
      if not test(value) then mismatch(problems, path, text, value) end
    end,
  }
end

--- @param name type
--- @return nvelope.types.Checker
local function basic(name)
  return leaf(name, function(value) return type(value) == name end)
end

--- Each built-in type is a checker under its name, such as `t.string` or
--- `t['nil']`. A `fun(...)` type is `t['function']`. Each has a statement of its
--- own, because `nvelope.transform.shake` drops the ones that a project does not
--- use, and it cannot tell what a loop defines.
M.any = leaf('any', function() return true end)
M.unknown = leaf('unknown', function() return true end)
M['nil'] = leaf('nil', function(value) return value == nil end)
M.integer = leaf('integer', function(value) return type(value) == 'number' and value % 1 == 0 end)
M.lightuserdata = leaf('lightuserdata', function(value) return type(value) == 'userdata' end)
M.string = basic 'string'
M.number = basic 'number'
M.boolean = basic 'boolean'
M.table = basic 'table'
M['function'] = basic 'function'
M.thread = basic 'thread'
M.userdata = basic 'userdata'

--- @param value string|number|boolean
--- @return nvelope.types.Checker
function M.literal(value)
  local text = type(value) == 'string' and "'" .. value:gsub("[\\']", '\\%0') .. "'"
    or tostring(value)
  local checker = leaf(text, function(candidate) return candidate == value end)
  checker.literal = true
  return checker
end

--- @class nvelope.types.RecordOptions
--- @field exact? boolean whether a key that `fields` does not hold is a problem
--- @field key? nvelope.types.Checker the type of the other keys, for `[K]: V`
--- @field value? nvelope.types.Checker the type of their values

--- A class, a table literal type such as `{ x: number }`, a tuple such as
--- `[string, integer]`, or `table<K, V>`.
--- @param text string the type as errors name it: a class name, or the type as written
--- @param fields table<string|number|boolean, nvelope.types.Checker> each declared field, a class's parents' included
--- @param opts? nvelope.types.RecordOptions
--- @return nvelope.types.Checker
function M.record(text, fields, opts)
  opts = opts or {}
  local key_type, value_type = opts.key, opts.value
  local keys = sorted_keys(fields)
  return {
    text = text,
    check = function(value, path, problems)
      if type(value) ~= 'table' then return mismatch(problems, path, text, value) end
      for _, key in ipairs(keys) do
        local before, field = #problems, assert(fields[key])
        field.check(value[key], path .. key_path(key), problems)
        local problem = problems[#problems]
        if field.literal and problem and #problems > before then problem.literal_at = path end
      end
      local entries = value --- @type table<unknown, unknown>
      for key in pairs(entries) do
        if fields[key] == nil then
          local at = path .. key_path(key)
          if key_type and value_type then
            local key_problems = {}
            key_type.check(key, at, key_problems)
            if #key_problems > 0 then
              problems[#problems + 1] = { path = at, message = 'key ' .. key_problems[1].message }
            else
              value_type.check(value[key], at, problems)
            end
          elseif opts.exact then
            problems[#problems + 1] = { path = at, message = 'unexpected key' }
          end
        end
      end
    end,
  }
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

--- Whether `problems` rule their alternative out for the value at `path`:
--- the value has the wrong type, or one of its literal fields, such as
--- `kind: 'circle'`, holds another value.
--- @param problems nvelope.types.Problem[]
--- @param path string
--- @return boolean
local function rules_out(problems, path)
  for _, problem in ipairs(problems) do
    if problem.path == path or problem.literal_at == path then return true end
  end
  return false
end

--- A failed union reports the problems of its one alternative that the value
--- does not rule out. Otherwise it reports the whole union.
--- @param ... nvelope.types.Checker
--- @return nvelope.types.Checker
function M.union(...)
  local members, texts = { ... }, {}
  for i, member in ipairs(members) do
    texts[i] = member.text
  end
  local text = table.concat(texts, '|')
  return {
    text = text,
    members = members,
    check = function(value, path, problems)
      local candidates = {}
      for _, member in ipairs(members) do
        local found = {}
        member.check(value, path, found)
        if #found == 0 then return end
        if not rules_out(found, path) then candidates[#candidates + 1] = found end
      end
      if #candidates ~= 1 then return mismatch(problems, path, text, value) end
      for _, problem in ipairs(candidates[1]) do
        problems[#problems + 1] = problem
      end
    end,
  }
end

--- The checker of each class and alias of the module, by name.
--- @type table<string, nvelope.types.Checker>
M.entries = {}

--- The class or alias `name`, looked up in `entries` when a check runs, so
--- that a class can name itself or a class defined after it.
--- @param name string
--- @return nvelope.types.Checker
function M.ref(name)
  return {
    text = name,
    check = function(value, path, problems)
      return assert(M.entries[name]).check(value, path, problems)
    end,
  }
end

--- @alias nvelope.types.Predicate fun(value: unknown): boolean

--- @class nvelope.types.Refinement
--- @field predicate nvelope.types.Predicate
--- @field expects string how an error names what passes

--- The refinement of each refined class or alias, by name, which `refine` sets.
--- @type table<string, nvelope.types.Refinement>
M.refinements = {}

--- A refined class or alias: a refined alias checks `inner`, its type, first,
--- and a refined class has no `inner`, so its predicate alone decides.
--- @param name string
--- @param inner? nvelope.types.Checker
--- @return nvelope.types.Checker
function M.refined(name, inner)
  return {
    text = name,
    check = function(value, path, problems)
      local refinement = M.refinements[name]
      if not refinement then
        error(("%s is refined, but types.refine('%s', ...) has not run"):format(name, name), 0)
      end
      local before = #problems
      if inner then inner.check(value, path, problems) end
      if #problems > before then return end
      if not refinement.predicate(value) then
        mismatch(problems, path, refinement.expects, value)
      end
    end,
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

--- @param name string
--- @param level integer
--- @return nvelope.types.Checker
local function resolve(name, level)
  local checker = M.entries[name]
  if checker then return checker end
  error(("unknown class or alias '%s': run `nvl build` after adding a check"):format(name), level)
end

--- @param checker nvelope.types.Checker
--- @param value unknown
--- @param label string
--- @param level integer
local function verify(checker, value, label, level)
  local problems = {}
  checker.check(value, '', problems)
  if #problems > 0 then error(report(label, problems), level) end
end

--- How the host of the project decodes JSON, with null as nil. It raises when the text is not JSON.
--- @alias nvelope.types.DecodeJson fun(text: string): unknown

--- @param decode nvelope.types.DecodeJson
--- @param text string?
--- @param label string
--- @return unknown
local function parse(decode, text, label)
  if type(text) ~= 'string' then
    error(('%s: expected JSON text, got %s'):format(label, describe(text)), 3)
  end
  local ok, value = pcall(decode, text)
  if not ok then error(('%s: invalid JSON: %s'):format(label, value), 3) end
  return value
end

--- Sets the predicate of the refined class or alias `name`.
--- @param name string
--- @param predicate nvelope.types.Predicate
--- @param expects string
function M.refine(name, predicate, expects)
  resolve(name, 3)
  M.refinements[name] = { predicate = predicate, expects = expects }
end

--- True, or an error that lists each mismatch and starts with `what` or else
--- `name`. The project calls the function around this one.
--- @generic T
--- @param value unknown
--- @param name `T`
--- @param what? string
--- @return true
--- @return_cast value T
function M.check(value, name, what)
  verify(resolve(name, 4), value, what or name, 4)
  --- @diagnostic disable-next-line: unchecked-cast `verify` raises unless the value is a `T`.
  return true
end

--- True, when each item of `value` matches `name`.
--- @generic T
--- @param value unknown
--- @param name `T`
--- @param what? string
--- @return true
--- @return_cast value T[]
function M.check_list(value, name, what)
  verify(M.array(resolve(name, 4)), value, what or name .. '[]', 4)
  --- @diagnostic disable-next-line: unchecked-cast `verify` raises unless the value is a `T[]`.
  return true
end

--- The JSON `text`, with null as nil, checked as `check` does.
--- @param decode nvelope.types.DecodeJson
--- @param text string?
--- @param name string
--- @param what? string
--- @return unknown
function M.check_json(decode, text, name, what)
  local checker, label = resolve(name, 3), what or name
  local value = parse(decode, text, label)
  verify(checker, value, label, 3)
  return value
end

--- The JSON `text`, with null as nil, checked as `check_list` does.
--- @param decode nvelope.types.DecodeJson
--- @param text string?
--- @param name string
--- @param what? string
--- @return unknown[]
function M.check_json_list(decode, text, name, what)
  local checker, label = M.array(resolve(name, 3)), what or name .. '[]'
  local value = parse(decode, text, label)
  verify(checker, value, label, 3)
  --- @diagnostic disable-next-line: unchecked-cast `verify` raises unless the value is a list.
  return value --[[@as unknown[] ]]
end

return M
