local Test = require 'nvelope.vendor.test'
local h = require 'spec.helpers'
local scaffold = require 'nvelope.scaffold'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

local fixture = h.fixture
local slurp = h.slurp
local cli = h.cli
local read_json = h.read_json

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
  for path in pairs(read_json('nvelope.lock.json').dependencies.test.files) do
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
  it('scaffolds a project that passes its own fmt:check and lint', function()
    for _, tool in ipairs { 'stylua', 'emmylua_check' } do
      if vim.fn.executable(tool) == 0 then return Test.pending(tool .. ' is not installed') end
    end
    local dir = project_dir 'foo.nvim'
    assert.equal(init(dir).code, 0)

    -- stylua would reformat the vendored runner, so its locked hash would no
    -- longer match; passing the check means the scaffold ignores it.
    local fmt = run_in(dir, { 'stylua', '--check', '.' })
    assert.equal(fmt.code, 0, fmt.stdout)
    local lint = run_in(dir, { 'emmylua_check', '--warnings-as-errors', '.' })
    assert.equal(lint.code, 0, (lint.stdout or '') .. (lint.stderr or ''))
  end)

  it('lints with the runtime of the default Neovim, which nvl nvim env gives', function()
    for _, tool in ipairs { 'mise', 'emmylua_check' } do
      if vim.fn.executable(tool) == 0 then return Test.pending(tool .. ' is not installed') end
    end
    local dir = project_dir 'foo.nvim'
    assert.equal(init(dir).code, 0)
    -- The class exists only in the fake release's runtime, so the check passes
    -- only when lint reads that runtime.
    local releases = h.fake_neovim {
      {
        tag = 'v0.12.6',
        files = {
          ['share/nvim/runtime/lua/probe.lua'] = '---@class FakeRuntimeProbe\n',
          ['share/nvim/runtime/lua/vim.lua'] = '---@type table<string, any>\nvim = {}\n',
        },
      },
    }
    local file = assert(io.open(dir .. '/lua/foo/probe.lua', 'wb'))
    file:write '---@type FakeRuntimeProbe?\nlocal probe\nreturn probe\n'
    file:close()
    local bin = fixture {
      nvl = ('#!/bin/sh\nexec nvim --clean -l %s/lua/nvelope.lua "$@"\n'):format(vim.fn.getcwd()),
    }
    vim.uv.fs_chmod(bin .. '/nvl', 493)
    local env = vim.tbl_extend('force', releases.env, {
      PATH = bin .. ':' .. vim.env.PATH,
      VIMRUNTIME = '',
      MISE_TRUSTED_CONFIG_PATHS = dir,
      MISE_TASK_RUN_AUTO_INSTALL = 'false',
      MISE_EXEC_AUTO_INSTALL = 'false',
    })
    local lint = run_in(dir, { 'mise', 'run', 'lint' }, env)
    assert.equal(lint.code, 0, (lint.stdout or '') .. (lint.stderr or ''))
  end)

  it('names the project after its directory and vendors test.nvim as a dev dependency', function()
    local dir = project_dir 'foo.nvim'

    local proc = init(dir)

    assert.equal(proc.code, 0, proc.stderr)
    local manifest = read_json(dir .. '/nvelope.json')
    assert.equal(manifest.name, 'foo')
    assert.deep_equal(manifest.dev_dependencies.test, {
      repo = 'jrop/test.nvim',
      ref = scaffold.TEST_REF,
      entry = 'test',
    })
    assert.ok(vim.uv.fs_stat(dir .. '/lua/foo/vendor/test.lua'), 'test.nvim is not vendored')
  end)

  it('strips a leading nvim- from the directory, unless a name is given', function()
    local prefixed = project_dir 'nvim-bar'
    assert.equal(init(prefixed).code, 0)
    assert.equal(read_json(prefixed .. '/nvelope.json').name, 'bar')

    local named = project_dir 'whatever.nvim'
    local proc = init(named, { 'baz' })
    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(read_json(named .. '/nvelope.json').name, 'baz')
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

    local luarc = vim.json.decode(slurp(dir .. '/.luarc.json'))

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

  it('writes a GitHub workflow that runs the ci task', function()
    local dir = project_dir 'foo.nvim'
    assert.equal(init(dir).code, 0)

    local workflow = slurp(dir .. '/.github/workflows/ci.yaml')
    assert.contains(workflow, 'jdx/mise-action')
    assert.contains(workflow, 'run: mise run ci')
  end)

  it('writes a mise.toml that pins this nvelope and runs the test grid through nvl nvim', function()
    local dir = project_dir 'foo.nvim'
    assert.equal(init(dir).code, 0)

    local mise_toml = slurp(dir .. '/mise.toml')
    assert.contains(mise_toml, ('"github:jrop/nvelope.nvim" = "%s"'):format(h.cli_version()))
    assert.contains(mise_toml, 'nvl nvim@"$v" --clean -l lua/foo/vendor/test.lua')
    -- mise refuses to read a config it has not been told to trust.
    local proc = run_in(
      dir,
      { 'mise', 'tasks', 'ls', '--no-header' },
      { MISE_TRUSTED_CONFIG_PATHS = dir }
    )
    assert.equal(proc.code, 0, proc.stderr)
    local tasks = vim.tbl_map(
      function(line) return line:match '^(%S+)' end,
      vim.split(vim.trim(proc.stdout or ''), '\n')
    )
    table.sort(tasks)
    assert.deep_equal(
      tasks,
      { 'ci', 'fmt', 'fmt:check', 'lint', 'test', 'test:all', 'test:coverage' }
    )
  end)

  it('stops lint and the specs with a hint to run `nvl install` in a fresh clone', function()
    if vim.fn.executable 'mise' == 0 then return Test.pending 'mise is not installed' end
    local dir = project_dir 'foo.nvim'
    assert.equal(init(dir).code, 0)
    -- git ignores the vendored runner, so a fresh clone lacks it.
    assert(os.remove(dir .. '/lua/foo/vendor/test.lua'))
    local env = {
      MISE_TRUSTED_CONFIG_PATHS = dir,
      MISE_TASK_RUN_AUTO_INSTALL = 'false',
      MISE_EXEC_AUTO_INSTALL = 'false',
    }

    for _, task in ipairs { { 'lint' }, { 'test' }, { 'test:all' }, { 'test:coverage' } } do
      local proc = run_in(dir, vim.list_extend({ 'mise', 'run' }, task), env)
      assert.ok(proc.code ~= 0, task[1] .. ' passed in a fresh clone')
      assert.contains(proc.stderr or '', 'lua/foo/vendor/test.lua is missing: run `nvl install`')
    end
  end)

  it('writes a GitHub workflow that restores the dev dependencies first', function()
    local dir = project_dir 'foo.nvim'
    assert.equal(init(dir).code, 0)

    local workflow = slurp(dir .. '/.github/workflows/ci.yaml')
    local install = workflow:find('run: nvl install --frozen', 1, true)
    local ci = workflow:find('run: mise run ci', 1, true)
    assert.ok(install and ci and install < ci, workflow)
  end)
end)
