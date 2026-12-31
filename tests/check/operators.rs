//! Operators whose operands do not go together.
use super::{expects, expects_with};

#[test]
fn a_default_adds_no_type_to_a_value_that_is_never_missing() {
    expects_with(
        r#"
--- @class demo.Point
--- @field row integer
--- @field is_shown boolean
--- @field size integer?
--- @param point demo.Point
--- @param other table<string, string>
return function(point, other)
  local a = point.row or other.a --- @type integer
  local b = point.row ?? other.a --- @type integer
  local c = point.is_shown ?? other.a --- @type boolean
  local d = point.is_shown or other.a --- @type true -- expect: assign-type-mismatch
  local e = point.size or other.a --- @type integer -- expect: assign-type-mismatch
  local f = point.size ?? 1 --- @type integer
  local g = (point.row or other.a) + 1
  local h = require('demo.row')(point) --- @type integer
  local schedule = vim.schedule or other.a
  if type(schedule) == 'table' then schedule = nil end
  print(a, b, c, d, e, f, g, h, schedule)
end
"#,
        &[(
            "lua/demo/row.lua",
            r#"
--- @param point demo.Point
return function(point) return point.row or point.size end
"#,
        )],
    );
}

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

#[test]
fn the_right_side_of_an_or_runs_only_when_the_test_before_a_true_value_failed() {
    expects(
        r#"
--- @param x string|integer
--- @param make fun(): string
--- @param find fun(): string?
return function(x, make, find)
  local is_text = type(x) == 'string'
  return {
    type(x) == 'string' and 1 or x + 1,
    type(x) == 'string' and 'a' or x + 1,
    type(x) == 'string' and {} or x + 1,
    type(x) == 'string' and make() or x + 1,
    type(x) == 'string' and x:upper() or x + 1,
    type(x) == 'string' and #x or x + 1,
    type(x) == 'string' and (function() end) or x + 1,
    type(x) == 'string' and x .. 'a' or x + 1,
    is_text and 1 or x + 1,
    type(x) == 'string' and find() or x + 1, -- expect: operand-type-mismatch
    type(x) == 'string' and tonumber(x) or x + 1, -- expect: operand-type-mismatch
  }
end
"#,
    );
}

#[test]
fn a_test_with_a_true_value_says_as_much_as_the_test_alone() {
    expects(
        r#"
--- @param x string|integer
--- @param name? string
return function(x, name)
  if not (type(x) == 'string' and 1) then print(x + 1) end
  if name == nil and 'a' then return end
  print(name:upper())
end
"#,
    );
}

#[test]
fn a_value_of_a_type_parameter_can_be_false() {
    expects(
        r#"
--- @generic T
--- @param x string|integer
--- @param get fun(): T
--- @return T|integer
return function(x, get)
  return type(x) == 'string' and get() or x + 1 -- expect: operand-type-mismatch
end
"#,
    );
}

#[test]
fn a_condition_keeps_what_it_proves_however_its_parts_are_nested() {
    expects(
        r#"
--- @param x string|integer
--- @param c boolean
--- @param make fun(): string
return function(x, c, make)
  local is = type(x) == 'string'
  local kept = is and 1
  local chosen = is ? 'a' : nil
  if not kept then print(x + 1) end
  if not chosen then print(x + 1) end
  if is and c then print(x:upper()) elseif is then print(x:lower()) else print(x + 1) end
  return {
    is and (c and 1 or 2) or x + 1,
    is and (c ? 1 : 2) or x + 1,
    is and (c and make() or 'b') or x + 1,
    (is ? 1 : nil) or x + 1,
    (is ? true : false) ? 1 : x + 1,
    (is ? c : false) ? x .. 'a' : 1,
    (is ? c : false) or x + 1, -- expect: operand-type-mismatch
    (is and 1) ? 1 : x + 1,
    not (is and 1) and x + 1,
    not not is ? 1 : x + 1,
    not (not is and c) and 1 or x + 1,
    not (is and c) and x + 1, -- expect: operand-type-mismatch
    (is or c) and 1 or x + 1,
    { y = is and 1 or x + 1 },
  }
end
"#,
    );
}

#[test]
fn a_field_can_lack_the_value_that_its_type_promises() {
    expects(
        r#"
--- @param x string|integer
return function(x)
  local is = type(x) == 'string'
  return is and vim.api.nvim_echo or x + 1, is and vim.fn or x + 1 -- expect: operand-type-mismatch, operand-type-mismatch
end
"#,
    );
}

#[test]
fn an_operator_must_fit_each_alternative_of_its_operands() {
    expects(
        r#"
--- @class demo.Vec
--- @field x number
--- @operator unm: demo.Vec
--- @operator add(unknown): demo.Vec
--- @operator concat(unknown): demo.Vec
--- @operator lt(demo.Vec): boolean

--- @param vec demo.Vec
--- @param or_flag demo.Vec|boolean
--- @param or_number demo.Vec|number
--- @param or_nil demo.Vec?
--- @param flag boolean
return function(vec, or_flag, or_number, or_nil, flag)
  print((vec + 1).x, (1 + vec).x, (flag + vec).x, (-vec).x, (vec .. flag).x, ('a' .. vec).x, ('a' .. 'b' .. vec).x)
  print(vec < vec, vec > vec)
  print(or_flag + 1) -- expect: operand-type-mismatch
  print(1 + or_flag) -- expect: operand-type-mismatch
  print(-or_flag) -- expect: operand-type-mismatch
  print(or_flag .. 'x') -- expect: operand-type-mismatch
  print(or_flag < vec) -- expect: operand-type-mismatch, operand-type-mismatch
  print(vec < or_flag) -- expect: operand-type-mismatch, operand-type-mismatch
  print(vec < 1) -- expect: operand-type-mismatch
  print(or_flag + vec, vec + or_flag, or_flag .. vec, or_number + 1, -or_number)
  print((or_number + 1).x) -- expect: undefined-field
  print(or_nil and or_nil + 1, or_nil and -or_nil)
end
"#,
    );
}

#[test]
fn an_operator_reports_nil_also_when_a_class_defines_it() {
    expects(
        r#"
--- @class demo.Vec
--- @field x number
--- @operator unm: demo.Vec
--- @operator add(unknown): demo.Vec
--- @operator concat(unknown): demo.Vec
--- @operator lt(demo.Vec): boolean

--- @type fun(): demo.Vec?
local find = function() end
print(find() + 1) -- expect: need-check-nil
print(1 + find()) -- expect: need-check-nil
print(-find()) -- expect: need-check-nil
print(find() .. 'x') -- expect: need-check-nil
print(find() < find()) -- expect: need-check-nil, need-check-nil
"#,
    );
}

#[test]
fn a_test_for_nil_can_have_any_form() {
    expects(
        r#"
--- @param a string
--- @param b string
--- @param c boolean
--- @param pick boolean
return function(a, b, c, pick)
  print(not a or c)
  print(not a or not b or c)
  print((not a or not b) or c)
  print(c or not a or c)
  print((pick and not a) or c)
  print((pick ? not a : not b) or c)
  local lacks = not a
  print(lacks or c)
  local lacks_one = not a or not b
  print(lacks_one or c)
  local never = pick and nil
  print(never or c) -- expect: never-true
  print(a == nil or c)
  local is_nil = a == nil
  print(is_nil or c)
end
"#,
    );
}
