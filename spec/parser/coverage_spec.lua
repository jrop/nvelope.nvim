local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local M = require 'nvelope.parser'
local check_coverage = require 'spec.parser.coverage'

---Sources chosen for the tokens a tree could most easily drop or repeat:
---separators, semicolons, combined `?.` operators, and trivia in awkward
---places.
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

describe('the syntax tree', function()
  it('holds every token and comment of every corpus source once', function()
    for _, source in ipairs(CORPUS) do
      local result = M.parse(source)
      assert.equal(#result.errors, 0, source)
      check_coverage(result.ast, source)
    end
  end)

  it('holds every token of a tree deeper than the Lua call stack allows', function()
    local source = 'return 1' .. ('+1'):rep(20000)
    check_coverage(M.parse(source).ast, source)
  end)
end)
