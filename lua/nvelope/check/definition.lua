local T = require 'nvelope.check.types'
local hover = require 'nvelope.check.hover'
local nodes = require 'nvelope.parser.nodes'
local relate = require 'nvelope.check.relate'
local visit = require 'nvelope.parser.visit'

--- Says where the name at a place in the code is defined.
local M = {}

--- @class nvelope.check.FieldUse
--- @field object Node what has the field: `box` in `box.name`, or the table in `{ name = 1 }`
--- @field value Node what stands for the field's value: `box.name`, or the key

--- @param node Node?
--- @param at integer
--- @return boolean
local function holds(node, at) return node ~= nil and node.start <= at and at <= node.stop end

--- Each name in the code that is the name of a field.
--- @param chunk Chunk
--- @return table<NameExpr, nvelope.check.FieldUse>
function M.field_uses(chunk)
  local out = {} --- @type table<NameExpr, nvelope.check.FieldUse>
  visit(chunk, {
    OperatorExpr = function(node)
      if not nodes.is_index(node) or node.op == '[' or node.op == '?.[' then return end
      if node.right.kind == 'NameExpr' then
        out[node.right] = { object = node.left, value = node }
      end
    end,
    TableExpr = function(node)
      for _, field in ipairs(node.fields) do
        if field.style == 'named' then out[field.key] = { object = node, value = field.key } end
      end
    end,
  })
  return out
end

--- @param chunk Chunk
--- @param at integer
--- @return NameExpr?
function M.name_at(chunk, at)
  local found --- @type NameExpr?
  visit(chunk, {
    NameExpr = function(node)
      if holds(node, at) then found = node end
    end,
  })
  return found
end

--- The call whose first argument is the string at the cursor.
--- @param chunk Chunk
--- @param at integer
--- @return Node? call
--- @return string? text
local function call_at(chunk, at)
  local call, text --- @type Node?, string?
  visit(chunk, {
    OperatorExpr = function(node)
      local first = node.arguments and node.arguments[1]
      if holds(first, at) and nodes.string_value(first) then
        call, text = node, nodes.string_value(first)
      end
    end,
  })
  return call, text
end

--- The type that a comment names at the cursor.
--- @param program nvelope.check.Program
--- @param path string
--- @param at integer
--- @return string?
local function type_in_comment(program, path, at)
  for _, comment in ipairs(program:docs(path).comments) do
    if comment.start <= at and at <= comment.stop then
      local src = program:text(path)
      local start = at
      while start > comment.start and src:find('^[%w_.]', start - 1) do
        start = start - 1
      end
      return src:match('^[%w_.]*[%w_]', start)
    end
  end
  return nil
end

--- @param path string
--- @param node Node
--- @return nvelope.check.Origin
local function origin_of(path, node)
  return { path = path, line = node.line, column = node.column }
end

--- Where the field `name` of a value is defined, as the code of `file` sees it.
--- @param flow nvelope.check.Flow
--- @param file nvelope.check.File
--- @param object nvelope.check.Type
--- @param name string
--- @return nvelope.check.Origin[]
function M.field_origins(flow, file, object, name)
  local out = {} --- @type nvelope.check.Origin[]
  flow:alone(function()
    flow.file = file
    out = relate.origins(T.non_nil(object), name)
  end)
  return out
end

--- Where a value of a type comes from: the body of a function, or a class.
--- @param program nvelope.check.Program
--- @param t nvelope.check.Type?
--- @return nvelope.check.Origin[]
local function type_origins(program, t)
  t = t and T.force(T.non_nil(t))
  if not t then return {} end
  if t.k == 'fn' and t.file and t.node then return { origin_of(t.file.path, t.node) } end
  return t.k == 'class' and program:type_origins(t.decl.name) or {}
end

--- @param program nvelope.check.Program
--- @param path string below the root of the project
--- @param at integer a byte of its text
--- @return nvelope.check.Origin[]
function M.at(program, path, at)
  local full = vim.fs.joinpath(program.root, path)
  local named = type_in_comment(program, full, at)
  if named then return program:type_origins(named) end
  local tree = program:tree(full)
  local call, module_name = call_at(tree.chunk, at)
  if call and module_name then
    local _, file = hover.read(program, path)
    local module = file.operations[call] == 'require' and program:find_module(module_name)
    return module and { { path = module, line = 1, column = 1 } } or {}
  end
  local name = M.name_at(tree.chunk, at)
  if not name then return {} end
  local use = M.field_uses(tree.chunk)[name]
  if use then
    local flow, file = hover.read(program, path)
    local object = file.names[use.object]
    if not object then return {} end
    local out = M.field_origins(flow, file, object, name.name.text)
    return #out > 0 and out or type_origins(program, file.names[use.value])
  end
  local binding = tree.scope.binding_of[name]
  if binding and binding.declaration then return { origin_of(full, binding.declaration) } end
  local _, file = hover.read(program, path)
  -- Nothing declares `self`, so its class is the next best place.
  if binding then return type_origins(program, file.names[name]) end
  return file.names[name] and program:origins(name.name.text) or {}
end

return M
