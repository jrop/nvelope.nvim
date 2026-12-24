local Test = require 'nvelope.vendor.test'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

local fixture = h.fixture
local install = h.install
local load_bundle = h.load_bundle
local remote = h.remote
local run_fail = h.run_fail
local run_ok = h.run_ok

after_each(h.remove_created)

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

--- @param path string
--- @param content string
local function write(path, content)
  vim.fn.mkdir(vim.fs.dirname(path), 'p')
  local f = assert(io.open(path, 'wb'))
  f:write(content)
  f:close()
end

local TYPES_BUILD = "return require('myplug.vendor.nvl.types').generate()\n"

local SETUP = table.concat({
  "local types = require 'myplug.types'",
  '',
  '---@class (exact) myplug.Opts',
  '---@field name string',
  "---@field mode? 'n'|'v'",
  '',
  'local M = {}',
  '',
  '---@param opts myplug.Opts',
  'function M.setup(opts)',
  "  opts = types.check(opts, 'myplug.Opts')",
  '  return opts.name',
  'end',
  '',
  'return M',
  '',
}, '\n')

local CALL_SETUP = [[
local myplug = require 'myplug'
local ok, result = pcall(myplug.setup, %s)
io.stdout:write(tostring(result))
]]

--- @return string project
local function project_with_setup()
  local project = fixture {
    ['nvelope.json'] = vim.json.encode { name = 'myplug' },
    ['lua/myplug/types.build.lua'] = TYPES_BUILD,
    ['lua/myplug/init.lua'] = SETUP,
  }
  install(project, {})
  return project
end

describe('the types build output', function()
  describe('in development', function()
    it('checks a value against the annotations in the source', function()
      local project = project_with_setup()
      assert.equal(run_in(project, CALL_SETUP:format "{ name = 'a', mode = 'v' }"), 'a')
      assert.equal(
        run_in(project, CALL_SETUP:format "{ name = 1, color = 'red' }"),
        project
          .. '/lua/myplug/init.lua:11: myplug.Opts: 2 problems:\n'
          .. '  .color: unexpected key\n'
          .. '  .name: expected string, got 1'
      )
    end)

    it('holds only the validators and the functions that the project uses', function()
      --- @param lua string
      --- @return string
      local function built(lua)
        local project = fixture {
          ['nvelope.json'] = vim.json.encode { name = 'myplug' },
          ['lua/myplug/types.build.lua'] = TYPES_BUILD,
          ['lua/myplug/init.lua'] = '--- @alias myplug.Name string\n' .. lua,
        }
        install(project, {})
        return h.slurp(project .. '/lua/myplug/types.lua')
      end
      local small =
        built "local types = require 'myplug.types'\nreturn types.check(arg, 'myplug.Name')\n"
      assert.contains(small, "M.string = basic 'string'")
      assert.contains(small, 'function M.check(')
      for _, unused in ipairs {
        'M.number',
        'M.record',
        'M.union',
        'M.refine',
        'check_list',
        'json',
      } do
        assert.is_nil((small:find(unused, 1, true)), unused)
      end
      assert.ok(#small < 5000, #small .. ' bytes')

      local direct = built "return require('myplug.types').check_json(arg, 'myplug.Name')\n"
      assert.contains(direct, 'function M.check_json(')
      assert.is_nil((direct:find('check_list', 1, true)))

      local whole = built "local types = require 'myplug.types'\nreturn types\n"
      assert.contains(whole, 'function M.check_list(')
      assert.contains(whole, 'function M.refine(')
    end)

    it('says to run nvl build for a check that it does not have yet', function()
      local project = project_with_setup()
      write(
        project .. '/lua/myplug/later.lua',
        table.concat({
          "local types = require 'myplug.types'",
          '---@class myplug.Later',
          '---@field at integer',
          "return function(value) return types.check(value, 'myplug.Later') end",
          '',
        }, '\n')
      )
      local call = "local ok, err = pcall(require 'myplug.later', { at = 'x' })\n"
        .. 'io.stdout:write(tostring(err))'
      assert.contains(
        run_in(project, call),
        "unknown class or alias 'myplug.Later': run `nvl build` after adding a check"
      )

      local proc = h.cli { '-C', project, 'build' }
      assert.equal(proc.code, 0, proc.stderr)
      assert.contains(proc.stdout or '', 'built lua/myplug/types.lua')
      assert.contains(run_in(project, call), 'myplug.Later: .at: expected integer, got "x"')
    end)

    it('ignores the annotations of a class that no check names', function()
      local project = fixture {
        ['nvelope.json'] = vim.json.encode { name = 'myplug' },
        ['lua/myplug/types.build.lua'] = TYPES_BUILD,
        ['lua/myplug/init.lua'] = SETUP,
        ['lua/myplug/broken.lua'] = '---@class myplug.Broken\n---@field a string|\n',
      }
      install(project, {})
      assert.equal(run_in(project, CALL_SETUP:format "{ name = 'a' }"), 'a')
    end)

    it('holds only the classes that checks through this module name', function()
      local project = project_with_setup()
      write(
        project .. '/lua/myplug/vendor/dep/init.lua',
        table.concat({
          "local types = require 'dep.types'",
          '---@class dep.Thing',
          '---@field a string',
          "return types.check({ a = '' }, 'dep.Thing')",
          '',
        }, '\n')
      )
      assert.equal(h.cli({ '-C', project, 'build' }).code, 0)
      local generated = h.slurp(project .. '/lua/myplug/types.lua')
      assert.contains(generated, "entries['myplug.Opts'] = ")
      assert.ok(not generated:find("entries['dep.Thing']", 1, true))
    end)

    it('leaves a variable alone that only has the name of the one that holds the module', function()
      local project = fixture {
        ['nvelope.json'] = vim.json.encode { name = 'myplug' },
        ['lua/myplug/types.build.lua'] = TYPES_BUILD,
        ['lua/myplug/init.lua'] = SETUP:gsub(
          'return M\n',
          'function M.other(types, name) return types.check({}, name) end\n\nreturn M\n'
        ),
      }
      assert.equal(h.cli({ '-C', project, 'build' }).code, 0)
      assert.contains(h.slurp(project .. '/lua/myplug/types.lua'), "entries['myplug.Opts'] = ")
    end)

    --- @param init string the project's lua/myplug/init.lua
    --- @param message string
    local function build_fails(init, message)
      local project = fixture {
        ['nvelope.json'] = vim.json.encode { name = 'myplug' },
        ['lua/myplug/types.build.lua'] = TYPES_BUILD,
        ['lua/myplug/init.lua'] = init,
      }
      run_fail({ '-C', project, 'build' }, message)
    end

    it('fails the build on a check of an unknown class, naming the check', function()
      build_fails(
        "local types = require 'myplug.types'\n\nreturn types.check_list({}, 'myplug.Nope')\n",
        "nvl: lua/myplug/types.build.lua failed: lua/myplug/init.lua:3: unknown class or alias 'myplug.Nope'"
      )
      build_fails(
        "local types = require 'myplug.types'\nreturn pcall(types.check, {}, 'myplug.Nope')\n",
        "lua/myplug/init.lua:2: unknown class or alias 'myplug.Nope'"
      )
    end)

    it('finds a check through a variable, xpcall, or a renamed pcall', function()
      build_fails(
        "local types = require 'myplug.types'\nlocal check = types.check\nreturn check({}, 'myplug.Nope')\n",
        "lua/myplug/init.lua:3: unknown class or alias 'myplug.Nope'"
      )
      build_fails(
        "local types = require 'myplug.types'\nreturn xpcall(types.check, print, {}, 'myplug.Nope')\n",
        "lua/myplug/init.lua:2: unknown class or alias 'myplug.Nope'"
      )
      build_fails(
        "local types = require 'myplug.types'\nlocal try = pcall\nreturn try(types.check, {}, 'myplug.Nope')\n",
        "lua/myplug/init.lua:3: unknown class or alias 'myplug.Nope'"
      )
    end)

    it('fails the build on a use of a check that does not say which class it names', function()
      local message = 'lua/myplug/init.lua:2: call `check` here with a class name, because the build cannot follow it elsewhere'
      build_fails("local types = require 'myplug.types'\nreturn { types.check }\n", message)
      build_fails(
        "local types = require 'myplug.types'\nlocal check = types.check; print(check)\n",
        message
      )
    end)

    it(
      'fails the build on a refine of an unknown class, naming the call',
      function()
        build_fails(
          "local types = require 'myplug.types'\n\ntypes.refine('myplug.Nope', function() return true end, 'x')\n",
          "lua/myplug/init.lua:3: unknown class or alias 'myplug.Nope'"
        )
      end
    )

    it('refines a class through the built module, with no check of its fields', function()
      local project = fixture {
        ['nvelope.json'] = vim.json.encode { name = 'myplug' },
        ['lua/myplug/types.build.lua'] = TYPES_BUILD,
        ['lua/myplug/init.lua'] = table.concat({
          "local types = require 'myplug.types'",
          '---@class myplug.Handle',
          '---@field _ptr ffi.cdata*',
          '---@class (exact) myplug.Opts',
          '---@field handle myplug.Handle',
          'local Handle = {}',
          "types.refine('myplug.Handle', function(v) return getmetatable(v) == Handle end, 'a handle')",
          'return function(opts)',
          "  return pcall(types.check, opts, 'myplug.Opts')",
          'end',
          '',
        }, '\n'),
      }
      install(project, {})
      local call =
        "local ok, err = require 'myplug' { handle = {} }\nio.stdout:write(tostring(err))"
      assert.contains(run_in(project, call), '.handle: expected a handle, got table')
    end)

    it('fails the build on a class it cannot check, naming the check and the annotation', function()
      build_fails(
        table.concat({
          "local types = require 'myplug.types'",
          '---@class myplug.Bad',
          '---@field inner myplug.Missing',
          "return types.check({}, 'myplug.Bad')",
          '',
        }, '\n'),
        "lua/myplug/init.lua:4: myplug/init.lua:3: field 'inner' of myplug.Bad: "
          .. "unknown type 'myplug.Missing'"
      )
    end)

    it(
      'fails the build on a class name that is not a literal',
      function()
        build_fails(
          "local types = require 'myplug.types'\nreturn function(name, v) return types.check(v, name) end\n",
          'lua/myplug/init.lua:2: the class name of a check must be a string literal'
        )
      end
    )

    it('fails install --frozen when an annotation changed after the build', function()
      local project = project_with_setup()
      h.git(project, { 'init', '-q' })
      h.git(project, { 'add', '-f', 'lua/myplug/types.lua' })
      local init = project .. '/lua/myplug/init.lua'
      write(init, (h.slurp(init):gsub('%-%-%-@field name string', '---@field name integer')))
      run_fail({ '-C', project, 'install', '--frozen' }, 'would write lua/myplug/types.lua')
    end)

    it('installs a build-time stub whose generate only a build implements', function()
      local project = project_with_setup()
      local call = "local ok, err = pcall(require('myplug.vendor.nvl.types').generate)\n"
        .. 'io.stdout:write(tostring(err))'
      assert.contains(
        run_in(project, call),
        'myplug.vendor.nvl.types.generate runs only inside nvl build'
      )
    end)

    it('writes the parts of the runtime that it holds with their comments', function()
      local project = project_with_setup()
      local runtime =
        assert(h.slurp('lua/nvelope/types/lib.lua'):match '(%-%-%- `T%?`: nil.-\nend\n)')
      local generated = h.slurp(project .. '/lua/myplug/types.lua'):gsub('\n  ', '\n')
      assert.ok(generated:find(runtime, 1, true) ~= nil)
    end)
  end)

  describe('in a build', function()
    it('checks values as development does, without the source', function()
      local project = project_with_setup()
      local dev_error = run_in(project, CALL_SETUP:format "{ name = 1, color = 'red' }")
      local out = project .. '-out/myplug.lua'
      local result = run_ok { '-C', project, 'bundle', '--out', out, 'myplug' }
      assert.equal(result.modules, 2)
      vim.fn.delete(project .. '/lua', 'rf')

      local myplug = load_bundle(out)()
      assert.equal(myplug.setup { name = 'a' }, 'a')
      --- @type boolean, unknown
      local ok, err = pcall(myplug.setup, { name = 1, color = 'red' })
      assert.ok(not ok)
      assert.equal(tostring(err):gsub('^[^:]*:%d+: ', ''), (dev_error:gsub('^[^:]*:%d+: ', '')))
    end)

    it('names the value as the third argument says, in development and in a bundle', function()
      local project = fixture {
        ['nvelope.json'] = vim.json.encode { name = 'myplug' },
        ['lua/myplug/types.build.lua'] = TYPES_BUILD,
        ['lua/myplug/init.lua'] = (SETUP:gsub(
          "types.check%(opts, 'myplug.Opts'%)",
          "types.check(opts, 'myplug.Opts', 'opts')"
        )),
      }
      install(project, {})
      local want = 'opts: .name: expected string, got 1'
      assert.contains(run_in(project, CALL_SETUP:format '{ name = 1 }'), want)
      local out = project .. '-out/myplug.lua'
      run_ok { '-C', project, 'bundle', '--out', out, 'myplug' }
      --- @type boolean, unknown
      local ok, err = pcall(load_bundle(out)().setup, { name = 1 })
      assert.ok(not ok)
      assert.contains(tostring(err), want)
    end)

    it('checks a list in development and in a bundle, which carries its class', function()
      local project = fixture {
        ['nvelope.json'] = vim.json.encode { name = 'myplug' },
        ['lua/myplug/types.build.lua'] = TYPES_BUILD,
        ['lua/myplug/init.lua'] = (SETUP:gsub(
          "types.check%(opts, 'myplug.Opts'%)",
          "types.check_list(opts, 'myplug.Opts')[1]"
        )),
      }
      install(project, {})
      local want = 'myplug.Opts[]: [2].name: expected string, got 1'
      assert.contains(run_in(project, CALL_SETUP:format "{ { name = 'a' }, { name = 1 } }"), want)
      local out = project .. '-out/myplug.lua'
      run_ok { '-C', project, 'bundle', '--out', out, 'myplug' }
      vim.fn.delete(project .. '/lua', 'rf')
      local myplug = load_bundle(out)()
      --- @type boolean, unknown
      local ok, err = pcall(function() return myplug.setup { { name = 'a' }, { name = 1 } } end)
      assert.ok(not ok)
      assert.contains(tostring(err), want)
      assert.equal(myplug.setup { { name = 'a' } }, 'a')
    end)

    it('decodes JSON in development and in a bundle, which carries its classes', function()
      local project = fixture {
        ['nvelope.json'] = vim.json.encode { name = 'myplug' },
        ['lua/myplug/types.build.lua'] = TYPES_BUILD,
        ['lua/myplug/init.lua'] = table.concat({
          "local types = require 'myplug.types'",
          '---@class myplug.Point',
          '---@field x number',
          'return {',
          "  one = function(text) return types.check_json(text, 'myplug.Point').x end,",
          "  all = function(text) return #types.check_json_list(text, 'myplug.Point') end,",
          '}',
          '',
        }, '\n'),
      }
      install(project, {})
      local script = [[
local myplug = require 'myplug'
io.stdout:write(myplug.one '{"x": 1}', ' ', myplug.all '[{"x": 1}, {"x": 2}]', ' ')
io.stdout:write(select(2, pcall(myplug.one, '{"x": "a"}')), ' ')
io.stdout:write(select(2, pcall(myplug.all, '[{"x": 1}, {"x": "b"}]')))
]]
      local want = '1 2 myplug.Point: .x: expected number, got "a" myplug.Point[]: [2].x: expected number, got "b"'
      local function located(out) return (out:gsub('[^ ]*:%d+: ', '')) end
      assert.equal(located(run_in(project, script)), want)
      local out = project .. '-out/myplug.lua'
      run_ok { '-C', project, 'bundle', '--out', out, 'myplug' }
      vim.fn.delete(project .. '/lua', 'rf')
      write(project .. '/lua/myplug.lua', h.slurp(out))
      assert.equal(located(run_in(project, script)), want)
    end)

    it('checks a call through pcall, which reports no location', function()
      local project = fixture {
        ['nvelope.json'] = vim.json.encode { name = 'myplug' },
        ['lua/myplug/types.build.lua'] = TYPES_BUILD,
        ['lua/myplug/init.lua'] = table.concat({
          "local types = require 'myplug.types'",
          '---@class myplug.Point',
          '---@field x number',
          "return function(value) return pcall(types.check, value, 'myplug.Point', 'point') end",
          '',
        }, '\n'),
      }
      install(project, {})
      local out = project .. '-out/myplug.lua'
      run_ok { '-C', project, 'bundle', '--out', out, 'myplug' }
      local check = load_bundle(out)() --[[@as unknown]]
      --- @cast check fun(value: unknown): boolean, string
      assert.equal(check { x = 1 }, true)
      local ok, err = check { x = 'a' }
      assert.equal(ok, false)
      assert.equal(err, 'point: .x: expected number, got "a"')
    end)

    it('carries a registry of the checked classes, and of no other class', function()
      local project = fixture {
        ['nvelope.json'] = vim.json.encode { name = 'myplug' },
        ['lua/myplug/types.build.lua'] = TYPES_BUILD,
        ['lua/myplug/init.lua'] = table.concat({
          "local types = require 'myplug.types'",
          '---@class myplug.Point',
          '---@field x number',
          '---@field mode myplug.Mode',
          "---@alias myplug.Mode 'n'|'v'",
          '---@class myplug.Unused',
          '---@field a string',
          "return types.check({ x = 1, mode = 'n' }, 'myplug.Point')",
          '',
        }, '\n'),
      }
      install(project, {})
      local out = project .. '-out/myplug.lua'
      run_ok { '-C', project, 'bundle', '--out', out, 'myplug' }
      local bundle = h.slurp(out)
      assert.contains(bundle, 'local entries = t.entries')
      assert.contains(
        bundle,
        "entries['myplug.Point'] = t.record('myplug.Point', { mode = t.ref 'myplug.Mode'"
      )
      assert.contains(bundle, "entries['myplug.Mode'] = t.union(t.literal 'n', t.literal 'v')")
      assert.ok(not bundle:find("entries['myplug.Unused']", 1, true))
    end)

    it('carries the parents of a checked class', function()
      local project = fixture {
        ['nvelope.json'] = vim.json.encode { name = 'myplug' },
        ['lua/myplug/types.build.lua'] = TYPES_BUILD,
        ['lua/myplug/base.lua'] = '---@class myplug.Base\n---@field id integer\nreturn {}\n',
        ['lua/myplug/init.lua'] = table.concat({
          "local types = require 'myplug.types'",
          '---@class myplug.Item : myplug.Base',
          '---@field name string',
          'return function(value) return types.check(value, "myplug.Item") end',
          '',
        }, '\n'),
      }
      install(project, {})
      local out = project .. '-out/myplug.lua'
      run_ok { '-C', project, 'bundle', '--out', out, 'myplug' }
      vim.fn.delete(project .. '/lua', 'rf')
      local check = load_bundle(out)() --[[@as unknown]]
      --- @cast check fun(value: table): table
      assert.equal(check({ id = 1, name = 'a' }).id, 1)
      local ok, err = pcall(check, { id = 'x', name = 'a' })
      assert.ok(not ok)
      assert.contains(tostring(err), 'myplug.Item: .id: expected integer, got "x"')
    end)
  end)

  it('checks values in a dependency that install vendored', function()
    local dep = remote()
    dep.commit({
      ['lua/dep/init.lua'] = table.concat({
        "local types = require 'dep.types'",
        '---@class dep.Point',
        '---@field x number',
        'return { point = function(p) return types.check(p, "dep.Point") end }',
        '',
      }, '\n'),
      ['lua/dep/types.build.lua'] = "return require('dep.vendor.nvl.types').generate()\n",
    }, 'v1.0.0')
    local project = fixture {
      ['nvelope.json'] = vim.json.encode { name = 'myplug' },
      ['lua/myplug/init.lua'] = 'return {}\n',
    }
    install(project, { dep.url .. '@v1.0.0', 'dep' })
    local out = run_in(
      project,
      table.concat({
        "local dep = require 'myplug.vendor.dep'",
        'dep.point { x = 1 }',
        "local ok, err = pcall(dep.point, { x = 'a' })",
        'io.stdout:write(tostring(err))',
      }, '\n')
    )
    assert.contains(out, 'dep.Point: .x: expected number, got "a"')
  end)

  it('refuses a module that requires the build-time types module', function()
    local project = fixture {
      ['nvelope.json'] = vim.json.encode { name = 'myplug' },
      ['lua/myplug/init.lua'] = "return require 'myplug.vendor.nvl.types'\n",
    }
    h.run_fail(
      { '-C', project, 'bundle', '--out', project .. '-out/myplug.lua' },
      'myplug.vendor.nvl.types exists only in a build script'
    )
  end)

  it('gives a type checker the checked class as the type of the result', function()
    local project = project_with_setup()
    write(
      project .. '/lua/myplug/use.lua',
      table.concat({
        "local types = require 'myplug.types'",
        '---@param raw unknown',
        'return function(raw)',
        "  local opts = types.check(raw, 'myplug.Opts')",
        '  local checked = opts.missing',
        'end',
        '',
      }, '\n')
    )
    local output = h.cli({ '-C', project, 'check' }).stdout or ''
    assert.contains(output, 'undefined-field: `myplug.Opts` has no field `missing`')
    assert.ok(not output:find('vendor/nvl/types.lua', 1, true), output)
  end)

  it('lets a type checker check a build script against the stub', function()
    local project = project_with_setup()
    write(
      project .. '/lua/myplug/other.build.lua',
      "return require('myplug.vendor.nvl.types').generat()\n"
    )
    local output = h.cli({ '-C', project, 'check' }).stdout or ''
    assert.contains(output, 'has no field `generat`')
  end)
end)
