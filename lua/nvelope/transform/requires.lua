local nodes = require 'nvelope.parser.nodes'
local parser = require 'nvelope.parser'

--- The position of the module id in a call of each function that can load one.
--- @type table<string, integer>
local MODULE_ARG = { ['require'] = 1, ['pcall'] = 2, ['xpcall'] = 3 }

--- A call that loads a module, such as `require 'a'` or `pcall(require, 'a')`.
--- @class nvelope.transform.RequireCall
--- @field call OperatorExpr
--- @field module? string the module id, when a string literal names it
--- @field passed? Expression set for `pcall` and `xpcall`: the `require` they get

--- What a module loads, and where it keeps what it loaded.
--- @class nvelope.transform.Requires
--- @field scope Scope
--- @field calls table<Node, nvelope.transform.RequireCall> by call
--- @field package values table<Binding, Expression> what the declaration of each local gives it
--- @field package assigned table<string, boolean> the globals that the module assigns
local Requires = {}
Requires.__index = Requires

--- The value that `node` always has: for a variable that nothing assigns after
--- its declaration, the value there. So `a` stands for `require 'x'` after
--- `local a = require 'x'`, unless a parameter is also called `a`.
--- @param node Node?
--- @return Node?
function Requires:value(node)
  while node do
    node = nodes.strip(node) --[[@as Node]]
    local binding = self.scope.binding_of[node --[[@as NameExpr]]]
    if not binding then return node end
    node = #binding.writes == 0 and self.values[binding] or nil
  end
  return nil
end

--- The id of the module that `node` always holds.
--- @param node Node?
--- @return string?
function Requires:module_of(node)
  local value = self:value(node)
  local loaded = value and self.calls[value]
  return loaded and not loaded.passed and loaded.module or nil
end

--- The global that `node` reads, as `name`, `_G.name`, or `_G['name']`.
--- @param node Node?
--- @return string?
function Requires:global_name(node)
  if not node then return nil end
  node = nodes.strip(node) --[[@as Node]]
  local name = nodes.name_of(node)
  if name then
    return not self.scope.binding_of[node --[[@as NameExpr]]] and name or nil
  end
  if node.kind ~= 'OperatorExpr' then return nil end
  local read = node
  if read.arguments or not read.left or self:global_name(read.left) ~= '_G' then return nil end
  if read.op == '.' then return nodes.name_of(read.right) end
  return read.op == '[' and nodes.string_value(read.right) or nil
end

--- The name of Lua's own global that `node` always holds, whatever the module
--- calls it. An example is `pcall` for `try`, after `local try = pcall`.
--- @param node Node?
--- @return string?
function Requires:holds_global(node)
  local name = self:global_name(self:value(node))
  return name and not self.assigned[name] and name or nil
end

--- Finds the calls of Lua's own `require`, whatever name the module gives it.
--- A name stands for the function when nothing in the module can give that name
--- another value. An example is `load` in `local load = require`, when no later
--- line assigns `load`.
--- @param chunk Chunk
--- @return nvelope.transform.Requires
return function(chunk)
  local scope = parser.scope(chunk)
  local self = setmetatable({ scope = scope, calls = {}, values = {}, assigned = {} }, Requires)

  --- @param target Node
  local function assign(target)
    local name = self:global_name(target)
    if name then self.assigned[name] = true end
  end

  parser.visit(chunk, {
    LocalStmt = function(node)
      for i, name in ipairs(node.names) do
        local binding = scope.binding_of[name]
        if binding then self.values[binding] = node.values[i] end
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
    local name = self:holds_global(node)
    return name and MODULE_ARG[name] and name or nil
  end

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
      self.calls[node] = { call = node, module = nodes.string_value(id), passed = passed }
      return nil
    end,
  })
  return self
end
