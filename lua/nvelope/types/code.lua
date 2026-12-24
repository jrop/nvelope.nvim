local annotations = require 'nvelope.types.annotations'
local build = require 'nvelope.types.build'
local files = require 'nvelope.files'
local lib = require 'nvelope.types.lib'
local literal = require 'nvelope.literal'
local nodes = require 'nvelope.parser.nodes'
local parser = require 'nvelope.parser'
local requires_of = require 'nvelope.transform.requires'
local shake = require('nvelope.check.shake').shake
local sorted_keys = require 'nvelope.sorted_keys'

--- Writes a types module: the combinators of `nvelope.types.lib`, then one
--- entry per class or alias, written as the combinator calls that make its
--- checker, such as `t.optional(t.union(t.literal 'n', t.literal 'v'))`.
local M = {}

--- A table constructor, on one line unless that line is long. A list, such
--- as a tuple's items, is written without keys.
--- @param fields table<string|number|boolean, string>
--- @return string
local function table_code(fields)
  local keys = sorted_keys(fields)
  if #keys == 0 then return '{}' end
  local is_list = vim.islist(fields)
  local parts = {}
  for i, key in ipairs(keys) do
    local value = assert(fields[key])
    parts[i] = is_list and value or literal.key(key) .. ' = ' .. value
  end
  local line = '{ ' .. table.concat(parts, ', ') .. ' }'
  if #line <= 80 then return line end
  return '{\n  ' .. table.concat(parts, ',\n  ') .. ',\n}'
end

--- @param name string
--- @param ... string
--- @return string
local function call(name, ...) return ('t.%s(%s)'):format(name, table.concat({ ... }, ', ')) end

--- The combinators of `nvelope.types.lib`, each of which returns the code of
--- its call instead of a checker.
--- @class nvelope.types.Combinators
--- @field builtin fun(name: string): string? nil when `name` is not a built-in type
--- @field literal fun(value: string|number|boolean): string
--- @field ref fun(name: string): string
--- @field array fun(item: string): string
--- @field optional fun(inner: string): string
--- @field union fun(...: string): string
--- @field refined fun(name: string, inner?: string): string
--- @field record fun(text: string, fields: table<string|number|boolean, string>, opts: { exact?: boolean, key?: string, value?: string }): string
M.combinators = {
  --- @param name string
  --- @return string?
  builtin = function(name)
    --- @type unknown
    local checker = rawget(lib, name)
    if type(checker) ~= 'table' or checker.text ~= name then return nil end
    return 't' .. (literal.is_name(name) and '.' .. name or literal.key(name))
  end,
  --- @param value string|number|boolean
  literal = function(value)
    if type(value) == 'string' then return 't.literal ' .. literal.scalar(value) end
    return call('literal', literal.scalar(value))
  end,
  --- @param name string
  ref = function(name) return 't.ref ' .. literal.scalar(name) end,
  --- @param item string
  array = function(item) return call('array', item) end,
  --- @param inner string
  optional = function(inner) return call('optional', inner) end,
  union = function(...) return call('union', ...) end,
  --- @param name string
  --- @param inner? string
  refined = function(name, inner)
    if inner then return call('refined', literal.scalar(name), inner) end
    return call('refined', literal.scalar(name))
  end,
  --- @param text string
  --- @param fields table<string|number|boolean, string>
  --- @param opts { exact?: boolean, key?: string, value?: string }
  record = function(text, fields, opts)
    local options = { exact = opts.exact and 'true' or nil, key = opts.key, value = opts.value }
    if not next(options) then return call('record', literal.scalar(text), table_code(fields)) end
    return call('record', literal.scalar(text), table_code(fields), table_code(options))
  end,
}

--- @return string
local function lib_source()
  local here = assert(debug.getinfo(1, 'S')).source
  local path = vim.fs.dirname(here:sub(2)) .. '/lib.lua'
  if here:sub(1, 1) == '@' and vim.uv.fs_stat(path) then return assert(files.read(path)) end
  local embed = require 'nvelope.vendor.nvl.embed'
  return embed.text 'lua/nvelope/types/lib.lua'
end

local API = [[
local M = {}

--- `value`, when it matches the LuaCATS class or alias `name`. Otherwise
--- raise an error that lists each mismatch.
---@generic T
---@param value unknown
---@param name `T`
---@param what? string names the value in the error, in place of `name`
---@return T
function M.check(value, name, what) return t.check(value, name, what) end

--- `value`, when each of its items matches the LuaCATS class or alias
--- `name`. Otherwise raise an error that lists each mismatch.
---@generic T
---@param value unknown
---@param name `T`
---@param what? string names the value in the error, in place of `name[]`
---@return T[]
function M.check_list(value, name, what) return t.check_list(value, name, what) end

--- The JSON `text`, with null as nil, when it matches the LuaCATS class or
--- alias `name`. Otherwise raise an error that lists each mismatch, or
--- says why `text` is not JSON.
---@generic T
---@param text string?
---@param name `T`
---@param what? string names the value in the error, in place of `name`
---@return T
function M.check_json(text, name, what) return t.check_json(text, name, what) end

--- The JSON `text`, with null as nil, when each of its items matches the
--- LuaCATS class or alias `name`. Otherwise raise as `check_json` does.
---@generic T
---@param text string?
---@param name `T`
---@param what? string names the value in the error, in place of `name[]`
---@return T[]
function M.check_json_list(text, name, what)
  return t.check_json_list(text, name, what)
end

--- Refine the LuaCATS class or alias `name` with `predicate`, for what its
--- type cannot say, such as a range. A refined alias checks its type first,
--- then calls `predicate`. A refined class is an object, so `predicate`
--- alone decides, e.g. by its metatable, and must not read its fields.
---@generic T
---@param name `T`
---@param predicate fun(value: T): boolean
---@param expects string how an error names what passes, such as `a number in 0..1`
function M.refine(name, predicate, expects) return t.refine(name, predicate, expects) end

return M
]]

--- A types module with the checkers of the classes and aliases in `names`
--- and of those they reach, and why each name that is not in it cannot be
--- checked. It holds only the combinators and the functions that it needs.
--- @param index nvelope.types.Index
--- @param names string[]
--- @param refined? table<string, true> the classes and aliases that `refine` names
--- @param functions? table<string, true> the functions, such as `check`, that others read from the module, or nil for all
--- @return string source, table<string, string> problems
function M.source(index, names, refined, functions)
  local resolve, built = build.new(M.combinators, index, refined or {})
  local problems = {}
  for _, name in ipairs(names) do
    local ok, entry = pcall(resolve, name)
    if not ok then
      if type(entry) ~= 'table' or not entry.invalid then error(entry, 0) end
      problems[name] = entry.invalid
    elseif not entry then
      problems[name] = ("unknown class or alias '%s'"):format(name)
    end
  end
  local lines = { "local t = require 'types.lib'", '', 'local entries = t.entries' }
  for _, name in ipairs(sorted_keys(built)) do
    lines[#lines + 1] = ('entries[%s] = %s'):format(literal.scalar(name), built[name])
  end
  vim.list_extend(lines, { '', API })
  local uses = { 'types' }
  if functions then
    uses = vim.tbl_map(function(name) return 'types.' .. name end, vim.tbl_keys(functions))
  end
  local shaken = shake {
    -- Stands for the project, whose own code is too much to follow in each build.
    ['lua/types/init.lua'] = "local types = require 'types.checks'\nreturn { "
      .. table.concat(uses, ', ')
      .. ' }',
    ['lua/types/checks.lua'] = table.concat(lines, '\n'),
    ['lua/types/lib.lua'] = lib_source(),
  }
  local checks = assert(shaken['lua/types/checks.lua']):gsub('^[^\n]*\n', '')
  local lib = assert(shaken['lua/types/lib.lua'])
  return '---@diagnostic disable\nlocal t = (function()\n' .. lib .. 'end)()\n' .. checks, problems
end

--- The functions of a types module that take a class name, each with the
--- position of that argument.
--- @type table<string, integer>
local NAME_ARG = { check = 2, check_list = 2, check_json = 2, check_json_list = 2, refine = 1 }

--- How many arguments of `pcall` and `xpcall` come before those of the function
--- that they call.
--- @type table<string, integer>
local PASSES_AFTER = { pcall = 1, xpcall = 2 }

--- What a project does with its types module.
--- @class nvelope.types.Uses
--- @field names table<string, string> each class that a check names, with the `<path>:<line>` of its first check
--- @field refined table<string, true> the classes that `refine` names
--- @field problems string[] a line for each check whose class name is not a string literal
--- @field functions? table<string, true> the functions that the project reads, or nil when it can read any of them

--- @param sources nvelope.types.Source[]
--- @param module string
--- @return nvelope.types.Uses
local function uses_of(sources, module)
  local names, refined, problems = {}, {}, {}
  local functions, escapes = {}, false --- @type table<string, true>, boolean
  for _, source in ipairs(sources) do
    local chunk = parser.parse(source.src).ast
    local requires = requires_of(chunk)
    local followed = {} --- @type table<Node, true> the uses of the module that this walk understands

    --- The types function that `node` always holds, such as `check`.
    --- @param node Node?
    --- @return string?
    local function types_function(node)
      local read = requires:value(node)
      if not read or read.kind ~= 'OperatorExpr' or read.op ~= '.' or read.arguments then
        return nil
      end
      return requires:module_of(read.left) == module and nodes.name_of(read.right) or nil
    end

    --- @param node Node a read of a types function
    --- @param fn string
    local function check_followed(node, fn)
      if followed[node] or not NAME_ARG[fn] then return end
      problems[#problems + 1] = ('lua/%s:%d: call `%s` here with a class name, because the build cannot follow it elsewhere'):format(
        source.path,
        node.line,
        fn
      )
    end

    --- @param call Node
    --- @param fn string
    --- @param name Node?
    local function check_named(call, fn, name)
      local where = ('lua/%s:%d'):format(source.path, call.line)
      local value = nodes.string_value(name)
      if not value then
        problems[#problems + 1] = where .. ': the class name of a check must be a string literal'
        return
      end
      names[value] = names[value] or where
      if fn == 'refine' then refined[value] = true end
    end

    parser.visit(chunk, {
      LocalStmt = function(node)
        for i, name in ipairs(node.names) do
          local value = node.values[i]
          if value and (requires:module_of(name) == module or types_function(name)) then
            followed[name], followed[nodes.strip(value)] = true, true
          end
        end
      end,
      OperatorExpr = function(node)
        local args = node.arguments
        if not args then
          local read = types_function(node)
          if not read then return end
          functions[read], followed[nodes.strip(assert(node.left))] = true, true
          return check_followed(node, read)
        end
        -- `types.check(value, 'name')`, or `pcall(types.check, value, 'name')`.
        local before = PASSES_AFTER[requires:holds_global(node.left) or ''] or 0
        local called = before > 0 and args[1] or node.left
        local fn = types_function(called)
        if fn and NAME_ARG[fn] then
          followed[nodes.strip(called)] = true
          check_named(node, fn, args[NAME_ARG[fn] + before])
        end
        local load = requires.calls[node]
        if load and load.module == module and not followed[node] then escapes = true end
      end,
      NameExpr = function(name)
        if followed[name] then return end
        if requires:module_of(name) == module then escapes = true end
        local read = types_function(name)
        if read then check_followed(name, read) end
      end,
    })
  end
  return {
    names = names,
    refined = refined,
    problems = problems,
    functions = not escapes and functions or nil,
  }
end

--- The Lua files under `lua/`, by path below it.
--- @return nvelope.types.Source[]
local function project_sources()
  return vim.tbl_map(
    function(rel) return { path = rel, src = assert(files.read('lua/' .. rel)) } end,
    files.lua_files 'lua'
  )
end

--- The types module `module` of the project in the cwd: the checkers of the
--- classes that the checks through `module` in its `lua/` name. It fails with
--- the location of each check that it cannot write a checker for.
--- @param module string such as `myplugin.types`
--- @return string
function M.module(module)
  local sources = project_sources()
  local uses = uses_of(sources, module)
  local problems, names = uses.problems, sorted_keys(uses.names)
  local src, unchecked = M.source(annotations.scan(sources), names, uses.refined, uses.functions)
  for _, name in ipairs(names) do
    local reason = unchecked[name]
    if reason then problems[#problems + 1] = assert(uses.names[name]) .. ': ' .. reason end
  end
  if #problems > 0 then error(table.concat(problems, '\n'), 0) end
  return src
end

return M
