local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local M = require 'nvelope.parser'

---@param node NameExpr?
---@return string?
local function at(node) return node and ('%d:%d'):format(node.line, node.column) end

---@param source string
---@return table[]
local function bindings(source)
  return vim.tbl_map(
    function(binding)
      return {
        name = binding.name,
        declared = at(binding.declaration),
        reads = vim.tbl_map(at, binding.reads),
        writes = vim.tbl_map(at, binding.writes),
      }
    end,
    M.scope(M.parse(source).ast).bindings
  )
end

---@param source string
---@return string[]
local function globals(source)
  return vim.tbl_map(
    function(node) return node.name.text .. '@' .. at(node) end,
    M.scope(M.parse(source).ast).globals
  )
end

describe('scope', function()
  it(
    'resolves a read to the local that it names',
    function()
      assert.deep_equal(bindings 'local x = 1\nreturn x', {
        { name = 'x', declared = '1:7', reads = { '2:8' }, writes = {} },
      })
    end
  )

  it(
    'resolves the values of a local before its names, so an inner local can read the outer one',
    function()
      assert.deep_equal(bindings 'local x = 1\ndo local x = x + 1 return x end\nreturn x', {
        { name = 'x', declared = '1:7', reads = { '2:14', '3:8' }, writes = {} },
        { name = 'x', declared = '2:10', reads = { '2:27' }, writes = {} },
      })
    end
  )

  it('records assignment targets as writes, and names with no local as globals', function()
    local source = 'local x\nx = 1\nx, y = 2, y'
    assert.deep_equal(bindings(source), {
      { name = 'x', declared = '1:7', reads = {}, writes = { '2:1', '3:1' } },
    })
    assert.deep_equal(globals(source), { 'y@3:4', 'y@3:11' })
  end)

  it(
    'records the target of a compound assignment as both a read and a write',
    function()
      assert.deep_equal(bindings 'local n = 0\nn += 1', {
        { name = 'n', declared = '1:7', reads = { '2:1' }, writes = { '2:1' } },
      })
    end
  )

  it(
    'lets a local function call itself, and scopes its parameters to its body',
    function()
      assert.deep_equal(bindings 'local function f(a, ...) return f(a) end\nreturn a', {
        { name = 'f', declared = '1:16', reads = { '1:33' }, writes = {} },
        { name = 'a', declared = '1:18', reads = { '1:35' }, writes = {} },
      })
    end
  )

  it('does not treat field names, named table keys, or labels as variables', function()
    local source = 'local a = {}\nreturn a.b, a:c(), { d = 1 }, a?.e, a?.:f()\ngoto done\n::done::'
    assert.deep_equal(globals(source), {})
    assert.equal(#assert(bindings(source)[1]).reads, 4)
  end)

  it(
    'gives a method an implicit self, and counts a function statement as a write to its name',
    function()
      assert.deep_equal(
        bindings 'local t = {}\nfunction t:m() return self end\nlocal g\nfunction g() end',
        {
          { name = 't', declared = '1:7', reads = { '2:10' }, writes = {} },
          { name = 'self', reads = { '2:23' }, writes = {} },
          { name = 'g', declared = '3:7', reads = {}, writes = { '4:10' } },
        }
      )
    end
  )

  it('scopes loop variables to the loop body, after the loop expressions', function()
    local source =
      'local i = 10\nfor i = i, 20 do return i end\nfor k, v in pairs(k) do return k, v end'
    assert.deep_equal(bindings(source), {
      { name = 'i', declared = '1:7', reads = { '2:9' }, writes = {} },
      { name = 'i', declared = '2:5', reads = { '2:25' }, writes = {} },
      { name = 'k', declared = '3:5', reads = { '3:32' }, writes = {} },
      { name = 'v', declared = '3:8', reads = { '3:35' }, writes = {} },
    })
    assert.deep_equal(globals(source), { 'pairs@3:13', 'k@3:19' })
  end)

  it(
    "lets a repeat loop's condition read the locals of its body",
    function()
      assert.deep_equal(bindings 'repeat local done = true until done', {
        { name = 'done', declared = '1:14', reads = { '1:32' }, writes = {} },
      })
    end
  )

  it('scopes arrow function parameters to the arrow body', function()
    local source = 'return x -> x, |a, b| -> a + b, || -> do return y end, x'
    assert.deep_equal(bindings(source), {
      { name = 'x', declared = '1:8', reads = { '1:13' }, writes = {} },
      { name = 'a', declared = '1:17', reads = { '1:26' }, writes = {} },
      { name = 'b', declared = '1:20', reads = { '1:30' }, writes = {} },
    })
    assert.deep_equal(globals(source), { 'y@1:49', 'x@1:56' })
  end)

  it('maps the declaration, each read, and each write of a binding to that binding', function()
    local chunk = M.parse('local x = 1\nx = x').ast
    local scope = M.scope(chunk)
    local binding = assert(scope.bindings[1])
    local assignment = chunk.body.body[2] --[[@as AssignStmt]]
    assert.equal(scope.binding_of[assert(binding.declaration)], binding)
    assert.equal(
      scope.binding_of[
        assignment.targets[1] --[[@as NameExpr]]
      ],
      binding
    )
    assert.equal(
      scope.binding_of[
        assignment.values[1] --[[@as NameExpr]]
      ],
      binding
    )
  end)

  it(
    'reads the callee of a ?. call written with a string or table argument',
    function() assert.deep_equal(globals 'return a?."s", b?.{}', { 'a@1:8', 'b@1:16' }) end
  )
end)
