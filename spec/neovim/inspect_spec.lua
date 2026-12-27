local Test = require 'nvl.test'
local describe, it, assert = Test.describe, Test.it, Test.assert
local inspect = require 'nvl.test.inspect'

describe('inspect', function()
  it('writes each value as vim.inspect does', function()
    local shared = { 1 }
    local cycle = {} --- @type table<string, unknown>
    cycle.self = cycle
    local values = {
      1,
      -0.5,
      1 / 0,
      1e100,
      true,
      '',
      "it's",
      'say "hi"',
      'both \' and "',
      'a\nb\tc\\d',
      '\0011 \127 \0',
      'é',
      vim.NIL,
      print,
      {},
      { {} },
      { 1, 2, nil, 4 },
      { 1, a = 1 },
      { a = 1, ['b c'] = 2, ['end'] = 3, [true] = 4, [0] = 5, [1.5] = 6 },
      { [{ 1 }] = { 2 } },
      { shared, shared },
      { a = shared, b = { shared } },
      cycle,
      vim.empty_dict(),
      setmetatable({}, { __index = {} }),
      setmetatable({ 1, a = 2 }, { __index = print }),
      { a = { b = { c = { 'd' } } } },
    } --- @type unknown[]
    for _, value in ipairs(values) do
      assert.equal(inspect(value), vim.inspect(value))
    end
  end)
end)
