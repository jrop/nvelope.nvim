//! Operators whose operands do not go together.
use super::expects;

#[test]
fn a_comparison_needs_two_numbers_or_two_strings() {
    expects(
        r#"
--- @param n integer
--- @param s string
--- @param either string|number
local function compare(n, s, either)
  print(n < 1.5, s < 'b', 'a' <= s)
  print(n < s) -- expect: operand-type-mismatch
  print('a' >= n) -- expect: operand-type-mismatch
  print(either > n) -- expect: operand-type-mismatch
  print(n < s) --- @diagnostic disable-line: operand-type-mismatch
end

--- @generic T: string|number
--- @param a T
--- @param b T
--- @return boolean
local function is_less(a, b) return a < b end

compare(1, 'a', 2)
print(is_less(1, 2))
"#,
    );
}

#[test]
fn a_numeric_loop_needs_a_step() {
    expects(
        r#"
return function()
  for i = 1, 10, 0 do print(i) end -- expect: zero-step
  for i = 10, 1, -1 do print(i) end
  local none = 0
  for i = 1, 10, none do print(i) end -- expect: zero-step
end
"#,
    );
}

#[test]
fn a_comparison_must_be_able_to_hold() {
    expects(
        r#"
--- @param n integer
--- @param s string
--- @param key 'a'|'b'
--- @param node demo.Node
--- @param circle demo.Circle
--- @param value unknown
return function(n, s, key, node, circle, value)
  if type(value) == 'strnig' then print(1) end -- expect: never-equal
  if key == 'c' then print(2) end -- expect: never-equal
  if n ~= 'a' then print(3) end -- expect: never-equal
  if node == circle then print(4) end -- expect: never-equal
  if type(value) == 'string' or key == 'a' or s == 'c' or n == 1 then print(5) end
  if node == node.next or value == n or key == s or type(value) == 'proto' then print(6) end
  if n == nil or nil ~= node then print(7) end
  local mode = 'on'
  while true do
    if mode == 'off' then break end
    if s == 'x' then mode = 'off' end
  end
  local count = 0
  local function add() count = count + 1 end
  add()
  return count == 1
end
"#,
    );
}

#[test]
fn the_left_side_of_an_or_must_be_able_to_be_true() {
    expects(
        r#"
--- @param ok boolean
--- @param value unknown
--- @param loading boolean?
--- @param name string?
--- @param node demo.Node?
--- @diagnostic disable-next-line: explicit-any
--- @param open any
return function(ok, value, loading, name, node, open)
  print(ok and nil or tostring(value)) -- expect: never-true
  print(loading == nil and false or loading) -- expect: never-true
  if (ok and nil) or name then print(1) end -- expect: never-true
  print(name or ok and nil or 2)
  print(ok and 1 or nil, ok and name or nil, ok and loading or false)
  print(value or 1, open or 1, ok and open or 1, ok and value or 1, node or 1)
  print(ok and nil, not ok and 'a' or 'b')
  local found = nil
  for _, item in ipairs { 1, 2 } do
    print(found or item)
    found = item
  end
  local count = nil --- @type integer?
  local function add() count = (count or 0) + 1 end
  add()
  return count or 0
end
"#,
    );
}

/// A caller without types can pass nil where the type has none.
#[test]
fn an_or_can_test_a_value_for_nil_that_its_type_does_not_have() {
    expects(
        r#"
--- @param name string
--- @param ok boolean
return function(name, ok)
  if not name or name == '' then return 1 end
  if ok and not name or name == 'a' then return 2 end
  if not name and ok or name == 'b' then return 3 end
  return not (name) or ok
end
"#,
    );
}

#[test]
fn a_write_with_a_computed_key_may_set_any_field_of_the_table() {
    expects(
        r#"
--- @param src table<string, string>
--- @param key string
return function(src, key)
  local copied = {}
  for k, v in pairs(src) do copied[k] = v end
  copied.host = copied.host or 'localhost'
  local set = {}
  set[key] = src.x or ''
  if set.host == 'x' then print(1) end
  set.host = 'y'
  local nested = {}
  for _ = 1, 2 do
    for k, v in pairs(src) do
      if k ~= '' then nested[k] = v end
    end
  end
  print(nested.host or 1)
  nested.host = 'z'
  local filled = {}
  local function fill() filled[key] = 'a' end
  fill()
  print(filled.host or 1)
  filled.host = 'b'
  local given = {}
  --- @param t table<string, string>
  local function give(t) t[key] = 'a' end
  give(given)
  print(given.host or 1)
  given.host = 'c'
  local untyped = {}
  local function put(t) t[key] = 'a' end
  put(untyped)
  print(untyped.host or 1)
  untyped.host = 'e'
  local other = {}
  print(other.host or 1) -- expect: never-true
  other.host = 'd'
end
"#,
    );
}

#[test]
fn a_call_after_a_nav_gives_one_value_unless_an_assignment_or_a_for_takes_more() {
    expects(
        r#"
local t = { f = function() return 1, 'x' end }
function t.each() return ipairs({ 5 }) end
--- @param a integer
--- @param b string
local function two(a, b) print(a, b) end

local a, b = t?.f()
print(a + 1, b .. 'y')
print(b + 1) -- expect: operand-type-mismatch
a, b = t?.f()
print(b + 1) -- expect: operand-type-mismatch
for _, item in t.each() do print(item + 1) end
for _, item in t?.each() do print(item + 1) end

two(t.f())
two(t?.f()) -- expect: missing-parameter
two((t?.f)()) -- a parenthesis ends the chain
local function pass() return t?.f() end
local _, second = pass() -- expect: unbalanced-assignments
print(second .. 'y') -- expect: need-check-nil
local list = { t?.f() }
print(list[2] .. 'y') -- expect: undefined-field
two(select(1, t?.f())) -- expect: missing-parameter
"#,
    );
}

#[test]
fn a_nil_before_a_nav_skips_the_rest_of_the_chain() {
    expects(
        r#"
--- @class demo.Link
--- @field value integer
--- @field next demo.Link
--- @field last demo.Link?
--- @field get fun(): integer
--- @field map fun(value: integer): integer
--- @field size fun(self: demo.Link): integer

--- @param maybe demo.Link?
--- @param always demo.Link
local function run(maybe, always)
  print(maybe?.get(), maybe?.next.get(), maybe?.next.next.value)
  print(maybe?.next:size(), maybe?.:size(), maybe?.next['next'].value)
  print(maybe?.next?.next.value, maybe?.last?.next.value)
  print(always?.next.get() + 1, always?.get().bad) -- expect: undefined-field

  print(maybe?.next.map(maybe.value), maybe?.map(maybe.value), maybe.value) -- expect: need-check-nil
end

--- @param maybe demo.Link?
local function after(maybe)
  print(maybe?.value + 1) -- expect: need-check-nil
  print(maybe?.get() + 1) -- expect: need-check-nil
  print(maybe?.next.value + 1) -- expect: need-check-nil

  print(maybe?.last.value) -- expect: need-check-nil
end

--- @param maybe demo.Link?
local function parentheses(maybe)
  print((maybe?.get)()) -- expect: need-check-nil
  print((maybe?.next).value) -- expect: need-check-nil
end

--- @param maybe demo.Link?
local function test(maybe)
  if maybe?.next.last then print(maybe.value, maybe.next.last.value) end
  if maybe?.next.value == 3 then print(maybe.value) end
  if maybe?.value ~= nil then print(maybe.value) else print(maybe.value) end -- expect: need-check-nil
  local value = maybe?.next.value
  if value then print(value + 1) end
end

run(nil, nil) -- expect: param-type-mismatch
after(nil)
parentheses(nil)
test(nil)
"#,
    );
}

#[test]
fn a_nil_before_a_nav_skips_an_assignment() {
    expects(
        r#"
--- @class demo.Link
--- @field value integer
--- @field name string
--- @field next demo.Link
--- @field last demo.Link?

--- @return demo.Link?
local function find() end

--- @param maybe demo.Link?
local function run(maybe)
  maybe?.value = 1
  maybe?.next.value = 2
  maybe?.next['value'] = maybe.value
  find()?.value = 1
  find()?.next.value = 1
  find()?.value += 1
  find()?.next.name ..= 'x'
  find()?.name += 1 -- expect: operand-type-mismatch
  find()?.next.value = 'x' -- expect: assign-type-mismatch
  maybe?.next.value += maybe.value
  maybe?.next.value = 'x' -- expect: assign-type-mismatch
  maybe?.last.value = 3 -- expect: need-check-nil
  print(maybe.value) -- expect: need-check-nil
end

run(nil)
"#,
    );
}

#[test]
fn a_metamethod_gives_what_the_class_says_about_its_operator() {
    expects(
        r#"
--- @class demo.V
--- @field x number
--- @operator unm: demo.V
--- @operator add(demo.V): demo.V
--- @operator len: integer
--- @operator call(string): string
local V = {}
V.__index = V
--- @param x number
--- @return demo.V
function V.new(x) return setmetatable({ x = x }, V) end
function V:__unm() return V.new(-self.x) end
--- @param other demo.V
function V:__add(other) return self.x + other.x end -- expect: assign-type-mismatch
V.__len = function() return 'x' end -- expect: assign-type-mismatch
--- @param name string
function V:__call(name) return self.x + #name end -- expect: assign-type-mismatch

--- @class demo.Caller
--- @overload fun(size: number): demo.V
local Caller = setmetatable({}, { __call = function() return 1 end }) -- expect: assign-type-mismatch

--- @class demo.Maker
--- @operator call(string): fun(): string
local Maker = {}
Maker.__index = Maker
--- @param name string
function Maker:__call(name) return function() return name end end
return { V, Caller, Maker }
"#,
    );
}
