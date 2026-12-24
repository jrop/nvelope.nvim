local Test = require 'nvelope.vendor.test'
local files = require 'nvelope.files'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

after_each(h.remove_created)

--- The checkout's CLI, stamped with `version` as a release is. A real bundle
--- takes seconds to build, and `bundle_spec` builds one.
--- @param out string
--- @param version string
local function build_nvl(out, version)
  local entry = h.slurp 'lua/nvelope.lua'
  local prelude = ('#!/usr/bin/env -S nvim --clean -l\nvim.g.nvelope_version = %q; package.path = %q .. package.path\n'):format(
    version,
    vim.fn.getcwd() .. '/lua/?.lua;'
  )
  files.write(out, prelude .. entry:gsub('^#![^\n]*\n', ''))
  assert(vim.uv.fs_chmod(out, 493)) -- 0755
end

--- An installed nvl at `version`, and a release directory whose latest is
--- `latest`, published with its checksum.
--- @param version string
--- @param latest string
--- @return string nvl, string release
local function installed_and_release(version, latest)
  local dir = h.fixture {}
  local nvl, release = dir .. '/bin/nvl', dir .. '/release'
  build_nvl(nvl, version)
  build_nvl(release .. '/nvl', latest)
  --- @type string
  local sum = vim.fn.sha256(h.slurp(release .. '/nvl'))
  local f = assert(io.open(release .. '/nvl.sha256', 'wb'))
  f:write(sum .. '  nvl\n')
  f:close()
  return nvl, release
end

--- @param nvl string
--- @param release string
--- @return vim.SystemCompleted
local function self_update(nvl, release)
  return vim
    .system(
      { nvl, 'self-update' },
      { text = true, env = { NVL_RELEASES_URL = 'file://' .. release } }
    )
    :wait()
end

--- @param nvl string
--- @return string
local function reported_version(nvl)
  local proc = vim.system({ nvl, '--version' }, { text = true }):wait()
  assert.equal(proc.code, 0, proc.stderr)
  return assert((proc.stdout or ''):match '^nvelope (%S+)')
end

describe('self-update', function()
  it('replaces an older nvl with the latest release', function()
    local nvl, release = installed_and_release('0.1.0', '0.2.0')

    local proc = self_update(nvl, release)

    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(proc.stdout, 'updated nvl from 0.1.0 to 0.2.0\n')
    assert.equal(reported_version(nvl), '0.2.0')
    assert.is_nil(vim.uv.fs_stat(nvl .. '.part'))
  end)

  it('leaves nvl alone when it is the latest release', function()
    local nvl, release = installed_and_release('0.2.0', '0.2.0')
    local before = h.slurp(nvl)

    local proc = self_update(nvl, release)

    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(proc.stdout, 'nvl 0.2.0 is up to date\n')
    assert.equal(h.slurp(nvl), before)
    assert.is_nil(vim.uv.fs_stat(nvl .. '.part'))
  end)

  it('refuses a download that does not match its checksum', function()
    local nvl, release = installed_and_release('0.1.0', '0.2.0')
    local f = assert(io.open(release .. '/nvl.sha256', 'wb'))
    f:write(('0'):rep(64) .. '  nvl\n')
    f:close()

    local proc = self_update(nvl, release)

    assert.equal(proc.code, 1, proc.stdout)
    assert.contains(proc.stderr or '', 'does not match nvl.sha256')
    assert.equal(reported_version(nvl), '0.1.0')
    assert.is_nil(vim.uv.fs_stat(nvl .. '.part'))
  end)

  it('defers to mise for a copy that mise installed', function()
    local dir = h.fixture {}
    local nvl = dir .. '/mise/installs/github-jrop-nvelope-nvim/0.1.0/nvl'
    build_nvl(nvl, '0.1.0')

    local proc = self_update(nvl, dir)

    assert.equal(proc.code, 1, proc.stdout)
    assert.contains(proc.stderr or '', 'mise installed this nvl')
  end)

  it(
    'refuses to run from a checkout',
    function() h.run_fail({ 'self-update' }, 'a checkout cannot self-update') end
  )
end)
