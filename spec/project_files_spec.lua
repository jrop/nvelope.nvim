local Test = require 'nvelope.vendor.test'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

local fixture = h.fixture
local cli = h.cli
local run_fail = h.run_fail
local load_module = h.load_module

after_each(h.remove_created)

describe('project files', function()
  -- `remove` reads both files before it looks at its argument, so it checks
  -- them without touching git or the network.
  --- @param files table<string, string>
  --- @param pattern string
  local function rejects(files, pattern)
    run_fail({ '-C', fixture(files), 'remove', 'dep' }, pattern)
  end

  --- @param entry any
  --- @return string
  local function manifest(entry) return vim.json.encode { dependencies = { dep = entry } } end

  --- @param fields table<string, any>
  --- @return string
  local function lock(fields)
    local entry = {
      source = 'https://example.com/dep',
      ref = 'v1.0.0',
      kind = 'tag',
      commit = string.rep('a', 40),
      built_with = '0.1.0',
      sha256 = string.rep('b', 64),
    }
    return vim.json.encode {
      lock_version = fields.lock_version or 1,
      dependencies = { dep = vim.tbl_extend('force', entry, fields.entry or {}) },
    }
  end

  it(
    'rejects a manifest that is not JSON',
    function() rejects({ ['nvelope.json'] = '{' }, 'nvelope.json is not valid JSON') end
  )

  it(
    'rejects a manifest that is not an object',
    function()
      rejects({ ['nvelope.json'] = '"x"' }, 'nvelope.json: expected nvelope.deps.Manifest, got "x"')
    end
  )

  it(
    'rejects an object entry without a repo',
    function()
      rejects(
        { ['nvelope.json'] = manifest { ref = 'v1' } },
        'nvelope.json: .dependencies.dep.repo: expected string, got nil'
      )
    end
  )

  it(
    'rejects an unknown field in an object entry',
    function()
      rejects(
        { ['nvelope.json'] = manifest { repo = 'me/dep', reop = 'x' } },
        'nvelope.json: .dependencies.dep.reop: unexpected key'
      )
    end
  )

  it(
    'rejects storage on one dependency, because storage is the whole project’s',
    function()
      rejects(
        { ['nvelope.json'] = manifest { repo = 'me/dep', storage = 'fs' } },
        'nvelope.json: .dependencies.dep.storage: unexpected key'
      )
    end
  )

  it(
    'rejects a storage that is neither bundle nor fs',
    function()
      rejects(
        { ['nvelope.json'] = vim.json.encode { storage = 'zip', dependencies = {} } },
        "nvelope.json: .storage: expected nvelope.deps.Storage ('bundle'|'fs'), got \"zip\""
      )
    end
  )

  it(
    'rejects an fs lock entry that records no files',
    function()
      rejects({
        ['nvelope.json'] = manifest 'me/dep@v1.0.0',
        ['nvelope.lock.json'] = lock { entry = { storage = 'fs' } },
      }, 'A bundle records sha256, and fs storage records files')
    end
  )

  it('reports only the object form for a bad object entry', function()
    local proc = cli {
      '-C',
      fixture { ['nvelope.json'] = manifest { repo = 'me/dep', exclude = 'x' } },
      'remove',
      'dep',
    }
    local stderr = proc.stderr or ''
    assert.equal(proc.code, 1)
    assert.contains(stderr, 'nvelope.json: .dependencies.dep.exclude: expected string[], got "x"')
    assert.is_nil((stderr:find('alt', 1, true)), stderr)
  end)

  it(
    'names both forms for an entry of another type',
    function()
      rejects(
        { ['nvelope.json'] = manifest(42) },
        'nvelope.json: .dependencies.dep: expected nvelope.deps.ManifestDependency '
          .. '(string|nvelope.deps.DependencyObject), got 42'
      )
    end
  )

  it(
    'rejects an alias listed as both a dependency and a dev dependency',
    function()
      rejects({
        ['nvelope.json'] = vim.json.encode {
          dependencies = { dep = 'me/dep' },
          dev_dependencies = { dep = 'me/dep' },
        },
      }, 'An alias is listed in dependencies or dev_dependencies, not both')
    end
  )

  it(
    'treats a null field as absent',
    function() rejects({ ['nvelope.json'] = '{"dependencies": null}' }, 'dep is not a dependency') end
  )

  it(
    'rejects a lock in an unknown format',
    function()
      rejects(
        { ['nvelope.lock.json'] = lock { lock_version = 2 } },
        'nvelope.lock.json: .lock_version: expected 1, got 2'
      )
    end
  )

  it(
    'rejects a lock entry with an unknown ref kind',
    function()
      rejects(
        { ['nvelope.lock.json'] = lock { entry = { kind = 'commit' } } },
        "nvelope.lock.json: .dependencies.dep.kind: expected nvelope.git.RefKind ('tag'|'branch'|'rev'), got \"commit\""
      )
    end
  )

  it('rejects an unknown bundle option from the Lua API', function()
    local root = fixture { ['entry.lua'] = 'return 1\n' }
    local ok, err = pcall(load_module().bundle, { root = root, entry = 'entry', exlude = {} })
    assert.equal(ok, false)
    assert.contains(tostring(err), 'bundle options: .exlude: unexpected key')
  end)
end)
