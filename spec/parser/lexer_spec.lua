local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local M = require 'nvelope.parser'
local Lexer, TokenKind = M.Lexer, M.TokenKind

---@param source string
---@param pos integer
---@return Token
local function read(source, pos) return Lexer.new(source):read_at(pos) end

---@param tokens Token[]
---@return string[]
local function kinds_of(tokens)
  return vim.tbl_map(function(token) return token.kind end, tokens)
end

describe('Lexer:read_at', function()
  it('reads one token without skipping trivia', function()
    assert.equal(read('  name', 1).kind, TokenKind.Whitespace)
    assert.equal(read('  name', 3).kind, TokenKind.Name)
    assert.equal(#read('  name', 3).leading, 0)
  end)

  it('emits EOF at the end of the source', function()
    local eof = read('', 1)
    assert.equal(eof.kind, TokenKind.EOF)
    assert.equal(eof.kind, TokenKind.EOF)
    assert.equal(eof.start, 1)
    assert.equal(eof.stop, 0)
    assert.equal(eof.text, '')
  end)

  it('accumulates unknown bytes into one Unexpected token', function()
    local token = read('$@#name', 1)
    assert.equal(token.kind, TokenKind.Unexpected)
    assert.equal(token.text, '$@')
    assert.equal(token.start, 1)
    assert.equal(token.stop, 2)
    assert.equal(read('$@#name', 3).kind, TokenKind.Hash)
    assert.equal(read('$@#name', 4).kind, TokenKind.Name)
  end)

  it(
    'formats a token for debugging',
    function() assert.equal(tostring(read('local x', 7)), 'Name("x")@1:7') end
  )

  it('does not merge a malformed literal with following input', function()
    local token = read('123abc name', 1)
    assert.equal(token.kind, TokenKind.Unexpected)
    assert.equal(token.text, '123abc')
    assert.equal(read('123abc name', 8).kind, TokenKind.Name)
  end)
end)

describe('Lexer:peek and :next', function()
  it('gathers the trivia before a token as its leading trivia', function()
    local lexer = Lexer.new '  -- lead\n  local'
    local token = lexer:peek()
    assert.equal(token.kind, TokenKind.Local)
    assert.deep_equal(kinds_of(token.leading), {
      TokenKind.Whitespace,
      TokenKind.Comment,
      TokenKind.Newline,
      TokenKind.Whitespace,
    })
    assert.equal(token.line, 2)
    assert.equal(token.column, 3)
  end)

  it('splits the trivia between two tokens at the first line break', function()
    --- @param trivia Token[]
    --- @return string[]
    local function texts(trivia)
      return vim.tbl_map(function(token) return token.text end, trivia)
    end
    local lexer = Lexer.new 'a, -- note\r\n\n  b --[[x]] c'
    lexer:next()
    local comma, b, c = lexer:next(), lexer:next(), lexer:next()
    assert.deep_equal(texts(comma.trailing), { ' ', '-- note' })
    assert.deep_equal(texts(b.leading), { '\r\n', '\n', '  ' })
    assert.deep_equal(texts(b.trailing), { ' ', '--[[x]]', ' ' })
    assert.deep_equal(texts(c.leading), {})
  end)

  it('returns the same token from repeated peeks', function()
    local lexer = Lexer.new 'name rest'
    assert.equal(lexer:peek(), lexer:peek())
    assert.equal(lexer:next().text, 'name')
    assert.equal(lexer:peek().text, 'rest')
  end)

  it('leaves the last line break to EOF', function()
    local lexer = Lexer.new 'name -- tail\n'
    local name = lexer:next()
    local eof = lexer:next()
    assert.equal(eof.kind, TokenKind.EOF)
    assert.equal(#name.trailing, 2)
    assert.equal(#eof.leading, 1)
  end)

  it('tracks line and column across CRLF', function()
    local lexer = Lexer.new 'a\r\nb'
    assert.equal(lexer:next().line, 1)
    local second = lexer:next()
    assert.equal(second.line, 2)
    assert.equal(second.column, 1)
    assert.equal(second.end_line, 2)
    assert.equal(second.end_column, 2)
  end)

  it('treats LFCR as one line break too', function()
    local lexer = Lexer.new 'a\n\rb'
    lexer:next()
    local second = lexer:next()
    assert.equal(second.line, 2)
    assert.equal(second.column, 1)
  end)
end)

describe('Lexer position tracking', function()
  it('keeps positions correct after a lookahead is restored', function()
    local lexer = Lexer.new 'a\nb\nc'
    assert.equal(lexer:next().line, 1)

    local state = lexer:save()
    assert.equal(lexer:peek().line, 2)
    lexer:restore(state)

    local second = lexer:next()
    assert.equal(second.line, 2)
    assert.equal(second.column, 1)
    assert.equal(second.end_line, 2)
    assert.equal(second.end_column, 2)
  end)

  it('resolves an arbitrary offset after mixed line breaks', function()
    local token = read('a\nb\r\nc', 6)
    assert.equal(token.text, 'c')
    assert.equal(token.line, 3)
    assert.equal(token.column, 1)
  end)

  it('attributes an offset inside a CRLF pair to the line that ends there', function()
    local token = read('a\r\nb', 3)
    assert.equal(token.line, 1)
    assert.equal(token.column, 3)
  end)
end)

describe('Lexer numbers', function()
  it('accepts LuaJIT numeric forms', function()
    local cases = {
      '0',
      '123',
      '1.5',
      '.5',
      '5.',
      '1e2',
      '1e+2',
      '1e-2',
      '0x1',
      '0x1p4',
      '0x1.8',
      '0x.8',
      '0x1.',
      '0b101',
      '0b101LL',
      '1LL',
      '1ULL',
      '1ull',
      '1LLU',
      '1i',
      '1.5i',
      '0x1p4i',
      '1_000',
      '0x1_0',
      '1e_+2',
      '1e+_2',
      '0x__1',
      '1_LL',
    }
    for _, source in ipairs(cases) do
      assert.equal(Lexer.new(source):next().kind, TokenKind.Number, source)
    end
  end)

  it('rejects malformed numeric literals', function()
    local cases = {
      '0x',
      '0b',
      '0b2',
      '1e',
      '1e+',
      '123abc',
      '0x10g',
      '1L',
      '1U',
      '1.5LL',
      '1e2LL',
      '0x1p4LL',
      '1LLL',
      '1..2',
      '1...2',
      '0x.p1',
    }
    for _, source in ipairs(cases) do
      assert.equal(Lexer.new(source):next().kind, TokenKind.Unexpected, source)
    end
  end)
end)

describe('Lexer strings', function()
  it('accepts LuaJIT escape sequences', function()
    local cases = {
      [[""]],
      [["a"]],
      [["\x41"]],
      [["\65"]],
      [["\u{41}"]],
      [["\u{1F600}"]],
      [["\z  a"]],
      [["a\z\n b"]],
      [["a\\\nb"]],
      [["a\\\r\nb"]],
      [["a\\\n\rb"]],
      '[[hello]]',
      '[==[hello]==]',
    }
    for _, source in ipairs(cases) do
      local kind = Lexer.new(source):next().kind
      assert.ok(kind == TokenKind.String or kind == TokenKind.LongString, source)
    end
  end)

  it('rejects malformed strings', function()
    local cases = {
      [["\x4"]],
      [["\xZZ"]],
      [["\256"]],
      [["\u{}"]],
      [["\u{110000}"]],
      [["\u{D800}"]],
      [["\u{DFFF}"]],
      [["\q"]],
      '"a\nb"',
      '[[unterminated',
    }
    for _, source in ipairs(cases) do
      assert.equal(Lexer.new(source):next().kind, TokenKind.Unexpected, source)
    end
  end)

  it('ends an invalid string at the line break after a bad escape', function()
    local lexer = Lexer.new '"\\q x\ny"'
    local token = lexer:next()
    assert.equal(token.kind, TokenKind.Unexpected)
    assert.equal(token.text, '"\\q x')
    local next_token = lexer:next()
    assert.equal(next_token.kind, TokenKind.Name)
    assert.equal(next_token.line, 2)
  end)
end)

describe('Lexer comments', function()
  it('distinguishes short and long comments', function()
    assert.equal(read('-- short\nx', 1).kind, TokenKind.Comment)
    assert.equal(read('--[[ long ]]x', 1).kind, TokenKind.LongComment)
    assert.equal(read('--[==[ long ]==]x', 1).kind, TokenKind.LongComment)
    assert.equal(read('--[not long', 1).kind, TokenKind.Comment)
  end)

  it(
    'reports an unterminated long comment as Unexpected',
    function() assert.equal(read('--[[ open', 1).kind, TokenKind.Unexpected) end
  )
end)

describe('Lexer LuaJIT nightly operators', function()
  it('lexes the extended operator set', function()
    local cases = {
      { '&&', TokenKind.AndAnd },
      { '||', TokenKind.OrOr },
      { '!', TokenKind.Bang },
      { '!=', TokenKind.BangEqual },
      { '&', TokenKind.Ampersand },
      { '|', TokenKind.Pipe },
      { '~', TokenKind.Tilde },
      { '<<', TokenKind.ShiftLeft },
      { '>>', TokenKind.ShiftRight },
      { '~>>', TokenKind.ShiftArithRight },
      { '?.', TokenKind.Nav },
      { '??', TokenKind.Coalesce },
      { '?', TokenKind.Question },
      { '->', TokenKind.Arrow },
      { '+=', TokenKind.PlusEqual },
      { '-=', TokenKind.MinusEqual },
      { '*=', TokenKind.StarEqual },
      { '/=', TokenKind.SlashEqual },
      { '%=', TokenKind.PercentEqual },
      { '..=', TokenKind.ConcatEqual },
      { '&=', TokenKind.AmpersandEqual },
      { '|=', TokenKind.PipeEqual },
      { '<<=', TokenKind.ShiftLeftEqual },
      { '>>=', TokenKind.ShiftRightEqual },
      { '~>>=', TokenKind.ShiftArithRightEqual },
      { '~=', TokenKind.NotEqual },
    }
    for _, case in ipairs(cases) do
      assert.equal(Lexer.new(case[1]):next().kind, case[2], case[1])
    end
  end)
end)

describe('Lexer file headers', function()
  it('skips a shebang line', function()
    local token = Lexer.new('#!/usr/bin/env luajit\nreturn 1'):next()
    assert.equal(token.kind, TokenKind.Return)
    assert.equal(kinds_of(token.leading)[1], TokenKind.Shebang)
  end)

  it('skips a UTF-8 BOM', function()
    local token = Lexer.new('\239\187\191return 1'):next()
    assert.equal(token.kind, TokenKind.Return)
    assert.equal(kinds_of(token.leading)[1], TokenKind.Bom)
  end)

  it('skips a line directive', function()
    local token = Lexer.new('# 42 "foo.lua"\nreturn 1'):next()
    assert.equal(token.kind, TokenKind.Return)
    assert.equal(kinds_of(token.leading)[1], TokenKind.LineDirective)
  end)

  it('leaves an ordinary length operator alone', function()
    assert.equal(read('#t', 1).kind, TokenKind.Hash)
    assert.equal(read('x # 42', 3).kind, TokenKind.Hash)
  end)
end)
