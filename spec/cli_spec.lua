local Test = require 'nvelope.vendor.test'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

local fixture = h.fixture
local cli = h.cli
local run_ok = h.run_ok
local run_help = h.run_help
local run_fail = h.run_fail
local load_module = h.load_module

after_each(h.remove_created)

describe('public API', function()
  it('exposes bundle and not run or main', function()
    local Nvelope = load_module()
    local keys = vim.tbl_keys(Nvelope)
    table.sort(keys)

    assert.deep_equal(keys, { 'bundle' })
    assert.equal(type(Nvelope.bundle), 'function')
    assert.is_nil(Nvelope.run)
    assert.is_nil(Nvelope.main)
  end)

  it('builds a fixture through build', function()
    local root = fixture { ['entry.lua'] = 'return 1\n' }
    local out = root .. '-out/entry.lua'
    local result = load_module().bundle { root = root, out = out, entry = 'entry' }

    assert.equal(result.out, out)
    assert.equal(result.modules, 1)
    assert.ok(vim.uv.fs_stat(out))
  end)
end)

describe('a checkout without development files', function()
  it('checks the manifest without writing them', function()
    local checkout = fixture {}
    vim.system({ 'cp', '-r', 'lua', checkout }):wait()
    vim.fn.delete(checkout .. '/lua/nvelope/vendor/nvl', 'rf')
    local project = fixture { ['nvelope.json'] = '{"name": 3}' }

    local proc = vim
      .system(
        { 'nvim', '--clean', '-l', checkout .. '/lua/nvelope.lua', '-C', project, 'remove', 'dep' },
        { text = true }
      )
      :wait()

    assert.equal(proc.code, 1)
    assert.equal(proc.stderr, 'nvl: nvelope.json: .name: expected string, got 3\n')
    assert.is_nil(vim.uv.fs_stat(checkout .. '/lua/nvelope/vendor/nvl'))
  end)
end)

describe('arguments', function()
  it('requires an entry for --bin', function()
    local root = fixture { ['entry.lua'] = 'return 1\n' }
    run_fail(
      { 'bundle', '--bin', '--root', root, '--out', root .. '-out/x' },
      '--bin needs an entry (for example: nvl bundle mycli --bin)'
    )
  end)

  it(
    'rejects an unknown option',
    function() run_fail({ 'bundle', '--nope', 'entry' }, 'unknown or unexpected option: --nope') end
  )

  it('accepts an inline long-option value', function()
    local root = fixture { ['entry.lua'] = 'return 1\n' }
    local out = root .. '-out/entry.lua'
    local result = run_ok { 'bundle', '--root=' .. root, '--out=' .. out, 'entry' }

    assert.equal(result.out, out)
  end)

  it(
    'rejects an option with no value',
    function() run_fail({ 'bundle', '--root' }, 'option requires argument: --root') end
  )

  it(
    'rejects extra positional arguments',
    function() run_fail({ 'bundle', 'entry', 'extra' }, 'unexpected argument extra') end
  )

  it('lists the subcommands in the top-level help', function()
    for _, flag in ipairs { '--help', '-h' } do
      local help = run_help { flag }
      assert.contains(help, 'Usage: nvl <command>')
      assert.contains(help, 'bundle')
    end
  end)

  it('returns build help without bundling', function()
    for _, flag in ipairs { '--help', '-h' } do
      local help = run_help { 'bundle', flag }
      assert.contains(help, 'Usage: nvl bundle [<entry>]')
      assert.contains(help, '--root')
      assert.contains(help, '--force')
    end
  end)

  it('rejects an entry given without a subcommand', function()
    local root = fixture { ['entry.lua'] = 'return 1\n' }
    run_fail({ '--root', root, 'entry' }, 'unknown or unexpected option: --root')
    run_fail({ 'entry' }, 'unknown command: entry')
  end)

  it(
    'requires a subcommand',
    function() run_fail({}, 'missing command (for example: nvl bundle myplugin)') end
  )

  it('prints both versions', function()
    for _, flag in ipairs { '--version', '-V' } do
      local proc = cli { flag }
      assert.equal(proc.code, 0, proc.stderr)
      local stdout = proc.stdout or ''
      assert.ok(stdout:match '^nvelope %d+%.%d+%.%d+ %(Neovim %d+%.%d+%.%d+', stdout)
    end
  end)

  it('reports an entry file that is not on disk', function()
    local root = fixture { ['present.lua'] = 'return 1\n' }
    run_fail({ 'bundle', '--root', root, 'missing' }, 'module "missing" is not in the bundle')
  end)
end)
