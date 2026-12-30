//! What a function proves about the arguments of its call.
use super::expects;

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
