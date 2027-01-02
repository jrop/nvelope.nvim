//! What `shake` leaves of a project.
use crate::text;
use nvelope::check::{SHAKEN_ROOT, shake};
use std::collections::BTreeMap;

const USES_NOTHING: &str = "local util = require 'demo.util'\nreturn {}\n";

/// Shakes `util`, a module that the module `entry` reads.
fn leaves(util: &str, entry: &str, want: &str) {
    let sources = [("lua/demo/init.lua", entry), ("lua/demo/util.lua", util)];
    let sources = sources.map(|(path, source)| (path.to_string(), text(source).into()));
    let left = shake(&BTreeMap::from(sources), &["neovim".into()]).unwrap();
    assert_eq!(String::from_utf8_lossy(&left["lua/demo/util.lua"]), text(want));
}

fn keeps(util: &str) {
    leaves(util, USES_NOTHING, util);
}

/// Windows gives another error than "not found" for a path that holds one of these.
#[test]
fn has_a_root_that_every_system_accepts_as_a_path() {
    assert!(!SHAKEN_ROOT.contains(['<', '>', ':', '"', '|', '?', '*', '\\']), "{SHAKEN_ROOT}");
}

#[test]
fn drops_the_functions_that_nothing_calls_with_their_comments() {
    leaves(
        r#"
local M = {}

--- Used.
function M.used() return 1 end

--- Not used.
--- @return integer
function M.old() return 2 end

return M
"#,
        r#"
local util = require 'demo.util'
return { run = function() return util.used() end }
"#,
        r#"
local M = {}

--- Used.
function M.used() return 1 end

return M
"#,
    );
}

#[test]
fn follows_what_a_used_function_uses_through_locals_and_fields() {
    leaves(
        r#"
local M = {}
local limit, spare = 1, 2
local unused = 3
local function helper() return limit end
local function lonely() return unused end
function M.base() return helper() end
function M.top() return M.base() end
function M.old() return lonely() end
return M
"#,
        r#"
local util = require 'demo.util'
return { run = function() return util.top() end }
"#,
        r#"
local M = {}
local limit, spare = 1, 2
local function helper() return limit end
function M.base() return helper() end
function M.top() return M.base() end
return M
"#,
    );
}

#[test]
fn keeps_what_the_entry_module_returns_which_users_can_call_and_drops_the_rest() {
    let left = shake(&BTreeMap::from([("lua/demo.lua".to_string(), text(r#"
local M = {}
local unused = {}
function M.a() end
return M
"#).into())]), &[]).unwrap();
    assert_eq!(left["lua/demo.lua"], text(r#"
local M = {}
function M.a() end
return M
"#).as_bytes());
}

#[test]
fn drops_a_call_when_the_function_it_calls_only_makes_values() {
    leaves(
        r#"
local M = {}
local function leaf(name)
  local label = name
  return { name = label, test = function(value) return type(value) == name end }
end
local function named(name) return leaf(name) end
M.string = named 'string'
M.number = named 'number'
M['nil'] = leaf 'nil'
return M
"#,
        r#"
return { number = require('demo.util').number }
"#,
        r#"
local M = {}
local function leaf(name)
  local label = name
  return { name = label, test = function(value) return type(value) == name end }
end
local function named(name) return leaf(name) end
M.number = named 'number'
return M
"#,
    );
}

#[test]
fn keeps_a_statement_that_does_something_besides_defining_a_value() {
    keeps(
        r#"
local M = {}
M.ns = vim.api.nvim_create_namespace "x"
return M
"#,
    );
    keeps(
        r#"
local M = {}
local dep = require "dep"
return M
"#,
    );
    keeps(
        r#"
local count = 0
local function log() count = count + 1 end
local x = log()
"#,
    );
    keeps(
        r#"
local M = {}
M.sum = one + two
return M
"#,
    );
    keeps(
        r#"
local M = {}
M.first = undefined_name
return M
"#,
    );
    keeps(
        r#"
local M = {}
M.first = string.nope
return M
"#,
    );
}

#[test]
fn drops_a_definition_that_only_reads_what_lua_or_neovim_declares() {
    leaves(
        r#"
local M = {}
M.a = string.format
M.b = vim.api
M.c = print
return M
"#,
        USES_NOTHING,
        r#"
local M = {}
return M
"#,
    );
}

#[test]
fn keeps_every_field_of_a_table_that_is_used_as_a_whole() {
    keeps(
        r#"
local M = {}
function M.a() end
for _, f in pairs(M) do f() end
return M
"#,
    );
    keeps(
        r#"
local M = {}
function M.a() end
print(M[x])
return M
"#,
    );
    keeps(
        r#"
local M = {}
function M.a() end
return setmetatable(M, {})
"#,
    );
    keeps(
        r#"
local M = {}
function M:a() return self.b end
function M.b() end
print(M:a())
return M
"#,
    );
    keeps(
        r#"
local M = {}
local alias = M
alias.a = 1
return M
"#,
    );
}

#[test]
fn keeps_every_field_when_a_used_function_uses_the_whole_table() {
    leaves(
        r#"
local Class = {}
Class.__index = Class
function Class.new() return setmetatable({}, Class) end
function Class:size() return 1 end
return Class
"#,
        r#"
local util = require 'demo.util'
return { run = function() return util.new() end }
"#,
        r#"
local Class = {}
Class.__index = Class
function Class.new() return setmetatable({}, Class) end
function Class:size() return 1 end
return Class
"#,
    );
    leaves(
        r#"
local M = {}
function M.new() return pairs(M) end
function M.b() end
return M
"#,
        r#"
local util = require 'demo.util'
return { run = function() return util.new() end }
"#,
        r#"
local M = {}
function M.new() return pairs(M) end
function M.b() end
return M
"#,
    );
    leaves(
        r#"
local M = {}
function M:new() return self.b() end
function M.b() end
return M
"#,
        r#"
local util = require 'demo.util'
return { run = function() return util.new() end }
"#,
        r#"
local M = {}
function M:new() return self.b() end
function M.b() end
return M
"#,
    );
}

#[test]
fn keeps_a_variable_that_used_code_only_assigns() {
    keeps(
        r#"
local M = {}
local last
print(function() last = 1 end)
return M
"#,
    );
}

#[test]
fn keeps_every_assignment_to_a_variable_that_is_read() {
    leaves(
        r#"
local handler
local other
handler = function() end
other = function() end
print(handler)
"#,
        USES_NOTHING,
        r#"
local handler
handler = function() end
print(handler)
"#,
    );
}

#[test]
fn drops_functions_that_only_use_each_other() {
    leaves(
        r#"
local a, b
a = function() return b() end
b = function() return a() end
return 1
"#,
        USES_NOTHING,
        r#"
return 1
"#,
    );
}

#[test]
fn tells_shadowed_names_apart() {
    leaves(
        r#"
local x = 1
local y = x
local x = 2
return x
"#,
        USES_NOTHING,
        r#"
local x = 2
return x
"#,
    );
}

#[test]
fn drops_what_no_module_reads() {
    leaves(
        r#"
local M = {}
function M.a() end
function M.b() end
return M
"#,
        r#"
local util = require 'demo.util'
return { run = function() util.a() end }
"#,
        r#"
local M = {}
function M.a() end
return M
"#,
    );
    leaves(
        r#"
local M = {}
function M.a() end
function M.b() end
return M
"#,
        r#"
return { run = function() require('demo.util').a() end }
"#,
        r#"
local M = {}
function M.a() end
return M
"#,
    );
}

#[test]
fn keeps_the_whole_module_when_the_types_cannot_follow_it() {
    leaves(
        r#"
local M = {}
function M.a() end
function M.b() end
return M
"#,
        r#"
local util = require 'demo.util'
print(util)
return {}
"#,
        r#"
local M = {}
function M.a() end
function M.b() end
return M
"#,
    );
    leaves(
        r#"
local M = {}
function M.a() end
function M.b() end
return M
"#,
        r#"
return { run = function(name) return require('demo.' .. name) end }
"#,
        r#"
local M = {}
function M.a() end
function M.b() end
return M
"#,
    );
    leaves(
        r#"
local M = {}
function M.a() end
function M.b() end
return M
"#,
        r#"
local ok, util = pcall(require, 'demo.util')
return { ok = ok, util = util }
"#,
        r#"
local M = {}
function M.a() end
function M.b() end
return M
"#,
    );
}

#[test]
fn drops_a_method_that_no_value_of_the_class_is_asked_for() {
    leaves(
        r#"
--- @class demo.Dog
local Dog = {}
Dog.__index = Dog
--- @return demo.Dog
function Dog.new() return setmetatable({}, Dog) end
function Dog:speak() return self:sound() end
function Dog:sound() return 'woof' end
function Dog:_sleep() end
return Dog
"#,
        r#"
local Dog = require 'demo.util'
print(Dog.new():speak())
return {}
"#,
        r#"
--- @class demo.Dog
local Dog = {}
Dog.__index = Dog
--- @return demo.Dog
function Dog.new() return setmetatable({}, Dog) end
function Dog:speak() return self:sound() end
function Dog:sound() return 'woof' end
return Dog
"#,
    );
}

#[test]
fn keeps_every_method_when_code_reads_any_field_of_an_unknown_value() {
    let util = r#"
--- @class demo.Dog
local Dog = {}
Dog.__index = Dog
--- @return demo.Dog
function Dog.new() return setmetatable({}, Dog) end
function Dog:speak() return self:sound() end
function Dog:sound() return 'woof' end
function Dog:_sleep() end
return Dog
"#;
    let get = "function(value, key) return value[key] end";
    let get_of_table = "function(value, key) return type(value) == 'table' and value[key] end";
    for get in [
        get.to_string(),
        get_of_table.to_string(),
        format!("--- @param value table\n{get}"),
        format!("--- @param value table<string, unknown>\n{get}"),
        format!("--- @param value unknown\n{get_of_table}"),
    ] {
        let entry = format!("local Dog = require 'demo.util'\nprint(Dog.new():speak())\nreturn {{ get =\n{get}\n}}\n");
        leaves(util, &entry, util);
    }
}

#[test]
fn takes_only_comments_with_a_statement_not_a_string_that_looks_like_one() {
    leaves(
        r#"
local M = {}
M.text = [[
-- text]]
local function gone() end
return M
"#,
        r#"
return require('demo.util').text
"#,
        r#"
local M = {}
M.text = [[
-- text]]
return M
"#,
    );
    leaves(
        r#"
local M = {}
--[[ Not
used. ]]
local function gone() end
return M
"#,
        USES_NOTHING,
        r#"
local M = {}
return M
"#,
    );
}

#[test]
fn keeps_a_read_that_fails_when_it_runs() {
    keeps(
        r#"
local gone = vim.no_such.thing
return {}
"#,
    );
    keeps(
        r#"
local gone = vim.o.lines.thing
return {}
"#,
    );
    keeps(
        r#"
local gone = string.format.thing
return {}
"#,
    );
}

#[test]
fn drops_a_read_that_cannot_fail() {
    leaves(
        r#"
local a, b, c = vim.api.nvim_echo, vim.g.name, string.format
local d = vim.bo.filetype
return {}
"#,
        USES_NOTHING,
        r#"
return {}
"#,
    );
}

#[test]
fn keeps_what_a_module_that_opens_with_meta_uses() {
    leaves(
        r#"
local M = {}
function M.used() return 1 end
function M.old() return 2 end
return M
"#,
        "---@meta\nlocal util = require 'demo.util'\nreturn { value = util.used() }\n",
        r#"
local M = {}
function M.used() return 1 end
return M
"#,
    );
}
