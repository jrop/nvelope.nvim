//! Functions that nothing reads.
use crate::{Code, check, project};

/// Checks that the functions which nothing reads are those of `wanted`, such as `M.old`, and
/// that nothing else is wrong.
fn finds_unused(files: &[(&str, &str)], wanted: &[&str]) {
    let folder = project(files);
    let mut got: Vec<String> = Vec::new();
    for finding in check(&folder.0) {
        let name = finding.message.split('`').nth(1).filter(|_| finding.code == Code::UnusedFunction);
        let shown = format!("{}:{}: {}: {}", finding.path, finding.span.line, finding.code, finding.message);
        got.push(name.map_or(shown, str::to_string));
    }
    got.sort();
    assert_eq!(got, wanted);
}

#[test]
fn reports_a_function_of_a_module_that_nothing_reads() {
    finds_unused(
        &[
            ("lua/demo/init.lua", r#"
local util = require 'demo._util'
return { start = function() return util.used() end }
"#),
            ("lua/demo/_util.lua", r#"
local M = {}
function M.used() return 1 end
function M.old() return 2 end
M.older = function() return 3 end
M.oldest = || -> 4
return M
"#),
        ],
        &["M.old", "M.older", "M.oldest"],
    );
}

#[test]
fn tells_two_functions_with_one_name_apart_by_the_type_they_are_read_from() {
    finds_unused(
        &[
            ("lua/demo/init.lua", r#"
local util = require 'demo._util'
return { start = function() return util.used() end }
"#),
            ("lua/demo/_util.lua", r#"
--- @class demo.Cat
local Cat = {}
Cat.__index = Cat
function Cat:speak() return 'meow' end

--- @class demo.Dog
local Dog = {}
Dog.__index = Dog
function Dog:speak() return 'woof' end

local M = {}
function M.used()
  local cat, dog = setmetatable({}, Cat), setmetatable({}, Dog)
  return cat:speak() .. type(dog)
end
return M
"#),
        ],
        &["Dog:speak"],
    );
}

#[test]
fn reports_a_function_that_only_an_unused_function_reads() {
    finds_unused(
        &[
            ("lua/demo/init.lua", r#"
local util = require 'demo._util'
return { start = function() return util.used() end }
"#),
            ("lua/demo/_util.lua", r#"
local M = {}
function M.used() return 1 end
function M.helper() return M.helper end
function M.old() return M.helper() end
return M
"#),
        ],
        &["M.helper", "M.old"],
    );
}

#[test]
fn keeps_what_the_entry_module_gives_its_users_but_not_what_is_private() {
    finds_unused(
        &[
            ("lua/demo.lua", r#"
--- @class demo.Doc
local Doc = {}
Doc.__index = Doc
function Doc:close() end
function Doc:_flush() end
--- @private
function Doc:reset() end

--- @class demo.Event
local Event = {}
Event.__index = Event
function Event:stop() end

local M = {}
--- @param on_event fun(event: demo.Event)
--- @return demo.Doc
function M.open(on_event)
  on_event(setmetatable({}, Event))
  return setmetatable({}, Doc)
end
function M._internal() end
return M
"#),
        ],
        &["Doc:_flush", "Doc:reset", "M._internal"],
    );
}

#[test]
fn keeps_a_function_that_fills_a_field_that_the_entry_module_declares() {
    finds_unused(
        &[
            ("lua/demo.lua", r#"
--- @class demo.Hooks
--- @field on_name fun(name: string): integer
local hooks = {} --- @type demo.Hooks
function hooks.on_name(name) return #name end
return { hooks = hooks }
"#),
        ],
        &[],
    );
}

#[test]
fn keeps_a_function_that_a_computed_key_reads_through_its_declared_field() {
    finds_unused(
        &[
            ("lua/demo/init.lua", r#"
local util = require 'demo._util'
return { start = function() return util.used() end }
"#),
            ("lua/demo/_util.lua", r#"
--- @class demo.Readers
--- @field a fun(n: integer): string
--- @field b fun(n: integer): string
local readers = {}
function readers.a(n) return tostring(n) end
function readers.b(n) return tostring(n + 1) end

--- @param kind 'a'|'b'
--- @return string
local function read(kind) return readers[kind](1) end

local M = {}
function M.used() return read 'a' end
function M.b() return 2 end
return M
"#),
        ],
        &["M.b"],
    );
}

#[test]
fn keeps_every_function_that_a_computed_key_or_a_loop_can_read() {
    finds_unused(
        &[
            ("lua/demo/_actions.lua", r#"
local M = {}
function M.open() end
return M
"#),
            ("lua/demo/_hooks.lua", r#"
local M = {}
function M.save() end
return M
"#),
            ("lua/demo/init.lua", r#"
local actions = require 'demo._actions'
local hooks = require 'demo._hooks'
--- @param name string
local function run(name) return actions[name] end
for _, hook in pairs(hooks) do
  hook()
end
return { run = run }
"#),
        ],
        &[],
    );
}

#[test]
fn leaves_alone_a_table_that_is_typed_as_a_map() {
    finds_unused(
        &[
            ("lua/demo/init.lua", r#"
local handlers = {} --- @type table<string, fun(): string>
function handlers.open() return 'open' end
--- @param name string
local function run(name)
  local handler = handlers[name]
  return handler and handler()
end
return { run = run }
"#),
        ],
        &[],
    );
}

#[test]
fn keeps_a_name_that_is_read_from_a_value_of_an_unknown_type() {
    finds_unused(
        &[
            ("lua/demo/_actions.lua", r#"
local M = {}
function M.open() end
function M.shut() end
return M
"#),
            ("lua/demo/init.lua", r#"
--- @diagnostic disable-next-line: explicit-any
--- @param value any
local function run(value) return value.open() end
return { run = run }
"#),
        ],
        &["M.shut"],
    );
}

#[test]
fn keeps_a_method_that_a_read_from_its_parent_class_can_reach() {
    finds_unused(
        &[
            ("lua/demo/init.lua", r#"
local util = require 'demo._util'
return { start = function() return util.used() end }
"#),
            ("lua/demo/_util.lua", r#"
--- @class demo.Animal
local Animal = {}
Animal.__index = Animal
function Animal:speak() return '' end

--- @class demo.Cow: demo.Animal
local Cow = {}
Cow.__index = Cow
function Cow:speak() return 'moo' end

--- @param animal demo.Animal
local function voice(animal) return animal:speak() end

local M = {}
function M.used() return voice(setmetatable({}, Cow)) end
return M
"#),
        ],
        &[],
    );
}

#[test]
fn a_module_is_private_when_a_part_of_its_path_starts_with_an_underscore() {
    let module = "local M = {}\nfunction M.open() end\nreturn M\n";
    for public in ["lua/demo.lua", "lua/demo/init.lua", "lua/demo/util.lua", "lua/demo/util/init.lua"] {
        finds_unused(&[(public, module)], &[]);
    }
    for private in ["lua/_demo.lua", "lua/demo/_util.lua", "lua/demo/_internal/util.lua", "spec/helper.lua"] {
        finds_unused(&[(private, module)], &["M.open"]);
    }
}

#[test]
fn keeps_what_neovim_calls_by_name() {
    finds_unused(
        &[
            ("lua/demo/_tools/health.lua", r#"
local M = {}
function M.check() end
return M
"#),
            ("lua/demo/init.lua", r#"
local M = {}
function M.start() vim.o.operatorfunc = "v:lua.require'demo._util'.operator" end
return M
"#),
            ("lua/demo/_util.lua", r#"
local M = {}
function M.operator() end
return M
"#),
        ],
        &[],
    );
}

#[test]
fn counts_a_read_from_a_spec_or_a_script() {
    finds_unused(
        &[
            ("lua/demo/_util.lua", r#"
local M = {}
function M.tested() end
return M
"#),
            ("spec/util_spec.lua", r#"
require('demo._util').tested()
"#),
        ],
        &[],
    );
}

#[test]
fn can_be_turned_off_where_the_function_is() {
    finds_unused(
        &[
            ("lua/demo/_util.lua", r#"
local M = {}
--- @diagnostic disable-next-line: unused-function
function M.kept() end
return M
"#),
        ],
        &[],
    );
}

#[test]
fn reads_the_code_in_a_string_and_not_a_sentence() {
    finds_unused(
        &[
            ("lua/demo/init.lua", r#"
local util = require 'demo._util'
return { start = function()
  vim.keymap.set('n', 'x', '<cmd>lua local u = require("demo._util") u.mapped()<cr>')
  vim.o.tabline = "%!v:lua.require'demo._util'.line()"
  error 'we require a sentence, not code'
end }
"#),
            ("lua/demo/_util.lua", r#"
local M = {}
function M.mapped() return 1 end
function M.line() return 1 end
function M.sentence() return 2 end
return M
"#),
        ],
        &["M.sentence", "lua/demo/init.lua:1: unused-local: 'util' is never read"],
    );
}

#[test]
fn a_local_does_not_hide_another_one_of_its_function() {
    crate::expects(
        r#"
local size = 1
--- @param n integer
--- @param opts? { wide: boolean }
return function(n, opts)
  local opts = opts or {}
  local found = false
  for i = 1, n do
    local found = i > 2 -- expect: redefined-local
    print(found)
  end
  for n = 1, 2 do print(n) end -- expect: redefined-local
  local _, first = n, 1
  local _, last = n, 2
  local count = 1
  local count = count + 1
  print(first, last, count)
  local function inner(found, size) return found, size end -- expect: missing-param-type, missing-param-type
  return found, size, opts, inner
end
"#,
    );
}
