local visit = require 'nvelope.parser.visit'

---@class Binding
---@field name string
---@field declaration NameExpr?
---@field reads NameExpr[]
---@field writes NameExpr[]

---@class Scope
---@field bindings Binding[]
---@field binding_of table<NameExpr, Binding>
---@field globals NameExpr[]
---@field self_of table<FunctionBody, Binding> the implicit `self` of each method
---@field visible? table<string, Binding> the variables that the name `at` can refer to

---@type table<string, boolean>
local NAMES_A_FIELD = { ['.'] = true, ['?.'] = true, [':'] = true, ['?.:'] = true }

---@type NameExpr[]
local NO_NAMES = {}

---@param node Node
---@return NameExpr[]
local function body_names(node)
  if node.kind == 'FunctionBody' then return node.params end
  if node.kind == 'NumericForStmt' then
    return {
      node.name,
    }
  end
  if node.kind == 'GenericForStmt' then return node.names end
  return NO_NAMES
end

---@param chunk Chunk
---@param at? NameExpr a name of the chunk, to find the variables that it can refer to
---@return Scope
local function analyze(chunk, at)
  ---@type Scope
  local result = { bindings = {}, binding_of = {}, globals = {}, self_of = {} }
  ---@type table<string, Binding>[]
  local open = {}
  ---@type table<Node, boolean>
  local not_references = {}
  ---@type table<Node, 'write'|'read_write'>
  local writes = {}

  ---@type table<FunctionBody, boolean>
  local method_bodies = {}

  ---@param name string
  ---@param declaration NameExpr?
  ---@return Binding
  local function bind(name, declaration)
    local binding = { name = name, declaration = declaration, reads = {}, writes = {} }
    result.bindings[#result.bindings + 1] = binding
    if declaration then result.binding_of[declaration] = binding end
    assert(open[#open])[name] = binding
    return binding
  end

  ---@param name NameExpr
  local function declare(name) bind(name.name.text, name) end

  ---@param node Node
  local function mark_declarations(node)
    for _, name in ipairs(body_names(node)) do
      not_references[name] = true
    end
  end

  ---@param name string
  ---@return Binding?
  local function resolve(name)
    for i = #open, 1, -1 do
      local binding = open[i][name]
      if binding then return binding end
    end
    return nil
  end

  visit(chunk, {
    Block = function(_, parent)
      open[#open + 1] = {}
      if not parent then return end
      if method_bodies[parent] then
        result.self_of[parent --[[@as FunctionBody]]] = bind('self', nil)
      end
      for _, name in ipairs(body_names(parent)) do
        declare(name)
      end
    end,
    FunctionBody = function(node) mark_declarations(node) end,
    NumericForStmt = function(node) mark_declarations(node) end,
    GenericForStmt = function(node) mark_declarations(node) end,
    ArrowFunctionExpr = function(node)
      open[#open + 1] = {}
      for _, param in ipairs(node.params) do
        not_references[param] = true
        declare(param)
      end
    end,
    OperatorExpr = function(node)
      if NAMES_A_FIELD[node.op] and node.right then not_references[node.right] = true end
    end,
    TableField = function(node)
      if node.style == 'named' then not_references[node.key] = true end
    end,
    GotoStmt = function(node) not_references[node.label] = true end,
    LabelStmt = function(node) not_references[node.name] = true end,
    FunctionStmt = function(node)
      if node.target.kind == 'NameExpr' then writes[node.target] = 'write' end
      if node.is_method then method_bodies[node.body] = true end
    end,
    LocalFunctionStmt = function(node)
      not_references[node.name] = true
      declare(node.name)
    end,
    AssignStmt = function(node)
      for _, target in ipairs(node.targets) do
        if target.kind == 'NameExpr' then writes[target] = 'write' end
      end
    end,
    CompoundAssignStmt = function(node)
      if node.target.kind == 'NameExpr' then writes[node.target] = 'read_write' end
    end,
    LocalStmt = function(node)
      for _, name in ipairs(node.names) do
        not_references[name] = true
      end
    end,
    NameExpr = function(node)
      if not_references[node] then return end
      if node == at then
        result.visible = {}
        for _, bindings in ipairs(open) do
          for name, binding in pairs(bindings) do
            result.visible[name] = binding
          end
        end
      end
      local binding = resolve(node.name.text)
      if not binding then
        result.globals[#result.globals + 1] = node
        return
      end
      local write = writes[node]
      if write then binding.writes[#binding.writes + 1] = node end
      if write ~= 'write' then binding.reads[#binding.reads + 1] = node end
      result.binding_of[node] = binding
    end,
    leave = {
      Block = function(_, parent)
        if parent and parent.kind == 'RepeatStmt' then return end
        open[#open] = nil
      end,
      RepeatStmt = function() open[#open] = nil end,
      ArrowFunctionExpr = function() open[#open] = nil end,
      LocalStmt = function(node)
        for _, name in ipairs(node.names) do
          declare(name)
        end
      end,
    },
  })
  return result
end

return analyze
