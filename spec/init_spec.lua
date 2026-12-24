local Test = require 'nvelope.vendor.test'
local files = require 'nvelope.files'
local h = require 'spec.helpers'
local scaffold = require 'nvelope.scaffold'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

local fixture = h.fixture
local slurp = h.slurp
local cli = h.cli
local read_lock, read_manifest = h.read_lock, h.read_manifest

after_each(h.remove_created)

--- Git's own URL rewriting, so an `owner/repo` clone reads from `dir`.
--- @param dir string
--- @return table<string, string> env
local function github_at(dir)
  return {
    GIT_CONFIG_COUNT = '1',
    GIT_CONFIG_KEY_0 = 'url.file://' .. dir .. '/.insteadOf',
    GIT_CONFIG_VALUE_0 = 'https://github.com/',
  }
end

--- test.nvim's sources, and those of what it vendors, read back from this
--- checkout's registry files: each file's module code, which follows the
--- loader on its first line, with its requires named as the packages name
--- themselves, e.g. `require 'test.dto'` and `require 'args'`.
--- @return table<string, string> path in the repository -> contents
local function test_nvim_sources()
  local sources = {}
  for path in pairs(assert(assert(read_lock('.').dependencies.test).files)) do
    local rel = path:match '^lua/nvelope/vendor/.-@%x+/(.+)$'
    if rel then
      local code = slurp(path):match '^[^\n]-function%(arg, %.%.%.%) (.*)end, %.%.%.%)\n[^\n]*\n$'
      local unprefixed = assert(code, path):gsub("'nvelope%.vendor%.[^']-@%x+%.", "'")
      sources['lua/' .. rel] = unprefixed
    end
  end
  return sources
end

--- A stand-in for github.com, holding `jrop/test.nvim` at the tag `init`
--- pins, so `init` installs offline. The stand-in serves the test.nvim this
--- checkout vendors, so the scaffolded spec runs under a real test.nvim.
--- @return table<string, string> env that points `https://github.com/` at it
local function hub()
  local dir = fixture {}
  local test_nvim = h.remote(dir .. '/jrop/test.nvim')
  test_nvim.commit(test_nvim_sources(), scaffold.TEST_REF)
  return github_at(dir)
end

--- A fresh project directory named `basename`, holding `files` (relative
--- path -> contents).
--- @param basename string
--- @param files table<string, string>?
--- @return string
local function project_dir(basename, files)
  local nested = {}
  for rel, content in pairs(files or {}) do
    nested[basename .. '/' .. rel] = content
  end
  local dir = fixture(nested) .. '/' .. basename
  vim.fn.mkdir(dir, 'p')
  return dir
end

--- @param dir string
--- @param argv string[]?
--- @param env table<string, string>?
--- @return vim.SystemCompleted
local function init(dir, argv, env)
  local cmd = { '-C', dir, 'init' }
  vim.list_extend(cmd, argv or {})
  return cli(cmd, env or hub())
end

--- @param dir string
--- @param cmd string[]
--- @param env table<string, string>?
--- @return vim.SystemCompleted
local function run_in(dir, cmd, env)
  return vim.system(cmd, { cwd = dir, text = true, env = env }):wait()
end

describe('init', function()
  it('scaffolds a project that passes fmt:check and nvl check', function()
    local dir = project_dir 'foo.nvim'
    assert.equal(init(dir).code, 0)

    local fmt = cli { '-C', dir, 'run', 'fmt:check' }
    assert.equal(fmt.code, 0, (fmt.stdout or '') .. (fmt.stderr or ''))
    local check = cli { '-C', dir, 'check' }
    assert.equal(check.code, 0, (check.stdout or '') .. (check.stderr or ''))
  end)

  it('names the project after its directory and vendors test.nvim as a dev dependency', function()
    local dir = project_dir 'foo.nvim'

    local proc = init(dir)

    assert.equal(proc.code, 0, proc.stderr)
    local manifest = read_manifest(dir)
    assert.equal(manifest.name, 'foo')
    assert.deep_equal(manifest.dev_dependencies.test, {
      repo = 'jrop/test.nvim',
      ref = scaffold.TEST_REF,
      entry = 'test',
    })
    assert.ok(vim.uv.fs_stat(dir .. '/lua/foo/vendor/test.lua'), 'test.nvim is not vendored')
  end)

  it('strips a leading nvim- from the directory', function()
    local prefixed = project_dir 'nvim-bar'
    assert.equal(init(prefixed).code, 0)
    assert.equal(read_manifest(prefixed).name, 'bar')
  end)

  it('takes the name it is given over the directory', function()
    local named = project_dir 'whatever.nvim'
    local proc = init(named, { 'baz' })
    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(read_manifest(named).name, 'baz')
    assert.ok(vim.uv.fs_stat(named .. '/lua/baz.lua'), 'lua/baz.lua is missing')
    assert.ok(vim.uv.fs_stat(named .. '/lua/baz/vendor/test.lua'), 'test.nvim is not vendored')
  end)

  it('creates a git repository in the project', function()
    local dir = project_dir 'foo.nvim'

    assert.equal(init(dir).code, 0)

    assert.ok(vim.uv.fs_stat(dir .. '/.git'), 'no git repository')
  end)

  it('has git ignore nvelope.local.json', function()
    local dir = project_dir 'foo.nvim'
    assert.equal(init(dir).code, 0)

    local proc = run_in(dir, { 'git', 'check-ignore', 'nvelope.local.json' })

    assert.equal(proc.code, 0, proc.stderr)
  end)

  it('has lua-language-server read the build outputs git ignores, but not dist', function()
    local dir = project_dir 'foo.nvim'
    assert.equal(init(dir).code, 0)

    local luarc = vim.json.decode(slurp(dir .. '/.luarc.json')) --[[@as table<string, unknown>]]

    assert.equal(luarc['workspace.useGitIgnore'], false)
    assert.deep_equal(luarc['workspace.ignoreDir'], { 'dist', '.git' })
  end)

  it('leaves a project inside a git work tree to that repository', function()
    local parent = fixture {}
    run_in(parent, { 'git', 'init', '-q' })
    local dir = parent .. '/foo.nvim'
    vim.fn.mkdir(dir, 'p')

    assert.equal(init(dir).code, 0)

    assert.is_nil(vim.uv.fs_stat(dir .. '/.git'))
  end)

  it('refuses a directory that already has nvelope.json', function()
    local manifest = '{ "name": "mine" }\n'
    local dir = project_dir('foo.nvim', { ['nvelope.json'] = manifest })

    local proc = init(dir)

    assert.equal(proc.code, 1, proc.stdout)
    assert.contains(proc.stderr or '', 'nvelope.json already exists')
    assert.equal(slurp(dir .. '/nvelope.json'), manifest)
    assert.is_nil(vim.uv.fs_stat(dir .. '/mise.toml'))
  end)

  it('keeps the files a directory already has, and reports each one', function()
    local gitignore = 'node_modules/\n'
    local dir = project_dir('foo.nvim', { ['.gitignore'] = gitignore })

    local proc = init(dir)

    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(slurp(dir .. '/.gitignore'), gitignore)
    assert.contains(proc.stdout or '', 'kept .gitignore')
    assert.ok(vim.uv.fs_stat(dir .. '/mise.toml'), 'mise.toml is missing')
  end)

  it('leaves a scaffold that `install` completes when the clone fails', function()
    local dir = project_dir 'foo.nvim'

    -- An empty hub has no test.nvim to clone.
    local proc = init(dir, {}, github_at(fixture {}))

    assert.equal(proc.code, 1, proc.stdout)
    assert.contains(proc.stderr or '', 'run `nvl install`')
    assert.ok(vim.uv.fs_stat(dir .. '/mise.toml'), 'mise.toml is missing')
    h.install(dir, {}, hub())
    assert.ok(vim.uv.fs_stat(dir .. '/lua/foo/vendor/test.lua'), 'test.nvim is not vendored')
  end)

  it('warns that a checkout pins a version that may be unreleased', function()
    local proc = init(project_dir 'foo.nvim')

    assert.equal(proc.code, 0, proc.stderr)
    assert.contains(
      proc.stderr or '',
      ('warning: pinned unreleased nvelope %s in mise.toml'):format(h.cli_version())
    )
  end)

  it('scaffolds a module whose spec passes under the vendored runner', function()
    local dir = project_dir 'foo.nvim'
    assert.equal(init(dir).code, 0)

    local proc = run_in(dir, { 'nvim', '--clean', '-l', 'lua/foo/vendor/test.lua' })

    assert.equal(proc.code, 0, (proc.stdout or '') .. (proc.stderr or ''))
    assert.contains(proc.stdout or '', 'spec/foo_spec.lua')
    assert.contains(proc.stdout or '', '1 passed, 0 failed')
  end)

  --- A directory with a `mise` whose `mise exec -- nvl` runs this checkout.
  --- @return string
  local function fake_mise()
    local bin = fixture {
      mise = ('#!/bin/sh\nshift 3\nexec nvim --clean -l %s "$@"\n'):format(
        vim.fn.fnamemodify('lua/nvelope.lua', ':p')
      ),
    }
    vim.uv.fs_chmod(bin .. '/mise', tonumber('755', 8) --[[@as integer]])
    return bin
  end

  it('writes a .nvim.lua whose :make lists the findings of nvl check', function()
    local dir = project_dir 'foo.nvim'
    assert.equal(init(dir).code, 0)
    files.write(dir .. '/lua/foo.lua', "local M = {}\nlocal old = 1\nM.sum = 'a' + 1\nreturn M\n")
    local script = dir .. '/make.lua'
    files.write(
      script,
      table.concat({
        "dofile '.nvim.lua'",
        "vim.cmd 'silent make!'",
        'for _, item in ipairs(vim.fn.getqflist()) do',
        '  if item.valid == 1 then',
        "    io.stdout:write(('%s %d %d %s %s\\n'):format(vim.fn.bufname(item.bufnr), item.lnum, item.col, item.type, item.text))",
        '  end',
        'end',
      }, '\n')
    )

    local proc = vim.system({ 'nvim', '--clean', '-l', script }, {
      cwd = dir,
      text = true,
      env = { PATH = fake_mise() .. ':' .. (vim.env.PATH or '') },
    }):wait()

    assert.equal(proc.code, 0, proc.stderr)
    assert.contains(proc.stdout or '', 'lua/foo.lua 2 7 w unused-local: ')
    assert.contains(proc.stdout or '', 'lua/foo.lua 3 9 e operand-type-mismatch: ')
  end)

  it(
    'writes a .nvim.lua that rebuilds and reloads the build outputs when a Lua file is saved',
    function()
      local dir = project_dir 'foo.nvim'
      assert.equal(init(dir).code, 0)
      local module = dir .. '/lua/foo/opts.lua'
      files.write(
        module,
        table.concat({
          "local types = require 'foo.types'",
          '---@class foo.Opts',
          '---@field name string',
          "return function(opts) return types.check(opts, 'foo.Opts') end",
          '',
        }, '\n')
      )
      files.write(
        dir .. '/lua/foo/types.build.lua',
        "return require('foo.vendor.nvl.types').generate()\n"
      )
      assert.equal(cli({ '-C', dir, 'build' }).code, 0)
      local script = dir .. '/save.lua'
      files.write(
        script,
        table.concat({
          "vim.opt.rtp:prepend '.'",
          "dofile '.nvim.lua'",
          "local check = require 'foo.opts'",
          'assert(not pcall(check, { name = 1 }))',
          "vim.cmd.edit 'lua/foo/opts.lua'",
          "vim.api.nvim_buf_set_lines(0, 2, 3, true, { '---@field name integer' })",
          'vim.cmd.write()',
          'local ok = vim.wait(20000, function() return pcall(check, { name = 1 }) end, 50)',
          "io.stdout:write(ok and 'reloaded' or 'stale')",
        }, '\n')
      )

      local proc = vim.system({ 'nvim', '--clean', '-l', script }, {
        cwd = dir,
        text = true,
        env = { PATH = fake_mise() .. ':' .. (vim.env.PATH or '') },
      }):wait()

      assert.equal(proc.code, 0, proc.stderr)
      assert.equal(proc.stdout, 'reloaded')
    end
  )

  it('writes a GitHub workflow that runs the ci script', function()
    local dir = project_dir 'foo.nvim'
    assert.equal(init(dir).code, 0)

    local workflow = slurp(dir .. '/.github/workflows/ci.yaml')
    assert.contains(workflow, 'jdx/mise-action')
    assert.contains(workflow, 'run: nvl run ci')
  end)

  it('writes a mise.toml that pins the tools, and leaves the scripts to nvelope.json', function()
    local dir = project_dir 'foo.nvim'
    assert.equal(init(dir).code, 0)

    local mise_toml = slurp(dir .. '/mise.toml')
    assert.contains(mise_toml, ('"github:jrop/nvelope.nvim" = "%s"'):format(h.cli_version()))
    assert.ok(not mise_toml:find('[tasks', 1, true), mise_toml)
    assert.ok(not mise_toml:find('emmylua', 1, true), mise_toml)
    local manifest =
      h.read_json(dir .. '/nvelope.json') --[[@as { scripts: table<string, string> }]]
    local scripts = manifest.scripts
    local names = vim.tbl_keys(scripts)
    table.sort(names)
    assert.deep_equal(
      names,
      { 'ci', 'fmt', 'fmt:check', 'lint', 'test', 'test:all', 'test:coverage' }
    )
  end)

  it('writes a lint script that finds nothing to report in the new project', function()
    local dir = project_dir 'foo.nvim'
    assert.equal(init(dir).code, 0)

    local proc = cli { '-C', dir, 'run', 'lint' }
    assert.equal(proc.code, 0, proc.stdout)
    assert.contains(proc.stdout or '', '0 errors, 0 warnings')
  end)

  it('writes a test script that builds, then runs the specs with its arguments', function()
    local dir = project_dir 'foo.nvim'
    assert.equal(init(dir).code, 0)
    files.write(dir .. '/lua/foo/data.build.lua', 'return { answer = 42 }\n')

    local proc = cli { '-C', dir, 'run', 'test', '--', '--filter', 'no such case' }
    assert.contains(proc.stdout or '', 'built lua/foo/data.lua')
    assert.contains(proc.stdout or '', '0 passed')

    proc = cli { '-C', dir, 'run', 'test' }
    assert.equal(proc.code, 0, proc.stderr)
    assert.contains(proc.stdout or '', '1 passed, 0 failed')
  end)

  it('stops a script with a hint to run `nvl install` in a fresh clone', function()
    local dir = project_dir 'foo.nvim'
    assert.equal(init(dir).code, 0)
    -- git ignores the vendored runner, so a fresh clone lacks it.
    assert(os.remove(dir .. '/lua/foo/vendor/test.lua'))

    local proc = cli { '-C', dir, 'run', 'ci' }
    assert.equal(proc.code, 1)
    assert.equal(proc.stderr, 'nvl: not installed: test; run `nvl install`\n')
  end)

  it('writes a GitHub workflow that restores the dev dependencies first', function()
    local dir = project_dir 'foo.nvim'
    assert.equal(init(dir).code, 0)

    local workflow = slurp(dir .. '/.github/workflows/ci.yaml')
    local install = workflow:find('run: nvl install --frozen', 1, true)
    local ci = workflow:find('run: nvl run ci', 1, true)
    assert.ok(install and ci and install < ci, workflow)
  end)
end)
