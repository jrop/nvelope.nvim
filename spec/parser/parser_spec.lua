local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local M = require 'nvelope.parser'
local TokenKind = M.TokenKind

---@param source string
---@return ParseResult
local function parse(source) return M.parse(source) end

---@param source string
---@return any
local function first_statement(source) return parse(source).ast.body.body[1] end

---@param source string
---@return any
local function return_expression(source) return first_statement('return ' .. source).values[1] end

---@param source string
---@return ParseResult
local function clean(source)
  local result = parse(source)
  assert.equal(#result.errors, 0, source)
  return result
end

describe('Parser statements', function()
  it('parses a local declaration', function()
    local statement = first_statement 'local x, y = 1, 2'
    assert.equal(statement.kind, 'LocalStmt')
    assert.equal(#statement.names, 2)
    assert.equal(statement.names[1].name.text, 'x')
    assert.equal(#statement.values, 2)
  end)

  it('parses const declarations and const functions', function()
    local declaration = first_statement 'const x, y = 1, 2'
    assert.equal(declaration.kind, 'LocalStmt')
    assert.equal(declaration.keyword.text, 'const')

    local function_declaration = first_statement 'const function f(a) return a end'
    assert.equal(function_declaration.kind, 'LocalFunctionStmt')
    assert.equal(function_declaration.keyword.text, 'const')
  end)

  it('parses local functions and function declarations', function()
    local local_function = first_statement 'local function f(a, ...) return a end'
    assert.equal(local_function.kind, 'LocalFunctionStmt')
    assert.equal(local_function.name.name.text, 'f')
    assert.ok(local_function.body.vararg_token)
    assert.equal(#local_function.body.params, 1)

    local method = first_statement 'function t:m(a) return self end'
    assert.equal(method.kind, 'FunctionStmt')
    assert.ok(method.is_method)
    assert.equal(method.target.kind, 'OperatorExpr')
    assert.equal(method.target.right.name.text, 'm')
  end)

  it('parses assignments and call statements', function()
    local assignment = first_statement 'a, b.c, (d).e = 1, 2, 3'
    assert.equal(assignment.kind, 'AssignStmt')
    assert.equal(#assignment.targets, 3)
    assert.equal(#assignment.values, 3)

    assert.equal(first_statement('print(1)').kind, 'CallStmt')
    assert.equal(first_statement('obj:method(1)').kind, 'CallStmt')
  end)

  it('parses control flow', function()
    assert.equal(first_statement('do local x = 1 end').kind, 'DoStmt')
    assert.equal(first_statement('while x do break end').kind, 'WhileStmt')
    assert.equal(first_statement('repeat x = x - 1 until x == 0').kind, 'RepeatStmt')

    local if_statement = first_statement 'if a then x() elseif b then y() else z() end'
    assert.equal(if_statement.kind, 'IfStmt')
    assert.equal(#if_statement.clauses, 2)
    assert.equal(if_statement.else_body.body[1].kind, 'CallStmt')
  end)

  it('parses numeric and generic for loops', function()
    local numeric = first_statement 'for i = 1, 10, 2 do print(i) end'
    assert.equal(numeric.kind, 'NumericForStmt')
    assert.equal(numeric.name.name.text, 'i')
    assert.equal(numeric.step.kind, 'NumberExpr')

    local generic = first_statement 'for k, v in pairs(t) do print(k, v) end'
    assert.equal(generic.kind, 'GenericForStmt')
    assert.equal(#generic.names, 2)
    assert.equal(#generic.values, 1)
  end)

  it('parses return, break, labels, and LuaJIT goto', function()
    assert.equal(first_statement('return 1, 2').kind, 'ReturnStmt')
    assert.equal(first_statement('break').kind, 'BreakStmt')
    assert.equal(first_statement('::label::').kind, 'LabelStmt')
    assert.equal(first_statement('goto label\n::label::').kind, 'GotoStmt')
  end)

  it('allows redundant semicolons after a last statement', function()
    assert.equal(#parse('do return 1;; end').errors, 0)
    assert.equal(#parse('while true do break;; end').errors, 0)
    assert.equal(#parse('while true do continue;; end').errors, 0)
  end)

  it('keeps every semicolon as an empty statement', function()
    ---@param source string
    ---@return string
    local function kinds(source)
      local body = parse(source).ast.body.body
      return table.concat(vim.tbl_map(function(node) return node.kind end, body), ' ')
    end
    assert.equal(kinds 'f();;g()', 'CallStmt EmptyStmt EmptyStmt CallStmt')
    assert.equal(kinds 'return 1;;', 'ReturnStmt EmptyStmt EmptyStmt')
    assert.equal(kinds ';', 'EmptyStmt')
  end)

  it('stores the separators of every separated list', function()
    local declaration = first_statement 'local a, b, c = 1, 2'
    assert.equal(#declaration.names_separators, 2)
    assert.equal(#declaration.values_separators, 1)
    assert.equal(declaration.values_separators[1].kind, TokenKind.Comma)

    local table_expression = return_expression '{ 1; 2, }'
    assert.equal(#table_expression.fields, 2)
    assert.equal(table_expression.fields_separators[1].kind, TokenKind.Semicolon)
    assert.equal(table_expression.fields_separators[2].kind, TokenKind.Comma)

    local trailing_semicolon = return_expression '{ 1; }'
    assert.equal(#trailing_semicolon.fields_separators, 1)
    assert.equal(trailing_semicolon.fields_separators[1].kind, TokenKind.Semicolon)

    local params = return_expression('function(a, b, ...) end').body
    assert.equal(#params.params, 2)
    assert.equal(#params.params_separators, 2)

    local loop = first_statement 'for i = 1, 2, 3 do end'
    assert.equal(loop.comma.kind, TokenKind.Comma)
    assert.equal(loop.step_comma.kind, TokenKind.Comma)
    assert.is_nil(first_statement('for i = 1, 2 do end').step_comma)

    assert.equal(#return_expression('f(a, b)').arguments_separators, 1)
    assert.equal(#first_statement('a, b = 1, 2').targets_separators, 1)
  end)

  it('keeps goto contextual', function()
    local declaration = first_statement 'local goto = 1'
    assert.equal(declaration.kind, 'LocalStmt')
    assert.equal(declaration.names[1].name.text, 'goto')
    assert.equal(first_statement('goto = 1').kind, 'AssignStmt')
    assert.equal(first_statement('goto()').kind, 'CallStmt')
  end)

  it('parses continue and keeps it contextual', function()
    assert.equal(first_statement('while true do continue end').body.body[1].kind, 'ContinueStmt')
    assert.equal(first_statement('repeat continue until true').body.body[1].kind, 'ContinueStmt')
    assert.equal(first_statement('local continue = 1').names[1].name.text, 'continue')
    assert.equal(first_statement('continue = 1').kind, 'AssignStmt')
    assert.equal(first_statement('continue()').kind, 'CallStmt')
  end)

  it('parses compound assignments', function()
    local sum = first_statement 'x += 1'
    assert.equal(sum.kind, 'CompoundAssignStmt')
    assert.equal(sum.op, '+')
    assert.equal(sum.op_tokens[1].kind, TokenKind.PlusEqual)
    assert.equal(sum.value.kind, 'NumberExpr')

    local xor = first_statement 'x ~= 1'
    assert.equal(xor.kind, 'CompoundAssignStmt')
    assert.equal(xor.op, '~')
    assert.equal(xor.op_tokens[1].kind, TokenKind.NotEqual)

    assert.equal(first_statement('x ..= "s"').op, '..')
    assert.equal(first_statement('x ~>>= 1').op, '~>>')
  end)
end)

describe('Parser expressions', function()
  it('honors operator precedence', function()
    local plus = return_expression '1 + 2 * 3'
    assert.equal(plus.kind, 'OperatorExpr')
    assert.equal(plus.op, '+')
    assert.equal(plus.op_tokens[1].kind, TokenKind.Plus)
    assert.equal(plus.right.kind, 'OperatorExpr')
    assert.equal(plus.right.op, '*')

    local and_or = return_expression 'a or b and c'
    assert.equal(and_or.op, 'or')
    assert.equal(and_or.right.op, 'and')
  end)

  it('makes exponentiation and concatenation right associative', function()
    local power = return_expression '2 ^ 3 ^ 2'
    assert.equal(power.kind, 'OperatorExpr')
    assert.equal(power.right.kind, 'OperatorExpr')
    assert.equal(power.right.op, '^')

    local concat = return_expression '1 .. 2 .. 3'
    assert.equal(concat.kind, 'OperatorExpr')
    assert.equal(concat.right.kind, 'OperatorExpr')
    assert.equal(concat.right.op, '..')
  end)

  it('binds unary operators between multiplication and exponentiation', function()
    local negation = return_expression '-2 ^ 2'
    assert.equal(negation.kind, 'OperatorExpr')
    assert.equal(negation.right.kind, 'OperatorExpr')

    local not_equal = return_expression 'not a == b'
    assert.equal(not_equal.kind, 'OperatorExpr')
    assert.equal(not_equal.op, '==')
    assert.equal(not_equal.left.kind, 'OperatorExpr')
  end)

  it('parses bitwise, shift, and alias operators', function()
    local bitwise = return_expression '1 | 2 & 3'
    assert.equal(bitwise.kind, 'OperatorExpr')
    assert.equal(bitwise.op, '|')
    assert.equal(bitwise.right.op, '&')

    local shift = return_expression '1 << 2 + 3'
    assert.equal(shift.op, '<<')
    assert.equal(shift.right.kind, 'OperatorExpr')

    assert.equal(return_expression('~a').op, '~')
  end)

  it('gives aliases their canonical operator and keeps the written token', function()
    local cases = {
      { 'a && b', 'and', TokenKind.AndAnd },
      { 'a || b', 'or', TokenKind.OrOr },
      { 'a != b', '~=', TokenKind.BangEqual },
      { '!a', 'not', TokenKind.Bang },
    }
    for _, case in ipairs(cases) do
      local expression = return_expression(case[1])
      assert.equal(expression.op, case[2], case[1])
      assert.equal(expression.op_tokens[1].kind, case[3], case[1])
    end
  end)

  it('gives coalesce the same precedence as or', function()
    local chain = return_expression 'a ?? b ?? c'
    assert.equal(chain.kind, 'OperatorExpr')
    assert.equal(chain.op, '??')
    assert.equal(chain.left.kind, 'OperatorExpr')

    local mixed = return_expression 'a or b ?? c'
    assert.equal(mixed.op, '??')
    assert.equal(mixed.left.op, 'or')
  end)

  it('parses right-associative ternaries', function()
    local ternary = return_expression 'a ? b : c ? d : e'
    assert.equal(ternary.kind, 'ConditionalExpr')
    assert.equal(ternary.alternate.kind, 'ConditionalExpr')

    local nested = return_expression 'a ? (b ? c : d) : e'
    assert.equal(nested.kind, 'ConditionalExpr')
    assert.equal(nested.consequent.kind, 'ParenExpr')
    assert.equal(nested.consequent.expression.kind, 'ConditionalExpr')

    assert.ok(#parse('return a ? b:c() : d').errors > 0)
    assert.equal(#parse('return a ? (b:c()) : d').errors, 0)
  end)

  it('combines a ?. with the opener after it into one suffix operator', function()
    ---@param tokens Token[]
    ---@return string
    local function kinds(tokens)
      return table.concat(vim.tbl_map(function(token) return token.kind end, tokens), ' ')
    end
    local cases = {
      { 'a?.b', 'OperatorExpr', '?.', 'Nav' },
      { 'a?.[1]', 'OperatorExpr', '?.[', 'Nav LBracket' },
      { 'a?.(1)', 'OperatorExpr', '?.(', 'Nav LParen' },
      { 'a?."x"', 'OperatorExpr', '?.', 'Nav' },
      { 'a?.{}', 'OperatorExpr', '?.', 'Nav' },
      { 'a. b', 'OperatorExpr', '.', 'Dot' },
      { 'a[1]', 'OperatorExpr', '[', 'LBracket' },
      { 'f(1)', 'OperatorExpr', '(', 'LParen' },
    }
    for _, case in ipairs(cases) do
      local expression = return_expression(case[1])
      assert.equal(expression.kind, case[2], case[1])
      assert.equal(expression.op, case[3], case[1])
      assert.equal(kinds(expression.op_tokens), case[4], case[1])
    end

    local sugar = return_expression 'f "x"'
    assert.is_nil(sugar.op)
    assert.equal(#sugar.op_tokens, 0)
  end)

  it('allows comments and whitespace inside a combined operator, as LuaJIT does', function()
    local spaced = return_expression 'a?. [1]'
    assert.equal(spaced.op, '?.[')
    local commented = return_expression 'a?.--[[x]](1)'
    assert.equal(commented.op, '?.(')
    assert.equal(commented.op_tokens[2].skipped[1].kind, TokenKind.LongComment)
  end)

  it('stores each ?. once, on the access it is written in', function()
    local field = return_expression 'a?.b.c'
    assert.equal(field.op, '.')
    assert.equal(field.left.op, '?.')

    local index = return_expression 'a?.[1]?.[2]'
    assert.equal(index.op, '?.[')
    assert.equal(index.left.op, '?.[')
    assert.ok(index.op_tokens[1] ~= index.left.op_tokens[1])
    assert.ok(#parse('return a?..b').errors > 0)
  end)

  it('parses arrow functions', function()
    local single = return_expression 'x -> x + 1'
    assert.equal(single.kind, 'ArrowFunctionExpr')
    assert.equal(#single.params, 1)
    assert.is_nil(single.do_token)
    assert.equal(single.body.kind, 'OperatorExpr')

    local params = return_expression '|x, ...| -> x'
    assert.equal(#params.params, 1)
    assert.ok(params.vararg_token)

    assert.equal(#return_expression('|| -> 1').params, 0)

    local block = return_expression 'x -> do return x end'
    assert.ok(block.do_token)
    assert.equal(block.body.kind, 'Block')
    assert.equal(block.end_token.kind, TokenKind.End)
  end)

  it("enforces Lua 5.1's call newline rule", function()
    assert.ok(#parse('f\n(1)').errors > 0)
    assert.ok(#parse('f()\n(1)').errors > 0)
    assert.ok(#parse('a:b\n(1)').errors > 0)
    assert.ok(#parse('a?.\n(1)').errors > 0)
    assert.ok(#parse('(f)\n(1)').errors > 0)
    assert.equal(#parse('f(\n1)').errors, 0)
    assert.equal(#parse('f\n{}').errors, 0)
    assert.equal(#parse('f\n"x"').errors, 0)
  end)

  it('represents every operator application with one node kind', function()
    local unary = return_expression '-a'
    assert.equal(unary.kind, 'OperatorExpr')
    assert.is_nil(unary.left)
    assert.equal(unary.right.kind, 'NameExpr')

    local binary = return_expression 'a + b'
    assert.equal(binary.kind, 'OperatorExpr')
    assert.equal(binary.left.kind, 'NameExpr')
    assert.equal(binary.right.kind, 'NameExpr')

    local index = return_expression 'a[b]'
    assert.equal(index.kind, 'OperatorExpr')
    assert.is_nil(index.arguments)
    assert.equal(index.right.kind, 'NameExpr')
    assert.equal(index.close.kind, TokenKind.RBracket)

    local call = return_expression 'f(x)'
    assert.equal(call.kind, 'OperatorExpr')
    assert.is_nil(call.right)
    assert.equal(call.arguments[1].kind, 'NameExpr')
    assert.equal(call.close.kind, TokenKind.RParen)
  end)

  it('parses calls, indexes, and call sugar', function()
    local index = return_expression 'f(1)(2).x'
    assert.equal(index.kind, 'OperatorExpr')
    assert.equal(index.left.kind, 'OperatorExpr')

    local string_call = return_expression 'f "x"'
    assert.equal(string_call.kind, 'OperatorExpr')
    assert.equal(string_call.arguments[1].kind, 'StringExpr')

    local table_call = return_expression 'f {}'
    assert.equal(table_call.kind, 'OperatorExpr')
    assert.is_nil(table_call.close)
    assert.equal(table_call.arguments[1].kind, 'TableExpr')

    local method_string = return_expression 'obj:method "x"'
    assert.is_nil(method_string.op)
    assert.equal(method_string.left.op, ':')
    assert.equal(method_string.arguments[1].kind, 'StringExpr')

    local method_table = return_expression 'obj:method {}'
    assert.equal(method_table.left.op, ':')
    assert.equal(method_table.arguments[1].kind, 'TableExpr')

    local method_long = return_expression 'io.stderr:write[[x]]'
    assert.equal(method_long.left.op, ':')
    assert.equal(method_long.arguments[1].kind, 'StringExpr')
  end)

  it('parses a method call as a call whose callee is a : access', function()
    local method = return_expression 'obj:method(1)'
    assert.equal(method.kind, 'OperatorExpr')
    assert.equal(method.op, '(')
    assert.equal(method.left.kind, 'OperatorExpr')
    assert.equal(method.left.op, ':')
    assert.equal(method.left.right.name.text, 'method')
    assert.equal(method.left.left.name.text, 'obj')
  end)

  it('accepts ?. on either side of a method name, as LuaJIT does', function()
    local cases = {
      { 'a?.:m()', '?.:', '(' },
      { 'a:m?.()', ':', '?.(' },
      { 'a:m?."x"', ':', '?.' },
      { 'a:m?.{}', ':', '?.' },
      { 'a?.:m?.()', '?.:', '?.(' },
    }
    for _, case in ipairs(cases) do
      assert.equal(#parse('return ' .. case[1]).errors, 0, case[1])
      local call = return_expression(case[1])
      assert.equal(call.kind, 'OperatorExpr', case[1])
      assert.equal(call.left.op, case[2], case[1])
      assert.equal(call.op, case[3], case[1])
    end
    assert.ok(#parse('return a:m?.b').errors > 0)
  end)

  it('requires a prefix expression before a postfix operator', function()
    assert.ok(#parse('return {}[1]').errors > 0)
    assert.equal(#parse('return ({})[1]').errors, 0)
  end)

  it('parses table fields in all three styles', function()
    local table_expression = return_expression '{ a = 1, [2] = 3, 4, }'
    assert.equal(table_expression.kind, 'TableExpr')
    assert.equal(#table_expression.fields, 3)
    assert.equal(table_expression.fields[1].style, 'named')
    assert.equal(table_expression.fields[1].key.kind, 'NameExpr')
    assert.equal(table_expression.fields[2].style, 'indexed')
    assert.equal(table_expression.fields[2].key.kind, 'NumberExpr')
    assert.equal(table_expression.fields[3].style, 'positional')

    local positional_name = return_expression '{ a }'
    assert.equal(positional_name.fields[1].style, 'positional')
    assert.equal(positional_name.fields[1].value.kind, 'NameExpr')
  end)

  it('parses function expressions', function()
    local function_expression = return_expression 'function(a, b, ...) return a end'
    assert.equal(function_expression.kind, 'FunctionExpr')
    assert.equal(#function_expression.body.params, 2)
    assert.equal(function_expression.body.vararg_token.kind, TokenKind.Ellipsis)
  end)
end)

describe('Parser LuaJIT literals', function()
  it('keeps raw numeric text in the AST', function()
    local value = first_statement('local x = 0x1p4').values[1]
    assert.equal(value.kind, 'NumberExpr')
    assert.equal(value.token.text, '0x1p4')

    assert.equal(first_statement('local x = 1ULL').values[1].kind, 'NumberExpr')
    assert.equal(first_statement('local x = 0b101').values[1].kind, 'NumberExpr')
  end)

  it('keeps string escapes raw in the AST', function()
    local value = first_statement('local x = "\\u{1F600}"').values[1]
    assert.equal(value.kind, 'StringExpr')
    assert.equal(value.token.text, '"\\u{1F600}"')
  end)
end)

describe('Parser diagnostics', function()
  it('reports a missing name without raising', function()
    local result = parse 'local = 1'
    assert.equal(#result.errors, 1)
    ---@type any[]
    local errors = result.errors
    assert.equal(errors[1].line, 1)
    assert.equal(errors[1].column, 7)
    assert.contains(errors[1].message, "expected a name after 'local'")
  end)

  it('recovers and reports several errors from one chunk', function()
    local result = parse 'local = 1\nif then\nend\nlocal y = )\nprint(y)\n'
    assert.equal(#result.errors, 4)
    ---@type any[]
    local errors = result.errors
    assert.equal(errors[1].line, 1)
    assert.equal(errors[2].line, 2)
    assert.equal(errors[3].line, 3)
    assert.equal(errors[4].line, 4)
  end)

  it('rejects invalid assignment targets', function()
    assert.ok(#parse('a() = 1').errors > 0)
    assert.ok(#parse('f"x" = 2').errors > 0)
    assert.ok(#parse('(a) = 1').errors > 0)
    assert.equal(#parse('a.b = 1').errors, 0)
    assert.equal(#parse('f{}[1] = 2').errors, 0)
  end)

  it('allows safe navigation on single assignment targets only', function()
    assert.equal(#parse('a?.b = 1').errors, 0)
    assert.equal(#parse('a?.b += 1').errors, 0)
    assert.equal(#parse('a?.b.c = 1').errors, 0)
    assert.ok(#parse('a?.b, c = 1, 2').errors > 0)
    assert.ok(#parse('a, b?.c = 1, 2').errors > 0)
    assert.ok(#parse('a?.b.c, d = 1, 2').errors > 0)
    assert.ok(#parse('a?.b().c, d = 1, 2').errors > 0)
    assert.equal(#parse('(a?.b).c, d = 1, 2').errors, 0)
  end)

  it('rejects expression statements that are not calls', function()
    ---@type any[]
    local errors = parse('a.b').errors
    assert.equal(#errors, 1)
    assert.contains(errors[1].message, 'expression statements must be function calls')
  end)

  it('rejects a safe-navigation method call in a ternary consequent', function()
    ---@type any[]
    local errors = parse('return a ? b?.:m() : c').errors
    assert.ok(#errors > 0)
    assert.contains(errors[1].message, 'method calls are not allowed in this position')
  end)

  it('requires a separator between table fields', function()
    ---@type any[]
    local errors = parse('return { 1 2 }').errors
    assert.ok(#errors > 0)
    assert.contains(errors[1].message, "expected ',' or '}' in a table constructor")
  end)

  it('reports stray block terminators at the top level', function()
    local result = parse 'end'
    assert.equal(#result.errors, 1)
    ---@type any[]
    local errors = result.errors
    assert.contains(errors[1].message, "unexpected 'end'")
  end)
end)

describe('Parser spans and tokens', function()
  it('spans the whole chunk', function()
    local source = 'local x = 1'
    local chunk = clean(source).ast
    assert.equal(chunk.kind, 'Chunk')
    assert.equal(chunk.start, 1)
    assert.equal(chunk.stop, #source)
    assert.equal(chunk.body.kind, 'Block')
  end)

  it('gives empty blocks a zero-width span', function()
    local if_statement = first_statement 'if a then end'
    local body = if_statement.clauses[1].body
    assert.equal(body.kind, 'Block')
    assert.equal(body.stop, body.start - 1)
  end)

  it('spans a comment-only chunk', function()
    local source = '-- only a comment\n'
    local chunk = parse(source).ast
    assert.equal(chunk.start, 1)
    assert.equal(chunk.stop, #source)
    assert.equal(#chunk.body.body, 0)
  end)

  it('stores the key tokens on nodes', function()
    local statement = first_statement 'local x = 1 + 2'
    assert.equal(statement.keyword.kind, TokenKind.Local)
    assert.equal(statement.names[1].name.kind, TokenKind.Name)
    assert.equal(statement.values[1].op_tokens[1].kind, TokenKind.Plus)

    assert.equal(first_statement('return 1').keyword.kind, TokenKind.Return)
    assert.equal(first_statement('do end').keyword.kind, TokenKind.Do)
    assert.equal(first_statement('if a then end').clauses[1].keyword.kind, TokenKind.If)
  end)

  it('attaches leading comments to the first token', function()
    local statement = first_statement '-- lead\nlocal x = 1'
    assert.equal(statement.keyword.line, 2)
    assert.equal(#statement.keyword.skipped, 2)
    assert.equal(statement.keyword.skipped[1].kind, TokenKind.Comment)
  end)

  it('rejects a trailing separator outside table constructors', function()
    local cases = {
      'f(a,)',
      'local a, = 1',
      'local a = 1,',
      'return 1,',
      'a, = 1',
      'function f(a,) end',
      'for k, in t do end',
      'return |a,| -> a',
    }
    for _, source in ipairs(cases) do
      assert.ok(#parse(source).errors > 0, source)
    end
  end)

  it('ends a declaration without values at its last name', function()
    local source = 'local x, y'
    local declaration = first_statement(source)
    assert.is_nil(declaration.equal_token)
    assert.equal(declaration.stop, #source)
  end)

  it('records start and end positions', function()
    local name = first_statement('local x = 1').names[1]
    assert.equal(name.line, 1)
    assert.equal(name.column, 7)
    assert.equal(name.end_line, 1)
    assert.equal(name.end_column, 8)
  end)
end)
