local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local annotations = require 'nvelope.types.annotations'
local code = require 'nvelope.types.code'

local MODULE = 'my.vendor.nvl.types'

--- @class spec.luacats.Types
--- @field check fun(value: unknown, name: string, what?: string): unknown
--- @field check_list fun(value: unknown, name: string, what?: string): unknown[]
--- @field check_json fun(text: string?, name: string, what?: string): unknown
--- @field check_json_list fun(text: string?, name: string, what?: string): unknown[]
--- @field refine fun(name: string, predicate: nvelope.types.Predicate, expects: string)
--- @field problems table<string, string> why each class or alias that is not in the module cannot be checked

--- The types module written from `files`, with every class and alias they
--- declare, and with the names in `refined` refined.
--- @param files table<string, string>
--- @param refined? string[]
--- @return spec.luacats.Types
local function types(files, refined)
  local sources = {}
  for path, src in pairs(files) do
    sources[#sources + 1] = { path = path, src = src }
  end
  local index = annotations.scan(sources)
  local names = vim.list_extend(vim.tbl_keys(index.classes), vim.tbl_keys(index.aliases))
  local refined_set = {}
  for _, name in ipairs(refined or {}) do
    refined_set[name] = true
  end
  local src, problems = code.source(index, names, refined_set)
  --- @type table
  local module = assert(loadstring(src, '=' .. MODULE))()
  module.problems = problems
  return module
end

--- @param lines string[]
--- @return spec.luacats.Types
local function types_of(lines)
  return types { ['my/types.lua'] = table.concat(lines, '\n') .. '\n' }
end

--- @param lines string[]
--- @param refined string[]
--- @return spec.luacats.Types
local function refined_types_of(lines, refined)
  return types({ ['my/types.lua'] = table.concat(lines, '\n') .. '\n' }, refined)
end

--- @param fn fun()
--- @return string
local function failure(fn)
  local ok, err = pcall(fn)
  assert.ok(not ok, 'expected an error')
  return tostring(err)
end

describe('LuaCATS checks', function()
  local opts = types_of {
    '---@class my.Opts',
    '---@field name string',
    '---@field level? integer',
  }

  it('returns the value it was given when it matches its class', function()
    local value = setmetatable({ name = 'a' }, { __index = { greet = function() end } })
    assert.ok(rawequal(opts.check(value, 'my.Opts'), value))
  end)

  it("reports one mismatch on one line, naming the class and the caller's line", function()
    local line = assert(debug.getinfo(1, 'l')).currentline + 1
    local err = failure(function() opts.check({ name = 1 }, 'my.Opts') end)
    assert.equal(
      err,
      ('spec/luacats_spec.lua:%d: my.Opts: .name: expected string, got 1'):format(line)
    )
  end)

  it('lists every mismatch, each with its path', function()
    local err = failure(function() opts.check({ name = true, level = 1.5 }, 'my.Opts') end)
    assert.contains(
      err,
      'my.Opts: 2 problems:\n  .level: expected integer, got 1.5\n  .name: expected string, got true'
    )
  end)

  it('names the value with the optional third argument, in place of its class', function()
    assert.contains(
      failure(function() opts.check({ name = 1 }, 'my.Opts', 'opts') end),
      'opts: .name: expected string, got 1'
    )
    assert.contains(
      failure(function() opts.check('x', 'my.Opts', 'nvelope.json') end),
      'nvelope.json: expected my.Opts, got "x"'
    )
    assert.contains(
      failure(function() opts.check({ name = true, level = 1.5 }, 'my.Opts', 'opts') end),
      'opts: 2 problems:\n  .level:'
    )
  end)

  it('checks each item of a list against the class, naming the list after it', function()
    local list = { { name = 'a' }, { name = 'b' } }
    assert.ok(rawequal(opts.check_list(list, 'my.Opts'), list))
    assert.ok(opts.check_list({}, 'my.Opts'))
    local line = assert(debug.getinfo(1, 'l')).currentline + 1
    local err = failure(function() opts.check_list({ { name = 'a' }, { name = 1 } }, 'my.Opts') end)
    assert.equal(
      err,
      ('spec/luacats_spec.lua:%d: my.Opts[]: [2].name: expected string, got 1'):format(line)
    )
    assert.contains(
      failure(function() opts.check_list({ { name = 1 } }, 'my.Opts', 'opts') end),
      'opts: [1].name: expected string, got 1'
    )
    assert.contains(
      failure(function() opts.check_list('x', 'my.Opts') end),
      'my.Opts[]: expected my.Opts[], got "x"'
    )
  end)

  it('reports a hole in a list, up to its largest index', function()
    local list = { [1] = { name = 'a' }, [3] = { name = 'c' } }
    assert.contains(
      failure(function() opts.check_list(list, 'my.Opts') end),
      'my.Opts[]: [2]: expected my.Opts, got nil'
    )
    local t = types_of { '---@class my.Names', '---@field names string[]' }
    assert.contains(
      failure(function() t.check({ names = { [1] = 'a', [3] = 'c' } }, 'my.Names') end),
      '.names[2]: expected string, got nil'
    )
  end)

  it('decodes JSON text, reading null as nil, and checks the value', function()
    assert.deep_equal(opts.check_json('{"name": "a", "level": null}', 'my.Opts'), { name = 'a' })
    local line = assert(debug.getinfo(1, 'l')).currentline + 1
    local err = failure(function() opts.check_json('{"name": 1}', 'my.Opts', 'opts.json') end)
    assert.equal(
      err,
      ('spec/luacats_spec.lua:%d: opts.json: .name: expected string, got 1'):format(line)
    )
  end)

  it('reports text that is not JSON, or no text, like a mismatch', function()
    local line = assert(debug.getinfo(1, 'l')).currentline + 1
    local err = failure(function() opts.check_json('{x', 'my.Opts') end)
    assert.equal(
      err,
      ('spec/luacats_spec.lua:%d: my.Opts: invalid JSON: Expected object key string but found invalid token at character 2'):format(
        line
      )
    )
    assert.contains(
      failure(function() opts.check_json(nil, 'my.Opts', 'gh output') end),
      'gh output: expected JSON text, got nil'
    )
  end)

  it('decodes a JSON list and checks each item, reporting a null item', function()
    assert.deep_equal(opts.check_json_list('[{"name": "a"}]', 'my.Opts'), { { name = 'a' } })
    assert.contains(
      failure(
        function() opts.check_json_list('[{"name": "a"}, null, {"name": "c"}]', 'my.Opts') end
      ),
      'my.Opts[]: [2]: expected my.Opts, got nil'
    )
    assert.contains(
      failure(function() opts.check_json_list('[', 'my.Opts') end),
      'my.Opts[]: invalid JSON: '
    )
  end)

  it('names an unknown class at a list check', function()
    local line = assert(debug.getinfo(1, 'l')).currentline + 1
    local err = failure(function() opts.check_list({}, 'my.Nope') end)
    assert.equal(
      err,
      ("spec/luacats_spec.lua:%d: unknown class or alias 'my.Nope': run `nvl build` after adding a check"):format(
        line
      )
    )
  end)

  it('reports a value that is not a table at all', function()
    local err = failure(function() opts.check('x', 'my.Opts') end)
    assert.contains(err, 'my.Opts: expected my.Opts, got "x"')
  end)

  it('checks the primitive types', function()
    local t = types_of {
      '---@class my.All',
      '---@field s string',
      '---@field n number',
      '---@field i integer',
      '---@field b boolean',
      '---@field f function',
      '---@field fn fun(x: integer): string',
      '---@field t table',
      '---@field a any',
      '---@field u unknown',
      '---@field z nil',
    }
    local good =
      { s = '', n = 1.5, i = 2, b = false, f = print, fn = print, t = {}, a = 1, u = 'x' }
    assert.ok(rawequal(t.check(good, 'my.All'), good))
    local expected = {
      s = '.s: expected string, got 1',
      n = '.n: expected number, got "1"',
      i = '.i: expected integer, got 1.5',
      b = '.b: expected boolean, got 0',
      f = '.f: expected function, got table',
      fn = '.fn: expected function, got "f"',
      t = '.t: expected table, got 1',
      z = '.z: expected nil, got 1',
    }
    for field, bad in pairs { s = 1, n = '1', i = 1.5, b = 0, f = {}, fn = 'f', t = 1, z = 1 } do
      local value = vim.deepcopy(good)
      value[field] = bad
      assert.contains(failure(function() t.check(value, 'my.All') end), expected[field])
    end
  end)

  it('accepts nil for an optional field, a `?` type, or a union with nil', function()
    local t = types_of {
      '---@class my.Maybe',
      '---@field a? string',
      '---@field b string?',
      '---@field c string|nil',
      '---@field d string',
    }
    assert.ok(t.check({ d = '' }, 'my.Maybe'))
    assert.contains(failure(function() t.check({}, 'my.Maybe') end), '.d: expected string, got nil')
  end)

  it('checks literal types and unions of them, in the words of the annotation', function()
    local t = types_of {
      '---@class my.Lit',
      "---@field mode 'n'|'v' | \"x\"",
      '---@field on true',
      '---@field level 1|2',
    }
    assert.ok(t.check({ mode = 'x', on = true, level = 2 }, 'my.Lit'))
    local err = failure(function() t.check({ mode = 'i', on = false, level = 3 }, 'my.Lit') end)
    assert.contains(err, ".mode: expected 'n'|'v'|'x', got \"i\"")
    assert.contains(err, '.on: expected true, got false')
    assert.contains(err, '.level: expected 1|2, got 3')
  end)

  it('names the whole union when no alternative has the type of the value', function()
    local t = types_of { '---@class my.Width', "---@field width 'auto'|integer" }
    assert.contains(
      failure(function() t.check({ width = 'wide' }, 'my.Width') end),
      '.width: expected \'auto\'|integer, got "wide"'
    )
  end)

  it('checks a function type without reading the types it names', function()
    local t = types_of { '---@class my.Hook', '---@field run fun(x: T): other.Thing<T> called' }
    assert.ok(t.check({ run = print }, 'my.Hook'))
    assert.contains(
      failure(function() t.check({ run = 1 }, 'my.Hook') end),
      '.run: expected function, got 1'
    )
  end)

  it('checks arrays, maps, tuples, and table shapes', function()
    local t = types_of {
      '---@class my.Shapes',
      '---@field list string[]',
      '---@field grid integer[][]',
      '---@field map table<string, integer>',
      '---@field pair [string, integer]',
      '---@field point { x: number, y?: number }',
    }
    local good = {
      list = { 'a' },
      grid = { { 1 }, {} },
      map = { a = 1 },
      pair = { 'a', 1 },
      point = { x = 1 },
    }
    assert.ok(t.check(good, 'my.Shapes'))
    local err = failure(function()
      t.check({
        list = { 1 },
        grid = { { 'x' } },
        map = { a = 'b', [2] = 1 },
        pair = { 1, 1, 3 },
        point = { y = 1 },
      }, 'my.Shapes')
    end)
    assert.contains(err, '.list[1]: expected string, got 1')
    assert.contains(err, '.grid[1][1]: expected integer, got "x"')
    assert.contains(err, '.map.a: expected integer, got "b"')
    assert.contains(err, '.map[2]: key expected string, got 2')
    assert.contains(err, '.pair[1]: expected string, got 1')
    assert.contains(err, '.pair[3]: unexpected key')
    assert.contains(err, '.point.x: expected number, got nil')
  end)

  it('checks a Readonly type like the type inside it', function()
    local m = types_of { '--- @class C', '--- @field list Readonly<string[]>' }
    assert.deep_equal(m.check({ list = { 'a' } }, 'C'), { list = { 'a' } })
    failure(function() m.check({ list = { 1 } }, 'C') end)
  end)

  it('checks fields whose types are other classes, including the class itself', function()
    local t = types_of {
      '---@class my.Node',
      '---@field value integer',
      '---@field next? my.Node',
      '',
      '---@class my.List',
      '---@field head my.Node',
    }
    assert.ok(t.check({ head = { value = 1, next = { value = 2 } } }, 'my.List'))
    local err = failure(
      function() t.check({ head = { value = 1, next = { value = 'x' } } }, 'my.List') end
    )
    assert.contains(err, '.head.next.value: expected integer, got "x"')
  end)

  it('reports the problems of the one alternative that takes the value', function()
    local t = types_of {
      '---@class my.Circle',
      '---@field radius number',
      '',
      '---@class my.Shape',
      '---@field shape my.Circle|string',
    }
    assert.ok(t.check({ shape = 'square' }, 'my.Shape'))
    assert.contains(
      failure(function() t.check({ shape = { radius = 'x' } }, 'my.Shape') end),
      '.shape.radius: expected number, got "x"'
    )
    assert.contains(
      failure(function() t.check({ shape = 1 }, 'my.Shape') end),
      '.shape: expected my.Circle|string, got 1'
    )
  end)

  it('rejects unknown keys only in an exact class', function()
    local t = types_of {
      '---@class (exact) my.Exact',
      '---@field name string',
      '',
      '---@class my.Open',
      '---@field name string',
    }
    assert.ok(t.check({ name = '', extra = 1 }, 'my.Open'))
    assert.contains(
      failure(function() t.check({ name = '', extra = 1 }, 'my.Exact') end),
      'my.Exact: .extra: unexpected key'
    )
  end)

  it(
    "checks the fields a class inherits, and an exact child accepts its parents' fields",
    function()
      local t = types_of {
        '---@class my.Base',
        '---@field id integer',
        '',
        '---@class my.Named',
        '---@field name string',
        '',
        '---@class (exact) my.Item : my.Base, my.Named',
        '---@field price number',
      }
      assert.ok(t.check({ id = 1, name = 'a', price = 2 }, 'my.Item'))
      local err = failure(function() t.check({ id = 'x', price = 2, other = 1 }, 'my.Item') end)
      assert.contains(err, '.id: expected integer, got "x"')
      assert.contains(err, '.name: expected string, got nil')
      assert.contains(err, '.other: unexpected key')
    end
  )

  it('checks one-line aliases and aliases written as a list of alternatives', function()
    local t = types_of {
      "---@alias my.Mode 'n'|'v'",
      '',
      '---@alias my.Level',
      "---| 'low' # the quiet one",
      "---|>'high'",
      '---| integer',
      '',
      '---@class my.Uses',
      '---@field mode my.Mode',
      '---@field level my.Level',
    }
    assert.ok(t.check({ mode = 'v', level = 'high' }, 'my.Uses'))
    assert.ok(t.check({ mode = 'n', level = 3 }, 'my.Uses'))
    assert.ok(t.check('low', 'my.Level'))
    local err = failure(function() t.check({ mode = 'x', level = 'mid' }, 'my.Uses') end)
    assert.contains(err, ".mode: expected 'n'|'v', got \"x\"")
    assert.contains(err, ".level: expected 'low'|'high'|integer, got \"mid\"")
    assert.contains(
      failure(function() t.check('x', 'my.Mode') end),
      "my.Mode: expected 'n'|'v', got \"x\""
    )
  end)

  it('picks the alternative of a union of tables whose literal fields the value has', function()
    local t = types_of {
      '---@class (exact) my.Circle',
      "---@field kind 'circle'",
      '---@field r number',
      '',
      '---@class (exact) my.Square',
      "---@field kind 'square'",
      '---@field side number',
      '',
      '---@alias my.Shape my.Circle|my.Square',
      '',
      '---@class my.Drawing',
      '---@field shapes my.Shape[]',
    }
    assert.ok(t.check({ kind = 'square', side = 2 }, 'my.Shape'))
    assert.contains(
      failure(function() t.check({ kind = 'square', r = 2 }, 'my.Shape') end),
      'my.Shape: 2 problems:\n  .r: unexpected key\n  .side: expected number, got nil'
    )
    assert.contains(
      failure(
        function() t.check({ shapes = { { kind = 'circle', r = 'big' } } }, 'my.Drawing') end
      ),
      '.shapes[1].r: expected number, got "big"'
    )
    assert.contains(
      failure(function() t.check({ kind = 'hexagon' }, 'my.Shape') end),
      'my.Shape: expected my.Circle|my.Square, got table'
    )
  end)

  it('checks the keys and values of an index field', function()
    local t = types_of {
      '---@class my.Counts',
      '---@field total integer',
      '---@field [string] integer',
    }
    assert.ok(t.check({ total = 2, a = 1, b = 1 }, 'my.Counts'))
    local err = failure(function() t.check({ total = 2, a = 'x', [1] = 1 }, 'my.Counts') end)
    assert.contains(err, '.a: expected integer, got "x"')
    assert.contains(err, '[1]: key expected string, got 1')
  end)

  it('reads both comment spellings, access modifiers, and descriptions after a type', function()
    local t = types_of {
      '--- @class my.Styled',
      '--- @field private id integer the id',
      '---@field public name string|nil # the name',
      '---@field ["quoted key"] boolean',
      '--- @field kind "a"|"b" which kind',
    }
    assert.ok(t.check({ id = 1, ['quoted key'] = true, kind = 'a' }, 'my.Styled'))
    assert.contains(
      failure(function() t.check({ id = 1, kind = 'a' }, 'my.Styled') end),
      '["quoted key"]: expected boolean, got nil'
    )
  end)

  it('checks fields named after Lua keywords', function()
    local t = types_of {
      '---@class my.Span',
      '---@field start integer',
      '---@field end integer',
      '---@field function? string',
    }
    assert.ok(t.check({ start = 1, ['end'] = 2 }, 'my.Span'))
    assert.contains(
      failure(function() t.check({ start = 1, ['end'] = 'x' }, 'my.Span') end),
      '.end: expected integer, got "x"'
    )
  end)

  it('merges the fields of a class declared in two files', function()
    local t = types {
      ['my/a.lua'] = '---@class my.Split\n---@field a string\nlocal A = {}\n',
      ['my/b.lua'] = '---@class my.Split\n---@field b integer\nlocal B = {}\n',
    }
    local err = failure(function() t.check({}, 'my.Split') end)
    assert.contains(err, '.a: expected string, got nil')
    assert.contains(err, '.b: expected integer, got nil')
  end)

  it('reads annotations only from lines that start with a comment', function()
    local t = types_of { "local s = '---@class my.InQuotes'" }
    assert.contains(
      failure(function() t.check({}, 'my.InQuotes') end),
      "unknown class or alias 'my.InQuotes'"
    )
  end)

  it('attaches fields only to the class in the same comment block', function()
    local t = types_of {
      '---@class my.Short',
      '---@field a string',
      'local Short = {}',
      '---@field b string',
    }
    assert.ok(t.check({ a = '' }, 'my.Short'))
  end)

  it('names an unknown class at the call', function()
    local line = assert(debug.getinfo(1, 'l')).currentline + 1
    local err = failure(function() opts.check({}, 'my.Nope') end)
    assert.equal(
      err,
      ("spec/luacats_spec.lua:%d: unknown class or alias 'my.Nope': run `nvl build` after adding a check"):format(
        line
      )
    )
  end)

  it('names the field and where it is declared when its type cannot be checked', function()
    local t = types_of {
      '---@class my.Box<T>',
      '---@field value T',
      '',
      '---@class my.Bad',
      '---@field inner my.Missing',
      '',
      '---@class my.Typo',
      '---@field a string|',
    }
    assert.deep_equal(t.problems, {
      ['my.Bad'] = "my/types.lua:5: field 'inner' of my.Bad: unknown type 'my.Missing'",
      ['my.Box'] = 'my/types.lua:1: my.Box is generic, and generic classes cannot be checked',
      ['my.Typo'] = "my/types.lua:8: field 'a' of my.Typo: cannot read type 'string|': expected a type after '|'",
    })
  end)

  it('writes each class as the combinator calls that make its checker', function()
    local sources = {
      {
        path = 'my/types.lua',
        src = table.concat({
          '---@class (exact) my.Opts',
          "---@field mode? 'n'|'v'",
          '---@field ["end"] my.Opts',
        }, '\n'),
      },
    }
    local src = code.source(annotations.scan(sources), { 'my.Opts' })
    assert.contains(
      src,
      table.concat({
        'entries["my.Opts"] = t.record("my.Opts", {',
        '  ["end"] = t.ref "my.Opts",',
        '  mode = t.optional(t.union(t.literal "n", t.literal "v")),',
        '}, { exact = true })',
      }, '\n')
    )
  end)

  describe('refine', function()
    it('checks a refined alias against its type, then against its predicate', function()
      local t = refined_types_of({
        '---@alias my.Opacity number',
        '---@class (exact) my.Opts',
        '---@field opacity? my.Opacity',
      }, { 'my.Opacity' })
      t.refine(
        'my.Opacity',
        function(v) return type(v) == 'number' and v >= 0 and v <= 1 end,
        'a number in 0..1'
      )
      assert.ok(t.check({ opacity = 0.5 }, 'my.Opts'))
      assert.contains(
        failure(function() t.check({ opacity = 'x' }, 'my.Opts') end),
        '.opacity: expected number, got "x"'
      )
      assert.contains(
        failure(function() t.check({ opacity = 2 }, 'my.Opts') end),
        '.opacity: expected a number in 0..1, got 2'
      )
    end)

    it('lets the predicate of a refined class decide, without checking its fields', function()
      local t = refined_types_of({
        '---@class my.Handle',
        '---@field _ptr my.Unknowable',
        '---@class (exact) my.Opts',
        '---@field handle my.Handle',
      }, { 'my.Handle' })
      local Handle = {}
      t.refine('my.Handle', function(v) return getmetatable(v) == Handle end, 'a handle')
      assert.ok(t.check({ handle = setmetatable({}, Handle) }, 'my.Opts'))
      assert.contains(
        failure(function() t.check({ handle = {} }, 'my.Opts') end),
        '.handle: expected a handle, got table'
      )
      assert.deep_equal(t.problems, {})
    end)

    it('names what a refined key accepts', function()
      local t = refined_types_of({
        '---@alias my.Name string',
        '---@alias my.Names table<my.Name, true>',
      }, { 'my.Name' })
      t.refine('my.Name', function(v) return v ~= '' end, 'a non-empty name')
      assert.ok(t.check({ a = true }, 'my.Names'))
      assert.contains(
        failure(function() t.check({ [''] = true }, 'my.Names') end),
        '[""]: key expected a non-empty name, got ""'
      )
    end)

    it('fails a check of a refined name whose predicate was never given', function()
      local t = refined_types_of({ '---@alias my.Opacity number' }, { 'my.Opacity' })
      assert.contains(
        failure(function() t.check(1, 'my.Opacity') end),
        "my.Opacity is refined, but types.refine('my.Opacity', ...) has not run"
      )
    end)
  end)
end)
