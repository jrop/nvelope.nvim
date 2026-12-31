//! What a function proves about the arguments of its call.
use super::expects;

#[test]
fn what_a_recursive_call_proves_says_nothing_about_the_variables_of_its_caller() {
    expects(
        r#"
local maps = { [2] = 'b' } --- @type table<integer, string>
--- @param win integer
--- @param again boolean
--- @return boolean
local function has(win, again)
  if not again then return maps[win] ~= nil end
  if has(2, false) then
    print(maps[win]:upper()) -- expect: need-check-nil
  end
  return false
end

return has
"#,
    );
}

#[test]
fn a_return_cast_can_name_the_type_that_the_call_solves() {
    expects(
        "
--- @generic T
--- @param value unknown
--- @param name `T`
--- @return boolean
--- @return_cast value T
local function is(value, name) return value ~= nil and name ~= '' end

--- @param x unknown
--- @return string
local function name_of(x)
  if is(x, 'demo.Node') then return x.name end
  assert(is(x, 'demo.Square'))
  return x.kind
end
return name_of
",
    );
}

#[test]
fn a_function_that_raises_proves_what_it_tested() {
    expects(
        "
--- @param value unknown
local function must_be_text(value)
  if type(value) ~= 'string' then error('expected text') end
end

--- @param value string?
local function must(value) assert(value, 'missing') end

--- @param value string?
local function must_too(value) must(value) end

--- @param a unknown
--- @param b string?
--- @param c string?
--- @return string
return function(a, b, c)
  must_be_text(a)
  must(b)
  must_too(c)
  return a:upper() .. b .. c
end
",
    );
}

#[test]
fn a_test_in_a_function_says_something_after_each_result() {
    expects(
        "
--- @param value unknown
local function is_text(value) return type(value) == 'string' end

--- @param value string?
local function is_filled(value) return value ~= nil and value ~= '' end

--- @param value string|integer
--- @return integer
local function size(value)
  if is_text(value) then return #value end
  return value + 1
end

--- @param value string?
--- @return integer
local function length(value)
  local ok = is_filled(value)
  if ok then return #value end
  return #value -- expect: need-check-nil
end
return { size, length }
",
    );
}

#[test]
fn a_function_that_can_return_without_a_test_proves_nothing() {
    expects(
        "
--- @param value string?
--- @param is_strict boolean
local function check(value, is_strict)
  if is_strict and not value then error('missing') end
end

--- @param value string?
local function replaced(value)
  value = value or 'none'
  assert(value)
end

--- @param value string?
--- @return string?
local function itself(value)
  if value == 'again' then return itself(value) end
  return value
end

--- @param a string?
--- @param b string?
--- @param c string?
return function(a, b, c)
  check(a, true)
  replaced(b)
  itself(c)
  print(#a) -- expect: need-check-nil
  print(#b) -- expect: need-check-nil
  print(#c) -- expect: need-check-nil
end
",
    );
}

#[test]
fn a_condition_that_a_function_needs_holds_after_the_call() {
    expects(
        "
--- @param condition boolean
--- @param problem string
local function need(condition, problem)
  if not condition then error(problem) end
end

--- @param value unknown
--- @param other string?
--- @return string
return function(value, other)
  need(type(value) == 'string' and other ~= nil, 'expected text')
  return value .. other
end
",
    );
}

#[test]
fn a_proof_ends_when_the_call_changes_the_place() {
    expects(
        "
--- @class demo.Job
--- @field name? string

--- @param job demo.Job
--- @param name string?
local function take(job, name)
  assert(name)
  job.name = nil
end

--- @param job demo.Job
return function(job)
  take(job, job.name)
  print(#job.name) -- expect: need-check-nil
end
",
    );
}

#[test]
fn a_string_can_name_any_type() {
    expects(
        "
local types = {}

--- @generic T
--- @param value unknown
--- @param name `T`
--- @return T
function types.check(value, name)
  assert(name ~= '')
  return value --[[@as T]]
end

--- @param x unknown
--- @return string[]?, 'a'|'b', { size: integer }, demo.Node[], table<string, demo.Node>
return function(x)
  types.check(x, 'demo.Missing') -- expect: undefined-type
  types.check(x, 'demo.Missing[]') -- expect: undefined-type
  types.check(x, 'string[') -- expect: undefined-type
  types.check(x, 'string text') -- expect: undefined-type
  types.check(x, 5) -- expect: param-type-mismatch
  local size = types.check(x, 'integer') + 1
  print(size)
  return types.check(x, 'string[]?'),
    types.check(x, \"'a'|'b'\"),
    types.check(x, '{ size: integer }'),
    types.check(x, 'demo.Node[]'),
    types.check(x, 'table<string, demo.Node>')
end
",
    );
}

#[test]
fn a_return_cast_that_the_body_disproves_is_an_error() {
    expects(
        "
--- @param value unknown
--- @return boolean
--- @return_cast value number
return function(value)
  return type(value) == 'string' -- expect: cast-type-mismatch
end
",
    );
}

#[test]
fn a_return_cast_can_say_more_than_the_body_proves() {
    let source = "\
--- @class Line
--- @field text string
--- @param value unknown
--- @param loose boolean
--- @return boolean
--- @return_cast value Line|string
return function(value, loose)
  if type(value) == 'number' then return false end
  if loose then return true end
  if type(value) == 'string' then return #value > 0 end
  return type(value) == 'table' and type(value.text) == 'string'
end
";
    expects(source);
}

#[test]
fn a_call_that_gives_a_new_variable_keeps_what_it_proves() {
    expects(
        r#"
--- @param x string|demo.Shape
--- @return demo.Shape?
local function as_shape(x)
  if type(x) == 'table' then return x end
  return nil
end
--- @param x string|demo.Shape
return function(x)
  local shape = as_shape(x)
  return shape and shape.kind or x:upper()
end
"#,
    );
}

/// Checks that `code`, which runs with `x` as a `string|integer`, has no mistake. `is` says
/// whether it is a string.
fn proves(code: &str) {
    expects(&format!(
        "--- @param x string|integer\n--- @param c boolean\nreturn function(x, c)\n\
         local is = type(x) == 'string'\n{}\nreturn is, c\nend\n",
        code.trim()
    ));
}

#[test]
fn a_variable_keeps_what_its_value_proves_however_it_gets_it() {
    proves("local copy = is\nif not copy then print(x + 1) end");
    proves("local copy = is\nlocal other = copy\nif not other then print(x + 1) end");
    proves("local kept, two = is, 2\nif not kept then print(x + two) end");
    proves("local two, kept = 2, is\nif not kept then print(x + two) end");
    proves("local kept = c\nkept = is\nif not kept then print(x + 1) end");
    proves("local kept = c\nkept = type(x) == 'string'\nif not kept then print(x + 1) end");
    proves("local kept, two = c, 1\ntwo, kept = 2, is\nif not kept then print(x + two) end");
    proves("local kept = (is and 1)\nif not kept then print(x + 1) end");
    proves("local kind = type(x)\nlocal copy = kind\nif copy == 'number' then print(x + 1) end");
}

#[test]
fn a_function_proves_as_much_when_it_gives_more_than_one_result() {
    proves(
        r#"
local function read(v) return type(v) == 'string', 1 end
local kept, size = read(x)
if not kept then print(x + size) end
if not read(x) then print(x + 1) end
"#,
    );
}

#[test]
fn a_variable_forgets_what_its_value_proved_when_something_changes() {
    expects(
        r#"
--- @param x string|integer
--- @param y string|integer
return function(x, y)
  local kept = type(x) == 'string'
  x = y
  if not kept then print(x + 1) end -- expect: operand-type-mismatch
  kept = type(y) == 'string'
  kept = #tostring(x) > 2
  if not kept then print(y + 1) end -- expect: operand-type-mismatch
  y, kept = x, type(y) == 'string'
  if not kept then print(y + 1) end -- expect: operand-type-mismatch
  local copy = kept
  kept = type(x) == 'string'
  if not copy then print(x + 1) end -- expect: operand-type-mismatch
end
"#,
    );
}

#[test]
fn a_comparison_says_whether_the_other_side_is_true() {
    proves("if is == false then print(x + 1) end");
    proves("if false == is then print(x + 1) end");
    proves("if is ~= true then print(x + 1) end");
    proves("if is == true then print(x:upper()) else print(x + 1) end");
    proves("if (is ?? false) then print(x:upper()) else print(x + 1) end");
    proves("if (is ?? c) then print(x:upper()) else print(x + 1) end");
    proves("if (is and c) == true then print(x:upper()) end");
    proves("if (type(x) == 'string') == false then print(x + 1) end");
    proves("if (not is) == true then print(x + 1) end");
    proves("local n = is and 1 or nil\nif n == nil then print(x + 1) else print(x:upper()) end");
    proves("local is_other = is == false\nif is_other then print(x + 1) end");
    proves("assert(is == false)\nprint(x + 1)");
    proves("local function f(v) return type(v) == 'string' or nil end\nif f(x) == nil then print(x + 1) end");
    proves("local function f(v) return type(v) == 'string' end\nif f(x) ~= true then print(x + 1) end");
    proves("local function other() return is == false end\nif other() and is == false then print(x + 1) end");
}

#[test]
fn a_comparison_says_nothing_when_the_other_side_can_be_both() {
    expects(
        r#"
--- @param x string|integer
--- @param c boolean
return function(x, c)
  local is = type(x) == 'string'
  if is == c then print(x:upper()) end -- expect: undefined-field
  if is ~= nil then print(x:upper()) end -- expect: undefined-field
  local function change()
    x = 1
    return false
  end
  if (type(x) == 'string') ~= change() then print(x:upper()) end -- expect: undefined-field
end
"#,
    );
}

#[test]
fn a_call_that_can_change_any_table_changes_no_variable() {
    expects(
        r#"
--- @param x string|integer
--- @param run fun()
return function(x, run)
  local kind = type(x)
  run()
  if kind == 'string' then print(x:upper()) end
end
"#,
    );
}

#[test]
fn a_test_of_a_field_says_nothing_after_code_that_can_change_it() {
    expects(
        r#"
--- @param x { value: string|integer }
--- @param run fun()
return function(x, run)
  local kind = type(x.value)
  run()
  if kind == 'string' then print(x.value:upper()) end -- expect: undefined-field
end
"#,
    );
}

#[test]
fn what_code_learns_about_a_value_holds_for_an_equal_one() {
    expects(
        r#"
local M = {}
--- @param x string?
--- @param y string?
function M.after(x, y)
  if x == y and x ~= nil then print(y:upper()) end
end
--- @param x string?
--- @param t { name: string? }
function M.field(x, t)
  if x ~= t.name then return end
  if x then print(t.name:upper()) end
end
--- @param a string|integer
--- @param b string|integer
function M.kinds(a, b)
  if type(a) == type(b) and type(a) == 'string' then print(b:upper()) end
end
--- @param a string|integer
--- @param b string|integer
function M.stored_kinds(a, b)
  local kind, other = type(a), type(b)
  if kind == other and kind == 'string' then print(a:upper(), b:upper()) end
  if kind == other and type(b) == 'string' then print(a:upper(), kind:upper()) end
end
--- @param a unknown
--- @param b unknown
--- @return boolean
function M.is_before(a, b)
  local kind, other = type(a), type(b)
  if kind == other and (kind == 'string' or kind == 'number') then return a < b end
  if type(a) == type(b) and type(a) == 'number' then return a < b end
  return false
end
--- @param a string?
--- @param b string?
--- @param c string?
function M.chain(a, b, c)
  if a == b and b == c and a then print(b:upper(), c:upper()) end
end
return M
"#,
    );
}

#[test]
fn an_equal_value_can_change() {
    expects(
        r#"
local M = {}
--- @param x string?
--- @param y string?
--- @param z string?
function M.assigned(x, y, z)
  if x ~= y then return end
  y = z
  if x then print(y:upper()) end -- expect: need-check-nil
end
--- @param x string?
--- @param t { name: string? }
--- @param run fun()
function M.field(x, t, run)
  if x ~= t.name then return end
  run()
  if x then print(t.name:upper()) end -- expect: need-check-nil
end
--- @param x string?
--- @param y string?
function M.different(x, y)
  if x ~= y and x then print(y:upper()) end -- expect: need-check-nil
end
--- @param a string|integer
--- @param b string|integer
--- @return boolean
function M.is_before(a, b)
  return a < b -- expect: operand-type-mismatch
end
return M
"#,
    );
}

#[test]
fn a_value_of_an_unknown_type_does_not_end_the_trust_in_any() {
    expects(
        r#"
--- @param run fun(): string
--- @return string?
return function(run)
  --- @type boolean, any -- expect: explicit-any
  local ok, value = xpcall(function() return run() end, debug.traceback or tostring)
  if ok and value ~= nil then
    ok = false
    value = 'empty'
  end
  if ok then return 'a' end
  return value
end
"#,
    );
}

#[test]
fn a_function_proves_what_it_tested_about_the_variables_around_it() {
    expects(
        r#"
local M = {}
local name --- @type string?
local state = {} --- @type { buf: integer? }
--- @param to string?
function M.set(to)
  name = to
  state.buf = to and #to
end
function M.has_name() return name ~= nil end
local function needs_name() if not name then error 'no name' end end
local function has_buf() return state.buf ~= nil end
local function has_both() return M.has_name() and has_buf() end

--- @param x string|integer
--- @return string|integer
function M.local_function(x)
  local function is_text() return type(x) == 'string' end
  if is_text() then return x:upper() end
  return x + 1
end
--- @param x string?
function M.forms(x)
  local is = x ~= nil
  local function ok() return x ~= nil end
  local function stored() return is end
  local result = ok()
  local alias = ok
  if ok() then print(x:upper()) end
  if alias() then print(x:upper()) end
  if not ok() then return end
  print(x:upper())
  if stored() == true then print(x:upper()) end
  if result then print(x:upper()) end
end
--- @param x string?
function M.nested(x)
  local function ok() return x ~= nil end
  return function() return ok() and x:upper() end
end
function M.of_the_file()
  if M.has_name() then print(name:upper()) end
  if has_buf() then print(state.buf + 1) end
  if has_both() then print(name:upper(), state.buf + 1) end
end
function M.raises()
  needs_name()
  print(name:upper())
end
return M
"#,
    );
}

#[test]
fn a_function_proves_nothing_about_another_variable_or_a_later_value() {
    expects(
        r#"
local M = {}
local name --- @type string?
--- @param to string?
function M.set(to) name = to end
local function has_name() return name ~= nil end
local function takes_name()
  local had = name ~= nil
  name = nil
  return had
end
--- @param run fun()
function M.changed(run)
  local has = has_name()
  run()
  if has then print(name:upper()) end -- expect: need-check-nil
  if takes_name() then print(name:upper()) end -- expect: need-check-nil
end
--- @param x string?
--- @param y string?
function M.assigned(x, y)
  local function ok() return x ~= nil end
  local has = ok()
  x = y
  if has then print(x:upper()) end -- expect: need-check-nil
end
--- @param x string?
--- @param before fun(): boolean
function M.again(x, before)
  local function ok() return x ~= nil end
  if before() then print(x:upper()) end -- expect: need-check-nil
  if not x then M.again('a', ok) end
end
local function outer(x, before)
  local function ok() return x ~= nil end
  if before and before() then print(x:upper()) end -- expect: need-check-nil
  if x then outer(nil, ok) end
end
outer('a')
return M
"#,
    );
}
