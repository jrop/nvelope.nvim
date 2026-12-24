local Test = require 'nvelope.vendor.test'
local check = require 'nvelope.check'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

after_each(h.remove_created)

local TYPES = [[
--- @class demo.Circle
--- @field kind 'circle'
--- @field radius number

--- @class demo.Square
--- @field kind 'square'
--- @field side number
--- @field label? string

--- @alias demo.Shape demo.Circle|demo.Square

--- @class demo.Node
--- @field name string
--- @field next? demo.Node
return {}
]]

--- Checks `source`, whose lines name in `-- expect: <code>` what they must report.
--- @param source string
--- @param others? table<string, string>
local function expects(source, others)
  local files = { ['lua/demo/types.lua'] = TYPES, ['lua/demo/init.lua'] = source }
  h.expect_findings(vim.tbl_extend('force', files, others or {}), 'lua/demo/init.lua')
end

describe('check: library values', function()
  it('takes decoded JSON for unknown until it is tested', function() expects [==[
local value = vim.json.decode '{}'
print(value.name) -- expect: need-check-unknown
if type(value) == 'string' then print(value:upper()) end
return vim.json.encode { 1 }
]==] end)

  it('knows the functions that Neovim defines inside a block', function() expects [==[
vim.paste({ 'text' }, -1)
vim.notify_once({}) -- expect: param-type-mismatch
local ring = vim.ringbuf(3)
ring:push(1)
vim.no_such_thing() -- expect: undefined-field
]==] end)

  it('knows the functions of vim.fn, and those that the project declares', function() expects [==[
--- @class vim.fn
--- @field Declared fun(name: string): integer
--- @field ['my#auto#load'] fun(): string

print(vim.fn.expand '%', vim.fn.nvim_get_current_buf() + 1)
print(vim.fn.Declared 'a' + 1, vim.fn['my#auto#load']():upper())
print(vim.fn.Declared(1)) -- expect: param-type-mismatch
print(vim.fn.NotDeclared()) -- expect: undefined-field
print(vim.fn.expnad '%') -- expect: undefined-field
]==] end)

  it('knows the variables whose type Neovim says, and takes any other', function() expects [==[
--- @type integer
vim.g.my_count = 1
vim.b[0].my_name = 'a'
print(vim.g.my_count, vim.b.my_name, vim.w['a#b'], vim.t[1].x)
local settings = vim.g or {}
print(settings.my_font)
]==] end)

  it('takes any name as a command of vim.cmd', function() expects [==[
vim.cmd 'edit a.lua'
vim.cmd.MyCommand 'a.lua'
vim.cmd.edit { 'a.lua', bang = true }
vim.cmd { cmd = 'edit', args = { 'a.lua' }, bang = true }
vim.cmd(1) -- expect: param-type-mismatch
]==] end)

  it('knows the modules that have no source', function() expects [==[
local ffi = require 'ffi' -- expect: implicit-any
print(ffi.C, require('luv').hrtime() + 1, require('bit').band(1, 2) + 1, require('string').rep('a', 2))
print(require('string').nope) -- expect: undefined-field
print(require 'ffi2') -- expect: unresolved-require
]==] end)

  it('reads a global from the definition that has an annotation', function() expects [==[
print(vim.empty_dict().name)
local size = vim.empty_dict() + 1 -- expect: operand-type-mismatch
print(size)
]==] end)

  it('knows the functions of Lua under another name', function() expects [==[
local type, assert, pairs, kind_of = type, assert, pairs, type
--- @param x string|integer
--- @param y? string
--- @param z table<string, integer>
return function(x, y, z)
  if type(x) == 'string' then return x:upper() end
  local kind = kind_of(x)
  if kind == 'string' then return x:upper() end
  assert(y)
  for name in pairs(z) do print(z[name] + 1) end
  return y:upper()
end
]==] end)

  it('takes a function of the project for itself, whatever its name', function() expects [==[
--- @param x string|integer
--- @return string
local function type(x) return tostring(x) end
--- @param x string|integer
return function(x)
  if type(x) == 'string' then return x:upper() end -- expect: need-check-nil
end
]==] end)

  it('knows each item of a long list', function() expects [==[
local list = { 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20 }
print(list[20] + 1)
print(list[21]) -- expect: undefined-field
return list
]==] end)

  it('keeps every type that a variable can hold', function() expects [==[
local M = {}
local x = 'a'
function M.get() return x.nope end -- expect: undefined-field
function M.f1() x = { n1 = 1 } end
function M.f2() x = { n2 = 1 } end
function M.f3() x = { n3 = 1 } end
function M.f4() x = { n4 = 1 } end
function M.f5() x = { n5 = 1 } end
function M.f6() x = { n6 = 1 } end
function M.f7() x = { n7 = 1 } end
function M.f8() x = { n8 = 1 } end
function M.f9() x = { n9 = 1 } end
function M.f10() x = { n10 = 1 } end
function M.f11() x = { n11 = 1 } end
function M.f12() x = { n12 = 1 } end
function M.f13() x = { n13 = 1 } end
function M.f14() x = { n14 = 1 } end
function M.f15() x = { n15 = 1 } end
function M.f16() x = { n16 = 1 } end
function M.f17() x = { n17 = 1 } end
function M.f18() x = { n18 = 1 } end
function M.f19() x = { n19 = 1 } end
function M.f20() x = { n20 = 1 } end
function M.f21() x = { n21 = 1 } end
function M.f22() x = { n22 = 1 } end
function M.f23() x = { n23 = 1 } end
function M.f24() x = { n24 = 1 } end
function M.f25() x = { n25 = 1 } end
function M.f26() x = { n26 = 1 } end
function M.f27() x = { n27 = 1 } end
function M.f28() x = { n28 = 1 } end
function M.f29() x = { n29 = 1 } end
function M.f30() x = { n30 = 1 } end
return M
]==] end)

  it('takes only what Neovim ships for a part of vim', function()
    local project = h.fixture {
      ['vim/demo/lua/demo/init.lua'] = 'function vim.no_such_thing() end\n',
      ['vim/demo/lua/demo/use.lua'] = 'vim.no_such_thing()\n',
    }
    local findings = check.check(project .. '/vim/demo')
    assert.equal(#findings, 1)
    assert.equal(assert(findings[1]).code, 'undefined-field')
  end)

  it('tells a field from a variable, whatever its name', function() expects [==[
--- @class demo.Many
--- @field b1? string
--- @field b2? string
--- @field b3? string
--- @field b4? string
--- @field b5? string
--- @field b6? string
--- @field b7? string
--- @field b8? string
--- @field b9? string
--- @field b10? string
--- @field b11? string
--- @field b12? string
--- @field b13? string
--- @field b14? string
--- @field b15? string
--- @field b16? string
--- @field b17? string
--- @field b18? string
--- @field b19? string
--- @field b20? string
--- @field b21? string
--- @field b22? string
--- @field b23? string
--- @field b24? string
--- @field b25? string
--- @field b26? string
--- @field b27? string
--- @field b28? string
--- @field b29? string
--- @field b30? string
--- @field b31? string
--- @field b32? string
--- @field b33? string
--- @field b34? string
--- @field b35? string
--- @field b36? string
--- @field b37? string
--- @field b38? string
--- @field b39? string
--- @field b40? string
--- @param o demo.Many
--- @param n integer
return function(o, n)
  local k = n
  if not o.b1 or not o.b2 or not o.b3 or not o.b4 or not o.b5 or not o.b6 or not o.b7 or not o.b8 or not o.b9 or not o.b10 or not o.b11 or not o.b12 or not o.b13 or not o.b14 or not o.b15 or not o.b16 or not o.b17 or not o.b18 or not o.b19 or not o.b20 or not o.b21 or not o.b22 or not o.b23 or not o.b24 or not o.b25 or not o.b26 or not o.b27 or not o.b28 or not o.b29 or not o.b30 or not o.b31 or not o.b32 or not o.b33 or not o.b34 or not o.b35 or not o.b36 or not o.b37 or not o.b38 or not o.b39 or not o.b40 then return end
  n, k = n + 1, k + 1
  print(#o.b1)
  print(#o.b2)
  print(#o.b3)
  print(#o.b4)
  print(#o.b5)
  print(#o.b6)
  print(#o.b7)
  print(#o.b8)
  print(#o.b9)
  print(#o.b10)
  print(#o.b11)
  print(#o.b12)
  print(#o.b13)
  print(#o.b14)
  print(#o.b15)
  print(#o.b16)
  print(#o.b17)
  print(#o.b18)
  print(#o.b19)
  print(#o.b20)
  print(#o.b21)
  print(#o.b22)
  print(#o.b23)
  print(#o.b24)
  print(#o.b25)
  print(#o.b26)
  print(#o.b27)
  print(#o.b28)
  print(#o.b29)
  print(#o.b30)
  print(#o.b31)
  print(#o.b32)
  print(#o.b33)
  print(#o.b34)
  print(#o.b35)
  print(#o.b36)
  print(#o.b37)
  print(#o.b38)
  print(#o.b39)
  print(#o.b40)
end
]==] end)

  it('keeps what a test of a key says, whatever the key', function() expects [==[
--- @param o table<string, string>
--- @param list string[]
return function(o, list)
  if o['foo-bar'] and o[''] then print(#o['foo-bar'], #o['']) end
  if o['1'] then print(#o['1']) end
  if o['a.b'] and o.a then print(#o['a.b'], #o.a) end
  if list[1] and o['1'] then
    o['1'] = nil
    print(#list[1])
  end
  return o
end
]==] end)

  it('forgets an item at any index when the list gets shorter', function() expects [==[
--- @param a string[]
--- @param b integer[]
--- @param rows { name?: string }[]
return function(a, b, rows)
  if not b[1] or not a[b[1]] then return end
  print(#a[b[1]])
  table.remove(a)
  print(#a[b[1]]) -- expect: need-check-nil
  local has = a[1] ~= nil
  table.remove(a)
  if has then print(#a[1]) end -- expect: need-check-nil
  if rows[1] and rows[1].name then
    table.remove(rows, 1)
    if rows[1] then print(#rows[1].name) end -- expect: need-check-nil
  end
  return a
end
]==] end)

  it('knows what vim.spairs walks over', function() expects [==[
--- @param sizes table<string, integer>
return function(sizes)
  for name, size in vim.spairs(sizes) do
    print(name:upper(), size + 1)
    print(name + 1) -- expect: operand-type-mismatch
  end
end
]==] end)

  it('reads the text after a return type as its description', function() expects [==[
--- @return fun(): string? : Iterator over the names
local function names() return function() return 'a' end end
for name in names() do print(name:upper(), name + 1) end -- expect: operand-type-mismatch
for part in vim.gsplit('a b', ' ') do print(part:upper()) end

--- @param size fun(): width: integer, height: integer?
return function(size)
  local width, height = size()
  return width + height -- expect: need-check-nil
end
]==] end)

  it('checks the arguments of a constant format', function() expects [==[
--- @param name string
--- @param count integer?
--- @param ... any -- expect: explicit-any
return function(name, count, ...)
  print(('%s has %5.2f%%'):format(name, 1), string.format('%q %c', name, 65))
  print(('%s'):format(nil), ('%-5s %p'):format({}, {}), ('%d %d'):format(...))
  print(('%d'):format(name)) -- expect: param-type-mismatch
  print(('%d'):format(count)) -- expect: param-type-mismatch
  print(string.format('%q', count)) -- expect: param-type-mismatch
  print(('%s %s'):format(name)) -- expect: missing-parameter
  print(('%s'):format(name, name)) -- expect: redundant-parameter
  print(('%y'):format(name)) -- expect: invalid-format
  print(name:format(1, 2))
end
]==] end)
end)

describe('check: what a call puts in its arguments', function()
  it('reports a list that a function may put another type in', function() expects [==[
--- @param list (string|integer)[]
local function add(list) list[#list + 1] = 1 end
--- @param list (string|integer)[]
local function insert(list) table.insert(list, 1) end
--- @param list (string|integer)[]
local function pass_on(list) add(list) end
--- @param list (string|integer)[]
local function show(list) print(list[1]) end
--- @param list (string|integer)[]
local function add_text(list) list[#list + 1] = 'a' end
--- @param names string[]
return function(names)
  show(names)
  add_text(names)
  add(names) -- expect: param-type-mismatch
  insert(names) -- expect: param-type-mismatch
  pass_on(names) -- expect: param-type-mismatch
end
]==] end)

  it('takes a function without a known body to put in what its type allows', function() expects [==[
--- @param names string[]
--- @param ages table<string, integer>
--- @param user { name: string }
--- @param visit fun(list: (string|integer)[])
--- @param visit_map fun(map: table<string, string|integer>)
--- @param visit_user fun(user: { name: string|integer })
return function(names, ages, user, visit, visit_map, visit_user)
  visit(names) -- expect: param-type-mismatch
  visit_map(ages) -- expect: param-type-mismatch
  visit_user(user) -- expect: param-type-mismatch
end
]==] end)

  it(
    'accepts a table for a function without a known body when the types agree',
    function() expects [==[
--- @param names string[]
--- @param node demo.Node
--- @param same fun(list: string[], node: demo.Node)
--- @param either fun(list: string[]|(string|integer)[])
--- @param anything fun(list: any[]) -- expect: explicit-any
--- @param generic fun<T>(list: T[]): T
return function(names, node, same, either, anything, generic)
  same(names, node)
  either(names)
  anything(names)
  return generic(names)
end
]==] end
  )

  it('counts what a callback may put in a parameter of its caller', function() expects [==[
--- @param list (string|integer)[]
--- @param visit fun(list: (string|integer)[])
local function pass_on(list, visit) visit(list) end
--- @param names string[]
return function(names)
  pass_on(names, function(list) print(#list) end) -- expect: param-type-mismatch
end
]==] end)

  it('checks what the library puts in a list', function() expects [==[
--- @param names string[]
--- @param maybe string?
return function(names, maybe)
  table.insert(names, 'a')
  table.insert(names, 1) -- expect: param-type-mismatch
  table.insert(names, 1, 'a')
  table.insert(names, 1, 2) -- expect: param-type-mismatch
  vim.list_extend(names, { 'a' })
  vim.list_extend(names, { 1 }) -- expect: param-type-mismatch
  local mixed = { 'a' }
  table.insert(mixed, 1)
  table.insert(mixed, maybe)
  return mixed
end
]==] end)

  it('widens a list without a declared type', function() expects [==[
--- @param list (string|integer)[]
local function add(list) list[#list + 1] = 1 end
local names = { 'a' }
add(names)
local first = names[1] --- @type string -- expect: assign-type-mismatch
return first
]==] end)

  it('reports a map and a field that a function may put another type in', function() expects [==[
--- @param map table<string, string|integer>
--- @param key string
local function set(map, key) map[key] = 1 end
--- @param opts { name: string|integer }
local function rename(opts) opts.name = 1 end
--- @param map table<string, string>
--- @param opts { name: string }
return function(map, opts)
  set(map, 'a') -- expect: param-type-mismatch
  rename(opts) -- expect: param-type-mismatch
end
]==] end)
end)

describe('check: Readonly', function()
  it('reads like the type inside it, and reports writes', function() expects [==[
--- @param names Readonly<string[]>
--- @param node Readonly<demo.Node>?
return function(names, node)
  for _, name in ipairs(names) do print(name:upper()) end
  if node then
    print(node.name:upper(), #names)
    node.name = 'b' -- expect: readonly
  end
  names[1] = 'a' -- expect: readonly
  names[#names + 1] = 'a' -- expect: readonly
  table.insert(names, 'a') -- expect: param-type-mismatch
  table.remove(names) -- expect: param-type-mismatch
  table.sort(names) -- expect: param-type-mismatch
end
]==] end)

  it('takes a table with a narrower type, also from a callback', function() expects [==[
--- @param names string[]
--- @param show fun(list: Readonly<(string|integer)[]>)
--- @param change fun(list: string[])
--- @param fixed Readonly<string[]>
return function(names, show, change, fixed)
  show(names)
  show(fixed)
  change(names)
  change(fixed) -- expect: param-type-mismatch
end
]==] end)

  it('goes only to functions that leave the table alone', function() expects [==[
--- @param list string[]
local function show(list) print(list[1], table.concat(list), vim.inspect(list)) end
--- @param list string[]
local function pop(list) table.remove(list) end
--- @param list string[]
local function clear(list) list[#list] = nil end
--- @param list string[]
local function pass_on(list) clear(list) end
--- @param list string[]
--- @param visit fun(list: string[])
local function give_away(list, visit) visit(list) end
--- @param list any[] -- expect: explicit-any
--- @param value any -- expect: explicit-any
local function add(list, value) list[#list + 1] = value end
--- @param names Readonly<string[]>
--- @param visit fun(list: string[])
return function(names, visit)
  show(names)
  pop(names) -- expect: param-type-mismatch
  pass_on(names) -- expect: param-type-mismatch
  give_away(names, visit) -- expect: param-type-mismatch
  add(names, 'a') -- expect: param-type-mismatch
end
]==] end)

  it('counts what a method or a later callback writes', function() expects [==[
--- @class demo.Stack
--- @field items string[]
local Stack = {}
Stack.__index = Stack
--- @param item string
function Stack:replace(item) self.items = { item } end
--- @return integer
function Stack:size() return #self.items end
--- @param list string[]
local function later(list)
  vim.schedule(function() list[#list + 1] = 'a' end)
end
--- @param stack Readonly<demo.Stack>
--- @param names Readonly<string[]>
return function(stack, names)
  print(stack:size(), vim.iter(names):totable())
  stack:replace 'a' -- expect: param-type-mismatch
  later(names) -- expect: param-type-mismatch
end
]==] end)

  it('does not go to a function that keeps the table under a writable type', function() expects [==[
local kept = {} --- @type { list?: string[] }
--- @param list string[]
local function store(list) kept.list = list end
--- @param list string[]
local function rename(list)
  local other = list or {}
  other[1] = 'a'
end
--- @param list string[]
local function same(list) return list end
--- @param list string[]
local function wrap(list) return { items = list } end
--- @param list Readonly<string[]>
local function same_readonly(list) return list end
--- @param list string[]
local function first(list) return list[1] end
--- @param names Readonly<string[]>
return function(names)
  store(names) -- expect: param-type-mismatch
  rename(names) -- expect: param-type-mismatch
  same(names) -- expect: param-type-mismatch
  wrap(names) -- expect: param-type-mismatch
  print(same_readonly(names), first(names))
end
]==] end)

  it('covers the tables inside', function() expects [==[
--- @class demo.Tree
--- @field name string
--- @field kids demo.Tree[]
--- @param rows Readonly<string[][]>
--- @param by_name Readonly<table<string, string[]>>
--- @param tree Readonly<demo.Tree>
--- @return string[]?
return function(rows, by_name, tree)
  for _, row in ipairs(rows) do
    row[1] = 'a' -- expect: readonly
  end
  for _, row in pairs(by_name) do
    table.insert(row, 'a') -- expect: param-type-mismatch
  end
  local kid = tree.kids[1]
  if kid then
    print(kid.name, #kid.kids)
    kid.name = 'b' -- expect: readonly
    kid.kids[1] = nil -- expect: readonly
  end
  tree.kids[2] = tree -- expect: readonly
  return rows[1] -- expect: return-type-mismatch
end
]==] end)

  it('takes a table with a narrower type inside', function() expects [==[
--- @param rows string[][]
--- @param marked Readonly<string[]>[]
--- @param show fun(rows: Readonly<(string|integer)[][]>)
--- @param change fun(rows: (string|integer)[][])
return function(rows, marked, show, change)
  show(rows)
  show(marked)
  change(rows) -- expect: param-type-mismatch
end
]==] end)

  it('goes only to functions that leave the tables inside alone', function() expects [==[
local last = {} --- @type string[]
local cache = {}
--- @param rows string[][]
local function show(rows)
  for _, row in ipairs(rows) do print(row[1]) end
end
--- @param rows string[][]
local function direct(rows)
  if rows[1] then rows[1][1] = 'a' end
end
--- @param rows string[][]
local function by_loop(rows)
  for _, row in ipairs(rows) do table.sort(row) end
end
--- @param row string[]
local function clear(row) row[#row] = nil end
--- @param rows string[][]
local function by_helper(rows) vim.iter(rows):each(function(row) print(row) end); clear(rows[1] or {}) end
--- @param rows string[][]
local function store(rows) last = rows[1] or {} end
--- @param rows string[][]
local function store_in_field(rows) cache.rows = rows end
--- @param rows string[][]
local function first(rows) return rows[1] end
--- @param rows string[][]
--- @return integer
local function count(rows) return #rows + (rows[2] and count(rows) or 0) end
--- @param rows Readonly<string[][]>
return function(rows)
  show(rows)
  direct(rows) -- expect: param-type-mismatch
  by_loop(rows) -- expect: param-type-mismatch
  by_helper(rows) -- expect: param-type-mismatch
  store(rows) -- expect: param-type-mismatch
  store_in_field(rows) -- expect: param-type-mismatch
  first(rows) -- expect: param-type-mismatch
  store_in_field({ { 'a' } })
  if cache.rows and cache.rows[1] then cache.rows[1][1] = 'a' end
  return last, count(rows)
end
]==] end)

  it('stays read-only under another name', function() expects [==[
local M = {}
--- @param names Readonly<string[]>
--- @return string[]
function M.same(names)
  local list = names
  list[1] = 'a' -- expect: readonly
  local open = names --- @type string[] -- expect: assign-type-mismatch
  open[1] = 'a'
  return names -- expect: return-type-mismatch
end
--- @param names string[]
function M.closed(names)
  local list = names --- @type Readonly<string[]>
  list[1] = 'a' -- expect: readonly
  list = names
  list[1] = 'a' -- expect: readonly
  names[1] = 'a'
end
return M
]==] end)

  it('ends at a copy, and works with type parameters', function() expects [==[
local M = {}
--- @generic T
--- @param list Readonly<T[]>
--- @return Readonly<T>?
function M.last(list) return list[#list] end
--- @generic T
--- @param value Readonly<T>
--- @param visit fun(value: Readonly<T>)
function M.with(value, visit) visit(value) end
--- @param names Readonly<string[]>
--- @return integer
function M.use(names)
  local copy = vim.deepcopy(names)
  copy[1] = 'a'
  M.with(names, function(list)
    list[1] = 'a' -- expect: readonly
  end)
  return M.last(names) -- expect: return-type-mismatch
end
return M
]==] end)
end)

describe('check: casts', function()
  it(
    'allows a cast that says more, and reports one that says something else',
    function() expects [==[
--- @param value string|integer
--- @param name string?
--- @param given any -- expect: explicit-any
return function(value, name, given)
  local text = value --[[@as string]]
  local other = value --[[@as string|boolean]] -- expect: cast-type-mismatch
  local sure = name --[[@as string]]
  local items = {} --[[@as string[] ]]
  local anything = value --[[@as any]] -- expect: explicit-any
  return text, other, sure, items, anything, given --[[@as integer]]
end
]==] end
  )

  it('reports a cast that changes nothing', function() expects [==[
--- @param name string
return function(name)
  return name --[[@as string]] -- expect: redundant-cast
end
]==] end)
end)

describe('check: nil', function()
  it('wants a test before a value that may be nil is used', function() expects [==[
--- @param node demo.Node?
return function(node)
  print(node.name) -- expect: need-check-nil
end
]==] end)

  it('knows more after a guard, an early return, an assert and an `and`', function() expects [==[
local M = {}
--- @param node demo.Node?
function M.guard(node) if node then print(node.name) end end
--- @param node demo.Node?
function M.early(node)
  if not node then return end
  print(node.name)
end
--- @param node demo.Node?
function M.assert(node) assert(node) print(node.name) end
--- @param node demo.Node?
function M.both(node) return node and node.next and node.next.name end
--- @param node demo.Node?
function M.loop(node) while node do print(node.name) node = node.next end end
--- @param node demo.Node?
function M.error(node) if node == nil then error 'none' end return node.name end
return M
]==] end)

  it(
    'treats list items and table values as missing until the code tests them',
    function() expects [==[
--- @param list string[]
--- @param map table<string, demo.Node>
return function(list, map)
  print(list[1]:upper()) -- expect: need-check-nil
  print(map.a.name) -- expect: need-check-nil
  if map.b then print(map.b.name) end
  if #list > 0 then print(list[1]:upper(), list[#list]:upper()) end
  for i = 1, #list do print(list[i]:upper()) end
  for i = 1, #list do
    print(list[i + 1]:upper()) -- expect: need-check-nil
  end
  for _, item in ipairs(list) do print(item:upper()) end
end
]==] end
  )

  it('follows an index that code computes', function() expects [==[
local M = {}
--- @param list string[]
--- @param i integer
function M.after(list, i)
  if not list[i + 1] then return end
  print(list[i + 1]:upper())
  i = i + 1
  print(list[i + 1]:upper()) -- expect: need-check-nil
end
--- @param list string[]
function M.last(list)
  if #list == 0 then return end
  local n = #list
  print(list[n]:upper())
  table.remove(list)
  print(list[n]:upper()) -- expect: need-check-nil
end
--- @param list string[]
function M.pushed(list)
  local n = #list
  list[#list + 1] = 'x'
  print(list[#list]:upper())
  print(list[n]:upper()) -- expect: need-check-nil
end
--- @param list string[]
--- @param i integer
--- @param j integer
function M.other(list, i, j)
  if not list[i + 1] then return end
  list[j] = nil -- expect: assign-type-mismatch
  print(list[i + 1]:upper()) -- expect: need-check-nil
end
return M
]==] end)

  it('keeps a row while code fills its cells', function() expects [==[
local rows = {} --- @type table<integer, table<integer, integer>>
for i = 1, 3 do
  rows[i] = {}
  for j = 1, 3 do
    rows[i][j] = i + j
  end
  print(#rows[i])
end
return rows
]==] end)

  it('reads a field of `value or {}` as one that may be missing', function() expects [==[
--- @param node demo.Node?
return function(node)
  local name = (node or {}).name
  print(name:upper()) -- expect: need-check-nil
  if name then print(name:upper()) end
end
]==] end)

  it('takes a map from a fixed set of names to have them all', function() expects [==[
--- @type table<'a'|'b', string>
local names = { a = 'x', b = 'y' }
print(names.a:upper())
return names
]==] end)

  it('lets a callback see the variable that its own call gives a value', function() expects [==[
local id
id = vim.api.nvim_create_autocmd('User', {
  callback = function() vim.api.nvim_del_autocmd(id --[[@as integer]]) end,
})
return id
]==] end)

  it('forgets what it knew when the value may have changed', function() expects [==[
local M = {}
--- @param node demo.Node
local function clear(node) node.next = nil end
--- @param node demo.Node
local function rename(node) node.name = 'x' end
--- @param node demo.Node
function M.call(node)
  if not node.next then return end
  rename(node)
  print(node.next.name)
  clear(node)
  print(node.next.name) -- expect: need-check-nil
end
--- @param a demo.Node
--- @param b demo.Node
function M.alias(a, b)
  if not a.next then return end
  b.next = nil
  print(a.next.name) -- expect: need-check-nil
end
--- @param node demo.Node
--- @param callback fun()
function M.unknown(node, callback)
  if not node.next then return end
  callback()
  print(node.next.name) -- expect: need-check-nil
end
--- @param node demo.Node?
function M.closure(node)
  if not node then return end
  local function late() return node.name end -- expect: need-check-nil
  node = nil
  return late
end
--- @param list string[]
function M.remove(list)
  for i = 1, #list do
    table.remove(list)
    print(list[i]:upper()) -- expect: need-check-nil
  end
end
return M
]==] end)

  it('keeps what it knew after an overload whose body changes nothing', function() expects [==[
--- @param ... any -- expect: explicit-any
--- @return integer
--- @overload fun(low: integer, high: integer): integer
local function count(...) return select('#', ...) end

--- @param node demo.Node
return function(node)
  if not node.next then return end
  print(count(1, 2), node.next.name)
  count('low', 2) -- expect: param-type-mismatch
end
]==] end)

  it('checks the fallback for a function that an older Neovim lacks', function() expects [==[
--- @param bytes string
local function send(bytes) return bytes end
local M = {}
function M.guard()
  if vim.api.nvim_buf_set_lines then return end
  send(1) -- expect: param-type-mismatch
end
function M.compared()
  if vim.api.nvim_buf_set_lines ~= nil then return end
  send(2) -- expect: param-type-mismatch
end
function M.negated()
  if not vim.api.nvim_buf_set_lines then send(3) end -- expect: param-type-mismatch
end
function M.module()
  if vim.treesitter then return end
  send(4) -- expect: param-type-mismatch
end
return M
]==] end)

  it('knows that a default is never missing', function() expects [==[
local DEFAULT = 5
--- @param ttl integer?
return function(ttl)
  local kept = ttl == nil and DEFAULT or ttl
  return kept + 1
end
]==] end)

  it('gives a table behind an `and` or an `or` the type of its parameter', function() expects [==[
--- @param roles table<string, 'entry'|'library'>
local function link(roles) return roles end
--- @param id string?
return function(id)
  link(id and { [id] = 'entry' } or {})
  link(id and { [id] = 'other' } or {}) -- expect: assign-type-mismatch
end
]==] end)

  it('gives a function the parameter types of the variable that it fills', function() expects [==[
local shout --- @type fun(text: string): string
function shout(text) return text:upper() end
function shout(text) return #text end -- expect: return-type-mismatch
return shout
]==] end)

  it(
    'defines a method on a class whose variable was cast to be callable too',
    function() expects [==[
--- @class Pos
--- @field row integer
local Pos = {}

--- @cast Pos Pos & fun(row: integer): Pos

--- @return string
function Pos.name() return 'pos' end

return Pos.name() .. Pos(1).row + Pos.name -- expect: operand-type-mismatch
]==] end
  )

  it('leaves the type of a generic argument behind an `or` to its value', function() expects [==[
--- @param rows { subrs?: string[] }[]?
--- @param subrs string[]
return function(rows, subrs)
  return vim.tbl_map(function(row) return #(row.subrs or {}) end, rows or { { subrs = subrs } })
end
]==] end)

  it('chooses an overload by the value of an argument with an `or`', function() expects [==[
--- @generic T
--- @param next fun(state: integer): T
--- @return T
--- @overload fun<T>(list: T[]): T
local function first(next) return next(1) end
--- @param names string[]?
return function(names)
  print(first(names or {}):upper())
  print(first(names or {}) + 1) -- expect: operand-type-mismatch
end
]==] end)

  it('applies a cast that stands above a blank line', function() expects [==[
--- @param value string?
return function(value)
  --- @cast value string

  print(value:upper())
end
]==] end)

  it('knows the last item of a list that has a first one', function() expects [==[
--- @param names string[]
return function(names)
  local first = names[1]
  if not first then return end
  print(first:upper(), names[#names]:upper())
  print(names[2]:upper()) -- expect: need-check-nil
end
]==] end)

  it('knows the items after those of another list', function() expects [==[
--- @param given string[]
--- @param names string[]
--- @param from integer
return function(given, names, from)
  for i = #given + 1, #names do print(names[i]:upper()) end
  for i = #given, #names do print(names[i]:upper()) end -- expect: need-check-nil
  for i = from, #names do print(names[i]:upper()) end -- expect: need-check-nil
end
]==] end)

  it('keeps a guard in a loop that only assigns tested values', function() expects [==[
local M = {}
--- @param node demo.Node?
function M.kept(node)
  if not node then return end
  for _ = 1, 3 do
    print(node.name)
    local after = node.next
    if after then node = after end
  end
end
--- @param node demo.Node?
function M.lost(node)
  if not node then return end
  for _ = 1, 3 do
    print(node.name) -- expect: need-check-nil
    node = node.next
  end
end
return M
]==] end)

  it('keeps what a call and its error say after an `and`', function() expects [==[
local ok, info = pcall(vim.api.nvim_get_hl, 0, { name = 'Normal' })
local bg = ok and info and info.bg
print(bg and bg + 1)
print(info.bg) -- expect: need-check-unknown
if ok then print(info.bg) end
return bg
]==] end)

  it(
    'keeps what it knew in a closure over a variable that no longer changes',
    function() expects [==[
--- @param node demo.Node?
return function(node)
  node = node or { name = 'x' }
  return function() return node.name end
end
]==] end
  )

  it('links the values that one call returns', function() expects [==[
local M = {}
function M.pcall()
  local ok, value = pcall(function() return 'x' end)
  if ok then return value:upper() end
end
function M.open()
  local file, err = io.open 'x'
  if not file then error('cannot open: ' .. err) end
  return file:read '*a':upper()
end
--- @param text string
function M.match(text)
  local name, pos = text:match '^(%a+)()'
  if not name then return end
  return name:upper(), pos + 1
end
return M
]==] end)

  it('links a value to its error only when the declaration does', function() expects [==[
local M = {}
--- @param read fun(callback: fun(err: string?, data: string?))
function M.read(read)
  read(function(err, data)
    if not err then print(#data) end -- expect: need-check-nil
  end)
end
--- @param name string
--- @return string? path
--- @return string? err
function M.find(name)
  if name == '' then return nil end
  return name
end
function M.use()
  local path, err = M.find 'x'
  if not path then print(#err) end -- expect: need-check-nil
end
--- @param name string
--- @return_overload string
--- @return_overload nil, string
function M.stated(name)
  if name == '' then return nil, 'no name' end
  return name
end
function M.use_stated()
  local path, problem = M.stated 'x'
  if not path then print(#problem) end
end
function M.library()
  local chunk, a = loadstring 'x'
  if not chunk then print(#a) end
  local loaded, b = loadfile 'x'
  if not loaded then print(#b) end
  local found, c = package.searchpath('x', package.path)
  if not found then print(#c) end
  local file = assert(io.open 'x')
  local at, d = file:seek 'end'
  if not at then print(#d) end
  local written, e = file:write 'x'
  if not written then print(#e) end
end
return M
]==] end)

  it('links the parameters of a callback that a union of functions lists', function() expects [==[
local M = {}
--- @param cb fun(err: string)|fun(err: nil, node: demo.Node)
function M.read(cb)
  cb 'failed'
  cb(nil, { name = 'x' })
  cb(nil) -- expect: param-type-mismatch
end
M.read(function(err, node)
  if err then return print(#err) end
  print(#node.name)
end)
M.read(function(err, node)
  if not node then return print(#err) end
  print(#node.name)
end)
M.read(function(_, node)
  print(node.name) -- expect: need-check-nil
end)
return M
]==] end)

  it(
    'links the parameters of a callback that the overloads of a class list',
    function() expects [==[
local M = {}
--- @class demo.Callback
--- @overload fun(err: string)
--- @overload fun(err: nil, node: demo.Node)

--- @param cb demo.Callback
function M.read(cb)
  cb 'failed'
  cb(nil, { name = 'x' })
  cb(nil) -- expect: param-type-mismatch
end
M.read(function(err, node)
  if err then return print(#err) end
  print(#node.name)
end)
M.read(function(_, node)
  print(node.name) -- expect: need-check-nil
end)
return M
]==] end
  )

  it('asks a callback to take each call that its type lists', function() expects [==[
local M = {}
--- @class demo.Callback
--- @overload fun(err: string)
--- @overload fun(err: nil, node: demo.Node)

--- @class demo.Named: demo.Callback
--- @field name string

--- @param cb demo.Callback
function M.class(cb) cb 'failed' end
--- @param cb fun(err: string)|fun(err: nil, node: demo.Node)
function M.union(cb) M.class(cb) end
--- @param cb demo.Named
function M.named(cb) M.union(cb) end

--- @param err string
local function only_error(err) print(#err) end
--- @param err string?
--- @param node demo.Node?
local function both(err, node) print(err, node) end
M.class(only_error) -- expect: param-type-mismatch
M.union(only_error) -- expect: param-type-mismatch
M.class(both)
M.union(both)
M.named(both) -- expect: param-type-mismatch
return M
]==] end)

  it(
    'links the parameters of a callback through an alias with a type parameter',
    function() expects [==[
local M = {}
--- @alias demo.Result<T> fun(err: string)|fun(err: nil, result: T)

--- @param cb demo.Result<demo.Node>?
function M.read(cb)
  if type(cb) == 'function' then cb(nil, { name = 'x' }) end
end
M.read(function(err, node)
  if err then return print(#err) end
  print(#node.name)
  print(node.nope) -- expect: undefined-field
end)

--- @generic T
--- @param item T
--- @param cb fun(err: string)|fun(err: nil, result: T)
function M.give(item, cb) cb(nil, item) end
M.give('x', function(err, text)
  if err then return print(#err) end
  print(#text)
end)
return M
]==] end
  )

  it('keeps the link in a closure over variables that no longer change', function() expects [==[
--- @param cb fun(err: string)|fun(err: nil, node: demo.Node)
local function read(cb) cb(nil, { name = 'x' }) end
read(function(err, node)
  vim.schedule(function()
    if err then return print(#err) end
    print(#node.name)
  end)
end)
read(function(err, node)
  vim.schedule(function()
    if err then return end
    print(node.name) -- expect: need-check-nil
  end)
  err = nil
end)
return read
]==] end)

  it('passes linked values on to a function that takes each combination', function() expects [==[
--- @alias demo.Callback fun(err: string)|fun(err: nil, node: demo.Node)

--- @param cb demo.Callback
local function read(cb) cb(nil, { name = 'x' }) end
--- @param cb demo.Callback
--- @param err string?
--- @param node demo.Node?
local function forward(cb, err, node)
  read(cb)
  read(function(e, n) cb(e, n) end)
  read(function(e, n) cb(n and 'x', e) end) -- expect: param-type-mismatch, param-type-mismatch
  cb(err, node) -- expect: param-type-mismatch, param-type-mismatch
end
return forward
]==] end)

  it('solves a type parameter from any call that a callback takes', function() expects [==[
--- @generic T
--- @param cb fun(err: string)|fun(err: nil, result: T)
--- @return T[]
local function results(cb)
  local out = {}
  cb 'x'
  print(cb)
  return out
end
--- @param err string?
--- @param node demo.Node?
local function done(err, node) print(err, node) end
for _, node in ipairs(results(done)) do
  print(node.name)
  print(node.nope) -- expect: undefined-field
end
return results
]==] end)

  it('names every call that a callback has to take', function()
    local project = h.fixture {
      ['lua/demo/init.lua'] = [[
--- @param cb fun(err: string)|fun(err: nil, count: integer)
local function read(cb) cb(nil, 1) end
--- @param err string
local function failed(err) print(#err) end
read(failed)
return read
]],
    }
    local findings = check.check(project)
    assert.equal(#findings, 1)
    assert.equal(
      assert(findings[1]).message,
      'expected `fun(err: string)|fun(err: nil, count: integer)` but found `fun(err: string)`'
    )
  end)

  it('lets a function stand in for a definition with overloads', function() expects [==[
local saved = vim.fn.stdpath
vim.fn.stdpath = function(what) return what == 'cache' and '/tmp' or saved(what) end
return saved
]==] end)

  it('keeps functions with different returns apart in a union', function() expects [==[
local M = {}
--- @param make fun(): string|fun(n: integer): string
function M.nested(make) return make() end
--- @param make (fun(n: integer): string)|(fun(n: string): integer)
function M.apart(make) return make end
--- @param n integer
--- @return string
local function text(n) return ('x'):rep(n) end
M.apart(text)
return M
]==] end)

  it('keeps the literal type that a comment gives a field, also in other files', function()
    expects(
      [==[
local a = require 'demo.a'
--- @param _on true
--- @param _one 1
local function takes(_on, _one) end
takes(a.assigned, a.nested.one)
takes(a.guessed, 1) -- expect: param-type-mismatch
takes(a.Class.assigned, a.Class.one)
takes(a.Class.guessed, 1) -- expect: param-type-mismatch
]==],
      {
        ['lua/demo/a.lua'] = [==[
local M = {}
--- @type true
M.assigned = true
M.guessed = true
M.nested = {
  --- @type 1
  one = 1,
}
--- @class demo.Class
local Class = {
  --- @type 1
  one = 1,
}
--- @type true
Class.assigned = true
Class.guessed = true
M.Class = Class
return M
]==],
      }
    )
  end)
end)

describe('check: unions', function()
  it('narrows a union by its tag', function() expects [==[
local M = {}
--- @param shape demo.Shape
function M.branches(shape)
  if shape.kind == 'circle' then
    print(shape.radius + 1)
    print(shape.side + 1) -- expect: undefined-field
  else
    print(shape.side + 1)
  end
end
--- @param shape demo.Shape
function M.early(shape)
  if shape.kind ~= 'square' then return shape.radius + 1 end
  return shape.side + 1
end
--- @param shape demo.Shape
function M.copied(shape)
  local kind = shape.kind
  if kind == 'circle' then return shape.radius + 1 end
  return shape.side + 1
end
--- @param shapes demo.Shape[]
function M.each(shapes)
  for _, shape in ipairs(shapes) do
    if shape.kind == 'circle' then print(shape.radius + 1) end
  end
end
--- @param box { shape: demo.Shape }
function M.nested(box)
  if box.shape.kind == 'circle' then print(box.shape.radius + 1) end
end
--- @param shape demo.Shape
--- @return number
function M.all(shape)
  if shape.kind == 'circle' then
    return shape.radius
  elseif shape.kind == 'square' then
    return shape.side
  end
end
return M
]==] end)

  it('narrows a union by a field that only some members have', function() expects [==[
--- @param shape demo.Shape
return function(shape)
  if shape.radius then return shape.radius + 1 end
  return shape.side + 1
end
]==] end)

  it('narrows by type(), directly and through a variable', function() expects [==[
--- @param value string|demo.Node
return function(value)
  local kind = type(value)
  if kind == 'string' then
    print(value:upper())
    print(value.name) -- expect: undefined-field
  end
  if type(value) == 'table' then return value.name end
  return value:upper()
end
]==] end)

  it('builds the member that a literal tag names', function() expects [==[
local list = {} --- @type demo.Shape[]
list[1] = { kind = 'circle', radius = 1 }
list[2] = { kind = 'circle' } -- expect: missing-fields
list[3] = { kind = 'square', side = 'x' } -- expect: assign-type-mismatch
return list
]==] end)
end)

describe('check: calls', function()
  it('checks arguments, their number, and what a function returns', function() expects [==[
--- @param count integer
--- @param name? string
--- @return string
local function make(count, name)
  if count > 1 then return count end -- expect: return-type-mismatch
  return name or 'x'
end
make('x') -- expect: param-type-mismatch
make() -- expect: missing-parameter
make(1, 'a', 2) -- expect: redundant-parameter
make(1.5) -- expect: param-type-mismatch
print(make(1) + 1) -- expect: operand-type-mismatch
--- @return integer
return function(x) -- expect: missing-param-type
  if x then return 1 end
end -- expect: missing-return
]==] end)

  it('gives a callback the parameter types that its caller declares', function() expects [==[
--- @param run fun(node: demo.Node)
local function each(run) run { name = 'x' } end
each(function(node)
  print(node.name)
  print(node.nope) -- expect: undefined-field
end)
return each
]==] end)

  it('gives a function the parameter types of the field that it fills', function() expects [==[
--- @type table<string, fun(n: integer): string>
local handlers = {}
function handlers.good(n) return ('x'):rep(n) end
function handlers.bad(n) return n:upper() end -- expect: undefined-field
--- @class demo.Hooks
--- @field on_name fun(name: string): integer
local hooks = {} --- @type demo.Hooks
function hooks.on_name(name) return #name end
return { handlers, hooks }
]==] end)

  it('knows that gsub calls its function with strings', function() expects [==[
local upper = ('x'):gsub('x', function(char) return char:upper() end)
local wrong = ('x'):gsub('x', function(char) return char.name end) -- expect: undefined-field
return { upper, wrong }
]==] end)

  it('gives a local function the parameter types that its calls pass', function() expects [==[
local function shout(text) return text:upper() end
return shout 'x' .. shout 'y'
]==] end)

  it('does not let unknown values through', function() expects [==[
--- @param value unknown
--- @param other unknown
--- @param want fun(count: integer)
return function(value, other, want)
  if type(value) == 'number' then print(value + 1) end
  want(value) -- expect: param-type-mismatch
  print(other.name) -- expect: need-check-unknown
end
]==] end)

  it('lets a cast narrow a type, not replace it', function() expects [==[
--- @param name string?
--- @param text string
return function(name, text)
  print(name --[[@as string]]:upper())
  return text --[[@as integer]] -- expect: cast-type-mismatch
end
]==] end)
end)

describe('check: generics', function()
  it('solves type parameters from the arguments', function() expects [==[
--- @generic T, R
--- @param list T[]
--- @param fn fun(item: T): R
--- @return R[]
local function map(list, fn)
  local out = {}
  for i, item in ipairs(list) do out[i] = fn(item) end
  return out
end
--- @param nodes demo.Node[]
return function(nodes)
  for _, size in ipairs(map(nodes, function(node) return #node.name end)) do
    print(size + 1)
    print(size:upper()) -- expect: undefined-field
  end
end
]==] end)

  it('checks a bound, and keeps a type parameter opaque in the body', function() expects [==[
--- @generic T: demo.Node
--- @param node T
--- @return T
local function same(node) return node end
same 'x' -- expect: param-type-mismatch
--- @generic T
--- @param _value T
--- @return T
return function(_value)
  same { name = 'x' }
  return 'x' -- expect: return-type-mismatch
end
]==] end)

  it('keeps the item type of a list that is written in the `ipairs` call', function() expects [==[
    --- @param names? string[]
    return function(names)
      for _, name in ipairs(names or {}) do
        print(name.nope) -- expect: undefined-field
      end
      for _, name in ipairs { 'a', 'b' } do
        print(name.nope) -- expect: undefined-field
      end
    end
  ]==] end)

  it(
    'keeps the item type of a list that falls back to a shared empty table',
    function() expects [==[
    local EMPTY = {}
    --- @param names? string[]
    return function(names)
      for _, name in ipairs(names or EMPTY) do
        print(name.nope) -- expect: undefined-field
      end
    end
  ]==] end
  )

  it('knows which names a list in the `ipairs` call holds', function() expects [==[
    local limits = { low = 1, high = 2 }
    for _, name in ipairs { 'low', 'high' } do
      print(limits[name] + 1)
    end
    for _, name in ipairs { 'low', 'top' } do
      print(limits[name] + 1) -- expect: need-check-nil
    end
  ]==] end)

  it('solves a generic class from the fields of a table literal', function() expects [==[
    --- @class View<T, P>
    --- @field title string
    --- @field filter fun(item: T): boolean
    --- @field keys? fun(item: T, props: P): string

    --- @generic T, P
    --- @param view View<T, P>
    --- @return fun(items: T[], props: P)
    local function show(view)
      return function(_items, _props) print(view.title) end
    end

    local pods = show {
      title = 'Pods',
      --- @param item { name: string }
      filter = function(item) return item.name ~= '' end,
      --- @param item { name: string }
      --- @param props { region: string }
      keys = function(item, props) return item.name .. props.region end,
    }
    pods({ { name = 'a' } }, { region = 'b' })
    pods({ { name = 1 } }, { region = 'b' }) -- expect: assign-type-mismatch
    pods({ { name = 'a' } }, { region = 1 }) -- expect: assign-type-mismatch
  ]==] end)

  it('leaves the nil of an optional field out of a type parameter', function() expects [==[
    --- @alias Ctx<S> { state?: S, update: fun(state: S) }

    --- @generic S
    --- @param _ctx Ctx<S>
    local function redraw(_ctx) end

    --- @generic S
    --- @param ctx Ctx<S>
    return function(ctx) redraw(ctx) end
  ]==] end)

  it('reads a generic alias that names itself', function() expects [==[
    --- @alias Ctx<S> { state?: S, update: fun(self: Ctx<S>, state: S) }

    --- @generic S
    --- @param ctx Ctx<S>
    --- @param state S
    local function set(ctx, state) ctx:update(state) end

    --- @param ctx Ctx<string>
    return function(ctx)
      set(ctx, 'x')
      ctx:update('x')
      ctx:update(1) -- expect: param-type-mismatch
    end
  ]==] end)

  it('reads a generic alias whose arguments grow', function() expects [==[
    --- @alias Nest<S> { value: S, next?: Nest<S[]> }

    --- @param nest Nest<string>
    return function(nest)
      print(nest.value:upper())
      print(nest.next.value) -- expect: need-check-nil
      --- @type Nest<integer>
      local other = nest -- expect: assign-type-mismatch
      --- @type Nest<string|integer>
      local wider = nest
      print(other, wider)
    end
  ]==] end)

  it('fills in generic classes and aliases', function() expects [==[
--- @class demo.Box<T>
--- @field value T
--- @alias demo.Maybe<T> { some: T }|{ none: true }
--- @param box demo.Box<string>
--- @param maybe demo.Maybe<integer>
return function(box, maybe)
  print(box.value:upper())
  print(box.value + 1) -- expect: operand-type-mismatch
  if maybe.some then print(maybe.some + 1) end
end
]==] end)

  it('names a class by a string argument', function() expects [==[
--- @generic T
--- @param value any -- expect: explicit-any
--- @param _name `T`
--- @return T
local function check(value, _name) return value end
local node = check({}, 'demo.Node')
print(node.name)
print(node.nope) -- expect: undefined-field
return check
]==] end)

  it('solves a mapped type field by field', function() expects [==[
--- @class demo.Guard<T>
--- @field parse fun(value: any): T -- expect: explicit-any
--- @generic S
--- @param _shape { [K in keyof S]: demo.Guard<S[K]> }
--- @return demo.Guard<S>
local function object(_shape) return { parse = function(value) return value end } end
--- @type demo.Guard<string>
local text = { parse = function(value) return value end }
local user = object({ name = text }).parse {}
print(user.name:upper())
print(user.nope) -- expect: undefined-field
return object
]==] end)
end)

describe('check: tables', function()
  it('lets a table grow, and knows its fields', function() expects [==[
local M = {}
function M.one() return M.two() + 1 end
function M.two() return 2 end
local names = {}
for _, name in ipairs { 'a', 'b' } do names[#names + 1] = name end
print(table.concat(names), M.three) -- expect: undefined-field
return M
]==] end)

  it('knows the field that a key with one value names', function() expects [==[
--- @param shape { side: integer }
local function draw(shape) return shape end
local key = (vim.fn.has 'nvim-0.12' == 1 and 'side' or 'edge') --[[@as 'side']]
draw { [key] = 1 }
draw { [key] = 'x' } -- expect: assign-type-mismatch
]==] end)

  it('knows that a function may fill the empty table that it gets', function() expects [==[
--- @param out { message: string }[]
local function collect(out) out[#out + 1] = { message = 'x' } end
local problems = {}
collect(problems)
if problems[1] then print(problems[1].message:upper()) end
print(problems[1].message) -- expect: need-check-nil
--- @param code string
return function(code) return ('x'):rep(tonumber(code, 16) or 0) end
]==] end)

  it('follows setmetatable to a class and to an unannotated prototype', function() expects [==[
--- @class demo.Counter
--- @field count integer
local Counter = {}
Counter.__index = Counter
--- @return demo.Counter
function Counter.new() return setmetatable({ count = 0 }, Counter) end
function Counter:add() self.count = self.count + 1 end
function Counter:bad() self.count = 'x' end -- expect: assign-type-mismatch
function Counter.broken() return setmetatable({ coun = 0 }, Counter) end -- expect: inject-field, missing-fields
Counter.new():add()
Counter.new():nope() -- expect: undefined-field

local Plain = {}
Plain.__index = Plain
function Plain.new() return setmetatable({ size = 1 }, Plain) end
function Plain:grow() return self.size + 1 end
print(Plain.new():grow() + 1)
return { Counter, Plain }
]==] end)

  it('lets a returned table keep private fields for its methods', function() expects [==[
--- @return { add: fun(self: table), size?: integer }
local function new()
  return { _count = 0, add = function(self) self._count = self._count + 1 end }
end
--- @return { size: integer }
local function plain() return { size = 1, _count = 0 } end -- expect: inject-field
return { new, plain }
]==] end)

  it('calls a class through __call', function() expects [==[
--- @class demo.Point
--- @field x integer
local Point = {}
Point.__index = Point
setmetatable(Point, {
  --- @param x integer
  --- @return demo.Point
  __call = function(_, x) return setmetatable({ x = x }, Point) end,
})
print(Point(1).x + 1)
Point 'x' -- expect: param-type-mismatch
return Point
]==] end)

  it('reads another module, and Neovim itself', function()
    expects(
      [[
local other = require 'demo.other'
print(other.size + 1)
print(other.nope) -- expect: undefined-field
print(vim.api.nvim_buf_get_name(0):upper())
vim.api.nvim_buf_get_name 'x' -- expect: param-type-mismatch
print(vim.bo[0].buftype:upper(), vim.o.columns + 1)
print(vim.nope) -- expect: undefined-field
print(vim.treesitter.language.get_lang 'lua':upper()) -- expect: need-check-nil
require 'demo.missing' -- expect: unresolved-require
return other
]],
      { ['lua/demo/other.lua'] = 'return { size = 1 }\n' }
    )
  end)
end)

describe('check: comments and the command', function()
  it('obeys @diagnostic comments and @cast', function() expects [==[
--- @param node demo.Node?
--- @param other demo.Node?
return function(node, other)
  --- @diagnostic disable-next-line: need-check-nil
  print(node.name)
  --- @diagnostic disable: need-check-nil
  print(node.next.name)
  --- @diagnostic enable: need-check-nil
  --- @cast other demo.Node
  print(other.name)
end
]==] end)

  it('reports a file that does not parse, and checks the rest', function()
    local project = h.fixture {
      ['lua/demo/broken.lua'] = "local x = 'a' + 1\nif x then return {} \n",
      ['lua/demo/whole.lua'] = "return 'a' + 1\n",
    }
    local codes = {}
    for i, finding in ipairs((check.check(project))) do
      codes[i] = finding.path .. ': ' .. finding.code
    end
    assert.deep_equal(codes, {
      'lua/demo/broken.lua: syntax',
      'lua/demo/whole.lua: operand-type-mismatch',
    })
  end)

  it('reports as a command, and exits 1 only with findings', function()
    local project = h.fixture { ['lua/myplug/init.lua'] = "local x = 'a' + 1\nreturn x\n" }
    local proc = h.cli { '-C', project, 'check' }
    assert.equal(proc.code, 1, proc.stderr)
    assert.equal(
      proc.stdout,
      "lua/myplug/init.lua:1:11: error: operand-type-mismatch: cannot do arithmetic on a value of type `'a'`\n"
        .. '1 error, 0 warnings in 1 file\n'
    )
    project = h.fixture { ['lua/myplug/init.lua'] = 'return {}\n' }
    proc = h.cli { '-C', project, 'check' }
    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(proc.stdout, '0 errors, 0 warnings in 1 file\n')
  end)

  it('colors its report in a terminal', function()
    local project = h.fixture { ['lua/myplug/init.lua'] = "return 'a' + 1\n" }
    local out = {}
    --- @param data string[]
    local function collect(_, data) vim.list_extend(out, data) end
    --- @type integer
    local job = vim.fn.jobstart(
      { 'nvim', '--clean', '-l', 'lua/nvelope.lua', '-C', project, 'check' },
      { pty = true, on_stdout = collect }
    )
    assert.deep_equal(vim.fn.jobwait({ job }, 10000), { 1 })
    local report = table.concat(out, '\n')
    assert.contains(report, '\27[1mlua/myplug/init.lua\27[0m\27[2m:1:8:\27[0m')
    assert.contains(report, '\27[31merror\27[0m: operand-type-mismatch: ')
    assert.contains(report, "\27[36m`'a'`\27[0m")
    assert.contains(report, '\27[31m1 error, 0 warnings in 1 file\27[0m')
  end)
end)

describe('check: a name that nobody typed', function()
  it('follows `dofile` into a file of the project', function()
    expects(
      [==[
        local util = dofile 'spec/util.lua'
        print(util.name:upper())
        print(util.nope) -- expect: undefined-field
      ]==],
      { ['spec/util.lua'] = "return { name = 'a' }" }
    )
  end)

  it('keeps the type that a comment gives a field of a module', function()
    expects(
      [==[
        local menu = require 'demo.menu'
        local function replace()
          menu.pick = function(items, on_choice) on_choice(items[2]) end
          menu.pick = 3 -- expect: assign-type-mismatch
          --- @param items string[]
          menu.pick = function(items, _on_choice) print(items) end
        end
        menu.pick({ 'a' }, function(choice)
          print(assert(choice).nope) -- expect: undefined-field
        end)
        return replace
      ]==],
      {
        ['lua/demo/menu.lua'] = [==[
          local M = {}
          --- @param items string[]
          --- @param on_choice fun(item?: string)
          function M.pick(items, on_choice) on_choice(items[1]) end
          return M
        ]==],
      }
    )
  end)

  it(
    'keeps the type that a comment gives a variable whose value holds `any`',
    function() expects [==[
      --- @type string[]
      local lines = vim.iter({ 'a' }):map(function(line) return line end):totable()
      for _, line in ipairs(lines) do
        print(line.nope) -- expect: undefined-field
      end
      --- @type string[]?
      local words
      words = vim.iter({ 'a' }):map(function(word) return word end):totable()
      print(#words)
    ]==] end
  )

  it('knows what a function of Lua does wherever the value is', function() expects [==[
    local lua = { check = assert, kind_of = type }
    --- @param first string?
    --- @param second string?
    --- @param third string|integer
    --- @param fourth string|integer
    local function f(first, second, third, fourth)
      _G.assert(first)
      lua.check(second)
      print(#first, #second)
      if _G.type(third) == 'string' then print(third:upper()) end
      if lua.kind_of(fourth) == 'string' then print(fourth:upper()) end
      for _, name in _G.ipairs { 'a' } do
        print(name.nope) -- expect: undefined-field
      end
      print(_G.setmetatable({}, { __index = { size = 1 } }).size)
      local ok, size = _G.pcall(string.len, 'a')
      if ok then print(size.nope) end -- expect: undefined-field
    end
    return f
  ]==] end)

  it('reports a missing table whose function a call uses', function() expects [==[
    --- @class (exact) demo.Tool
    --- @field run fun()

    --- @param tools { first?: demo.Tool, second?: demo.Tool }
    local function f(tools)
      tools.first.run() -- expect: need-check-nil
      local kind = type(tools.second.run()) -- expect: need-check-nil
      return kind
    end
    return f
  ]==] end)

  it('knows which argument a library function writes', function() expects [==[
    --- @param names string[]
    --- @param fixed Readonly<string[]>
    local function f(names, fixed)
      table.move(fixed, 1, 2, 1, names)
      table.move(names, 1, 2, 1, fixed) -- expect: param-type-mismatch
      table.move(names, 1, 2, 3)
      table.move(fixed, 1, 2, 3) -- expect: param-type-mismatch
      vim.list_extend(names, fixed)
      vim.list_extend(fixed, names) -- expect: param-type-mismatch
    end
    return f
  ]==] end)

  it('lets code write to every copy that Neovim makes', function() expects [==[
    --- @param fixed Readonly<string[]>
    local function f(fixed)
      --- @type string[], string[]
      local first, second = vim.fn.copy(fixed), vim.fn.deepcopy(fixed)
      first[1] = 'a'
      second[1] = 'b'
      fixed[1] = 'c' -- expect: readonly
    end
    return f
  ]==] end)

  it('forgets a field after a library function that runs other code', function() expects [==[
    --- @param box { name?: string }
    local function f(box)
      if not box.name then return end
      vim.api.nvim_get_current_buf()
      print(#box.name)
      vim.api.nvim_exec_autocmds('User', {})
      print(#box.name) -- expect: need-check-nil
      vim.uv.run()
      print(#box.name) -- expect: need-check-nil
      local job = vim.system { 'true' }
      print(#box.name)
      print(job:wait().code + 1)
      print(#box.name) -- expect: need-check-nil
    end
    return f
  ]==] end)

  it('reads what a function does from its tags', function() expects [==[
    local M = {}

    --- @runs_code
    function M.redraw() end

    --- @param box { name?: string }
    function M.f(box)
      if not box.name then return end
      M.redraw()
      print(#box.name) -- expect: need-check-nil
    end

    return M
  ]==] end)

  it('gives a function of the project the behavior of a library function', function() expects [==[
    local M = {}

    --- @generic T
    --- @param value T?
    --- @return T
    --- @intrinsic assert
    function M.must(value) return assert(value, 'missing') end

    --- @param list unknown[]
    --- @return boolean
    --- @intrinsic is_empty
    function M.is_empty(list) return #list == 0 end

    --- @generic T: table
    --- @param value T
    --- @return T
    --- @intrinsic deep_copy
    function M.copy(value) return vim.deepcopy(value) end

    --- @param name string?
    --- @param list string[]
    --- @param fixed Readonly<string[]>
    function M.f(name, list, fixed)
      print(#name) -- expect: need-check-nil
      print(#list[1]) -- expect: need-check-nil
      if not M.is_empty(list) then print(#list[1]) end
      local copy = M.copy(fixed)
      copy[1] = 'a'
    end

    --- @param name string?
    function M.g(name)
      M.must(name)
      print(#name)
    end

    return M
  ]==] end)

  it('reports an intrinsic that does not exist', function() expects [==[
    --- @intrinsic asert -- expect: unknown-intrinsic
    --- @param value unknown
    local function must(value) assert(value) end
    return must
  ]==] end)

  it('knows a library function through any alias', function() expects [==[
    local api, libs = vim.api, { uv = vim.uv, lsp = vim.lsp }
    local exec, globals, cmd = api.nvim_exec_autocmds, _G, vim.cmd
    --- @param box { name?: string }
    --- @param first string?
    local function f(box, first)
      if not box.name then return end
      libs.uv.run()
      print(#box.name) -- expect: need-check-nil
      cmd 'edit'
      print(#box.name) -- expect: need-check-nil
      cmd.edit 'a.lua'
      print(#box.name) -- expect: need-check-nil
      exec('User', {})
      print(#box.name) -- expect: need-check-nil
      libs.lsp.buf_request_sync(0, 'shutdown')
      print(#box.name) -- expect: need-check-nil
      globals.assert(first)
      print(#first, globals.tostring(1).nope) -- expect: undefined-field
      print(_G['tostring'](1).nope) -- expect: undefined-field
    end
    return f
  ]==] end)

  it('lets an older Neovim lack a field of an aliased library', function() expects [==[
    local api, vim_ = vim.api, vim
    --- @param bytes string
    local function send(bytes) return bytes end
    local M = {}
    function M.first()
      if api.nvim_buf_set_lines then return end
      send(1) -- expect: param-type-mismatch
    end
    function M.second()
      if vim_.treesitter then return end
      send(2) -- expect: param-type-mismatch
    end
    return M
  ]==] end)

  it('takes any callback where nothing says what it gets', function() expects [==[
    --- @param fn fun(...): string
    --- @param typed fun(...: integer)
    local function run(fn, typed) return fn(1), typed(1) end

    --- @param name string
    local function named(name) return name end
    --- @param name string
    local function quiet(name) print(name) end
    run(named, quiet) -- expect: param-type-mismatch
    run(named, function() end)
    return run
  ]==] end)

  it('reads the comment above a line for the first function on it', function() expects [==[
    --- @param fn function
    --- @param ... unknown
    local function run(fn, ...) fn(...) end

    --- @param name string
    run(function(name) print(name.nope) end, 'a') -- expect: undefined-field

    --- @param name string
    run(function(name)
      print(name.nope) -- expect: undefined-field
    end, 'a')

    --- @param name string
    local later = vim.schedule_wrap(function(name) print(name.nope) end) -- expect: undefined-field

    --- @param nam string -- expect: undefined-doc-param
    run(function() end)

    --- @param name string
    local function outer(name) run(function(other) print(other, name) end) end -- expect: missing-param-type
    return { later, outer }
  ]==] end)

  it('reports a tag that names no parameter of the function', function() expects [==[
    --- @writes lits -- expect: undefined-doc-param
    --- @param list string[]
    local function fill(list) list[1] = 'a' end
    return fill
  ]==] end)

  it('reads a function of Lua through `_G`', function() expects [==[
    local text = _G.tostring(1)
    print(text.nope) -- expect: undefined-field
  ]==] end)

  it('is reported where the `any` comes in, and not at each later name', function() expects [==[
    local lib = dofile 'lib.lua' -- expect: implicit-any
    local size = lib.size
    local text = tostring(lib.text)
    for _, item in ipairs(lib.items) do print(item, size, text) end
    for _, line in ipairs(dofile 'lines.lua') do print(line) end -- expect: implicit-any
    local later
    later = dofile 'later.lua' -- expect: implicit-any
    print(later)
  ]==] end)

  it('is not reported when a comment gives the type', function() expects [==[
    local size = dofile 'size.lua' --- @type integer
    local value = dofile('value.lua') --[[@as unknown]]
    --- @param item any -- expect: explicit-any
    return function(item)
      local name = item.name
      print(size, value, name)
    end
  ]==] end)

  it('is not reported when nothing reads it', function() expects [==[
    local _unused = dofile 'lib.lua'
  ]==] end)

  it('is reported once when the call of a callback uses it', function() expects [==[
    local lib = dofile 'lib.lua' -- expect: implicit-any
    lib.each(function(item) print(item) end)
    dofile 'each.lua'(function(item) print(item) end) -- expect: implicit-any
  ]==] end)

  it('is not reported when its value already has a finding', function() expects [==[
    local count = 'a' + 1 -- expect: operand-type-mismatch
    --- @diagnostic disable-next-line: unresolved-require
    local made = require 'made.later'
    print(count, made)
  ]==] end)

  it('is reported in a function type', function() expects [==[
    --- @param each fun(item, index: integer) -- expect: implicit-any
    return function(each) each(1, 2) end
  ]==] end)
end)
