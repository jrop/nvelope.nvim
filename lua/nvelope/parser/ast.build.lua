-- The AST schema, and the generator for lua/nvelope/parser/ast.lua. Node classes,
-- constructors, and child walkers all restate the same field lists, so they
-- are generated from this one table instead of kept in sync by hand. `nvl build`
-- writes ast.lua from the source this script returns, and CI runs
-- `nvl build --check`, which fails when the committed ast.lua differs.
--
-- Fields are listed in source order, and the generator relies on that twice:
-- 1. A constructor derives its node's span from the first and last present
--    token or node field, so a field listed out of order yields a wrong span.
-- 2. `each_part` visits token and child fields in listed order, so a walk sees
--    children in source order, and printing a tree's tokens reproduces its
--    source.
--
-- A field's role follows from its type. A `Token` counts toward the span but
-- is not a child. A type that names node kinds or groups is a child, and it
-- also counts toward the span. Any other type (`boolean`, string literals) is
-- a plain value, so it does neither.
--
-- A list type written with `[,]` instead of `[]`, such as `NameExpr[,]`, is a
-- separated list. Its separator tokens live in a companion field named
-- `<field>_separators`, where separator `i` follows item `i`, so a trailing
-- separator makes the two lists the same length.

---@class SchemaNode
---@field kind string
---@field group? 'Expression'|'Statement'
---@field doc? string
---@field fields [string, string][]
---@field variants? SchemaVariant[] the forms of a node whose fields depend on each other; the kind is their union

---One form of a node, such as a call. It lists the fields whose types it narrows.
---@class SchemaVariant
---@field name string
---@field fields table<string, string>

local HEADER = [[
AST definitions for LuaJIT 5.1. Every node carries a `kind` string tag and a
source span. Spans use the same convention as tokens: inclusive 1-based byte
offsets, with `line`/`column` at the start and `end_line`/`end_column` just
past the end.]]

---@type SchemaNode[]
local NODES = {
  {
    kind = 'Chunk',
    doc = [[
`eof` is the end-of-file token. Its `leading` list holds any comments below
the last statement, and it ends the chunk's span.]],
    fields = { { 'body', 'Block' }, { 'eof', 'Token' } },
  },
  {
    kind = 'Block',
    doc = [[
An empty block has no statements to span, so it gets a zero-width span at the
anchor token passed to `ast.Block`. The anchor is where the block's statements
would sit, which is usually the token that closes it.]],
    fields = { { 'body', 'Statement[]' } },
  },
  { kind = 'NameExpr', group = 'Expression', fields = { { 'name', 'Token' } } },
  {
    kind = 'NumberExpr',
    group = 'Expression',
    fields = { { 'token', 'Token' } },
  },
  {
    kind = 'StringExpr',
    group = 'Expression',
    fields = { { 'token', 'Token' } },
  },
  { kind = 'NilExpr', group = 'Expression', fields = { { 'token', 'Token' } } },
  {
    kind = 'BooleanExpr',
    group = 'Expression',
    fields = { { 'token', 'Token' } },
  },
  { kind = 'VarargExpr', group = 'Expression', fields = { { 'token', 'Token' } } },
  {
    kind = 'OperatorExpr',
    group = 'Expression',
    doc = [[
One operator application. `op` is its canonical spelling, so `&&`, `||`, and
`!=` read as `and`, `or`, and `~=`; `op_tokens` holds the tokens that spelled
it. A unary operator has no `left`; an index has `left` and `right`; a binary
has `left` and `right`; a call has `left`, `arguments`, and optionally
`close`. A call with no written operator, such as `f "x"`, has no `op`.
Method calls are calls whose callee is a `:` index, so `a:m?.(x)` needs no
special case.]],
    fields = {
      { 'left', 'Expression?' },
      { 'op_tokens', 'Token[]' },
      { 'right', 'Expression?' },
      { 'arguments', 'Expression[,]?' },
      { 'close', 'Token?' },
      { 'op', 'Operator?' },
    },
    variants = {
      {
        name = 'UnaryExpr',
        fields = { left = 'nil', right = 'Expression', arguments = 'nil', op = 'UnaryOp' },
      },
      {
        name = 'BinaryExpr',
        fields = { left = 'Expression', right = 'Expression', arguments = 'nil', op = 'BinaryOp' },
      },
      {
        name = 'FieldExpr',
        fields = { left = 'Expression', right = 'NameExpr', arguments = 'nil', op = 'FieldOp' },
      },
      {
        name = 'ItemExpr',
        fields = { left = 'Expression', right = 'Expression', arguments = 'nil', op = 'ItemOp' },
      },
      {
        name = 'CallExpr',
        fields = {
          left = 'Expression',
          right = 'nil',
          arguments = 'Expression[]',
          arguments_separators = 'Token[]',
          op = 'CallOp?',
        },
      },
    },
  },
  {
    kind = 'ParenExpr',
    group = 'Expression',
    fields = { { 'open', 'Token' }, { 'expression', 'Expression' }, { 'close', 'Token' } },
  },
  {
    kind = 'FunctionExpr',
    group = 'Expression',
    fields = { { 'keyword', 'Token' }, { 'body', 'FunctionBody' } },
  },
  {
    kind = 'TableExpr',
    group = 'Expression',
    doc = [[
Field separators may be `,` or `;`, and one may trail the last field.]],
    fields = { { 'open', 'Token' }, { 'fields', 'TableField[,]' }, { 'close', 'Token' } },
  },
  {
    kind = 'ConditionalExpr',
    group = 'Expression',
    doc = [[
`a ? b : c`. Ternary is the lowest-precedence operator and is right
associative.]],
    fields = {
      { 'condition', 'Expression' },
      { 'question_token', 'Token' },
      { 'consequent', 'Expression' },
      { 'colon_token', 'Token' },
      { 'alternate', 'Expression' },
    },
  },
  {
    kind = 'ArrowFunctionExpr',
    group = 'Expression',
    doc = [[
`x -> expr`, `|a, b| -> expr`, and `|| -> expr`. A `do ... end` body is a
Block with `do_token` and `end_token` set; otherwise `body` is an expression
and both are nil.
`open` is the `|` or `||` that starts a parameter list and `close` is the
closing `|`; both are nil for the single-name form.]],
    fields = {
      { 'open', 'Token?' },
      { 'params', 'NameExpr[,]' },
      { 'vararg_token', 'Token?' },
      { 'close', 'Token?' },
      { 'arrow_token', 'Token' },
      { 'do_token', 'Token?' },
      { 'body', 'Expression|Block' },
      { 'end_token', 'Token?' },
    },
  },
  {
    kind = 'LocalStmt',
    group = 'Statement',
    doc = [[
`local` and `const` declarations share this shape; `keyword` is whichever
soft or reserved keyword introduced it, so its text tells them apart.]],
    fields = {
      { 'keyword', 'Token' },
      { 'names', 'NameExpr[,]' },
      { 'equal_token', 'Token?' },
      { 'values', 'Expression[,]' },
    },
  },
  {
    kind = 'LocalFunctionStmt',
    group = 'Statement',
    doc = [[
`local`/`const function`: `keyword` is the `local` or `const` token and
`function_token` is the nested `function`.]],
    fields = {
      { 'keyword', 'Token' },
      { 'function_token', 'Token' },
      { 'name', 'NameExpr' },
      { 'body', 'FunctionBody' },
    },
  },
  {
    kind = 'AssignStmt',
    group = 'Statement',
    fields = {
      { 'targets', 'Expression[,]' },
      { 'equal_token', 'Token' },
      { 'values', 'Expression[,]' },
    },
  },
  {
    kind = 'CompoundAssignStmt',
    group = 'Statement',
    doc = [[
`op` is the binary operator the assignment applies, so `+=` has `op` `+`.
At statement level `a ~= b` is xor assignment, so its `op` is `~`, even
though the same token means not-equal inside an expression.]],
    fields = {
      { 'target', 'Expression' },
      { 'op_tokens', 'Token[]' },
      { 'value', 'Expression' },
      { 'op', 'CompoundAssignOp' },
    },
  },
  {
    kind = 'CallStmt',
    group = 'Statement',
    fields = { { 'expression', 'CallExpr' } },
  },
  {
    kind = 'DoStmt',
    group = 'Statement',
    fields = { { 'keyword', 'Token' }, { 'body', 'Block' }, { 'end_token', 'Token' } },
  },
  {
    kind = 'WhileStmt',
    group = 'Statement',
    fields = {
      { 'keyword', 'Token' },
      { 'condition', 'Expression' },
      { 'do_token', 'Token' },
      { 'body', 'Block' },
      { 'end_token', 'Token' },
    },
  },
  {
    kind = 'RepeatStmt',
    group = 'Statement',
    fields = {
      { 'keyword', 'Token' },
      { 'body', 'Block' },
      { 'until_token', 'Token' },
      { 'condition', 'Expression' },
    },
  },
  {
    kind = 'IfClause',
    fields = {
      { 'keyword', 'Token' },
      { 'condition', 'Expression' },
      { 'then_token', 'Token' },
      { 'body', 'Block' },
    },
  },
  {
    kind = 'IfStmt',
    group = 'Statement',
    doc = [[
`clauses[1].keyword` is the `if`; later clauses hold their `elseif`. The
statement has no separate opener field because the first clause owns it.]],
    fields = {
      { 'clauses', 'IfClause[]' },
      { 'else_token', 'Token?' },
      { 'else_body', 'Block?' },
      { 'end_token', 'Token' },
    },
  },
  {
    kind = 'NumericForStmt',
    group = 'Statement',
    fields = {
      { 'keyword', 'Token' },
      { 'name', 'NameExpr' },
      { 'equal_token', 'Token' },
      { 'from', 'Expression' },
      { 'comma', 'Token' },
      { 'to', 'Expression' },
      { 'step_comma', 'Token?' },
      { 'step', 'Expression?' },
      { 'do_token', 'Token' },
      { 'body', 'Block' },
      { 'end_token', 'Token' },
    },
  },
  {
    kind = 'GenericForStmt',
    group = 'Statement',
    fields = {
      { 'keyword', 'Token' },
      { 'names', 'NameExpr[,]' },
      { 'in_token', 'Token' },
      { 'values', 'Expression[,]' },
      { 'do_token', 'Token' },
      { 'body', 'Block' },
      { 'end_token', 'Token' },
    },
  },
  {
    kind = 'FunctionStmt',
    group = 'Statement',
    doc = [[
For `function t:m()`, `target` is an `OperatorExpr` with `op` `:` and
`is_method` is true; the implicit `self` parameter is not included in the
body's params.]],
    fields = {
      { 'keyword', 'Token' },
      { 'target', 'NameExpr|FieldExpr' },
      { 'body', 'FunctionBody' },
      { 'is_method', 'boolean' },
    },
  },
  {
    kind = 'ReturnStmt',
    group = 'Statement',
    fields = { { 'keyword', 'Token' }, { 'values', 'Expression[,]' } },
  },
  {
    kind = 'BreakStmt',
    group = 'Statement',
    fields = { { 'keyword', 'Token' } },
  },
  {
    kind = 'ContinueStmt',
    group = 'Statement',
    fields = { { 'keyword', 'Token' } },
  },
  {
    kind = 'GotoStmt',
    group = 'Statement',
    doc = [[
LuaJIT keeps `goto` contextual, so `keyword` and `label.name` are both
ordinary Name tokens.]],
    fields = { { 'keyword', 'Token' }, { 'label', 'NameExpr' } },
  },
  {
    kind = 'LabelStmt',
    group = 'Statement',
    fields = { { 'open', 'Token' }, { 'name', 'NameExpr' }, { 'close', 'Token' } },
  },
  {
    kind = 'EmptyStmt',
    group = 'Statement',
    doc = [[
A lone `;`. Lua's grammar treats one as an empty statement, so semicolons
between statements, and those trailing a `return`, are kept as these.]],
    fields = { { 'semicolon', 'Token' } },
  },
  {
    kind = 'FunctionBody',
    fields = {
      { 'open', 'Token' },
      { 'params', 'NameExpr[,]' },
      { 'vararg_token', 'Token?' },
      { 'close', 'Token' },
      { 'body', 'Block' },
      { 'end_token', 'Token' },
    },
  },
  {
    kind = 'TableField',
    fields = {
      { 'open', 'Token?' },
      { 'key', 'Expression?' },
      { 'close', 'Token?' },
      { 'equal_token', 'Token?' },
      { 'value', 'Expression' },
      { 'style', "'positional'|'named'|'indexed'" },
    },
    variants = {
      { name = 'PositionalField', fields = { key = 'nil', style = "'positional'" } },
      { name = 'NamedField', fields = { key = 'NameExpr', style = "'named'" } },
      { name = 'IndexedField', fields = { key = 'Expression', style = "'indexed'" } },
    },
  },
}

---@type ('Expression'|'Statement')[]
local GROUPS = { 'Expression', 'Statement' }

---Named value types. A name here is a plain value, not a node type, so fields
---can reference it while the parser shares the same literal union.
---@type [string, string][]
local VALUE_ALIASES = {
  {
    'BinaryOp',
    "'or'|'and'|'??'|'=='|'~='|'<'|'<='|'>'|'>='|'|'|'~'|'&'|'<<'|'>>'|'~>>'|'..'|'+'|'-'|'*'|'/'|'%'|'^'",
  },
  { 'UnaryOp', "'-'|'not'|'#'|'~'" },
  { 'CompoundAssignOp', "'+'|'-'|'*'|'/'|'%'|'&'|'|'|'~'|'<<'|'>>'|'~>>'|'..'" },
  { 'FieldOp', "'.'|'?.'|':'|'?.:'" },
  { 'ItemOp', "'['|'?.['" },
  { 'IndexOp', 'FieldOp|ItemOp' },
  { 'CallOp', "'('|'?.('|'?.'" },
  { 'Operator', 'BinaryOp|UnaryOp|IndexOp|CallOp' },
}

--------------------------------------------------------------------------------
-- Field roles
--------------------------------------------------------------------------------

---@class SchemaField
---@field name string
---@field type string the annotation type exactly as written, e.g. `Expression?`
---@field role 'token'|'node'|'value'
---@field optional boolean
---@field list boolean
---@field separated boolean a list with a `<name>_separators` companion

---@type table<string, boolean>
local VALUE_TYPES = {}
for _, alias in ipairs(VALUE_ALIASES) do
  VALUE_TYPES[alias[1]] = true
end

---@type table<string, boolean>
local NODE_TYPES = {}
for _, node in ipairs(NODES) do
  NODE_TYPES[node.kind] = true
end
for _, group in ipairs(GROUPS) do
  NODE_TYPES[group] = true
end
for _, node in ipairs(NODES) do
  for _, variant in ipairs(node.variants or {}) do
    NODE_TYPES[variant.name] = true
  end
end

---Capitalized names are type references, so an unknown one is a typo rather
---than a plain value, and it fails generation instead of silently dropping a
---child from every walk.
---@param where string
---@param element string
---@return 'token'|'node'|'value'
local function role_of(where, element)
  if element == 'Token' then return 'token' end
  if not element:find '^%u' or VALUE_TYPES[element] then return 'value' end
  for member in element:gmatch '[^|]+' do
    if not NODE_TYPES[member] then error(('%s: unknown node type %s'):format(where, member), 0) end
  end
  return 'node'
end

---@param kind string
---@param spec [string, string]
---@return SchemaField
local function parse_field(kind, spec)
  local name, written = spec[1], spec[2]
  local base = (written:gsub('%?$', ''))
  local separated = base:sub(-3) == '[,]'
  local element = separated and base:sub(1, -4) or (base:gsub('%[%]$', ''))
  local optional = base ~= written
  return {
    name = name,
    type = separated and (element .. '[]' .. (optional and '?' or '')) or written,
    role = role_of(kind .. '.' .. name, element),
    optional = optional,
    list = element ~= base,
    separated = separated,
  }
end

--------------------------------------------------------------------------------
-- Span expressions
--------------------------------------------------------------------------------

---Build the Lua expression that picks a node's first (or last) span owner.
---Each field contributes one `or` term, and the chain stops at the first field
---that is always present. A list is never "always present", because it can be
---empty.
---@param fields SchemaField[]
---@param from_end boolean
---@return string expression
---@return boolean always_present
local function span_owner(fields, from_end)
  local terms = {}
  local ordered = fields
  if from_end then
    ordered = {}
    for i = #fields, 1, -1 do
      ordered[#ordered + 1] = fields[i]
    end
  end
  for _, field in ipairs(ordered) do
    if field.role ~= 'value' then
      local access = 'fields.' .. field.name
      -- A separated list's last item ends its part of the span. Only a table
      -- constructor allows a trailing separator, and its `}` ends the span.
      if field.list then
        local item = from_end and ('%s[#%s]'):format(access, access) or access .. '[1]'
        if field.optional then item = ('(%s and %s)'):format(access, item) end
        terms[#terms + 1] = item
      else
        terms[#terms + 1] = access
      end
      if not field.list and not field.optional then return table.concat(terms, ' or '), true end
    end
  end
  return table.concat(terms, ' or '), false
end

--------------------------------------------------------------------------------
-- Emitters
--------------------------------------------------------------------------------

---@type string[]
local out = {}

---@param line string
local function emit(line) out[#out + 1] = line end

---@param text string
local function emit_doc(text)
  for line in (text .. '\n'):gmatch '(.-)\n' do
    emit(line == '' and '---' or '---' .. line)
  end
end

---@param name string
---@param members string[]
local function emit_alias(name, members)
  emit('---@alias ' .. name)
  for _, member in ipairs(members) do
    emit('---| ' .. member)
  end
  emit ''
end

---A class for each variant, with every field, and the kind as their union.
---@param node SchemaNode
---@param fields SchemaField[]
local function emit_variants(node, fields)
  local names = {}
  for i, variant in ipairs(node.variants or {}) do
    names[i] = variant.name
    emit(('---@class %s: BaseNode'):format(variant.name))
    emit(("---@field kind '%s'"):format(node.kind))
    for _, field in ipairs(fields) do
      emit(('---@field %s %s'):format(field.name, variant.fields[field.name] or field.type))
      if field.separated then
        local companion = field.name .. '_separators'
        emit(('---@field %s %s'):format(companion, variant.fields[companion] or 'nil'))
      end
    end
    emit ''
  end
  if node.doc then emit_doc(node.doc) end
  emit_alias(node.kind, names)
end

---@param node SchemaNode
---@param fields SchemaField[]
local function emit_classes(node, fields)
  emit(('---@class %sFields'):format(node.kind))
  for _, field in ipairs(fields) do
    emit(('---@field %s %s'):format(field.name, field.type))
    if field.separated then
      emit(
        ('---@field %s_separators %s'):format(
          field.name,
          field.optional and 'Token[]?' or 'Token[]'
        )
      )
    end
  end
  emit ''
  if node.variants then return emit_variants(node, fields) end
  if node.doc then emit_doc(node.doc) end
  emit(('---@class %s: BaseNode, %sFields'):format(node.kind, node.kind))
  emit(("---@field kind '%s'"):format(node.kind))
  emit ''
end

---@param node SchemaNode
---@param fields SchemaField[]
local function emit_constructor(node, fields)
  local first, always = span_owner(fields, false)
  local last = span_owner(fields, true)

  emit(('---@param fields %sFields'):format(node.kind))
  if always then
    emit(('---@return %s'):format(node.kind))
    emit(
      ("function M.%s(fields) return finish(fields, '%s', %s, %s) end"):format(
        node.kind,
        node.kind,
        first,
        last
      )
    )
    emit ''
    return
  end

  -- With every span field possibly absent (today, only an empty Block), the
  -- fields alone cannot place the node, so the caller supplies the position.
  emit '---@param anchor? Token where the node sits when it has nothing to span'
  emit(('---@return %s'):format(node.kind))
  emit(('function M.%s(fields, anchor)'):format(node.kind))
  emit(('  local first = %s'):format(first))
  emit(("  if not first then return empty(fields, '%s', anchor) end"):format(node.kind))
  emit(("  return finish(fields, '%s', first, %s or first)"):format(node.kind, last))
  emit 'end'
  emit ''
end

---@param node SchemaNode
---@param fields SchemaField[]
local function emit_parts(node, fields)
  -- Every walker shares one signature, but a leaf node never calls on_node,
  -- so the callbacks a node's fields never reach are underscored to keep the
  -- linter's unused-parameter check meaningful.
  local uses = { token = false, node = false }
  for _, field in ipairs(fields) do
    if field.separated then
      uses.token, uses.node = true, true
    elseif field.role ~= 'value' then
      uses[field.role == 'token' and 'token' or 'node'] = true
    end
  end
  local on_token = uses.token and 'on_token' or '_on_token'
  local on_node = uses.node and 'on_node' or '_on_node'
  emit(('  ---@param node %s'):format(node.kind))
  emit(('  ---@param %s fun(token: Token)'):format(on_token))
  emit(('  ---@param %s fun(node: Node)'):format(on_node))
  emit(('  %s = function(node, %s, %s)'):format(node.kind, on_token, on_node))
  for _, field in ipairs(fields) do
    local access = 'node.' .. field.name
    local call = field.role == 'token' and 'on_token' or 'on_node'
    if field.role == 'value' then
      -- Plain values are neither tokens nor children.
    elseif field.separated then
      local indent = '    '
      if field.optional then
        emit(('    if %s then'):format(access))
        indent = '      '
      end
      emit(('%sfor i, item in ipairs(%s) do'):format(indent, access))
      emit(('%s  on_node(item)'):format(indent))
      if field.optional then
        emit(('%s  local separators = %s_separators'):format(indent, access))
        emit(('%s  local separator = separators and separators[i]'):format(indent))
      else
        emit(('%s  local separator = %s_separators[i]'):format(indent, access))
      end
      emit(('%s  if separator then on_token(separator) end'):format(indent))
      emit(('%send'):format(indent))
      if field.optional then emit '    end' end
    elseif field.list then
      if field.optional then emit(('    if %s then'):format(access)) end
      local indent = field.optional and '      ' or '    '
      emit(('%sfor _, part in ipairs(%s) do %s(part) end'):format(indent, access, call))
      if field.optional then emit '    end' end
    elseif field.optional then
      emit(('    if %s then %s(%s) end'):format(access, call, access))
    else
      emit(('    %s(%s)'):format(call, access))
    end
  end
  emit '  end,'
end

--------------------------------------------------------------------------------
-- Generate
--------------------------------------------------------------------------------

---@type table<string, SchemaField[]>
local fields_of = {}
for _, node in ipairs(NODES) do
  fields_of[node.kind] = vim.tbl_map(
    function(spec) return parse_field(node.kind, spec) end,
    node.fields
  )
end

--- @type string[]
local kinds = vim.tbl_map(function(node) return node.kind end, NODES)

emit ''
emit_doc(HEADER)
emit_alias('NodeKind', vim.tbl_map(function(kind) return ("'%s'"):format(kind) end, kinds))

emit '---@class BaseNode'
emit '---@field kind NodeKind'
emit '---@field start integer'
emit '---@field stop integer'
emit '---@field line integer'
emit '---@field column integer'
emit '---@field end_line integer'
emit '---@field end_column integer'
emit ''

for _, node in ipairs(NODES) do
  emit_classes(node, assert(fields_of[node.kind]))
end

for _, group in ipairs(GROUPS) do
  local members = {}
  for _, node in ipairs(NODES) do
    if node.group == group then members[#members + 1] = node.kind end
  end
  emit_alias(group, members)
end
emit_alias('Node', kinds)
for _, alias in ipairs(VALUE_ALIASES) do
  emit(('---@alias %s %s'):format(alias[1], alias[2]))
  emit ''
end

-- Leave callbacks get a narrower action type than enter callbacks, because a
-- node's children are already visited by the time they run, so there is
-- nothing left to skip.
emit "---`skip` skips the node's children; `stop` ends the walk."
emit "---@alias VisitAction 'skip'|'stop'"
emit ''
emit '---`stop` ends the walk.'
emit "---@alias LeaveAction 'stop'"
emit ''
emit_doc [[
Callbacks for `visit`. The `Node` key and each kind key run before the node's
children, in that order. `leave` holds the same keys, which run after the
children in the opposite order, so each pair nests.]]
emit '---@class Visitor'
emit '---@field Node? fun(node: Node, parent: Node?): VisitAction?'
for _, kind in ipairs(kinds) do
  emit(('---@field %s? fun(node: %s, parent: Node?): VisitAction?'):format(kind, kind))
end
emit '---@field leave? VisitorLeave'
emit ''
emit '---@class VisitorLeave'
emit '---@field Node? fun(node: Node, parent: Node?): LeaveAction?'
for _, kind in ipairs(kinds) do
  emit(('---@field %s? fun(node: %s, parent: Node?): LeaveAction?'):format(kind, kind))
end
emit ''

emit 'local M = {}'
emit ''
emit '---Every node kind, in schema order.'
emit '---@type NodeKind[]'
emit 'M.kinds = {'
for _, kind in ipairs(kinds) do
  emit(("  '%s',"):format(kind))
end
emit '}'
emit ''

emit [[
--------------------------------------------------------------------------------
-- Constructors
--------------------------------------------------------------------------------

-- Each constructor takes only the node's fields and derives the span from
-- them. Fields are declared in source order, so the first present token or
-- node field starts the span and the last one ends it. Callers therefore
-- cannot pass a span that disagrees with the node's own contents.

---Turn `node` into a `kind` node spanning from `first` to `last`, in place.
---@param node table
---@param kind NodeKind
---@param first Token|BaseNode
---@param last Token|BaseNode
---@return table
local function finish(node, kind, first, last)
  node.kind = kind
  node.start = first.start
  node.stop = last.stop
  node.line = first.line
  node.column = first.column
  node.end_line = last.end_line
  node.end_column = last.end_column
  return node
end

---Give `node` a zero-width span at the start of `anchor`. Its stop sits one
---byte before its start, so the span does not appear to cover the anchor.
---@param node table
---@param kind NodeKind
---@param anchor Token?
---@return table
local function empty(node, kind, anchor)
  assert(anchor, ('an empty %s needs an anchor token'):format(kind))
  node.kind = kind
  node.start = anchor.start
  node.stop = anchor.start - 1
  node.line = anchor.line
  node.column = anchor.column
  node.end_line = anchor.line
  node.end_column = anchor.column
  return node
end
]]

for _, node in ipairs(NODES) do
  emit_constructor(node, assert(fields_of[node.kind]))
end

emit [[
--------------------------------------------------------------------------------
-- Parts
--------------------------------------------------------------------------------
]]
emit '---@alias PartWalker fun(node: Node, on_token: fun(token: Token), on_node: fun(node: Node))'
emit ''
emit '---@class PartWalkers'
for _, kind in ipairs(kinds) do
  emit(
    ('---@field %s fun(node: %s, on_token: fun(token: Token), on_node: fun(node: Node))'):format(
      kind,
      kind
    )
  )
end
emit ''
emit '---@type PartWalkers'
emit 'local PARTS = {'
for _, node in ipairs(NODES) do
  emit_parts(node, assert(fields_of[node.kind]))
end
emit '}'
emit ''
emit_doc [[
Call `on_token` on each token of `node` and `on_node` on each direct child
node, all in source order. Separators are tokens, interleaved with their list's
items. Plain values are neither.]]
emit '---@param node Node'
emit '---@param on_token fun(token: Token)'
emit '---@param on_node fun(node: Node)'
emit [=[function M.each_part(node, on_token, on_node)
  local walk = PARTS[node.kind] --[[@as PartWalker]]
  walk(node, on_token, on_node)
end]=]
emit ''
emit 'local function ignore() end'
emit ''
emit '---Call `fn` on each direct child node of `node`, in source order.'
emit '---@param node Node'
emit '---@param fn fun(child: Node)'
emit 'function M.each_child(node, fn) M.each_part(node, ignore, fn) end'
emit ''
emit '---@class NodeField'
emit '---@field name string'
emit "---@field role 'token'|'node'|'value'"
emit '---@field list boolean'
emit ''
emit '---@type table<NodeKind, NodeField[]>'
emit 'M.fields = {'
for _, node in ipairs(NODES) do
  emit(('  %s = {'):format(node.kind))
  for _, field in ipairs(assert(fields_of[node.kind])) do
    emit(
      ("    { name = '%s', role = '%s', list = %s },"):format(
        field.name,
        field.role,
        tostring(field.list)
      )
    )
  end
  emit '  },'
end
emit '}'
emit ''
emit 'return M'

return table.concat(out, '\n') .. '\n'
