local Test = require 'nvelope.vendor.test'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

local cli = h.cli
local fixture = h.fixture
local compile_bundle = h.compile_bundle
local run_fail = h.run_fail
local run_ok = h.run_ok
local install = h.install
local remote = h.remote
local slurp = h.slurp
local load_bundle = h.load_bundle
local require_vendored = h.require_vendored

after_each(h.remove_created)

--- Run `lua` in a child Neovim whose runtimepath starts with `project`.
--- @param project string
--- @param lua string
--- @return string
local function run_in(project, lua)
  local script = project .. '-out/run.lua'
  vim.fn.mkdir(project .. '-out', 'p')
  local f = assert(io.open(script, 'wb'))
  f:write(lua)
  f:close()
  local cmd = { 'nvim', '--clean', '--cmd', 'set rtp^=' .. project, '-l', script }
  local proc = vim.system(cmd, { text = true }):wait()
  assert.equal(proc.code, 0, proc.stderr)
  return proc.stdout or ''
end

describe('virtual modules', function()
  it('embeds a file referenced by embed.text in a production bundle', function()
    local project = fixture {
      ['lua/my/init.lua'] = table.concat({
        "local embed = require 'my.vendor.nvl.embed'",
        "return { query = embed.text('queries/a.scm') }",
        '',
      }, '\n'),
      ['queries/a.scm'] = '(identifier) @variable\n',
    }

    local value = compile_bundle(project .. '/lua', 'my')()
    assert.equal(value.query, '(identifier) @variable\n')
  end)

  it('preserves contents and line numbers when the file has quotes and newlines', function()
    local content = 'line one "quoted"\nline two \\ end\n'
    local err, module, line = h.run_entry(
      table.concat({
        "local embed = require 'my.vendor.nvl.embed'",
        "local query = embed.text('queries/a.scm')",
        'local value = query',
        "error('boom')",
      }, '\n'),
      nil,
      { ['queries/a.scm'] = content }
    )
    assert.contains(tostring(err), 'boom')
    assert.equal(line, 4)
    assert.ok(module:find('line one \\"quoted\\"\\010line two \\\\ end\\010', 1, true) ~= nil)
  end)

  it('inlines build metadata in a production bundle', function()
    local project = fixture {}
    local repo = remote(project)
    local commit = repo.commit({
      ['lua/my/init.lua'] = table.concat({
        "local build = require 'my.vendor.nvl.build'",
        'return { mode = build.mode, version = build.version, commit = build.commit }',
        '',
      }, '\n'),
    }, 'v1.2.3')

    local value = compile_bundle(project .. '/lua', 'my')()
    assert.deep_equal(value, { mode = 'production', version = '1.2.3', commit = commit })
  end)

  it('removes branches chosen by build.mode before bundling', function()
    local value, module = h.run_entry(table.concat({
      "local build = require 'my.vendor.nvl.build'",
      "local embed = require 'my.vendor.nvl.embed'",
      'local M = {}',
      "if build.mode == 'production' then",
      "  M.value = 'production branch'",
      'else',
      "  M.value = 'development branch'",
      "  M.query = embed.text('queries/missing.scm')",
      'end',
      'return M',
      '',
    }, '\n'))
    assert.deep_equal(value, { value = 'production branch' })
    assert.is_nil((module:find('development branch', 1, true)))
  end)

  it('does not read assets inside a branch removed by a define', function()
    local project = fixture {
      ['lua/my/init.lua'] = table.concat({
        "local embed = require 'my.vendor.nvl.embed'",
        'local M = {}',
        'if __DEV__ then',
        "  M.missing = embed.text('queries/missing.scm')",
        'end',
        'return M',
        '',
      }, '\n'),
    }
    local value = compile_bundle(project .. '/lua', 'my', { define = { __DEV__ = 'false' } })()
    assert.deep_equal(value, {})
  end)

  it('leaves a variable alone that only has the name of the one that holds a module', function()
    local value = h.run_entry(
      table.concat({
        "local embed = require 'my.vendor.nvl.embed'",
        'local function read(embed, path) return embed.text(path) end',
        "local fake = { text = function(path) return 'fake ' .. path end }",
        "return { read(fake, 'a'), embed.text 'queries/a.scm' }",
        '',
      }, '\n'),
      nil,
      { ['queries/a.scm'] = 'real' }
    )
    assert.deep_equal(value, { 'fake a', 'real' })
  end)

  it('rejects a missing asset, a dynamic path, and an unknown method', function()
    local function build_fails(entry, pattern)
      local root = fixture { ['entry.lua'] = entry }
      run_fail({ 'bundle', '--root', root, '--out', root .. '-out/entry.lua', 'entry' }, pattern)
    end

    build_fails(
      table.concat({
        "local embed = require 'my.vendor.nvl.embed'",
        "return embed.text('queries/missing.scm')",
      }, '\n'),
      'cannot embed queries/missing.scm'
    )
    build_fails(
      table.concat({
        "local embed = require 'my.vendor.nvl.embed'",
        'local path = "queries/a.scm"',
        'return embed.text(path)',
      }, '\n'),
      'needs a literal path'
    )
    build_fails(
      table.concat({
        "local embed = require 'my.vendor.nvl.embed'",
        "return embed.bytes('queries/a.scm')",
      }, '\n'),
      "virtual module 'embed' has no method bytes"
    )
    build_fails(
      table.concat({
        "local build = require 'my.vendor.nvl.build'",
        'return build.arch',
      }, '\n'),
      'my.vendor.nvl.build has no field arch'
    )
    build_fails(
      table.concat({
        "local build = require 'my.vendor.nvl.build'",
        "build.version = 'changed'",
        'return build',
      }, '\n'),
      'cannot assign to my.vendor.nvl.build, a module of constants'
    )
  end)

  it('installs every virtual module, for git to commit, when source uses none', function()
    local project = fixture {
      ['nvelope.json'] = vim.json.encode { name = 'myplug' },
      ['lua/myplug/init.lua'] = 'return {}\n',
    }

    install(project, {})
    for _, kind in ipairs { 'build', 'embed', 'types' } do
      assert.ok(vim.uv.fs_stat(('%s/lua/myplug/vendor/nvl/%s.lua'):format(project, kind)))
    end
    assert.ok(not slurp(project .. '/lua/myplug/vendor/.gitignore'):find('/nvl/', 1, true))
    assert.equal(
      run_in(project, 'local b = require("myplug.vendor.nvl.build"); io.stdout:write(b.mode)'),
      'development'
    )
  end)

  it('generates a development build module with development values', function()
    local project = fixture {
      ['nvelope.json'] = vim.json.encode { name = 'myplug' },
      ['lua/myplug/init.lua'] = table.concat({
        "local build = require 'myplug.vendor.nvl.build'",
        'return { mode = build.mode, version = build.version, commit = build.commit }',
        '',
      }, '\n'),
    }

    install(project, {})
    local dev = project .. '/lua/myplug/vendor/nvl/build.lua'
    assert.ok(vim.uv.fs_stat(dev))
    assert.equal(
      run_in(
        project,
        'local b = require("myplug"); io.stdout:write(b.mode, " ", b.version, " ", b.commit)'
      ),
      'development dev dev'
    )
  end)

  it('reports restored virtual module files during install', function()
    local project = fixture {
      ['nvelope.json'] = vim.json.encode { name = 'myplug' },
      ['lua/myplug/init.lua'] = 'return {}\n',
    }
    install(project, {})
    local up_to_date = cli { '-C', project, 'install' }
    assert.equal(up_to_date.code, 0, up_to_date.stderr)
    assert.equal(up_to_date.stdout, 'dependencies are up to date\n')

    os.remove(project .. '/lua/myplug/vendor/nvl/build.lua')
    local one = cli { '-C', project, 'install' }
    assert.equal(one.code, 0, one.stderr)
    assert.equal(one.stdout, 'restored virtual module build\n')

    os.remove(project .. '/lua/myplug/vendor/nvl/build.lua')
    os.remove(project .. '/lua/myplug/vendor/nvl/embed.lua')
    local both = cli { '-C', project, 'install' }
    assert.equal(both.code, 0, both.stderr)
    assert.equal(both.stdout, 'restored virtual module build\nrestored virtual module embed\n')
  end)

  it('generates and restores a development module during install', function()
    local project = fixture {
      ['nvelope.json'] = vim.json.encode { name = 'myplug' },
      ['lua/myplug/init.lua'] = table.concat({
        "local embed = require 'myplug.vendor.nvl.embed'",
        "return { query = embed.text('queries/a.scm') }",
        '',
      }, '\n'),
      ['queries/a.scm'] = 'development contents\n',
    }

    install(project, {})
    local dev = project .. '/lua/myplug/vendor/nvl/embed.lua'
    assert.ok(vim.uv.fs_stat(dev))
    assert.ok(not slurp(project .. '/lua/myplug/vendor/.gitignore'):find('/nvl/', 1, true))
    assert.equal(
      run_in(project, 'io.stdout:write(require("myplug").query)'),
      'development contents\n'
    )

    local out = project .. '-out/myplug.lua'
    local result = run_ok { '-C', project, 'bundle', '--out', out, 'myplug' }
    assert.equal(result.modules, 1)
    assert.equal(load_bundle(out)().query, 'development contents\n')

    assert(os.remove(dev))
    install(project, {})
    assert.ok(vim.uv.fs_stat(dev))
    assert.equal(
      run_in(project, 'io.stdout:write(require("myplug").query)'),
      'development contents\n'
    )
  end)

  it('keeps development stubs when the source stops using one', function()
    local project = fixture {
      ['nvelope.json'] = vim.json.encode { name = 'myplug' },
      ['lua/myplug/init.lua'] = "local embed = require 'myplug.vendor.nvl.embed'\nreturn embed\n",
    }
    install(project, {})
    local dev = project .. '/lua/myplug/vendor/nvl/embed.lua'
    assert.ok(vim.uv.fs_stat(dev))

    local f = assert(io.open(project .. '/lua/myplug/init.lua', 'wb'))
    f:write 'return {}\n'
    f:close()
    install(project, {})

    assert.ok(vim.uv.fs_stat(dev))
    assert.ok(vim.uv.fs_stat(project .. '/lua/myplug/vendor/nvl/build.lua'))
    assert.ok(not slurp(project .. '/lua/myplug/vendor/.gitignore'):find('/nvl/', 1, true))
  end)

  it('evaluates a dependency virtual module during install', function()
    local dep = remote()
    dep.commit({
      ['lua/dep/init.lua'] = table.concat({
        "local embed = require 'dep.vendor.nvl.embed'",
        "return { query = embed.text('queries/q.scm') }",
        '',
      }, '\n'),
      ['queries/q.scm'] = 'from dependency\n',
    }, 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }

    install(project, { dep.url .. '@v1.0.0', 'dep' })
    assert.equal(
      run_in(project, 'io.stdout:write(require("myplug.vendor.dep").query)'),
      'from dependency\n'
    )
  end)

  it('inlines dependency build metadata from its tag during install', function()
    local dep = remote()
    local commit = dep.commit({
      ['lua/dep/init.lua'] = table.concat({
        "local build = require 'dep.vendor.nvl.build'",
        'return { mode = build.mode, version = build.version, commit = build.commit }',
        '',
      }, '\n'),
    }, 'v1.0.0')
    local project = fixture {
      ['nvelope.json'] = vim.json.encode { name = 'myplug' },
      ['lua/myplug/init.lua'] = 'return {}\n',
    }

    install(project, { dep.url .. '@v1.0.0' })
    assert.deep_equal(
      require_vendored(project, 'dep'),
      { mode = 'production', version = '1.0.0', commit = commit }
    )
  end)

  it('evaluates a virtual module in a dependency', function()
    local dep = remote()
    dep.commit({
      ['lua/dep/init.lua'] = table.concat({
        "local embed = require 'dep.vendor.nvl.embed'",
        "return { query = embed.text('queries/q.scm') }",
        '',
      }, '\n'),
      ['queries/q.scm'] = 'from bundled dependency\n',
    }, 'v1.0.0')
    local project = fixture {
      ['nvelope.json'] = vim.json.encode { name = 'myplug' },
      ['lua/myplug/init.lua'] = 'return {}\n',
    }

    install(project, { dep.url .. '@v1.0.0', 'dep' })
    assert.equal(
      run_in(project, 'io.stdout:write(require("myplug.vendor.dep").query)'),
      'from bundled dependency\n'
    )
  end)
end)
