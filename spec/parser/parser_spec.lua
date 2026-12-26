local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local M = require 'nvelope.parser'
local TokenKind = M.TokenKind

---@param source string
---@return ParseResult
local function parse(source) return M.parse(source) end

---`node`, once it has the kind that the spec reads.
---@generic T
---@param node unknown
---@param kind `T`
---@return T
local function as(node, kind)
  local found = node --[[@as T]]
  assert.equal((node --[[@as Node]]).kind, kind)
  return found
end

---@generic T
---@param source string
---@param kind `T`
---@return T
local function first_statement(source, kind) return as(parse(source).ast.body.body[1], kind) end

---@generic T
---@param source string
---@param kind `T`
---@return T
local function return_expression(source, kind)
  return as(first_statement('return ' .. source, 'ReturnStmt').values[1], kind)
end

---@param source string
---@return ParseResult
local function clean(source)
  local result = parse(source)
  assert.equal(#result.errors, 0, source)
  return result
end

---@param errors Diagnostic[]
---@return Diagnostic
local function first_error(errors) return assert(errors[1]) end

describe('Parser statements', function()
  it('parses a local declaration', function()
    local statement = first_statement('local x, y = 1, 2', 'LocalStmt')
    assert.equal(#statement.names, 2)
    assert.equal(assert(statement.names[1]).name.text, 'x')
    assert.equal(#statement.values, 2)
  end)

  it('parses const declarations and const functions', function()
    local declaration = first_statement('const x, y = 1, 2', 'LocalStmt')
    assert.equal(declaration.keyword.text, 'const')

    local function_declaration =
      first_statement('const function f(a) return a end', 'LocalFunctionStmt')
    assert.equal(function_declaration.keyword.text, 'const')
  end)

  it('parses local functions and function declarations', function()
    local local_function =
      first_statement('local function f(a, ...) return a end', 'LocalFunctionStmt')
    assert.equal(local_function.name.name.text, 'f')
    assert.ok(local_function.body.vararg_token)
    assert.equal(#local_function.body.params, 1)

    local method = first_statement('function t:m(a) return self end', 'FunctionStmt')
    assert.ok(method.is_method)
    assert.equal(method.target.kind, 'OperatorExpr')
    assert.equal(assert(method.target.right).name.text, 'm')
  end)

  it('parses assignments and call statements', function()
    local assignment = first_statement('a, b.c, (d).e = 1, 2, 3', 'AssignStmt')
    assert.equal(#assignment.targets, 3)
    assert.equal(#assignment.values, 3)

    first_statement('print(1)', 'CallStmt')
    first_statement('obj:method(1)', 'CallStmt')
  end)

  it('parses control flow', function()
    first_statement('do local x = 1 end', 'DoStmt')
    first_statement('while x do break end', 'WhileStmt')
    first_statement('repeat x = x - 1 until x == 0', 'RepeatStmt')

    local if_statement = first_statement('if a then x() elseif b then y() else z() end', 'IfStmt')
    assert.equal(#if_statement.clauses, 2)
    assert.equal(assert(assert(if_statement.else_body).body[1]).kind, 'CallStmt')
  end)

  it('parses numeric and generic for loops', function()
    local numeric = first_statement('for i = 1, 10, 2 do print(i) end', 'NumericForStmt')
    assert.equal(numeric.name.name.text, 'i')
    assert.equal(assert(numeric.step).kind, 'NumberExpr')

    local generic = first_statement('for k, v in pairs(t) do print(k, v) end', 'GenericForStmt')
    assert.equal(#generic.names, 2)
    assert.equal(#generic.values, 1)
  end)

  it('parses return, break, labels, and LuaJIT goto', function()
    first_statement('return 1, 2', 'ReturnStmt')
    first_statement('break', 'BreakStmt')
    first_statement('::label::', 'LabelStmt')
    first_statement('goto label\n::label::', 'GotoStmt')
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
    local declaration = first_statement('local a, b, c = 1, 2', 'LocalStmt')
    assert.equal(#declaration.names_separators, 2)
    assert.equal(#declaration.values_separators, 1)
    assert.equal(assert(declaration.values_separators[1]).kind, TokenKind.Comma)

    local table_expression = return_expression('{ 1; 2, }', 'TableExpr')
    assert.equal(#table_expression.fields, 2)
    assert.equal(assert(table_expression.fields_separators[1]).kind, TokenKind.Semicolon)
    assert.equal(assert(table_expression.fields_separators[2]).kind, TokenKind.Comma)

    local trailing_semicolon = return_expression('{ 1; }', 'TableExpr')
    assert.equal(#trailing_semicolon.fields_separators, 1)
    assert.equal(assert(trailing_semicolon.fields_separators[1]).kind, TokenKind.Semicolon)

    local params = return_expression('function(a, b, ...) end', 'FunctionExpr').body
    assert.equal(#params.params, 2)
    assert.equal(#params.params_separators, 2)

    local loop = first_statement('for i = 1, 2, 3 do end', 'NumericForStmt')
    assert.equal(loop.comma.kind, TokenKind.Comma)
    assert.equal(assert(loop.step_comma).kind, TokenKind.Comma)
    assert.is_nil(first_statement('for i = 1, 2 do end', 'NumericForStmt').step_comma)

    assert.equal(#assert(return_expression('f(a, b)', 'OperatorExpr').arguments_separators), 1)
    assert.equal(#first_statement('a, b = 1, 2', 'AssignStmt').targets_separators, 1)
  end)

  it('keeps goto contextual', function()
    local declaration = first_statement('local goto = 1', 'LocalStmt')
    assert.equal(assert(declaration.names[1]).name.text, 'goto')
    first_statement('goto = 1', 'AssignStmt')
    first_statement('goto()', 'CallStmt')
  end)

  it('parses continue and keeps it contextual', function()
    assert.equal(
      assert(first_statement('while true do continue end', 'WhileStmt').body.body[1]).kind,
      'ContinueStmt'
    )
    assert.equal(
      assert(first_statement('repeat continue until true', 'RepeatStmt').body.body[1]).kind,
      'ContinueStmt'
    )
    assert.equal(
      assert(first_statement('local continue = 1', 'LocalStmt').names[1]).name.text,
      'continue'
    )
    first_statement('continue = 1', 'AssignStmt')
    first_statement('continue()', 'CallStmt')
  end)

  it('parses compound assignments', function()
    local sum = first_statement('x += 1', 'CompoundAssignStmt')
    assert.equal(sum.op, '+')
    assert.equal(assert(sum.op_tokens[1]).kind, TokenKind.PlusEqual)
    assert.equal(sum.value.kind, 'NumberExpr')

    local xor = first_statement('x ~= 1', 'CompoundAssignStmt')
    assert.equal(xor.op, '~')
    assert.equal(assert(xor.op_tokens[1]).kind, TokenKind.NotEqual)

    assert.equal(first_statement('x ..= "s"', 'CompoundAssignStmt').op, '..')
    assert.equal(first_statement('x ~>>= 1', 'CompoundAssignStmt').op, '~>>')
  end)
end)

describe('Parser expressions', function()
  it('honors operator precedence', function()
    local plus = return_expression('1 + 2 * 3', 'OperatorExpr')
    assert.equal(plus.op, '+')
    assert.equal(assert(plus.op_tokens[1]).kind, TokenKind.Plus)
    assert.equal(as(plus.right, 'OperatorExpr').op, '*')

    local and_or = return_expression('a or b and c', 'OperatorExpr')
    assert.equal(and_or.op, 'or')
    assert.equal(as(and_or.right, 'OperatorExpr').op, 'and')
  end)

  it('makes exponentiation and concatenation right associative', function()
    local power = return_expression('2 ^ 3 ^ 2', 'OperatorExpr')
    assert.equal(as(power.right, 'OperatorExpr').op, '^')

    local concat = return_expression('1 .. 2 .. 3', 'OperatorExpr')
    assert.equal(as(concat.right, 'OperatorExpr').op, '..')
  end)

  it('binds unary operators between multiplication and exponentiation', function()
    local negation = return_expression('-2 ^ 2', 'OperatorExpr')
    assert.equal(assert(negation.right).kind, 'OperatorExpr')

    local not_equal = return_expression('not a == b', 'OperatorExpr')
    assert.equal(not_equal.op, '==')
    assert.equal(assert(not_equal.left).kind, 'OperatorExpr')
  end)

  it('parses bitwise, shift, and alias operators', function()
    local bitwise = return_expression('1 | 2 & 3', 'OperatorExpr')
    assert.equal(bitwise.op, '|')
    assert.equal(as(bitwise.right, 'OperatorExpr').op, '&')

    local shift = return_expression('1 << 2 + 3', 'OperatorExpr')
    assert.equal(shift.op, '<<')
    assert.equal(assert(shift.right).kind, 'OperatorExpr')

    assert.equal(return_expression('~a', 'OperatorExpr').op, '~')
  end)

  it('gives aliases their canonical operator and keeps the written token', function()
    local cases = {
      { 'a && b', 'and', TokenKind.AndAnd },
      { 'a || b', 'or', TokenKind.OrOr },
      { 'a != b', '~=', TokenKind.BangEqual },
      { '!a', 'not', TokenKind.Bang },
    }
    for _, case in ipairs(cases) do
      local expression = return_expression(case[1], 'OperatorExpr')
      assert.equal(expression.op, case[2], case[1])
      assert.equal(assert(expression.op_tokens[1]).kind, case[3], case[1])
    end
  end)

  it('gives coalesce the same precedence as or', function()
    local chain = return_expression('a ?? b ?? c', 'OperatorExpr')
    assert.equal(chain.op, '??')
    assert.equal(assert(chain.left).kind, 'OperatorExpr')

    local mixed = return_expression('a or b ?? c', 'OperatorExpr')
    assert.equal(mixed.op, '??')
    assert.equal(as(mixed.left, 'OperatorExpr').op, 'or')
  end)

  it('parses right-associative ternaries', function()
    local ternary = return_expression('a ? b : c ? d : e', 'ConditionalExpr')
    assert.equal(ternary.alternate.kind, 'ConditionalExpr')

    local nested = return_expression('a ? (b ? c : d) : e', 'ConditionalExpr')
    assert.equal(nested.consequent.kind, 'ParenExpr')
    assert.equal(assert(nested.consequent.expression).kind, 'ConditionalExpr')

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
      local expression = return_expression(case[1], 'OperatorExpr')
      assert.equal(expression.kind, case[2], case[1])
      assert.equal(expression.op, case[3], case[1])
      assert.equal(kinds(expression.op_tokens), case[4], case[1])
    end

    local sugar = return_expression('f "x"', 'OperatorExpr')
    assert.is_nil(sugar.op)
    assert.equal(#sugar.op_tokens, 0)
  end)

  it('allows comments and whitespace inside a combined operator, as LuaJIT does', function()
    local spaced = return_expression('a?. [1]', 'OperatorExpr')
    assert.equal(spaced.op, '?.[')
    local commented = return_expression('a?.--[[x]](1)', 'OperatorExpr')
    assert.equal(commented.op, '?.(')
    assert.equal(assert(assert(commented.op_tokens[1]).trailing[1]).kind, TokenKind.LongComment)
  end)

  it('stores each ?. once, on the access it is written in', function()
    local field = return_expression('a?.b.c', 'OperatorExpr')
    assert.equal(field.op, '.')
    assert.equal(as(field.left, 'OperatorExpr').op, '?.')

    local index = return_expression('a?.[1]?.[2]', 'OperatorExpr')
    assert.equal(index.op, '?.[')
    assert.equal(as(index.left, 'OperatorExpr').op, '?.[')
    assert.ok(index.op_tokens[1] ~= as(index.left, 'OperatorExpr').op_tokens[1])
    assert.ok(#parse('return a?..b').errors > 0)
  end)

  it('parses arrow functions', function()
    local single = return_expression('x -> x + 1', 'ArrowFunctionExpr')
    assert.equal(#single.params, 1)
    assert.is_nil(single.do_token)
    assert.equal(single.body.kind, 'OperatorExpr')

    local params = return_expression('|x, ...| -> x', 'ArrowFunctionExpr')
    assert.equal(#params.params, 1)
    assert.ok(params.vararg_token)

    assert.equal(#return_expression('|| -> 1', 'ArrowFunctionExpr').params, 0)

    local block = return_expression('x -> do return x end', 'ArrowFunctionExpr')
    assert.ok(block.do_token)
    assert.equal(block.body.kind, 'Block')
    assert.equal(assert(block.end_token).kind, TokenKind.End)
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
    local unary = return_expression('-a', 'OperatorExpr')
    assert.is_nil(unary.left)
    assert.equal(assert(unary.right).kind, 'NameExpr')

    local binary = return_expression('a + b', 'OperatorExpr')
    assert.equal(assert(binary.left).kind, 'NameExpr')
    assert.equal(assert(binary.right).kind, 'NameExpr')

    local index = return_expression('a[b]', 'OperatorExpr')
    assert.is_nil(index.arguments)
    assert.equal(assert(index.right).kind, 'NameExpr')
    assert.equal(assert(index.close).kind, TokenKind.RBracket)

    local call = return_expression('f(x)', 'OperatorExpr')
    assert.is_nil(call.right)
    assert.equal(assert(assert(call.arguments)[1]).kind, 'NameExpr')
    assert.equal(assert(call.close).kind, TokenKind.RParen)
  end)

  it('parses calls, indexes, and call sugar', function()
    local index = return_expression('f(1)(2).x', 'OperatorExpr')
    assert.equal(assert(index.left).kind, 'OperatorExpr')

    local string_call = return_expression('f "x"', 'OperatorExpr')
    assert.equal(assert(assert(string_call.arguments)[1]).kind, 'StringExpr')

    local table_call = return_expression('f {}', 'OperatorExpr')
    assert.is_nil(table_call.close)
    assert.equal(assert(assert(table_call.arguments)[1]).kind, 'TableExpr')

    local method_string = return_expression('obj:method "x"', 'OperatorExpr')
    assert.is_nil(method_string.op)
    assert.equal(as(method_string.left, 'OperatorExpr').op, ':')
    assert.equal(assert(assert(method_string.arguments)[1]).kind, 'StringExpr')

    local method_table = return_expression('obj:method {}', 'OperatorExpr')
    assert.equal(as(method_table.left, 'OperatorExpr').op, ':')
    assert.equal(assert(assert(method_table.arguments)[1]).kind, 'TableExpr')

    local method_long = return_expression('io.stderr:write[[x]]', 'OperatorExpr')
    assert.equal(as(method_long.left, 'OperatorExpr').op, ':')
    assert.equal(assert(assert(method_long.arguments)[1]).kind, 'StringExpr')
  end)

  it('parses a method call as a call whose callee is a : access', function()
    local method = return_expression('obj:method(1)', 'OperatorExpr')
    assert.equal(method.op, '(')
    assert.equal(as(method.left, 'OperatorExpr').op, ':')
    assert.equal(assert(assert(as(method.left, 'OperatorExpr').right).name).text, 'method')
    assert.equal(assert(assert(as(method.left, 'OperatorExpr').left).name).text, 'obj')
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
      local call = return_expression(case[1], 'OperatorExpr')
      assert.equal(call.kind, 'OperatorExpr', case[1])
      assert.equal(as(call.left, 'OperatorExpr').op, case[2], case[1])
      assert.equal(call.op, case[3], case[1])
    end
    assert.ok(#parse('return a:m?.b').errors > 0)
  end)

  it('requires a prefix expression before a postfix operator', function()
    assert.ok(#parse('return {}[1]').errors > 0)
    assert.equal(#parse('return ({})[1]').errors, 0)
  end)

  it('parses table fields in all three styles', function()
    local table_expression = return_expression('{ a = 1, [2] = 3, 4, }', 'TableExpr')
    assert.equal(#table_expression.fields, 3)
    assert.equal(assert(table_expression.fields[1]).style, 'named')
    assert.equal(assert(assert(table_expression.fields[1]).key).kind, 'NameExpr')
    assert.equal(assert(table_expression.fields[2]).style, 'indexed')
    assert.equal(assert(assert(table_expression.fields[2]).key).kind, 'NumberExpr')
    assert.equal(assert(table_expression.fields[3]).style, 'positional')

    local positional_name = return_expression('{ a }', 'TableExpr')
    assert.equal(assert(positional_name.fields[1]).style, 'positional')
    assert.equal(assert(positional_name.fields[1]).value.kind, 'NameExpr')
  end)

  it('parses function expressions', function()
    local function_expression =
      return_expression('function(a, b, ...) return a end', 'FunctionExpr')
    assert.equal(#function_expression.body.params, 2)
    assert.equal(assert(function_expression.body.vararg_token).kind, TokenKind.Ellipsis)
  end)
end)

describe('Parser LuaJIT literals', function()
  it('keeps raw numeric text in the AST', function()
    local value = assert(first_statement('local x = 0x1p4', 'LocalStmt').values[1])
    assert.equal(value.kind, 'NumberExpr')
    assert.equal(assert(value.token).text, '0x1p4')

    assert.equal(
      assert(first_statement('local x = 1ULL', 'LocalStmt').values[1]).kind,
      'NumberExpr'
    )
    assert.equal(
      assert(first_statement('local x = 0b101', 'LocalStmt').values[1]).kind,
      'NumberExpr'
    )
  end)

  it('keeps string escapes raw in the AST', function()
    local value = assert(first_statement('local x = "\\u{1F600}"', 'LocalStmt').values[1])
    assert.equal(value.kind, 'StringExpr')
    assert.equal(assert(value.token).text, '"\\u{1F600}"')
  end)
end)

describe('Parser diagnostics', function()
  it('reports a missing name without raising', function()
    local result = parse 'local = 1'
    assert.equal(#result.errors, 1)
    local first = first_error(result.errors)
    assert.equal(first.line, 1)
    assert.equal(first.column, 7)
    assert.contains(first.message, "expected a name after 'local'")
  end)

  it('recovers and reports several errors from one chunk', function()
    local result = parse 'local = 1\nif then\nend\nlocal y = )\nprint(y)\n'
    local lines = vim.tbl_map(function(problem) return problem.line end, result.errors)
    assert.deep_equal(lines, { 1, 2, 4 })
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
    local errors = parse('a.b').errors
    assert.equal(#errors, 1)
    assert.contains(first_error(errors).message, 'expression statements must be function calls')
  end)

  it('rejects a safe-navigation method call in a ternary consequent', function()
    local errors = parse('return a ? b?.:m() : c').errors
    assert.ok(#errors > 0)
    assert.contains(first_error(errors).message, 'method calls are not allowed in this position')
  end)

  it('requires a separator between table fields', function()
    local errors = parse('return { 1 2 }').errors
    assert.ok(#errors > 0)
    assert.contains(first_error(errors).message, "expected ',' or '}' in a table constructor")
  end)

  it('keeps what it read of a statement that is not complete', function()
    --- @param source string with a `|` where a name is still to come
    --- @return string? left the source of what comes before the last `.` or `:`
    --- @return integer errors
    local function left_of_missing(source)
      local at = assert((source:find('|', 1, true)))
      source = source:gsub('|', '', 1)
      local result = M.parse(source)
      local left --- @type string?
      M.visit(result.ast, {
        OperatorExpr = function(node)
          local name = node.right
          if not node.left or not name or name.kind ~= 'NameExpr' or name.name.text ~= '' then
            return
          end
          assert.equal(name.start, at)
          left = source:sub(node.left.start, node.left.stop)
        end,
      })
      return left, #result.errors
    end
    local cases = {
      { 'foo.|', 'foo' },
      { 'foo:|', 'foo' },
      { 'foo?.|', 'foo' },
      { 'foo.sub.|', 'foo.sub' },
      { 'foo().|', 'foo()' },
      { 'local x = foo.|', 'foo' },
      { 'local x = foo.|\nlocal y = 1', 'foo' },
      { 'return foo.|', 'foo' },
      { 'print(foo.|', 'foo' },
      { 'print(foo.|)', 'foo' },
      { 'print(1, { a = foo.|', 'foo' },
      { 'if foo.| then end', 'foo' },
      { 'if foo.|\nlocal y = 1', 'foo' },
      { 'if foo.| == 1 then end', 'foo' },
      { 'for _, x in ipairs(foo.|) do end', 'foo' },
      { 'foo.| = 1', 'foo' },
      { 'function foo.|() end', 'foo' },
      { 'local t = {\n  [foo.|\n  [bar.b] = 1,\n}', 'foo' },
      { 'local t = { a = , b = foo.b, c }\nfoo.|', 'foo', 2 },
      { 'on(, function() foo.| end)', 'foo', 2 },
    }
    for _, case in ipairs(cases) do
      local left, errors = left_of_missing(case[1])
      assert.equal(left, case[2], case[1])
      assert.equal(errors, case[3] or 1, case[1])
    end
    -- What is around the statement is not closed yet either.
    for _, source in ipairs {
      'local function f()\n  foo.|',
      'if x then\n  foo.|',
      'repeat\n  foo.|',
      'on(function()\n  foo.|',
      'return {\n  a = function()\n    foo.|',
    } do
      assert.equal(left_of_missing(source), 'foo', source)
    end
  end)

  it('comes to an end on any part of a source', function()
    local source = 'local t = { [a.b] = 1, c = f(x, function(y) return y.z end), 3 }\n'
      .. 'if t.a and not t:b() then repeat t.c = -1 until x ? y : z else goto done end ::done::\n'
      .. 'for i = 1, 2 do local s = "a" .. (i + 1) end for _, v in pairs(t) do v.x += 1 end\n'
    for start = 1, #source do
      for stop = start, #source, 7 do
        M.parse(source:sub(1, start - 1) .. source:sub(stop))
      end
    end
  end)

  it('goes on right after a statement that is not complete', function()
    for _, broken in ipairs {
      'foo.',
      'foo.bar',
      'foo:bar',
      'print(foo.',
      'if foo.',
      'while foo',
      'return foo.',
      'local x = foo.',
      'if x = 1 then y() end',
      'local x =',
      'x =',
      'if',
      'f(1,',
    } do
      local source = ('local function f()\n  %s\n  local y = 2\nend\nlocal z = 3\n'):format(broken)
      local result = M.parse(source)
      assert.equal(#result.errors, 1, broken)
      local body = result.ast.body.body
      assert.equal(#body, 2, broken)
      local f = assert(body[1])
      assert.equal(f.kind, 'LocalFunctionStmt', broken)
      --- @cast f LocalFunctionStmt
      assert.equal(assert(f.body.body.body[#f.body.body.body]).kind, 'LocalStmt', broken)
    end
  end)

  it('reports stray block terminators at the top level', function()
    local result = parse 'end'
    assert.equal(#result.errors, 1)
    assert.contains(first_error(result.errors).message, "unexpected 'end'")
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
    local if_statement = first_statement('if a then end', 'IfStmt')
    local body = assert(if_statement.clauses[1]).body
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
    local statement = first_statement('local x = 1 + 2', 'LocalStmt')
    assert.equal(statement.keyword.kind, TokenKind.Local)
    assert.equal(assert(statement.names[1]).name.kind, TokenKind.Name)
    assert.equal(assert(assert(assert(statement.values[1]).op_tokens)[1]).kind, TokenKind.Plus)

    assert.equal(first_statement('return 1', 'ReturnStmt').keyword.kind, TokenKind.Return)
    assert.equal(first_statement('do end', 'DoStmt').keyword.kind, TokenKind.Do)
    assert.equal(
      assert(first_statement('if a then end', 'IfStmt').clauses[1]).keyword.kind,
      TokenKind.If
    )
  end)

  it('attaches leading comments to the first token', function()
    local statement = first_statement('-- lead\nlocal x = 1', 'LocalStmt')
    assert.equal(statement.keyword.line, 2)
    assert.equal(#statement.keyword.leading, 2)
    assert.equal(assert(statement.keyword.leading[1]).kind, TokenKind.Comment)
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
    local declaration = first_statement(source, 'LocalStmt')
    assert.is_nil(declaration.equal_token)
    assert.equal(declaration.stop, #source)
  end)

  it('records start and end positions', function()
    local name = assert(first_statement('local x = 1', 'LocalStmt').names[1])
    assert.equal(name.line, 1)
    assert.equal(name.column, 7)
    assert.equal(name.end_line, 1)
    assert.equal(name.end_column, 8)
  end)
end)
