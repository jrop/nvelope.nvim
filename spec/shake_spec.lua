local Test = require 'nvelope.vendor.test'
local shake = require('nvelope.check.shake').shake
local describe, it = Test.describe, Test.it
local assert = Test.assert

local USES_NOTHING = "local util = require 'demo.util'\nreturn {}\n"

--- @param name string
--- @return string entry a module whose code calls one function of `demo.util`
local function calls(name)
  return ("local util = require 'demo.util'\nreturn { run = function() return util.%s() end }\n"):format(
    name
  )
end

--- @param util string the source of a module that the entry module reads
--- @param entry string
--- @param want string what is left of `util`
local function leaves(util, entry, want)
  local got = shake { ['lua/demo/init.lua'] = entry, ['lua/demo/util.lua'] = util }
  assert.equal(got['lua/demo/util.lua'], want)
  assert.ok(loadstring(want))
end

--- @param util string
local function keeps(util) leaves(util, USES_NOTHING, util) end

describe('shake', function()
  it('drops the functions that nothing calls, with their comments', function()
    leaves(
      [[
local M = {}

--- Used.
function M.used() return 1 end

--- Not used.
--- @return integer
function M.old() return 2 end

return M
]],
      calls 'used',
      [[
local M = {}

--- Used.
function M.used() return 1 end

return M
]]
    )
  end)

  it('follows what a used function uses, through locals and fields', function()
    leaves(
      [[
local M = {}
local limit, spare = 1, 2
local unused = 3
local function helper() return limit end
local function lonely() return unused end
function M.base() return helper() end
function M.top() return M.base() end
function M.old() return lonely() end
return M
]],
      calls 'top',
      [[
local M = {}
local limit, spare = 1, 2
local function helper() return limit end
function M.base() return helper() end
function M.top() return M.base() end
return M
]]
    )
  end)

  it('keeps what the entry module returns, which users can call, and drops the rest', function()
    local got = shake {
      ['lua/demo.lua'] = 'local M = {}\nlocal unused = {}\nfunction M.a() end\nreturn M\n',
    }
    assert.equal(got['lua/demo.lua'], 'local M = {}\nfunction M.a() end\nreturn M\n')
  end)

  it('drops a call when the function it calls only makes values', function()
    leaves(
      [[
local M = {}
local function leaf(name)
  local label = name
  return { name = label, test = function(value) return type(value) == name end }
end
local function named(name) return leaf(name) end
M.string = named 'string'
M.number = named 'number'
M['nil'] = leaf 'nil'
return M
]],
      "return { number = require('demo.util').number }\n",
      [[
local M = {}
local function leaf(name)
  local label = name
  return { name = label, test = function(value) return type(value) == name end }
end
local function named(name) return leaf(name) end
M.number = named 'number'
return M
]]
    )
  end)

  it('keeps a statement that does something besides defining a value', function()
    keeps 'local M = {}\nM.ns = vim.api.nvim_create_namespace "x"\nreturn M\n'
    keeps 'local M = {}\nlocal dep = require "dep"\nreturn M\n'
    keeps 'local count = 0\nlocal function log() count = count + 1 end\nlocal x = log()\n'
    keeps 'local M = {}\nM.sum = one + two\nreturn M\n'
    keeps 'local M = {}\nM.first = undefined_name\nreturn M\n'
    keeps 'local M = {}\nM.first = string.nope\nreturn M\n'
  end)

  it(
    'drops a definition that only reads what Lua or Neovim declares',
    function()
      leaves(
        'local M = {}\nM.a = string.format\nM.b = vim.api\nM.c = print\nreturn M\n',
        USES_NOTHING,
        'local M = {}\nreturn M\n'
      )
    end
  )

  it('keeps every field of a table that is used as a whole', function()
    keeps 'local M = {}\nfunction M.a() end\nfor _, f in pairs(M) do f() end\nreturn M\n'
    keeps 'local M = {}\nfunction M.a() end\nprint(M[x])\nreturn M\n'
    keeps 'local M = {}\nfunction M.a() end\nreturn setmetatable(M, {})\n'
    keeps 'local M = {}\nfunction M:a() return self.b end\nfunction M.b() end\nprint(M:a())\nreturn M\n'
    keeps 'local M = {}\nlocal alias = M\nalias.a = 1\nreturn M\n'
  end)

  it('keeps every field when a used function uses the whole table', function()
    --- @param src string
    local function keeps_all(src) leaves(src, calls 'new', src) end
    keeps_all [[
local Class = {}
Class.__index = Class
function Class.new() return setmetatable({}, Class) end
function Class:size() return 1 end
return Class
]]
    keeps_all 'local M = {}\nfunction M.new() return pairs(M) end\nfunction M.b() end\nreturn M\n'
    keeps_all 'local M = {}\nfunction M:new() return self.b() end\nfunction M.b() end\nreturn M\n'
  end)

  it(
    'keeps a variable that used code only assigns',
    function() keeps 'local M = {}\nlocal last\nprint(function() last = 1 end)\nreturn M\n' end
  )

  it(
    'keeps every assignment to a variable that is read',
    function()
      leaves(
        'local handler\nlocal other\nhandler = function() end\nother = function() end\nprint(handler)\n',
        USES_NOTHING,
        'local handler\nhandler = function() end\nprint(handler)\n'
      )
    end
  )

  it(
    'drops functions that only use each other',
    function()
      leaves(
        'local a, b\na = function() return b() end\nb = function() return a() end\nreturn 1\n',
        USES_NOTHING,
        'return 1\n'
      )
    end
  )

  it(
    'tells shadowed names apart',
    function()
      leaves(
        'local x = 1\nlocal y = x\nlocal x = 2\nreturn x\n',
        USES_NOTHING,
        'local x = 2\nreturn x\n'
      )
    end
  )
end)

describe('shake across modules', function()
  local UTIL = 'local M = {}\nfunction M.a() end\nfunction M.b() end\nreturn M\n'
  local ONLY_A = 'local M = {}\nfunction M.a() end\nreturn M\n'

  it('drops what no module reads', function()
    leaves(
      UTIL,
      "local util = require 'demo.util'\nreturn { run = function() util.a() end }\n",
      ONLY_A
    )
    leaves(UTIL, "return { run = function() require('demo.util').a() end }\n", ONLY_A)
  end)

  it('keeps the whole module when the types cannot follow it', function()
    leaves(UTIL, "local util = require 'demo.util'\nprint(util)\nreturn {}\n", UTIL)
    leaves(UTIL, "return { run = function(name) return require('demo.' .. name) end }\n", UTIL)
    leaves(
      UTIL,
      "local ok, util = pcall(require, 'demo.util')\nreturn { ok = ok, util = util }\n",
      UTIL
    )
  end)

  local CLASS = [[
--- @class demo.Dog
local Dog = {}
Dog.__index = Dog
--- @return demo.Dog
function Dog.new() return setmetatable({}, Dog) end
function Dog:speak() return self:sound() end
function Dog:sound() return 'woof' end
function Dog:_sleep() end
return Dog
]]

  it(
    'drops a method that no value of the class is asked for',
    function()
      leaves(
        CLASS,
        "local Dog = require 'demo.util'\nprint(Dog.new():speak())\nreturn {}\n",
        (CLASS:gsub('function Dog:_sleep%(%) end\n', ''))
      )
    end
  )

  it(
    'keeps every method when code reads any field of an unknown value',
    function()
      leaves(
        CLASS,
        "local Dog = require 'demo.util'\nprint(Dog.new():speak())\n"
          .. 'return { get = function(value, key) return value[key] end }\n',
        CLASS
      )
    end
  )

  it('takes only comments with a statement, not a string that looks like one', function()
    leaves(
      'local M = {}\nM.text = [[\n-- text]]\nlocal function gone() end\nreturn M\n',
      "return require('demo.util').text\n",
      'local M = {}\nM.text = [[\n-- text]]\nreturn M\n'
    )
    leaves(
      'local M = {}\n--[[ Not\nused. ]]\nlocal function gone() end\nreturn M\n',
      USES_NOTHING,
      'local M = {}\nreturn M\n'
    )
  end)

  it('keeps a read that fails when it runs', function()
    keeps 'local gone = vim.no_such.thing\nreturn {}\n'
    keeps 'local gone = vim.o.lines.thing\nreturn {}\n'
    keeps 'local gone = string.format.thing\nreturn {}\n'
  end)

  it(
    'drops a read that cannot fail',
    function()
      leaves(
        'local a, b, c = vim.api.nvim_echo, vim.g.name, string.format\nlocal d = vim.bo.filetype\nreturn {}\n',
        USES_NOTHING,
        'return {}\n'
      )
    end
  )
end)
