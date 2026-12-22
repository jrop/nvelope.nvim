local annotations = require 'nvelope.types.annotations'
local build = require 'nvelope.types.build'
local files = require 'nvelope.files'
local lib = require 'nvelope.types.lib'
local parser = require 'nvelope.parser'
local requires = require 'nvelope.transform.requires'
local syntax = require 'nvelope.transform.syntax'

--- Writes a types module: the combinators of `nvelope.types.lib`, then one
--- entry per class or alias, written as the combinator calls that make its
--- checker, such as `t.optional(t.union(t.literal 'n', t.literal 'v'))`.
local M = {}

local KEYWORDS = {}
for word in ([[and break do else elseif end false for function goto if in local nil not or
  repeat return then true until while]]):gmatch '%a+' do
  KEYWORDS[word] = true
end

--- @param value string
--- @return string
local function quoted(value) return "'" .. value:gsub("[\\']", '\\%0') .. "'" end

--- @param key string|number
--- @return string
local function table_key(key)
  if type(key) == 'string' and key:match '^[%a_][%w_]*$' and not KEYWORDS[key] then return key end
  if type(key) == 'string' then return '[' .. quoted(key) .. ']' end
  return '[' .. key .. ']'
end

--- A table constructor, on one line unless that line is long. A list, such
--- as a tuple's items, is written without keys.
--- @param fields table<string|number, string>
--- @return string
local function table_code(fields)
  local keys = vim.tbl_keys(fields)
  table.sort(keys, function(a, b)
    if type(a) ~= type(b) then return type(a) == 'number' end
    return a < b
  end)
  if #keys == 0 then return '{}' end
  local is_list = vim.islist(fields)
  local parts = {}
  for i, key in ipairs(keys) do
    local value = assert(fields[key])
    parts[i] = is_list and value or table_key(key) .. ' = ' .. value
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
M.combinators = {
  --- @param name string
  --- @return string?
  builtin = function(name)
    local checker = rawget(lib, name)
    if type(checker) ~= 'table' or checker.text ~= name then return nil end
    return 't' .. (KEYWORDS[name] and "['" .. name .. "']" or '.' .. name)
  end,
  --- @param value string|number|boolean
  literal = function(value)
    if type(value) == 'string' then return 't.literal ' .. quoted(value) end
    return call('literal', tostring(value))
  end,
  --- @param name string
  ref = function(name) return 't.ref ' .. quoted(name) end,
  --- @param item string
  array = function(item) return call('array', item) end,
  --- @param inner string
  optional = function(inner) return call('optional', inner) end,
  union = function(...) return call('union', ...) end,
  --- @param name string
  --- @param inner? string
  refined = function(name, inner)
    if inner then return call('refined', quoted(name), inner) end
    return call('refined', quoted(name))
  end,
  --- @param text string
  --- @param fields table<string|number, string>
  --- @param opts { exact?: boolean, key?: string, value?: string }
  record = function(text, fields, opts)
    local options = { exact = opts.exact and 'true' or nil, key = opts.key, value = opts.value }
    if not next(options) then return call('record', quoted(text), table_code(fields)) end
    return call('record', quoted(text), table_code(fields), table_code(options))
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
---@param value any
---@param name `T`
---@param what? string names the value in the error, in place of `name`
---@return T
function M.check(value, name, what) return registry.check(value, name, what) end

--- `value`, when each of its items matches the LuaCATS class or alias
--- `name`. Otherwise raise an error that lists each mismatch.
---@generic T
---@param value any
---@param name `T`
---@param what? string names the value in the error, in place of `name[]`
---@return T[]
function M.check_list(value, name, what) return registry.check_list(value, name, what) end

--- The JSON `text`, with null as nil, when it matches the LuaCATS class or
--- alias `name`. Otherwise raise an error that lists each mismatch, or
--- says why `text` is not JSON.
---@generic T
---@param text string?
---@param name `T`
---@param what? string names the value in the error, in place of `name`
---@return T
function M.check_json(text, name, what) return registry.check_json(text, name, what) end

--- The JSON `text`, with null as nil, when each of its items matches the
--- LuaCATS class or alias `name`. Otherwise raise as `check_json` does.
---@generic T
---@param text string?
---@param name `T`
---@param what? string names the value in the error, in place of `name[]`
---@return T[]
function M.check_json_list(text, name, what)
  return registry.check_json_list(text, name, what)
end

--- Refine the LuaCATS class or alias `name` with `predicate`, for what its
--- type cannot say, such as a range. A refined alias checks its type first,
--- then calls `predicate`. A refined class is an object, so `predicate`
--- alone decides, e.g. by its metatable, and must not read its fields.
---@generic T
---@param name `T`
---@param predicate fun(value: T): boolean
---@param expects string how an error names what passes, such as `a number in 0..1`
function M.refine(name, predicate, expects) return registry.refine(name, predicate, expects) end

return M
]]

--- A types module with the checkers of the classes and aliases in `names`
--- and of those they reach, and why each name that is not in it cannot be
--- checked.
--- @param index nvelope.types.Index
--- @param names string[]
--- @param refined? table<string, true> the classes and aliases that `refine` names
--- @return string source, table<string, string> problems
function M.source(index, names, refined)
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
  local lines = {
    '---@diagnostic disable',
    'local t = (function()',
    lib_source(),
    'end)()',
    '',
    'local entries = t.entries',
  }
  local entry_names = vim.tbl_keys(built)
  table.sort(entry_names)
  for _, name in ipairs(entry_names) do
    lines[#lines + 1] = ('entries[%s] = %s'):format(quoted(name), built[name])
  end
  vim.list_extend(lines, { '', 'local registry = t.registry()', '', API })
  return table.concat(lines, '\n'), problems
end

--- @param src string
--- @param node Node
--- @return integer
local function line_of(src, node) return select(2, src:sub(1, node.start):gsub('\n', '')) + 1 end

--- The class names that the checks through `module` pass, each with the
--- `<path>:<line>` of its first check, and a problem for each check whose name
--- is not a string literal.
--- @param sources nvelope.types.Source[]
--- @param module string
--- @return table<string, string> names, string[] problems, table<string, true> refined
local function checked_names(sources, module)
  local found, problems, refined = {}, {}, {}
  for _, source in ipairs(sources) do
    if source.src:find(module, 1, true) then
      local chunk, aliases = parser.parse(source.src).ast, {}
      local loads = requires(source.src, chunk)
      parser.visit(chunk, {
        LocalStmt = function(node)
          local local_name = #node.names == 1 and node.names[1]
          local loaded = node.values[1] and loads[node.values[1]]
          if local_name and loaded and loaded.module == module and not loaded.passed then
            aliases[local_name.name.text] = true
          end
          return nil
        end,
      })
      parser.visit(chunk, {
        OperatorExpr = function(node)
          local call, name, fn = syntax.check_call(node, aliases)
          if not call then return nil end
          local where = ('lua/%s:%d'):format(source.path, line_of(source.src, node))
          local value = name and syntax.string_value(source.src, name)
          if not value then
            problems[#problems + 1] = where
              .. ': the class name of a check must be a string literal'
          else
            found[value] = found[value] or where
            if fn == 'refine' then refined[value] = true end
          end
          return nil
        end,
      })
    end
  end
  return found, problems, refined
end

--- The Lua files under `lua/`, by path below it.
--- @return nvelope.types.Source[]
local function project_sources()
  local sources = {}
  for rel, kind in vim.fs.dir('lua', {
    depth = math.huge --[[@as integer]],
  }) do
    if kind == 'file' and rel:sub(-4) == '.lua' then
      sources[#sources + 1] = { path = rel, src = assert(files.read('lua/' .. rel)) }
    end
  end
  return sources
end

--- The types module `module`: the checkers of the classes that the checks
--- through `module` in `sources` name. It fails with the location of each
--- check that it cannot write a checker for.
--- @param module string
--- @param sources nvelope.types.Source[] by path below `lua/`
--- @return string
function M.from_sources(module, sources)
  local checked, problems, refined = checked_names(sources, module)
  local names = vim.tbl_keys(checked)
  table.sort(names)
  local src, unchecked = M.source(annotations.scan(sources), names, refined)
  for _, name in ipairs(names) do
    if unchecked[name] then problems[#problems + 1] = checked[name] .. ': ' .. unchecked[name] end
  end
  if #problems > 0 then error(table.concat(problems, '\n'), 0) end
  return src
end

--- The types module `module` of the project in the cwd, from its `lua/`.
--- @param module string such as `myplugin.types`
--- @return string
function M.module(module) return M.from_sources(module, project_sources()) end

return M
