local Test = require 'nvelope.vendor.test'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

after_each(h.remove_created)

describe('lint', function()
  it('reports findings in the project own Lua, not in vendor/, and exits 1', function()
    local project = h.fixture {
      ['lua/myplug/init.lua'] = 'local unused = 1\nreturn vim.fn.has "nvim" == 1 and undefined_thing\n',
      ['lua/myplug/broken.lua'] = 'local = 1\n',
      ['lua/myplug/vendor/dep.lua'] = 'local unused = 1\ngoto x\n',
      ['spec/myplug_spec.lua'] = 'local function f() return 1 end\nreturn f\n',
    }
    local proc = h.cli { '-C', project, 'lint' }
    assert.equal(proc.code, 1, proc.stderr)
    local lines = vim.split(vim.trim(proc.stdout or ''), '\n', { plain = true })
    assert.matches(lines[1] --[[@as string]], '^lua/myplug/broken%.lua:1:7: syntax: ')
    assert.deep_equal(vim.list_slice(lines, 2), {
      "lua/myplug/init.lua:1:7: unused_local: 'unused' is never read",
      "lua/myplug/init.lua:2:35: undefined_global: 'undefined_thing' is not a known global",
      '3 findings in 3 files',
    })
  end)

  it('exits 0 when it finds nothing', function()
    local project = h.fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    local proc = h.cli { '-C', project, 'lint' }
    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(proc.stdout, '0 findings in 1 file\n')
  end)
end)
