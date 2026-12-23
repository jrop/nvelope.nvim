local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local annotations = require 'nvelope.types.annotations'
local docs = require 'nvelope.types.docs'

--- The texts of the types that `lines` write, in order, and the names of the
--- type parameters that they declare.
--- @param lines string[]
--- @return string[] types, table<string, true> params
local function written(lines)
  local types, params = docs.written(docs.read(table.concat(lines, '\n') .. '\n'))
  return vim.tbl_map(function(read) return read.text end, types), params
end

describe('annotations', function()
  it('reads the types of every tag that holds one', function()
    assert.deep_equal(
      written {
        '--- @param a A the first',
        '--- @param ... B',
        '--- @return C? name, D rest',
        '--- @overload fun(): E',
        'local function f(a, ...) end',
        'local x = f() --- @type F, G',
        'local y = x --[[@as H]]',
        '--- @cast y +I, -?',
        '--- @cast y -J',
        '--- @generic T: K, U',
        '--- @operator add(L): M',
      },
      { 'A', 'B', 'C?', 'D', 'fun(): E', 'F', 'G', 'H', 'I', 'J', 'K', 'L', 'M' }
    )
  end)

  it('reads the types that declarations hold', function()
    assert.deep_equal(
      written {
        '--- @class (exact) my.Box<T: A>: B<T>, C',
        '--- @field [string] D',
        '--- @field private e? E',
        '--- @alias my.Alias<U> F',
        '--- @alias my.List',
        '--- | G # why',
      },
      { 'A', 'B<T>', 'C', 'string', 'D', 'E', 'F', 'G' }
    )
  end)

  it('collects the type parameters that a source declares', function()
    local _, params = written {
      '--- @class my.Box<A>',
      '',
      '--- @alias my.Alias<B> B[]',
      '',
      '--- @generic C, D',
      '--- @param f fun<E>(x: E): C',
    }
    assert.deep_equal(params, { A = true, B = true, C = true, D = true, E = true })
  end)

  it('ignores annotations inside strings', function()
    local lines = { 'local s = [[', '---@class my.InString', '---@param x Nope', ']]' }
    assert.deep_equal(written(lines), {})
    local index = annotations.scan { { path = 'my/a.lua', src = table.concat(lines, '\n') } }
    assert.deep_equal(index.classes, {})
  end)
end)
