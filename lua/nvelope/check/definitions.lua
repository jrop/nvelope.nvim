local T = require 'nvelope.check.types'
local nodes = require 'nvelope.parser.nodes'
local relate = require 'nvelope.check.relate'

--- Finds the top-level statements of a source that only define a value, such as
--- `local x = {}` or `function M.f() end`. Such a statement can go when nothing
--- uses what it defines. Any other statement does something when it runs.
local M = {}

--------------------------------------------------------------------------------
-- Effects
--------------------------------------------------------------------------------

--- The kinds of types whose values have fields.
--- @type table<string, boolean>
local HAS_FIELDS = {
  any = true,
  array = true,
  class = true,
  map = true,
  namespace = true,
  shape = true,
  table = true,
  tuple = true,
}

--- Tells whether evaluating an expression only makes a value. It gives up on
--- anything that could raise an error or run unknown code.
--- @class nvelope.check.Quiet
--- @field program nvelope.check.Program
--- @field scope Scope
--- @field functions table<Binding, any> the body of each variable that always holds one function
--- @field quiet table<Binding, boolean> whether calling the function only makes a value
local Quiet = {}
Quiet.__index = Quiet

--- @param node any
--- @return boolean
function Quiet:is_quiet(node)
  local kind = node.kind
  if kind == 'ParenExpr' then return self:is_quiet(node.expression) end
  if kind == 'NameExpr' then
    return self.scope.binding_of[node] ~= nil or self:is_known_global(node)
  end
  if kind == 'TableExpr' then
    for _, field in ipairs(node.fields) do
      -- A computed key may be nil, which raises an error.
      if field.style ~= 'named' and field.style ~= 'positional' then
        if field.key.kind ~= 'StringExpr' and field.key.kind ~= 'NumberExpr' then return false end
      end
      if not self:is_quiet(field.value) then return false end
    end
    return true
  end
  if kind ~= 'OperatorExpr' then
    return kind == 'NilExpr'
      or kind == 'BooleanExpr'
      or kind == 'NumberExpr'
      or kind == 'StringExpr'
      or kind == 'VarargExpr'
      or kind == 'FunctionExpr'
      or kind == 'ArrowFunctionExpr'
  end
  if node.arguments then return self:is_quiet_call(node) end
  if node.op == 'and' or node.op == 'or' then
    return self:is_quiet(node.left) and self:is_quiet(node.right)
  end
  if node.op == 'not' then return self:is_quiet(node.right) end
  return self:is_known_global(node)
end

--- The type of a global, or of a field in one, and whether the field may be
--- missing. An example is `vim.log.levels.WARN`.
--- @param node any
--- @return nvelope.check.Type? t nil when nothing defines it
--- @return boolean? may_be_nil
function Quiet:global_type(node)
  local name = nodes.name_of(node)
  if name then
    if self.scope.binding_of[node] then return nil end
    return self.program:global(name)
  end
  if node.kind ~= 'OperatorExpr' or node.op ~= '.' or node.arguments then return nil end
  local base = self:table_type(node.left)
  if not base then return nil end
  return relate.member(base, node.right.name.text)
end

--- The type of a global that is a table for sure, so reading a field of it
--- cannot fail.
--- @param node any
--- @return nvelope.check.Type?
function Quiet:table_type(node)
  local t, may_be_nil = self:global_type(node)
  if not t or may_be_nil then return nil end
  t = T.force(t)
  return HAS_FIELDS[t.k] and t or nil
end

--- Whether `node` reads a global that exists, such as `string.format`. A read of
--- any other may read a field of nil, which fails.
--- @param node any
--- @return boolean
function Quiet:is_known_global(node) return self:global_type(node) ~= nil end

--- @param call any
--- @return boolean
function Quiet:is_quiet_call(call)
  local binding = call.left and self.scope.binding_of[call.left]
  local body = binding and self.functions[binding]
  if not binding or not body or call.op and call.op ~= '(' then return false end
  for _, argument in ipairs(call.arguments) do
    if not self:is_quiet(argument) then return false end
  end
  if self.quiet[binding] == nil then
    -- A function that calls itself may never return.
    self.quiet[binding] = false
    self.quiet[binding] = self:is_quiet_body(body)
  end
  return self.quiet[binding] == true
end

--- @param body any
--- @return boolean
function Quiet:is_quiet_body(body)
  for _, statement in ipairs(body.body.body) do
    local kind = statement.kind
    if kind == 'LocalStmt' or kind == 'ReturnStmt' then
      for _, value in ipairs(statement.values) do
        if not self:is_quiet(value) then return false end
      end
    elseif kind ~= 'LocalFunctionStmt' then
      return false
    end
  end
  return true
end

--------------------------------------------------------------------------------
-- Definitions
--------------------------------------------------------------------------------

--- @class nvelope.check.Definition
--- @field file nvelope.check.File
--- @field statement any
--- @field bindings Binding[] the variables that it declares or assigns
--- @field node? any the `M.name` or `M:name` that it assigns, when it sets a field instead
--- @field table? Binding the variable that holds the table of that field
--- @field name? string the name of that field
--- @field body? Node the function that it puts in that field

--- @type table<string, boolean>
local FIELD = { ['.'] = true, [':'] = true }

--- The variable and the name when `target` is `M.name`, `M:name`, or `M['name']`.
--- @param target any
--- @param scope Scope
--- @return Binding? binding, string? name
function M.field_of(target, scope)
  if target.kind ~= 'OperatorExpr' or target.arguments or not target.left then return nil end
  local binding = scope.binding_of[target.left]
  if FIELD[target.op] or target.op == '?.' then return binding, target.right.name.text end
  if target.op ~= '[' and target.op ~= '?.[' or target.right.kind ~= 'StringExpr' then
    return nil
  end
  return binding, nodes.string_value(target.right)
end

--- The value that each top-level local always holds, when its declaration gives
--- it one and nothing assigns it later: a table constructor or a function body.
--- @param body any[] the top-level statements
--- @param scope Scope
--- @return table<Binding, true> tables, table<Binding, any> functions
local function constant_locals(body, scope)
  local tables, functions = {}, {}
  --- @param name NameExpr
  --- @param value any
  local function note(name, value)
    local binding = assert(scope.binding_of[name])
    if not value or #binding.writes > 0 then return end
    if value.kind == 'TableExpr' then tables[binding] = true end
    if value.kind == 'FunctionExpr' then functions[binding] = value.body end
  end
  for _, statement in ipairs(body) do
    if statement.kind == 'LocalFunctionStmt' then
      note(statement.name, { kind = 'FunctionExpr', body = statement.body })
    end
    for i, name in ipairs(statement.kind == 'LocalStmt' and statement.names or {}) do
      note(name, statement.values[i])
    end
  end
  return tables, functions
end

--- @param statement any
--- @param file nvelope.check.File
--- @param quiet nvelope.check.Quiet
--- @return nvelope.check.Definition? nil when the statement does something else
local function definition_of(statement, file, quiet)
  local kind, scope = statement.kind, file.scope
  local targets = kind == 'LocalStmt' and statement.names
    or kind == 'AssignStmt' and statement.targets
    or kind == 'FunctionStmt' and { statement.target }
    or kind == 'LocalFunctionStmt' and { statement.name }
  if not targets then return nil end
  for _, value in ipairs(statement.values or {}) do
    if not quiet:is_quiet(value) then return nil end
  end
  local definition = { file = file, statement = statement, bindings = {} }
  for i, target in ipairs(targets) do
    local binding = scope.binding_of[target]
    if not binding then
      local of, name = M.field_of(target, scope)
      if not of or #targets > 1 then return nil end
      local value = statement.values and statement.values[1]
      definition.table, definition.name, definition.node = of, name, target
      definition.body = statement.body
        or value and value.kind == 'FunctionExpr' and value.body
        or nil
      return definition
    end
    definition.bindings[i] = binding
  end
  return definition
end

--- @param program nvelope.check.Program
--- @param file nvelope.check.File
--- @return nvelope.check.Definition[] definitions
--- @return table<Binding, true> tables the variables that always hold a table made here
function M.find(program, file)
  local body, out = program:chunk(file).body.body, {}
  local tables, functions = constant_locals(body, file.scope)
  local quiet = setmetatable(
    { program = program, scope = file.scope, functions = functions, quiet = {} },
    Quiet
  )
  for _, statement in ipairs(body) do
    out[#out + 1] = definition_of(statement, file, quiet)
  end
  return out, tables
end

return M
