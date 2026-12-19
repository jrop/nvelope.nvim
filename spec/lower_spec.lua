local Test = require 'nvelope.vendor.test'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

after_each(h.remove_created)

describe('lowering', function()
  it('lowers each module of a build to Lua 5.1 and formats it, keeping its lines', function()
    local value, module, error_line = h.run_entry(table.concat({
      'local  x=1 && 2',
      'local double = |a| -> a * 2',
      'if  x != 2 then',
      'return 0',
      'end',
      'error(double(x))',
      '',
    }, '\n'))
    assert.matches(tostring(value), ': 4$')
    assert.equal(error_line, 6)
    assert.equal(
      module,
      table.concat({
        'local x = 1 and 2',
        'local double = function(a) return a * 2 end',
        'if x ~= 2 then',
        '  return 0',
        'end',
        'error(double(x))',
        '',
      }, '\n')
    )
  end)

  it('fails the build on a module that Lua 5.1 cannot express, naming the module', function()
    local root = h.fixture { ['entry.lua'] = 'do goto done end\n::done::\nreturn 1\n' }
    h.run_fail(
      { 'bundle', '--root', root, '--out', root .. '-out/entry.lua', 'entry' },
      'entry.lua: cannot compile: 1:4: Lua 5.1 has no goto'
    )
  end)
end)
