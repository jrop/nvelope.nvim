--- Reads single nodes of a syntax tree.
local M = {
  --- The comparison that is true when this one is false. For the four that
  --- order numbers, that does not hold when one of them is NaN.
  --- @type table<string, string>
  OPPOSITE = {
    ['=='] = '~=',
    ['~='] = '==',
    ['<'] = '>=',
    ['>='] = '<',
    ['>'] = '<=',
    ['<='] = '>',
  },
}

--- An index: `a.b`, `a:b`, or `a[b]`.
--- @alias IndexExpr FieldExpr|ItemExpr

--- What holds the parameters and the code of a function.
--- @alias Body FunctionBody|ArrowFunctionExpr

--- @param node Expression
--- @return Expression node without the parentheses around it
--- @overload fun(node: Node): Node
function M.strip(node)
  while node.kind == 'ParenExpr' do
    node = node.expression
  end
  return node
end

local INDEX =
  { ['.'] = true, ['?.'] = true, [':'] = true, ['?.:'] = true, ['['] = true, ['?.['] = true }

--- @param node Node
--- @return boolean
--- @return_cast node IndexExpr
function M.is_index(node)
  return node.kind == 'OperatorExpr' and not node.arguments and INDEX[node.op] == true
end

--- @param node Node?
--- @return string? name the name when `node` is a plain name
function M.name_of(node)
  if not node or node.kind ~= 'NameExpr' then return nil end
  return node.name.text
end

--- The path that `node` spells, such as `vim.api.nvim_echo`.
--- @param node Node?
--- @return string? path
--- @return Node? root the name that the path starts with
function M.dotted(node)
  if not node then return nil end
  if node.kind == 'NameExpr' then return node.name.text, node end
  if node.kind ~= 'OperatorExpr' or node.op ~= '.' or node.arguments then return nil end
  local base, root = M.dotted(node.left)
  local field = M.name_of(node.right)
  if not base or not field then return nil end
  return base .. '.' .. field, root
end

--- @param text string a number or a string, as Lua code
--- @return unknown
local function evaluate(text)
  local chunk = loadstring('return ' .. text)
  return chunk and chunk()
end

--- The value that a literal writes. A 64-bit or imaginary number, such as
--- `1LL`, counts as unknown, because it is not a plain Lua value.
--- @param node Node
--- @return string|number|boolean|nil value
--- @return boolean known false when `node` is not a literal
function M.constant(node)
  local kind = node.kind
  if kind == 'NilExpr' then return nil, true end
  if kind == 'BooleanExpr' then return node.token.text == 'true', true end
  local value --- @type unknown
  if kind == 'StringExpr' then
    local text = node.token.text
    local is_plain = text:sub(1, 1) ~= '[' and not text:find('\\', 1, true)
    value = is_plain and text:sub(2, -2) or evaluate(text)
  elseif kind == 'NumberExpr' then
    local text = node.token.text
    value = tonumber(text) or evaluate(text)
  end
  if type(value) ~= 'string' and type(value) ~= 'number' then return nil, false end
  return value, true
end

--- @param node Node?
--- @return string? value the value when `node` is a string literal
function M.string_value(node)
  if not node or node.kind ~= 'StringExpr' then return nil end
  local value = M.constant(node)
  return type(value) == 'string' and value or nil
end

return M
