local Lexer = require 'nvelope.parser.lexer'
local ast = require 'nvelope.parser.ast'
local token_module = require 'nvelope.parser.token'

local Token, TokenKind = token_module.Token, token_module.TokenKind

---A recursive-descent parser for LuaJIT plus its nightly extensions. Statements
---and expressions share one lexer and one diagnostic list, so every method sees
---the same token stream and reports into the same result.
---@class Parser
---@field lexer Lexer
---@field errors Diagnostic[]
---@field BINARY_OPERATORS table<string, BinaryOperator?>
---@field UNARY_BINDING_POWER integer
local Parser = {}
Parser.__index = Parser

---@param source string
---@return Parser
function Parser.new(source)
  return setmetatable({ lexer = Lexer.new(source), errors = {} }, Parser)
end

--------------------------------------------------------------------------------
-- Errors and recovery
--------------------------------------------------------------------------------

---A syntax error raised inside a parser method. Block parsing catches it at
---each statement and records a Diagnostic, so one bad line does not discard the
---rest of the block.
---@class ParseError
---@field token Token
---@field message string
local ParseError = {}

---@class Diagnostic
---@field start integer
---@field stop integer
---@field line integer
---@field column integer
---@field end_line integer
---@field end_column integer
---@field message string

---Kinds that close the block currently being parsed.
---@type table<string, boolean>
local BLOCK_TERMINATORS = {
  [TokenKind.End] = true,
  [TokenKind.Else] = true,
  [TokenKind.Elseif] = true,
  [TokenKind.Until] = true,
  [TokenKind.EOF] = true,
}

---Kinds that can begin a statement. Recovery uses them together with a line
---change, because Lua treats newlines as whitespace and a token alone is a weak
---signal that the previous statement is really over.
---@type table<string, boolean>
local STATEMENT_STARTERS = {
  [TokenKind.Local] = true,
  [TokenKind.Function] = true,
  [TokenKind.If] = true,
  [TokenKind.For] = true,
  [TokenKind.While] = true,
  [TokenKind.Repeat] = true,
  [TokenKind.Do] = true,
  [TokenKind.Return] = true,
  [TokenKind.Break] = true,
  [TokenKind.DoubleColon] = true,
  [TokenKind.Semicolon] = true,
  [TokenKind.Name] = true,
  [TokenKind.LParen] = true,
}

---Raise a syntax error without recording it; `statement_or_recover` records it.
---The `any` return keeps callers type-checking even though control never
---actually comes back.
---@param token Token
---@param message string
---@return never
local function fail(token, message)
  error(setmetatable({ token = token, message = message }, ParseError), 0)
end

---Record an error. Only the first one at a token counts, because the others
---follow from it: in `print(foo.` the name and the `)` are missing at one place.
---@param token Token
---@param message string
---@return nil
function Parser:report(token, message)
  if self:is_stuck_at(token) then return end
  self.errors[#self.errors + 1] = {
    start = token.start,
    stop = token.stop,
    line = token.line,
    column = token.column,
    end_line = token.end_line,
    end_column = token.end_column,
    message = message,
  }
end

---Whether the last error is about `token`.
---@param token Token
---@return boolean
function Parser:is_stuck_at(token)
  local last = self.errors[#self.errors]
  return last ~= nil and last.start == token.start
end

---Whether the next token is on a later line than the last one.
---@return boolean
function Parser:is_at_line_end()
  local last = self.lexer.last_token
  return last ~= nil and self:peek().line > last.end_line
end

---Skip tokens until the enclosing block ends or a statement starts on a later
---line than the error. The first token is skipped when the statement read none,
---which guarantees progress.
---@param first Token the first token of the statement with the error
---@return nil
function Parser:synchronize(first)
  local token = self:peek()
  if BLOCK_TERMINATORS[token.kind] then return end
  local has_read = token.start > first.start
  if has_read and self:is_at_line_end() and STATEMENT_STARTERS[token.kind] then return end
  local line = token.line
  self:next()

  while true do
    token = self:peek()
    if BLOCK_TERMINATORS[token.kind] then return end
    if token.line > line and STATEMENT_STARTERS[token.kind] then return end
    self:next()
  end
end

---Parse one statement. A syntax error is recorded instead of raised, and
---parsing resumes at the next plausible statement. The result is nil for a
---statement of which nothing could be kept.
---@return Statement?
---@return boolean? is_broken whether parsing stopped at an error
function Parser:statement_or_recover()
  local semicolon = self:accept(TokenKind.Semicolon)
  if semicolon then return ast.EmptyStmt { semicolon = semicolon } end

  local first = self:peek()
  local ok, result = pcall(self.statement, self)
  if not ok then
    if getmetatable(result) ~= ParseError then error(result, 0) end
    self:report(result.token, result.message)
  end
  if ok and not self:is_stuck_at(self:peek()) then return result end
  self:synchronize(first)
  return ok and result or nil, true
end

--------------------------------------------------------------------------------
-- Tokens
--------------------------------------------------------------------------------

---@return Token
function Parser:peek() return self.lexer:peek() end

---@return Token
function Parser:next() return self.lexer:next() end

---Consume the next token if it has `kind`.
---@param kind TokenKind
---@return Token?
function Parser:accept(kind)
  if self:peek().kind == kind then return self:next() end
  return nil
end

---Consume a token of `kind`. When another one is there, report it and return an
---empty token, so that the tree keeps what comes before. An example is `print(foo.`,
---which gives a call whose argument is a field without a name. A custom message
---wins over the default, which names both the expectation and what was found.
---@param kind TokenKind
---@param message? string
---@return Token
function Parser:expect(kind, message)
  local token = self:peek()
  if token.kind == kind then return self:next() end
  local found = token.kind == TokenKind.EOF and 'end of file' or ("'%s'"):format(token.text)
  self:report(token, message or ('expected %s, got %s'):format(kind, found))
  return self:missing(kind)
end

---An empty token right after the last one.
---@param kind TokenKind
---@return Token
function Parser:missing(kind)
  local last = self.lexer.last_token or self:peek()
  return setmetatable({
    kind = kind,
    start = last.stop + 1,
    stop = last.stop,
    line = last.end_line,
    column = last.end_column,
    end_line = last.end_line,
    end_column = last.end_column,
    text = '',
    source = last.source,
    leading = {},
    trailing = {},
  }, Token)
end

---@param token Token
---@return boolean
local function is_missing(token) return token.stop < token.start and token.kind ~= TokenKind.EOF end

---Return the token kind after the current token without consuming anything.
---@return TokenKind
function Parser:lookahead_kind()
  local state = self.lexer:save()
  self:next()
  local kind = self:peek().kind
  self.lexer:restore(state)
  return kind
end

--------------------------------------------------------------------------------
-- Blocks
--------------------------------------------------------------------------------

---LuaJIT requires these to be the last statement in a block.
---@type table<string, boolean>
local LAST_STATEMENTS = { ReturnStmt = true, BreakStmt = true, ContinueStmt = true }

---Parse a whole chunk. `block_into` stops at any block terminator, so a stray
---`end` or `else` at the top level is reported and skipped here, then parsing
---resumes.
---@return Chunk
function Parser:chunk()
  local statements = {}
  self:block_into(statements)
  while self:peek().kind ~= TokenKind.EOF do
    local stray = self:next()
    self:report(stray, ("unexpected '%s'"):format(stray.text))
    self:block_into(statements)
  end

  -- An empty chunk anchors on its first trivia token, if any, so the chunk
  -- still spans the source it consumed.
  local eof = self:peek()
  return ast.Chunk { body = ast.Block({ body = statements }, eof.leading[1] or eof), eof = eof }
end

---Parse statements into `body` until a block terminator.
---@param body Statement[]
---@return nil
function Parser:block_into(body)
  while not BLOCK_TERMINATORS[self:peek().kind] do
    local statement, is_broken = self:statement_or_recover()
    if statement then body[#body + 1] = statement end

    -- LuaJIT accepts semicolons after the last statement, and they stay in the
    -- block as empty statements. Anything else there is an error, but it still
    -- belongs to the block, as when someone writes below the `return` of a module.
    if statement and not is_broken and LAST_STATEMENTS[statement.kind] then
      while self:peek().kind == TokenKind.Semicolon do
        body[#body + 1] = ast.EmptyStmt { semicolon = self:next() }
      end
      local token = self:peek()
      if not BLOCK_TERMINATORS[token.kind] then
        self:report(
          token,
          ("unexpected '%s' after the last statement of a block"):format(token.text)
        )
      end
    end
  end
end

---@return Block
function Parser:block()
  local first_token = self:peek()
  local body = {}
  self:block_into(body)
  return ast.Block({ body = body }, first_token)
end

---Parse the block after `opening`, such as a `then`. When a line ends before its
---`then`, someone still writes that line, so what follows is not its block.
---@param opening Token
---@return Block
---@return boolean is_written
function Parser:block_after(opening)
  if is_missing(opening) and self:is_at_line_end() then
    return ast.Block({ body = {} }, opening), false
  end
  return self:block(), true
end

---Parse the block after `opening`, and the `end` that closes it.
---@param opening Token
---@param message string for a missing `end`
---@return Block
---@return Token end_token
function Parser:closed_block(opening, message)
  local block, is_written = self:block_after(opening)
  return block, is_written and self:expect(TokenKind.End, message) or self:missing(TokenKind.End)
end

--------------------------------------------------------------------------------
-- Statements
--------------------------------------------------------------------------------

---Compound assignment operators and the binary operator each applies,
---mirroring `parse_compound` in LuaJIT. `~=` is listed because at statement
---level it is xor assignment, not not-equal.
---@type table<string, CompoundAssignOp?>
local COMPOUND_ASSIGN = {
  [TokenKind.PlusEqual] = '+',
  [TokenKind.MinusEqual] = '-',
  [TokenKind.StarEqual] = '*',
  [TokenKind.SlashEqual] = '/',
  [TokenKind.PercentEqual] = '%',
  [TokenKind.AmpersandEqual] = '&',
  [TokenKind.PipeEqual] = '|',
  [TokenKind.NotEqual] = '~',
  [TokenKind.ShiftLeftEqual] = '<<',
  [TokenKind.ShiftRightEqual] = '>>',
  [TokenKind.ShiftArithRightEqual] = '~>>',
  [TokenKind.ConcatEqual] = '..',
}

---Operators that index their left operand. A `:` access is included because it
---is the callee of a method call, and a method call is the only place Lua has
---one.
---@type table<string, boolean>
local INDEX_OPERATORS = {
  ['.'] = true,
  ['?.'] = true,
  ['['] = true,
  ['?.['] = true,
  [':'] = true,
  ['?.:'] = true,
}

---Calls are the only operator expressions with an argument list. Sugar calls
---such as `f "x"` have no `op` at all.
---@param node BaseNode
---@return boolean
local function is_call(node)
  return node.kind == 'OperatorExpr' and (node --[[@as OperatorExpr]]).arguments ~= nil
end

---@param node BaseNode
---@return boolean
local function is_index(node)
  if node.kind ~= 'OperatorExpr' then return false end
  local operator = (node --[[@as OperatorExpr]]).op
  return operator ~= nil and INDEX_OPERATORS[operator] == true
end

---Only these nodes may be indexed, called, or navigated. A literal or table
---constructor needs parentheses first, so `{}[1]` is a syntax error while
---`({})[1]` is not.
---@param node BaseNode
---@return boolean
local function is_prefix_expression(node)
  if node.kind == 'NameExpr' or node.kind == 'ParenExpr' then return true end
  return is_index(node) or is_call(node)
end

---@param node BaseNode
---@return boolean
local function is_assignable(node) return node.kind == 'NameExpr' or is_index(node) end

---A `?.` short-circuits the rest of the chain after it, so an access is
---guarded when it, or any access below it in the chain, starts with `?.`. A
---parenthesized expression ends the chain, because `(a?.b).c` indexes the
---parenthesized result unconditionally.
---@param node Expression
---@return boolean
local function is_guarded(node)
  while is_index(node) or is_call(node) do
    local operator = (node --[[@as OperatorExpr]]).op
    if operator and operator:sub(1, 2) == '?.' then return true end
    local left = (node --[[@as OperatorExpr]]).left
    if not left then return false end
    node = left
  end
  return false
end

---@return Statement
function Parser:statement()
  local token = self:peek()
  local kind = token.kind

  if kind == TokenKind.Local then return self:local_statement(self:next()) end
  if kind == TokenKind.Function then return self:function_statement() end
  if kind == TokenKind.If then return self:if_statement() end
  if kind == TokenKind.While then return self:while_statement() end
  if kind == TokenKind.Repeat then return self:repeat_statement() end
  if kind == TokenKind.For then return self:for_statement() end
  if kind == TokenKind.Do then return self:do_statement() end
  if kind == TokenKind.Return then return self:return_statement() end
  if kind == TokenKind.Break then return self:jump_statement 'BreakStmt' end
  if kind == TokenKind.DoubleColon then return self:label_statement() end
  if kind == TokenKind.LParen then return self:expression_statement() end
  if kind ~= TokenKind.Name then return fail(token, ("unexpected '%s'"):format(token.text)) end

  -- LuaJIT's soft keywords lex as Names, so `local goto = 1` and `continue()`
  -- stay legal. Each one becomes a keyword only when the following token
  -- could not continue an expression statement.
  if token.text == 'goto' and self:lookahead_kind() == TokenKind.Name then
    return self:goto_statement()
  end
  if token.text == 'const' then
    local next_kind = self:lookahead_kind()
    if next_kind == TokenKind.Name or next_kind == TokenKind.Function then
      return self:local_statement(self:next())
    end
  end
  if token.text == 'continue' then
    local next_kind = self:lookahead_kind()
    if next_kind == TokenKind.Semicolon or BLOCK_TERMINATORS[next_kind] then
      return self:jump_statement 'ContinueStmt'
    end
  end
  return self:expression_statement()
end

---@return GotoStmt
function Parser:goto_statement()
  local keyword = self:next()
  local name_token = self:expect(TokenKind.Name, "expected a label name after 'goto'")
  return ast.GotoStmt { keyword = keyword, label = ast.NameExpr { name = name_token } }
end

---@return LabelStmt
function Parser:label_statement()
  local open = self:next()
  local name_token = self:expect(TokenKind.Name, 'expected a label name')
  local close = self:expect(TokenKind.DoubleColon, "expected '::' after the label name")
  return ast.LabelStmt { open = open, name = ast.NameExpr { name = name_token }, close = close }
end

---Parse `, name` repetitions after `first`.
---@param first NameExpr
---@param message string
---@return NameExpr[] names
---@return Token[] separators
function Parser:name_list(first, message)
  local names, separators = { first }, {}
  while self:peek().kind == TokenKind.Comma do
    separators[#separators + 1] = self:next()
    names[#names + 1] = ast.NameExpr { name = self:expect(TokenKind.Name, message) }
  end
  return names, separators
end

---`local` and `const` declarations share one grammar; `keyword` is whichever
---one introduced it.
---@param keyword Token
---@return LocalStmt|LocalFunctionStmt
function Parser:local_statement(keyword)
  local function_token = self:accept(TokenKind.Function)
  if function_token then
    local name_token =
      self:expect(TokenKind.Name, ("expected a name after '%s function'"):format(keyword.text))
    local body = self:function_body()
    return ast.LocalFunctionStmt {
      keyword = keyword,
      function_token = function_token,
      name = ast.NameExpr { name = name_token },
      body = body,
    }
  end

  local first_message = ("expected a name after '%s'"):format(keyword.text)
  local first = ast.NameExpr { name = self:expect(TokenKind.Name, first_message) }
  local names, names_separators = self:name_list(first, 'expected a name')
  local equal_token = self:accept(TokenKind.Equal)
  local values, values_separators = self:optional_expr_list(equal_token ~= nil)

  return ast.LocalStmt {
    keyword = keyword,
    names = names,
    names_separators = names_separators,
    equal_token = equal_token,
    values = values,
    values_separators = values_separators,
  }
end

---@return FunctionStmt
function Parser:function_statement()
  local keyword = self:next()
  local name_token = self:expect(TokenKind.Name, 'expected a function name')
  ---@type NameExpr|FieldExpr
  local target = ast.NameExpr { name = name_token }

  while self:peek().kind == TokenKind.Dot do
    target = self:field(target, '.', { self:next() }, "expected a field name after '.'")
  end

  local colon = self:accept(TokenKind.Colon)
  if colon then target = self:field(target, ':', { colon }, "expected a method name after ':'") end

  local body = self:function_body()
  return ast.FunctionStmt {
    keyword = keyword,
    target = target,
    is_method = colon ~= nil,
    body = body,
  }
end

---@return DoStmt
function Parser:do_statement()
  local keyword = self:next()
  local body = self:block()
  local end_token = self:expect(TokenKind.End, "expected 'end' to close the do block")
  return ast.DoStmt { keyword = keyword, body = body, end_token = end_token }
end

---@return WhileStmt
function Parser:while_statement()
  local keyword = self:next()
  local condition = self:expression()
  local do_token = self:expect(TokenKind.Do, "expected 'do' after the condition")
  local body, end_token = self:closed_block(do_token, "expected 'end' to close the while loop")
  return ast.WhileStmt {
    keyword = keyword,
    condition = condition,
    do_token = do_token,
    body = body,
    end_token = end_token,
  }
end

---@return RepeatStmt
function Parser:repeat_statement()
  local keyword = self:next()
  local body = self:block()
  local until_token = self:expect(TokenKind.Until, "expected 'until' to close the repeat loop")
  local condition = is_missing(until_token) and ast.NilExpr { token = self:missing(TokenKind.Nil) }
    or self:expression()
  return ast.RepeatStmt {
    keyword = keyword,
    body = body,
    until_token = until_token,
    condition = condition,
  }
end

---Parse one `if`/`elseif` clause after its keyword.
---@param keyword Token
---@return IfClause
---@return boolean is_written whether its block follows
function Parser:if_clause(keyword)
  local condition = self:expression()
  local then_token = self:expect(TokenKind.Then, "expected 'then' after the condition")
  local body, is_written = self:block_after(then_token)
  local clause = ast.IfClause {
    keyword = keyword,
    condition = condition,
    then_token = then_token,
    body = body,
  }
  return clause, is_written
end

---@return IfStmt
function Parser:if_statement()
  local clause, is_written = self:if_clause(self:next())
  local clauses = { clause }
  if not is_written then
    return ast.IfStmt { clauses = clauses, end_token = self:missing(TokenKind.End) }
  end
  while self:peek().kind == TokenKind.Elseif do
    clauses[#clauses + 1] = self:if_clause(self:next())
  end

  local else_token = self:accept(TokenKind.Else)
  local else_body = else_token and self:block() or nil
  local end_token = self:expect(TokenKind.End, "expected 'end' to close the if")
  return ast.IfStmt {
    clauses = clauses,
    else_token = else_token,
    else_body = else_body,
    end_token = end_token,
  }
end

---@return NumericForStmt|GenericForStmt
function Parser:for_statement()
  local keyword = self:next()
  local first_name = ast.NameExpr { name = self:expect(TokenKind.Name, 'expected a loop variable') }
  if self:peek().kind == TokenKind.Equal then return self:numeric_for(keyword, first_name) end
  return self:generic_for(keyword, first_name)
end

---@param keyword Token
---@param name NameExpr
---@return NumericForStmt
function Parser:numeric_for(keyword, name)
  local equal_token = self:next()
  local from = self:expression()
  local comma = self:expect(TokenKind.Comma, "expected ',' after the initial value")
  local to = self:expression()
  local step_comma = self:accept(TokenKind.Comma)
  local step = step_comma and self:expression() or nil
  local do_token = self:expect(TokenKind.Do, "expected 'do' in a numeric for loop")
  local body, end_token = self:closed_block(do_token, "expected 'end' to close the for loop")
  return ast.NumericForStmt {
    keyword = keyword,
    name = name,
    equal_token = equal_token,
    from = from,
    comma = comma,
    to = to,
    step_comma = step_comma,
    step = step,
    do_token = do_token,
    body = body,
    end_token = end_token,
  }
end

---@param keyword Token
---@param first_name NameExpr
---@return GenericForStmt
function Parser:generic_for(keyword, first_name)
  local names, names_separators = self:name_list(first_name, 'expected a loop variable')
  local in_token = self:expect(TokenKind.In, "expected 'in' in a generic for loop")
  local values, values_separators = self:expr_list()
  local do_token = self:expect(TokenKind.Do, "expected 'do' in a generic for loop")
  local body, end_token = self:closed_block(do_token, "expected 'end' to close the for loop")
  return ast.GenericForStmt {
    keyword = keyword,
    names = names,
    names_separators = names_separators,
    in_token = in_token,
    values = values,
    values_separators = values_separators,
    do_token = do_token,
    body = body,
    end_token = end_token,
  }
end

---@return ReturnStmt
function Parser:return_statement()
  local keyword = self:next()
  -- LuaJIT's `retstat` checks `block_follow` or `;`, so these are exactly the
  -- tokens that end a bare `return`.
  local next_kind = self:peek().kind
  local is_bare = BLOCK_TERMINATORS[next_kind] or next_kind == TokenKind.Semicolon
  local values, values_separators = self:optional_expr_list(not is_bare)
  return ast.ReturnStmt {
    keyword = keyword,
    values = values,
    values_separators = values_separators,
  }
end

---Parse `break` or `continue`, which share a shape. The dispatcher has already
---decided that a soft `continue` is a keyword here.
---@param kind 'BreakStmt'|'ContinueStmt'
---@return BreakStmt|ContinueStmt
function Parser:jump_statement(kind)
  local fields = { keyword = self:next() }
  if kind == 'BreakStmt' then return ast.BreakStmt(fields) end
  return ast.ContinueStmt(fields)
end

---The left side is parsed as a suffix chain, not a full expression. This lets
---the statement parser see the token after the target: at statement level
---`a ~= b` is xor assignment, while the same tokens inside an expression are
---not-equal. A full-expression parse would consume `~=` first and lose that
---distinction.
---@return AssignStmt|CompoundAssignStmt|CallStmt
function Parser:expression_statement()
  local first = self:suffixed_expression()

  -- LuaJIT treats any call expression as a call statement, even when an
  -- assignment-looking token follows. The leftover token then becomes its own
  -- syntax error during block recovery.
  if is_call(first) then
    return ast.CallStmt {
      expression = first --[[@as CallExpr]],
    }
  end

  local token = self:peek()
  local compound_op = COMPOUND_ASSIGN[token.kind]
  if compound_op then
    if not is_assignable(first) then self:report(token, 'cannot assign to this expression') end
    local op_tokens = { self:next() }
    local value = self:expression()
    return ast.CompoundAssignStmt {
      target = first,
      op_tokens = op_tokens,
      op = compound_op,
      value = value,
    }
  end

  if token.kind ~= TokenKind.Comma and token.kind ~= TokenKind.Equal then
    self:report(token, 'expression statements must be function calls')
    return ast.CallStmt { expression = self:call_to_come(first) }
  end
  return self:assignment(first)
end

---A call without arguments, for one that is not complete.
---@param callee Expression
---@return CallExpr
function Parser:call_to_come(callee)
  local call = ast.OperatorExpr {
    left = callee,
    op = '(',
    op_tokens = { self:missing(TokenKind.LParen) },
    arguments = {},
    arguments_separators = {},
    close = self:missing(TokenKind.RParen),
  }
  return call --[[@as CallExpr]]
end

---@param first Expression
---@return AssignStmt
function Parser:assignment(first)
  local targets, targets_separators = { first }, {}
  while self:peek().kind == TokenKind.Comma do
    targets_separators[#targets_separators + 1] = self:next()
    targets[#targets + 1] = self:suffixed_expression()
  end
  local equal_token = self:expect(TokenKind.Equal, "expected '=' in an assignment")

  for _, target in ipairs(targets) do
    if not is_assignable(target) then
      self:report(equal_token, 'cannot assign to this expression')
    end
  end
  -- A single `a?.b = 1` is legal; only parallel assignment rejects safe
  -- navigation.
  if #targets > 1 then
    for _, target in ipairs(targets) do
      if is_guarded(target) then
        self:report(equal_token, 'safe navigation is incompatible with parallel assignment')
        break
      end
    end
  end

  local values, values_separators = self:expr_list()
  return ast.AssignStmt {
    targets = targets,
    targets_separators = targets_separators,
    equal_token = equal_token,
    values = values,
    values_separators = values_separators,
  }
end

---Parse the names of a parameter list, stopping before the closing delimiter.
---A function body closes it with `)` and a pipe arrow with `|`, so the closer
---stays with the caller.
---A comma before a trailing `...` is a separator after the last name, so it
---counts toward `separators` even though `...` is not a name.
---@return NameExpr[] params
---@return Token[] separators
---@return Token? vararg_token
function Parser:params()
  local vararg_token = self:accept(TokenKind.Ellipsis)
  if vararg_token or self:peek().kind ~= TokenKind.Name then return {}, {}, vararg_token end

  local params, separators = { ast.NameExpr { name = self:next() } }, {}
  while self:peek().kind == TokenKind.Comma do
    separators[#separators + 1] = self:next()
    vararg_token = self:accept(TokenKind.Ellipsis)
    if vararg_token then break end
    params[#params + 1] =
      ast.NameExpr { name = self:expect(TokenKind.Name, 'expected a parameter name') }
  end
  return params, separators, vararg_token
end

---Parse `( params ) block end` after the `function` keyword.
---@return FunctionBody
function Parser:function_body()
  local open = self:expect(TokenKind.LParen, "expected '(' to start the parameter list")
  local params, params_separators, vararg_token = self:params()
  local close = self:expect(TokenKind.RParen, "expected ')' after the parameter list")
  local body, end_token = self:closed_block(close, "expected 'end' to close the function")
  return ast.FunctionBody {
    open = open,
    close = close,
    params = params,
    params_separators = params_separators,
    vararg_token = vararg_token,
    body = body,
    end_token = end_token,
  }
end

--------------------------------------------------------------------------------
-- Expressions
--------------------------------------------------------------------------------

---@class BinaryOperator
---@field op BinaryOp the canonical spelling
---@field left integer binding power on the left
---@field right integer binding power on the right

---Binary operators, with binding powers from LuaJIT's `priority[]` table. A
---right power below the left power produces right associativity, which is
---how `^` and `..` group. The aliases share their canonical operator because
---LuaJIT's `token2binop` maps them to the same one. `?:` is handled outside
---this table because it has the lowest precedence and is right associative.
---@type table<string, BinaryOperator>
local BINARY_OPERATORS = {
  [TokenKind.Or] = { op = 'or', left = 1, right = 1 },
  [TokenKind.OrOr] = { op = 'or', left = 1, right = 1 },
  [TokenKind.Coalesce] = { op = '??', left = 1, right = 1 },
  [TokenKind.And] = { op = 'and', left = 2, right = 2 },
  [TokenKind.AndAnd] = { op = 'and', left = 2, right = 2 },
  [TokenKind.EqualEqual] = { op = '==', left = 3, right = 3 },
  [TokenKind.NotEqual] = { op = '~=', left = 3, right = 3 },
  [TokenKind.BangEqual] = { op = '~=', left = 3, right = 3 },
  [TokenKind.Less] = { op = '<', left = 3, right = 3 },
  [TokenKind.LessEqual] = { op = '<=', left = 3, right = 3 },
  [TokenKind.Greater] = { op = '>', left = 3, right = 3 },
  [TokenKind.GreaterEqual] = { op = '>=', left = 3, right = 3 },
  [TokenKind.Pipe] = { op = '|', left = 4, right = 4 },
  [TokenKind.Tilde] = { op = '~', left = 5, right = 5 },
  [TokenKind.Ampersand] = { op = '&', left = 6, right = 6 },
  [TokenKind.ShiftLeft] = { op = '<<', left = 7, right = 7 },
  [TokenKind.ShiftRight] = { op = '>>', left = 7, right = 7 },
  [TokenKind.ShiftArithRight] = { op = '~>>', left = 7, right = 7 },
  [TokenKind.Concat] = { op = '..', left = 9, right = 8 },
  [TokenKind.Plus] = { op = '+', left = 10, right = 10 },
  [TokenKind.Minus] = { op = '-', left = 10, right = 10 },
  [TokenKind.Star] = { op = '*', left = 11, right = 11 },
  [TokenKind.Slash] = { op = '/', left = 11, right = 11 },
  [TokenKind.Percent] = { op = '%', left = 11, right = 11 },
  [TokenKind.Caret] = { op = '^', left = 14, right = 13 },
}

---Unary operators bind looser than `^` and tighter than `*`, matching LuaJIT's
---UNARY_PRIORITY.
local UNARY_BINDING_POWER = 12
Parser.UNARY_BINDING_POWER = UNARY_BINDING_POWER

---The binding powers of each binary operator, by its canonical spelling.
Parser.BINARY_OPERATORS = {}
for _, operator in pairs(BINARY_OPERATORS) do
  Parser.BINARY_OPERATORS[operator.op] = operator
end

---Unary operators and their canonical spelling; `!` is an alias of `not`.
---@type table<string, UnaryOp?>
local UNARY_OPERATORS = {
  [TokenKind.Minus] = '-',
  [TokenKind.Not] = 'not',
  [TokenKind.Bang] = 'not',
  [TokenKind.Hash] = '#',
  [TokenKind.Tilde] = '~',
}

---Tokens that start a call's argument list: `(` or the `f "x"` / `f {}` sugar
---forms.
---@type table<string, boolean>
local CALL_ARGUMENT_START = {
  [TokenKind.LParen] = true,
  [TokenKind.String] = true,
  [TokenKind.LongString] = true,
  [TokenKind.LBrace] = true,
}

---Expressions that are exactly the one token that spells them. `true` and
---`false` share a node because the token itself tells them apart.
---@type table<string, (fun(fields: { token: Token }): Expression)?>
local ATOMIC_EXPRESSIONS = {
  [TokenKind.Nil] = ast.NilExpr,
  [TokenKind.True] = ast.BooleanExpr,
  [TokenKind.False] = ast.BooleanExpr,
  [TokenKind.Number] = ast.NumberExpr,
  [TokenKind.String] = ast.StringExpr,
  [TokenKind.LongString] = ast.StringExpr,
  [TokenKind.Ellipsis] = ast.VarargExpr,
}

---The tokens of a suffix operator: an optional `?.` and the opener written
---after it. Either may be absent, as in `a?.b` (no opener) and `f "x"`
---(neither).
---@param nav Token?
---@param opener Token?
---@return Token[]
local function suffix_op_tokens(nav, opener)
  if nav then return { nav, opener } end
  return { opener }
end

---Parse an expression whose binary operators must bind tighter than `limit`.
---`no_colon` suppresses method-call parsing, which lets the true branch of a
---ternary stop at its `:` instead of treating it as a method separator.
---@param limit? integer
---@param no_colon? boolean
---@return Expression
function Parser:expression(limit, no_colon)
  limit = limit or 0
  local left = self:suffixed_expression(no_colon)

  while true do
    local operator = BINARY_OPERATORS[self:peek().kind]
    if not operator or operator.left <= limit then break end
    local token = self:next()
    local right = self:expression(operator.right, no_colon)
    left = ast.OperatorExpr { left = left, op = operator.op, op_tokens = { token }, right = right }
  end

  local question_token = limit == 0 and self:accept(TokenKind.Question)
  if not question_token then return left end

  local consequent = self:expression(0, true)
  local colon_token = self:expect(TokenKind.Colon, "expected ':' in a conditional expression")
  local alternate = self:expression(0)
  return ast.ConditionalExpr {
    condition = left,
    consequent = consequent,
    alternate = alternate,
    question_token = question_token,
    colon_token = colon_token,
  }
end

---Parse an expression list when `present`, or return an empty one. `local x`,
---a bare `return`, and `f()` each have an absent list, stored as empty.
---@param present boolean
---@return Expression[] values
---@return Token[] separators
function Parser:optional_expr_list(present)
  if not present then return {}, {} end
  return self:expr_list()
end

---@return Expression[] values
---@return Token[] separators
function Parser:expr_list()
  local values, separators = { self:expression() }, {}
  while self:peek().kind == TokenKind.Comma do
    separators[#separators + 1] = self:next()
    values[#values + 1] = self:expression()
  end
  return values, separators
end

---Parse a simple expression and its suffix chain.
---@param no_colon? boolean
---@return Expression
function Parser:suffixed_expression(no_colon)
  local left = self:simple_expression(no_colon)
  while is_prefix_expression(left) and not self:is_stuck_at(self:peek()) do
    local suffixed = self:suffix(left, no_colon)
    if not suffixed then break end
    left = suffixed
  end
  return left
end

---Parse one suffix of `object`, or return nil when the next token starts
---none. A `?.` is read together with the opener after it, the way LuaJIT reads
---`TK_nav` and then inspects the next token, so each suffix stores its whole
---operator. `no_colon` leaves a `:` for an enclosing ternary.
---@param object Expression
---@param no_colon? boolean
---@return Expression?
function Parser:suffix(object, no_colon)
  local nav = self:accept(TokenKind.Nav)
  local kind = self:peek().kind

  if nav and kind == TokenKind.Name then
    return self:field(object, '?.', { nav }, "expected a field name after '?.'")
  end
  if not nav and kind == TokenKind.Dot then
    return self:field(object, '.', { self:next() }, "expected a field name after '.'")
  end
  if kind == TokenKind.LBracket then return self:index(object, nav) end
  if kind == TokenKind.Colon and no_colon then
    if nav then return fail(self:peek(), 'method calls are not allowed in this position') end
    return nil
  end
  if kind == TokenKind.Colon then return self:method_call(object, nav) end
  if CALL_ARGUMENT_START[kind] then return self:call(object, nav) end
  if nav then return self:field(object, '?.', { nav }, "expected a field or index after '?.'") end
  return nil
end

---Parse literals, names, unary operators, function expressions, table
---constructors, parenthesized expressions, and the arrow lambda forms.
---@param no_colon? boolean
---@return Expression
function Parser:simple_expression(no_colon)
  local token = self:peek()
  local kind = token.kind

  local atomic = ATOMIC_EXPRESSIONS[kind]
  if atomic then
    self:next()
    return atomic { token = token }
  end
  if kind == TokenKind.Name then
    self:next()
    local arrow_token = self:accept(TokenKind.Arrow)
    local name = ast.NameExpr { name = token }
    if not arrow_token then return name end
    return self:arrow_function({ params = { name }, params_separators = {} }, arrow_token, no_colon)
  end
  if kind == TokenKind.LParen then
    local open = self:next()
    local expression = self:expression()
    local close = self:expect(TokenKind.RParen, "expected ')'")
    return ast.ParenExpr { open = open, expression = expression, close = close }
  end
  if kind == TokenKind.Function then
    local keyword = self:next()
    local body = self:function_body()
    return ast.FunctionExpr { keyword = keyword, body = body }
  end
  if kind == TokenKind.LBrace then return self:table_constructor() end
  if kind == TokenKind.OrOr then
    local open = self:next()
    local arrow_token = self:expect(TokenKind.Arrow, "expected '->' after '||'")
    local header = { open = open, params = {}, params_separators = {} }
    return self:arrow_function(header, arrow_token, no_colon)
  end
  if kind == TokenKind.Pipe then return self:pipe_arrow(no_colon) end
  local unary_op = UNARY_OPERATORS[kind]
  if unary_op then
    local op_token = self:next()
    local operand = self:expression(UNARY_BINDING_POWER, no_colon)
    return ast.OperatorExpr { op = unary_op, op_tokens = { op_token }, right = operand }
  end

  self:report(token, 'expected an expression')
  return ast.NilExpr { token = self:missing(TokenKind.Nil) }
end

---Parse the name after a `.`, `?.`, `:`, or `?.:` operator.
---@param object Expression
---@param op '.'|'?.'|':'|'?.:'
---@param tokens Token[]
---@param message string
---@return FieldExpr
function Parser:field(object, op, tokens, message)
  local name_token = self:expect(TokenKind.Name, message)
  local field = ast.OperatorExpr {
    left = object,
    op = op,
    op_tokens = tokens,
    right = ast.NameExpr { name = name_token },
  }
  return field --[[@as FieldExpr]]
end

---@param object Expression
---@param nav Token?
---@return OperatorExpr
function Parser:index(object, nav)
  local open = self:next()
  local key = self:expression()
  local close = self:expect(TokenKind.RBracket, "expected ']'")
  return ast.OperatorExpr {
    left = object,
    op = nav and '?.[' or '[',
    op_tokens = suffix_op_tokens(nav, open),
    right = key,
    close = close,
  }
end

---@param callee Expression
---@param nav Token?
---@return OperatorExpr
function Parser:call(callee, nav)
  local arguments, arguments_separators, open, close = self:arguments()
  ---@type CallOp?
  local op = open and '(' or nil
  if nav then op = open and '?.(' or '?.' end
  return ast.OperatorExpr {
    left = callee,
    op = op,
    op_tokens = suffix_op_tokens(nav, open),
    arguments = arguments,
    arguments_separators = arguments_separators,
    close = close,
  }
end

---Parse `object:name(args)` as a call whose callee is the `:` access, as
---LuaJIT does. A `?.` may also sit between the method name and its arguments,
---so `a:m?.(x)` calls the method only when `a.m` is not nil.
---@param object Expression
---@param nav Token?
---@return OperatorExpr
function Parser:method_call(object, nav)
  local colon = self:next()
  local method = self:field(
    object,
    nav and '?.:' or ':',
    suffix_op_tokens(nav, colon),
    "expected a method name after ':'"
  )
  local call_nav = self:accept(TokenKind.Nav)
  if not CALL_ARGUMENT_START[self:peek().kind] then
    self:report(self:peek(), 'expected arguments after a method name')
    return self:call_to_come(method)
  end
  return self:call(method, call_nav)
end

---Parse one call argument list: `(a, b)`, `"x"`, or `{ ... }`. The sugar forms
---have no parentheses, so `open` and `close` are nil for them.
---@return Expression[] arguments
---@return Token[] separators
---@return Token? open
---@return Token? close
function Parser:arguments()
  local open = self:peek()
  if open.kind ~= TokenKind.LParen then return { self:simple_expression() }, {}, nil, nil end

  -- Lua 5.1 rejects a parenthesized call whose `(` starts on a different line
  -- than the callee. Without the check, `f\n(1)` would silently become a call
  -- instead of the ambiguous syntax error LuaJIT reports.
  local previous = self.lexer.last_token
  if previous and previous.line ~= open.line then
    fail(open, 'ambiguous syntax: a function call cannot start on a new line')
  end

  self:next()
  local arguments, separators = self:optional_expr_list(self:peek().kind ~= TokenKind.RParen)
  local close = self:expect(TokenKind.RParen, "expected ')'")
  return arguments, separators, open, close
end

---The parsed left side of an arrow function: its parameters, the optional
---`...`, and the delimiters around them. A single-name arrow (`x -> ...`) has
---no delimiters, so `open` and `close` are nil.
---@class ArrowHeader
---@field params NameExpr[]
---@field params_separators Token[]
---@field vararg_token Token?
---@field open Token?
---@field close Token?

---Parse the body of an arrow function after its `->`: either `do block end` or
---a single expression.
---@param header ArrowHeader
---@param arrow_token Token
---@param no_colon? boolean
---@return ArrowFunctionExpr
function Parser:arrow_function(header, arrow_token, no_colon)
  local do_token = self:accept(TokenKind.Do)
  local body, end_token
  if do_token then
    body = self:block()
    end_token = self:expect(TokenKind.End, "expected 'end' to close the arrow function body")
  else
    body = self:expression(0, no_colon)
  end

  return ast.ArrowFunctionExpr {
    params = header.params,
    params_separators = header.params_separators,
    vararg_token = header.vararg_token,
    body = body,
    arrow_token = arrow_token,
    open = header.open,
    close = header.close,
    do_token = do_token,
    end_token = end_token,
  }
end

---Parse `|a, b, ...| -> ...`.
---@param no_colon? boolean
---@return ArrowFunctionExpr
function Parser:pipe_arrow(no_colon)
  local open = self:next()
  local params, params_separators, vararg_token = self:params()
  local close = self:expect(TokenKind.Pipe, "expected '|' to close the parameter list")
  local arrow_token = self:expect(TokenKind.Arrow, "expected '->' after the parameter list")
  local header = {
    open = open,
    close = close,
    params = params,
    params_separators = params_separators,
    vararg_token = vararg_token,
  }
  return self:arrow_function(header, arrow_token, no_colon)
end

---Skip the rest of a table field with an error: up to its separator, the end of the
---table, or the next line.
---@return nil
function Parser:skip_field()
  while not self:is_at_line_end() do
    local kind = self:peek().kind
    if kind == TokenKind.RBrace or BLOCK_TERMINATORS[kind] then return end
    self:next()
    if kind == TokenKind.Comma or kind == TokenKind.Semicolon then return end
  end
end

---@return TableExpr
function Parser:table_constructor()
  local open = self:next()
  local fields, separators = {}, {}

  while self:peek().kind ~= TokenKind.RBrace and not BLOCK_TERMINATORS[self:peek().kind] do
    local first = self:peek()
    fields[#fields + 1] = self:table_field()
    local separator = self:peek()
    if separator.start == first.start then self:next() end
    if separator.kind == TokenKind.Comma or separator.kind == TokenKind.Semicolon then
      separators[#separators + 1] = self:next()
    elseif separator.kind ~= TokenKind.RBrace then
      self:report(separator, "expected ',' or '}' in a table constructor")
      self:skip_field()
    end
  end

  local close = self:expect(TokenKind.RBrace, "expected '}'")
  return ast.TableExpr {
    open = open,
    fields = fields,
    fields_separators = separators,
    close = close,
  }
end

---@return TableField
function Parser:table_field()
  local open = self:accept(TokenKind.LBracket)
  if open then
    local key = self:expression()
    local close = self:expect(TokenKind.RBracket, "expected ']'")
    local equal_token = self:expect(TokenKind.Equal, "expected '=' after an indexed key")
    local value = self:expression()
    return ast.TableField {
      style = 'indexed',
      key = key,
      value = value,
      open = open,
      close = close,
      equal_token = equal_token,
    }
  end

  -- `name = value` and `value` both start with a Name. Consume the Name to see
  -- the token after it, and rewind for the positional case.
  local state = self.lexer:save()
  local name_token = self:accept(TokenKind.Name)
  local equal_token = name_token and self:accept(TokenKind.Equal)
  if name_token and equal_token then
    local value = self:expression()
    return ast.TableField {
      style = 'named',
      key = ast.NameExpr { name = name_token },
      value = value,
      equal_token = equal_token,
    }
  end
  self.lexer:restore(state)

  local value = self:expression()
  return ast.TableField { style = 'positional', value = value }
end

return Parser
