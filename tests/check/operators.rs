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
