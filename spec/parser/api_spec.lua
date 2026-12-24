local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local M = require 'nvelope.parser'
local TokenKind = M.TokenKind
local Parser = M.Parser

describe('nvelope.parser', function()
  it('parses source into an AST and a diagnostic list', function()
    local result = M.parse 'local x = 1'
    assert.equal(result.ast.kind, 'Chunk')
    assert.equal(#result.errors, 0)
    local first = M.parse('local = 1').errors[1]
    assert.equal(first and first.message:find('expected', 1, true), 1)
  end)

  it('exposes the lexer and token types', function()
    assert.equal(type(M.Token), 'table')
    assert.equal(TokenKind.Name, 'Name')
    assert.equal(M.Lexer.new('x'):read_at(1).kind, TokenKind.Name)
  end)

  it(
    'exposes compile and pretty from the package root',
    function() assert.equal(M.pretty(M.compile 'local  x = 1 && 2'), 'local x = 1 and 2\n') end
  )
end)

describe('Parser token helpers', function()
  it('expect consumes a matching token', function()
    local parser = Parser.new 'name'
    assert.equal(parser:expect(TokenKind.Name).text, 'name')
    assert.equal(parser:peek().kind, TokenKind.EOF)
  end)

  it('expect raises a structured error', function()
    local parser = Parser.new 'name'
    local ok, err = pcall(function() parser:expect(TokenKind.Number) end)
    assert.ok(not ok)
    local parse_error = err --[[@as { token: Token, message: string }]]
    assert.equal(parse_error.token.kind, TokenKind.Name)
    assert.contains(parse_error.message, 'expected Number')
  end)

  it('accept consumes only a matching token', function()
    local parser = Parser.new 'name rest'
    assert.is_nil(parser:accept(TokenKind.Local))
    local token = parser:accept(TokenKind.Name)
    assert.equal(token and token.text, 'name')
    assert.equal(parser:peek().text, 'rest')
  end)
end)

describe('Lexer backtracking', function()
  it('save and restore rewind both position and the peek cache', function()
    local lexer = M.Lexer.new 'one two'
    lexer:peek()
    local state = lexer:save()
    assert.equal(lexer:next().text, 'one')
    assert.equal(lexer:next().text, 'two')
    lexer:restore(state)
    assert.equal(lexer:next().text, 'one')
  end)

  it('save and restore include the last consumed token', function()
    local lexer = M.Lexer.new 'one two'
    assert.equal(lexer:next().text, 'one')
    assert.equal(lexer.last_token and lexer.last_token.text, 'one')
    local state = lexer:save()
    assert.equal(lexer:next().text, 'two')
    assert.equal(lexer.last_token and lexer.last_token.text, 'two')
    lexer:restore(state)
    assert.equal(lexer.last_token and lexer.last_token.text, 'one')
  end)
end)
