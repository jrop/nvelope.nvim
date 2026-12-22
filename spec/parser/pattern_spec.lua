local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local M = require 'nvelope.parser'

---@param source string
---@param pattern_text string
---@return { node: string, captures: table<string, string|string[]> }[]
local function find(source, pattern_text)
  local found = {} ---@type { node: string, captures: table<string, string|string[]> }[]
  for _, match in ipairs(M.pattern(pattern_text):find(M.parse(source).ast)) do
    local captures = {}
    for name, captured in pairs(match.captures) do
      captures[name] = captured.kind and source:sub(captured.start, captured.stop)
        or vim.tbl_map(
          function(node) return source:sub(node.start, node.stop) end,
          captured --[[@as Node[] ]]
        )
    end
    found[#found + 1] =
      { node = source:sub(match.node.start, match.node.stop), captures = captures }
  end
  return found
end

describe('pattern', function()
  it(
    'finds each call that the pattern spells, in either call syntax, and captures its argument',
    function()
      assert.deep_equal(find('local a = require "x"\nlocal b = require("y")', 'require($MOD)'), {
        { node = 'require "x"', captures = { MOD = '"x"' } },
        { node = 'require("y")', captures = { MOD = '"y"' } },
      })
    end
  )

  it(
    'needs a placeholder used twice to match the same code, whatever its whitespace and comments',
    function()
      local source = 'return x == x, t.k == t . --[[c]] k, x == y'
      assert.deep_equal(vim.tbl_map(function(m) return m.node end, find(source, '$A == $A')), {
        'x == x',
        't.k == t . --[[c]] k',
      })
    end
  )

  it('matches a statement pattern only against statements with the same number of items', function()
    local nodes = vim.tbl_map(
      function(m) return m.node end,
      find('local a = 1\nlocal b, c = 2, 3', 'local $X = $Y')
    )
    assert.deep_equal(nodes, { 'local a = 1' })
  end)

  it(
    'treats the spellings of one operator as the same operator',
    function() assert.equal(#find('return a && b, c and d, e or f', '$A and $B'), 2) end
  )

  it('reports nested matches outermost first, in source order', function()
    assert.deep_equal(
      vim.tbl_map(function(m) return m.node end, find('return 1 + 2 + 3', '$A + $B')),
      {
        '1 + 2 + 3',
        '1 + 2',
      }
    )
  end)

  it(
    'matches names, numbers, and strings by their text',
    function() assert.equal(#find('return f(1), f(2), g(1)', 'f(1)'), 1) end
  )

  it('raises on a pattern that is neither one expression nor one statement', function()
    assert.raises(function() M.pattern 'local = 1' end, 'invalid pattern "local = 1"')
    assert.raises(function() M.pattern 'a = 1 b = 2' end, 'expected one expression or statement')
  end)

  it('lets a list placeholder match any number of items, capturing them as a list', function()
    assert.deep_equal(find('f()\nf(1)\nf(1, g(2))', 'f($$$ARGS)'), {
      { node = 'f()', captures = { ARGS = {} } },
      { node = 'f(1)', captures = { ARGS = { '1' } } },
      { node = 'f(1, g(2))', captures = { ARGS = { '1', 'g(2)' } } },
    })
  end)

  it('lets a list placeholder stand for the statements of a block', function()
    local source = 'if a then f() g() end\nlocal h = function(x, y) return x end'
    assert.deep_equal(find(source, 'if $C then $$$BODY end'), {
      { node = 'if a then f() g() end', captures = { C = 'a', BODY = { 'f()', 'g()' } } },
    })
    assert.deep_equal(assert(find(source, 'function($$$P) $$$BODY end')[1]).captures, {
      P = { 'x', 'y' },
      BODY = { 'return x' },
    })
  end)

  it('matches the items around a list placeholder one by one', function()
    local nodes = vim.tbl_map(
      function(m) return m.captures.REST end,
      find('f()\nf(1)\nf(1, 2, 3)', 'f($A, $$$REST)')
    )
    assert.deep_equal(nodes, { {}, { '2', '3' } })
  end)

  it('lets a single placeholder stand for exactly one statement', function()
    local nodes = vim.tbl_map(
      function(m) return m.node end,
      find('while a do f() end\nwhile b do f() g() end', 'while $C do $S end')
    )
    assert.deep_equal(nodes, { 'while a do f() end' })
  end)
end)
