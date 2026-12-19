--- Folds each read of a field of a constant module, one whose source returns a
--- literal table, into the field's value, so dead-code removal sees it.
local parser = require 'nvelope.parser'
local syntax = require 'nvelope.transform.syntax'

local M = {}

--- @param tree nvelope.transform.Tree
--- @param node Node
--- @param message string
--- @return never
local function fail(tree, node, message)
  error(('nvl: %s:%d: %s'):format(tree.path, node.line, message), 0)
end

--- @param node Node
--- @return boolean
local function is_literal(node)
  local kind = node.kind
  if kind == 'StringExpr' or kind == 'NumberExpr' or kind == 'BooleanExpr' or kind == 'NilExpr' then
    return true
  end
  if kind == 'OperatorExpr' then
    local op = node --[[@as OperatorExpr]]
    return op.left == nil and op.op == '-' and op.right ~= nil and op.right.kind == 'NumberExpr'
  end
  if kind ~= 'TableExpr' then return false end
  local fields = (node --[[@as TableExpr]]).fields
  for _, field in ipairs(fields) do
    local key = field.key
    if field.style == 'indexed' and not (key and is_literal(key)) then return false end
    if not is_literal(field.value) then return false end
  end
  return true
end

--- The table `src` returns, when its whole body is `return <literal table>`.
--- @param src string
--- @return table?
function M.constant(src)
  local result = parser.parse(src)
  if #result.errors > 0 then return nil end
  local body = result.ast.body.body
  local statement = body[1]
  if #body ~= 1 or not statement or statement.kind ~= 'ReturnStmt' then return nil end
  local values = (statement --[[@as ReturnStmt]]).values
  if #values ~= 1 or values[1].kind ~= 'TableExpr' or not is_literal(values[1]) then return nil end
  local chunk = assert(loadstring(src))
  setfenv(chunk, {})
  return chunk()
end

--- @param value string|number|boolean
--- @return string
local function literal(value)
  if type(value) == 'string' then return (('%q'):format(value):gsub('\\\n', '\\n')) end
  if type(value) == 'number' and tonumber(tostring(value)) ~= value then
    return ('%.17g'):format(value)
  end
  return tostring(value)
end

--- @param tree nvelope.transform.Tree
--- @return table<string, { module: string, fields: table }> by local name
local function bindings(tree)
  local found = {}
  parser.visit(tree.chunk, {
    LocalStmt = function(node)
      local call, callee = syntax.plain_call(node.values[1])
      if #node.names ~= 1 or callee ~= 'require' then return nil end
      ---@cast call -?
      local arg = (call.arguments --[[@as Expression[] ]])[1]
      if not arg or arg.kind ~= 'StringExpr' then return nil end
      local known, module = tree:literal(arg)
      local fields = known and type(module) == 'string' and tree.build.constants[module]
      if fields then found[node.names[1].name.text] = { module = module, fields = fields } end
      return nil
    end,
  })
  return found
end

--- @param tree nvelope.transform.Tree
--- @return nvelope.transform.Tree
function M.pass(tree)
  local found = bindings(tree)
  if next(found) == nil then return tree end
  --- @type nvelope.transform.Replacement[]
  local replacements = {}
  parser.visit(tree.chunk, {
    OperatorExpr = function(node)
      local read = node --[[@as OperatorExpr]]
      if read.op ~= '.' or read.arguments then return nil end
      local binding = found[syntax.name_of(read.left) or '']
      local field = syntax.name_of(read.right)
      if not binding or not field then return nil end
      local value = binding.fields[field]
      if value == nil then
        fail(tree, node, ('%s has no field %s'):format(binding.module, field))
      end
      if tree:is_assignment_target(node) then
        fail(tree, node, ('cannot assign to %s, a module of constants'):format(binding.module))
      end
      if type(value) ~= 'table' then
        replacements[#replacements + 1] = { node = node, text = literal(value) }
      end
      return nil
    end,
  })
  return tree:replace(replacements)
end

return M
