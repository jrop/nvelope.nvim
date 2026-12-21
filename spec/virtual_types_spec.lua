local Test = require 'nvelope.vendor.test'
local h = require 'spec.helpers'
local describe, it, pending, after_each = Test.describe, Test.it, Test.pending, Test.after_each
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

local SETUP = table.concat({
  "local types = require 'myplug.vendor.nvl.types'",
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
    ['lua/myplug/init.lua'] = SETUP,
  }
  install(project, {})
  return project
end

describe('the types virtual module', function()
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

    it('finds a class that was added after its first check', function()
      local project = project_with_setup()
      local added = project .. '/lua/myplug/later.lua'
      local out = run_in(
        project,
        table.concat({
          "local types = require 'myplug.vendor.nvl.types'",
          "types.check({ name = 'a' }, 'myplug.Opts')",
          ('local f = assert(io.open(%q, "wb"))'):format(added),
          "f:write('---@class myplug.Later\\n---@field at integer\\n')",
          'f:close()',
          "local ok, err = pcall(types.check, { at = 'x' }, 'myplug.Later')",
          'io.stdout:write(tostring(err))',
        }, '\n')
      )
      assert.contains(out, 'myplug.Later: .at: expected integer, got "x"')
    end)

    it('reads no annotations until the first check', function()
      local project = project_with_setup()
      write(project .. '/lua/myplug/broken.lua', '---@class myplug.Broken\n---@field a string|\n')
      assert.equal(run_in(project, "require 'myplug'; io.stdout:write('loaded')"), 'loaded')
      assert.equal(run_in(project, CALL_SETUP:format "{ name = 'a' }"), 'a')
    end)

    it('embeds the runtime without its doc comments, keeping its blank lines', function()
      local project = project_with_setup()
      local runtime = assert(io.open 'lua/nvelope/types/lib.lua'):read '*a'
      local code = vim.tbl_filter(
        function(line) return not line:find '^%s*%-%-%-' end,
        vim.split(runtime, '\n')
      )
      local generated = assert(io.open(project .. '/lua/myplug/vendor/nvl/types.lua')):read '*a'
      assert.ok(generated:find(table.concat(code, '\n'), 1, true))
    end)

    it('is written by install and restored when it is missing', function()
      local project = project_with_setup()
      local dev = project .. '/lua/myplug/vendor/nvl/types.lua'
      assert.ok(vim.uv.fs_stat(dev))
      assert(os.remove(dev))
      local proc = h.cli { '-C', project, 'install' }
      assert.equal(proc.code, 0, proc.stderr)
      assert.equal(proc.stdout, 'restored virtual module types\n')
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
      local ok, err = pcall(myplug.setup, { name = 1, color = 'red' })
      assert.ok(not ok)
      assert.equal(tostring(err):gsub('^[^:]*:%d+: ', ''), (dev_error:gsub('^[^:]*:%d+: ', '')))
    end)

    it('names the value as the third argument says, in development and in a bundle', function()
      local project = fixture {
        ['nvelope.json'] = vim.json.encode { name = 'myplug' },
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
      local ok, err = pcall(load_bundle(out)().setup, { name = 1 })
      assert.ok(not ok)
      assert.contains(tostring(err), want)
    end)

    it('checks a list in development and in a bundle, which carries its class', function()
      local project = fixture {
        ['nvelope.json'] = vim.json.encode { name = 'myplug' },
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
      local ok, err = pcall(function() return myplug.setup { { name = 'a' }, { name = 1 } } end)
      assert.ok(not ok)
      assert.contains(tostring(err), want)
      assert.equal(myplug.setup { { name = 'a' } }, 'a')
    end)

    it('decodes JSON in development and in a bundle, which carries its classes', function()
      local project = fixture {
        ['nvelope.json'] = vim.json.encode { name = 'myplug' },
        ['lua/myplug/init.lua'] = table.concat({
          "local types = require 'myplug.vendor.nvl.types'",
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
      local want =
        '1 2 myplug.Point: .x: expected number, got "a" myplug.Point[]: [2].x: expected number, got "b"'
      local function located(out) return (out:gsub('[^ ]*:%d+: ', '')) end
      assert.equal(located(run_in(project, script)), want)
      local out = project .. '-out/myplug.lua'
      run_ok { '-C', project, 'bundle', '--out', out, 'myplug' }
      vim.fn.delete(project .. '/lua', 'rf')
      write(project .. '/lua/myplug.lua', h.slurp(out))
      assert.equal(located(run_in(project, script)), want)
    end)

    it('adds no module to a bundle that does not check types', function()
      local project = fixture {
        ['nvelope.json'] = vim.json.encode { name = 'myplug' },
        ['lua/myplug/init.lua'] = '---@class myplug.Unused\n---@field a string\nreturn {}\n',
      }
      install(project, {})
      local out = project .. '-out/myplug.lua'
      local result = run_ok { '-C', project, 'bundle', '--out', out, 'myplug' }
      assert.equal(result.modules, 1)
    end)

    --- @param init string the project's lua/myplug/init.lua
    --- @param message string
    local function build_fails(init, message)
      local project = fixture {
        ['nvelope.json'] = vim.json.encode { name = 'myplug' },
        ['lua/myplug/init.lua'] = init,
      }
      install(project, {})
      run_fail(
        { '-C', project, 'bundle', '--out', project .. '-out/myplug.lua', 'myplug' },
        message
      )
    end

    it('checks a call through pcall, which reports no location', function()
      local project = fixture {
        ['nvelope.json'] = vim.json.encode { name = 'myplug' },
        ['lua/myplug/init.lua'] = table.concat({
          "local types = require 'myplug.vendor.nvl.types'",
          '---@class myplug.Point',
          '---@field x number',
          "return function(value) return pcall(types.check, value, 'myplug.Point', 'point') end",
          '',
        }, '\n'),
      }
      install(project, {})
      local out = project .. '-out/myplug.lua'
      run_ok { '-C', project, 'bundle', '--out', out, 'myplug' }
      local check = load_bundle(out)() --[[@as fun(value: any): boolean, string]]
      assert.equal(check { x = 1 }, true)
      local ok, err = check { x = 'a' }
      assert.equal(ok, false)
      assert.equal(err, 'point: .x: expected number, got "a"')

      build_fails(
        "local types = require 'myplug.vendor.nvl.types'\nreturn pcall(types.check, {}, 'myplug.Nope')\n",
        "nvl: lua/myplug/init.lua:2: unknown class or alias 'myplug.Nope'"
      )
    end)

    it(
      'fails on an unknown class, naming the file and line of the check',
      function()
        build_fails(
          "local types = require 'myplug.vendor.nvl.types'\n\nreturn types.check({}, 'myplug.Nope')\n",
          "nvl: lua/myplug/init.lua:3: unknown class or alias 'myplug.Nope'"
        )
      end
    )

    it(
      'fails on a class whose annotations cannot be checked, naming where they are',
      function()
        build_fails(
          table.concat({
            "local types = require 'myplug.vendor.nvl.types'",
            '---@class myplug.Bad',
            '---@field inner myplug.Missing',
            "return types.check({}, 'myplug.Bad')",
            '',
          }, '\n'),
          "nvl: lua/myplug/init.lua:4: myplug/init.lua:3: field 'inner' of myplug.Bad: "
            .. "unknown type 'myplug.Missing'"
        )
      end
    )

    it(
      'fails on a class name that is not a literal',
      function()
        build_fails(
          table.concat({
            "local types = require 'myplug.vendor.nvl.types'",
            '---@class myplug.Dynamic',
            '---@field n integer',
            'return function(name, value) return types.check(value, name) end',
            '',
          }, '\n'),
          'nvl: lua/myplug/init.lua:4: types.check takes a literal class name in a bundle'
        )
      end
    )

    it(
      'fails a bundle whose list check names an unknown class',
      function()
        build_fails(
          "local types = require 'myplug.vendor.nvl.types'\n\nreturn types.check_list({}, 'myplug.Nope')\n",
          "nvl: lua/myplug/init.lua:3: unknown class or alias 'myplug.Nope'"
        )
      end
    )

    it(
      'fails a bundle whose JSON decode names an unknown class',
      function()
        build_fails(
          "local types = require 'myplug.vendor.nvl.types'\n\nreturn types.check_json_list('[]', 'myplug.Nope')\n",
          "nvl: lua/myplug/init.lua:3: unknown class or alias 'myplug.Nope'"
        )
      end
    )

    it('carries a registry of the checked classes, and of no other class', function()
      local project = fixture {
        ['nvelope.json'] = vim.json.encode { name = 'myplug' },
        ['lua/myplug/init.lua'] = table.concat({
          "local types = require 'myplug.vendor.nvl.types'",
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
      assert.contains(
        bundle,
        "local registry = t.registry('myplug.vendor.nvl.types', function(ref)"
      )
      assert.contains(
        bundle,
        "['myplug.Point'] = t.class('myplug.Point', {\n      mode = ref 'myplug.Mode',\n      x = t.number(),\n    }),"
      )
      assert.contains(
        bundle,
        "['myplug.Mode'] = t.alias('myplug.Mode', t.union(t.literal 'n', t.literal 'v')),"
      )
      assert.ok(not bundle:find("['myplug.Unused']", 1, true))
      assert.ok(not bundle:find('scan_tree', 1, true))
    end)

    it(
      'fails on a function the module does not have',
      function()
        build_fails(
          "local types = require 'myplug.vendor.nvl.types'\nreturn types.validate({}, 'x')\n",
          "nvl: lua/myplug/init.lua:2: virtual module 'types' has no function validate"
        )
      end
    )

    it('does not check names in a branch that the build removes', function()
      local project = fixture {
        ['nvelope.json'] = vim.json.encode { name = 'myplug' },
        ['lua/myplug/init.lua'] = table.concat({
          "local types = require 'myplug.vendor.nvl.types'",
          'if false then',
          "  types.check({}, 'myplug.Nope')",
          'end',
          'return {}',
          '',
        }, '\n'),
      }
      install(project, {})
      run_ok { '-C', project, 'bundle', '--out', project .. '-out/myplug.lua', 'myplug' }
    end)
  end)

  for _, storage in ipairs { 'fs', 'bundle' } do
    it(('checks values in a dependency that installs with %s storage'):format(storage), function()
      local dep = remote()
      dep.commit({
        ['lua/dep/init.lua'] = table.concat({
          "local types = require 'dep.vendor.nvl.types'",
          '---@class dep.Point',
          '---@field x number',
          'return { point = function(p) return types.check(p, "dep.Point") end }',
          '',
        }, '\n'),
      }, 'v1.0.0')
      local project = fixture {
        ['nvelope.json'] = vim.json.encode { name = 'myplug', storage = storage },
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
  end

  -- test.nvim marks a case pending when it is declared, not while it runs, so
  -- whether the checker is installed is decided as the file is collected.
  --- @param name string
  --- @param fn fun()
  local function it_checks(name, fn)
    if vim.fn.executable 'emmylua_check' == 0 then
      return pending(name .. ' (emmylua_check is not installed)')
    end
    it(name, fn)
  end

  it_checks('gives the editor the checked class as the type of the result', function()
    local project = project_with_setup()
    write(
      project .. '/lua/myplug/use.lua',
      table.concat({
        "local types = require 'myplug.vendor.nvl.types'",
        '---@param raw unknown',
        'return function(raw)',
        "  local opts = types.check(raw, 'myplug.Opts')",
        '  local checked = opts.missing',
        'end',
        '',
      }, '\n')
    )
    write(project .. '/.emmyrc.json', '{ "runtime": { "version": "LuaJIT" } }\n')
    local proc = vim.system({ 'emmylua_check', '.' }, { cwd = project, text = true }):wait()
    local output = (proc.stdout or '') .. (proc.stderr or '')
    assert.contains(output, 'Undefined field `missing`')
    assert.ok(not output:find('vendor/nvl/types.lua', 1, true), output)
  end)
end)
