local negate = require 'nvelope.parser.negate'
local new_finding = require 'nvelope.finding'
local scope = require 'nvelope.parser.scope'
local sorted_keys = require 'nvelope.sorted_keys'
local visit = require 'nvelope.parser.visit'

---@class LintContext
---@field chunk Chunk
---@field report fun(node: Node, message: string, fix?: Edit[])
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

---@param token Token
---@param text string
---@return Edit
local function replace(token, text)
  return { start = token.start, stop = token.stop, text = text }
end

---@return LintRule
function rules.else_after_return()
  return function(context)
    -- Without its `else`, the body shares its locals with the code below it. So
    -- a fix is safe only when no code follows: neither a statement, nor the
    -- condition of an `until`, which can read the locals of its loop.
    ---@type table<Node, boolean>
    local is_last, until_reads = {}, {}
    visit(context.chunk, {
      RepeatStmt = function(node) until_reads[node.body] = true end,
      Block = function(node)
        local last = node.body[#node.body]
        if last and not until_reads[node] then is_last[last] = true end
      end,
      IfStmt = function(node)
        if not node.else_body then return end
        for _, clause in ipairs(node.clauses) do
          if not ends_in_return(clause.body) then return end
        end
        local fix = is_last[node]
          and { replace(assert(node.else_token), 'end'), replace(node.end_token, ' ') }
        context.report(node.else_body, 'drop this else: every branch before it returns', fix or nil)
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
        local clause = if_statement.clauses[1]
        if #clause.body.body < 2 then return end
        local fix = negate(clause.condition)
        fix[#fix + 1] = replace(clause.then_token, 'then return end')
        fix[#fix + 1] = replace(if_statement.end_token, ' ')
        context.report(
          if_statement,
          'invert this if and return early, so its body needs no nesting',
          fix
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

---@param known table<string, true> the names of the globals that code may use
---@return LintRule
function rules.undefined_global(known)
  return function(context)
    for _, name in ipairs(context.scope().globals) do
      local text = name.name.text
      if not known[text] then context.report(name, ("'%s' is not a known global"):format(text)) end
    end
  end
end

---@param path string which file the findings are about
---@param chunk Chunk
---@param named_rules table<string, LintRule> by the code of their findings
---@return nvelope.Finding[]
local function lint(path, chunk, named_rules)
  ---@type nvelope.Finding[]
  local found = {}
  ---@type Scope?
  local analyzed = nil
  for _, code in ipairs(sorted_keys(named_rules)) do
    local run = assert(named_rules[code])
    run {
      chunk = chunk,
      report = function(node, message, fix)
        found[#found + 1] = new_finding(path, node, code, message, fix)
      end,
      scope = function()
        analyzed = analyzed or scope(chunk)
        return analyzed
      end,
    }
  end
  table.sort(found, function(a, b)
    if a.line ~= b.line then return a.line < b.line end
    if a.column ~= b.column then return a.column < b.column end
    return a.code < b.code
  end)
  return found
end

return { lint = lint, rules = rules }
