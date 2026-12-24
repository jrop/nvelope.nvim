local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local M = require 'nvelope.parser'
local visit = require 'nvelope.parser.visit'

---@param source string
---@return Chunk
local function parse(source)
  local result = M.parse(source)
  assert.equal(#result.errors, 0, source)
  return result.ast
end

---Record every callback as `<phase> <callback key> <node kind>`, so one list
---shows both which callbacks ran and in what order.
---@param log string[]
---@param kinds string[]
---@return Visitor
local function recorder(log, kinds)
  ---@type table<string, fun(node: Node)>
  local enter, leave = {}, {}
  for _, key in ipairs(kinds) do
    ---@param phase string
    ---@return fun(node: Node)
    local function record(phase)
      return function(node) log[#log + 1] = phase .. ' ' .. key .. ' ' .. node.kind end
    end
    enter[key], leave[key] = record 'enter', record 'leave'
  end
  local visitor = vim.tbl_extend('error', enter, { leave = leave })
  return visitor --[[@as Visitor]]
end

describe('visit', function()
  it('is exported from the top-level module', function() assert.equal(M.visit, visit) end)

  it('enters nodes depth-first in source order', function()
    ---@type string[]
    local kinds = {}
    visit(parse 'local x = a + b', {
      Node = function(node) kinds[#kinds + 1] = node.kind end,
    })
    assert.deep_equal(kinds, {
      'Chunk',
      'Block',
      'LocalStmt',
      'NameExpr',
      'OperatorExpr',
      'NameExpr',
      'NameExpr',
    })
  end)

  it('calls kind callbacks with nodes of that kind', function()
    ---@type string[]
    local names = {}
    visit(parse 'local x = a + b', {
      NameExpr = function(node) names[#names + 1] = node.name.text end,
    })
    assert.deep_equal(names, { 'x', 'a', 'b' })
  end)

  it('nests Node and kind callbacks, with leave callbacks after children', function()
    ---@type string[]
    local log = {}
    visit(parse 'return a', recorder(log, { 'Node', 'ReturnStmt', 'NameExpr' }))
    assert.deep_equal(log, {
      'enter Node Chunk',
      'enter Node Block',
      'enter Node ReturnStmt',
      'enter ReturnStmt ReturnStmt',
      'enter Node NameExpr',
      'enter NameExpr NameExpr',
      'leave NameExpr NameExpr',
      'leave Node NameExpr',
      'leave ReturnStmt ReturnStmt',
      'leave Node ReturnStmt',
      'leave Node Block',
      'leave Node Chunk',
    })
  end)

  it('passes the nearest enclosing node as the parent', function()
    ---@type string[]
    local pairs_seen = {}
    ---@param node Node
    ---@param parent Node?
    local function record(node, parent)
      pairs_seen[#pairs_seen + 1] = (parent and parent.kind or 'nil') .. ' > ' .. node.kind
    end
    visit(parse 'return -a', { Node = record, leave = { OperatorExpr = record } })
    assert.deep_equal(pairs_seen, {
      'nil > Chunk',
      'Chunk > Block',
      'Block > ReturnStmt',
      'ReturnStmt > OperatorExpr',
      'OperatorExpr > NameExpr',
      'ReturnStmt > OperatorExpr',
    })
  end)

  describe('skip', function()
    it('skips the children but still runs every callback for the node', function()
      ---@type string[]
      local log = {}
      local visitor = recorder(log, { 'Node', 'OperatorExpr' })
      local record_binary = visitor.OperatorExpr --[[@as function]]
      visitor.OperatorExpr = function(node)
        record_binary(node)
        return 'skip'
      end
      visit(parse 'return a + b', visitor)
      assert.deep_equal(log, {
        'enter Node Chunk',
        'enter Node Block',
        'enter Node ReturnStmt',
        'enter Node OperatorExpr',
        'enter OperatorExpr OperatorExpr',
        'leave OperatorExpr OperatorExpr',
        'leave Node OperatorExpr',
        'leave Node ReturnStmt',
        'leave Node Block',
        'leave Node Chunk',
      })
    end)

    it('skips from the Node callback while the kind callback still runs', function()
      local entered_kind = false
      local saw_name = false
      visit(parse 'return a + b', {
        Node = function(node)
          if node.kind == 'NameExpr' then saw_name = true end
          if node.kind == 'OperatorExpr' then return 'skip' end
        end,
        OperatorExpr = function() entered_kind = true end,
      })
      assert.ok(entered_kind)
      assert.ok(not saw_name)
    end)

    it('continues with the next sibling', function()
      ---@type string[]
      local names = {}
      visit(parse 'return a + b, c', {
        OperatorExpr = function() return 'skip' end,
        NameExpr = function(node) names[#names + 1] = node.name.text end,
      })
      assert.deep_equal(names, { 'c' })
    end)
  end)

  describe('stop', function()
    it('ends the walk from an enter callback, without leave callbacks', function()
      ---@type string[]
      local log = {}
      local visitor = recorder(log, { 'Node' })
      local record_node = visitor.Node --[[@as function]]
      visitor.Node = function(node)
        record_node(node)
        if node.kind == 'ReturnStmt' then return 'stop' end
      end
      visit(parse 'return a', visitor)
      assert.deep_equal(log, { 'enter Node Chunk', 'enter Node Block', 'enter Node ReturnStmt' })
    end)

    it('skips the kind callback when the Node callback stops', function()
      local entered_kind = false
      visit(parse 'return a', {
        Node = function(node)
          if node.kind == 'NameExpr' then return 'stop' end
        end,
        NameExpr = function() entered_kind = true end,
      })
      assert.ok(not entered_kind)
    end)

    it('ends the walk from a leave callback', function()
      ---@type string[]
      local names = {}
      visit(parse 'return a, b', {
        NameExpr = function(node) names[#names + 1] = node.name.text end,
        leave = { NameExpr = function() return 'stop' end },
      })
      assert.deep_equal(names, { 'a' })
    end)

    it('skips leave.Node when the kind leave callback stops', function()
      local left_node = false
      visit(parse 'return a', {
        leave = {
          NameExpr = function() return 'stop' end,
          Node = function() left_node = true end,
        },
      })
      assert.ok(not left_node)
    end)
  end)

  describe('key checks', function()
    it('rejects an unknown top-level key before walking', function()
      local entered = false
      local ok, err = pcall(visit, parse 'return a', {
        Node = function() entered = true end,
        OperatorExprr = function() end,
      } --[[@as Visitor]])
      assert.ok(not ok)
      assert.contains(tostring(err), "unknown visitor key 'OperatorExprr'")
      assert.ok(not entered)
    end)

    it('rejects an unknown leave key', function()
      local ok, err = pcall(visit, parse 'return a', {
        leave = { leave = function() end },
      } --[[@as Visitor]])
      assert.ok(not ok)
      assert.contains(tostring(err), "unknown visitor key 'leave.leave'")
    end)

    it('reports both kinds of unknown key at the caller', function()
      local chunk = parse 'return a'
      for _, visitor in ipairs { { Bogus = true }, { leave = { Bogus = true } } } do
        local ok, err = pcall(function()
          visit(chunk, visitor --[[@as Visitor]])
        end)
        assert.ok(not ok)
        assert.contains(tostring(err), 'visit_spec.lua:')
      end
    end)
  end)

  it('walks trees deeper than the Lua call stack allows', function()
    local depth = 20000
    local count = 0
    visit(parse('return 1' .. ('+1'):rep(depth)), {
      OperatorExpr = function() count = count + 1 end,
    })
    assert.equal(count, depth)
  end)

  it('accepts a subtree as the root, with no parent', function()
    local statement = parse('return a').body.body[1] --[[@as ReturnStmt]]
    ---@type string[]
    local seen = {}
    visit(statement, {
      Node = function(node, parent)
        seen[#seen + 1] = node.kind .. ':' .. (parent and parent.kind or 'nil')
      end,
    })
    assert.deep_equal(seen, { 'ReturnStmt:nil', 'NameExpr:ReturnStmt' })
  end)
end)
