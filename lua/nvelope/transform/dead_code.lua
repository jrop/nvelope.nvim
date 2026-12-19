local parser = require 'nvelope.parser'

local REMOVED_STATEMENT = 'do end'

--- @param tree nvelope.transform.Tree
--- @param node Node?
--- @return boolean known, any value
local function static_value(tree, node)
  if not node then return false, nil end
  local kind = node.kind
  if kind == 'BooleanExpr' then
    return true, (node --[[@as BooleanExpr]]).token.text == 'true'
  end
  if kind == 'NilExpr' then return true, nil end
  if kind == 'NumberExpr' or kind == 'StringExpr' then return tree:literal(node) end
  if kind == 'ParenExpr' then
    return static_value(tree, (node --[[@as ParenExpr]]).expression)
  end
  if kind ~= 'OperatorExpr' then return false, nil end

  local operator = node --[[@as OperatorExpr]]
  if operator.arguments then return false, nil end
  local op = operator.op
  if not operator.left then
    if op ~= 'not' then return false, nil end
    local known, value = static_value(tree, operator.right)
    return known, not value
  end

  local left_known, left = static_value(tree, operator.left)
  if not left_known then return false, nil end
  if op == 'and' and not left then return true, left end
  if op == 'or' and left then return true, left end
  local right_known, right = static_value(tree, operator.right)
  if not right_known then return false, nil end
  if op == 'and' or op == 'or' then return true, right end
  if op == '==' then return true, left == right end
  if op == '~=' then return true, left ~= right end
  return false, nil
end

--- @alias nvelope.transform.dead_code.Truth 'true' | 'false' | 'unknown'

--- @param tree nvelope.transform.Tree
--- @param condition Node? nil for `else`, which always runs once reached
--- @return nvelope.transform.dead_code.Truth
local function truth(tree, condition)
  if not condition then return 'true' end
  local known, value = static_value(tree, condition)
  if not known then return 'unknown' end
  return value and 'true' or 'false'
end

--- @class nvelope.transform.dead_code.Clause
--- @field own { start: integer, stop: integer } the whole arm, from its keyword to the end of its body
--- @field keyword Token the `if`, `elseif`, or `else` token
--- @field condition? Expression
--- @field then_? Token
--- @field body Block
--- @field truth nvelope.transform.dead_code.Truth

--- @param tree nvelope.transform.Tree
--- @param statement IfStmt
--- @return nvelope.transform.dead_code.Clause[]
local function clauses_of(tree, statement)
  local clauses = {}
  for _, clause in ipairs(statement.clauses) do
    clauses[#clauses + 1] = {
      own = clause,
      keyword = clause.keyword,
      condition = clause.condition,
      then_ = clause.then_token,
      body = clause.body,
      truth = truth(tree, clause.condition),
    }
  end
  local else_token = statement.else_token
  if else_token then
    local body = statement.else_body --[[@as Block]]
    clauses[#clauses + 1] = {
      own = { start = else_token.start, stop = math.max(else_token.stop, body.stop) },
      keyword = else_token,
      body = body,
      truth = 'true',
    }
  end
  return clauses
end

--- @param out nvelope.transform.Replacement[]
--- @param node { start: integer, stop: integer }?
--- @param text string
local function put(out, node, text)
  if not node or (node.stop < node.start and text == '') then return end
  out[#out + 1] = { node = node, text = text }
end

--- @param clause nvelope.transform.dead_code.Clause
--- @param keyword string `do` or `else`
--- @param out nvelope.transform.Replacement[]
local function unconditional(clause, keyword, out)
  put(out, clause.keyword, keyword)
  put(out, clause.condition, '')
  put(out, clause.then_, '')
end

--- @param tree nvelope.transform.Tree
--- @param statement IfStmt
--- @param out nvelope.transform.Replacement[]
--- @return Node[]
local function fold_if(tree, statement, out)
  local clauses = clauses_of(tree, statement)
  local kept = {}
  for _, clause in ipairs(clauses) do
    if clause.truth ~= 'false' then kept[#kept + 1] = clause end
    if clause.truth == 'true' then break end
  end

  if #kept == 0 then
    put(out, statement, REMOVED_STATEMENT)
    return {}
  end
  for _, clause in ipairs(clauses) do
    if not vim.list_contains(kept, clause) then put(out, clause.own, '') end
  end

  local first = kept[1] --[[@as nvelope.transform.dead_code.Clause]]
  local last = kept[#kept] --[[@as nvelope.transform.dead_code.Clause]]
  if first.truth == 'true' then
    unconditional(first, 'do', out)
  else
    if first.keyword.text == 'elseif' then put(out, first.keyword, 'if') end
    if last.truth == 'true' and last.condition then unconditional(last, 'else', out) end
  end

  local children = {}
  for _, clause in ipairs(kept) do
    if clause.truth == 'unknown' then children[#children + 1] = clause.condition end
    children[#children + 1] = clause.body
  end
  return children
end

--- @param tree nvelope.transform.Tree
--- @return nvelope.transform.Tree
return function(tree)
  --- @type nvelope.transform.Replacement[]
  local replacements = {}
  --- @type Visitor
  local visitor
  visitor = {
    IfStmt = function(node)
      for _, child in ipairs(fold_if(tree, node, replacements)) do
        parser.visit(child, visitor)
      end
      return 'skip'
    end,
    WhileStmt = function(node)
      if truth(tree, node.condition) ~= 'false' then return nil end
      put(replacements, node, REMOVED_STATEMENT)
      return 'skip'
    end,
  }
  parser.visit(tree.chunk, visitor)
  return tree:replace(replacements)
end
