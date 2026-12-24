local Test = require 'nvelope.vendor.test'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

local fixture = h.fixture
local slurp = h.slurp
local cli = h.cli
local read_json, read_lock, read_manifest = h.read_json, h.read_lock, h.read_manifest
local remote = h.remote
local install = h.install
local main_guarded = h.main_guarded
local load_bundle = h.load_bundle
local run_ok = h.run_ok
local run_fail = h.run_fail
local git = h.git

after_each(h.remove_created)

--- Run `lua` in a child Neovim whose runtimepath starts with `project`, as a
--- plugin's would, and return what it writes to stdout.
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

--- @param project string
--- @return string[] the registry files, i.e. the files in `vendor/`'s folders, relative to `vendor/`, sorted
local function registry_files(project)
  local dir = project .. '/lua/myplug/vendor/'
  local paths = vim.fn.glob(dir .. '*/**/*.lua', false, true) --[[@as string[] ]]
  local names = {}
  for _, path in ipairs(paths) do
    local name = path:sub(#dir + 1)
    if not vim.startswith(name, 'nvl/') then names[#names + 1] = name end
  end
  table.sort(names)
  return names
end

--- A package whose entry requires one submodule that returns `{}`.
--- @param name string
--- @return table<string, string>
local function package_files(name)
  return {
    [('lua/%s/init.lua'):format(name)] = ('return { util = require "%s.util" }\n'):format(name),
    [('lua/%s/util.lua'):format(name)] = 'return {}\n',
  }
end

describe('vendored files', function()
  it('stores each module once, and keeps identical code from two repos apart', function()
    local one, two = remote(), remote()
    one.commit(package_files 'one', 'v1.0.0')
    two.commit(package_files 'two', 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }

    install(project, { one.url .. '@v1.0.0', 'one' })
    install(project, { one.url .. '@v1.0.0', 'one', '--as', 'again' })
    install(project, { two.url .. '@v1.0.0', 'two' })

    assert.equal(#registry_files(project), 4)
    local stdout = run_in(
      project,
      table.concat({
        'local one = require "myplug.vendor.one"',
        'local again = require "myplug.vendor.again"',
        'local two = require "myplug.vendor.two"',
        'io.stdout:write(tostring(one == again), " ", tostring(one.util == two.util))',
      }, '\n')
    )
    assert.equal(stdout, 'true false')
  end)

  it('stores dependencies as fs by default, and locks the hash of each file', function()
    local dep = remote()
    dep.commit(package_files 'dep', 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }

    install(project, { dep.url .. '@v1.0.0', 'dep' })

    local manifest = read_manifest(project)
    assert.deep_equal(manifest.dependencies.dep, { repo = dep.url, ref = 'v1.0.0', entry = 'dep' })
    local locked = assert(read_lock(project).dependencies.dep)
    assert.equal(locked.storage, 'fs')
    assert.is_nil(locked.sha256)
    local paths = { 'lua/myplug/vendor/dep.lua' }
    for _, name in ipairs(registry_files(project)) do
      paths[#paths + 1] = 'lua/myplug/vendor/' .. name
    end
    table.sort(paths)
    local recorded = vim.tbl_keys(assert(locked.files))
    table.sort(recorded)
    assert.deep_equal(recorded, paths)
    for path, sha256 in pairs(assert(locked.files)) do
      assert.equal(sha256, vim.fn.sha256(slurp(project .. '/' .. path)))
    end
    local shim = slurp(project .. '/lua/myplug/vendor/dep.lua')
    assert.equal(shim:sub(1, 23), '---@diagnostic disable\n')
  end)

  it('names each registry file after its repository, commit, and source path', function()
    local hub = fixture {}
    local dep = remote(hub .. '/jrop/dep.nvim')
    local commit = dep.commit(package_files 'dep', 'v1.0.0')
    local env = {
      GIT_CONFIG_COUNT = '1',
      GIT_CONFIG_KEY_0 = 'url.file://' .. hub .. '/.insteadOf',
      GIT_CONFIG_VALUE_0 = 'https://github.com/',
    }
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }

    install(project, { 'jrop/dep.nvim@v1.0.0', 'dep' }, env)

    local folder = 'github+com/jrop/dep+nvim@' .. commit:sub(1, 12)
    assert.deep_equal(
      registry_files(project),
      { folder .. '/dep/init.lua', folder .. '/dep/util.lua' }
    )
    local shim = slurp(project .. '/lua/myplug/vendor/dep.lua')
    assert.contains(
      shim,
      "require 'myplug.vendor.github+com.jrop.dep+nvim@" .. commit:sub(1, 12) .. ".dep'"
    )
  end)

  it('reports the line of the source file when a registry module fails', function()
    local dep = remote()
    dep.commit({
      ['lua/dep/init.lua'] = 'return { util = require "dep.util" }\n',
      ['lua/dep/util.lua'] = 'local M = {}\nerror "boom"\nreturn M\n',
    }, 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    install(project, { dep.url .. '@v1.0.0', 'dep' })

    local stdout = run_in(
      project,
      'local _, err = pcall(require, "myplug.vendor.dep") io.stdout:write(tostring(err))'
    )

    assert.matches(stdout, '/dep/util%.lua:2: boom')
  end)

  it('reports the line of the source file when the module starts with a shebang', function()
    local dep = remote()
    dep.commit({
      ['lua/dep/init.lua'] = "#!/usr/bin/env lua\nreturn debug.getinfo(1, 'l').currentline\n",
    }, 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    install(project, { dep.url .. '@v1.0.0', 'dep' })
    assert.equal(run_in(project, 'io.stdout:write(require "myplug.vendor.dep")'), '2')
  end)

  it('leaves a string alone, whatever it says', function()
    local dep = remote()
    local text = "'__nvelope_registry__.other'"
    dep.commit({ ['lua/dep/init.lua'] = ('return %q\n'):format(text) }, 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    install(project, { dep.url .. '@v1.0.0', 'dep' })
    assert.equal(run_in(project, 'io.stdout:write(require "myplug.vendor.dep")'), text)
  end)

  it('lowers each vendored module to Lua 5.1, keeping its lines', function()
    local dep = remote()
    dep.commit({
      ['lua/dep/init.lua'] = 'local  t={n=1}\nt.n += 2\nerror(t.n ?? 0)\n',
    }, 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    install(project, { dep.url .. '@v1.0.0', 'dep' })

    local file = assert(registry_files(project)[1])
    local text = slurp(project .. '/lua/myplug/vendor/' .. file)
    local lines = vim.split(text, '\n', { plain = true })
    assert.contains(lines[1] or '', 'function(arg, ...) local  t={n=1}')
    assert.equal(lines[2], 'do local __nvl_object = t; __nvl_object.n = __nvl_object.n + (2) end')
    assert.contains(lines[3] or '', 'error((function(__nvl_value)')
    local stdout = run_in(
      project,
      'local _, err = pcall(require, "myplug.vendor.dep") io.stdout:write(tostring(err))'
    )
    assert.matches(stdout, '/dep/init%.lua:3: 3$')
  end)

  it('runs the entry as the script when its shim is run with nvim -l', function()
    local dep = remote()
    dep.commit({
      ['lua/dep/init.lua'] = main_guarded(
        'local M = {}',
        'function M.main() io.stdout:write("main ", require "dep.util") end'
      ),
      ['lua/dep/util.lua'] = 'return "util " .. #arg\n',
    }, 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    install(project, { dep.url .. '@v1.0.0', 'dep' })

    local cmd = { 'nvim', '--clean', '-l', 'lua/myplug/vendor/dep.lua', 'extra' }
    local proc = vim.system(cmd, { cwd = project, text = true }):wait()

    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(proc.stdout, 'main util 0')
    local required = run_in(project, 'require "myplug.vendor.dep" io.stdout:write("quiet")')
    assert.equal(required, 'quiet')
  end)

  it('lets the script require its own shim while it is still running', function()
    local dep = remote()
    dep.commit({
      ['lua/dep/init.lua'] = main_guarded(
        'local M = { name = "dep" }',
        'function M.main() io.stdout:write("main ", require("myplug.vendor.dep").name) end'
      ),
    }, 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    install(project, { dep.url .. '@v1.0.0', 'dep' })

    local cmd = { 'nvim', '--clean', '-l', 'lua/myplug/vendor/dep.lua' }
    local proc = vim.system(cmd, { cwd = project, text = true }):wait()

    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(proc.stdout, 'main dep')
  end)

  it('links a submodule that requires its entry back to the same instance', function()
    local dep = remote()
    dep.commit({
      ['lua/dep/init.lua'] = 'return { util = function() return require "dep.util" end }\n',
      ['lua/dep/util.lua'] = 'return { entry = function() return require "dep" end }\n',
    }, 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    install(project, { dep.url .. '@v1.0.0', 'dep' })

    local stdout = run_in(
      project,
      'local dep = require "myplug.vendor.dep"\nio.stdout:write(tostring(dep.util().entry() == dep))'
    )
    assert.equal(stdout, 'true')
  end)

  it('vendors a dependency without an entry as a table of loaders', function()
    local dep = remote()
    dep.commit(package_files 'dep', 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    install(project, { dep.url .. '@v1.0.0' })

    local stdout = run_in(
      project,
      'local dep = require "myplug.vendor.dep"\nio.stdout:write(tostring(dep["dep"]().util == dep["dep.util"]()))'
    )
    assert.equal(stdout, 'true')
  end)

  it('deletes the registry files that no fs dependency reaches', function()
    local one, two = remote(), remote()
    one.commit(package_files 'one', 'v1.0.0')
    two.commit(package_files 'two', 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    install(project, { one.url .. '@v1.0.0', 'one' })
    local only_one = registry_files(project)
    install(project, { two.url .. '@v1.0.0', 'two' })

    local proc = cli { '-C', project, 'remove', 'two' }

    assert.equal(proc.code, 0, proc.stderr)
    assert.deep_equal(registry_files(project), only_one)
    local folders =
      vim.fn.glob(project .. '/lua/myplug/vendor/**/', false, true) --[[@as string[] ]]
    for _, folder in ipairs(folders) do
      assert.ok(
        #vim.fn.glob(folder .. '*', false, true) --[[@as string[] ]] > 0,
        folder .. ' is empty'
      )
    end
  end)

  it('vendors a repository given as a path relative to the project', function()
    local dep = remote()
    dep.commit(package_files 'dep', 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    local path = '../' .. vim.fs.basename(dep.url)
    install(project, { path .. '@v1.0.0', 'dep' })

    local manifest = read_manifest(project)
    assert.equal(assert(manifest.dependencies.dep).repo, path)
    assert.equal(assert(read_lock(project).dependencies.dep).source, path)
    assert.equal(run_in(project, 'io.stdout:write(type(require("myplug.vendor.dep")))'), 'table')

    dep.commit({ ['lua/dep/util.lua'] = 'return { version = 2 }\n' }, 'v2.0.0')
    local proc = cli { '-C', project, 'update' }
    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(proc.stdout, 'updated dep v1.0.0 -> v2.0.0\n')
    install(project, { '--frozen' })
  end)

  it('deletes every file in vendor/ that install did not write', function()
    local dep = remote()
    dep.commit(package_files 'dep', 'v1.0.0')
    local project = fixture {
      ['lua/myplug/init.lua'] = 'return {}\n',
      ['lua/myplug/vendor/mine/util.lua'] = 'return "mine"\n',
    }
    install(project, { dep.url .. '@v1.0.0', 'dep' })

    local proc = cli { '-C', project, 'remove', 'dep' }

    assert.equal(proc.code, 0, proc.stderr)
    assert.deep_equal(registry_files(project), {})
  end)

  it('refuses to build while vendor/ holds a file the lock does not record', function()
    local dep = remote()
    dep.commit(package_files 'dep', 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return require "myplug.vendor.dep"\n' }
    install(project, { dep.url .. '@v1.0.0', 'dep' })
    local stray = project .. '/lua/myplug/vendor/stale/old.lua'
    vim.fn.mkdir(vim.fs.dirname(stray), 'p')
    vim.fn.writefile({ 'return "old"' }, stray)

    local proc = cli { '-C', project, 'bundle', 'myplug', '--out', project .. '/dist/myplug.lua' }

    assert.not_equal(proc.code, 0)
    assert.contains(proc.stderr or '', 'lua/myplug/vendor/stale/old.lua')
    assert.contains(proc.stderr or '', 'nvl install')
    assert.equal(vim.uv.fs_stat(project .. '/dist/myplug.lua'), nil)
  end)

  it('builds under --force while vendor/ holds a file the lock does not record', function()
    local dep = remote()
    dep.commit(package_files 'dep', 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return require "myplug.vendor.dep"\n' }
    install(project, { dep.url .. '@v1.0.0', 'dep' })
    local stray = project .. '/lua/myplug/vendor/stale/old.lua'
    vim.fn.mkdir(vim.fs.dirname(stray), 'p')
    vim.fn.writefile({ 'return "old"' }, stray)
    local out = project .. '/dist/myplug.lua'

    local proc = cli { '-C', project, 'bundle', 'myplug', '--out', out, '--force' }

    assert.equal(proc.code, 0, proc.stderr)
    assert.ok(vim.uv.fs_stat(out))
  end)

  it('builds a tree without a manifest or lock, whose vendor/ is its own', function()
    local project = fixture {
      ['lua/myplug/init.lua'] = 'return require "myplug.vendor.mine"\n',
      ['lua/myplug/vendor/mine.lua'] = 'return "mine"\n',
    }

    local proc = cli { '-C', project, 'bundle', 'myplug', '--out', project .. '/dist/myplug.lua' }

    assert.equal(proc.code, 0, proc.stderr)
  end)

  it('replaces the registry files of an fs dependency that update moves', function()
    local dep = remote()
    dep.commit(package_files 'dep', 'v1.0.0')
    dep.commit({ ['lua/dep/util.lua'] = 'return { version = 2 }\n' }, 'v2.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    install(project, { dep.url .. '@v1.0.0', 'dep' })
    local before = registry_files(project)
    local files = assert(read_lock(project).dependencies.dep).files

    local proc = cli { '-C', project, 'update' }

    assert.equal(proc.code, 0, proc.stderr)
    local after = registry_files(project)
    assert.equal(#after, 2)
    for _, name in ipairs(before) do
      assert.equal(vim.tbl_contains(after, name), false)
    end
    local locked = assert(read_lock(project).dependencies.dep)
    assert.equal(locked.ref, 'v2.0.0')
    assert.not_deep_equal(locked.files, files)
    local stdout = run_in(project, 'io.stdout:write(require("myplug.vendor.dep").util.version)')
    assert.equal(stdout, '2')
  end)

  it('restores registry files that were edited or deleted', function()
    local dep = remote()
    dep.commit(package_files 'dep', 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    install(project, { dep.url .. '@v1.0.0', 'dep' })
    local dir = project .. '/lua/myplug/vendor/'
    local names = registry_files(project)
    local first, second = assert(names[1]), assert(names[2])
    local edited = slurp(dir .. first)
    local f = assert(io.open(dir .. first, 'ab'))
    f:write '-- edited\n'
    f:close()
    os.remove(dir .. second)

    local proc = cli { '-C', project, 'install' }

    assert.equal(proc.code, 0, proc.stderr)
    assert.contains(proc.stdout or '', 'restored dep')
    assert.deep_equal(registry_files(project), names)
    assert.equal(slurp(dir .. first), edited)
  end)

  it('needs no rebuild when every registry file matches its name', function()
    local dep = remote()
    dep.commit(package_files 'dep', 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    install(project, { dep.url .. '@v1.0.0', 'dep' })

    local proc = cli { '-C', project, 'install', '--frozen' }

    assert.equal(proc.code, 0, proc.stderr)
  end)

  it("inlines an fs dependency's registry files when the project is bundled", function()
    local dep = remote()
    dep.commit(package_files 'dep', 'v1.0.0')
    local project = fixture {
      ['lua/myplug/init.lua'] = 'return require("myplug.vendor.dep").util\n',
    }
    install(project, { dep.url .. '@v1.0.0', 'dep' })
    local out = project .. '-out/myplug.lua'

    run_ok { '-C', project, 'bundle', '--out', out, 'myplug' }

    assert.deep_equal(load_bundle(out)(), {})
  end)

  it("leaves a dev fs dependency's registry files out of the project's build", function()
    local dep, tool = remote(), remote()
    dep.commit(package_files 'dep', 'v1.0.0')
    tool.commit(package_files 'tool', 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    install(project, { dep.url .. '@v1.0.0', 'dep' })
    install(project, { tool.url .. '@v1.0.0', 'tool', '--dev' })
    local out = project .. '-out/myplug.lua'

    local result = run_ok { '-C', project, 'bundle', '--out', out }

    local registry = load_bundle(out)()
    assert.equal(type(registry['myplug.vendor.dep']), 'function')
    assert.is_nil(registry['myplug.vendor.tool'])
    -- myplug, the dep shim, and the dep's two registry modules
    assert.equal(result.modules, 4)
  end)

  it('rebuilds the dependencies of a tag that predates the rename from source', function()
    local inner = remote()
    inner.commit(package_files 'inner', 'v1.0.0')
    local outer_dir = fixture {
      ['lua/outer/init.lua'] = 'return { inner = require "outer.vendor.inner" }\n',
    }
    install(outer_dir, { inner.url .. '@v1.0.0', 'inner' })
    assert(os.rename(outer_dir .. '/nvelope.json', outer_dir .. '/nvim-bundle.json'))
    assert(os.rename(outer_dir .. '/nvelope.lock.json', outer_dir .. '/nvim-bundle.lock.json'))
    local outer = remote(outer_dir)
    outer.commit({}, 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }

    install(project, { outer.url .. '@v1.0.0', 'outer' })

    for _, path in ipairs(registry_files(project)) do
      assert.is_nil(path:find('/outer/vendor/', 1, true), path)
    end
    local stdout =
      run_in(project, 'io.stdout:write(require("myplug.vendor.outer").inner.util and "ok" or "")')
    assert.equal(stdout, 'ok')
  end)

  it("flattens a dependency's own dependencies into the registry", function()
    local inner = remote()
    inner.commit(package_files 'inner', 'v1.0.0')
    local outer_dir = fixture {
      ['lua/outer/init.lua'] = 'return { inner = require "outer.vendor.inner" }\n',
    }
    install(outer_dir, { inner.url .. '@v1.0.0', 'inner' })
    local outer = remote(outer_dir)
    outer.commit({}, 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }

    install(project, { outer.url .. '@v1.0.0', 'outer' })
    local with_outer = registry_files(project)
    install(project, { inner.url .. '@v1.0.0', 'inner' })

    local inner_dir = outer_dir .. '/lua/outer/vendor/'
    for _, path in ipairs(
      vim.fn.glob(inner_dir .. '*/**/*.lua', false, true) --[[@as string[] ]]
    ) do
      local rel = path:sub(#inner_dir + 1)
      if not vim.startswith(rel, 'nvl/') then assert.ok(vim.tbl_contains(with_outer, rel), path) end
    end
    assert.deep_equal(registry_files(project), with_outer)
    local stdout = run_in(
      project,
      table.concat({
        'local outer = require "myplug.vendor.outer"',
        'local inner = require "myplug.vendor.inner"',
        'io.stdout:write(tostring(outer.inner == inner))',
      }, '\n')
    )
    assert.equal(stdout, 'true')
  end)

  it("builds from source what a dependency's older lock records as a bundle", function()
    local inner = remote()
    local commit = inner.commit(package_files 'inner', 'v1.0.0')
    local outer_dir = fixture {
      ['lua/outer/init.lua'] = 'return { inner = require "outer.vendor.inner" }\n',
      ['lua/outer/vendor/inner.lua'] = 'return "the bundle that an older release wrote"\n',
      ['nvelope.json'] = vim.json.encode {
        dependencies = { inner = { repo = inner.url, ref = 'v1.0.0', entry = 'inner' } },
      },
      ['nvelope.lock.json'] = vim.json.encode {
        lock_version = 1,
        dependencies = {
          inner = {
            source = inner.url,
            ref = 'v1.0.0',
            kind = 'tag',
            commit = commit,
            built_with = '0.5.4',
            entry = 'inner',
            sha256 = string.rep('0', 64),
          },
        },
      },
    }
    local outer = remote(outer_dir)
    outer.commit({}, 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }

    install(project, { outer.url .. '@v1.0.0', 'outer' })
    local with_outer = registry_files(project)
    install(project, { inner.url .. '@v1.0.0', 'inner' })

    assert.deep_equal(registry_files(project), with_outer)
    local stdout = run_in(
      project,
      table.concat({
        'local outer = require "myplug.vendor.outer"',
        'local inner = require "myplug.vendor.inner"',
        'io.stdout:write(tostring(outer.inner == inner), " ", tostring(inner.util ~= nil))',
      }, '\n')
    )
    assert.equal(stdout, 'true true')
  end)
end)

describe('git-ignored dev dependencies', function()
  --- @param project string
  --- @return string[] the lines of the project's vendor/.gitignore
  local function ignored(project)
    local lines =
      vim.split(slurp(project .. '/lua/myplug/vendor/.gitignore'), '\n', { trimempty = true })
    return vim.tbl_filter(function(line) return not vim.startswith(line, '#') end, lines)
  end

  --- @param project string
  --- @param alias string
  --- @return string[] the files the lock records for `alias`, as vendor/.gitignore lists them, sorted
  local function locked_patterns(project, alias)
    local entry = assert(read_lock(project).dependencies[alias])
    local patterns = vim.tbl_map(
      function(path) return path:sub(#'lua/myplug/vendor' + 1) end,
      vim.tbl_keys(assert(entry.files))
    )
    table.sort(patterns)
    return patterns
  end

  it("lists a dev dependency's files in vendor/.gitignore", function()
    local dep, tool = remote(), remote()
    dep.commit(package_files 'dep', 'v1.0.0')
    tool.commit(package_files 'tool', 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }

    install(project, { dep.url .. '@v1.0.0', 'dep' })
    install(project, { tool.url .. '@v1.0.0', 'tool', '--dev' })

    assert.deep_equal(ignored(project), locked_patterns(project, 'tool'))
  end)

  it('keeps tracking a file that a dependency shares with a dev dependency', function()
    local dep = remote()
    dep.commit(package_files 'dep', 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }

    install(project, { dep.url .. '@v1.0.0', 'dep' })
    install(project, { dep.url .. '@v1.0.0', 'dep', '--as', 'again', '--dev' })

    assert.deep_equal(ignored(project), { '/again.lua' })
  end)

  it('passes a later install --frozen, because vendor/.gitignore is not a stray', function()
    local tool = remote()
    tool.commit(package_files 'tool', 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    install(project, { tool.url .. '@v1.0.0', 'tool', '--dev' })

    install(project, { '--frozen' })
  end)

  it('restores the ignored files of a fresh clone under install --frozen', function()
    local dep, tool = remote(), remote()
    dep.commit(package_files 'dep', 'v1.0.0')
    tool.commit(package_files 'tool', 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    install(project, { dep.url .. '@v1.0.0', 'dep' })
    install(project, { tool.url .. '@v1.0.0', 'tool', '--dev' })
    for _, pattern in ipairs(ignored(project)) do
      assert(os.remove(project .. '/lua/myplug/vendor' .. pattern))
    end

    local proc = cli { '-C', project, 'install', '--frozen' }

    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(proc.stdout, 'restored tool\n')
    local stdout = run_in(project, 'io.stdout:write(type(require("myplug.vendor.tool").util))')
    assert.equal(stdout, 'table')
    for _, kind in ipairs { 'build', 'embed' } do
      assert.ok(vim.uv.fs_stat(project .. '/lua/myplug/vendor/nvl/' .. kind .. '.lua'))
    end
  end)

  it('fails under install --frozen while vendor/.gitignore is out of date', function()
    local tool = remote()
    tool.commit(package_files 'tool', 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    install(project, { tool.url .. '@v1.0.0', 'tool', '--dev' })
    assert(os.remove(project .. '/lua/myplug/vendor/.gitignore'))

    run_fail({ '-C', project, 'install', '--frozen' }, 'would rewrite lua/myplug/vendor/.gitignore')
  end)

  it('tells how to untrack the ignored files that git already tracks', function()
    local tool = remote()
    tool.commit(package_files 'tool', 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    install(project, { tool.url .. '@v1.0.0', 'tool', '--dev' })
    git(project, { 'init', '-q' })
    git(project, { 'add', '--force', '--all' })
    git(project, { 'commit', '-q', '-m', 'before nvelope ignored dev dependencies' })

    local before = cli { '-C', project, 'install' }
    local command = (before.stdout or ''):match 'untrack them with: (.-)\n'
    assert.ok(command, before.stdout)
    vim.system({ 'sh', '-c', command }, { cwd = project }):wait()
    local after = cli { '-C', project, 'install' }

    assert.equal(after.stdout, 'dependencies are up to date\n')
  end)
end)

describe('nvelope.local.json', function()
  --- @return string project, string dep_dir, spec.helpers.Remote dep
  local function vendored_dep()
    local dep = remote()
    dep.commit(package_files 'dep', 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    install(project, { dep.url .. '@v1.0.0', 'dep' })
    return project, dep.url:sub(#'file://' + 1), dep
  end

  --- @param project string
  --- @return string
  local function vendored_util(project)
    return run_in(
      project,
      'io.stdout:write(vim.inspect(require("myplug.vendor.dep").util, { newline = " ", indent = "" }))'
    )
  end

  --- @param project string
  --- @param dependencies table<string, string>
  local function override(project, dependencies)
    h.write_json(project .. '/nvelope.local.json', { dependencies = dependencies })
  end

  it('vendors the uncommitted working tree of a folder it names', function()
    local project, dep_dir = vendored_dep()
    local manifest, lock = slurp(project .. '/nvelope.json'), slurp(project .. '/nvelope.lock.json')
    vim.fn.writefile({ 'return { edited = true }' }, dep_dir .. '/lua/dep/util.lua')
    override(project, { dep = '../' .. vim.fs.basename(dep_dir) })

    install(project, {})

    assert.equal(vendored_util(project), '{ edited = true }')
    assert.equal(slurp(project .. '/nvelope.json'), manifest)
    assert.equal(slurp(project .. '/nvelope.lock.json'), lock)
  end)

  it('restores the locked files once the override is gone', function()
    local project, dep_dir = vendored_dep()
    local locked = registry_files(project)
    vim.fn.writefile({ 'return { edited = true }' }, dep_dir .. '/lua/dep/util.lua')
    override(project, { dep = '../' .. vim.fs.basename(dep_dir) })
    install(project, {})
    os.remove(project .. '/nvelope.local.json')

    install(project, {})

    assert.equal(vendored_util(project), '{}')
    assert.deep_equal(registry_files(project), locked)
    install(project, { '--frozen' })
  end)

  it('fails on an alias that nvelope.json does not list in the same section', function()
    local project, dep_dir = vendored_dep()
    h.write_json(project .. '/nvelope.local.json', {
      dev_dependencies = { dep = '../' .. vim.fs.basename(dep_dir) },
    })

    local proc = cli { '-C', project, 'install' }

    assert.equal(proc.code, 1, proc.stdout)
    assert.contains(
      proc.stderr or '',
      'nvelope.local.json overrides dep, which nvelope.json does not list in dev_dependencies'
    )
  end)

  it('also replaces the copy of the repo that another dependency vendors', function()
    local inner = remote()
    inner.commit(package_files 'inner', 'v1.0.0')
    local outer_dir = fixture {
      ['lua/outer/init.lua'] = 'return { inner = require "outer.vendor.inner" }\n',
    }
    install(outer_dir, { inner.url .. '@v1.0.0', 'inner' })
    local outer = remote(outer_dir)
    outer.commit({}, 'v1.0.0')
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    install(project, { outer.url .. '@v1.0.0', 'outer' })
    install(project, { inner.url .. '@v1.0.0', 'inner' })
    local inner_dir = inner.url:sub(#'file://' + 1)
    vim.fn.writefile({ 'return { edited = true }' }, inner_dir .. '/lua/inner/util.lua')
    override(project, { inner = '../' .. vim.fs.basename(inner_dir) })

    local proc = cli { '-C', project, 'install' }

    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(
      proc.stdout,
      'built inner from nvelope.local.json\nbuilt outer from nvelope.local.json\n'
    )
    local stdout = run_in(
      project,
      table.concat({
        'local outer = require "myplug.vendor.outer"',
        'local inner = require "myplug.vendor.inner"',
        'io.stdout:write(tostring(outer.inner == inner), " ", tostring(inner.util.edited))',
      }, '\n')
    )
    assert.equal(stdout, 'true true')
  end)

  it('fails install --frozen while it overrides a dependency', function()
    local project, dep_dir = vendored_dep()
    override(project, { dep = '../' .. vim.fs.basename(dep_dir) })

    local proc = cli { '-C', project, 'install', '--frozen' }

    assert.equal(proc.code, 1, proc.stdout)
    assert.contains(proc.stderr or '', 'install --frozen: nvelope.local.json overrides dep')
  end)

  it('refuses to build while it overrides a dependency', function()
    local project, dep_dir = vendored_dep()
    override(project, { dep = '../' .. vim.fs.basename(dep_dir) })
    install(project, {})

    local proc = cli { '-C', project, 'bundle', 'myplug', '--out', project .. '/dist/myplug.lua' }

    assert.equal(proc.code, 1, proc.stdout)
    assert.contains(
      proc.stderr or '',
      'nvelope.local.json overrides dep; run `nvl unlink <alias>` for each before you bundle'
    )
    assert.equal(vim.uv.fs_stat(project .. '/dist/myplug.lua'), nil)
  end)

  it('builds under --force while it overrides a dependency', function()
    local project, dep_dir = vendored_dep()
    vim.fn.writefile({ 'return require "myplug.vendor.dep"' }, project .. '/lua/myplug/init.lua')
    vim.fn.writefile({ 'return { edited = true }' }, dep_dir .. '/lua/dep/util.lua')
    override(project, { dep = '../' .. vim.fs.basename(dep_dir) })
    install(project, {})
    local out = project .. '/dist/myplug.lua'

    local proc = cli { '-C', project, 'bundle', 'myplug', '--out', out, '--force' }

    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(load_bundle(out)().util.edited, true)
  end)

  it('marks each dependency it overrides in ls', function()
    local project, dep_dir = vendored_dep()
    override(project, { dep = '../' .. vim.fs.basename(dep_dir) })

    local proc = cli { '-C', project, 'ls' }

    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(proc.stdout, 'myplug\n└── dep@v1.0.0 (local)\n')
  end)

  it('vendors the ref of an override that names one', function()
    local project, _, dep = vendored_dep()
    dep.commit { ['lua/dep/util.lua'] = 'return { edited = true }\n' }
    dep.branch 'feature'
    override(project, { dep = dep.url .. '@feature' })

    install(project, {})

    assert.equal(vendored_util(project), '{ edited = true }')
  end)

  it('fails on a field other than the two dependency sections', function()
    local project = vendored_dep()
    h.write_json(project .. '/nvelope.local.json', { storage = 'bundle' })

    local proc = cli { '-C', project, 'install' }

    assert.equal(proc.code, 1, proc.stdout)
    assert.contains(
      proc.stderr or '',
      'nvelope.local.json sets storage; it may set only dependencies and dev_dependencies'
    )
  end)

  it('rebuilds only the override when install runs again', function()
    local project, dep_dir = vendored_dep()
    override(project, { dep = '../' .. vim.fs.basename(dep_dir) })
    install(project, {})

    local proc = cli { '-C', project, 'install' }

    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(proc.stdout, 'built dep from nvelope.local.json\n')
  end)

  it('link writes the override and vendors it', function()
    local project, dep_dir = vendored_dep()
    vim.fn.writefile({ 'return { edited = true }' }, dep_dir .. '/lua/dep/util.lua')
    local path = '../' .. vim.fs.basename(dep_dir)

    local proc = cli { '-C', project, 'link', 'dep', path }

    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(proc.stdout, 'built dep from nvelope.local.json\n')
    assert.deep_equal(
      read_json(project .. '/nvelope.local.json'),
      { dependencies = { dep = path } }
    )
    assert.equal(vendored_util(project), '{ edited = true }')
  end)

  it('unlink removes the override and restores the locked files', function()
    local project, dep_dir = vendored_dep()
    local locked = registry_files(project)
    vim.fn.writefile({ 'return { edited = true }' }, dep_dir .. '/lua/dep/util.lua')
    assert.equal(cli({ '-C', project, 'link', 'dep', '../' .. vim.fs.basename(dep_dir) }).code, 0)

    local proc = cli { '-C', project, 'unlink', 'dep' }

    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(proc.stdout, 'restored dep\n')
    assert.equal(vim.uv.fs_stat(project .. '/nvelope.local.json'), nil)
    assert.equal(vendored_util(project), '{}')
    assert.deep_equal(registry_files(project), locked)
  end)

  it('unlink fails on an alias that nvelope.local.json does not override', function()
    local project = vendored_dep()

    local proc = cli { '-C', project, 'unlink', 'dep' }

    assert.equal(proc.code, 1, proc.stdout)
    assert.contains(proc.stderr or '', 'nvelope.local.json does not override dep')
  end)
end)
