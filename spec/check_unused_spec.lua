local Test = require 'nvelope.vendor.test'
local check = require 'nvelope.check'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

after_each(h.remove_created)

--- Checks that the functions nothing reads are those of `wanted`.
--- @param files table<string, string>
--- @param wanted string[] such as `M.old`
local function unused(files, wanted)
  local got = {}
  for _, finding in ipairs((check.check(h.fixture(files)))) do
    got[#got + 1] = finding.code == 'unused-function' and finding.message:match '`(.-)`'
      or ('%s:%d: %s: %s'):format(finding.path, finding.line, finding.code, finding.message)
  end
  table.sort(got)
  assert.deep_equal(got, wanted)
end

local ENTRY = [[
local util = require 'demo.util'
return { start = function() return util.used() end }
]]

describe('check: unused functions', function()
  it('reports a function of a module that nothing reads', function()
    unused({
      ['lua/demo/init.lua'] = ENTRY,
      ['lua/demo/util.lua'] = [[
local M = {}
function M.used() return 1 end
function M.old() return 2 end
M.older = function() return 3 end
return M
]],
    }, { 'M.old', 'M.older' })
  end)

  it('tells two functions with one name apart by the type they are read from', function()
    unused({
      ['lua/demo/init.lua'] = ENTRY,
      ['lua/demo/util.lua'] = [[
--- @class demo.Cat
local Cat = {}
Cat.__index = Cat
function Cat:speak() return 'meow' end

--- @class demo.Dog
local Dog = {}
Dog.__index = Dog
function Dog:speak() return 'woof' end

local M = {}
function M.used()
  local cat, dog = setmetatable({}, Cat), setmetatable({}, Dog)
  return cat:speak() .. type(dog)
end
return M
]],
    }, { 'Dog:speak' })
  end)

  it('reports a function that only an unused function reads', function()
    unused({
      ['lua/demo/init.lua'] = ENTRY,
      ['lua/demo/util.lua'] = [[
local M = {}
function M.used() return 1 end
function M.helper() return M.helper end
function M.old() return M.helper() end
return M
]],
    }, { 'M.helper', 'M.old' })
  end)

  it('keeps what the entry module gives its users, but not what is private', function()
    unused({
      ['lua/demo.lua'] = [[
--- @class demo.Doc
local Doc = {}
Doc.__index = Doc
function Doc:close() end
function Doc:_flush() end
--- @private
function Doc:reset() end

--- @class demo.Event
local Event = {}
Event.__index = Event
function Event:stop() end

local M = {}
--- @param on_event fun(event: demo.Event)
--- @return demo.Doc
function M.open(on_event)
  on_event(setmetatable({}, Event))
  return setmetatable({}, Doc)
end
function M._internal() end
return M
]],
    }, { 'Doc:_flush', 'Doc:reset', 'M._internal' })
  end)

  it('keeps a function that fills a field that the entry module declares', function()
    unused({
      ['lua/demo.lua'] = [[
--- @class demo.Hooks
--- @field on_name fun(name: string): integer
local hooks = {} --- @type demo.Hooks
function hooks.on_name(name) return #name end
return { hooks = hooks }
]],
    }, {})
  end)

  it('keeps a function that a computed key reads through its declared field', function()
    unused({
      ['lua/demo/init.lua'] = ENTRY,
      ['lua/demo/util.lua'] = [[
--- @class demo.Readers
--- @field a fun(n: integer): string
--- @field b fun(n: integer): string
local readers = {}
function readers.a(n) return tostring(n) end
function readers.b(n) return tostring(n + 1) end

--- @param kind 'a'|'b'
--- @return string
local function read(kind) return readers[kind](1) end

local M = {}
function M.used() return read 'a' end
function M.b() return 2 end
return M
]],
    }, { 'M.b' })
  end)

  it('keeps every function that a computed key or a loop can read', function()
    unused({
      ['lua/demo/init.lua'] = [[
local actions = require 'demo.actions'
local hooks = require 'demo.hooks'
--- @param name string
local function run(name) return actions[name] end
for _, hook in pairs(hooks) do
  hook()
end
return { run = run }
]],
      ['lua/demo/actions.lua'] = 'local M = {}\nfunction M.open() end\nreturn M\n',
      ['lua/demo/hooks.lua'] = 'local M = {}\nfunction M.save() end\nreturn M\n',
    }, {})
  end)

  it('leaves alone a table that is typed as a map', function()
    unused({
      ['lua/demo/init.lua'] = [[
local handlers = {} --- @type table<string, fun(): string>
function handlers.open() return 'open' end
--- @param name string
local function run(name)
  local handler = handlers[name]
  return handler and handler()
end
return { run = run }
]],
    }, {})
  end)

  it('keeps a name that is read from a value of an unknown type', function()
    unused({
      ['lua/demo/init.lua'] = [[
--- @diagnostic disable-next-line: explicit-any
--- @param value any
local function run(value) return value.open() end
return { run = run }
]],
      ['lua/demo/actions.lua'] = 'local M = {}\nfunction M.open() end\nfunction M.shut() end\nreturn M\n',
    }, { 'M.shut' })
  end)

  it('keeps a method that a read from its parent class can reach', function()
    unused({
      ['lua/demo/init.lua'] = ENTRY,
      ['lua/demo/util.lua'] = [[
--- @class demo.Animal
local Animal = {}
Animal.__index = Animal
function Animal:speak() return '' end

--- @class demo.Cow: demo.Animal
local Cow = {}
Cow.__index = Cow
function Cow:speak() return 'moo' end

--- @param animal demo.Animal
local function voice(animal) return animal:speak() end

local M = {}
function M.used() return voice(setmetatable({}, Cow)) end
return M
]],
    }, {})
  end)

  it('keeps what Neovim calls by name', function()
    unused({
      ['lua/demo/init.lua'] = [[
local M = {}
function M.start() vim.o.operatorfunc = "v:lua.require'demo.util'.operator" end
return M
]],
      ['lua/demo/util.lua'] = 'local M = {}\nfunction M.operator() end\nreturn M\n',
      ['lua/demo/health.lua'] = 'local M = {}\nfunction M.check() end\nreturn M\n',
    }, {})
  end)

  it('counts a read from a spec or a script', function()
    unused({
      ['lua/demo/util.lua'] = 'local M = {}\nfunction M.tested() end\nreturn M\n',
      ['spec/util_spec.lua'] = "require('demo.util').tested()\n",
    }, {})
  end)

  it('can be turned off where the function is', function()
    unused({
      ['lua/demo/util.lua'] = 'local M = {}\n--- @diagnostic disable-next-line: unused-function\n'
        .. 'function M.kept() end\nreturn M\n',
    }, {})
  end)

  it('reads the code in a string, and not a sentence', function()
    unused({
      ['lua/demo/init.lua'] = [[
local util = require 'demo.util'
return { start = function()
  vim.keymap.set('n', 'x', '<cmd>lua local u = require("demo.util") u.mapped()<cr>')
  vim.o.tabline = "%!v:lua.require'demo.util'.line()"
  error 'we require a sentence, not code'
end }
]],
      ['lua/demo/util.lua'] = [[
local M = {}
function M.mapped() return 1 end
function M.line() return 1 end
function M.sentence() return 2 end
return M
]],
    }, { 'M.sentence', "lua/demo/init.lua:1: unused-local: 'util' is never read" })
  end)
end)
