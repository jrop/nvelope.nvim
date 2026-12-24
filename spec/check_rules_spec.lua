local Test = require 'nvelope.vendor.test'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

after_each(h.remove_created)

describe('check: code rules', function()
  it('reports findings in the project own Lua, not in vendor/, and exits 1', function()
    local project = h.fixture {
      ['lua/myplug/init.lua'] = 'local unused = 1\nreturn vim.fn.has "nvim" == 1 and undefined_thing\n',
      ['lua/myplug/broken.lua'] = 'local = 1\n',
      ['lua/myplug/vendor/dep.lua'] = 'local unused = 1\ngoto x\n',
      ['spec/myplug_spec.lua'] = 'local function f() return 1 end\nreturn f\n',
    }
    local proc = h.cli { '-C', project, 'check' }
    assert.equal(proc.code, 1, proc.stderr)
    local lines = vim.split(vim.trim(proc.stdout or ''), '\n', { plain = true })
    assert.matches(lines[1] --[[@as string]], '^lua/myplug/broken%.lua:1:7: error: syntax: ')
    assert.deep_equal(vim.list_slice(lines, 2), {
      "lua/myplug/init.lua:1:7: warning: unused-local: 'unused' is never read",
      "lua/myplug/init.lua:2:35: error: undefined-global: 'undefined_thing' is not a known global",
      '2 errors, 1 warning in 3 files',
    })
  end)

  it('turns a rule off by its code', function()
    local project = h.fixture {
      ['lua/myplug/init.lua'] = '--- @diagnostic disable-next-line: unused-local\nlocal unused = 1\n'
        .. 'local other = 1\n',
    }
    local proc = h.cli { '-C', project, 'check' }
    assert.equal(
      proc.stdout,
      "lua/myplug/init.lua:3:7: warning: unused-local: 'other' is never read\n0 errors, 1 warning in 1 file\n"
    )
  end)

  it('fails on an error, and on a warning only with --fail-on-warnings', function()
    --- @param source string
    --- @param ... string
    --- @return integer
    local function code(source, ...)
      local project = h.fixture { ['lua/myplug/init.lua'] = source }
      return h.cli({ '-C', project, 'check', ... }).code
    end
    local warning, error_too = 'local unused = 1\n', "local unused = 'a' + 1\n"
    assert.equal(code(warning), 0)
    assert.equal(code(warning, '--fail-on-warnings'), 1)
    assert.equal(code(error_too), 1)
    assert.equal(code('return {}\n', '--fail-on-warnings'), 0)
  end)

  it('has no command of its own', function()
    local proc = h.cli { 'lint' }
    assert.equal(proc.code, 1)
    assert.contains(proc.stderr or '', 'lint')
  end)

  it('exits 0 when it finds nothing', function()
    local project = h.fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    local proc = h.cli { '-C', project, 'check' }
    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(proc.stdout, '0 errors, 0 warnings in 1 file\n')
  end)

  it('reports names that vendored copies would share, only in the lua/ of a library', function()
    local source = "return vim.api.nvim_create_augroup('mine', {})\n"
    local library = h.fixture { ['lua/mylib/init.lua'] = source, ['spec/mylib_spec.lua'] = source }
    local proc = h.cli { '-C', library, 'check' }
    assert.equal(proc.code, 1, proc.stderr)
    assert.deep_equal(vim.split(vim.trim(proc.stdout or ''), '\n', { plain = true }), {
      'lua/mylib/init.lua:1:36: error: shared-name: every copy of this module shares this name; give each copy its own',
      '1 error, 0 warnings in 2 files',
    })

    local plugin = h.fixture {
      ['lua/myplug/init.lua'] = source,
      ['plugin/myplug.lua'] = "require 'myplug'\n",
    }
    proc = h.cli { '-C', plugin, 'check' }
    assert.equal(proc.stdout, '0 errors, 0 warnings in 2 files\n')
  end)

  it('reports each shared name, whatever the code calls what makes it', function()
    local source = table.concat({
      'local make, api, global = vim.api.nvim_create_augroup, vim.api, _G',
      "local own = api.nvim_create_namespace ''",
      "make('mine', {})",
      "api.nvim_create_namespace 'mine'",
      "make('mine.' .. own, {})",
      'function _G.first() end',
      'global.second = 1',
      "_G['third'] = 1",
      '_G[tostring(own)] = 1',
      '_G.first.count = 1',
      'return _G.first',
    }, '\n')
    local project = h.fixture { ['lua/mylib/init.lua'] = source }
    local proc = h.cli { '-C', project, 'check' }
    local found = {}
    for line in (proc.stdout or ''):gmatch 'init%.lua:(%d+):%d+: error: shared%-name' do
      found[#found + 1] = line
    end
    assert.deep_equal(found, { '3', '4', '6', '7', '8' })
  end)

  it('reports a type name that nothing declares, and a type that it cannot read', function()
    local project = h.fixture {
      ['lua/myplug/init.lua'] = table.concat({
        '--- @class myplug.Opts<T>',
        '--- @field mode myplug.Mode|dep.Thing',
        '--- @field value T[]',
        '',
        '--- @param opts myplug.Optz the options',
        '--- @param buf vim.api.keyset.buf_attach|ffi.cdata*',
        '--- @return table<string, string|>',
        'return function(opts, buf) return { opts, buf } end',
        '',
      }, '\n'),
      ['lua/myplug/mode.lua'] = "--- @alias myplug.Mode 'n'|'v'\nreturn {}\n",
      ['lua/myplug/vendor/dep.lua'] = '--- @class dep.Thing\n--- @field x Missing\nreturn {}\n',
    }
    local proc = h.cli { '-C', project, 'check' }
    assert.equal(proc.code, 1, proc.stderr)
    assert.deep_equal(vim.split(vim.trim(proc.stdout or ''), '\n', { plain = true }), {
      "lua/myplug/init.lua:5:17: error: undefined-type: nothing declares the type 'myplug.Optz'",
      "lua/myplug/init.lua:7:13: error: invalid-type: cannot read type 'table<string, string|>': expected a type",
      '2 errors, 0 warnings in 2 files',
    })
  end)
end)
