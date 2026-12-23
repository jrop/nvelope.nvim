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
  it(
    'exposes only the internal behind types.generate',
    function() assert.deep_equal(vim.tbl_keys(load_module()), { '_types' }) end
  )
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
