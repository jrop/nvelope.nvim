local M = {}

--- @param node Node?
--- @return string? name the name when `node` is a plain name
function M.name_of(node)
  if not node or node.kind ~= 'NameExpr' then return nil end
  return (node --[[@as NameExpr]]).name.text
end

--- @param node Node?
--- @return OperatorExpr? call, string? callee
function M.plain_call(node)
  if not node or node.kind ~= 'OperatorExpr' then return nil end
  local call = node --[[@as OperatorExpr]]
  if not call.arguments or (call.op and call.op ~= '(') then return nil end
  local callee = M.name_of(call.left)
  if not callee then return nil end
  return call, callee
end

--- The functions of a types module. Each takes the class name as its second
--- argument.
--- @type table<string, true>
M.TYPES_FUNCTIONS = { check = true, check_list = true, check_json = true, check_json_list = true }

--- @param node Node?
--- @param aliases table<string, any> the locals bound to a types module
--- @return boolean
local function is_check(node, aliases)
  if not node or node.kind ~= 'OperatorExpr' then return false end
  local read = node --[[@as OperatorExpr]]
  if read.op ~= '.' or read.arguments then return false end
  return aliases[M.name_of(read.left) or ''] ~= nil
    and M.TYPES_FUNCTIONS[M.name_of(read.right) or ''] ~= nil
end

--- A call of a types module function, `alias.check(value, name)` or
--- `pcall(alias.check, value, name)`, and the argument that names the class.
--- @param node Node?
--- @param aliases table<string, any> the locals bound to a types module
--- @return OperatorExpr? call, Expression? name
function M.check_call(node, aliases)
  if not node or node.kind ~= 'OperatorExpr' then return nil end
  local call = node --[[@as OperatorExpr]]
  local arguments = call.arguments --[[@as Expression[]? ]]
  if not arguments then return nil end
  if is_check(call.left, aliases) then return call, arguments[2] end
  if M.name_of(call.left) == 'pcall' and is_check(arguments[1], aliases) then
    return call, arguments[3]
  end
  return nil
end

return M
