--- Evaluate virtual modules at build time. `build` fields become string
--- literals before dead-code removal. `embed.text('path')` becomes a Lua
--- string literal holding the file's contents after it, and each virtual
--- module's `require` becomes an inert table because the supported uses are
--- gone.

local virtual = require 'nvelope.virtual'

local BINDINGS = [[
  ((variable_declaration
    (assignment_statement
      (variable_list name: (identifier) @alias)
      (expression_list
        value:
          (function_call
            name: (identifier) @fn
            arguments: (arguments (string) @module))
          @call)))
   (#eq? @fn "require"))
]]

local CALLS = [[
  (function_call
    name: (dot_index_expression
      table: (identifier) @alias
      field: (identifier) @field)
    arguments: (arguments) @args) @call
]]

local FIELDS = [[
  (dot_index_expression
    table: (identifier) @alias
    field: (identifier) @field) @read
]]

local INDEX = {
  dot_index_expression = true,
  bracket_index_expression = true,
  method_index_expression = true,
}

local M = {}

--- @param content string
--- @return string
local function quote(content)
  local escaped = content:gsub('[%z\1-\31\127\\"]', function(ch)
    if ch == '\\' then return '\\\\' end
    if ch == '"' then return '\\"' end
    return ('\\%03d'):format(ch:byte())
  end)
  return '"' .. escaped .. '"'
end

--- @param tree nvelope.transform.Tree
--- @param node TSNode
--- @param message string
--- @return never
local function fail(tree, node, message)
  local row = node:start()
  error(('nvl: %s:%d: %s'):format(tree.path, row + 1, message), 0)
end

--- @param parent TSNode
--- @param field string
--- @param node TSNode
--- @return boolean
local function is_child(parent, field, node)
  local child = parent:field(field)[1]
  return child ~= nil and child:equal(node)
end

--- @param node TSNode
--- @return boolean
local function is_assignment_target(node)
  local target, parent = node, node:parent()
  while parent and INDEX[parent:type()] and is_child(parent, 'table', target) do
    target, parent = parent, parent:parent()
  end
  if not parent then return false end
  if parent:type() == 'function_declaration' then return is_child(parent, 'name', target) end
  if parent:type() ~= 'variable_list' then return false end
  local statement = parent:parent()
  if not statement or statement:type() ~= 'assignment_statement' then return false end
  local outer = statement:parent()
  return not outer or outer:type() ~= 'variable_declaration'
end

--- @param tree nvelope.transform.Tree
--- @param kind string
--- @return { alias: string, module: string, call: TSNode }[]
local function bindings(tree, kind)
  local found = {}
  for captured in tree:matches(BINDINGS) do
    local list = captured.alias:parent()
    if list and list:named_child_count() == 1 then
      local known, module = tree:literal(captured.module)
      if known and type(module) == 'string' and virtual.kind(module) == kind then
        found[#found + 1] = {
          alias = tree:text(captured.alias),
          module = module,
          call = captured.call,
        }
      end
    end
  end
  return found
end

--- @param tree nvelope.transform.Tree
--- @param node TSNode
--- @param path string
--- @return string
local function file_contents(tree, node, path)
  local root = tree.build.virtual_root
  local file, err = io.open(root .. '/' .. path, 'rb')
  if not file then fail(tree, node, ('cannot embed %s: %s'):format(path, err)) end
  local content = file:read '*a'
  file:close()
  return content
end

--- Evaluate the `build` virtual module before dead-code removal so conditions
--- on `build.mode` become fixed values.
--- @param tree nvelope.transform.Tree
--- @return nvelope.transform.Tree
function M.before_dead_code(tree)
  local found = bindings(tree, 'build')
  if #found == 0 then return tree end

  local info = tree.build.virtual_build
  --- @type table<string, string>
  local fields = {
    mode = quote(info.mode),
    version = quote(info.version),
    commit = quote(info.commit),
  }
  --- @type table<string, boolean>
  local aliases = {}
  --- @type nvelope.transform.Replacement[]
  local replacements = {}
  for _, binding in ipairs(found) do
    aliases[binding.alias] = true
    replacements[#replacements + 1] = {
      node = binding.call,
      text = ('{ mode = %s, version = %s, commit = %s }'):format(
        fields.mode,
        fields.version,
        fields.commit
      ),
    }
  end
  for captured in tree:matches(FIELDS) do
    if aliases[tree:text(captured.alias)] then
      local field = tree:text(captured.field)
      local text = fields[field]
      if not text then
        fail(tree, captured.read, ("virtual module 'build' has no field %s"):format(field))
      end
      if is_assignment_target(captured.read) then
        fail(tree, captured.read, "cannot assign to virtual module 'build'")
      end
      replacements[#replacements + 1] = { node = captured.read, text = text }
    end
  end
  return tree:replace(replacements)
end

--- Evaluate the `embed` virtual module after dead-code removal, so a removed
--- branch does not read its asset.
--- @param tree nvelope.transform.Tree
--- @return nvelope.transform.Tree
function M.after_dead_code(tree)
  local found = bindings(tree, 'embed')
  if #found == 0 then return tree end

  --- @type table<string, boolean>
  local aliases = {}
  --- @type nvelope.transform.Replacement[]
  local replacements = {}
  for _, binding in ipairs(found) do
    aliases[binding.alias] = true
    local message = ("nvl: virtual module '%s' was not evaluated at build time"):format(
      binding.module
    )
    replacements[#replacements + 1] = {
      node = binding.call,
      text = ('{ text = function() error(%q, 2) end }'):format(message),
    }
  end
  for captured in tree:matches(CALLS) do
    if aliases[tree:text(captured.alias)] then
      local field = tree:text(captured.field)
      if field ~= 'text' then
        fail(tree, captured.call, ("virtual module 'embed' has no method %s"):format(field))
      end
      local args = captured.args
      local arg = args:named_child(0)
      local known, path = false, nil
      if arg and arg:type() == 'string' then
        known, path = tree:literal(arg)
      end
      if not known or type(path) ~= 'string' then
        fail(tree, captured.call, "virtual module 'embed'.text needs a literal path")
      end
      replacements[#replacements + 1] = {
        node = captured.call,
        text = quote(file_contents(tree, captured.call, path)),
      }
    end
  end
  return tree:replace(replacements)
end

return M
