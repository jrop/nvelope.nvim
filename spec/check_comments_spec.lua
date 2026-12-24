local Test = require 'nvelope.vendor.test'
local check = require 'nvelope.check'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

after_each(h.remove_created)

--- @param source string
--- @param wanted string[] each finding, as `<line>: <code>: <message>`
--- @param fixed? string what `--fix` makes of the source
local function finds(source, wanted, fixed)
  local project = h.fixture { ['lua/demo/init.lua'] = source }
  local got = {}
  for i, finding in ipairs((check.check(project))) do
    got[i] = ('%d: %s: %s'):format(finding.line, finding.code, finding.message)
  end
  assert.deep_equal(got, wanted)
  local jit_on = jit.status()
  check.run(project, false, true)
  if jit_on then jit.on() end
  assert.equal(h.slurp(project .. '/lua/demo/init.lua'), fixed or source)
end

describe('check: comments that turn off findings', function()
  it('reports one that turns off nothing', function()
    finds(
      [[
--- @param name string?
return function(name)
  --- @diagnostic disable-next-line: need-check-nil
  print(name:upper())
  --- @diagnostic disable-next-line: need-check-nil
  print(name)
  print(name) --- @diagnostic disable-line: need-check-nil
end
]],
      {
        '5: unused-disable: this comment turns off no `need-check-nil`',
        '7: unused-disable: this comment turns off no `need-check-nil`',
      },
      [[
--- @param name string?
return function(name)
  --- @diagnostic disable-next-line: need-check-nil
  print(name:upper())
  print(name)
  print(name)
end
]]
    )
  end)

  it('keeps the codes that do turn something off', function()
    finds(
      [[
--- @param name string?
return function(name)
  --- @diagnostic disable-next-line: undefined-field, need-check-nil, unused-local because
  print(name:upper())
end
]],
      { '3: unused-disable: this comment turns off no `undefined-field`, `unused-local`' },
      [[
--- @param name string?
return function(name)
  --- @diagnostic disable-next-line: need-check-nil because
  print(name:upper())
end
]]
    )
  end)

  it(
    'reports one without codes only when nothing is left to turn off',
    function()
      finds(
        '--- @diagnostic disable-next-line\nlocal unused = 1\n--- @diagnostic disable-next-line\nreturn 1\n',
        { '3: unused-disable: this comment turns off nothing' },
        '--- @diagnostic disable-next-line\nlocal unused = 1\nreturn 1\n'
      )
    end
  )

  it('knows the comments that turn off and on the rest of a file', function()
    finds(
      [[
--- @diagnostic disable: unused-local
local one = 1
--- @diagnostic enable: unused-local
--- @diagnostic disable: need-check-nil
return 1
--- @diagnostic enable: need-check-nil
]],
      { '4: unused-disable: this comment turns off no `need-check-nil`' },
      [[
--- @diagnostic disable: unused-local
local one = 1
--- @diagnostic enable: unused-local
return 1
]]
    )
  end)

  it('can be turned off, for a finding that only some Neovim versions have', function()
    finds(
      '--- @diagnostic disable-next-line: need-check-nil, unused-disable\nlocal one = 1\nreturn one\n',
      {}
    )
    finds(
      '--- @diagnostic disable: unused-disable\n--- @diagnostic disable-next-line: need-check-nil\n'
        .. 'return 1\n',
      {}
    )
  end)

  it('reports an action that does not exist', function()
    finds('--- @diagnostic disable-next: unused-local\nreturn 1\n', {
      '1: unused-disable: `disable-next` is not an action of @diagnostic',
    })
  end)

  it('reads no comments inside a string', function()
    finds(
      [==[
local header = '--- @diagnostic disable\n'
local unused = header .. [[
--- @diagnostic disable: unused-local
]]
return [[
  --- @diagnostic disable-next-line: need-check-nil
]]
]==],
      { "2: unused-local: 'unused' is never read" }
    )
  end)

  it('leaves the comments of a build output alone', function()
    local project = h.fixture {
      ['lua/demo/made.build.lua'] = 'return "return 1"\n',
      ['lua/demo/made.lua'] = '---@diagnostic disable\nreturn 1\n',
    }
    assert.deep_equal((check.check(project)), {})
  end)
end)

describe('check: @cast', function()
  it('reports one that changes nothing', function()
    finds(
      [[
--- @param name string
--- @param other string?
return function(name, other)
  --- @cast name string
  print(name)
  --- @cast name -nil
  print(name)
  --- @cast other +nil
  print(other)
  --- @cast other -nil
  print(other:upper())
  --- @cast other string
  print(other)
end
]],
      {
        '4: redundant-cast: `name` already has the type `string`',
        '6: redundant-cast: `name` already has the type `string`',
        '8: redundant-cast: `other` already has the type `string?`',
        '12: redundant-cast: `other` already has the type `string`',
      },
      [[
--- @param name string
--- @param other string?
return function(name, other)
  print(name)
  print(name)
  print(other)
  --- @cast other -nil
  print(other:upper())
  print(other)
end
]]
    )
  end)

  it('applies one once, also above a line with a statement inside another', function()
    finds(
      [[
--- @param name string?
--- @param short boolean
return function(name, short)
  --- @cast name string
  if short then return name:sub(1, 1) end
  return name:upper()
end
]],
      {}
    )
  end)

  it('keeps one that says something, and one about a value of any type', function()
    finds(
      [[
--- @param item any
--- @param size integer
return function(item, size)
  --- @cast item string
  print(item:upper())
  --- @cast size number
  return size
end
]],
      {
        '1: explicit-any: nothing checks a value of type `any`: write its real type, or `unknown`',
      }
    )
  end)
end)

describe('check: @param names', function()
  it('reports each name that the function does not have, and leaves it to the author', function()
    finds(
      [[
--- @param unit string
--- @param on_refresh fun()
--- @param on_refresh.wide boolean
return function(unit, refresh)
  print(unit)
  refresh()
end
]],
      {
        '2: undefined-doc-param: the function has no parameter `on_refresh`',
        '4: missing-param-type: `refresh` has no type',
      }
    )
  end)

  it('knows self, varargs, and the fields of a parameter', function()
    finds(
      [[
--- @class demo.Box
local Box = {}

--- @param self demo.Box
--- @param opts table
--- @param opts.wide boolean
--- @param ... string
function Box:show(opts, ...) return self, opts, ... end

--- @param ... string
function Box.none() end

return Box
]],
      { '10: undefined-doc-param: the function has no parameter `...`' }
    )
  end)
end)

describe('check: text in a string that looks like an annotation', function()
  it('gives no type to the code after the string', function()
    finds(
      [==[
local text = [[
--- @type string
]] local count = 1
return text, count + 1
]==],
      {}
    )
  end)

  it('declares no type', function()
    finds(
      [==[
local text = [[
--- @class demo.Ghost
--- @field name string
]]
--- @param ghost demo.Ghost
local function show(ghost) return ghost.name end
return { text, show }
]==],
      { "5: undefined-type: nothing declares the type 'demo.Ghost'" }
    )
  end)

  it('casts nothing', function()
    finds(
      [==[
local count = 1
local text = [[
--- @cast count string
]] .. '--[[@as integer]]'
return text:upper(), count + 1
]==],
      {}
    )
  end)
end)

describe('check: any', function()
  it('warns about each `any` that an annotation writes', function()
    local message =
      'explicit-any: nothing checks a value of type `any`: write its real type, or `unknown`'
    finds(
      [[
--- @class demo.Box
--- @field value any
--- @field any string a name, such as any other
local Box = {}

--- @param items table<string, any[]>
--- @param use fun(item: any): string
--- @return any
function Box.map(items, use)
  local first = items.a --[=[@as any]=]
  return use(first)
end

--- @param item unknown
function Box.put(item)
  --- @diagnostic disable-next-line: explicit-any
  local value = item --[=[@as any]=]
  Box.value = value
end

return Box
]],
      { '2: ' .. message, '6: ' .. message, '7: ' .. message, '8: ' .. message, '10: ' .. message }
    )
  end)

  it('is a warning, so it does not fail the check', function()
    local project = h.fixture { ['lua/demo/init.lua'] = 'return {} --- @type any\n' }
    local proc = h.cli { '-C', project, 'check' }
    assert.equal(proc.code, 0)
    assert.contains(proc.stdout or '', 'warning: explicit-any')
  end)
end)
