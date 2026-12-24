local Test = require 'nvelope.vendor.test'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

local cli = h.cli
local slurp = h.slurp

after_each(h.remove_created)

local fake = h.fake_neovim

--- @param releases { env: table<string, string> }
--- @param argv string[]
--- @return string stdout
local function nvl_ok(releases, argv)
  local proc = cli(argv, releases.env)
  assert.equal(proc.code, 0, proc.stderr)
  return proc.stdout or ''
end

--- @param releases { env: table<string, string> }
--- @param argv string[]
--- @param message string
local function nvl_fails(releases, argv, message)
  local proc = cli(argv, releases.env)
  assert.equal(proc.code, 1, proc.stdout)
  assert.contains(proc.stderr or '', message)
end

describe('nvl nvim', function()
  it('installs an exact version, verified by its digest, and finds it offline after', function()
    local releases = fake { { tag = 'v0.11.7' } }

    assert.equal(nvl_ok(releases, { 'nvim', 'install', '0.11.7' }), 'installed nvim 0.11.7\n')
    local path = vim.trim(nvl_ok(releases, { 'nvim', 'path', '0.11.7' }))
    assert.equal(path, releases.cache .. '/0.11.7/nvim-fake/bin/nvim')
    assert.equal(
      vim.system({ path, '--version' }, { text = true }):wait().stdout,
      'nvim v0.11.7 --version\n'
    )

    os.remove(releases.dir .. '/releases')
    assert.equal(
      nvl_ok(releases, { 'nvim', 'install', 'v0.11.7' }),
      'nvim 0.11.7 is already installed\n'
    )
    assert.equal(nvl_ok(releases, { 'nvim', 'ls' }), '0.11.7\n')
  end)

  it('verifies a version by its shasum.txt or its .sha256sum file', function()
    local releases =
      fake { { tag = 'v0.11.0', sums = 'shasum' }, { tag = 'v0.10.4', sums = 'sha256sum' } }
    nvl_ok(releases, { 'nvim', 'install', '0.11.0', '0.10.4' })
    assert.equal(nvl_ok(releases, { 'nvim', 'ls' }), '0.10.4\n0.11.0\n')
  end)

  it('refuses a download whose sha256 differs, and keeps nothing of it', function()
    local releases = fake { { tag = 'v0.11.7', sums = 'wrong' } }
    nvl_fails(releases, { 'nvim', 'install', '0.11.7' }, 'does not match its sha256')
    assert.equal(nvl_ok(releases, { 'nvim', 'ls' }), 'no Neovim version is installed\n')
    assert.deep_equal(vim.fn.readdir(releases.cache), {})
  end)

  it('takes an exact version that Neovim released, or nightly', function()
    local releases = fake { { tag = 'v0.11.7' } }
    nvl_fails(
      releases,
      { 'nvim', 'install', '0.11' },
      "nvl: expected an exact version, such as 0.11.7, or nightly; got '0.11'"
    )
    nvl_fails(
      releases,
      { 'nvim', 'install', '0.99.0' },
      'nvl: Neovim has no release 0.99.0; see nvl nvim ls-remote'
    )
  end)

  it('runs a version with the arguments after --, and exits with its status', function()
    local releases = fake { { tag = 'v0.11.7' } }
    assert.equal(
      nvl_ok(releases, { 'nvim', 'exec', '0.11.7', '--', '--clean', '-l', 'x.lua' }),
      'nvim v0.11.7 --clean -l x.lua\n'
    )
    assert.equal(
      nvl_ok(releases, { 'nvim@0.11.7', '--headless', '-c', 'q' }),
      'nvim v0.11.7 --headless -c q\n'
    )
    local env = vim.tbl_extend('force', releases.env, { FAKE_NVIM_EXIT = '3' })
    local proc = cli({ 'nvim@0.11.7', '-V' }, env)
    assert.equal(proc.code, 3)
    assert.equal(proc.stdout, 'nvim v0.11.7 -V\n')
  end)

  it('runs a version with its own nvim first on PATH, and its own runtime', function()
    local releases = fake { { tag = 'v0.11.7' } }
    local root = releases.cache .. '/0.11.7/nvim-fake'
    local env = vim.tbl_extend('force', releases.env, { VIMRUNTIME = vim.env.VIMRUNTIME })
    local proc = cli({ 'nvim@0.11.7', '--env' }, env)
    assert.equal(
      proc.stdout,
      ('%s/bin/nvim\n%s/share/nvim/runtime\n'):format(root, root),
      proc.stderr
    )
  end)

  it('prints the shell exports that put a version first on PATH', function()
    local releases = fake { { tag = 'v0.11.7' } }
    local root = releases.cache .. '/0.11.7/nvim-fake'
    assert.equal(
      nvl_ok(releases, { 'nvim', 'env', '0.11.7' }),
      ('export PATH="%s/bin:$PATH"\nexport VIMRUNTIME="%s/share/nvim/runtime"\n'):format(root, root)
    )
  end)

  it('removes an installed version', function()
    local releases = fake { { tag = 'v0.11.7' } }
    nvl_ok(releases, { 'nvim', 'install', '0.11.7' })
    assert.equal(nvl_ok(releases, { 'nvim', 'remove', '0.11.7' }), 'removed nvim 0.11.7\n')
    assert.equal(nvl_ok(releases, { 'nvim', 'ls' }), 'no Neovim version is installed\n')
    nvl_fails(releases, { 'nvim', 'remove', '0.11.7' }, 'nvl: nvim 0.11.7 is not installed')
  end)

  it('lists the exact versions Neovim released, and nightly', function()
    local releases =
      fake { { tag = 'nightly' }, { tag = 'stable' }, { tag = 'v0.11.7' }, { tag = 'v0.9.5' } }
    assert.equal(nvl_ok(releases, { 'nvim', 'ls-remote' }), 'nightly\n0.11.7\n0.9.5\n')
  end)

  describe('nightly', function()
    --- @param releases { cache: string }
    --- @param hours integer
    local function checked_hours_ago(releases, hours)
      local path = releases.cache .. '/nightly/install.json'
      local install = vim.json.decode(slurp(path)) --[[@as table<string, unknown>]]
      install.checked_at = os.time() - hours * 3600
      h.write_json(path, install)
    end

    it('is used as it is for a day after it was checked', function()
      local releases = fake { { tag = 'nightly', updated_at = '2026-01-01T00:00:00Z' } }
      nvl_ok(releases, { 'nvim', 'install', 'nightly' })
      os.remove(releases.dir .. '/releases')
      checked_hours_ago(releases, 23)
      assert.equal(
        nvl_ok(releases, { 'nvim', 'install', 'nightly' }),
        'nvim nightly is already installed\n'
      )
    end)

    it('is downloaded again after a day, when its release changed', function()
      local old = fake { { tag = 'nightly', updated_at = '2026-01-01T00:00:00Z' } }
      nvl_ok(old, { 'nvim', 'install', 'nightly' })
      checked_hours_ago(old, 25)
      assert.equal(
        nvl_ok(old, { 'nvim', 'install', 'nightly' }),
        'nvim nightly is already installed\n'
      )

      checked_hours_ago(old, 25)
      local new = fake { { tag = 'nightly', updated_at = '2026-01-02T00:00:00Z' } }
      local env = vim.tbl_extend('force', new.env, { XDG_CACHE_HOME = old.env.XDG_CACHE_HOME })
      local proc = cli({ 'nvim', 'install', 'nightly' }, env)
      assert.equal(proc.stdout, 'installed nvim nightly\n', proc.stderr)
    end)

    it('is used as it is when its release cannot be read', function()
      local releases = fake { { tag = 'nightly', updated_at = '2026-01-01T00:00:00Z' } }
      nvl_ok(releases, { 'nvim', 'install', 'nightly' })
      checked_hours_ago(releases, 25)
      os.remove(releases.dir .. '/releases')
      local proc = cli({ 'nvim@nightly', 'x' }, releases.env)
      assert.equal(proc.code, 0, proc.stderr)
      assert.equal(proc.stdout, 'nvim nightly x\n')
      assert.contains(proc.stderr or '', 'using nvim nightly from 2026-01-01T00:00:00Z')
    end)

    it('is compared with its release at once by upgrade', function()
      local old = fake { { tag = 'nightly', updated_at = '2026-01-01T00:00:00Z' } }
      nvl_ok(old, { 'nvim', 'install', 'nightly' })
      local new = fake { { tag = 'nightly', updated_at = '2026-01-02T00:00:00Z' } }
      local env = vim.tbl_extend('force', new.env, { XDG_CACHE_HOME = old.env.XDG_CACHE_HOME })
      assert.equal(cli({ 'nvim', 'upgrade', 'nightly' }, env).stdout, 'installed nvim nightly\n')
      nvl_fails(
        old,
        { 'nvim', 'upgrade', '0.11.7' },
        'nvl: 0.11.7 is an exact version, so it never changes; only nightly upgrades'
      )
    end)
  end)
end)
