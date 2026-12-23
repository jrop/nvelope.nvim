local token_module = require 'nvelope.parser.token'
local Token = token_module.Token
local TokenKind = token_module.TokenKind
local TRIVIA = token_module.TRIVIA

--------------------------------------------------------------------------------
-- Vocabulary
--------------------------------------------------------------------------------

local KEYWORDS = {
  ['and'] = TokenKind.And,
  ['break'] = TokenKind.Break,
  ['do'] = TokenKind.Do,
  ['else'] = TokenKind.Else,
  ['elseif'] = TokenKind.Elseif,
  ['end'] = TokenKind.End,
  ['false'] = TokenKind.False,
  ['for'] = TokenKind.For,
  ['function'] = TokenKind.Function,
  ['if'] = TokenKind.If,
  ['in'] = TokenKind.In,
  ['local'] = TokenKind.Local,
  ['nil'] = TokenKind.Nil,
  ['not'] = TokenKind.Not,
  ['or'] = TokenKind.Or,
  ['repeat'] = TokenKind.Repeat,
  ['return'] = TokenKind.Return,
  ['then'] = TokenKind.Then,
  ['true'] = TokenKind.True,
  ['until'] = TokenKind.Until,
  ['while'] = TokenKind.While,
}

---Longest match first. Comments and `#` directives are handled before this
---table is consulted, and a leading `[` goes through the long-bracket scanner.
---@type { text: string, kind: TokenKind }[]
local OPERATORS = {
  { text = '...', kind = TokenKind.Ellipsis },
  { text = '..=', kind = TokenKind.ConcatEqual },
  { text = '..', kind = TokenKind.Concat },
  { text = '.', kind = TokenKind.Dot },

  { text = '~>>=', kind = TokenKind.ShiftArithRightEqual },
  { text = '~>>', kind = TokenKind.ShiftArithRight },
  { text = '~=', kind = TokenKind.NotEqual },
  { text = '~', kind = TokenKind.Tilde },

  { text = '<<=', kind = TokenKind.ShiftLeftEqual },
  { text = '<<', kind = TokenKind.ShiftLeft },
  { text = '<=', kind = TokenKind.LessEqual },
  { text = '<', kind = TokenKind.Less },

  { text = '>>=', kind = TokenKind.ShiftRightEqual },
  { text = '>>', kind = TokenKind.ShiftRight },
  { text = '>=', kind = TokenKind.GreaterEqual },
  { text = '>', kind = TokenKind.Greater },

  { text = '==', kind = TokenKind.EqualEqual },
  { text = '=', kind = TokenKind.Equal },

  { text = '!=', kind = TokenKind.BangEqual },
  { text = '!', kind = TokenKind.Bang },

  { text = '&&', kind = TokenKind.AndAnd },
  { text = '&=', kind = TokenKind.AmpersandEqual },
  { text = '&', kind = TokenKind.Ampersand },

  { text = '||', kind = TokenKind.OrOr },
  { text = '|=', kind = TokenKind.PipeEqual },
  { text = '|', kind = TokenKind.Pipe },

  { text = '?.', kind = TokenKind.Nav },
  { text = '??', kind = TokenKind.Coalesce },
  { text = '?', kind = TokenKind.Question },

  { text = '::', kind = TokenKind.DoubleColon },
  { text = ':', kind = TokenKind.Colon },

  { text = '->', kind = TokenKind.Arrow },
  { text = '-=', kind = TokenKind.MinusEqual },
  { text = '-', kind = TokenKind.Minus },

  { text = '+=', kind = TokenKind.PlusEqual },
  { text = '+', kind = TokenKind.Plus },

  { text = '*=', kind = TokenKind.StarEqual },
  { text = '*', kind = TokenKind.Star },

  { text = '/=', kind = TokenKind.SlashEqual },
  { text = '/', kind = TokenKind.Slash },

  { text = '%=', kind = TokenKind.PercentEqual },
  { text = '%', kind = TokenKind.Percent },

  { text = '^', kind = TokenKind.Caret },

  { text = '(', kind = TokenKind.LParen },
  { text = ')', kind = TokenKind.RParen },
  { text = '{', kind = TokenKind.LBrace },
  { text = '}', kind = TokenKind.RBrace },
  { text = ']', kind = TokenKind.RBracket },
  { text = ';', kind = TokenKind.Semicolon },
  { text = ',', kind = TokenKind.Comma },
}

---@type table<integer, { text: string, kind: TokenKind }[]>
local OPERATORS_BY_FIRST_BYTE = {}
for _, operator in ipairs(OPERATORS) do
  local first = assert(operator.text:byte())
  local same_byte = OPERATORS_BY_FIRST_BYTE[first] or {}
  OPERATORS_BY_FIRST_BYTE[first] = same_byte
  table.insert(same_byte, operator)
end

---The escapes that stand for one fixed character.
local SIMPLE_ESCAPES = {
  a = true,
  b = true,
  f = true,
  n = true,
  r = true,
  t = true,
  v = true,
  ['\\'] = true,
  ['"'] = true,
  ["'"] = true,
}

---The character classes below spell out ASCII instead of using `%s`, `%a`, or
---`%w`, because those follow the C locale and Neovim may run under one where
---bytes above 0x7F count as letters or spaces.
local SPACE_RUN = '^[ \t\v\f]+'
local LINE_BREAK = '^\r?\n?'
local NOT_SPACE = '[^ \t\r\n\v\f]'
local NAME = '^[A-Za-z_][A-Za-z0-9_]*'

---@param class string
---@return table<integer, boolean>
local function bytes_matching(class)
  local set = {}
  for byte = 0, 255 do
    if string.char(byte):find(class) then set[byte] = true end
  end
  return set
end

local IS_SPACE = bytes_matching '[ \t\v\f]'
local IS_LINE_BREAK = bytes_matching '[\r\n]'
local IS_NAME_START = bytes_matching '[A-Za-z_]'
local IS_DIGIT = bytes_matching '[0-9]'

local HASH = ('#'):byte()
local BANG = ('!'):byte()
local DASH = ('-'):byte()
local DOT = ('.'):byte()
local LBRACKET = ('['):byte()
local SINGLE_QUOTE = ("'"):byte()
local DOUBLE_QUOTE = ('"'):byte()

---@type Token[]
local NO_TRIVIA = {}

local UTF8_BOM = '\239\187\191'

--------------------------------------------------------------------------------
-- Lines
--------------------------------------------------------------------------------

---Return the offset just past the line break at `pos`. LuaJIT treats CRLF and
---LFCR as one line break, so a mixed pair is consumed together.
---@param source string
---@param pos integer
---@return integer
local function line_break_end(source, pos)
  local pair = source:sub(pos, pos + 1)
  if pair == '\r\n' or pair == '\n\r' then return pos + 2 end
  return pos + 1
end

---Return the offset of the last byte before the line break at or after `from`.
---@param source string
---@param from integer
---@return integer
local function line_end(source, from) return (source:find('[\r\n]', from) or #source + 1) - 1 end

---Return the offset where each line begins, so line N starts at `starts[N]`.
---@param source string
---@return integer[]
local function line_starts(source)
  local starts = { 1 }
  local pos = source:find '[\r\n]'
  while pos do
    starts[#starts + 1] = line_break_end(source, pos)
    pos = source:find('[\r\n]', starts[#starts])
  end
  return starts
end

--------------------------------------------------------------------------------
-- Scanners
--
-- Each scanner takes the source and an offset and returns where its token
-- stops. None of them allocates a Token, so the Unexpected run in
-- `Lexer:read_at` can probe every byte cheaply.
--------------------------------------------------------------------------------

---Scan the `[==[ ... ]==]` that opens at `pos` as a token of `kind`. A missing
---closer turns the rest of the source into one Unexpected token.
---@param source string
---@param pos integer
---@param kind TokenKind
---@return TokenKind? kind nil when `pos` does not open a long bracket
---@return integer stop
local function scan_long_bracket(source, pos, kind)
  local _, opener_stop, equals = source:find('^%[(=*)%[', pos)
  if not opener_stop then return nil, pos end

  local _, stop = source:find(']' .. equals .. ']', opener_stop + 1, true)
  if not stop then return TokenKind.Unexpected, #source end
  return kind, stop
end

---Find where an invalid short string ends, so the Unexpected token covers the
---whole literal instead of stopping at the bad character.
---@param source string
---@param from integer
---@param quote string
---@return integer
local function string_end(source, from, quote)
  local index = source:find('[' .. quote .. '\r\n]', from)
  if not index then return #source end
  if source:sub(index, index) == quote then return index end
  return index - 1
end

---Return the offset just past the escape sequence whose backslash is at `pos`,
---or nil when LuaJIT rejects the escape.
---@param source string
---@param pos integer
---@return integer?
local function escape_end(source, pos)
  local escaped = source:sub(pos + 1, pos + 1)
  if SIMPLE_ESCAPES[escaped] then return pos + 2 end
  if escaped == '\n' or escaped == '\r' then return line_break_end(source, pos + 1) end
  if escaped == 'z' then return source:find(NOT_SPACE, pos + 2) or #source + 1 end

  if escaped == 'x' then
    if source:find('^%x%x', pos + 2) then return pos + 4 end
    return nil
  end

  if escaped == 'u' then
    local digits = source:match('^{(%x+)}', pos + 2)
    local value = digits and tonumber(digits, 16)
    -- UTF-16 surrogates have no UTF-8 encoding, so LuaJIT rejects them.
    if not value or value > 0x10FFFF or (value >= 0xD800 and value < 0xE000) then return nil end
    -- `\u{` is 3 bytes and `}` is 1 more.
    return pos + #digits + 4
  end

  local digits = source:match('^%d%d?%d?', pos + 1)
  if digits and assert(tonumber(digits)) <= 255 then return pos + #digits + 1 end
  return nil
end

---Scan a single- or double-quoted string, validating LuaJIT's escape
---sequences. An unescaped line break ends the literal as invalid.
---@param source string
---@param pos integer
---@return integer stop
---@return boolean valid
local function scan_short_string(source, pos)
  local quote = source:sub(pos, pos)
  local special = '[' .. quote .. '\\\r\n]'
  local from = pos + 1

  while true do
    local index = source:find(special, from)
    if not index then return #source, false end

    local byte = source:sub(index, index)
    if byte == quote then return index, true end
    if byte ~= '\\' then return index - 1, false end

    local after = escape_end(source, index)
    if not after then return string_end(source, index, quote), false end
    from = after
  end
end

---Consume the longest run that can belong to a numeric literal. LuaJIT accepts
---underscores anywhere and a sign right after an exponent marker, so the run is
---scanned broadly here and validated by `is_valid_number`.
---@param source string
---@param pos integer
---@return integer stop
local function scan_number_run(source, pos)
  local stop = pos - 1
  while true do
    stop = (source:find('[^A-Za-z0-9_.]', stop + 1) or #source + 1) - 1
    local ends_in_exponent = source:sub(pos, stop):gsub('_', ''):find '[eEpP]$'
    if not (ends_in_exponent and source:find('^[+-]', stop + 1)) then return stop end
    stop = stop + 1
  end
end

---Literal shapes after underscores and any suffix are removed, lowercased.
local INTEGER_PATTERNS = { '^%d+$', '^0x%x+$', '^0b[01]+$' }
local FLOAT_PATTERNS = {
  '^%d+%.?%d*$',
  '^%.%d+$',
  '^%d+%.?%d*e[+-]?%d+$',
  '^%.%d+e[+-]?%d+$',
  '^0x%x+%.%x*$',
  '^0x%.%x+$',
  '^0x%x+%.?%x*p[+-]?%d+$',
  '^0x%.%x+p[+-]?%d+$',
}

---@param text string
---@param patterns string[]
---@return boolean
local function matches_any(text, patterns)
  for _, pattern in ipairs(patterns) do
    if text:find(pattern) then return true end
  end
  return false
end

---LuaJIT's `ll`/`ull` suffixes make a 64-bit integer, so they only follow an
---integer literal; the `i` suffix makes an imaginary number and follows any.
---@param literal string
---@return boolean
local function is_valid_number(literal)
  local core = literal:gsub('_', ''):lower()

  local integer_core = core:match '^(.+)ull$' or core:match '^(.+)llu$' or core:match '^(.+)ll$'
  if integer_core then return matches_any(integer_core, INTEGER_PATTERNS) end

  core = core:match '^(.+)i$' or core
  return matches_any(core, INTEGER_PATTERNS) or matches_any(core, FLOAT_PATTERNS)
end

---@param source string
---@param pos integer
---@return boolean
local function is_chunk_start(source, pos)
  if pos == 1 then return true end
  return pos == 4 and source:sub(1, 3) == UTF8_BOM
end

---@param source string
---@param pos integer
---@return boolean
local function is_line_start(source, pos)
  if is_chunk_start(source, pos) then return true end
  local previous = source:sub(pos - 1, pos - 1)
  return previous == '\n' or previous == '\r'
end

---LuaJIT accepts a `# line "file"` directive at the start of a line. It only has
---to be recognized as trivia here, because the parser reports physical source
---positions.
---@param source string
---@param pos integer
---@return integer? stop nil when the `#` does not start a directive
local function line_directive_stop(source, pos)
  local _, header_stop = source:find('^[ \t]*%d+[ \t]*', pos + 1)
  if not header_stop then return nil end

  local index = header_stop + 1
  if source:sub(index, index) == '"' then
    local string_stop, valid = scan_short_string(source, index)
    -- An escaped line break is valid inside a string but not in a directive.
    if not valid or source:sub(index, string_stop):find '[\r\n]' then return nil end
    index = source:find('[^ \t]', string_stop + 1) or #source + 1
  end

  if index <= #source and not source:find('^[\r\n]', index) then return nil end
  return index - 1
end

---Classify the token starting at `pos`, which must lie inside the source.
---@param source string
---@param pos integer
---@return TokenKind? kind nil when no token starts at `pos`
---@return integer stop
local function scan_token(source, pos)
  local byte = source:byte(pos)

  if IS_SPACE[byte] then
    local _, stop = source:find(SPACE_RUN, pos)
    return TokenKind.Whitespace, stop --[[@as integer]]
  end

  if IS_LINE_BREAK[byte] then
    local _, stop = source:find(LINE_BREAK, pos)
    return TokenKind.Newline, stop --[[@as integer]]
  end

  if IS_NAME_START[byte] then
    local _, stop = source:find(NAME, pos) --[[@as integer]]
    return KEYWORDS[source:sub(pos, stop)] or TokenKind.Name, stop
  end

  if IS_DIGIT[byte] or (byte == DOT and IS_DIGIT[source:byte(pos + 1)]) then
    local stop = scan_number_run(source, pos)
    return is_valid_number(source:sub(pos, stop)) and TokenKind.Number or TokenKind.Unexpected, stop
  end

  if pos == 1 and source:sub(1, 3) == UTF8_BOM then return TokenKind.Bom, 3 end

  if byte == HASH then
    if is_chunk_start(source, pos) and source:byte(pos + 1) == BANG then
      return TokenKind.Shebang, line_end(source, pos + 2)
    end
    local stop = is_line_start(source, pos) and line_directive_stop(source, pos)
    if stop then return TokenKind.LineDirective, stop end
    return TokenKind.Hash, pos
  end

  if byte == DASH and source:byte(pos + 1) == DASH then
    local kind, stop = scan_long_bracket(source, pos + 2, TokenKind.LongComment)
    if kind then return kind, stop end
    return TokenKind.Comment, line_end(source, pos + 2)
  end

  if byte == LBRACKET then
    local kind, stop = scan_long_bracket(source, pos, TokenKind.LongString)
    if kind then return kind, stop end
    return TokenKind.LBracket, pos
  end

  if byte == SINGLE_QUOTE or byte == DOUBLE_QUOTE then
    local stop, valid = scan_short_string(source, pos)
    return valid and TokenKind.String or TokenKind.Unexpected, stop
  end

  for _, operator in ipairs(OPERATORS_BY_FIRST_BYTE[byte] or {}) do
    local stop = pos + #operator.text - 1
    if source:sub(pos, stop) == operator.text then return operator.kind, stop end
  end
  return nil, pos
end

--------------------------------------------------------------------------------
-- Lexer
--------------------------------------------------------------------------------

---A cursor over the source that yields non-trivia tokens. `last_token` lets the
---parser compare a token's line against the one consumed before it.
---@class Lexer
---@field source string
---@field line_starts integer[]
---@field pos integer
---@field last_token Token?
---@field _peeked Token?
---@field _last_read Token? the last token that `read_at` read
---@field _last_line integer
local Lexer = {}
Lexer.__index = Lexer

---@param source string
---@return Lexer
function Lexer.new(source)
  return setmetatable({
    source = source,
    line_starts = line_starts(source),
    pos = 1,
    last_token = nil,
    _peeked = nil,
    _last_read = nil,
    _last_line = 1,
  }, Lexer)
end

---@param offset integer
---@return integer line
---@return integer column
function Lexer:position(offset)
  local starts = self.line_starts
  local line = self._last_line
  while line > 1 and assert(starts[line]) > offset do
    line = line - 1
  end
  while line < #starts and assert(starts[line + 1]) <= offset do
    line = line + 1
  end
  self._last_line = line
  local line_start = starts[line] --[[@as integer]]
  return line, offset - line_start + 1
end

---@param kind TokenKind
---@param start integer
---@param stop integer
---@return Token
function Lexer:token(kind, start, stop)
  local line, column = self:position(start)
  local end_line, end_column = self:position(stop + 1)
  return setmetatable({
    kind = kind,
    start = start,
    stop = stop,
    line = line,
    column = column,
    end_line = end_line,
    end_column = end_column,
    source = self.source,
    leading = NO_TRIVIA,
    trailing = NO_TRIVIA,
  }, Token)
end

---Read exactly one token at `pos`, without skipping trivia and without moving
---the lexer. Unknown bytes accumulate until a recognized token starts, so one
---Unexpected token can cover a whole run of garbage.
---@param pos integer
---@return Token
function Lexer:read_at(pos)
  -- The token that ends a run of trivia is read again as the next token.
  local last = self._last_read
  if last and last.start == pos then return last end
  last = self:scan_at(pos)
  self._last_read = last
  return last
end

---@param pos integer
---@return Token
function Lexer:scan_at(pos)
  local source = self.source
  if pos > #source then return self:token(TokenKind.EOF, #source + 1, #source) end

  local kind, stop = scan_token(source, pos)
  if kind then return self:token(kind, pos, stop) end

  while stop < #source and not scan_token(source, stop + 1) do
    stop = stop + 1
  end
  return self:token(TokenKind.Unexpected, pos, stop)
end

---@param pos integer
---@return Token[] trivia the trivia tokens from `pos` on
---@return Token next the first token that is not trivia
function Lexer:read_trivia(pos)
  local trivia = {}
  local token = self:read_at(pos)
  while TRIVIA[token.kind] do
    trivia[#trivia + 1] = token
    token = self:read_at(token.stop + 1)
  end
  return trivia, token
end

---@param pos integer
---@return Token[] trivia the trivia tokens from `pos` to the end of its line
function Lexer:read_trailing(pos)
  local trivia = {}
  local token = self:read_at(pos)
  while TRIVIA[token.kind] and token.kind ~= TokenKind.Newline do
    trivia[#trivia + 1] = token
    token = self:read_at(token.stop + 1)
  end
  return trivia
end

---Every comment of the source, in order, and each dotted name that stands where
---code can define it: after `function`, or before a `=` or a `,`. An example is
---`vim.g` in `vim.g, vim.b = {}, {}`, and also in `f(vim.g, 1)`, which only the
---syntax tree can tell apart. It does not move the lexer.
---@return Token[] comments
---@return table<string, true> definable
function Lexer:outline()
  local source, comments, definable = self.source, {}, {}
  local pos = 1
  -- `last` and `before` are the last two tokens of code. `path` is the dotted
  -- name that ends at `last`, and `opener` is the token before that name.
  ---@type TokenKind?, TokenKind?, string?, TokenKind?
  local last, before, path, opener
  while pos <= #source do
    local kind, stop = scan_token(source, pos)
    if kind == TokenKind.Comment or kind == TokenKind.LongComment then
      comments[#comments + 1] = self:token(kind, pos, stop)
    elseif not TRIVIA[kind] then
      if kind == TokenKind.Name then
        if last ~= TokenKind.Dot then
          path, opener = source:sub(pos, stop), last
        elseif path then
          path = path .. '.' .. source:sub(pos, stop)
        end
      elseif kind ~= TokenKind.Dot or last ~= TokenKind.Name then
        local is_target = kind == TokenKind.Equal or kind == TokenKind.Comma
        if path and before == TokenKind.Dot and (is_target or opener == TokenKind.Function) then
          definable[path] = true
        end
        path = nil
      end
      last, before = kind, last
    end
    pos = stop + 1
  end
  return comments, definable
end

---Read the first non-trivia token from `pos` on, with the trivia it owns.
---@param pos integer
---@return Token
function Lexer:read_with_trivia(pos)
  local leading, token = self:read_trivia(pos)
  token.leading = leading
  token.trailing = self:read_trailing(token.stop + 1)
  return token
end

---Return the next non-trivia token without advancing.
---@return Token
function Lexer:peek()
  self._peeked = self._peeked or self:read_with_trivia(self.pos)
  return self._peeked
end

---Advance past the next non-trivia token and return it.
---@return Token
function Lexer:next()
  local token = self:peek()
  self._peeked = nil
  self.pos = (token.trailing[#token.trailing] or token).stop + 1
  self.last_token = token
  return token
end

---Backtracking state for speculative parses.
---@class LexerState
---@field pos integer
---@field peeked Token?
---@field last_token Token?

---@return LexerState
function Lexer:save()
  return { pos = self.pos, peeked = self._peeked, last_token = self.last_token }
end

---@param state LexerState
---@return nil
function Lexer:restore(state)
  self.pos = state.pos
  self._peeked = state.peeked
  self.last_token = state.last_token
end

return Lexer
