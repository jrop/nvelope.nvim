--- A spec file and the cases that it declares. Loading the file runs its `describe` bodies,
--- which builds a tree of scopes, and each `it` only records its function.
---
--- Every case gets an id: its place in the file's order. With `--isolate=case`, each case runs
--- in a process of its own, which loads the file again and finds its case by this id.
local inspect = require 'nvl.test.inspect'

local M = {}

--- @class nvl.test.Scope
--- @field name string
--- @field parent? nvl.test.Scope
--- @field before_all fun()[]
--- @field after_all fun()[]
--- @field before_each fun()[]
--- @field after_each fun()[]
--- @field children (nvl.test.Scope|nvl.test.Case)[]

--- @class nvl.test.Case
--- @field id integer
--- @field name string
--- @field parent nvl.test.Scope
--- @field fn? fun()  nil for a pending case

--- The scope that `describe`, `it`, and the hooks add to, while a file loads.
local collecting --- @type nvl.test.Scope?
local cases = {} --- @type nvl.test.Case[]

--- @param name string
--- @param parent nvl.test.Scope?
--- @return nvl.test.Scope
local function new_scope(name, parent)
  return {
    name = name,
    parent = parent,
    before_all = {},
    after_all = {},
    before_each = {},
    after_each = {},
    children = {},
  }
end

--- @param caller string
--- @return nvl.test.Scope
local function current_scope(caller)
  if collecting then return collecting end
  error(caller .. ': a spec file declares its cases while it loads, not while a case runs', 3)
end

--- @param scope nvl.test.Scope
--- @param name string
--- @param fn fun()?
local function add_case(scope, name, fn)
  local case = { id = #cases + 1, name = name, parent = scope, fn = fn }
  cases[case.id] = case
  table.insert(scope.children, case)
end

--- Opens a scope with this name, and collects what `fn` declares in it.
--- @param name string
--- @param fn fun()
function M.describe(name, fn)
  local parent = current_scope 'describe'
  local scope = new_scope(name, parent)
  table.insert(parent.children, scope)
  collecting = scope
  fn()
  collecting = parent
end

--- Declares a case. It runs after the whole file has loaded.
--- @param name string
--- @param fn fun()
function M.it(name, fn)
  local scope = current_scope 'it'
  if type(fn) ~= 'function' then
    error(('it: %q needs a function; use pending for a case without one'):format(name), 2)
  end
  add_case(scope, name, fn)
end

--- Declares a case that is reported as pending, and does not run.
--- @param name string
function M.pending(name) add_case(current_scope 'pending', name) end

--- Runs `fn` once, before the first case in this scope and the scopes inside it.
--- @param fn fun()
function M.before_all(fn) table.insert(current_scope('before_all').before_all, fn) end

--- Runs `fn` once, after the last case in this scope and the scopes inside it, even when a
--- case or a `before_all` failed.
--- @param fn fun()
function M.after_all(fn) table.insert(current_scope('after_all').after_all, fn) end

--- Runs `fn` before each case in this scope and the scopes inside it.
--- @param fn fun()
function M.before_each(fn) table.insert(current_scope('before_each').before_each, fn) end

--- Runs `fn` after each case in this scope and the scopes inside it, even when the case failed.
--- @param fn fun()
function M.after_each(fn) table.insert(current_scope('after_each').after_each, fn) end

--- The names of the scopes around a node, and its own. The scope of the file has no name.
--- @param node nvl.test.Scope|nvl.test.Case
--- @return string
function M.full_name(node)
  local names = {}
  local current = node --- @type (nvl.test.Scope|nvl.test.Case)?
  while current and current.parent do
    table.insert(names, 1, current.name)
    current = current.parent
  end
  return table.concat(names, ' ')
end

--- @param info debuglib.DebugInfo
--- @return string
local function traceback_line(info)
  local where = info.currentline > 0 and ('%s:%d:'):format(info.short_src, info.currentline)
    or info.short_src .. ':'
  if info.namewhat ~= '' then return ("\t%s in function '%s'"):format(where, info.name) end
  if info.what == 'main' then return ('\t%s in main chunk'):format(where) end
  return ('\t%s in function <%s:%d>'):format(where, info.short_src, info.linedefined)
end

--- The frames of the project's code, without those of this runner, whose chunks have names
--- such as `=nvl.test`.
--- @return string
local function traceback()
  local lines = { 'stack traceback:' }
  local level = 3
  local info = debug.getinfo(level, 'Slnf')
  while info and info.func ~= xpcall do
    if info.what ~= 'C' and info.source:sub(1, 5) ~= '=nvl.' then
      table.insert(lines, traceback_line(info))
    end
    level = level + 1
    info = debug.getinfo(level, 'Slnf')
  end
  return table.concat(lines, '\n')
end

--- Calls code of the project. An error comes back with its traceback.
--- @param fn function
--- @return boolean ok, string? err
function M.protect(fn)
  return xpcall(
    fn,
    function(err) return (type(err) == 'string' and err or inspect(err)) .. '\n' .. traceback() end
  )
end

--- Loads a spec file. When it fails, there is only the error.
--- @param path string
--- @return nvl.test.Scope? root, nvl.test.Case[] cases, string? err
function M.collect(path)
  local chunk, load_err = loadfile(path)
  if not chunk then return nil, {}, load_err end
  local root, collected = new_scope(path), {} --- @type nvl.test.Scope, nvl.test.Case[]
  collecting, cases = root, collected
  local ok, err = M.protect(chunk)
  collecting = nil
  if not ok then return nil, {}, err end
  return root, collected, nil
end

return M
