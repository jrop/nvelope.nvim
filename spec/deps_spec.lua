local Test = require 'nvelope.vendor.test'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

local fixture = h.fixture
local slurp = h.slurp
local cli = h.cli
local run_fail = h.run_fail
local load_bundle = h.load_bundle
local read_json = h.read_json
local write_json = h.write_json
local remote = h.remote
local cli_version = h.cli_version
local require_vendored = h.require_vendored
local install = h.install

after_each(h.remove_created)

--- A project whose dependencies are bundles, which these cases are about.
--- @param files table<string, string>?
--- @return string
local function bundle_project(files)
  files = files or { ['lua/myplug/init.lua'] = 'return {}\n' }
  files['nvelope.json'] = vim.json.encode { storage = 'bundle' }
  return fixture(files)
end

describe('install', function()
  it('silences diagnostics in the vendored file, under its locked hash', function()
    local dep = remote()
    dep.commit({ ['lua/dep/init.lua'] = 'return "dep"\n' }, 'v1.0.0')
    local project = bundle_project()
    install(project, { dep.url .. '@v1.0.0' })

    local vendored = slurp(project .. '/lua/myplug/vendor/dep.lua')
    assert.equal(vendored:sub(1, 23), '---@diagnostic disable\n')
    assert.equal(require_vendored(project, 'dep'), 'dep')
    local lock = read_json(project .. '/nvelope.lock.json')
    assert.equal(lock.dependencies.dep.sha256, vim.fn.sha256(vendored))
  end)

  it('vendors a dependency built from its tag', function()
    local dep = remote()
    local commit = dep.commit({
      ['lua/dep/init.lua'] = 'return { util = require "dep.util" }\n',
      ['lua/dep/util.lua'] = 'return "dep-util"\n',
    }, 'v1.0.0')
    local project = bundle_project()

    install(project, { dep.url .. '@v1.0.0' })

    -- With no entry, the bundle is a registry, as `build` makes, and
    -- `dep.util` resolves statically although the host cannot see it.
    local vendored = project .. '/lua/myplug/vendor/dep.lua'
    assert.equal(load_bundle(vendored)()['dep']().util, 'dep-util')
    assert.deep_equal(read_json(project .. '/nvelope.json'), {
      name = 'myplug',
      storage = 'bundle',
      dependencies = { dep = dep.url .. '@v1.0.0' },
    })
    assert.deep_equal(read_json(project .. '/nvelope.lock.json'), {
      lock_version = 1,
      dependencies = {
        dep = {
          source = dep.url,
          ref = 'v1.0.0',
          kind = 'tag',
          commit = commit,
          built_with = cli_version(),
          sha256 = vim.fn.sha256(slurp(vendored)),
        },
      },
    })
  end)

  it("ignores the build settings in the dependency's own nvelope.json", function()
    local dep = remote()
    dep.commit({
      ['nvelope.json'] = vim.json.encode {
        name = 'other',
        build = { entry = 'dep', bin = true },
      },
      ['lua/dep/init.lua'] = 'return "dep"\n',
    }, 'v1.0.0')
    local project = bundle_project()
    install(project, { dep.url .. '@v1.0.0' })

    local vendored = project .. '/lua/myplug/vendor/dep.lua'
    assert.is_nil(slurp(vendored):match '^#!')
    assert.equal(require_vendored(project, 'dep'), 'dep')
  end)

  it('expands owner/repo to its GitHub URL', function()
    -- git rewrites the GitHub URL to a local directory, so the shorthand is
    -- tested through the same clone a real install runs.
    local hub = fixture {}
    local dep = remote(hub .. '/jrop/dep.nvim')
    dep.commit({ ['lua/dep/init.lua'] = 'return "dep"\n' }, 'v1.0.0')
    local env = {
      GIT_CONFIG_COUNT = '1',
      GIT_CONFIG_KEY_0 = 'url.file://' .. hub .. '/.insteadOf',
      GIT_CONFIG_VALUE_0 = 'https://github.com/',
    }
    local project = bundle_project()

    install(project, { 'jrop/dep.nvim@v1.0.0' }, env)

    assert.equal(require_vendored(project, 'dep'), 'dep')
    assert.equal(read_json(project .. '/nvelope.json').dependencies.dep, 'jrop/dep.nvim@v1.0.0')
    assert.equal(
      read_json(project .. '/nvelope.lock.json').dependencies.dep.source,
      'https://github.com/jrop/dep.nvim'
    )
  end)

  it('resolves a missing tag to the newest stable tag', function()
    local dep = remote()
    dep.commit({ ['lua/dep/init.lua'] = 'return "v0.2.0"\n' }, 'v0.2.0')
    dep.commit({ ['lua/dep/init.lua'] = 'return "v0.10.0"\n' }, 'v0.10.0')
    dep.commit({ ['lua/dep/init.lua'] = 'return "v0.11.0-rc1"\n' }, 'v0.11.0-rc1')
    local project = bundle_project()

    install(project, { dep.url })

    assert.equal(require_vendored(project, 'dep'), 'v0.10.0')
    assert.equal(read_json(project .. '/nvelope.json').dependencies.dep, dep.url .. '@v0.10.0')
  end)

  it('ignores tags that only contain a version', function()
    local dep = remote()
    dep.commit({ ['lua/dep/init.lua'] = 'return "v0.1.0"\n' }, 'v0.1.0')
    dep.commit({ ['lua/dep/init.lua'] = 'return "artifact-v0.1.0"\n' }, 'artifact-v0.1.0')
    dep.commit({ ['lua/dep/init.lua'] = 'return "artifact-v0.2.0"\n' }, 'artifact-v0.2.0')
    local project = bundle_project()

    install(project, { dep.url })

    assert.equal(require_vendored(project, 'dep'), 'v0.1.0')
    assert.equal(read_json(project .. '/nvelope.json').dependencies.dep, dep.url .. '@v0.1.0')
  end)

  it('follows a branch named after @', function()
    local dep = remote()
    local old = dep.commit { ['lua/dep/init.lua'] = 'return "old"\n' }
    local project = bundle_project()
    install(project, { dep.url .. '@main' })

    local locked = read_json(project .. '/nvelope.lock.json').dependencies.dep
    assert.equal(locked.ref, 'main')
    assert.equal(locked.kind, 'branch')
    assert.equal(locked.commit, old)

    local new = dep.commit { ['lua/dep/init.lua'] = 'return "new"\n' }
    local proc = cli { '-C', project, 'update' }
    assert.equal(proc.code, 0, proc.stderr)

    assert.equal(proc.stdout, ('updated dep %s -> %s\n'):format(old:sub(1, 7), new:sub(1, 7)))
    assert.equal(require_vendored(project, 'dep'), 'new')
    assert.equal(read_json(project .. '/nvelope.json').dependencies.dep, dep.url .. '@main')
  end)

  it('pins a full commit SHA named after @', function()
    local dep = remote()
    local first = dep.commit { ['lua/dep/init.lua'] = 'return "first"\n' }
    dep.commit { ['lua/dep/init.lua'] = 'return "second"\n' }
    local project = bundle_project()

    install(project, { dep.url .. '@' .. first })

    assert.equal(require_vendored(project, 'dep'), 'first')
    local locked = read_json(project .. '/nvelope.lock.json').dependencies.dep
    assert.equal(locked.kind, 'rev')
    assert.equal(locked.commit, first)
    local proc = cli { '-C', project, 'outdated' }
    assert.equal(proc.stdout, ('dep is pinned to %s\n'):format(first:sub(1, 7)))
  end)

  it('prefers the tag when a tag and a branch share a name', function()
    local dep = remote()
    dep.commit({ ['lua/dep/init.lua'] = 'return "tag"\n' }, 'same')
    dep.commit { ['lua/dep/init.lua'] = 'return "branch"\n' }
    dep.branch 'same'
    local project = bundle_project()

    install(project, { dep.url .. '@same' })

    assert.equal(require_vendored(project, 'dep'), 'tag')
    assert.equal(read_json(project .. '/nvelope.lock.json').dependencies.dep.kind, 'tag')
  end)

  it('rejects an @ref that is neither a tag nor a branch', function()
    local dep = remote()
    dep.commit { ['lua/dep/init.lua'] = 'return "dep"\n' }
    local project = bundle_project()

    run_fail(
      { '-C', project, 'install', dep.url .. '@nope' },
      'nope is neither a tag nor a branch of ' .. dep.url
    )
  end)

  it('builds with the entry, root, and excludes given on the command line', function()
    local dep = remote()
    local commit = dep.commit({
      ['src/dep/init.lua'] = 'return { core = require "dep.core" }\n',
      ['src/dep/core.lua'] = 'return "core"\n',
      ['src/dep/_test/core_spec.lua'] = 'error "bundled a test"\n',
    }, 'v1.0.0')
    local project = bundle_project()

    local proc = cli {
      '-C',
      project,
      'install',
      dep.url .. '@v1.0.0',
      'dep.core',
      '--root',
      'src',
      '--exclude',
      '**/_test/**',
    }
    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(proc.stdout, 'installed dep into lua/myplug/vendor/dep.lua\n')

    local vendored = project .. '/lua/myplug/vendor/dep.lua'
    assert.equal(load_bundle(vendored)(), 'core')
    assert.is_nil((slurp(vendored):find('bundled a test', 1, true)))
    local settings = { entry = 'dep.core', root = 'src', exclude = { '**/_test/**' } }
    assert.deep_equal(
      read_json(project .. '/nvelope.json').dependencies.dep,
      vim.tbl_extend('error', settings, { repo = dep.url, ref = 'v1.0.0' })
    )
    assert.deep_equal(
      read_json(project .. '/nvelope.lock.json').dependencies.dep,
      vim.tbl_extend('error', settings, {
        source = dep.url,
        ref = 'v1.0.0',
        kind = 'tag',
        commit = commit,
        built_with = cli_version(),
        sha256 = vim.fn.sha256(slurp(vendored)),
      })
    )

    -- The recorded settings rebuild the same bytes from the lock.
    local bytes = slurp(vendored)
    os.remove(vendored)
    install(project, {})
    assert.equal(slurp(vendored), bytes)
  end)

  it('builds with the settings an object entry records', function()
    local dep = remote()
    dep.commit({
      ['src/dep/init.lua'] = 'return { core = require "dep.core" }\n',
      ['src/dep/core.lua'] = 'return "core"\n',
    }, 'v1.0.0')
    local project = bundle_project()
    write_json(project .. '/nvelope.json', {
      storage = 'bundle',
      dependencies = {
        dep = { repo = dep.url, ref = 'v1.0.0', root = 'src', entry = 'dep.core' },
      },
    })

    install(project, {})

    assert.equal(load_bundle(project .. '/lua/myplug/vendor/dep.lua')(), 'core')
  end)

  it('refuses to overwrite a vendored file that install did not create', function()
    local dep = remote()
    dep.commit({ ['lua/dep/init.lua'] = 'return "dep"\n' }, 'v1.0.0')
    local project = bundle_project {
      ['lua/myplug/init.lua'] = 'return {}\n',
      ['lua/myplug/vendor/dep.lua'] = 'return "mine"\n',
    }

    run_fail(
      { '-C', project, 'install', dep.url .. '@v1.0.0' },
      'lua/myplug/vendor/dep.lua exists but is not in the lock; move it, pass --as, or pass --force'
    )
    assert.equal(slurp(project .. '/lua/myplug/vendor/dep.lua'), 'return "mine"\n')
  end)

  it('overwrites a vendored file that install did not create under --force', function()
    local dep = remote()
    dep.commit({ ['lua/dep/init.lua'] = 'return "dep"\n' }, 'v1.0.0')
    local project = bundle_project {
      ['lua/myplug/init.lua'] = 'return {}\n',
      ['lua/myplug/vendor/dep.lua'] = 'return "mine"\n',
    }

    install(project, { dep.url .. '@v1.0.0', '--force' })

    assert.equal(require_vendored(project, 'dep'), 'dep')
    assert.ok(read_json(project .. '/nvelope.lock.json').dependencies.dep)
  end)

  it('overwrites a vendored file the lock does not know under a bare --force', function()
    local dep = remote()
    dep.commit({ ['lua/dep/init.lua'] = 'return "dep"\n' }, 'v1.0.0')
    local project = bundle_project()
    install(project, { dep.url .. '@v1.0.0' })
    os.remove(project .. '/nvelope.lock.json')
    local vendored = project .. '/lua/myplug/vendor/dep.lua'
    local f = assert(io.open(vendored, 'wb'))
    f:write 'return "mine"\n'
    f:close()

    run_fail(
      { '-C', project, 'install' },
      'lua/myplug/vendor/dep.lua exists but is not in the lock; move it, pass --as, or pass --force'
    )
    install(project, { '--force' })

    assert.equal(require_vendored(project, 'dep'), 'dep')
    assert.ok(read_json(project .. '/nvelope.lock.json').dependencies.dep)
  end)
end)

describe('dev dependencies', function()
  it('records a dependency installed with --dev under dev_dependencies', function()
    local dep = remote()
    dep.commit({ ['lua/dep/init.lua'] = 'return "dep"\n' }, 'v1.0.0')
    local project = bundle_project()

    install(project, { '--dev', dep.url .. '@v1.0.0' })

    assert.equal(require_vendored(project, 'dep'), 'dep')
    assert.deep_equal(read_json(project .. '/nvelope.json'), {
      name = 'myplug',
      storage = 'bundle',
      dependencies = {},
      dev_dependencies = { dep = dep.url .. '@v1.0.0' },
    })
  end)

  it('moves an alias installed again without --dev back to dependencies', function()
    local dep = remote()
    dep.commit({ ['lua/dep/init.lua'] = 'return "dep"\n' }, 'v1.0.0')
    local project = bundle_project()
    install(project, { '--dev', dep.url .. '@v1.0.0' })

    install(project, { dep.url .. '@v1.0.0' })

    local manifest = read_json(project .. '/nvelope.json')
    assert.equal(manifest.dependencies.dep, dep.url .. '@v1.0.0')
    assert.is_nil(manifest.dev_dependencies)
  end)

  it('restores a missing dev dependency without moving it', function()
    local dep = remote()
    dep.commit({ ['lua/dep/init.lua'] = 'return "dep"\n' }, 'v1.0.0')
    local project = bundle_project()
    install(project, { '--dev', dep.url .. '@v1.0.0' })
    os.remove(project .. '/lua/myplug/vendor/dep.lua')

    local proc = cli { '-C', project, 'install' }
    assert.equal(proc.code, 0, proc.stderr)

    assert.equal(proc.stdout, 'restored dep\n')
    assert.equal(require_vendored(project, 'dep'), 'dep')
    assert.ok(read_json(project .. '/nvelope.json').dev_dependencies.dep)
  end)

  for _, storage in ipairs { 'bundle', 'fs' } do
    it(
      ('restores a missing %s dev dependency at its locked commit, whatever output the lock records'):format(
        storage
      ),
      function()
        local dep = remote()
        dep.commit({ ['lua/dep/init.lua'] = 'return "dep"\n' }, 'v1.0.0')
        local project = fixture {
          ['nvelope.json'] = vim.json.encode { storage = storage },
          ['lua/myplug/init.lua'] = 'return {}\n',
        }
        install(project, { '--dev', dep.url .. '@v1.0.0' })
        local lock_path = project .. '/nvelope.lock.json'
        local built = read_json(lock_path).dependencies.dep
        local lock = read_json(lock_path)
        local entry = lock.dependencies.dep
        entry.built_with = '0.0.1'
        if entry.files then
          for path in pairs(entry.files) do
            entry.files[path] = string.rep('0', 64)
          end
        else
          entry.sha256 = string.rep('0', 64)
        end
        write_json(lock_path, lock)
        local vendor = project .. '/lua/myplug/vendor'
        for name in vim.fs.dir(vendor) do
          if name ~= '.gitignore' and name ~= 'nvl' then
            vim.fn.delete(vendor .. '/' .. name, 'rf')
          end
        end

        local frozen = cli { '-C', project, 'install', '--frozen' }
        assert.equal(frozen.code, 0, frozen.stderr)
        assert.contains(frozen.stdout or '', 'restored dep')
        assert.deep_equal(read_json(lock_path), lock)

        install(project, {})
        assert.deep_equal(read_json(lock_path).dependencies.dep, built)
      end
    )
  end

  it('updates a dev dependency and keeps it under dev_dependencies', function()
    local dep = remote()
    dep.commit({ ['lua/dep/init.lua'] = 'return "v0.1.0"\n' }, 'v0.1.0')
    local project = bundle_project()
    install(project, { '--dev', dep.url .. '@v0.1.0' })
    dep.commit({ ['lua/dep/init.lua'] = 'return "v0.2.0"\n' }, 'v0.2.0')

    local outdated = cli { '-C', project, 'outdated' }
    assert.equal(outdated.stdout, 'dep v0.1.0 -> v0.2.0\n')
    local proc = cli { '-C', project, 'update' }
    assert.equal(proc.code, 0, proc.stderr)

    assert.equal(require_vendored(project, 'dep'), 'v0.2.0')
    assert.deep_equal(
      read_json(project .. '/nvelope.json').dev_dependencies,
      { dep = dep.url .. '@v0.2.0' }
    )
  end)

  it('removes a dev dependency', function()
    local dep = remote()
    dep.commit({ ['lua/dep/init.lua'] = 'return "dep"\n' }, 'v1.0.0')
    local project = bundle_project()
    install(project, { '--dev', dep.url .. '@v1.0.0' })

    local proc = cli { '-C', project, 'remove', 'dep' }
    assert.equal(proc.code, 0, proc.stderr)

    assert.is_nil(vim.uv.fs_stat(project .. '/lua/myplug/vendor/dep.lua'))
    assert.is_nil(read_json(project .. '/nvelope.json').dev_dependencies)
    assert.is_nil(next(read_json(project .. '/nvelope.lock.json').dependencies))
  end)

  it("leaves a dependency's own dev dependencies out of its bundle", function()
    local dep = remote()
    dep.commit({
      ['nvelope.json'] = vim.json.encode {
        name = 'dep',
        dependencies = { args = 'me/args.nvim@v1.0.0' },
        dev_dependencies = { test = 'me/test.nvim@v1.0.0' },
      },
      ['lua/dep/init.lua'] = 'return "dep"\n',
      ['lua/dep/vendor/args.lua'] = 'return "args"\n',
      ['lua/dep/vendor/test.lua'] = 'return "test"\n',
    }, 'v1.0.0')
    local project = bundle_project()

    install(project, { dep.url .. '@v1.0.0' })

    local registry = load_bundle(project .. '/lua/myplug/vendor/dep.lua')()
    assert.equal(registry['dep.vendor.args'](), 'args')
    assert.is_nil(registry['dep.vendor.test'])
  end)
end)

describe('install without arguments', function()
  it('rebuilds a missing vendored file from its locked commit', function()
    local dep = remote()
    dep.commit({ ['lua/dep/init.lua'] = 'return "original"\n' }, 'v1.0.0')
    local project = bundle_project()
    install(project, { dep.url .. '@v1.0.0' })
    local vendored = project .. '/lua/myplug/vendor/dep.lua'
    local original = slurp(vendored)

    -- Moving the tag must not change what the lock restores.
    dep.commit({ ['lua/dep/init.lua'] = 'return "moved"\n' }, 'v1.0.0')
    os.remove(vendored)
    install(project, {})

    assert.equal(slurp(vendored), original)
  end)

  it('resolves an entry whose manifest tag was edited', function()
    local dep = remote()
    dep.commit({ ['lua/dep/init.lua'] = 'return "v0.1.0"\n' }, 'v0.1.0')
    dep.commit({ ['lua/dep/init.lua'] = 'return "v0.2.0"\n' }, 'v0.2.0')
    local project = bundle_project()
    install(project, { dep.url .. '@v0.1.0' })

    local manifest = read_json(project .. '/nvelope.json')
    manifest.dependencies.dep = dep.url .. '@v0.2.0'
    write_json(project .. '/nvelope.json', manifest)
    install(project, {})

    assert.equal(require_vendored(project, 'dep'), 'v0.2.0')
    assert.equal(read_json(project .. '/nvelope.lock.json').dependencies.dep.ref, 'v0.2.0')
  end)

  it('needs no network when every vendored file matches the lock', function()
    local dep = remote()
    dep.commit({ ['lua/dep/init.lua'] = 'return "dep"\n' }, 'v1.0.0')
    local project = bundle_project()
    install(project, { dep.url .. '@v1.0.0' })
    vim.fn.delete((dep.url:gsub('^file://', '')), 'rf')

    local proc = cli { '-C', project, 'install' }
    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(proc.stdout, 'dependencies are up to date\n')
  end)

  it('fails under --frozen instead of changing anything', function()
    local dep = remote()
    dep.commit({ ['lua/dep/init.lua'] = 'return "dep"\n' }, 'v1.0.0')
    local project = bundle_project()
    install(project, { dep.url .. '@v1.0.0' })
    install(project, { '--frozen' })

    local vendored = project .. '/lua/myplug/vendor/dep.lua'
    local f = assert(io.open(vendored, 'wb'))
    f:write 'return "edited"\n'
    f:close()
    local lock = slurp(project .. '/nvelope.lock.json')

    run_fail({ '-C', project, 'install', '--frozen' }, 'would restore dep')
    assert.equal(slurp(vendored), 'return "edited"\n')
    assert.equal(slurp(project .. '/nvelope.lock.json'), lock)
  end)

  it('removes a vendored file whose dependency left the manifest', function()
    local keep, drop = remote(), remote()
    keep.commit({ ['lua/keep/init.lua'] = 'return "keep"\n' }, 'v1.0.0')
    drop.commit({ ['lua/drop/init.lua'] = 'return "drop"\n' }, 'v1.0.0')
    local project = bundle_project {
      ['lua/myplug/init.lua'] = 'return {}\n',
      ['lua/myplug/vendor/handwritten.lua'] = 'return "mine"\n',
    }
    install(project, { keep.url .. '@v1.0.0' })
    install(project, { drop.url .. '@v1.0.0' })

    write_json(project .. '/nvelope.json', {
      storage = 'bundle',
      name = 'myplug',
      dependencies = { keep = keep.url .. '@v1.0.0' },
    })
    install(project, {})

    local vendor_dir = project .. '/lua/myplug/vendor/'
    assert.is_nil(vim.uv.fs_stat(vendor_dir .. 'drop.lua'))
    assert.ok(vim.uv.fs_stat(vendor_dir .. 'keep.lua'))
    assert.is_nil(vim.uv.fs_stat(vendor_dir .. 'handwritten.lua'))
    assert.deep_equal(
      vim.tbl_keys(read_json(project .. '/nvelope.lock.json').dependencies),
      { 'keep' }
    )
  end)

  it('fails under --frozen while vendor/ holds a file that install did not write', function()
    local dep = remote()
    dep.commit({ ['lua/dep/init.lua'] = 'return "dep"\n' }, 'v1.0.0')
    local project = bundle_project()
    install(project, { dep.url .. '@v1.0.0' })
    local stray = project .. '/lua/myplug/vendor/old/dep.lua'
    vim.fn.mkdir(vim.fs.dirname(stray), 'p')
    local f = assert(io.open(stray, 'wb'))
    f:write 'return "old"\n'
    f:close()

    run_fail({ '-C', project, 'install', '--frozen' }, 'would delete lua/myplug/vendor/old/dep.lua')
    assert.ok(vim.uv.fs_stat(stray))

    install(project, {})
    assert.is_nil(vim.uv.fs_stat(vim.fs.dirname(stray)))
    assert.ok(vim.uv.fs_stat(project .. '/lua/myplug/vendor/dep.lua'))
  end)
end)

describe('install without arguments during a merge conflict', function()
  --- Merge `ours` and `theirs` from `base` as git does, leaving conflict markers
  --- in `diff3` style, whose base section the plain style lacks.
  --- @return string
  local function merge(base, ours, theirs)
    local dir = vim.fn.tempname()
    vim.fn.mkdir(dir, 'p')
    for name, text in pairs { base = base, ours = ours, theirs = theirs } do
      local f = assert(io.open(dir .. '/' .. name, 'wb'))
      f:write(text)
      f:close()
    end
    local proc = vim
      .system({ 'git', 'merge-file', '--diff3', '-p', 'ours', 'base', 'theirs' }, { cwd = dir })
      :wait()
    vim.fn.delete(dir, 'rf')
    local merged = assert(proc.stdout)
    assert.contains(merged, '<<<<<<<')
    return merged
  end

  --- A lock that moved `a` to v2.0.0 on one side, and to v3.0.0 beside a new
  --- `b` on the other, under a manifest that took `a_ref` and `b`. The vendored
  --- files are the other side's.
  --- @param storage 'bundle'|'fs'
  --- @param a_ref? string default v2.0.0
  --- @return string project
  local function conflicted_project(storage, a_ref)
    local a, b = remote(), remote()
    a.commit({ ['lua/a/init.lua'] = 'return "a1"\n' }, 'v1.0.0')
    a.commit({ ['lua/a/init.lua'] = 'return "a2"\n' }, 'v2.0.0')
    a.commit({ ['lua/a/init.lua'] = 'return "a3"\n' }, 'v3.0.0')
    b.commit({ ['lua/b/init.lua'] = 'return "b1"\n' }, 'v1.0.0')
    local project = fixture {
      ['lua/myplug/init.lua'] = 'return {}\n',
      ['nvelope.json'] = vim.json.encode { storage = storage },
    }
    local lock = project .. '/nvelope.lock.json'
    install(project, { a.url .. '@v1.0.0' })
    local base = slurp(lock)
    install(project, { a.url .. '@v2.0.0' })
    local ours = slurp(lock)
    install(project, { a.url .. '@v3.0.0' })
    install(project, { b.url .. '@v1.0.0' })
    local theirs = slurp(lock)

    local f = assert(io.open(lock, 'wb'))
    f:write(merge(base, ours, theirs))
    f:close()
    write_json(project .. '/nvelope.json', {
      storage = storage,
      dependencies = { a = a.url .. '@' .. (a_ref or 'v2.0.0'), b = b.url .. '@v1.0.0' },
    })
    return project
  end

  it('keeps the side of each entry that matches the manifest', function()
    local project = conflicted_project 'bundle'

    local proc = cli { '-C', project, 'install' }

    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(proc.stdout, 'restored a\n')
    assert.equal(require_vendored(project, 'a'), 'a2')
    assert.equal(require_vendored(project, 'b'), 'b1')
    local lock = read_json(project .. '/nvelope.lock.json').dependencies
    assert.equal(lock.a.ref, 'v2.0.0')
    assert.equal(lock.b.ref, 'v1.0.0')
  end)

  it('deletes the files that only the other side vendored', function()
    local project = conflicted_project 'fs'

    install(project, {})

    local paths = vim.fn.glob(project .. '/lua/myplug/vendor/**/*.lua', false, true)
    local vendored = table.concat(vim.tbl_map(slurp, paths))
    assert.contains(vendored, '"a2"')
    assert.equal(vendored:find('"a3"', 1, true), nil)
  end)

  it('fails under --frozen even when every vendored file matches', function()
    local project = conflicted_project('bundle', 'v3.0.0')
    local lock = slurp(project .. '/nvelope.lock.json')

    run_fail(
      { '-C', project, 'install', '--frozen' },
      'install --frozen: would rewrite nvelope.lock.json, which has merge conflicts'
    )
    assert.equal(slurp(project .. '/nvelope.lock.json'), lock)
  end)

  it('refuses a manifest with merge conflicts, which only its author can merge', function()
    local project = fixture {
      ['lua/myplug/init.lua'] = 'return {}\n',
      ['nvelope.json'] = table.concat({
        '{',
        '<<<<<<< ours',
        '  "dependencies": { "a": "jrop/a.nvim@v2.0.0" }',
        '=======',
        '  "dependencies": { "a": "jrop/a.nvim@v3.0.0" }',
        '>>>>>>> theirs',
        '}',
        '',
      }, '\n'),
    }

    run_fail({ '-C', project, 'install' }, 'nvelope.json has merge conflicts; resolve them first')
  end)
end)

describe('migrate', function()
  --- A project vendoring `dep` at v1.0.0 under the file names nvelope had
  --- before its rename, with its vendored file as nvim-bundle left it.
  --- @param files table<string, string>?
  --- @return string project, string commit, table dep
  local function nvim_bundle_project(files)
    local dep = remote()
    local commit =
      dep.commit({ ['lua/dep/init.lua'] = '-- Tested with nvim-bundle.\nreturn "dep"\n' }, 'v1.0.0')
    local project = bundle_project(files)
    install(project, { dep.url .. '@v1.0.0' })
    assert(os.rename(project .. '/nvelope.json', project .. '/nvim-bundle.json'))
    assert(os.rename(project .. '/nvelope.lock.json', project .. '/nvim-bundle.lock.json'))
    local f = assert(io.open(project .. '/lua/myplug/vendor/dep.lua', 'wb'))
    f:write 'return "built by nvim-bundle"\n'
    f:close()
    return project, commit, dep
  end

  it('stops every other command until the project is migrated', function()
    local project = nvim_bundle_project()

    run_fail({ '-C', project, 'install' }, 'found nvim-bundle.json; run `nvl migrate` to rename it')
  end)

  it('renames both files and rebuilds each dependency at its locked commit', function()
    local project, commit, dep = nvim_bundle_project()
    dep.commit({ ['lua/dep/init.lua'] = 'return "moved"\n' }, 'v1.0.0')

    local proc = cli { '-C', project, 'migrate' }

    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(
      proc.stdout,
      table.concat({
        'renamed nvim-bundle.json to nvelope.json',
        'renamed nvim-bundle.lock.json to nvelope.lock.json',
        'rebuilt dep',
        '',
      }, '\n')
    )
    assert.is_nil(vim.uv.fs_stat(project .. '/nvim-bundle.json'))
    assert.equal(require_vendored(project, 'dep'), 'dep')
    local locked = read_json(project .. '/nvelope.lock.json').dependencies.dep
    assert.equal(locked.commit, commit)
    assert.equal(locked.ref, 'v1.0.0')
    install(project, { '--frozen' })
  end)

  it('pins nvelope in mise.toml and lists the lines that still name nvim-bundle', function()
    local project = nvim_bundle_project {
      ['lua/myplug/init.lua'] = 'return {}\n',
      ['mise.toml'] = table.concat({
        '[tools]',
        '"github:jrop/nvim-bundle" = "0.5.4"',
        '',
        '[tasks.vendor]',
        'run = "nvim-bundle -C ../dep build dep"',
        '',
      }, '\n'),
    }
    for _, argv in ipairs { { 'init', '-q' }, { 'add', '-A' } } do
      local git = vim.system(vim.list_extend({ 'git' }, argv), { cwd = project }):wait()
      assert.equal(git.code, 0, git.stderr)
    end

    local proc = cli { '-C', project, 'migrate' }

    assert.equal(proc.code, 0, proc.stderr)
    assert.contains(
      slurp(project .. '/mise.toml'),
      ('"github:jrop/nvelope.nvim" = "%s"'):format(cli_version())
    )
    local stdout = proc.stdout or ''
    assert.contains(stdout, ('pinned nvelope %s in mise.toml\n'):format(cli_version()))
    assert.contains(
      stdout,
      'still mentions nvim-bundle: mise.toml:5:run = "nvim-bundle -C ../dep build dep"\n'
    )
    assert.equal(stdout:find('lua/myplug/vendor/', 1, true), nil)
    local tracked = vim.system({ 'git', 'ls-files' }, { cwd = project }):wait().stdout or ''
    assert.contains(tracked, 'nvelope.json\n')
    assert.equal(tracked:find('nvim-bundle.json', 1, true), nil)
  end)
end)

describe('remove', function()
  it('deletes the vendored file and both entries', function()
    local dep = remote()
    dep.commit({ ['lua/dep/init.lua'] = 'return "dep"\n' }, 'v1.0.0')
    local project = bundle_project()
    install(project, { dep.url .. '@v1.0.0' })

    local proc = cli { '-C', project, 'remove', 'dep' }
    assert.equal(proc.code, 0, proc.stderr)

    assert.is_nil(vim.uv.fs_stat(project .. '/lua/myplug/vendor/dep.lua'))
    assert.is_nil(next(read_json(project .. '/nvelope.json').dependencies))
    assert.is_nil(next(read_json(project .. '/nvelope.lock.json').dependencies))
  end)

  it(
    'rejects an alias that is not a dependency',
    function() run_fail({ '-C', fixture {}, 'remove', 'nope' }, 'nope is not a dependency') end
  )
end)

describe('update', function()
  it('moves a tagged dependency to its newest stable tag', function()
    local dep = remote()
    dep.commit({ ['lua/dep/init.lua'] = 'return "v0.1.0"\n' }, 'v0.1.0')
    dep.commit({ ['lua/dep/init.lua'] = 'return "v0.2.0"\n' }, 'v0.2.0')
    local project = bundle_project()
    install(project, { dep.url .. '@v0.1.0' })

    local proc = cli { '-C', project, 'update' }
    assert.equal(proc.code, 0, proc.stderr)

    assert.equal(proc.stdout, 'updated dep v0.1.0 -> v0.2.0\n')
    assert.equal(require_vendored(project, 'dep'), 'v0.2.0')
    assert.equal(read_json(project .. '/nvelope.json').dependencies.dep, dep.url .. '@v0.2.0')
  end)

  it('moves a branch to its new head and leaves a rev alone', function()
    local tracked, pinned = remote(), remote()
    local old = tracked.commit { ['lua/tracked/init.lua'] = 'return "old"\n' }
    local rev = pinned.commit { ['lua/pinned/init.lua'] = 'return "pinned"\n' }
    local project = bundle_project()
    write_json(project .. '/nvelope.json', {
      storage = 'bundle',
      dependencies = {
        tracked = tracked.url .. '@main',
        pinned = pinned.url .. '@' .. rev,
      },
    })
    install(project, {})
    local new = tracked.commit { ['lua/tracked/init.lua'] = 'return "new"\n' }
    pinned.commit { ['lua/pinned/init.lua'] = 'return "later"\n' }

    local proc = cli { '-C', project, 'update' }
    assert.equal(proc.code, 0, proc.stderr)

    assert.equal(proc.stdout, ('updated tracked %s -> %s\n'):format(old:sub(1, 7), new:sub(1, 7)))
    assert.equal(require_vendored(project, 'tracked'), 'new')
    assert.equal(require_vendored(project, 'pinned'), 'pinned')
  end)
end)

describe('outdated', function()
  it('lists newer tags and branch heads without changing anything', function()
    local tagged, tracked, pinned = remote(), remote(), remote()
    tagged.commit({ ['lua/tagged/init.lua'] = 'return 1\n' }, 'v0.1.0')
    tagged.commit({ ['lua/tagged/init.lua'] = 'return 2\n' }, 'v0.2.0')
    local old = tracked.commit { ['lua/tracked/init.lua'] = 'return 1\n' }
    local rev = pinned.commit { ['lua/pinned/init.lua'] = 'return 1\n' }
    local project = bundle_project()
    write_json(project .. '/nvelope.json', {
      storage = 'bundle',
      dependencies = {
        tagged = tagged.url .. '@v0.1.0',
        tracked = tracked.url .. '@main',
        pinned = pinned.url .. '@' .. rev,
      },
    })
    install(project, {})
    local new = tracked.commit { ['lua/tracked/init.lua'] = 'return 2\n' }
    local manifest = slurp(project .. '/nvelope.json')

    local proc = cli { '-C', project, 'outdated' }
    assert.equal(proc.code, 0, proc.stderr)

    assert.equal(
      proc.stdout,
      ('pinned is pinned to %s\ntagged v0.1.0 -> v0.2.0\ntracked %s -> %s\n'):format(
        rev:sub(1, 7),
        old:sub(1, 7),
        new:sub(1, 7)
      )
    )
    assert.equal(slurp(project .. '/nvelope.json'), manifest)
  end)
end)

describe('ls', function()
  --- A tagged repository whose package `name` vendors each of `vendored`, a
  --- list of `{ package, its repository }`, with `storage`, the way a library
  --- that uses nvelope commits its `vendor/` directory.
  --- @param storage 'bundle'|'fs'
  --- @param name string
  --- @param vendored { [1]: string, [2]: spec.helpers.Remote }[]
  --- @return spec.helpers.Remote
  local function library(storage, name, vendored)
    local dir = fixture {
      [('lua/%s/init.lua'):format(name)] = 'return {}\n',
      ['nvelope.json'] = vim.json.encode { storage = storage },
    }
    for _, dep in ipairs(vendored) do
      install(dir, { dep[2].url .. '@v1.0.0', dep[1] })
    end
    local repo = remote(dir)
    repo.commit({}, 'v1.0.0')
    return repo
  end

  --- @param name string
  --- @return spec.helpers.Remote
  local function leaf(name)
    local repo = remote()
    repo.commit({ [('lua/%s/init.lua'):format(name)] = 'return {}\n' }, 'v1.0.0')
    return repo
  end

  it('prints the dependencies that each dependency vendors, from the lock', function()
    local mid = library('bundle', 'mid', { { 'leaf', leaf 'leaf' } })
    local outer = library('bundle', 'outer', { { 'mid', mid } })
    local project = bundle_project()
    install(project, { outer.url .. '@v1.0.0', 'outer' })

    local proc = cli { '-C', project, 'ls' }

    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(
      proc.stdout,
      table.concat({
        'myplug',
        '└── outer@v1.0.0',
        '    └── mid@v1.0.0',
        '        └── leaf@v1.0.0',
        '',
      }, '\n')
    )
  end)

  it('labels an fs dependency whose files another fs dependency already holds', function()
    local shared = leaf 'shared'
    local outer = library('fs', 'outer', { { 'shared', shared } })
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    install(project, { outer.url .. '@v1.0.0', 'outer' })
    install(project, { shared.url .. '@v1.0.0', 'shared' })

    local proc = cli { '-C', project, 'ls' }

    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(
      proc.stdout,
      table.concat({
        'myplug',
        '├── outer@v1.0.0',
        '│   └── shared@v1.0.0',
        '└── shared@v1.0.0 deduped',
        '',
      }, '\n')
    )
  end)

  it('labels no bundled copy as deduped, because a bundle shares no files', function()
    local shared = leaf 'shared'
    local outer = library('bundle', 'outer', { { 'shared', shared } })
    local project = bundle_project()
    install(project, { outer.url .. '@v1.0.0', 'outer' })
    install(project, { shared.url .. '@v1.0.0', 'shared' })

    local proc = cli { '-C', project, 'ls' }

    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(
      proc.stdout,
      table.concat({
        'myplug',
        '├── outer@v1.0.0',
        '│   └── shared@v1.0.0',
        '└── shared@v1.0.0',
        '',
      }, '\n')
    )
  end)

  it('labels a dependency that install has yet to restore, as in a fresh clone', function()
    local project = fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    install(project, { '--dev', leaf('tool').url .. '@v1.0.0', 'tool' })
    os.remove(project .. '/lua/myplug/vendor/tool.lua')

    local proc = cli { '-C', project, 'ls' }

    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(proc.stdout, 'myplug\n└── tool@v1.0.0 (not installed)\n')
  end)
end)
