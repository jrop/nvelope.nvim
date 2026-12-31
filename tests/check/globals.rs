//! What the checker knows about a global at each point of the code.
use crate::expects_with;

const MANIFEST: &str = r#"{ "name": "demo", "libs": ["./types"] }"#;
const CONF: &str = "--- @type string|nil\nconf = nil\n--- @type integer\nsize = 1\n";
const NEED: &str = "
--- @param text string
local function need(text) return text end
local M = {}
";

fn expects(functions: &str) {
    let source = format!("{NEED}{functions}return M\n");
    expects_with(&source, &[("nvelope.json", MANIFEST), ("types/conf.lua", CONF)]);
}

#[test]
fn a_global_holds_what_the_code_gives_it() {
    expects(
        r#"
--- @param nothing nil
local function need_nil(nothing) return nothing end
function M.guarded()
  if not conf then return end
  need(conf)
end
function M.emptied()
  if not conf then return end
  conf = nil
  need_nil(conf)
  need(conf) -- expect: param-type-mismatch
end
function M.filled()
  if conf then return end
  conf = 'a'
  need(conf)
end
"#,
    );
}

#[test]
fn code_that_assigns_a_global_ends_what_was_known_about_it() {
    expects(
        r#"
local function reset() conf = nil end
local function resize() size = 2 end
function M.after_a_call()
  if not conf then return end
  resize()
  need(conf)
  reset()
  need(conf) -- expect: param-type-mismatch
end
function M.in_a_loop()
  if not conf then return end
  for _ = 1, 2 do
    need(conf) -- expect: param-type-mismatch
    conf = nil
  end
end
function M.in_a_later_function()
  if not conf then return end
  return function() need(conf) end -- expect: param-type-mismatch
end
"#,
    );
}

#[test]
fn a_global_is_a_field_of_the_environment() {
    expects(
        r#"
local function reset() conf = nil end
function M.read()
  if not _G.conf then return end
  need(conf)
  reset()
  need(_G.conf) -- expect: param-type-mismatch
end
function M.emptied()
  if not conf then return end
  _G.conf = nil -- expect: shared-name
  need(conf) -- expect: param-type-mismatch
end
function M.emptied_through_a_variable()
  local globals = _G
  if not conf or not globals.conf then return end
  globals.conf = nil -- expect: shared-name
  need(conf) -- expect: param-type-mismatch
end
function M.read_through_a_variable()
  local globals = _G
  if not globals.conf then return end
  conf = nil
  need(globals.conf) -- expect: param-type-mismatch
end
"#,
    );
}

#[test]
fn a_field_of_another_table_is_not_a_global() {
    expects(
        r#"
function M.field()
  local own = { conf = 'a' }
  if not conf then return end
  own.conf = nil
  need(conf)
  return own
end
function M.local_with_the_name()
  local _G = { conf = 'a' }
  if not conf then return end
  _G.conf = nil
  need(conf)
  return _G
end
"#,
    );
}

#[test]
fn a_global_takes_only_its_declared_type() {
    expects(
        r#"
function M.used() return need end
function M.wrong() conf = 1 end -- expect: assign-type-mismatch
function M.empty() size = nil end -- expect: assign-type-mismatch
function M.right() conf, size = 'a', 2 end
"#,
    );
}

/// Nothing declares these, so a test through `_G` is the only proof that they exist.
#[test]
fn a_test_through_the_table_of_globals_proves_that_a_global_exists() {
    expects(
        r#"
function M.compared()
  if _G.Other ~= nil then print(Other) end
  if _G.Other == nil then print(Other) end -- expect: undefined-global
  print(Other) -- expect: undefined-global
end
function M.truthy()
  if _G.Other then print(Other.get) end -- expect: need-check-unknown
  if not _G.Other then return end
  print(Other)
end
function M.by_its_own_name()
  if Other ~= nil then print(Other) end -- expect: undefined-global
  if Other and Other.x then return end -- expect: undefined-global
  if type(Other) == 'table' then return end -- expect: undefined-global
end
function M.typed()
  if type(_G.Other) == 'string' then need(Other) end
  if type(_G.Other) ~= 'string' then print(Other) end -- expect: undefined-global
end
function M.emptied(value) -- expect: missing-param-type
  _G.Own = value -- expect: shared-name
  if not _G.Own then return end
  print(Own)
  _G.Own = nil -- expect: shared-name
  print(Own) -- expect: undefined-global
end
function M.in_a_later_function()
  if not _G.Other then return end
  return function() print(Other) end -- expect: undefined-global
end
"#,
    );
}

#[test]
fn a_file_knows_the_global_that_it_defines() {
    expects(
        r#"
--- @param n integer
--- @return integer
function count(n) -- expect: shared-name
  if n == 1 then return 1 end
  need 'a'
  return count(n - 1) + count('a') -- expect: param-type-mismatch
end
total = 1 -- expect: shared-name
function M.later() return count(total) end
function M.other() return missing end -- expect: undefined-global
function M.forgot_local()
  item = 1 -- expect: undefined-global
end
"#,
    );
}
