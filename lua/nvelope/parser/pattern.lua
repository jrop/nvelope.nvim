local Parser = require 'nvelope.parser.parser'
local apply_edits = require 'nvelope.parser.edit'
local ast = require 'nvelope.parser.ast'
local visit = require 'nvelope.parser.visit'

local PLACEHOLDER = '__nvl_%s_%s'
local STATEMENT_PLACEHOLDER = '__nvl_statement_%s_%s'
local STATEMENT_ERROR = 'expression statements must be function calls'

---@alias Capture Node|Node[]

---@param fields NodeField[]
---@return boolean
local function has_child_fields(fields)
  for _, field in ipairs(fields) do
    if field.role == 'node' then return true end
  end
  return false
end

---@type table<string, boolean>
local IS_LEAF = {}
for kind, fields in pairs(ast.fields) do
  IS_LEAF[kind] = not has_child_fields(fields)
end

---@param node Node
---@return string? name
---@return boolean is_list
local function placeholder(node)
  if node.kind == 'CallStmt' then
    local call = (node --[[@as CallStmt]]).expression
    local callee = call.left --[[@as Expression]]
    if callee.kind ~= 'NameExpr' or #call.arguments ~= 0 then return nil, false end
    local text = (callee --[[@as NameExpr]]).name.text
    local form, name = text:match(STATEMENT_PLACEHOLDER:format('(%a+)', '(.+)'))
    return name, form == 'list'
  end
  if node.kind ~= 'NameExpr' then return nil, false end
  local text = (node --[[@as NameExpr]]).name.text
  local form, name = text:match(PLACEHOLDER:format('(%a+)', '(.+)'))
  if form ~= 'one' and form ~= 'list' then return nil, false end
  return name, form == 'list'
end

---@param node Node
---@param name string
---@return any
local function value_of(node, name)
  local fields = node --[[@as table<string, any>]]
  local value = fields[name]
  if name == 'op' and value == nil and fields.arguments then return '(' end
  return value
end

---@type fun(pattern: Node, node: Node, captures: table<string, Capture>?): boolean
local match

---@param a Capture
---@param b Capture
---@return boolean
local function same_code(a, b)
  if a.kind or b.kind then
    return a.kind ~= nil and b.kind ~= nil and match(a --[[@as Node]], b --[[@as Node]], nil)
  end
  local items, others =
    a, --[[@as Node[] ]]
    b --[[@as Node[] ]]
  if #items ~= #others then return false end
  for i, node in ipairs(items) do
    if
      not match(node, others[i] --[[@as Node]], nil)
    then
      return false
    end
  end
  return true
end

---@param captures table<string, Capture>
---@param name string
---@param code Capture
---@return boolean
local function bind_or_compare(captures, name, code)
  local bound = captures[name] --[[@as Capture?]]
  if bound then return same_code(bound, code) end
  captures[name] = code
  return true
end

---@param captures table<string, Capture>
---@return table<string, Capture>
local function snapshot(captures)
  local copy = {}
  for name, code in pairs(captures) do
    copy[name] = code
  end
  return copy
end

---@param captures table<string, Capture>
---@param copy table<string, Capture>
local function restore(captures, copy)
  for name in pairs(captures) do
    captures[name] = nil
  end
  for name, code in pairs(copy) do
    captures[name] = code
  end
end

---@param want Node[]
---@param got Node[]
---@param captures table<string, Capture>?
---@return boolean
local function match_items(want, got, captures)
  local function from(i, j)
    local item = want[i]
    if not item then return j > #got end
    local name, is_list = placeholder(item)
    if not (captures and name and is_list) then
      return got[j] ~= nil and match(item, got[j], captures) and from(i + 1, j + 1)
    end
    for stop = j - 1, #got do
      local saved = snapshot(captures)
      if bind_or_compare(captures, name, { unpack(got, j, stop) }) and from(i + 1, stop + 1) then
        return true
      end
      restore(captures, saved)
    end
    return false
  end
  return from(1, 1)
end

---@param pattern Node
---@param node Node
---@param field NodeField
---@param captures table<string, Capture>?
---@return boolean
local function match_field(pattern, node, field, captures)
  local want = (pattern --[[@as table<string, any>]])[field.name]
  local got = (node --[[@as table<string, any>]])[field.name]
  if field.role == 'value' then
    return value_of(pattern, field.name) == value_of(node, field.name)
  end
  if field.role == 'token' then return not IS_LEAF[node.kind] or want.text == got.text end
  if want == nil or got == nil then return want == got end
  if not field.list then return match(want, got, captures) end
  return match_items(want, got, captures)
end

---@param pattern Node
---@param node Node
---@param captures table<string, Capture>? nil compares `pattern` as plain code
---@return boolean
function match(pattern, node, captures)
  local name = placeholder(pattern)
  if captures and name then return bind_or_compare(captures, name, node) end

  if pattern.kind ~= node.kind then return false end
  for _, field in ipairs(ast.fields[node.kind]) do
    if not match_field(pattern, node, field, captures) then return false end
  end
  return true
end

---@param text string
---@return Statement[] statements
---@return Diagnostic[] errors
local function parse_statements(text)
  while true do
    local parser = Parser.new(text)
    local statements = parser:chunk().body.body
    ---@type integer?
    local at = nil
    for _, err in ipairs(parser.errors) do
      if err.message == STATEMENT_ERROR then
        at = text:sub(1, err.start - 1):find '__nvl_%a+_[%w_]+%s*$'
        if at then break end
      end
    end
    if not at then return statements, parser.errors end
    local identifier = assert(text:match('^[%w_]+', at))
    local form, name = identifier:match(PLACEHOLDER:format('(%a+)', '(.+)'))
    local statement = STATEMENT_PLACEHOLDER:format(form, name) .. '()'
    text = text:sub(1, at - 1) .. statement .. text:sub(at + #identifier)
  end
end

---@param text string
---@return Node root
---@return string parsed the text whose offsets `root` uses
local function parse_pattern(text)
  local source = text
    :gsub('%$%$%$([%a_][%w_]*)', PLACEHOLDER:format('list', '%1'))
    :gsub('%$([%a_][%w_]*)', PLACEHOLDER:format('one', '%1'))

  local returns, return_errors = parse_statements('return ' .. source)
  local returned = returns[1] --[[@as ReturnStmt?]]
  if #return_errors == 0 and #returns == 1 and returned and #returned.values == 1 then
    return returned.values[1], --[[@as Node]]
      'return ' .. source
  end

  local statements, errors = parse_statements(source)
  if #errors == 0 and #statements == 1 then return statements[1], source end
  local reason = errors[1] and errors[1].message or 'expected one expression or statement'
  error(('invalid pattern %q: %s'):format(text, reason), 3)
end

---@class Match
---@field node Node
---@field captures table<string, Capture>

---@class Pattern
---@field root Node
local Pattern = {}
Pattern.__index = Pattern

---@param root Node
---@return Match[]
function Pattern:find(root)
  local matches = {}
  visit(root, {
    Node = function(node)
      local captures = {}
      if match(self.root, node, captures) then
        matches[#matches + 1] = { node = node, captures = captures }
      end
    end,
  })
  return matches
end

---@param text string
---@return Pattern
local function pattern(text) return setmetatable({ root = (parse_pattern(text)) }, Pattern) end

local LOWEST, HIGHEST = 0, math.huge

---@param node Node
---@return BinaryOperator?
local function binary_operator(node)
  if node.kind ~= 'OperatorExpr' then return nil end
  local operator = node --[[@as OperatorExpr]]
  if not operator.left or not operator.op then return nil end
  return Parser.BINARY_OPERATORS[
    operator.op --[[@as string]]
  ]
end

---@param node Node
---@return number left
---@return number right
local function reach(node)
  if node.kind == 'ConditionalExpr' then return LOWEST, LOWEST end
  if node.kind == 'ArrowFunctionExpr' then return HIGHEST, LOWEST end
  if node.kind ~= 'OperatorExpr' then return HIGHEST, HIGHEST end
  if
    not (node --[[@as OperatorExpr]]).left
  then
    return HIGHEST, Parser.UNARY_BINDING_POWER
  end
  local binary = binary_operator(node)
  if not binary then return HIGHEST, HIGHEST end
  return binary.left, binary.right
end

---@param node Node
---@return boolean
local function can_be_indexed(node)
  if node.kind == 'NameExpr' or node.kind == 'ParenExpr' then return true end
  if node.kind ~= 'OperatorExpr' then return false end
  return (node --[[@as OperatorExpr]]).left ~= nil and not binary_operator(node)
end

---@param code Node
---@param slot Node
---@param parent Node?
---@return boolean
local function needs_parentheses(code, slot, parent)
  if not parent or parent.kind ~= 'OperatorExpr' then return false end
  local operator = parent --[[@as OperatorExpr]]
  local binary = binary_operator(parent)
  local left, right = reach(code)
  if operator.left == slot then
    if binary then return binary.left > right end
    return not can_be_indexed(code)
  end
  if operator.right ~= slot then return false end
  if not operator.left then return math.min(left, right) <= Parser.UNARY_BINDING_POWER end
  return binary ~= nil and math.min(left, right) <= binary.right
end

---@param source string
---@param capture Capture
---@return string
local function source_of(source, capture)
  if capture.kind then
    local node = capture --[[@as Node]]
    return source:sub(node.start, node.stop)
  end
  local items = capture --[[@as Node[] ]]
  local first, last = items[1], items[#items]
  if not first or not last then return '' end
  return source:sub(first.start, last.stop)
end

---@param root Node
---@param text string
---@param captures table<string, Capture>
---@param source string
---@return string
local function render(root, text, captures, source)
  local edits, growth = {}, 0
  visit(root, {
    Node = function(node, parent)
      local name = placeholder(node)
      if not name then return nil end
      local capture = captures[name]
      if not capture then
        error(('the template uses $%s, which the pattern does not capture'):format(name), 0)
      end
      local filled = source_of(source, capture)
      if
        capture.kind and needs_parentheses(capture --[[@as Node]], node, parent)
      then
        filled = '(' .. filled .. ')'
      end
      edits[#edits + 1] = { start = node.start, stop = node.stop, text = filled }
      growth = growth + #filled - (node.stop - node.start + 1)
      return 'skip'
    end,
  })
  return apply_edits(text, edits):sub(root.start, root.stop + growth)
end

---Replace each match of `pattern_text` in `source` with `template_text`, filled
---in with the source text of the pattern's captures. A match inside another
---match is left alone, so callers rewrite nested code by calling this again
---until the count is 0.
---@param source string
---@param pattern_text string
---@param template_text string
---@return string rewritten
---@return integer count
local function rewrite(source, pattern_text, template_text)
  local matches = pattern(pattern_text):find(Parser.new(source):chunk())
  local template, template_source = parse_pattern(template_text)
  local edits, covered_until = {}, 0
  for _, found in ipairs(matches) do
    if found.node.start > covered_until then
      local text = render(template, template_source, found.captures, source)
      edits[#edits + 1] = { start = found.node.start, stop = found.node.stop, text = text }
      covered_until = found.node.stop
    end
  end
  return apply_edits(source, edits), #edits
end

return { pattern = pattern, rewrite = rewrite }
