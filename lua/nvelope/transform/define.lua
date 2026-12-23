local nodes = require 'nvelope.parser.nodes'
local parser = require 'nvelope.parser'

--- @type table<string, boolean>
local NAMES_A_FIELD = { ['.'] = true, ['?.'] = true, [':'] = true, ['?.:'] = true }

--- @type table<string, boolean>
local NEEDS_PARENS_ON_LEFT = { ['.'] = true, ['['] = true, [':'] = true }

--- @param node Node?
--- @return boolean
local function indexes_or_calls(node)
  if not node or node.kind ~= 'OperatorExpr' then return false end
  local operator = node
  return operator.arguments ~= nil
    or NEEDS_PARENS_ON_LEFT[operator.op --[[@as string]] or ''] == true
end

--- @param tree nvelope.transform.Tree
--- @param node Node
--- @return boolean
local function is_field_or_label_name(tree, node)
  local parent = tree:parent(node)
  if not parent then return false end
  if parent.kind == 'OperatorExpr' then
    local operator = parent
    return NAMES_A_FIELD[operator.op --[[@as string]] or ''] == true and operator.right == node
  end
  if parent.kind == 'TableField' then
    local field = parent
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
  while parent and nodes.dotted(parent) and (parent --[[@as OperatorExpr]]).left == node do
    if define[nodes.dotted(parent) or ''] then return true end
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
--- @return string?
local function replacement(tree, node)
  local key, root = nodes.dotted(node)
  local value = key and tree.build.define[key]
  if not value then return nil end
  if tree:requires().scope.binding_of[root] then return nil end
  if is_field_or_label_name(tree, node) or inside_longer_key(tree, node) then return nil end

  if tree:is_assignment_target(node) then
    error(('nvl: %s assigns to %s, which --define replaces'):format(tree.path, key), 0)
  end
  if in_prefix_position(tree, node) then return '(' .. value .. ')' end
  return value
end

--- @param tree nvelope.transform.Tree
--- @return nvelope.transform.Tree
return function(tree)
  if not next(tree.build.define) then return tree end

  --- @type nvelope.transform.Replacement[]
  local replacements = {}
  --- @param node Node
  local function consider(node)
    local text = replacement(tree, node)
    if text then replacements[#replacements + 1] = { node = node, text = text } end
  end
  parser.visit(tree.chunk, { NameExpr = consider, OperatorExpr = consider })

  return tree:replace(replacements)
end
