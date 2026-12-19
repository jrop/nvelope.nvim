local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local M = require 'nvelope.parser'
local ast = require 'nvelope.parser.ast'

---Sources that together produce every node kind. The span checks below are
---only as strong as this coverage, so a spec asserts that it stays complete.
local CORPUS = {
  'local x, y = 1, "s"',
  'const c = nil',
  'local function f(a, ...) return a, ... end',
  'const function g() end',
  'x, t.y = true, false',
  'x += 1',
  'f "x"; f {}; o:m(1)',
  'do end',
  'while x do break end',
  'repeat continue until x',
  'if a then elseif b then else end',
  'for i = 1, 10, 2 do end',
  'for k, v in pairs(t) do end',
  'function a.b:c() end',
  'goto done ::done::',
  'return -x + (y) .. #t, function() end, { 1, k = 2, [3] = 4 }, ...',
  'return a ? b : c, x -> x, |a, b| -> a, || -> do end',
  'return a?.b.c, a?.[1], a?.(1), a?.:m(), a:m?.(), a?.:m?."x"',
  '-- trailing comment only',
}

---@param source string
---@return Chunk
local function clean(source)
  local result = M.parse(source)
  assert.equal(#result.errors, 0, source)
  return result.ast
end

describe('AST spans', function()
  it('covers every node kind in the corpus', function()
    ---@type table<string, boolean>
    local seen = {}
    for _, source in ipairs(CORPUS) do
      M.visit(clean(source), { Node = function(node) seen[node.kind] = true end })
    end
    for _, kind in ipairs(ast.kinds) do
      assert.ok(seen[kind], 'corpus never produces ' .. kind)
    end
  end)

  -- Constructors derive spans from field order, and `each_child` walks in the
  -- same order. A field listed out of source order in the schema therefore
  -- shows up here as a child escaping its parent or siblings running backward.
  it('nests every child inside its parent, with siblings in source order', function()
    for _, source in ipairs(CORPUS) do
      ---@type table<Node, Node?>
      local previous_child = {}
      M.visit(clean(source), {
        Node = function(node, parent)
          if not parent then return end
          local where = ('%s > %s in %q'):format(parent.kind, node.kind, source)
          assert.ok(node.start >= parent.start, 'child starts before parent: ' .. where)
          assert.ok(node.stop <= parent.stop, 'child ends after parent: ' .. where)
          local previous = previous_child[parent]
          if previous then
            assert.ok(node.start > previous.stop, 'siblings out of order: ' .. where)
          end
          previous_child[parent] = node
        end,
      })
    end
  end)

  it('requires an anchor for an empty block', function()
    local ok, err = pcall(ast.Block, { body = {} })
    assert.ok(not ok)
    assert.contains(tostring(err), 'an empty Block needs an anchor token')
  end)
end)
