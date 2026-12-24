--- Folds each read of a field of a constant module, one whose source returns a
--- literal table, into the field's value, so dead-code removal sees it.
local literal = require 'nvelope.literal'
local nodes = require 'nvelope.parser.nodes'
local parser = require 'nvelope.parser'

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
    local op = node
    return op.left == nil and op.op == '-' and op.right ~= nil and op.right.kind == 'NumberExpr'
  end
  if kind ~= 'TableExpr' then return false end
  local fields = node.fields
  for _, field in ipairs(fields) do
    local key = field.key
    if field.style == 'indexed' and not (key and is_literal(key)) then return false end
    if not is_literal(field.value) then return false end
  end
  return true
end

--- The table `src` returns, when its whole body is `return <literal table>`.
--- @param src string
--- @return nvelope.literal.Fields?
function M.constant(src)
  -- Few modules start with `return`, and one token is faster to read than a module.
  if parser.Lexer.new(src):peek().kind ~= parser.TokenKind.Return then return nil end
  local result = parser.parse(src)
  if #result.errors > 0 then return nil end
  local body = result.ast.body.body
  local statement = body[1]
  if #body ~= 1 or not statement or statement.kind ~= 'ReturnStmt' then return nil end
  local values = statement.values
  if #values ~= 1 or values[1].kind ~= 'TableExpr' or not is_literal(values[1]) then return nil end
  local chunk = assert(loadstring(src))
  setfenv(chunk, {})
  return chunk()
end

--- @param tree nvelope.transform.Tree
--- @return nvelope.transform.Tree
function M.pass(tree)
  if next(tree.build.constants) == nil then return tree end
  local requires = tree:requires()
  --- @type nvelope.transform.Replacement[]
  local replacements = {}
  parser.visit(tree.chunk, {
    OperatorExpr = function(node)
      if node.op ~= '.' or node.arguments then return nil end
      local module = requires:module_of(node.left)
      local fields = module and tree.build.constants[module]
      local field = nodes.name_of(node.right)
      if not fields or not field then return nil end
      local value = fields[field]
      if value == nil then fail(tree, node, ('%s has no field %s'):format(module, field)) end
      if tree:is_assignment_target(node) then
        fail(tree, node, ('cannot assign to %s, a module of constants'):format(module))
      end
      if type(value) ~= 'table' then
        replacements[#replacements + 1] = { node = node, text = literal.scalar(value) }
      end
      return nil
    end,
  })
  return tree:replace(replacements)
end

return M
