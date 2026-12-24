local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local syntax = require 'nvelope.types.syntax'

--- `value` without the positions and texts of its nodes.
--- @param value unknown
--- @return unknown
local function shape(value)
  if type(value) ~= 'table' then return value end
  local copy = {}
  for key, item in pairs(value --[[@as table<unknown, unknown>]]) do
    if key ~= 'start' and key ~= 'text' then
      copy[key --[[@as string]]] = shape(item)
    end
  end
  return copy
end

--- @param name string
--- @param args? table[]
--- @return table
local function named(name, args) return { kind = 'name', name = name, args = args } end

--- @param text string
--- @param want table
local function reads(text, want) assert.deep_equal(shape((syntax.parse(text, 1))), want) end

--- @param text string
--- @param message string
local function rejects(text, message)
  local got = syntax.parse(text, 1)
  assert.equal(got.kind, 'invalid')
  assert.equal(got.message, message)
end

describe('type syntax', function()
  it('reads names, with their arguments', function()
    reads('my.Class', named 'my.Class')
    reads('ffi.cdata*', named 'ffi.cdata*')
    reads(
      'table<string, my.Box<T>>',
      named('table', { named 'string', named('my.Box', { named 'T' }) })
    )
  end)

  it('reads literals', function()
    reads("'n'", { kind = 'literal', value = 'n' })
    reads('"it\'s"', { kind = 'literal', value = "it's" })
    reads('-1.5', { kind = 'literal', value = -1.5 })
    reads('false', { kind = 'literal', value = false })
  end)

  it('stops after the type, where a description starts', function()
    local text = 'string[] the names, in order'
    local read, next_pos = syntax.parse(text, 1)
    assert.equal(read.text, 'string[]')
    assert.equal(text:sub(next_pos), ' the names, in order')
  end)

  it('gives each node its text and where it starts in the source', function()
    local read = syntax.parse('--- @type string|my.Class', 11) --[[@as nvelope.types.Members]]
    assert.equal(read.start, 11)
    local second = read.members[2] --[[@as nvelope.types.Type]]
    assert.equal(second.start, 18)
    assert.equal(second.text, 'my.Class')
  end)

  it('binds postfixes tightest, then intersections, then unions', function()
    reads('A | B & C[]?', {
      kind = 'union',
      members = {
        named 'A',
        {
          kind = 'intersection',
          members = {
            named 'B',
            { kind = 'optional', inner = { kind = 'array', item = named 'C' } },
          },
        },
      },
    })
    reads('(A|B)[]', {
      kind = 'array',
      item = { kind = 'union', members = { named 'A', named 'B' } },
    })
  end)

  it('reads table types and tuples', function()
    reads("{ x: A, y?: B; ['a b']: C, [string]: D }", {
      kind = 'table',
      fields = {
        { key = 'x', optional = false, type = named 'A' },
        { key = 'y', optional = true, type = named 'B' },
        { key = 'a b', optional = false, type = named 'C' },
        { key_type = named 'string', optional = false, type = named 'D' },
      },
    })
    reads('[A, B...]', {
      kind = 'tuple',
      items = { named 'A', { kind = 'variadic', inner = named 'B' } },
    })
  end)

  it('reads a type that continues on the next comment line inside brackets', function()
    local text = '{\n---   x: A,\n---   y: B,\n--- }\n--- more'
    local read, next_pos = syntax.parse(text, 1)
    assert.equal(#(read --[[@as nvelope.types.Table]]).fields, 2)
    assert.equal(read.text, '{ x: A, y: B, }')
    assert.equal(text:sub(next_pos), '\n--- more')
  end)

  it('reads function types', function()
    reads('fun(a: A, b?: B, c, ...: D): E|nil, F', {
      kind = 'function',
      type_params = {},
      params = {
        { name = 'a', optional = false, type = named 'A' },
        { name = 'b', optional = true, type = named 'B' },
        { name = 'c', optional = false },
        { name = '...', optional = false, type = named 'D' },
      },
      returns = {
        { type = { kind = 'union', members = { named 'E', named 'nil' } } },
        { type = named 'F' },
      },
    })
    reads('async fun<T: table>(): (ok: boolean, value: T)', {
      kind = 'function',
      async = true,
      type_params = { { name = 'T', bound = named 'table' } },
      params = {},
      returns = {
        { name = 'ok', type = named 'boolean' },
        { name = 'value', type = named 'T' },
      },
    })
  end)

  it('ends the returns of a function inside brackets at a comma', function()
    local read = syntax.parse('{ get: fun(): A, size: B }', 1) --[[@as nvelope.types.Table]]
    assert.equal(#read.fields, 2)
    assert.equal((read.fields[1] --[[@as nvelope.types.TableField]]).type.text, 'fun(): A')
  end)

  it('reads several returns of a function that parentheses group', function()
    local read = syntax.parse('table<string, (fun(): A, B)>', 1) --[[@as nvelope.types.Name]]
    local args = read.args --[[@as nvelope.types.Type[] ]]
    assert.equal(#args, 2)
    assert.equal(#(args[2] --[[@as nvelope.types.Function]]).returns, 2)
  end)

  it('reads the operators of generic types', function()
    reads('`T`', { kind = 'template', name = 'T' })
    reads('T[K]', { kind = 'index', object = named 'T', key = named 'K' })
    reads('keyof T', { kind = 'keyof', inner = named 'T' })
    reads('{ [K in keyof T]: T[K]? }', {
      kind = 'mapped',
      name = 'K',
      keys = { kind = 'keyof', inner = named 'T' },
      value = {
        kind = 'optional',
        inner = { kind = 'index', object = named 'T', key = named 'K' },
      },
    })
  end)

  it('says why it cannot read a type', function()
    rejects('string|', "cannot read type 'string|': expected a type after '|'")
    rejects('{ x: A', "cannot read type '{ x: A': expected '}'")
    rejects('table<A B>', "cannot read type 'table<A B>': expected ',' or '>'")
    rejects("'open", "cannot read type ''open': expected ' to close a string")
    rejects('', "cannot read type '': expected a type")
  end)
end)
