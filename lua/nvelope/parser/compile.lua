local Lexer = require 'nvelope.parser.lexer'
local Parser = require 'nvelope.parser.parser'
local TokenKind = require('nvelope.parser.token').TokenKind
local apply_edits = require 'nvelope.parser.edit'
local visit = require 'nvelope.parser.visit'

local MAX_PASSES = 10000

---@param at { line: integer, column: integer }
---@param message string
local function fail(at, message)
  error(('cannot compile: %d:%d: %s'):format(at.line, at.column, message), 0)
end

---@param source string
---@return Chunk
local function parsed(source)
  local parser = Parser.new(source)
  local chunk = parser:chunk()
  local first = parser.errors[1]
  if first then fail(first, first.message) end
  return chunk
end

local SPELLINGS = { ['&&'] = 'and', ['||'] = 'or', ['!='] = '~=', ['!'] = 'not' }

---@type table<string, string?>
local BIT_FUNCTIONS = {
  ['&'] = 'bit.band',
  ['|'] = 'bit.bor',
  ['~'] = 'bit.bxor',
  ['<<'] = 'bit.lshift',
  ['>>'] = 'bit.rshift',
  ['~>>'] = 'bit.arshift',
}

---@param source string
---@param from integer
---@param to integer
---@return string
local function gap_unless_spaces(source, from, to)
  local text = source:sub(from, to)
  if text:find '^[ \t]*$' then return '' end
  return text
end

---@param source string
---@param token Token
---@param word string
---@return Edit
local function replace_token_spaced(source, token, word)
  if word:find '^%a' then
    if source:sub(token.start - 1, token.start - 1):find '[%w_]' then word = ' ' .. word end
    if source:sub(token.stop + 1, token.stop + 1):find '[%w_]' then word = word .. ' ' end
  end
  return { start = token.start, stop = token.stop, text = word }
end

---@param source string
---@param node Node
---@return string
local function text_of(source, node) return source:sub(node.start, node.stop) end

---@param node Node
---@param text string
---@return Edit[]
local function replace(node, text) return { { start = node.start, stop = node.stop, text = text } } end

---@param source string
---@param base string
---@return string
local function fresh_name(source, base)
  local name, count = base, 0
  while source:find(name, 1, true) do
    count = count + 1
    name = base .. count
  end
  return name
end

---@param node Node
---@return boolean
local function uses_vararg(node)
  local found = false
  visit(node, {
    VarargExpr = function()
      found = true
      return 'stop'
    end,
    FunctionBody = function() return 'skip' end,
    ArrowFunctionExpr = function() return 'skip' end,
  })
  return found
end

---@param node OperatorExpr
---@param source string
---@return Edit[]
local function lower_coalesce(node, source)
  local value = fresh_name(source, '__nvl_value')
  local varargs = uses_vararg(node) and ', ...' or ''
  local text = ('(function(%s%s) if %s == nil then return (%s) end return %s end)(%s%s)'):format(
    value,
    varargs,
    value,
    text_of(source, node.right --[[@as Expression]]),
    value,
    text_of(source, node.left --[[@as Expression]]),
    varargs
  )
  return replace(node, text)
end

---@type table<string, boolean>
local INDEX_OPS =
  { ['.'] = true, ['?.'] = true, ['['] = true, ['?.['] = true, [':'] = true, ['?.:'] = true }

---@param node Node?
---@return boolean
local function is_suffix(node)
  if not node or node.kind ~= 'OperatorExpr' then return false end
  local operator = node --[[@as OperatorExpr]]
  return operator.left ~= nil
    and (
      operator.arguments ~= nil
      or INDEX_OPS[
        operator.op --[[@as string]] or ''
      ] == true
    )
end

---@param node OperatorExpr
---@return OperatorExpr?
local function deepest_guard(node)
  ---@type OperatorExpr?
  local guard = nil
  local current = node --[[@as Node?]]
  while is_suffix(current) do
    local suffix = current --[[@as OperatorExpr]]
    if suffix.op and suffix.op:sub(1, 2) == '?.' then guard = suffix end
    current = suffix.left
  end
  return guard
end

---@param guard OperatorExpr
---@return boolean
local function is_method_call(guard)
  local base = guard.left --[[@as Expression]]
  return guard.arguments ~= nil
    and base.kind == 'OperatorExpr'
    and (base --[[@as OperatorExpr]]).op == ':'
end

---@param guard OperatorExpr a call through `?.`
---@param source string
---@return string
local function arguments_of(guard, source)
  local arguments = guard.arguments --[[@as Expression[] ]]
  if not guard.close then
    return text_of(source, arguments[1] --[[@as Expression]])
  end
  local open = guard.op_tokens[#guard.op_tokens]
  local text = source:sub(open.stop + 1, guard.close.start - 1)
  if text:find '^%s*$' then return '' end
  return text
end

---@param guard OperatorExpr
---@param node OperatorExpr
---@param source string
---@return string
local function unguarded_chain(guard, node, source)
  local base = guard.left --[[@as Expression]]
  local nav = guard.op_tokens[1] --[[@as Token]]
  local dot = (guard.op == '?.' and not guard.arguments) and '.' or ''
  return source:sub(base.stop + 1, nav.start - 1) .. dot .. source:sub(nav.stop + 1, node.stop)
end

---@param node OperatorExpr
---@param guard OperatorExpr
---@param parent Node?
---@param source string
---@return Edit[]
local function lower_first_navigation(node, guard, parent, source)
  local value = fresh_name(source, '__nvl_value')
  local varargs = uses_vararg(node) and ', ...' or ''
  local base = guard.left --[[@as Expression]]
  local rest, argument
  if is_method_call(guard) then
    local method = base --[[@as OperatorExpr]]
    local found = fresh_name(source, '__nvl_method')
    local arguments = arguments_of(guard, source)
    rest = ('local %s = %s.%s if %s == nil then return nil end return %s(%s%s)%s'):format(
      found,
      value,
      text_of(source, method.right --[[@as Expression]]),
      found,
      found,
      value,
      arguments == '' and '' or ', ' .. arguments,
      source:sub(guard.stop + 1, node.stop)
    )
    argument = text_of(source, method.left --[[@as Expression]])
  else
    local chain = unguarded_chain(guard, node, source)
    rest = ('if %s == nil then return nil end return %s%s'):format(value, value, chain)
    argument = text_of(source, base)
  end
  local text = ('(function(%s%s) %s end)(%s%s)'):format(value, varargs, rest, argument, varargs)
  if parent and parent.kind == 'CallStmt' then text = ('do %s end'):format(text) end
  return replace(node, text)
end

---@param node OperatorExpr
---@param parent Node?
---@param source string
---@return Edit[]?
local function lower_operator(node, parent, source)
  if node.op == '??' then return lower_coalesce(node, source) end
  local guard = deepest_guard(node)
  if guard then return lower_first_navigation(node, guard, parent, source) end

  local token = node.op_tokens[1]
  if not token then return nil end
  local spelled = SPELLINGS[token.text]
  if spelled then return { replace_token_spaced(source, token, spelled) } end

  local bit_function = BIT_FUNCTIONS[node.op]
  if not bit_function or not node.right or node.arguments then return nil end
  local right = node.right --[[@as Expression]]
  local operand = source:sub(token.stop + 1, right.stop)
  if not node.left then
    local text = ('bit.bnot(%s)'):format(operand:gsub('^[ \t]+', ''))
    return replace(node, text)
  end
  local left = node.left --[[@as Expression]]
  local first = text_of(source, left) .. gap_unless_spaces(source, left.stop + 1, token.start - 1)
  local text = ('%s(%s,%s)'):format(bit_function, first, operand)
  return replace(node, text)
end

---@param node CompoundAssignStmt
---@param source string
---@return Edit[]
local function lower_compound(node, source)
  local target = node.target
  local op_start = (node.op_tokens[1] --[[@as Token]]).start
  local value = source:sub(node.op_tokens[#node.op_tokens].stop + 1, node.value.stop)

  ---@param read string
  ---@return string
  local function combine(read)
    local bit_function = BIT_FUNCTIONS[node.op]
    if bit_function then return ('%s(%s,%s)'):format(bit_function, read, value) end
    return ('%s %s (%s)'):format(read, node.op, (value:gsub('^[ \t]+', '')))
  end

  local text
  if target.kind == 'NameExpr' then
    text = source:sub(target.start, op_start - 1) .. '= ' .. combine(text_of(source, target))
  else
    local index = target --[[@as OperatorExpr]]
    local object = fresh_name(source, '__nvl_object')
    local left = index.left --[[@as Expression]]
    local right = index.right --[[@as Expression]]
    local object_text = text_of(source, left)
    if index.op == '.' then
      local field = ('%s.%s'):format(object, text_of(source, right))
      text = ('do local %s = %s; %s = %s end'):format(object, object_text, field, combine(field))
    else
      local key = fresh_name(source, '__nvl_key')
      local slot = ('%s[%s]'):format(object, key)
      local key_text = text_of(source, right)
      text = ('do local %s, %s = %s, %s; %s = %s end'):format(
        object,
        key,
        object_text,
        key_text,
        slot,
        combine(slot)
      )
    end
  end
  return replace(node, text)
end

---@param node ArrowFunctionExpr
---@param source string
---@return Edit[]
local function lower_arrow(node, source)
  local params = vim.tbl_map(function(param) return param.name.text end, node.params)
  if node.vararg_token then params[#params + 1] = '...' end
  local header = ('function(%s)'):format(table.concat(params, ', '))
  local text
  if node.do_token then
    local end_token = node.end_token --[[@as Token]]
    text = header .. source:sub(node.do_token.stop + 1, end_token.start - 1) .. 'end'
  else
    local body = node.body --[[@as Expression]]
    text = ('%s return %s end'):format(header, text_of(source, body))
  end
  return replace(node, text)
end

---@param node ConditionalExpr
---@param source string
---@return Edit[]
local function lower_conditional(node, source)
  local text = ('((%s) and {%s} or {%s})[1]'):format(
    text_of(source, node.condition),
    text_of(source, node.consequent),
    text_of(source, node.alternate)
  )
  return replace(node, text)
end

---@param node LocalStmt|LocalFunctionStmt
---@return Edit[]?
local function lower_const(node)
  local keyword = node.keyword
  if keyword.text ~= 'const' then return nil end
  return { { start = keyword.start, stop = keyword.stop, text = 'local' } }
end

---@type table<string, boolean>
local LOOPS = { WhileStmt = true, RepeatStmt = true, NumericForStmt = true, GenericForStmt = true }

---@param loop WhileStmt|RepeatStmt|NumericForStmt|GenericForStmt
---@return ContinueStmt[] continues
---@return BreakStmt[] breaks
local function own_exits(loop)
  local continues, breaks = {}, {}
  visit(loop.body, {
    Node = function(node)
      if LOOPS[node.kind] or node.kind == 'FunctionBody' or node.kind == 'ArrowFunctionExpr' then
        return 'skip'
      end
      if node.kind == 'ContinueStmt' then continues[#continues + 1] = node end
      if node.kind == 'BreakStmt' then breaks[#breaks + 1] = node end
      return nil
    end,
  })
  return continues, breaks
end

---A `repeat` loop's condition sees the locals its body declares, and the
---lowering moves that body into a block of its own.
---@param loop RepeatStmt
---@return string? name
local function body_local_read_by_until(loop)
  ---@type table<string, boolean>
  local declared = {}
  for _, statement in ipairs(loop.body.body) do
    if statement.kind == 'LocalStmt' then
      for _, name in
        ipairs((statement --[[@as LocalStmt]]).names)
      do
        declared[name.name.text] = true
      end
    elseif statement.kind == 'LocalFunctionStmt' then
      declared[
        (statement --[[@as LocalFunctionStmt]]).name.name.text
      ] = true
    end
  end
  local read = nil
  visit(loop.condition, {
    NameExpr = function(node)
      if not declared[node.name.text] then return nil end
      read = node.name.text
      return 'stop'
    end,
  })
  return read
end

---@param loop WhileStmt|RepeatStmt|NumericForStmt|GenericForStmt
---@param source string
---@return Edit[]?
local function lower_continues(loop, source)
  local continues, breaks = own_exits(loop)
  if #continues == 0 then return nil end
  if loop.kind == 'RepeatStmt' then
    local read = body_local_read_by_until(loop --[[@as RepeatStmt]])
    if read then
      fail(
        continues[1] --[[@as ContinueStmt]],
        ("continue in a repeat loop whose until condition reads the body's local '%s'"):format(read)
      )
    end
  end

  local opener = (loop.kind == 'RepeatStmt' and loop.keyword or loop.do_token) --[[@as Token]]
  local closer = (loop.kind == 'RepeatStmt' and loop.until_token or loop.end_token) --[[@as Token]]
  local open, close = ' repeat', 'until true '
  local exit = 'do break end'
  if #breaks > 0 then
    local flag = fresh_name(source, '__nvl_break')
    open = (' local %s = false repeat'):format(flag)
    close = ('until true if %s then break end '):format(flag)
    exit = ('do %s = true break end'):format(flag)
  end

  local edits = {
    { start = opener.stop + 1, stop = opener.stop, text = open },
    { start = closer.start, stop = closer.start - 1, text = close },
  }
  for _, continue in ipairs(continues) do
    vim.list_extend(edits, replace(continue, 'do break end'))
  end
  for _, statement in ipairs(breaks) do
    vim.list_extend(edits, replace(statement, exit))
  end
  return edits
end

---@param block Block
---@return Edit[]?
local function lower_semicolons(block)
  local edits = {}
  for i, statement in ipairs(block.body) do
    local previous = block.body[i - 1]
    if statement.kind == 'EmptyStmt' and (not previous or previous.kind == 'EmptyStmt') then
      edits[#edits + 1] = { start = statement.start, stop = statement.stop, text = '' }
    end
  end
  if #edits == 0 then return nil end
  return edits
end

---@param statement AssignStmt|CompoundAssignStmt
---@param target Expression
---@param source string
---@return Edit[]?
local function lower_assignment_skipped_on_nil(statement, target, source)
  if target.kind ~= 'OperatorExpr' then return nil end
  local guard = deepest_guard(target --[[@as OperatorExpr]])
  if not guard then return nil end
  local base = guard.left --[[@as Expression]]
  if is_method_call(guard) then
    fail(guard, 'a ?. method call cannot be part of an assignment target')
  end
  local value = fresh_name(source, '__nvl_value')
  local text = ('do local %s = %s; if %s ~= nil then %s%s%s end end'):format(
    value,
    text_of(source, base),
    value,
    value,
    unguarded_chain(guard, target --[[@as OperatorExpr]], source),
    source:sub(target.stop + 1, statement.stop)
  )
  return replace(statement, text)
end

---@param chunk Chunk
---@param source string
---@return Edit[]
local function lowerings(chunk, source)
  ---@type Edit[]
  local edits = {}
  ---@param found Edit[]?
  ---@return 'skip'?
  local function take(found)
    if not found then return nil end
    vim.list_extend(edits, found)
    return 'skip'
  end
  visit(chunk, {
    OperatorExpr = function(node, parent) return take(lower_operator(node, parent, source)) end,
    LocalStmt = function(node) return take(lower_const(node)) end,
    LocalFunctionStmt = function(node) return take(lower_const(node)) end,
    AssignStmt = function(node)
      if #node.targets ~= 1 then return nil end
      return take(
        lower_assignment_skipped_on_nil(node, node.targets[1] --[[@as Expression]], source)
      )
    end,
    CompoundAssignStmt = function(node)
      return take(
        lower_assignment_skipped_on_nil(node, node.target, source) or lower_compound(node, source)
      )
    end,
    ArrowFunctionExpr = function(node) return take(lower_arrow(node, source)) end,
    ConditionalExpr = function(node) return take(lower_conditional(node, source)) end,
    WhileStmt = function(node) return take(lower_continues(node, source)) end,
    RepeatStmt = function(node) return take(lower_continues(node, source)) end,
    NumericForStmt = function(node) return take(lower_continues(node, source)) end,
    GenericForStmt = function(node) return take(lower_continues(node, source)) end,
    ContinueStmt = function(node) fail(node, 'continue outside a loop') end,
    GotoStmt = function(node) fail(node, 'Lua 5.1 has no goto') end,
    LabelStmt = function(node) fail(node, 'Lua 5.1 has no labels') end,
    Block = function(node) return take(lower_semicolons(node)) end,
  })
  return edits
end

---@param token Token
---@return string
local function lowered_number(token)
  local text = token.text:gsub('_', '')
  local lower = text:lower()
  if lower:find 'll[u]?$' then fail(token, 'Lua 5.1 has no 64-bit integer literals') end
  if lower:find 'i$' then fail(token, 'Lua 5.1 has no imaginary number literals') end

  local value = nil
  if lower:find '^0b' then value = tonumber(lower:sub(3), 2) end
  if lower:find '^0x.*[.p]' then value = tonumber(lower) end
  if not value then return text end
  if value % 1 == 0 then return ('%.0f'):format(value) end
  return ('%.17g'):format(value)
end

---@param code integer
---@return string
local function utf8_escapes(code)
  if code < 0x80 then return ('\\%03d'):format(code) end
  local continuations = {}
  local prefix, limit = 0xC0, 0x1F
  while true do
    table.insert(continuations, 1, ('\\%03d'):format(0x80 + code % 64))
    code = math.floor(code / 64)
    if code <= limit then break end
    prefix, limit = math.floor(prefix / 2) + 0x80, math.floor(limit / 2)
  end
  return ('\\%03d'):format(prefix + code) .. table.concat(continuations)
end

---Write the escapes that only LuaJIT reads, `\x`, `\z`, and `\u{}`, the way
---Lua 5.1 reads them: Lua 5.1 loads them without an error but gives other text.
---@param text string a short string token
---@return string
local function lowered_escapes(text)
  local parts, index = {}, 1
  while true do
    local slash = text:find('\\', index, true)
    if not slash then
      parts[#parts + 1] = text:sub(index)
      return table.concat(parts)
    end
    parts[#parts + 1] = text:sub(index, slash - 1)
    local escape = text:sub(slash + 1, slash + 1)
    if escape == 'x' then
      parts[#parts + 1] = ('\\%03d'):format(tonumber(text:sub(slash + 2, slash + 3), 16))
      index = slash + 4
    elseif escape == 'z' then
      index = text:find('%S', slash + 2) --[[@as integer]]
    elseif escape == 'u' then
      local digits, after = text:match('^{(%x+)}()', slash + 2)
      parts[#parts + 1] = utf8_escapes(tonumber(digits --[[@as string]], 16) --[[@as integer]])
      index = after --[[@as integer]]
    else
      parts[#parts + 1] = text:sub(slash, slash + 1)
      index = slash + 2
    end
  end
end

---Lua 5.1 rejects `[[` inside a `[[...]]` string or comment, so such a string
---gets the first bracket level its text does not close.
---@param text string a long string or long comment token
---@return string
local function releveled(text)
  local dashes, content = text:match '^(%-*)%[%[(.*)%]%]$'
  if not content or not content:find('[[', 1, true) then return text end
  local equals = '='
  while (content .. ']'):find(']' .. equals .. ']', 1, true) do
    equals = equals .. '='
  end
  return ('%s[%s[%s]%s]'):format(dashes, equals, content, equals)
end

---@param token Token
---@return string
local function lowered_token(token)
  local kind = token.kind
  if kind == TokenKind.Number then return lowered_number(token) end
  if kind == TokenKind.String then return lowered_escapes(token.text) end
  if kind == TokenKind.LongString or kind == TokenKind.LongComment then
    return releveled(token.text)
  end
  if kind == TokenKind.Bom or kind == TokenKind.LineDirective then return '' end
  return token.text
end

---@param source string
---@return Edit[]
local function token_lowerings(source)
  local lexer = Lexer.new(source)
  ---@type Edit[]
  local edits = {}
  local pos = 1
  while pos <= #source do
    local token = lexer:read_at(pos)
    local text = lowered_token(token)
    if text ~= token.text then
      edits[#edits + 1] = { start = token.start, stop = token.stop, text = text }
    end
    pos = token.stop + 1
  end
  return edits
end

---Lower LuaJIT's syntax to Lua 5.1, the language every Neovim build loads (see
---`:h lua-compat`); the output may call the `bit` module, which every build has.
---Each pass lowers the outermost extension forms and parses the result again,
---until a pass finds nothing left to lower. Raises on syntax that Lua 5.1
---cannot express: `goto`, labels, and 64-bit integer and imaginary literals.
---@param source string
---@param chunk Chunk? the error-free syntax tree of `source`, when the caller has it
---@return string lowered, Chunk tree the syntax tree of `lowered`
local function compile(source, chunk)
  for _ = 1, MAX_PASSES do
    chunk = chunk or parsed(source)
    local edits = lowerings(chunk, source)
    if #edits == 0 then edits = token_lowerings(source) end
    if #edits == 0 then return source, chunk end
    source, chunk = apply_edits(source, edits), nil
  end
  error(('compile did not finish after %d passes'):format(MAX_PASSES), 2)
end

return compile
