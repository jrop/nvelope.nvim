local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local M = require 'nvelope.parser'

---Sources chosen for the tokens a tree could most easily drop or repeat:
---separators, semicolons, combined `?.` operators, and trivia in awkward
---places. Printing each must give back the exact input.
local CORPUS = {
  '',
  '   \n\t',
  '-- only a comment',
  '#!/usr/bin/env luajit\nreturn 1\n',
  '\239\187\191return 1',
  '# 1 "file.lua"\nreturn 1',
  'local a , b = 1 ,2',
  'local x',
  'x, t.y = f(), ...',
  'f();;g();',
  'do return x;; end',
  'do break; end',
  'while x do continue ; end',
  'return { 1; 2, [k] = v, n = 3, }',
  'return {}',
  'return { 1; }',
  'return {\n  1,\n  2, -- last\n}',
  'for i = 1 , 10 , 2 do end',
  'for i = 1, 10 do end',
  'for k, v in pairs(t), u do end',
  'local function f(a, b, ...) return ... end',
  'function t.a.b:c(...) end',
  'return function(...) end, function() end',
  'return |a, ...| -> a, || -> 1, x -> do return x end',
  'return a?.b.c, a?. [1], a?.--[[x]](1), a?."s", a?.{}',
  'return a:m(1, 2), a?.:m(), a:m?.(), a?.:m?."s", io.stderr:write[[x]]',
  'x += 1; y ..= "s"; z ~= 2',
  'return a ? b : c, a ?? b, not a, !a, -a, #a, ~a, a && b || c != d',
  'return 2 ^ -3 .. "x" .. [==[long]==]',
  'goto done\n::done::',
  'if a then elseif b then else end',
  'repeat local x = 1 until x',
  'return (a)\n-- trailing\n',
  'local s = "a\\\nb" -- escaped newline\r\nreturn s\r\n',
  'return --[[ before ]] x --[==[ after ]==]',
  'local a --[[ before comma ]], b = 1 -- before semicolon\n; f()',
  'return { 1 --[[ before separator ]], 2 }',
}

describe('stringify', function()
  it('reproduces every corpus source exactly', function()
    for _, source in ipairs(CORPUS) do
      local result = M.parse(source)
      assert.equal(#result.errors, 0, source)
      assert.equal(M.stringify(result.ast), source, source)
    end
  end)

  it('changes only the edited token', function()
    local source = 'local  count = 1 -- first\nreturn count + count'
    local chunk = M.parse(source).ast
    M.visit(chunk, {
      NameExpr = function(node)
        if node.name.text == 'count' then node.name.text = 'total' end
      end,
    })
    assert.equal(M.stringify(chunk), 'local  total = 1 -- first\nreturn total + total')
  end)

  it('prints a subtree with the trivia of its own tokens', function()
    local statement = M.parse('x = 1\n  -- lead\n  f(a, b)').ast.body.body[2] --[[@as CallStmt]]
    assert.equal(M.stringify(statement), '\n  -- lead\n  f(a, b)')
  end)

  it('prints trees deeper than the Lua call stack allows', function()
    local source = 'return 1' .. ('+1'):rep(20000)
    assert.equal(M.stringify(M.parse(source).ast), source)
  end)
end)
