local parser = require 'nvelope.parser'
local syntax = require 'nvelope.transform.syntax'

--- The position of the module id in a call of each function that can load one.
--- @type table<string, integer>
local MODULE_ARG = { ['require'] = 1, ['pcall'] = 2, ['xpcall'] = 3 }

--- A call that loads a module, such as `require 'a'` or `pcall(require, 'a')`.
--- @class nvelope.transform.RequireCall
--- @field call OperatorExpr
--- @field module? string the module id, when a string literal names it
--- @field passed? Expression set for `pcall` and `xpcall`: the `require` they get

--- @param node Node?
--- @return Node?
local function without_parens(node)
  while node and node.kind == 'ParenExpr' do
    node = node.expression
  end
  return node
end

--- Finds the calls of Lua's own `require`, whatever name the module gives it.
--- A name stands for the function when nothing in the module can give that name
--- another value. An example is `load` in `local load = require`, when no later
--- line assigns `load`.
--- @param src string
--- @param chunk Chunk
--- @return table<Node, nvelope.transform.RequireCall> by call
return function(src, chunk)
  local scope = parser.scope(chunk)
  --- @type table<Binding, Expression>
  local values = {}
  --- @type table<string, boolean>
  local assigned = {}

  --- The global that `node` reads, as `name`, `_G.name`, or `_G['name']`.
  --- @param node Node?
  --- @return string?
  local function global_name(node)
    node = without_parens(node)
    if not node then return nil end
    local name = syntax.name_of(node)
    if name then
      return not scope.binding_of[node --[[@as NameExpr]]] and name or nil
    end
    if node.kind ~= 'OperatorExpr' then return nil end
    local read = node
    if read.arguments or not read.left or global_name(read.left) ~= '_G' then return nil end
    if read.op == '.' then return syntax.name_of(read.right) end
    return read.op == '[' and read.right and syntax.string_value(src, read.right) or nil
  end

  --- @param target Node
  local function assign(target)
    local name = global_name(target)
    if name then assigned[name] = true end
  end

  parser.visit(chunk, {
    LocalStmt = function(node)
      for i, name in ipairs(node.names) do
        local binding = scope.binding_of[name]
        if binding then values[binding] = node.values[i] end
      end
    end,
    AssignStmt = function(node)
      for _, target in ipairs(node.targets) do
        assign(target)
      end
    end,
    CompoundAssignStmt = function(node) assign(node.target) end,
    FunctionStmt = function(node) assign(node.target) end,
  })

  --- The name of the loading function that `node` always holds.
  --- @param node Node?
  --- @return string?
  local function identity(node)
    node = without_parens(node)
    local binding = node and scope.binding_of[node --[[@as NameExpr]]]
    if binding then return #binding.writes == 0 and identity(values[binding]) or nil end
    local name = global_name(node)
    return name and MODULE_ARG[name] and not assigned[name] and name or nil
  end

  --- @type table<Node, nvelope.transform.RequireCall>
  local calls = {}
  parser.visit(chunk, {
    OperatorExpr = function(node)
      local args = node.arguments
      if not args or (node.op and node.op ~= '(') then return nil end
      local fn = identity(node.left)
      if not fn then return nil end
      local passed = fn ~= 'require' and args[1] or nil
      if passed and identity(passed) ~= 'require' then return nil end
      local id = args[MODULE_ARG[fn]]
      if fn == 'require' and #args > 1 then id = nil end
      calls[node] = { call = node, module = id and syntax.string_value(src, id), passed = passed }
      return nil
    end,
  })
  return calls
end
