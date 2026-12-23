local Test = require 'nvelope.vendor.test'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

local fixture = h.fixture
local compile_bundle = h.compile_bundle
local run_entry = h.run_entry

after_each(h.remove_created)

describe('static requires', function()
  it('resolves pcall(require, ...) to a bundled module', function()
    local root = fixture {
      ['entry.lua'] = "local ok, dep = pcall(require, 'dep')\nreturn { ok = ok, dep = dep }\n",
      ['dep.lua'] = "return 'dep'\n",
    }
    local entry = compile_bundle(root, 'entry')()
    assert.equal(entry.ok, true)
    assert.equal(entry.dep, 'dep')
  end)

  it('resolves xpcall(require, handler, ...) to a bundled module', function()
    local root = fixture {
      ['entry.lua'] = "local ok, dep = xpcall(require, function(err) return err end, 'dep')\n"
        .. 'return { ok = ok, dep = dep }\n',
      ['dep.lua'] = "return 'dep'\n",
    }
    local entry = compile_bundle(root, 'entry')()
    assert.equal(entry.ok, true)
    assert.equal(entry.dep, 'dep')
  end)

  it('leaves a string alone, whatever it says', function()
    local root = fixture {
      ['entry.lua'] = "return require 'dep' .. ' __nvl_link_1_()'\n",
      ['dep.lua'] = "return 'dep'\n",
    }
    assert.equal(compile_bundle(root, 'entry')(), 'dep __nvl_link_1_()')
  end)

  it('leaves a shadowed require dynamic', function()
    local root = fixture {
      ['entry.lua'] = "local function require(name) return 'local-' .. name end\n"
        .. "return require 'dep'\n",
      ['dep.lua'] = "return 'bundled'\n",
    }
    assert.equal(compile_bundle(root, 'entry')(), 'local-dep')
  end)

  local DEP = { ['dep.lua'] = "return 'bundled'\n" }

  --- What `source` returns once bundled, when only the bundle has `dep`.
  --- @param source string
  local function bundled(source)
    local root = fixture(vim.tbl_extend('error', { ['entry.lua'] = source }, DEP))
    return compile_bundle(root, 'entry')()
  end

  it(
    'links a require beside fields and methods that share its name',
    function()
      assert.equal(
        bundled "local t = { require = 1, pcall = 2 }\nfunction t.xpcall() end\nfunction t:require() end\nreturn require 'dep'\n",
        'bundled'
      )
    end
  )

  it('links the calls outside the scope of a local named require', function()
    local values = bundled(
      "local function own(require) return require 'dep' end\n"
        .. "return { own(function(name) return 'own-' .. name end), require 'dep' }\n"
    )
    assert.deep_equal(values, { 'own-dep', 'bundled' })
  end)

  it('links a require under another name', function()
    for _, source in ipairs {
      "local load = require\nreturn load 'dep'\n",
      "local require = require\nreturn require 'dep'\n",
      "local a, b = 1, require\nlocal c = b\nreturn c 'dep'\n",
      "return _G.require 'dep'\n",
      "return _G['require'] 'dep'\n",
      "return (require) 'dep'\n",
      "local load, try = require, pcall\nreturn select(2, try(load, 'dep'))\n",
    } do
      assert.equal(bundled(source), 'bundled')
    end
  end)

  it('leaves a name dynamic when it can hold another function', function()
    for _, source in ipairs {
      "local load = require\nload = function(name) return 'own-' .. name end\nreturn load 'dep'\n",
      "local old = require\nrequire = function(name) return 'own-' .. name end\n"
        .. "local value = require 'dep'\nrequire = old\nreturn value\n",
      "local old = require\n_G.require = function(name) return 'own-' .. name end\n"
        .. "local value = require 'dep'\n_G.require = old\nreturn value\n",
    } do
      assert.equal(bundled(source), 'own-dep')
    end
  end)

  it('embeds a file through a renamed require', function()
    local root = fixture {
      ['lua/demo/init.lua'] = "local load = require\nlocal embed = load 'demo.vendor.nvl.embed'\nreturn embed.text 'note.txt'\n",
      ['note.txt'] = 'hello',
    }
    assert.equal(compile_bundle(root .. '/lua', 'demo')(), 'hello')
  end)

  it('links a multi-line require and keeps the lines after it in place', function()
    local err, _, line = run_entry(
      "local dep = require(\n  'dep'\n)\nerror(dep)\n",
      nil,
      { ['dep.lua'] = "return 'bundled'\n" }
    )
    assert.contains(tostring(err), 'bundled')
    assert.equal(line, 4)
  end)

  it('resolves escaped and long-string literals', function()
    local root = fixture {
      ['entry.lua'] = "return { escaped = require 'pkg\\46util', long = require [[pkg.util]] }\n",
      ['pkg/util.lua'] = "return { name = 'util' }\n",
    }
    local value = compile_bundle(root, 'entry')()
    assert.equal(value.escaped.name, 'util')
    assert.equal(value.long, value.escaped)
  end)

  it('passes the module id as a vararg', function()
    local root = fixture {
      ['entry.lua'] = "return require 'dep'\n",
      ['dep.lua'] = 'return ...\n',
    }
    assert.equal(compile_bundle(root, 'entry')(), 'dep')
  end)

  it('returns true for a module with no return value, as require does', function()
    local root = fixture {
      ['entry.lua'] = "return require 'side_effect'\n",
      ['side_effect.lua'] = 'local value = 1\n',
    }
    assert.equal(compile_bundle(root, 'entry')(), true)
  end)
end)
