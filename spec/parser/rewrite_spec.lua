local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local M = require 'nvelope.parser'

describe('rewrite', function()
  it(
    'replaces each match with the template, filled in with the source text of each capture',
    function()
      local source = 'local a = require "x"\nlocal b = require --[[why]] ("y")'
      assert.deep_equal(
        { M.rewrite(source, 'require($MOD)', 'load_module($MOD)') },
        { 'local a = load_module("x")\nlocal b = load_module("y")', 2 }
      )
    end
  )

  it(
    'rewrites only the outermost of nested matches, so repeated calls reach the inner ones',
    function()
      local source, passes = 'return 1 + 2 + 3', {}
      repeat
        local count
        source, count = M.rewrite(source, '$A + $B', 'add($A, $B)')
        passes[#passes + 1] = { source, count }
      until count == 0
      assert.deep_equal(passes, {
        { 'return add(1 + 2, 3)', 1 },
        { 'return add(add(1, 2), 3)', 1 },
        { 'return add(add(1, 2), 3)', 0 },
      })
    end
  )

  it('fills a list placeholder with the source from its first item to its last', function()
    local rewritten = M.rewrite('f(1, --[[c]] 2)\nf()', 'f($$$ARGS)', 'g($$$ARGS)')
    assert.equal(rewritten, 'g(1, --[[c]] 2)\ng()')
  end)

  it('raises when the template uses a placeholder that the pattern does not capture', function()
    assert.raises(function() M.rewrite('f(1)', 'f($A)', 'g($B)') end, 'the template uses $B')
  end)

  it(
    'wraps a capture in parentheses only where the template would otherwise change its meaning',
    function()
      local function apply(source, pattern, template)
        return (M.rewrite(source, pattern, template))
      end
      assert.equal(
        apply('return d(x + 1), d(x * y), d(f(x)), d(-y), d(c ? a : b)', 'd($A)', '$A * 2'),
        'return (x + 1) * 2, x * y * 2, f(x) * 2, -y * 2, (c ? a : b) * 2'
      )
      assert.equal(
        apply('return s(x - y), s(x * y)', 's($A)', '1 - $A'),
        'return 1 - (x - y), 1 - x * y'
      )
      assert.equal(apply('return n(x ^ 2), n(x + 1)', 'n($A)', '-$A'), 'return -x ^ 2, -(x + 1)')
      assert.equal(apply('return p(-x)', 'p($A)', '$A ^ 2'), 'return (-x) ^ 2')
      assert.equal(
        apply('return l("s"), l(t.k), l(a .. b), l({})', 'l($A)', '$A:len()'),
        'return ("s"):len(), t.k:len(), (a .. b):len(), ({}):len()'
      )
    end
  )
end)
