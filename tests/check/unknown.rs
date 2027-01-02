//! `unknown` is the union of every kind of value, so a test leaves the rest of them.
use crate::{check, expects, project};

#[test]
fn a_test_for_nil_leaves_the_other_values() {
    expects(
        r#"
--- @param value unknown
--- @return string
return function(value)
  if value == nil then return '' end
  --- @type string?
  local text = value -- expect: assign-type-mismatch
  if type(value) == 'boolean' or type(value) == 'number' then return tostring(value) end
  if type(value) == 'table' or type(value) == 'function' or type(value) == 'thread' then return '' end
  if type(value) == 'userdata' or type(value) == 'cdata' then return '' end
  return text or value
end
"#,
    );
}

#[test]
fn a_true_value_is_neither_nil_nor_false() {
    expects(
        r#"
--- @param value true|number|string|table|function|thread|userdata -- expect: bare-type, bare-type
local function take(value) return value end

--- @param value unknown
local function is_cdata(value) return type(value) == 'cdata' end

local M = {}
--- @param value unknown
function M.after(value)
  if not value then return end
  if type(value) ~= 'cdata' then take(value) end
end
--- @param value unknown
function M.negated(value)
  if not (value == nil or value == false or type(value) == 'cdata') then take(value) end
end
--- @param value unknown
function M.stored(value)
  local kind, is_true = type(value), value and true
  if is_true and kind ~= 'cdata' then take(value) end
end
--- @param value unknown
function M.by_a_function(value)
  if value and not is_cdata(value) then take(value) end
end
--- @param box { value: unknown }
function M.field(box)
  if box.value and type(box.value) ~= 'cdata' then take(box.value) end
end
--- @param value unknown
function M.default(value)
  local found = value or 1
  if type(found) ~= 'cdata' then take(found) end
  take(value) -- expect: param-type-mismatch
end
return M
"#,
    );
}

#[test]
fn nothing_is_left_after_a_test_for_every_kind() {
    expects(
        r#"
--- @param value unknown
--- @return integer
return function(value)
  local kind = type(value)
  if kind == 'nil' or kind == 'boolean' or kind == 'number' or kind == 'string' then return 1 end
  if kind == 'table' or kind == 'function' or kind == 'thread' or kind == 'userdata' then return 2 end
  local left = value --- @type never -- expect: assign-type-mismatch
  if kind == 'cdata' then return left end
end
"#,
    );
}

#[test]
fn the_rest_of_an_unknown_value_still_needs_a_test() {
    expects(
        r#"
local M = {}
--- @param value unknown
function M.field(value)
  if value ~= nil then print(value.name) end -- expect: need-check-unknown
end
--- @param value unknown
function M.sum(value)
  if value then print(value + 1) end -- expect: need-check-unknown
end
--- @param value unknown
function M.call(value)
  if type(value) ~= 'table' then value() end -- expect: need-check-unknown
end
--- @param value unknown
function M.protected_call(value)
  print(pcall(value, 1)) -- expect: need-check-unknown
end
--- @param value unknown
function M.loop(value)
  for item in value do print(item) end -- expect: need-check-unknown
end
--- @param value unknown
function M.cdata(value)
  if type(value) == 'cdata' then print(value.x + value[0], value + 1, value(), #value) end
end
return M
"#,
    );
}

#[test]
fn a_message_names_what_the_tests_ruled_out() {
    let source = "
--- @param value string
local function take(value) return value end
--- @param value unknown
return function(value)
  if value == nil then return end
  if type(value) ~= 'table' then take(value) end
  if value and type(value) ~= 'number' then take(value) end
  take(value or {})
end
";
    let folder = project(&[("lua/demo/init.lua", source)]);
    let messages: Vec<String> = check(&folder.0).into_iter().map(|finding| finding.message).collect();
    let found = |rest: &str| format!("expected `string` but found `unknown except {rest}`");
    assert_eq!(messages, [found("nil|table"), found("nil|number|false"), found("nil|false")]);
}

#[test]
fn checks_the_code_that_runs_for_a_value_of_ffi() {
    expects(
        r#"
--- @return table -- expect: bare-type
local function pointer()
  local value = require('ffi').new('int[1]') --- @type any -- expect: explicit-any
  if type(value) == 'cdata' then return 1 end -- expect: return-type-mismatch
  return {}
end
return pointer
"#,
    );
}

#[test]
fn a_message_shows_the_values_of_a_map_as_they_are_written() {
    let source = "
--- @param map table<string, unknown>
--- @return string
return function(map) return map end
";
    let folder = project(&[("lua/demo/init.lua", source)]);
    let messages: Vec<String> = check(&folder.0).into_iter().map(|finding| finding.message).collect();
    assert_eq!(messages, ["expected `string` but found `table<string, unknown>`"]);
}

#[test]
fn checks_the_code_that_runs_for_a_function_prototype_of_luajit() {
    expects(
        r#"
--- @param value unknown
--- @return string
return function(value)
  if type(value) == 'proto' then return 1 end -- expect: return-type-mismatch
  if value then print(value + 1) end -- expect: need-check-unknown
  if type(value) ~= 'proto' and type(value) == 'cdata' then return 1 end -- expect: return-type-mismatch
  return ''
end
"#,
    );
}

#[test]
fn takes_an_unknown_key_that_cannot_be_nil() {
    expects(
        r#"
--- @param given unknown
--- @param key unknown
--- @return table<unknown, unknown>
return function(given, key)
  local copy = {} --- @type table<unknown, unknown>
  if type(given) == 'table' then
    for name, value in pairs(given) do copy[name] = value end
  end
  copy[key] = 1 -- expect: need-check-unknown
  return copy
end
"#,
    );
}
