local Test = require 'nvelope.vendor.test'
local parser = require 'nvelope.parser'
local describe, it = Test.describe, Test.it
local assert = Test.assert

--- What `if-wraps-function-body` turns a condition into.
--- @param condition string
--- @return string
local function negated(condition)
  local src = ('return function(a, b, c)\n  if %s then\n    print(a)\n    print(b, c)\n  end\nend\n'):format(
    condition
  )
  local rules = { wraps = parser.rules.if_wraps_function_body() }
  local found = assert(parser.lint('a.lua', parser.parse(src).ast, rules)[1])
  local fixed = parser.pretty(parser.apply_edits(src, assert(found.fix)))
  return assert(fixed:match '\n  if%s+(.-)%s+then%s+return%s+end\n', fixed)
end

--- @param rng fun(n: integer): integer a number from 1 to n
--- @param depth integer
--- @return string
local function random_condition(rng, depth)
  local names = { 'a', 'b', 'c' }
  --- @return string
  local function name() return assert(names[rng(3)]) end
  local kind = depth == 0 and 1 or rng(8)
  if kind == 1 then return name() end
  if kind == 2 then return ('%s %s %s'):format(name(), rng(2) == 1 and '<' or '>=', name()) end
  if kind == 3 then return ('%s %s %s'):format(name(), rng(2) == 1 and '==' or '~=', name()) end
  local left = random_condition(rng, depth - 1)
  if kind == 4 then return ('not (%s)'):format(left) end
  if kind == 5 then return ('(%s)'):format(left) end
  local operator = rng(2) == 1 and 'and' or 'or'
  return ('%s %s %s'):format(left, operator, random_condition(rng, depth - 1))
end

describe('the condition of an inverted if', function()
  it('stays easy to read', function()
    local wanted = {
      ['a'] = 'not a',
      ['not a'] = 'a',
      ['a.b[1]'] = 'not a.b[1]',
      ['a:b()'] = 'not a:b()',
      ['a == b'] = 'a ~= b',
      ['a and b ~= c'] = 'not a or b == c',
      ['not (a and b)'] = 'a and b',
      ['a and b or c'] = '(not a or not b) and not c',
      ['not a and b or c'] = '(a or not b) and not c',
      ['not (a or b) or c'] = '(a or b) and not c',
      ['a < b'] = 'not (a < b)',
      ['#a > 0 and b'] = '#a <= 0 or not b',
      ['a > 0'] = 'not (a > 0)',
    }
    local got = {}
    for condition in pairs(wanted) do
      got[condition] = negated(condition)
    end
    assert.deep_equal(got, wanted)
  end)

  it('is true exactly when the original is false, also for NaN', function()
    local seed = 42
    --- @param n integer
    --- @return integer
    local function rng(n)
      seed = (seed * 1103515245 + 12345) % 2147483648
      return math.floor(seed / 65536) % n + 1
    end
    local values = { 0, 1, 0 / 0 }
    for _ = 1, 300 do
      local condition = random_condition(rng, 4)
      local inverted = negated(condition)
      local source = 'local a, b, c = ... return not (%s), not not (%s)'
      local both = assert(loadstring(source:format(condition, inverted)))
      for _ = 1, 9 do
        --- @type boolean, boolean
        local wanted, got = both(values[rng(3)], values[rng(3)], values[rng(3)])
        assert.equal(got, wanted, condition .. ' became ' .. inverted)
      end
    end
  end)

  it('is still right when the operands are nil or false', function()
    for _, condition in ipairs { 'a and b or c', 'not (a or b) and c', 'a == b or not c' } do
      local source = 'local a, b, c = ... return not (%s), not not (%s)'
      local both = assert(loadstring(source:format(condition, negated(condition))))
      for bits = 0, 7 do
        --- @type boolean, boolean
        local wanted, got = both(bits % 2 == 1, bits % 4 > 1 or nil, bits > 3)
        assert.equal(got, wanted, condition)
      end
    end
  end)
end)
