local Test = require 'nvelope.vendor.test'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

local run_entry = h.run_entry

after_each(h.remove_created)

local CONSTANTS = {
  ['const.lua'] = '-- constants\nreturn { debug = false, name = "x", n = 2, list = { 1 } }\n',
}

describe('constant modules', function()
  it('fold the fields of a module that returns a literal table into the reads', function()
    local value, module = run_entry(
      table.concat({
        "local const = require 'const'",
        'if const.debug then error "dead" end',
        'return { const.name, const.n, #const.list }',
        '',
      }, '\n'),
      nil,
      CONSTANTS
    )
    assert.deep_equal(value, { 'x', 2, 1 })
    assert.contains(module, 'do end')
    assert.contains(module, 'return { "x", 2, #const.list }')
  end)

  it('reject a read of a field the module lacks, and an assignment to one', function()
    local root = h.fixture(vim.tbl_extend('error', CONSTANTS, {
      ['entry.lua'] = "local const = require 'const'\nreturn const.nmae\n",
    }))
    h.run_fail(
      { 'bundle', '--root', root, '--out', root .. '-out/e.lua', 'entry' },
      'entry.lua:2: const has no field nmae'
    )
    root = h.fixture(vim.tbl_extend('error', CONSTANTS, {
      ['entry.lua'] = "local const = require 'const'\nconst.n = 3\n",
    }))
    h.run_fail(
      { 'bundle', '--root', root, '--out', root .. '-out/e.lua', 'entry' },
      'entry.lua:2: cannot assign to const, a module of constants'
    )
  end)

  it('leave a variable alone that only has the name of the one that holds the module', function()
    local value = run_entry(
      table.concat({
        "local const = require 'const'",
        'local function size(const) return const.n end',
        "local changed = require 'const'",
        'changed = { n = 7 }',
        'return { size { n = 99 }, changed.n, const.n }',
        '',
      }, '\n'),
      nil,
      CONSTANTS
    )
    assert.deep_equal(value, { 99, 7, 2 })
  end)

  it('fold a read of the module where it is loaded', function()
    local value, module = run_entry("return (require 'const').n\n", nil, CONSTANTS)
    assert.equal(value, 2)
    assert.contains(module, 'return 2')
  end)

  it('leave a module alone unless its whole body returns a literal table', function()
    for _, src in ipairs {
      'local M = { n = 2 }\nreturn M\n',
      'return { n = 2, f = function() end }\n',
      'return { n = 2, [tostring(1)] = 1 }\n',
    } do
      local value, module =
        run_entry("local m = require 'm'\nreturn m.n\n", nil, { ['m.lua'] = src })
      assert.equal(value, 2)
      assert.contains(module, 'return m.n')
    end
  end)
end)
