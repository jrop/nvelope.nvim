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

return M
