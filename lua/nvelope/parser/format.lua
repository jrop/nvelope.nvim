local Lexer = require 'nvelope.parser.lexer'
local Parser = require 'nvelope.parser.parser'
local token_module = require 'nvelope.parser.token'
local TokenKind, TRIVIA = token_module.TokenKind, token_module.TRIVIA

local visit = require 'nvelope.parser.visit'

local INDENT = '  '

---@type table<TokenKind, boolean>
local OPENS = {
  [TokenKind.Function] = true,
  [TokenKind.Then] = true,
  [TokenKind.Do] = true,
  [TokenKind.Repeat] = true,
  [TokenKind.Else] = true,
  [TokenKind.LParen] = true,
  [TokenKind.LBracket] = true,
  [TokenKind.LBrace] = true,
}

---@type table<TokenKind, boolean>
local STATEMENT_BLOCK_OPENS = {
  [TokenKind.Then] = true,
  [TokenKind.Do] = true,
}

---@type table<TokenKind, boolean>
local CLOSES = {
  [TokenKind.End] = true,
  [TokenKind.Until] = true,
  [TokenKind.Elseif] = true,
  [TokenKind.Else] = true,
  [TokenKind.RParen] = true,
  [TokenKind.RBracket] = true,
  [TokenKind.RBrace] = true,
}

---@type table<TokenKind, boolean>
local UNINDENTED_TRIVIA = {
  [TokenKind.Shebang] = true,
  [TokenKind.LineDirective] = true,
}

---@type table<TokenKind, boolean>
local TIGHT_BEFORE = {
  [TokenKind.Comma] = true,
  [TokenKind.Semicolon] = true,
  [TokenKind.RParen] = true,
  [TokenKind.RBracket] = true,
  [TokenKind.Dot] = true,
  [TokenKind.Colon] = true,
}

---@type table<TokenKind, boolean>
local TIGHT_AFTER = {
  [TokenKind.LParen] = true,
  [TokenKind.LBracket] = true,
  [TokenKind.Dot] = true,
  [TokenKind.Colon] = true,
}

---@type table<TokenKind, boolean>
local CALL_SUGAR = {
  [TokenKind.String] = true,
  [TokenKind.LongString] = true,
  [TokenKind.LBrace] = true,
}

---@type table<TokenKind, boolean>
local CALLEE_ENDS = {
  [TokenKind.Name] = true,
  [TokenKind.RParen] = true,
  [TokenKind.RBracket] = true,
  [TokenKind.String] = true,
  [TokenKind.LongString] = true,
}

---@alias Role 'unary'|'ternary colon'|'opens tight'|'closes tight'

---@param chunk Chunk
---@return table<integer, Role> roles keyed by token start
---@return table<integer, boolean> statement_starts the start of each statement and table field
local function classify(chunk)
  ---@type table<integer, Role>
  local roles = {}
  ---@type table<integer, boolean>
  local statement_starts = {}
  local function tight_pair(open, close)
    if open then roles[open.start] = 'opens tight' end
    if close then roles[close.start] = 'closes tight' end
  end
  visit(chunk, {
    Node = function(node)
      if node.kind:find 'Stmt$' or node.kind == 'TableField' then
        statement_starts[node.start] = true
      end
    end,
    OperatorExpr = function(node)
      if not node.left and node.op_tokens[1] then roles[node.op_tokens[1].start] = 'unary' end
    end,
    ConditionalExpr = function(node) roles[node.colon_token.start] = 'ternary colon' end,
    LabelStmt = function(node) tight_pair(node.open, node.close) end,
    ArrowFunctionExpr = function(node) tight_pair(node.open, node.close) end,
  })
  return roles, statement_starts
end

---@param source_gap string
---@return string
local function as_written(source_gap) return source_gap == '' and '' or ' ' end

---@param left Token
---@param right Token
---@param source_gap string
---@param roles table<integer, Role>
---@return string
local function space_between(left, right, source_gap, roles)
  if left.kind == TokenKind.LongComment or right.kind == TokenKind.LongComment then
    return as_written(source_gap)
  end
  if TRIVIA[left.kind] or TRIVIA[right.kind] then return ' ' end
  local left_role, right_role = roles[left.start], roles[right.start]
  if left_role == 'ternary colon' or right_role == 'ternary colon' then return ' ' end
  if left.kind == TokenKind.LBracket and right.text:find '^%[' then return ' ' end
  if right.kind == TokenKind.RBrace then return left.kind == TokenKind.LBrace and '' or ' ' end
  if TIGHT_BEFORE[right.kind] or TIGHT_AFTER[left.kind] then return '' end
  if left_role == 'opens tight' or right_role == 'closes tight' then return '' end
  if left_role == 'unary' then
    if left.kind == TokenKind.Not or right.kind == TokenKind.Minus then return ' ' end
    return ''
  end
  if right.kind == TokenKind.LParen then
    if CALLEE_ENDS[left.kind] or left.kind == TokenKind.Function then return '' end
  end
  if CALLEE_ENDS[left.kind] then
    if right.kind == TokenKind.LBracket then return '' end
    if CALL_SUGAR[right.kind] then return as_written(source_gap) end
  end
  return ' '
end

---@param source string
---@return Chunk
local function parsed(source)
  local parser = Parser.new(source)
  local chunk = parser:chunk()
  local first_error = parser.errors[1]
  if first_error then
    error(
      ('cannot format: %d:%d: %s'):format(
        first_error.line,
        first_error.column,
        first_error.message
      ),
      0
    )
  end
  return chunk
end

---Reindent `source` by its block structure and normalize the spaces between
---tokens on each line. Line breaks, comments, and the text of every token are
---kept, so the result lexes to the same tokens. Raises on syntax errors.
---@param source string
---@param chunk Chunk? the error-free syntax tree of `source`, when the caller has it
---@return string
local function format(source, chunk)
  chunk = chunk or parsed(source)
  local roles, statement_starts = classify(chunk)
  local out = {}
  ---@type { depth: integer, statement_line: integer? }[]
  local stack = { { depth = -1 } }
  local line_depth, block_depth = 0, 0
  ---@type Token?
  local previous

  ---@return { depth: integer, statement_line: integer? }
  local function top() return assert(stack[#stack]) end

  ---@param token Token
  ---@return boolean
  local function continues_statement(token)
    if CLOSES[token.kind] or STATEMENT_BLOCK_OPENS[token.kind] or statement_starts[token.start] then
      return false
    end
    local statement_line = top().statement_line
    return statement_line ~= nil and statement_line ~= token.line
  end

  ---@param gap string
  ---@return boolean
  local function at_line_start(gap) return not previous or gap:find '[\r\n]' ~= nil end

  ---@param gap string the whitespace the source had before `item`
  ---@param item Token
  ---@param depth integer
  local function emit(gap, item, depth)
    if at_line_start(gap) then
      out[#out + 1] = gap:gsub('[^\r\n]', '') .. INDENT:rep(depth)
    elseif item.kind ~= TokenKind.EOF then
      ---@cast previous -?
      out[#out + 1] = space_between(previous, item, gap, roles)
    end
    out[#out + 1] = item.text
    previous = item
  end

  local lexer = Lexer.new(source)
  ---@type Token[]
  local trailing = {}
  repeat
    local token = lexer:next()
    local gap = ''
    for _, trivia in ipairs(vim.list_extend(vim.list_slice(trailing), token.leading)) do
      if trivia.kind == TokenKind.Whitespace or trivia.kind == TokenKind.Newline then
        gap = gap .. trivia.text
      elseif trivia.kind == TokenKind.Bom then
        out[#out + 1] = trivia.text
      else
        local comment_depth = top().depth + 1 + (continues_statement(token) and 1 or 0)
        emit(gap, trivia, UNINDENTED_TRIVIA[trivia.kind] and 0 or comment_depth)
        gap = ''
      end
    end
    if at_line_start(gap) then
      block_depth = top().depth + (CLOSES[token.kind] and 0 or 1)
      line_depth = block_depth + (continues_statement(token) and 1 or 0)
    end
    emit(gap, token, token.kind == TokenKind.EOF and 0 or line_depth)
    trailing = token.trailing
    if CLOSES[token.kind] then table.remove(stack) end
    if statement_starts[token.start] then top().statement_line = token.line end
    if OPENS[token.kind] then
      stack[#stack + 1] =
        { depth = STATEMENT_BLOCK_OPENS[token.kind] and block_depth or line_depth }
    end
  until token.kind == TokenKind.EOF
  return table.concat(out)
end

return format
