local Parser = require 'nvelope.parser.parser'
local ast = require 'nvelope.parser.ast'
local doc = require 'nvelope.parser.doc'
local token_module = require 'nvelope.parser.token'
local Token, TokenKind = token_module.Token, token_module.TokenKind

local LINE, SOFT_LINE, HARD_LINE = doc.LINE, doc.SOFT_LINE, doc.HARD_LINE
local choice, group, indent, join = doc.choice, doc.group, doc.indent, doc.join

local WIDTH = 100

--------------------------------------------------------------------------------
-- Tokens and their comments
--------------------------------------------------------------------------------

---@param node Node
---@param pick 'first'|'last'
---@return Token
local function edge_token(node, pick)
  ---@type Token|Node
  local part = node
  while getmetatable(part) ~= Token do
    ---@type (Token|Node)[]
    local parts = {}
    ---@param child Token|Node
    local function add(child) parts[#parts + 1] = child end
    ast.each_part(part --[[@as Node]], add, add)
    part = parts[pick == 'first' and 1 or #parts] --[[@as Token|Node]]
  end
  return part
end

---@param comment Token
---@return Doc
local function print_comment(comment)
  if comment.kind == TokenKind.LongComment then return comment.text end
  return doc.line_comment((comment.text:gsub('%s+$', '')))
end

---The comments above a token, each on the line it had. The user's blank lines
---stay, but at most one in a row.
---@param token Token
---@param allow_blank_first boolean whether a blank line may come before all of it
---@return DocList comments
---@return DocList gap what separates the comments from the token itself
local function comments_above(token, allow_blank_first)
  local comments, line_breaks = {}, 0
  local function gap()
    local blank = line_breaks > 1 and (allow_blank_first or #comments > 0)
    if #comments == 0 then return blank and { HARD_LINE } or {} end
    if line_breaks == 0 then return { ' ' } end
    return blank and { HARD_LINE, HARD_LINE } or { HARD_LINE }
  end
  for _, trivia in ipairs(token.leading) do
    if trivia.kind == TokenKind.Newline then
      line_breaks = line_breaks + 1
    elseif trivia.kind ~= TokenKind.Whitespace and trivia.kind ~= TokenKind.Bom then
      comments[#comments + 1] = { gap(), print_comment(trivia) }
      line_breaks = 0
    end
  end
  return comments, gap()
end

---@param token Token
---@return Doc
local function comments_after(token)
  local out, space = {}, ''
  for _, trivia in ipairs(token.trailing) do
    if trivia.kind == TokenKind.Whitespace then
      space = ' '
    elseif trivia.kind == TokenKind.Comment then
      out[#out + 1] = print_comment(trivia)
    else
      out[#out + 1] = space .. trivia.text
      space = ''
    end
  end
  return out
end

---@param trivia Token[]
---@return boolean
local function has_comment(trivia)
  for _, item in ipairs(trivia) do
    if item.kind == TokenKind.Comment or item.kind == TokenKind.LongComment then return true end
  end
  return false
end

---@param token Token
---@param text string? printed in place of the token's own text
---@return Doc
local function print_token(token, text)
  text = text or token.text
  if not has_comment(token.leading) and not has_comment(token.trailing) then return text end
  local comments, gap = comments_above(token, false)
  return { comments, gap, text, comments_after(token) }
end

---Print a token that closes a block, whose leading comments belong to the block.
---@param token Token
---@return Doc
local function print_closer(token) return { token.text, comments_after(token) } end

---Print the comments above a node apart from it, so that their line breaks do not
---break the node's own groups. The node's first token no longer holds them.
---@param node Node
---@param allow_blank boolean whether a blank line may come before it
---@return Doc
local function take_comments_above(node, allow_blank)
  local token = edge_token(node, 'first')
  local comments, gap = comments_above(token, allow_blank)
  token.leading = {}
  return { comments, gap }
end

--------------------------------------------------------------------------------
-- Expressions
--------------------------------------------------------------------------------

---@type fun(node: Expression|TableField): Doc
local print_expression
---@type fun(block: Block, closer: Token): Doc?
local print_block

---Quote with `'`, unless that needs more escapes than `"`.
---@param text string
---@return string
local function requote(text)
  local content = text:sub(2, -2)
  local _, singles = content:gsub("'", '')
  local _, doubles = content:gsub('"', '')
  local quote = singles > doubles and '"' or "'"
  local escaped = content:gsub('\\?[%z\1-\255]', function(char)
    if char == quote then return '\\' .. quote end
    local escaped_quote = char:match '^\\(["\'])$'
    if escaped_quote and escaped_quote ~= quote then return escaped_quote end
  end)
  return quote .. escaped .. quote
end

---@param node { token: Token }
---@return Doc
local function print_atom(node)
  local token = node.token
  return print_token(token, token.kind == TokenKind.String and requote(token.text) or nil)
end

---@param tokens Token[]
---@return DocList
local function print_tokens(tokens)
  local out = {}
  for i, token in ipairs(tokens) do
    out[i] = print_token(token)
  end
  return out
end

---@param nodes Expression[]
---@param separators Token[]
---@return DocList items each with the separator that follows it
local function print_items(nodes, separators)
  local items = {}
  for i, node in ipairs(nodes) do
    items[i] = { print_expression(node), separators[i] and print_token(separators[i]) or '' }
  end
  return items
end

---@param node Expression
---@return integer? level equal for the operators that share a chain
local function binary_level(node)
  if node.kind ~= 'OperatorExpr' or not node.left or node.arguments then return nil end
  local operator = Parser.BINARY_OPERATORS[node.op --[[@as string]]]
  return operator and operator.left
end

---@param node Expression a binary operator application
---@param wrap fun(rest: Doc): Doc indents the lines after the first, or leaves them
---@return Doc inline
---@return Doc hung with each operator on a line of its own
---@return boolean must_hang
local function binary_layouts(node, wrap)
  local level = binary_level(node)
  ---@type DocList, DocList
  local operands, operators = {}, {}
  local must_hang = false
  ---@param part Expression
  local function flatten(part)
    ---@type OperatorExpr[]
    local chain = {}
    while binary_level(part) == level do
      chain[#chain + 1] = part --[[@as OperatorExpr]]
      part = part.left --[[@as Expression]]
    end
    operands[#operands + 1] = print_expression(part)
    for i = #chain, 1, -1 do
      local link = chain[i]
      local operator = link.op_tokens[1] --[[@as Token]]
      operators[#operators + 1] = print_token(operator)
      must_hang = must_hang or has_comment(operator.leading)
      flatten(link.right --[[@as Expression]])
    end
  end
  flatten(node)
  ---@type DocList
  local parts = {}
  for i, operator in ipairs(operators) do
    parts[i] = { operator, ' ', operands[i + 1] }
    must_hang = must_hang or doc.ends_in_comment { operands[i], operator }
  end
  local first = operands[1]
  local hung = { first, wrap { HARD_LINE, join(parts, HARD_LINE) } }
  return { first, ' ', join(parts, ' ') }, hung, must_hang
end

---@param rest Doc
---@return Doc
local function unindented(rest) return rest end

---Print an expression between two delimiters, such as `(` and `)`. When it does
---not fit, it goes on lines of its own, with each operator starting one.
---@param open Doc
---@param node Expression
---@param close Doc
---@param space string what separates it from the delimiters on one line
---@return Doc
local function print_delimited(open, node, close, space)
  local inline, hung, must_hang
  if binary_level(node) then
    inline, hung, must_hang = binary_layouts(node, unindented)
  else
    inline = print_expression(node)
    hung = inline
  end
  local expanded = { open, indent { HARD_LINE, hung }, HARD_LINE, close }
  if must_hang then return expanded end
  return choice { { open, space, inline, space, close }, expanded }
end

---@param node TableExpr
---@return Doc
local function print_table(node)
  local fields = {}
  for i, field in ipairs(node.fields) do
    local separator, is_last = node.fields_separators[i], i == #node.fields
    fields[i] = {
      take_comments_above(field, i > 1),
      print_expression(field),
      is_last and doc.if_broken ',' or ',',
      separator and { comments_above(separator, false), comments_after(separator) } or '',
    }
  end
  local dangling = comments_above(node.close, #fields > 0)
  if #fields == 0 and #dangling == 0 then
    return { print_token(node.open), print_closer(node.close) }
  end
  if #dangling > 0 then fields[#fields + 1] = dangling end
  local first = node.fields[1]
  local opened_by_user = first ~= nil and first.line ~= node.open.line
  return {
    group({
      print_token(node.open),
      indent { LINE, join(fields, LINE) },
      LINE,
      node.close.text,
    }, opened_by_user),
    comments_after(node.close),
  }
end

---@param open Token
---@param params NameExpr[]
---@param separators Token[]
---@param vararg Token?
---@param close Token
---@return Doc
local function print_params(open, params, separators, vararg, close)
  local items = print_items(params, separators)
  if vararg then items[#items + 1] = print_token(vararg) end
  return group {
    print_token(open),
    #items > 0 and { indent { SOFT_LINE, join(items, LINE) }, SOFT_LINE } or '',
    print_token(close),
  }
end

---@param node Node
---@return boolean
local function has_function(node)
  if node.kind == 'FunctionExpr' then return true end
  local found = false
  ast.each_child(node, function(child) found = found or has_function(child) end)
  return found
end

---@param node Node
---@return boolean
local function has_block_comment(node)
  local found = false
  ---@param token Token
  local function check_token(token) found = found or has_comment(token.trailing) end
  ---@param child Node
  local function check_node(child) found = found or has_block_comment(child) end
  ast.each_part(node, check_token, check_node)
  return found
end

---Whether a block is short enough in structure to go on its opener's line.
---@param block Block
---@return boolean
local function is_simple_block(block)
  local statement = block.body[1]
  if not statement or #block.body > 1 then return false end
  if has_block_comment(statement) then return false end
  if statement.kind == 'CallStmt' then return true end
  if statement.kind == 'BreakStmt' or statement.kind == 'ContinueStmt' then return true end
  if statement.kind == 'GotoStmt' then return true end
  if statement.kind == 'ReturnStmt' then return true end
  local targets = statement.kind == 'LocalStmt' and statement.names
    or statement.kind == 'AssignStmt' and statement.targets
  if not targets then return false end
  return #targets == 1 and #statement.values <= 1
end

---@param head Doc everything up to the parameters
---@param body FunctionBody
---@return Doc
local function print_function(head, body)
  local params =
    print_params(body.open, body.params, body.params_separators, body.vararg_token, body.close)
  local content = print_block(body.body, body.end_token)
  if not content then return { head, params, ' ', print_closer(body.end_token) } end
  local is_short = is_simple_block(body.body) and not has_function(body.body)
  return {
    group({ head, params, indent { LINE, content }, LINE, 'end' }, not is_short),
    comments_after(body.end_token),
  }
end

---Whether a call's parentheses can stay on the first and last line of `argument`.
---@param argument Expression
---@return boolean
local function can_hug(argument)
  return argument.kind == 'FunctionExpr' or argument.kind == 'TableExpr'
end

---The argument of a call that needs no parentheses, such as `f 'x'` or `f {}`.
---@param call OperatorExpr
---@return Expression?
local function bare_argument(call)
  local arguments = call.arguments --[[@as Expression[] ]]
  local argument = arguments[1]
  if not argument or arguments[2] or (call.op and call.op ~= '(') then return nil end
  if argument.kind ~= 'StringExpr' and argument.kind ~= 'TableExpr' then return nil end
  local open, close = call.op_tokens[1], call.close
  if open and has_comment(open.trailing) or close and has_comment(close.leading) then return nil end
  return argument
end

---@param call OperatorExpr
---@param is_followed boolean whether an index or another call follows
---@return Doc
local function print_arguments(call, is_followed)
  local call_arguments = call.arguments --[[@as Expression[] ]]
  local close = call.close
  local after = close and comments_after(close) or ''
  local bare = bare_argument(call)
  if bare and not is_followed then return { ' ', print_expression(bare), after } end

  if call.op == '?.' then
    return {
      print_tokens(call.op_tokens),
      print_expression(call_arguments[1] --[[@as Expression]]),
    }
  end
  ---@type Doc
  local open = #call.op_tokens > 0 and print_tokens(call.op_tokens) or '('
  local dangling = close and comments_above(close, false) or {}
  if #call_arguments == 0 and #dangling == 0 then return { open, ')', after } end

  ---@type DocList
  local arguments = {}
  local has_comments = #dangling > 0 or doc.ends_in_comment(open)
  local has_complex = false
  for i, argument in ipairs(call_arguments) do
    has_comments = has_comments or has_comment(edge_token(argument, 'first').leading)
    local above = take_comments_above(argument, false)
    local separator = call.arguments_separators and call.arguments_separators[i]
    local printed = print_expression(argument)
    arguments[i] = { above, printed, separator and print_token(separator) or '' }
    has_comments = has_comments or doc.ends_in_comment(arguments[i] --[[@as Doc]])
    local is_long_text = argument.kind == 'StringExpr' and argument.token.text:find '\n' ~= nil
    has_complex = has_complex or is_long_text or (doc.must_break(printed) and not can_hug(argument))
  end
  local lines = vim.list_extend(vim.list_slice(arguments), dangling) --[[@as DocList]]
  local expanded = {
    open,
    indent { HARD_LINE, join(lines, HARD_LINE) },
    HARD_LINE,
    ')',
    after,
  }
  if has_comments then return expanded end
  local hugged = { open, join(arguments, ' '), ')', after }
  local first = call_arguments[1] --[[@as Expression]]
  if #arguments == 1 and first.kind == 'TableExpr' then return hugged end
  if has_complex and #arguments > 1 then return expanded end
  return choice { hugged, expanded }
end

---@param node OperatorExpr an index
---@return Doc
local function print_index(node)
  local operator, right = print_tokens(node.op_tokens), node.right --[[@as Expression]]
  local key = print_expression(right)
  local close = node.close
  if not close then return { operator, key } end
  local is_long_string = edge_token(right, 'first').kind == TokenKind.LongString
  local space = is_long_string and ' ' or ''
  return { operator, space, key, space, print_token(close) }
end

---Print a base expression followed by indexes and calls. A chain of several
---calls that does not fit puts each call on its own line.
---@param node OperatorExpr
---@return Doc
local function print_suffixes(node)
  ---@type OperatorExpr[]
  local suffixes = {}
  ---@type Expression
  local base = node
  while base.kind == 'OperatorExpr' and base.left and not binary_level(base) do
    suffixes[#suffixes + 1] = base
    base = base.left
  end
  ---@type DocList
  local links = {}
  ---@type DocList
  local link = {}
  local must_hang = false
  local printed_base = print_expression(base)
  for i = #suffixes, 1, -1 do
    local suffix = suffixes[i]
    if suffix.arguments then
      local arguments = print_arguments(suffix, i > 1)
      if #link == 0 and #links > 0 then
        link = table.remove(links) --[[@as DocList]]
      end
      link[#link + 1] = arguments
      links[#links + 1] = link
      link = {}
      must_hang = must_hang or (i > 1 and doc.must_break(arguments))
    elseif #links == 0 and suffixes[i - 1] and not suffixes[i - 1].arguments then
      printed_base = { printed_base, print_index(suffix) }
    else
      link[#link + 1] = print_index(suffix)
    end
  end
  local inline = { printed_base, links, link }
  if #links < 2 then return inline end

  local first_suffix = suffixes[#suffixes] --[[@as OperatorExpr]]
  local name = base.kind == 'NameExpr' and base.name.text or nil
  local is_short_name = name ~= nil and (name:find '^%u' ~= nil or #name <= 2)
  local keeps_first = is_short_name or first_suffix.arguments ~= nil
  local head = keeps_first and { printed_base, links[1] } or printed_base
  local lines = vim.list_slice(links, keeps_first and 2 or 1) --[[@as DocList]]
  if #link > 0 then lines[#lines + 1] = link end
  local hung = { head, indent { HARD_LINE, join(lines, HARD_LINE) } }
  if must_hang and #links > 2 then return hung end
  return choice { inline, hung }
end

---@class ExpressionPrinters
---@field NameExpr fun(node: NameExpr): Doc
---@field NumberExpr fun(node: NumberExpr): Doc
---@field StringExpr fun(node: StringExpr): Doc
---@field NilExpr fun(node: NilExpr): Doc
---@field BooleanExpr fun(node: BooleanExpr): Doc
---@field VarargExpr fun(node: VarargExpr): Doc
---@field TableExpr fun(node: TableExpr): Doc
---@field ParenExpr fun(node: ParenExpr): Doc
---@field FunctionExpr fun(node: FunctionExpr): Doc
---@field ArrowFunctionExpr fun(node: ArrowFunctionExpr): Doc
---@field ConditionalExpr fun(node: ConditionalExpr): Doc
---@field OperatorExpr fun(node: OperatorExpr): Doc
---@field TableField fun(node: TableField): Doc

---@type ExpressionPrinters
local EXPRESSIONS = {
  NameExpr = function(node) return print_token(node.name) end,
  NumberExpr = print_atom,
  StringExpr = print_atom,
  NilExpr = print_atom,
  BooleanExpr = print_atom,
  VarargExpr = print_atom,
  TableExpr = print_table,

  ParenExpr = function(node)
    local open, close = print_token(node.open), print_token(node.close)
    if binary_level(node.expression) then
      return print_delimited(open, node.expression, close, '')
    end
    return { open, print_expression(node.expression), close }
  end,

  FunctionExpr = function(node) return print_function(print_token(node.keyword), node.body) end,

  ArrowFunctionExpr = function(node)
    local items = print_items(node.params, node.params_separators)
    if node.vararg_token then items[#items + 1] = print_token(node.vararg_token) end
    local head = {
      node.open and print_token(node.open) or '',
      join(items, ' '),
      node.close and print_token(node.close) or '',
      ' ',
      print_token(node.arrow_token),
      ' ',
    }
    if node.body.kind ~= 'Block' then return { head, print_expression(node.body) } end
    local end_token = assert(node.end_token)
    local content = print_block(node.body, end_token)
    return {
      head,
      print_token(assert(node.do_token)),
      content and { indent { HARD_LINE, content }, HARD_LINE } or ' ',
      print_closer(end_token),
    }
  end,

  ConditionalExpr = function(node)
    return group {
      print_expression(node.condition),
      indent {
        { LINE, print_token(node.question_token), ' ', print_expression(node.consequent) },
        { LINE, print_token(node.colon_token), ' ', print_expression(node.alternate) },
      },
    }
  end,

  OperatorExpr = function(node)
    if binary_level(node) then
      local inline, hung, must_hang = binary_layouts(node, indent)
      return must_hang and hung or choice { inline, hung }
    end
    if node.left then return print_suffixes(node) end
    local operator, operand = assert(node.op_tokens[1]), assert(node.right)
    local is_word = operator.kind == TokenKind.Not
    local is_double_minus = operator.text == '-'
      and edge_token(operand, 'first').kind == TokenKind.Minus
    local space = (is_word or is_double_minus) and ' ' or ''
    return { print_token(operator), space, print_expression(operand) }
  end,

  TableField = function(node)
    if node.style == 'positional' then return print_expression(node.value) end
    local key = print_expression(node.key)
    if node.style == 'indexed' then
      local is_long_string = edge_token(node.key, 'first').kind == TokenKind.LongString
      local space = is_long_string and ' ' or ''
      key = { print_token(assert(node.open)), space, key, space, print_token(assert(node.close)) }
    end
    return { key, ' ', print_token(assert(node.equal_token)), ' ', print_expression(node.value) }
  end,
}

function print_expression(node)
  local print_kind =
    assert(EXPRESSIONS[node.kind], node.kind) --[[@as fun(node: Expression|TableField): Doc]]
  return print_kind(node)
end

--------------------------------------------------------------------------------
-- Statements
--------------------------------------------------------------------------------

---Whether `value` is better broken in place than moved to the line after its `=`.
---@param value Expression
---@return boolean
local function stays_inline(value)
  if value.kind == 'FunctionExpr' or binary_level(value) then return true end
  if value.kind ~= 'OperatorExpr' or not value.arguments then return false end
  local callee = value.left --[[@as OperatorExpr]]
  local target = callee.left --[[@as OperatorExpr?]]
  local is_chain = target ~= nil and target.kind == 'OperatorExpr' and target.arguments ~= nil
  if is_chain then return true end
  for _, argument in ipairs(value.arguments) do
    if argument.kind == 'FunctionExpr' then return true end
  end
  return false
end

---@param values Expression[]
---@param separators Token[]
---@return Doc values printed after an `=`
local function print_assigned(values, separators)
  local items = print_items(values, separators)
  local on_one_line = join(items, ' ')
  local inline, next_line = { ' ', on_one_line }, indent { HARD_LINE, on_one_line }
  if #values > 1 then
    return choice { inline, next_line, indent { HARD_LINE, join(items, HARD_LINE) } }
  end
  local value = values[1] --[[@as Expression]]
  if doc.must_break(inline) or stays_inline(value) then return inline end
  return choice { inline, next_line, inline }
end

---@param block Block
---@param closer Token
---@return Doc body with the line break that starts each line, up to `closer`
local function print_body(block, closer)
  local content = print_block(block, closer)
  return { content and indent { HARD_LINE, content } or '', HARD_LINE }
end

---@param items Expression[]
---@param separators Token[]
---@return Doc
local function print_list(items, separators) return join(print_items(items, separators), ' ') end

---@class StatementPrinters
---@field LocalStmt fun(node: LocalStmt): Doc
---@field LocalFunctionStmt fun(node: LocalFunctionStmt): Doc
---@field FunctionStmt fun(node: FunctionStmt): Doc
---@field AssignStmt fun(node: AssignStmt): Doc
---@field CompoundAssignStmt fun(node: CompoundAssignStmt): Doc
---@field CallStmt fun(node: CallStmt): Doc
---@field DoStmt fun(node: DoStmt): Doc
---@field WhileStmt fun(node: WhileStmt): Doc
---@field RepeatStmt fun(node: RepeatStmt): Doc
---@field IfStmt fun(node: IfStmt): Doc
---@field NumericForStmt fun(node: NumericForStmt): Doc
---@field GenericForStmt fun(node: GenericForStmt): Doc
---@field ReturnStmt fun(node: ReturnStmt): Doc
---@field BreakStmt fun(node: BreakStmt): Doc
---@field ContinueStmt fun(node: ContinueStmt): Doc
---@field GotoStmt fun(node: GotoStmt): Doc
---@field LabelStmt fun(node: LabelStmt): Doc

---@type StatementPrinters
local STATEMENTS = {
  LocalStmt = function(node)
    local names = { print_token(node.keyword), ' ', print_list(node.names, node.names_separators) }
    if not node.equal_token then return names end
    return {
      names,
      ' ',
      print_token(node.equal_token),
      print_assigned(node.values, node.values_separators),
    }
  end,

  LocalFunctionStmt = function(node)
    local head = {
      print_token(node.keyword),
      ' ',
      print_token(node.function_token),
      ' ',
      print_expression(node.name),
    }
    return print_function(head, node.body)
  end,

  FunctionStmt = function(node)
    return print_function(
      { print_token(node.keyword), ' ', print_expression(node.target) },
      node.body
    )
  end,

  AssignStmt = function(node)
    return {
      print_list(node.targets, node.targets_separators),
      ' ',
      print_token(node.equal_token),
      print_assigned(node.values, node.values_separators),
    }
  end,

  CompoundAssignStmt = function(node)
    return {
      print_expression(node.target),
      ' ',
      print_token(assert(node.op_tokens[1])),
      print_assigned({ node.value }, {}),
    }
  end,

  CallStmt = function(node) return print_expression(node.expression) end,

  DoStmt = function(node)
    return {
      print_token(node.keyword),
      print_body(node.body, node.end_token),
      print_closer(node.end_token),
    }
  end,

  WhileStmt = function(node)
    return {
      print_delimited(print_token(node.keyword), node.condition, print_token(node.do_token), ' '),
      print_body(node.body, node.end_token),
      print_closer(node.end_token),
    }
  end,

  RepeatStmt = function(node)
    return {
      print_token(node.keyword),
      print_body(node.body, node.until_token),
      print_closer(node.until_token),
      ' ',
      print_expression(node.condition),
    }
  end,

  IfStmt = function(node)
    local first = assert(node.clauses[1])
    ---@param clause IfClause
    ---@param keyword Doc
    ---@return Doc
    local function print_head(clause, keyword)
      return print_delimited(keyword, clause.condition, print_token(clause.then_token), ' ')
    end
    local head = print_head(first, print_token(first.keyword))
    if #node.clauses == 1 and not node.else_token and is_simple_block(first.body) then
      return {
        group {
          head,
          indent { LINE, print_block(first.body, node.end_token) or '' },
          LINE,
          node.end_token.text,
        },
        comments_after(node.end_token),
      }
    end
    local out = {}
    for i, clause in ipairs(node.clauses) do
      local next_clause = node.clauses[i + 1]
      local closer = next_clause and next_clause.keyword or node.else_token or node.end_token
      out[#out + 1] = i == 1 and head or print_head(clause, print_closer(clause.keyword))
      out[#out + 1] = print_body(clause.body, closer)
    end
    if node.else_token then
      out[#out + 1] = print_closer(node.else_token)
      out[#out + 1] = print_body(assert(node.else_body), node.end_token)
    end
    out[#out + 1] = print_closer(node.end_token)
    return out
  end,

  NumericForStmt = function(node)
    return {
      print_token(node.keyword),
      ' ',
      print_expression(node.name),
      ' ',
      print_token(node.equal_token),
      ' ',
      print_expression(node.from),
      print_token(node.comma),
      ' ',
      print_expression(node.to),
      node.step and { print_token(assert(node.step_comma)), ' ', print_expression(node.step) }
        or '',
      ' ',
      print_token(node.do_token),
      print_body(node.body, node.end_token),
      print_closer(node.end_token),
    }
  end,

  GenericForStmt = function(node)
    return {
      print_token(node.keyword),
      ' ',
      print_list(node.names, node.names_separators),
      ' ',
      print_token(node.in_token),
      ' ',
      print_list(node.values, node.values_separators),
      ' ',
      print_token(node.do_token),
      print_body(node.body, node.end_token),
      print_closer(node.end_token),
    }
  end,

  ReturnStmt = function(node)
    if #node.values == 0 then return print_token(node.keyword) end
    local items = print_items(node.values, node.values_separators)
    local on_one_line = join(items, ' ')
    local values = #items == 1 and on_one_line
      or choice { on_one_line, indent { join(items, HARD_LINE) } }
    return { print_token(node.keyword), ' ', values }
  end,

  BreakStmt = function(node) return print_token(node.keyword) end,
  ContinueStmt = function(node) return print_token(node.keyword) end,

  GotoStmt = function(node)
    return { print_token(node.keyword), ' ', print_expression(node.label) }
  end,

  LabelStmt = function(node)
    return { print_token(node.open), print_expression(node.name), print_token(node.close) }
  end,
}

---The marker is stylua's, so that both formatters leave the same code alone.
---@param token Token the first token of a statement
---@return boolean
local function is_ignored(token)
  for _, trivia in ipairs(token.leading) do
    if trivia.text:find '^%-%-%s*stylua: ignore%s*$' then return true end
  end
  return false
end

---@param statement Statement
---@param allow_blank boolean whether a blank line may come before it
---@return Doc
local function print_statement(statement, allow_blank)
  local first = edge_token(statement, 'first')
  local ignored = is_ignored(first)
  local above = take_comments_above(statement, allow_blank)
  if not ignored then
    local print_kind =
      assert(STATEMENTS[statement.kind], statement.kind) --[[@as fun(node: Statement): Doc]]
    return { above, print_kind(statement) }
  end
  return {
    above,
    first.source:sub(statement.start, statement.stop),
    comments_after(edge_token(statement, 'last')),
  }
end

---@param statement Statement
---@return string? name the local that a plain `local name = require 'module'` declares
local function required_name(statement)
  if statement.kind ~= 'LocalStmt' then return nil end
  local declaration = statement
  local name, call = declaration.names[1], declaration.values[1]
  if not name or not call or declaration.names[2] or declaration.values[2] then return nil end
  if call.kind ~= 'OperatorExpr' or not call.arguments then return nil end
  local callee = call.left --[[@as NameExpr]]
  if callee.kind ~= 'NameExpr' or callee.name.text ~= 'require' then return nil end
  return name.name.text
end

---Sort each run of adjacent `require` statements by the name it declares. A
---blank line or a comment starts a new run, and stays where it is.
---@param statements Statement[]
local function sort_requires(statements)
  ---@param first integer
  ---@param last integer
  local function sort_run(first, last)
    local run = vim.list_slice(statements, first, last)
    local above = edge_token(statements[first] --[[@as Statement]], 'first').leading
    table.sort(run, function(a, b)
      local a_name, b_name = assert(required_name(a)), assert(required_name(b))
      if a_name == b_name then return a.start < b.start end
      return a_name < b_name
    end)
    for i, statement in ipairs(run) do
      statements[first + i - 1] = statement
      edge_token(statement, 'first').leading = i == 1 and above or {}
    end
  end
  local run_start
  for i, statement in ipairs(statements) do
    local comments, gap = comments_above(edge_token(statement, 'first'), true)
    local starts_run = #comments > 0 or #gap > 0
    if run_start and (starts_run or not required_name(statement)) then
      sort_run(run_start, i - 1)
      run_start = nil
    end
    if required_name(statement) then run_start = run_start or i end
  end
  if run_start then sort_run(run_start, #statements) end
end

---Print the statements and comments of a block, without the lines around it.
---@param block Block
---@param closer Token the token after the block
---@return Doc? content nil when the block is empty
function print_block(block, closer)
  ---@type DocList
  local lines = {}
  ---@type integer? the line of the statement before a semicolon
  local separated
  for i, statement in ipairs(block.body) do
    if statement.kind == 'EmptyStmt' then
      local previous, semicolon = block.body[i - 1], statement.semicolon
      if previous and previous.kind ~= 'EmptyStmt' then separated = #lines end
      local comments = comments_above(semicolon, #lines > 0)
      if #comments > 0 then lines[#lines + 1] = comments end
      local last = math.max(#lines, 1)
      lines[last] = { lines[last] or '', comments_after(semicolon) }
    else
      -- Without its semicolon, `a = b; (f)()` would call `b`.
      if separated and edge_token(statement, 'first').kind == TokenKind.LParen then
        lines[separated] = { lines[separated], ';' }
      end
      separated = nil
      lines[#lines + 1] = print_statement(statement, #lines > 0)
    end
  end
  local dangling = comments_above(closer, #lines > 0)
  if #dangling > 0 then lines[#lines + 1] = dangling end
  if #lines == 0 then return nil end
  return join(lines, HARD_LINE)
end

---@param source string
---@return string
local function pretty_once(source)
  local parser = Parser.new(source)
  local chunk = parser:chunk()
  local first_error = parser.errors[1]
  if first_error then
    local message = ('%d:%d: %s'):format(first_error.line, first_error.column, first_error.message)
    error(message, 0)
  end
  sort_requires(chunk.body.body)
  local content = print_block(chunk.body, chunk.eof)
  return content and doc.render({ content, HARD_LINE }, WIDTH) or ''
end

local MAX_PASSES = 10

---Lay out `source` anew. Only comments, blank lines, and tables that the user
---opened on a line of their own carry over from the source's own layout. Raises
---`<line>:<column>: <message>` on a syntax error.
---
---A table that one pass breaks counts as opened in the next, which can change
---the lines around it, so passes repeat until the text stays the same.
---@param source string
---@return string
local function pretty(source)
  for _ = 1, MAX_PASSES do
    local printed = pretty_once(source)
    if printed == source then return printed end
    source = printed
  end
  error('the layout does not settle', 0)
end

return pretty
