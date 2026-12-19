local parser = require 'nvelope.parser'
local syntax = require 'nvelope.transform.syntax'
local virtual = require 'nvelope.virtual'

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
--- @param node Node
--- @param message string
--- @return never
local function fail(tree, node, message)
  error(('nvl: %s:%d: %s'):format(tree.path, node.line, message), 0)
end

--- @param node Node?
--- @return string? alias, string? field
local function field_read(node)
  if not node or node.kind ~= 'OperatorExpr' then return nil end
  local read = node --[[@as OperatorExpr]]
  if read.op ~= '.' or read.arguments then return nil end
  local alias, field = syntax.name_of(read.left), syntax.name_of(read.right)
  if not alias or not field then return nil end
  return alias, field
end

--- @param tree nvelope.transform.Tree
--- @param kind string
--- @return { alias: string, module: string, call: OperatorExpr }[]
local function bindings(tree, kind)
  local found = {}
  parser.visit(tree.chunk, {
    LocalStmt = function(node)
      local call, callee = syntax.plain_call(node.values[1])
      if #node.names ~= 1 or callee ~= 'require' then return nil end
      ---@cast call -?
      local arg = (call.arguments --[[@as Expression[] ]])[1]
      if not arg or arg.kind ~= 'StringExpr' then return nil end
      local known, module = tree:literal(arg)
      if known and type(module) == 'string' and virtual.kind(module) == kind then
        found[#found + 1] = { alias = node.names[1].name.text, module = module, call = call }
      end
      return nil
    end,
  })
  return found
end

--- @param tree nvelope.transform.Tree
--- @param node Node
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
  parser.visit(tree.chunk, {
    OperatorExpr = function(node)
      local call = node --[[@as OperatorExpr]]
      if not call.arguments or (call.op and call.op ~= '(') then return nil end
      local alias, field = field_read(call.left)
      if not alias or not aliases[alias] then return nil end
      if field ~= 'text' then
        fail(tree, call, ("virtual module 'embed' has no method %s"):format(field))
      end
      local arg = (call.arguments --[[@as Expression[] ]])[1]
      local known, path = false, nil
      if arg and arg.kind == 'StringExpr' then
        known, path = tree:literal(arg)
      end
      if not known or type(path) ~= 'string' then
        fail(tree, call, "virtual module 'embed'.text needs a literal path")
      end
      replacements[#replacements + 1] =
        { node = call, text = quote(file_contents(tree, call, path)) }
      return 'skip'
    end,
  })
  return tree:replace(replacements)
end

--- @type table<string, true>
local TYPES_FUNCTIONS = { check = true }

--- Check that each class a types module call names can be checked. The calls
--- themselves stay, and link to the types module the build adds.
--- @param tree nvelope.transform.Tree
--- @return nvelope.transform.Tree
function M.types(tree)
  local found = bindings(tree, 'types')
  if #found == 0 then return tree end
  local problems = assert(tree.build.types, 'a types module is required but the build has none')

  --- @type table<string, boolean>
  local aliases = {}
  for _, binding in ipairs(found) do
    aliases[binding.alias] = true
  end
  parser.visit(tree.chunk, {
    OperatorExpr = function(node)
      local alias, field = field_read(node)
      if not alias or not aliases[alias] then return nil end
      if not TYPES_FUNCTIONS[field] then
        fail(tree, node, ("virtual module 'types' has no function %s"):format(field))
      end
      local call = tree:parent(node)
      if not call or call.kind ~= 'OperatorExpr' or call.left ~= node or not call.arguments then
        return nil
      end
      local name = (call.arguments --[[@as Expression[] ]])[2]
      local known, class = false, nil
      if name and name.kind == 'StringExpr' then
        known, class = tree:literal(name)
      end
      if not known or type(class) ~= 'string' then
        fail(tree, call, 'types.check takes a literal class name in a bundle')
      end
      local problem = problems[class]
      if problem then fail(tree, call, problem) end
      return nil
    end,
  })
  return tree
end

return M
