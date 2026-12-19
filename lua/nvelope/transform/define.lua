local parser = require 'nvelope.parser'

--- @type table<string, boolean>
local NAMES_A_FIELD = { ['.'] = true, ['?.'] = true, [':'] = true, ['?.:'] = true }

--- @type table<string, boolean>
local NEEDS_PARENS_ON_LEFT = { ['.'] = true, ['['] = true, [':'] = true }

--- @param node Node?
--- @return boolean
local function indexes_or_calls(node)
  if not node or node.kind ~= 'OperatorExpr' then return false end
  local operator = node --[[@as OperatorExpr]]
  return operator.arguments ~= nil
    or NEEDS_PARENS_ON_LEFT[
      operator.op --[[@as string]] or ''
    ] == true
end

--- @param node Node?
--- @return string?
local function key_of(node)
  if not node then return nil end
  if node.kind == 'NameExpr' then
    return (node --[[@as NameExpr]]).name.text
  end
  if node.kind ~= 'OperatorExpr' then return nil end
  local operator = node --[[@as OperatorExpr]]
  if operator.op ~= '.' or operator.arguments then return nil end
  local base = key_of(operator.left)
  local field = operator.right
  if not base or not field or field.kind ~= 'NameExpr' then return nil end
  return base .. '.' .. (field --[[@as NameExpr]]).name.text
end

--- @param tree nvelope.transform.Tree
--- @param node Node
--- @return boolean
local function is_field_or_label_name(tree, node)
  local parent = tree:parent(node)
  if not parent then return false end
  if parent.kind == 'OperatorExpr' then
    local operator = parent --[[@as OperatorExpr]]
    return NAMES_A_FIELD[
      operator.op --[[@as string]] or ''
    ] == true and operator.right == node
  end
  if parent.kind == 'TableField' then
    local field = parent --[[@as TableField]]
    return field.style == 'named' and field.key == node
  end
  return parent.kind == 'LabelStmt' or parent.kind == 'GotoStmt'
end

--- @param tree nvelope.transform.Tree
--- @param node Node
--- @return boolean
local function inside_longer_key(tree, node)
  local define = tree.build.define
  local parent = tree:parent(node)
  while
    parent
    and key_of(parent)
    and (parent --[[@as OperatorExpr]]).left == node
  do
    if define[key_of(parent) or ''] then return true end
    node, parent = parent, tree:parent(parent)
  end
  return false
end

--- @param tree nvelope.transform.Tree
--- @param node Node
--- @return boolean
local function in_prefix_position(tree, node)
  local parent = tree:parent(node)
  return indexes_or_calls(parent) and (parent --[[@as OperatorExpr]]).left == node
end

--- @param tree nvelope.transform.Tree
--- @param node Node
--- @param declared table<string, boolean>
--- @return string?
local function replacement(tree, node, declared)
  local key = key_of(node)
  if not key then return nil end
  local value = tree.build.define[key]
  if not value then return nil end
  if declared[key:match '^[^.]+'] then return nil end
  if is_field_or_label_name(tree, node) or inside_longer_key(tree, node) then return nil end

  if tree:is_assignment_target(node) then
    error(('nvl: %s assigns to %s, which --define replaces'):format(tree.path, key), 0)
  end
  if in_prefix_position(tree, node) then return '(' .. value .. ')' end
  return value
end

--- @param chunk Chunk
--- @return table<string, boolean>
local function names_declared_anywhere(chunk)
  local declared = {}
  --- @param names NameExpr[]
  local function declare(names)
    for _, name in ipairs(names) do
      declared[name.name.text] = true
    end
  end
  parser.visit(chunk, {
    LocalStmt = function(node) declare(node.names) end,
    LocalFunctionStmt = function(node) declare { node.name } end,
    FunctionBody = function(node) declare(node.params) end,
    ArrowFunctionExpr = function(node) declare(node.params) end,
    NumericForStmt = function(node) declare { node.name } end,
    GenericForStmt = function(node) declare(node.names) end,
  })
  return declared
end

--- @param tree nvelope.transform.Tree
--- @return nvelope.transform.Tree
return function(tree)
  if not next(tree.build.define) then return tree end
  local declared = names_declared_anywhere(tree.chunk)

  --- @type nvelope.transform.Replacement[]
  local replacements = {}
  --- @param node Node
  local function consider(node)
    local text = replacement(tree, node, declared)
    if text then replacements[#replacements + 1] = { node = node, text = text } end
  end
  parser.visit(tree.chunk, { NameExpr = consider, OperatorExpr = consider })

  return tree:replace(replacements)
end
