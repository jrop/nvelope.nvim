use crate::expects;

#[test]
fn checks_arguments_their_number_and_what_a_function_returns() {
    expects(
        r#"
--- @param count integer
--- @param name? string
--- @return string
local function make(count, name)
  if count > 1 then return count end -- expect: return-type-mismatch
  return name or 'x'
end
make('x') -- expect: param-type-mismatch
make() -- expect: missing-parameter
make(1, 'a', 2) -- expect: redundant-parameter
make(1.5) -- expect: param-type-mismatch
print(make(1) + 1) -- expect: operand-type-mismatch
--- @return integer
return function(x) -- expect: missing-param-type
  if x then return 1 end
end -- expect: missing-return
"#,
    );
}

#[test]
fn gives_a_callback_the_parameter_types_that_its_caller_declares() {
    expects(
        r#"
--- @param run fun(node: demo.Node)
local function each(run) run { name = 'x' } end
each(function(node)
  print(node.name)
  print(node.nope) -- expect: undefined-field
end)
return each
"#,
    );
}

#[test]
fn gives_a_function_the_parameter_types_of_the_field_that_it_fills() {
    expects(
        r#"
--- @type table<string, fun(n: integer): string>
local handlers = {}
function handlers.good(n) return ('x'):rep(n) end
function handlers.bad(n) return n:upper() end -- expect: undefined-field
--- @class demo.Hooks
--- @field on_name fun(name: string): integer
local hooks = {} --- @type demo.Hooks
function hooks.on_name(name) return #name end
return { handlers, hooks }
"#,
    );
}

#[test]
fn knows_that_gsub_calls_its_function_with_strings() {
    expects(
        r#"
local upper = ('x'):gsub('x', function(char) return char:upper() end)
local wrong = ('x'):gsub('x', function(char) return char.name end) -- expect: undefined-field
return { upper, wrong }
"#,
    );
}

#[test]
fn gives_a_local_function_the_parameter_types_that_its_calls_pass() {
    expects(
        r#"
local function shout(text) return text:upper() end
return shout 'x' .. shout 'y'
"#,
    );
}

#[test]
fn does_not_let_unknown_values_through() {
    expects(
        r#"
--- @param value unknown
--- @param other unknown
--- @param want fun(count: integer)
return function(value, other, want)
  if type(value) == 'number' then print(value + 1) end
  want(value) -- expect: param-type-mismatch
  print(other.name) -- expect: need-check-unknown
end
"#,
    );
}

#[test]
fn lets_a_cast_narrow_a_type_not_replace_it() {
    expects(
        r#"
--- @param name string?
--- @param text string
return function(name, text)
  print(name --[[@as string]]:upper())
  return text --[[@as integer]] -- expect: cast-type-mismatch
end
"#,
    );
}

#[test]
fn a_variable_needs_a_result_of_the_call() {
    expects(
        r#"
--- @return integer
local function one() return 1 end
--- @param name string
--- @return integer?
--- @return string? err
local function open(name)
  if name == '' then return nil, 'no name' end
  return 1
end
--- @param cb fun(): string...
--- @param list string[]
return function(cb, list)
  local a, b = one() -- expect: unbalanced-assignments
  local c, d = open 'x'
  local e, f = 1, one()
  local g, h = cb()
  local ok, value = pcall(one)
  local first, second = unpack(list)
  c, d = one() -- expect: unbalanced-assignments
  local later, unset = nil
  print(a, b, c, d, e, f, g, h, ok, value, first, second, later, unset)
end
"#,
    );
}
