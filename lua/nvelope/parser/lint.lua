local scope = require 'nvelope.parser.scope'
local visit = require 'nvelope.parser.visit'

---@class LintDiagnostic
---@field rule string
---@field message string
---@field node Node

---@class LintContext
---@field chunk Chunk
---@field report fun(node: Node, message: string)
---@field scope fun(): Scope

---@alias LintRule fun(context: LintContext)

local rules = {}

---@return LintRule
function rules.no_goto()
  return function(context)
    visit(context.chunk, {
      GotoStmt = function(node)
        context.report(node, 'use structured control flow instead of goto')
      end,
      LabelStmt = function(node)
        context.report(node, 'use structured control flow instead of labels')
      end,
    })
  end
end

---@param block Block
---@return boolean
local function ends_in_return(block)
  local last = block.body[#block.body]
  return last ~= nil and last.kind == 'ReturnStmt'
end

---@return LintRule
function rules.else_after_return()
  return function(context)
    visit(context.chunk, {
      IfStmt = function(node)
        if not node.else_body then return end
        for _, clause in ipairs(node.clauses) do
          if not ends_in_return(clause.body) then return end
        end
        context.report(node.else_body, 'drop this else: every branch before it returns')
      end,
    })
  end
end

---@return LintRule
function rules.if_wraps_function_body()
  return function(context)
    visit(context.chunk, {
      FunctionBody = function(node)
        local statements = node.body.body
        local last = statements[#statements]
        if not last or last.kind ~= 'IfStmt' then return end
        local if_statement = last
        if #if_statement.clauses ~= 1 or if_statement.else_body then return end
        if #if_statement.clauses[1].body.body < 2 then return end
        context.report(
          if_statement,
          'invert this if and return early, so its body needs no nesting'
        )
      end,
    })
  end
end

---@type table<string, boolean>
local NESTS = {
  IfStmt = true,
  WhileStmt = true,
  RepeatStmt = true,
  NumericForStmt = true,
  GenericForStmt = true,
  DoStmt = true,
}

---@type table<string, boolean>
local STARTS_FUNCTION = { FunctionBody = true, ArrowFunctionExpr = true }

---@param options? { limit?: integer }
---@return LintRule
function rules.nesting_depth(options)
  local limit = options and options.limit or 4
  return function(context)
    ---@type integer[]
    local depths = { 0 }
    visit(context.chunk, {
      Node = function(node)
        if STARTS_FUNCTION[node.kind] then depths[#depths + 1] = 0 end
        if not NESTS[node.kind] then return end
        local depth = assert(depths[#depths]) + 1
        depths[#depths] = depth
        if depth > limit then
          context.report(
            node,
            ('this block nests %d deep, more than the limit of %d'):format(depth, limit)
          )
        end
      end,
      leave = {
        Node = function(node)
          if STARTS_FUNCTION[node.kind] then depths[#depths] = nil end
          if NESTS[node.kind] then depths[#depths] = assert(depths[#depths]) - 1 end
        end,
      },
    })
  end
end

---@return LintRule
function rules.unused_local()
  return function(context)
    for _, binding in ipairs(context.scope().bindings) do
      local declaration = binding.declaration
      if declaration and #binding.reads == 0 and binding.name:sub(1, 1) ~= '_' then
        context.report(declaration, ("'%s' is never read"):format(binding.name))
      end
    end
  end
end

local LUAJIT_GLOBALS = {
  '_G',
  '_VERSION',
  'arg',
  'assert',
  'bit',
  'collectgarbage',
  'coroutine',
  'debug',
  'dofile',
  'error',
  'gcinfo',
  'getfenv',
  'getmetatable',
  'io',
  'ipairs',
  'jit',
  'load',
  'loadfile',
  'loadstring',
  'math',
  'module',
  'newproxy',
  'next',
  'os',
  'package',
  'pairs',
  'pcall',
  'print',
  'rawequal',
  'rawget',
  'rawset',
  'require',
  'select',
  'setfenv',
  'setmetatable',
  'string',
  'table',
  'tonumber',
  'tostring',
  'type',
  'unpack',
  'xpcall',
}

---@param options? { allowed?: string[] }
---@return LintRule
function rules.undefined_global(options)
  local known = {}
  for _, name in ipairs(LUAJIT_GLOBALS) do
    known[name] = true
  end
  for _, name in ipairs(options and options.allowed or {}) do
    known[name] = true
  end
  return function(context)
    for _, name in ipairs(context.scope().globals) do
      local text = name.name.text
      if not known[text] then context.report(name, ("'%s' is not a known global"):format(text)) end
    end
  end
end

---@param node Node
---@return boolean
local function is_fixed_global(node)
  if node.kind ~= 'OperatorExpr' then return false end
  local index = node
  local left, right = index.left, index.right
  if not left or not right or left.kind ~= 'NameExpr' then return false end
  local table_name = left.name.text
  if table_name ~= '_G' then return false end
  return index.op == '.' or right.kind == 'StringExpr'
end

---@type table<string, boolean>
local CREATES_BY_NAME = { nvim_create_augroup = true, nvim_create_namespace = true }

---The fixed name that a call gives an augroup or a namespace. An empty name is not one,
---because it makes a new anonymous namespace on every call.
---@param call OperatorExpr
---@return Node?
local function fixed_name(call)
  local callee, name = call.left, call.arguments and call.arguments[1]
  if not callee or not name or name.kind ~= 'StringExpr' then return nil end
  local literal = name.token.text
  if #literal == 2 then return nil end
  if callee.kind ~= 'OperatorExpr' then return nil end
  local field = callee.right
  if not field or field.kind ~= 'NameExpr' then return nil end
  local field_name = field.name.text
  return CREATES_BY_NAME[field_name] and name or nil
end

---Reports the names that two copies of a module, vendored by two plugins, would
---share in one Neovim session.
---@return LintRule
function rules.shared_name()
  return function(context)
    ---@param target Node
    local function check_target(target)
      if not is_fixed_global(target) then return end
      context.report(
        target,
        'every copy of this module writes this global; give each copy its own name'
      )
    end
    visit(context.chunk, {
      FunctionStmt = function(node) check_target(node.target) end,
      AssignStmt = function(node)
        for _, target in ipairs(node.targets) do
          check_target(target)
        end
      end,
      OperatorExpr = function(node)
        local name = fixed_name(node)
        if not name then return end
        context.report(name, 'every copy of this module shares this name; give each copy its own')
      end,
    })
  end
end

---@param chunk Chunk
---@param named_rules table<string, LintRule>
---@return LintDiagnostic[]
local function lint(chunk, named_rules)
  ---@type LintDiagnostic[]
  local found = {}
  ---@type Scope?
  local analyzed = nil
  local names = vim.tbl_keys(named_rules)
  table.sort(names)
  for _, name in ipairs(names) do
    local run = assert(named_rules[name])
    run {
      chunk = chunk,
      report = function(node, message)
        found[#found + 1] = { rule = name, message = message, node = node }
      end,
      scope = function()
        analyzed = analyzed or scope(chunk)
        return analyzed
      end,
    }
  end
  table.sort(found, function(a, b)
    if a.node.start ~= b.node.start then return a.node.start < b.node.start end
    return a.rule < b.rule
  end)
  return found
end

return { lint = lint, rules = rules }
