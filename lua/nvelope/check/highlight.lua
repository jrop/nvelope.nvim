local T = require 'nvelope.check.types'
local definition = require 'nvelope.check.definition'
local hover = require 'nvelope.check.hover'
local visit = require 'nvelope.parser.visit'

--- Finds the other places in a file that use the variable or the field at the cursor.
local M = {}

--- @class nvelope.check.Highlight
--- @field node NameExpr
--- @field is_write boolean

--- The names that a statement or a table gives a value.
--- @param tree nvelope.check.Tree
--- @return table<Node, true>
local function written_names(tree)
  local out = {} --- @type table<Node, true>
  for _, binding in ipairs(tree.scope.bindings) do
    if binding.declaration then out[binding.declaration] = true end
  end
  --- @param target Node
  local function write(target)
    out[target.kind == 'OperatorExpr' and target.right or target] = true
  end
  visit(tree.chunk, {
    AssignStmt = function(node)
      for _, target in ipairs(node.targets) do
        write(target)
      end
    end,
    CompoundAssignStmt = function(node) write(node.target) end,
    FunctionStmt = function(node) write(node.target) end,
    TableField = function(node)
      if node.style == 'named' then write(node.key) end
    end,
  })
  return out
end

--- The uses of a field: the ones with the same name that have a definition in common.
--- Two tables can each have a field `size`, so the name alone does not tell.
--- @param program nvelope.check.Program
--- @param path string below the root of the project
--- @param name NameExpr
--- @param uses table<NameExpr, nvelope.check.FieldUse>
--- @return NameExpr[]
local function same_field(program, path, name, uses)
  local flow, file = hover.read(program, path)
  local cached = {} --- @type table<nvelope.check.Type, table<string, true>>
  --- @param use nvelope.check.FieldUse
  --- @return table<string, true>
  local function places(use)
    local object = file.names[use.object]
    if not object then return {} end
    if cached[object] then return cached[object] end
    local out = {} --- @type table<string, true>
    for _, origin in ipairs(definition.field_origins(flow, file, object, name.name.text)) do
      out[('%s:%d:%d'):format(origin.path, origin.line, origin.column)] = true
    end
    -- A type such as `{ x: integer }` in a comment has no place for each field, so the
    -- type itself tells its fields from the others.
    for _, member in ipairs(next(out) and {} or T.members(T.non_nil(object))) do
      if member.k == 'shape' then out['type ' .. member.id] = true end
    end
    cached[object] = out
    return out
  end
  local wanted, out = places(assert(uses[name])), {} --- @type table<string, true>, NameExpr[]
  for other, use in pairs(uses) do
    if other.name.text == name.name.text then
      for place in pairs(places(use)) do
        if wanted[place] then
          out[#out + 1] = other
          break
        end
      end
    end
  end
  return out
end

--- @param program nvelope.check.Program
--- @param path string below the root of the project
--- @param at integer a byte of its text
--- @return nvelope.check.Highlight[] found in source order
function M.at(program, path, at)
  local tree = program:tree(vim.fs.joinpath(program.root, path))
  local name = definition.name_at(tree.chunk, at)
  if not name then return {} end
  local uses, scope = definition.field_uses(tree.chunk), tree.scope
  local binding = scope.binding_of[name]
  local same = {} --- @type NameExpr[]
  if uses[name] then
    same = same_field(program, path, name, uses)
  elseif binding then
    for other, of in pairs(scope.binding_of) do
      if of == binding then same[#same + 1] = other end
    end
  elseif vim.list_contains(scope.globals, name) then
    for _, other in ipairs(scope.globals) do
      if other.name.text == name.name.text then same[#same + 1] = other end
    end
  end
  table.sort(same, function(a, b) return a.start < b.start end)
  local written, out = written_names(tree), {} --- @type table<Node, true>, nvelope.check.Highlight[]
  for i, node in ipairs(same) do
    out[i] = { node = node, is_write = written[node] == true }
  end
  return out
end

return M
