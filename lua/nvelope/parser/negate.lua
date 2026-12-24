local nodes = require 'nvelope.parser.nodes'

---@type table<string, string>
local OPPOSITE_LOGIC = { ['and'] = 'or', ['or'] = 'and' }

---@type table<string, boolean>
local STANDS_ALONE = {
  NameExpr = true,
  ParenExpr = true,
  TrueExpr = true,
  FalseExpr = true,
  NilExpr = true,
}

--- Whether a value is certainly not NaN: a length or a written number.
---@param node Expression
---@return boolean
local function is_ordered(node)
  return node.kind == 'NumberExpr' or node.kind == 'OperatorExpr' and node.op == '#'
end

--- The operator that keeps every value of the negated condition the same.
--- `not (a < b)` is true for NaN, and `a >= b` is false, so `<` has one only
--- between numbers that are not NaN.
---@param node Expression
---@return string?
local function opposite_of(node)
  if node.kind ~= 'OperatorExpr' then return nil end
  local opposite = OPPOSITE_LOGIC[node.op] or nodes.OPPOSITE[node.op]
  if not opposite then return nil end
  local left, right = node.left, node.right
  local is_order = node.op:find '^[<>]' ~= nil
  if is_order and not (left and right and is_ordered(left) and is_ordered(right)) then
    return nil
  end
  return opposite
end

---@param node Expression
---@return boolean
local function binds_tightly(node)
  if STANDS_ALONE[node.kind] then return true end
  if node.kind ~= 'OperatorExpr' then return false end
  local is_unary = node.left == nil
  local is_index = node.op == '.' or node.op == '[' or node.op == ':'
  return node.arguments ~= nil or is_unary or is_index
end

--- Whether `inner` needs the parentheses around it, as an operand of `outer`.
---@param inner Expression
---@param outer string?
---@return boolean
local function needs_parens(inner, outer)
  if not outer then return false end
  if inner.kind ~= 'OperatorExpr' then return not binds_tightly(inner) end
  return inner.op == '??' or inner.op == 'or' and outer == 'and'
end

--- The edits that make a condition true exactly when it was false. They change
--- single tokens, so the comments in the condition stay.
---@param condition Expression
---@return Edit[]
local function negate(condition)
  ---@type Edit[]
  local edits = {}

  ---@param token Token
  ---@param text string
  local function replace(token, text)
    edits[#edits + 1] = { start = token.start, stop = token.stop, text = text }
  end

  ---@param node Expression
  ---@param before string
  ---@param after string
  local function surround(node, before, after)
    edits[#edits + 1] = { start = node.start, stop = node.start - 1, text = before }
    if after == '' then return end
    edits[#edits + 1] = { start = node.stop + 1, stop = node.stop, text = after }
  end

  ---@param node Expression
  ---@param outer string? the operator that joins the result to its neighbor
  local function visit(node, outer)
    if node.kind == 'ParenExpr' and opposite_of(node.expression) then
      visit(node.expression)
      return
    end
    if node.kind == 'OperatorExpr' and node.op == 'not' then
      replace(assert(node.op_tokens[1]), ' ')
      local operand = node.right
      if operand.kind == 'ParenExpr' and not needs_parens(operand.expression, outer) then
        replace(operand.open, ' ')
        replace(operand.close, ' ')
      end
      return
    end
    local opposite = opposite_of(node)
    if not opposite then
      if binds_tightly(node) then
        surround(node, 'not ', '')
      else
        surround(node, 'not (', ')')
      end
      return
    end
    if opposite == 'or' and outer == 'and' then surround(node, '(', ')') end
    if opposite == 'and' or opposite == 'or' then
      visit(assert(node.left), opposite)
      visit(assert(node.right), opposite)
    end
    replace(assert((node --[[@as OperatorExpr]]).op_tokens[1]), opposite)
  end

  visit(condition)
  return edits
end

return negate
