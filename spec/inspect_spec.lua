local Test = require 'nvl.test'
local describe, it, assert = Test.describe, Test.it, Test.assert
local inspect = require 'nvl.test.inspect'

describe('inspect', function()
  it('writes a list on one line, and each field on its own', function()
    assert.equal(inspect { 1, 'a', true }, '{ 1, "a", true }')
    assert.equal(inspect {}, '{}')
    assert.equal(inspect { b = 1, a = { 2 } }, '{\n  a = { 2 },\n  b = 1\n}')
  end)

  it(
    'numbers a function, so that two runs give the same text',
    function()
      assert.equal(inspect { print, print, error }, '{ <function 1>, <function 1>, <function 2> }')
    end
  )

  it('marks a table that occurs again', function()
    local t = {} --- @type table<string, unknown>
    t.self = t
    assert.equal(inspect(t), '<1>{\n  self = <table 1>\n}')
  end)
end)
