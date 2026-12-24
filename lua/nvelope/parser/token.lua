--- Token kinds for the LuaJIT lexer. Values are strings so token kinds print
--- and serialize readably; `---@enum` keeps them type-checked in EmmyLua.
---@enum TokenKind
local TokenKind = {
  Unexpected = 'Unexpected',
  EOF = 'EOF',

  -- Trivia. `Lexer:read_at` never skips these; `Lexer:peek`/`Lexer:next`
  -- share them out between a token's `leading` and `trailing` lists.
  Whitespace = 'Whitespace',
  Newline = 'Newline',
  Comment = 'Comment',
  LongComment = 'LongComment',
  Bom = 'Bom',
  Shebang = 'Shebang',
  LineDirective = 'LineDirective',

  -- Literals and identifiers.
  Name = 'Name',
  Number = 'Number',
  String = 'String',
  LongString = 'LongString',

  -- Keywords. LuaJIT keeps `goto` contextual, so it lexes as a Name.
  And = 'And',
  Break = 'Break',
  Do = 'Do',
  Else = 'Else',
  Elseif = 'Elseif',
  End = 'End',
  False = 'False',
  For = 'For',
  Function = 'Function',
  If = 'If',
  In = 'In',
  Local = 'Local',
  Nil = 'Nil',
  Not = 'Not',
  Or = 'Or',
  Repeat = 'Repeat',
  Return = 'Return',
  Then = 'Then',
  True = 'True',
  Until = 'Until',
  While = 'While',

  -- Operators and punctuation.
  Plus = 'Plus',
  Minus = 'Minus',
  Star = 'Star',
  Slash = 'Slash',
  Percent = 'Percent',
  Caret = 'Caret',
  Hash = 'Hash',
  Ampersand = 'Ampersand',
  Pipe = 'Pipe',
  Tilde = 'Tilde',
  ShiftLeft = 'ShiftLeft',
  ShiftRight = 'ShiftRight',
  ShiftArithRight = 'ShiftArithRight',
  Bang = 'Bang',
  Equal = 'Equal',
  EqualEqual = 'EqualEqual',
  NotEqual = 'NotEqual',
  BangEqual = 'BangEqual',
  Less = 'Less',
  LessEqual = 'LessEqual',
  Greater = 'Greater',
  GreaterEqual = 'GreaterEqual',
  AndAnd = 'AndAnd',
  OrOr = 'OrOr',
  Arrow = 'Arrow',
  Question = 'Question',
  Coalesce = 'Coalesce',
  Nav = 'Nav',
  LParen = 'LParen',
  RParen = 'RParen',
  LBrace = 'LBrace',
  RBrace = 'RBrace',
  LBracket = 'LBracket',
  RBracket = 'RBracket',
  Semicolon = 'Semicolon',
  Colon = 'Colon',
  DoubleColon = 'DoubleColon',
  Comma = 'Comma',
  Dot = 'Dot',
  Concat = 'Concat',
  Ellipsis = 'Ellipsis',

  -- Compound assignment. `~=` reuses NotEqual and is resolved to xor
  -- assignment by the statement parser, exactly as LuaJIT does.
  PlusEqual = 'PlusEqual',
  MinusEqual = 'MinusEqual',
  StarEqual = 'StarEqual',
  SlashEqual = 'SlashEqual',
  PercentEqual = 'PercentEqual',
  ConcatEqual = 'ConcatEqual',
  AmpersandEqual = 'AmpersandEqual',
  PipeEqual = 'PipeEqual',
  ShiftLeftEqual = 'ShiftLeftEqual',
  ShiftRightEqual = 'ShiftRightEqual',
  ShiftArithRightEqual = 'ShiftArithRightEqual',
}

---Kinds that carry source text but never reach the parser.
---@type table<string, boolean>
local TRIVIA = {
  [TokenKind.Whitespace] = true,
  [TokenKind.Newline] = true,
  [TokenKind.Comment] = true,
  [TokenKind.LongComment] = true,
  [TokenKind.Bom] = true,
  [TokenKind.Shebang] = true,
  [TokenKind.LineDirective] = true,
}

---A token spans a half-open range: `start` and `stop` are inclusive 1-based byte
---offsets, while `end_line`/`end_column` name the position just past `stop`.
---EOF is the empty span at `#source + 1`. The lexer builds tokens, because only
---it knows where the source's lines start.
---
---Every trivia token between two tokens belongs to exactly one of them: up to the
---first line break it is `trailing` trivia of the earlier one, and from that line
---break on it is `leading` trivia of the later one.
---@class Token
---@field kind TokenKind
---@field start integer
---@field stop integer
---@field line integer
---@field column integer
---@field end_line integer
---@field end_column integer
---@field text string
---@field source string
---@field leading Token[]
---@field trailing Token[]
local Token = {}

---@param key string
---@return unknown
function Token:__index(key)
  if key ~= 'text' then return rawget(Token, key) end
  ---@type string
  local text = rawget(self, 'source'):sub(rawget(self, 'start'), rawget(self, 'stop'))
  rawset(self, 'text', text)
  return text
end

---@return string
function Token:__tostring()
  return ('%s(%q)@%d:%d'):format(self.kind, self.text, self.line, self.column)
end

return {
  Token = Token,
  TokenKind = TokenKind,
  TRIVIA = TRIVIA,
}
