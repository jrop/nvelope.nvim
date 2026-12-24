local Test = require 'nvelope.vendor.test'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

after_each(h.remove_created)

--- @param scripts unknown
--- @param files table<string, string>?
--- @return string dir
local function project(scripts, files)
  return h.fixture(vim.tbl_extend('force', {
    ['nvelope.json'] = vim.json.encode { name = 'foo', scripts = scripts },
  }, files or {}))
end

--- @param dir string
--- @param argv string[]
--- @param env table<string, string>?
--- @return vim.SystemCompleted
local function run(dir, argv, env)
  return h.cli(vim.list_extend({ '-C', dir, 'run' }, argv), env)
end

describe('nvl run', function()
  it('runs a script in the project folder, and exits with its status', function()
    local dir = project { where = 'pwd', fails = 'echo no >&2; exit 3' }

    local proc = run(dir, { 'where' })
    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(vim.uv.fs_realpath(vim.trim(proc.stdout or '')), vim.uv.fs_realpath(dir))

    proc = run(dir, { 'fails' })
    assert.equal(proc.code, 3)
    assert.equal(proc.stderr, 'no\n')
  end)

  it('fails when a signal ends the script', function()
    local proc = run(project { crash = 'kill -SEGV $$' }, { 'crash' })
    assert.equal(proc.code, 139)
  end)

  it('passes the arguments after -- to the end of the script, unsplit', function()
    local dir = project { show = [[true && printf '[%s]']] }
    local proc = run(dir, { 'show', '--', '--filter', "it's a case" })
    assert.equal(proc.stdout, "[--filter][it's a case]", proc.stderr)
  end)

  it('lists the scripts when it is given none', function()
    local proc = run(project { test = 'nvim -l t.lua', fmt = 'stylua .' }, {})
    assert.equal(proc.stdout, 'fmt   stylua .\ntest  nvim -l t.lua\n', proc.stderr)
    assert.equal(run(project(nil), {}).stdout, 'nvelope.json has no scripts\n')
  end)

  it('names the problem with an unknown script or a malformed one', function()
    local proc = run(project { fmt = 'stylua .' }, { 'fnt' })
    assert.equal(proc.code, 1)
    assert.equal(proc.stderr, 'nvl: nvelope.json has no script fnt; its scripts are fmt\n')

    proc = run(project { fmt = { 'stylua', '.' } }, { 'fmt' })
    assert.equal(proc.code, 1)
    assert.contains(proc.stderr or '', 'nvl: nvelope.json: scripts')
  end)

  it('runs the same nvl inside a script, even when PATH has none', function()
    local dir = project { outer = 'nvl run inner', inner = 'nvl --version' }
    local proc = run(dir, { 'outer' })
    assert.equal(proc.stdout, h.cli({ '--version' }).stdout, proc.stderr)
  end)

  it('gives a script the runtime of the Neovim that runs nvl', function()
    local proc = run(project { runtime = 'echo "$VIMRUNTIME"' }, { 'runtime' })
    assert.equal(vim.trim(proc.stdout or ''), vim.env.VIMRUNTIME)
  end)

  it('gives a script the Neovim that --neovim names', function()
    local releases = h.fake_neovim { { tag = 'v0.11.7' } }
    local dir = project { env = 'nvim --env' }
    local proc = run(dir, { '--neovim', '0.11.7', 'env' }, releases.env)
    local root = releases.cache .. '/0.11.7/nvim-fake'
    assert.equal(
      proc.stdout,
      ('%s/bin/nvim\n%s/share/nvim/runtime\n'):format(root, root),
      proc.stderr
    )
  end)

  it('runs a script on each listed Neovim, and names every one that fails', function()
    local releases = h.fake_neovim { { tag = 'v0.10.4' }, { tag = 'v0.11.7' }, { tag = 'v0.12.0' } }
    local dir = project { t = [[nvim t; case "$(nvim)" in *v0.11.7*) ;; *) exit 5;; esac]] }
    local proc = run(dir, { '--neovim', '0.10.4,0.11.7,0.12.0', 't' }, releases.env)
    assert.equal(proc.code, 1)
    assert.equal(
      proc.stdout,
      table.concat({
        '--- Neovim 0.10.4',
        'nvim v0.10.4 t',
        '--- Neovim 0.11.7',
        'nvim v0.11.7 t',
        '--- Neovim 0.12.0',
        'nvim v0.12.0 t',
        '',
      }, '\n')
    )
    assert.equal(proc.stderr, 'nvl: t failed on Neovim 0.10.4, 0.12.0\n')
  end)

  it('checks every listed version before it runs the script', function()
    local releases = h.fake_neovim { { tag = 'v0.11.7' } }
    local dir = project { t = 'echo ran' }
    local proc = run(dir, { '--neovim', '0.11.7,0.12', 't' }, releases.env)
    assert.equal(proc.code, 1)
    assert.equal(proc.stdout, '')
    assert.contains(
      proc.stderr or '',
      "expected an exact version, such as 0.11.7, or nightly; got '0.12'"
    )
  end)

  it('stops with a hint to install when a vendored dependency is missing', function()
    local dep = h.remote()
    dep.commit({ ['lua/dep.lua'] = 'return {}\n' }, 'v1.0.0')
    local dir = project { t = 'echo ran' }
    local installed = h.cli { '-C', dir, 'install', '--dev', dep.url .. '@v1.0.0', 'dep' }
    assert.equal(installed.code, 0, installed.stderr)
    assert.equal(run(dir, { 't' }).stdout, 'ran\n')

    assert(os.remove(dir .. '/lua/foo/vendor/dep.lua'))
    local proc = run(dir, { 't' })
    assert.equal(proc.code, 1)
    assert.equal(proc.stdout, '')
    assert.equal(proc.stderr, 'nvl: not installed: dep; run `nvl install`\n')
  end)
end)
