local parser = require 'nvelope.parser'
local syntax = require 'nvelope.transform.syntax'

--- @type table<string, integer>
local MODULE_ARG = { ['pcall'] = 2, ['xpcall'] = 3 }

--- @type table<string, boolean>
local GLOBALS = { ['require'] = true, ['pcall'] = true, ['xpcall'] = true }

--- @param tree nvelope.transform.Tree
--- @param node NameExpr
--- @return boolean
local function is_allowed_global(tree, node)
  local call, callee = syntax.plain_call(tree:parent(node))
  if not call then return false end
  if call.left == node then return true end
  if node.name.text ~= 'require' or (callee ~= 'pcall' and callee ~= 'xpcall') then return false end
  return (call.arguments --[[@as Expression[] ]])[1] == node
end

--- @param tree nvelope.transform.Tree
--- @return boolean
local function shadows_globals(tree)
  local shadowed = false
  parser.visit(tree.chunk, {
    NameExpr = function(node)
      if not GLOBALS[node.name.text] or is_allowed_global(tree, node) then return nil end
      shadowed = true
      return 'stop'
    end,
  })
  return shadowed
end

--- @param tree nvelope.transform.Tree
--- @param node Node?
--- @return string?
local function string_value(tree, node)
  if not node or node.kind ~= 'StringExpr' then return nil end
  local known, value = tree:literal(node)
  if not known or type(value) ~= 'string' then return nil end
  return value
end

--- @param tree nvelope.transform.Tree
--- @return nvelope.transform.Tree
return function(tree)
  if shadows_globals(tree) then return tree end

  local keys_by_id, link = tree.build.keys_by_id, tree.build.link
  --- @type nvelope.transform.Replacement[]
  local replacements = {}
  --- @type table<string, true>
  local links = {}

  parser.visit(tree.chunk, {
    OperatorExpr = function(node)
      local call, callee = syntax.plain_call(node)
      if not call then return nil end
      local args = call.arguments --[[@as Expression[] ]]

      if callee == 'require' then
        local module = #args == 1 and string_value(tree, args[1])
        local key = module and keys_by_id[module]
        if key then
          links[module] = true
          replacements[#replacements + 1] = { node = call, text = link(key, ('%q'):format(module)) }
        end
        return nil
      end

      if callee ~= 'pcall' and callee ~= 'xpcall' then return nil end
      local module = string_value(
        tree,
        args[
          MODULE_ARG[
            callee --[[@as string]]
          ]
        ]
      )
      local key = module and keys_by_id[module]
      if syntax.name_of(args[1]) == 'require' and key then
        links[module] = true
        replacements[#replacements + 1] = {
          node = args[1] --[[@as Expression]],
          text = ('function(...) return %s end'):format(link(key, '...')),
        }
      end
      return nil
    end,
  })

  local linked = tree:replace(replacements)
  linked.links = links
  return linked
end
