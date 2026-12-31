//! Code that no run gets to.
use super::expects;

#[test]
fn code_after_a_statement_that_never_ends_is_unreachable() {
    expects(
        r#"
local M = {}
function M.forever()
  while true do print(1) end
  print(2) -- expect: unreachable-code
  print(3)
end
function M.fails()
  error('no')
  print(2) -- expect: unreachable-code
end
--- @param n integer
function M.branches(n)
  if n > 1 then
    return 1
  else
    error('small') -- expect: else-after-return
  end
  print(n) -- expect: unreachable-code
end
function M.disabled()
  do return end
  print(1) -- expect: unreachable-code
end
function M.breaks()
  while true do
    if M.disabled then break end
  end
  print(1)
end
--- @param kind 'a'|'b'
function M.guards(kind)
  if kind == 'a' then return 1 end
  if kind == 'b' then return 2 end
  error('unknown kind: ' .. kind)
end
--- @param next_item fun(): string
function M.reads(next_item)
  while true do
    local item = next_item()
    if item == nil then break end
  end
  print(1)
end
--- @param list integer[]
function M.jumps(list)
  for _, item in ipairs(list) do
    do goto continue end -- expect: no-goto
    print(item)
    ::continue:: -- expect: no-goto
  end
end
return M
"#,
    );
}

const FEATURES: &str = r#"
local M = {}
--- @param feature string
--- @return 0|1
--- @overload fun(feature: 'old'): 1
--- @overload fun(feature: 'new'): 0
function M.has(feature)
  if feature == 'old' then return 1 end
  if feature == 'new' then return 0 end
  return #feature > 3 and 1 or 0
end
return M
"#;

/// Checks a source that starts with `local has = require('demo.features').has`.
fn expects_with_features(source: &str) {
    let source = format!("local has = require('demo.features').has\n{}", source.trim_start());
    crate::expects_with(&source, &[("lua/demo/features.lua", FEATURES)]);
}

#[test]
fn a_branch_that_the_result_of_a_call_rules_out_is_not_checked() {
    expects_with_features(
        r#"
local text = 'a'
if has 'new' == 1 then text.missing() end
if has 'old' == 0 then text.missing() end
if has 'old' ~= 1 then text.missing() end
if 1 == has 'new' then text.missing() end
if has 'old' == 1 then text.missing() else text.gone() end -- expect: undefined-field
if has 'other' == 1 then text.missing() else text.gone() end -- expect: undefined-field, undefined-field
if not (has 'new' == 1) then text.missing() end -- expect: undefined-field
if has 'new' == 1 and text.missing() then text.gone() end
print(has 'new' == 1 and text.missing() or 2)
print(has 'old' == 1 and 1 or text.missing())
print(has 'new' == 1 ? text.missing() : 2)
"#,
    );
}

#[test]
fn a_variable_keeps_what_the_result_of_a_call_rules_out() {
    expects_with_features(
        r#"
local text = 'a'
const is_new = has 'new' == 1
const old = has 'old'
if is_new then text.missing() end
if not is_new then text.missing() end -- expect: undefined-field
if old == 0 then text.missing() end
return function()
  if is_new then text.missing() end
  return is_new ? text.missing() : 1
end
"#,
    );
}

#[test]
fn a_branch_that_always_returns_leaves_nothing_to_check() {
    expects_with_features(
        r#"
return function()
  local text = 'a'
  if has 'new' == 0 then return end
  text.missing()
end
"#,
    );
}

#[test]
fn a_comment_about_code_that_is_not_checked_is_not_called_useless() {
    expects_with_features(
        r#"
local text = 'a'
if has 'new' == 1 then
  --- @diagnostic disable-next-line: undefined-field
  text.missing()
end
--- @diagnostic disable-next-line: undefined-field
if has 'new' == 1 and text.missing() then print 'a' end
--- @diagnostic disable-next-line: undefined-field -- expect: unused-disable
if has 'old' == 1 then text:upper() end
"#,
    );
}

#[test]
fn a_call_that_never_gives_the_other_value_is_still_a_mistake() {
    expects_with_features(
        r#"
if has 'new' == 2 then print 'a' end -- expect: never-equal
if has 'other' == 2 then print 'a' end -- expect: never-equal
if has 'old' == 'a' then print 'a' end -- expect: never-equal
"#,
    );
}

#[test]
fn a_function_that_only_a_ruled_out_branch_uses_is_used() {
    let folder = crate::project(&[
        ("lua/demo/features.lua", FEATURES),
        ("lua/demo/_util.lua", "local M = {}\nfunction M.old() return 1 end\nreturn M\n"),
        ("lua/demo/init.lua", r#"
local util = require 'demo._util'
if require('demo.features').has 'new' == 1 then util.old() end
"#),
    ]);
    assert_eq!(crate::check(&folder.0).len(), 0);
}
