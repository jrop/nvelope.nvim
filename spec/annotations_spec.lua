local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local annotations = require 'nvelope.types.annotations'

--- @param lines string[]
--- @return nvelope.types.Index
local function scan(lines)
  return annotations.scan { { path = 'my/a.lua', src = table.concat(lines, '\n') .. '\n' } }
end

--- The texts of the types that `lines` write, in order.
--- @param lines string[]
--- @return string[]
local function written(lines)
  local source = scan(lines).sources[1] --[[@as nvelope.types.ReadSource]]
  return vim.tbl_map(function(read) return read.text end, source.types)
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
    local index = scan {
      '--- @class my.Box<A>',
      '',
      '--- @alias my.Alias<B> B[]',
      '',
      '--- @generic C, D',
      '--- @param f fun<E>(x: E): C',
    }
    assert.deep_equal(
      (index.sources[1] --[[@as nvelope.types.ReadSource]]).type_params,
      { A = true, B = true, C = true, D = true, E = true }
    )
  end)

  it('ignores annotations inside strings', function()
    local index = scan { 'local s = [[', '---@class my.InString', '---@param x Nope', ']]' }
    assert.deep_equal(index.classes, {})
    assert.deep_equal((index.sources[1] --[[@as nvelope.types.ReadSource]]).types, {})
  end)
end)
