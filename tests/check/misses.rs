//! Programs that fail when they run, and that the check accepts. `-- missed: <code>` names what
//! it should report there. When a change makes it report that, the test fails: write
//! `-- expect:` in place of `-- missed:`, and move the test to the file about its subject.
use super::expects;

#[test]
fn misses_a_field_of_a_class_table_that_nothing_sets_in_a_function_that_only_others_call() {
    expects(
        r#"
--- @class demo.Counter
--- @field count integer
local Counter = {}
function Counter.next() return Counter.count + 1 end -- missed: use-before-assign
return Counter
"#,
    );
}

/// `any` says that the code knows better, so the check trusts it. This is intended, and
/// `explicit-any` warns about each one.
#[test]
fn trusts_any() {
    expects(
        r#"
--- @param value any -- expect: explicit-any
--- @return string
local function text_of(value) return value end
print(text_of(5):upper())
--- @generic T
--- @param value any -- expect: explicit-any
--- @return T
local function make(value) return value end
local name = make(5) --- @type string
print(name:upper())
"#,
    );
}

#[test]
fn misses_what_a_metamethod_does_besides_giving_a_value() {
    expects(
        r#"
--- @class demo.Locked
--- @field name? string
local Locked = {}
Locked.__index = Locked
Locked.__newindex = function() end
local locked = setmetatable({}, Locked) --- @type demo.Locked
locked.name = 'a'
print(locked.name:upper()) -- missed: need-check-nil
local clears = setmetatable({}, { __index = function() Locked.name = nil end }) --- @type table<string, string>
if Locked.name then
  print(clears.any)
  print(Locked.name:upper()) -- missed: need-check-nil
end
"#,
    );
}

#[test]
fn misses_a_coroutine_that_ended_or_that_nothing_started() {
    expects(
        r#"
local once = coroutine.wrap(function() return 'a' end)
once()
print(once():upper()) -- missed: need-check-nil
coroutine.yield(1) -- missed: a yield outside a coroutine
"#,
    );
}

#[test]
fn misses_an_error_in_the_handler_of_xpcall() {
    expects(
        r#"
assert(xpcall(function() error 'x' end, function(problem) return problem.name.first end)) -- missed: need-check-nil
"#,
    );
}

#[test]
fn misses_a_key_that_is_not_a_number() {
    expects(
        r#"
local sizes = {} --- @type table<number, integer>
sizes[0 / 0] = 1 -- missed: a nan key
"#,
    );
}

#[test]
fn misses_a_cast_that_takes_readonly_from_a_list_for_more_types() {
    expects(
        r#"
--- @param list Readonly<(string|integer)[]>
--- @return Readonly<(string|integer)[]>
local function same(list) return list end
local names = { 'a' } --- @type string[]
local wide = same(names) --[[@as (string|integer)[] ]] -- missed: cast-type-mismatch
wide[1] = 5
print(names[1] and names[1]:upper())
"#,
    );
}

#[test]
fn misses_a_wrong_argument_of_a_function_that_calls_itself() {
    expects(
        r#"
local function down(n)
  if n == 1 then return 1 end
  return down(n - 1) -- missed: operand-type-mismatch
end
print(down 'x')
"#,
    );
}
