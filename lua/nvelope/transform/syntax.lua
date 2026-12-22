local M = {}

--- @param node Node?
--- @return string? name the name when `node` is a plain name
function M.name_of(node)
  if not node or node.kind ~= 'NameExpr' then return nil end
  return node.name.text
end

--- @param node Node?
--- @return OperatorExpr? call, string? callee
function M.plain_call(node)
  if not node or node.kind ~= 'OperatorExpr' then return nil end
  local call = node
  if not call.arguments or (call.op and call.op ~= '(') then return nil end
  local callee = M.name_of(call.left)
  if not callee then return nil end
  return call, callee
end

--- The functions of a types module, each with the position of the argument
--- that names the class.
--- @type table<string, integer>
local TYPES_FUNCTIONS =
  { check = 2, check_list = 2, check_json = 2, check_json_list = 2, refine = 1 }

--- The types module function that `node` reads, such as `check`.
--- @param node Node?
--- @param aliases table<string, any> the locals bound to a types module
--- @return string?
local function types_function(node, aliases)
  if not node or node.kind ~= 'OperatorExpr' then return nil end
  local read = node
  if read.op ~= '.' or read.arguments then return nil end
  if aliases[M.name_of(read.left) or ''] == nil then return nil end
  local name = M.name_of(read.right)
  return name and TYPES_FUNCTIONS[name] and name or nil
end

--- A call of a types module function, `alias.check(value, name)` or
--- `pcall(alias.check, value, name)`, and the argument that names the class.
--- @param node Node?
--- @param aliases table<string, any> the locals bound to a types module
--- @return OperatorExpr? call, Expression? name, string? fn the function called, such as `refine`
function M.check_call(node, aliases)
  if not node or node.kind ~= 'OperatorExpr' then return nil end
  local call = node
  local arguments = call.arguments
  if not arguments then return nil end
  local fn = types_function(call.left, aliases)
  if fn then return call, arguments[TYPES_FUNCTIONS[fn]], fn end
  fn = M.name_of(call.left) == 'pcall' and types_function(arguments[1], aliases) or nil
  if fn then return call, arguments[assert(TYPES_FUNCTIONS[fn]) + 1], fn end
  return nil
end

--- The value of the string literal `node` of `src`.
--- @param src string
--- @param node Node
--- @return string?
function M.string_value(src, node)
  if node.kind ~= 'StringExpr' then return nil end
  local chunk = loadstring('return ' .. src:sub(node.start, node.stop))
  local value = chunk and chunk()
  return type(value) == 'string' and value or nil
end

return M
