local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local Lexer = require 'nvelope.parser.lexer'
local TokenKind = require('nvelope.parser.token').TokenKind
local format = require 'nvelope.parser.format'

---@param source string
---@return string[]
local function tokens(source)
  local lexer, out = Lexer.new(source), {}
  repeat
    local token = lexer:next()
    out[#out + 1] = token.kind .. ' ' .. token.text
  until token.kind == TokenKind.EOF
  return out
end

---@param source string
---@param name string
local function check_properties(source, name)
  local formatted = format(source)
  assert.deep_equal(tokens(formatted), tokens(source), name .. ': the tokens changed')
  assert.equal(format(formatted), formatted, name .. ': formatting again changed it')
end

local EDGE_CASES = {
  '',
  '   \n\t',
  '-- only a comment',
  '#!/usr/bin/env luajit\nreturn 1\n',
  '\239\187\191return 1',
  'do\n# 1 "file.lua"\nreturn 1 end',
  'x = 1\r\n  y = 2\r\n',
  'local t = {\n}\n\n\nreturn t',
}

describe('format', function()
  it('formats the source of a syntax tree it is given', function()
    local source = 'local  x = 1\n'
    local chunk = require('nvelope.parser').parse(source).ast
    assert.equal(format(source, chunk), 'local x = 1\n')
  end)

  it(
    'indents each block one level deeper than its opener',
    function()
      assert.equal(
        format 'if x then\ny()\nelse\nwhile z do\nw()\nend\nend\n',
        'if x then\n  y()\nelse\n  while z do\n    w()\n  end\nend\n'
      )
    end
  )

  it(
    'puts one space between tokens, and none inside brackets or around accessors',
    function()
      assert.equal(
        format 'local  a,b=f( 1,{x=t [1] ;} ) ;g ( )   \nreturn a.b:c ( ) ,{ }',
        'local a, b = f(1, { x = t[1]; }); g()\nreturn a.b:c(), {}'
      )
    end
  )

  it(
    'spaces operators by their role in the tree',
    function()
      assert.equal(
        format 'x=- -a+#t-not b..!c\ny=c ?d:e\ngoto done ::done::\nf=|a,b|->a\ng=function (...) end',
        'x = - -a + #t - not b .. !c\ny = c ? d : e\ngoto done ::done::\nf = |a, b| -> a\ng = function(...) end'
      )
    end
  )

  it(
    'keeps or drops the space before a call argument as written, but never joins brackets',
    function()
      assert.equal(
        format "require 'x'; require'y'; f{ }; x = t[ [[k]] ]",
        "require 'x'; require'y'; f{}; x = t[ [[k]]]"
      )
    end
  )

  it(
    'keeps a space next to an inline long comment only where the source had one',
    function()
      assert.equal(
        format 'f(a --[[@as T]], (b--[[x]]).c,   --[[y]]   d)',
        'f(a --[[@as T]], (b--[[x]]).c, --[[y]] d)'
      )
    end
  )

  it(
    'indents a statement that continues onto the next line one level deeper',
    function()
      assert.equal(
        format 'local x = a\n+ b\nif a\nand b\nthen\nfoo\n:bar(function()\nreturn 1\nend)\nend\nlocal t = {\nk = 1,\nf(x)\n.. y,\n}\n',
        'local x = a\n  + b\nif a\n  and b\nthen\n  foo\n    :bar(function()\n      return 1\n    end)\nend\nlocal t = {\n  k = 1,\n  f(x)\n    .. y,\n}\n'
      )
    end
  )

  it('keeps every token and gives a result that formats to itself', function()
    for i, source in ipairs(EDGE_CASES) do
      check_properties(source, 'edge case ' .. i)
    end
    for _, path in ipairs(vim.fn.glob('{lua,spec,scripts}/**/*.lua', false, true)) do
      check_properties(table.concat(vim.fn.readfile(path, 'b'), '\n'), path)
    end
  end)

  it('refuses source with syntax errors', function()
    local ok, message = pcall(format, 'x = = 1')
    assert.equal(ok, false)
    assert.equal(message, 'cannot format: 1:5: expected an expression')
  end)

  it(
    'indents comments with the code around them and leaves multi-line tokens alone',
    function()
      assert.equal(
        format 'do\n-- one\nx = [[\n  keep\n]]   -- two\n    --[[ three\n  keep ]]--[[four]]y()\n-- five\nend\n',
        'do\n  -- one\n  x = [[\n  keep\n]] -- two\n  --[[ three\n  keep ]]--[[four]]y()\n  -- five\nend\n'
      )
    end
  )
end)
