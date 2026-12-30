//! The module that `nvl build` writes from `generate()`: checks that run with the program.
use super::*;

const GENERATE: &str = "return require('nvl.types').generate()\n";
const TYPES: &str = "lua/myplug/types.lua";

const SETUP: &str = "\
local types = require 'myplug.types'

---@class (exact) myplug.Opts
---@field name string
---@field mode? 'n'|'v'

local M = {}

---@param opts myplug.Opts
function M.setup(opts)
  opts = types.check(opts, 'myplug.Opts')
  return opts.name
end

return M
";

const POINT: &str = "\
local types = require 'myplug.types'
---@class myplug.Point
---@field x number
";

fn unbuilt(init: &str) -> Project {
    Project::new(&[
        ("nvelope.json", r#"{ "name": "myplug", "libs": ["neovim"] }"#),
        ("lua/myplug/types.build.lua", GENERATE),
        ("lua/myplug/init.lua", init),
    ])
}

fn built(init: &str) -> Project {
    let project = unbuilt(init);
    project.install(&[]);
    project
}

/// An expression that is what `call` returns, or its error without the place.
fn outcome(call: &str) -> String {
    format!("(tostring(select(2, pcall(function() return {call} end))):gsub('^[^ ]*:%d+: ', ''))")
}

impl Project {
    fn outcome(&self, call: &str) -> String {
        self.lua(&format!("return {}", outcome(call))).as_str().unwrap().to_string()
    }

    /// Replaces the sources with their bundle, so nothing can read the annotations.
    fn keep_only_the_bundle(&self) -> Bundle {
        let out = self.beside("myplug.lua");
        let bundle = Bundle::from_report(&self.nvl(&["bundle", "--out", &out, "myplug"]).ok());
        std::fs::remove_dir_all(self.root.join("lua")).unwrap();
        self.write("lua/myplug.lua", &bundle.text());
        bundle
    }
}

/// Runs `calls` in Neovim in development, and then in a bundle without the source.
#[track_caller]
fn both(init: &str, calls: &[(&str, &str)]) {
    let project = built(init);
    let code = calls.iter().map(|(call, _)| outcome(call)).collect::<Vec<_>>().join(", ");
    let wanted: Vec<&str> = calls.iter().map(|(_, wanted)| *wanted).collect();
    assert_eq!(project.lua_in_neovim(&format!("return {{ {code} }}")), json!(wanted), "in development");
    project.keep_only_the_bundle();
    assert_eq!(project.lua_in_neovim(&format!("return {{ {code} }}")), json!(wanted), "in a bundle");
}

#[track_caller]
fn build_fails(init: &str, message: &str) {
    unbuilt(init).nvl(&["build"]).fails(message);
}

// ----------------------------------------------------------------------------
// In development
// ----------------------------------------------------------------------------

#[test]
fn checks_a_value_against_the_annotations_in_the_source() {
    let project = built(SETUP);
    let setup = |value: &str| {
        let answer = project.lua(&format!("return select(2, pcall(require('myplug').setup, {value}))"));
        answer.as_str().unwrap().to_string()
    };
    assert_eq!(setup("{ name = 'a', mode = 'v' }"), "a");
    let error = setup("{ name = 1, color = 'red' }");
    let wanted =
        "init.lua:11: myplug.Opts: 2 problems:\n  .color: unexpected key\n  .name: expected string, got 1";
    assert!(error.ends_with(wanted), "{error}");
}

#[test]
fn checks_a_table_that_has_both_boolean_keys() {
    both(
        "local types = require 'myplug.types'\nreturn { check = function(v) return types.check(v, '{ [true]: string, [false]: string }') end }\n",
        &[
            ("require('myplug').check { [true] = 'yes', [false] = 'no' }[true]", "yes"),
            (
                "require('myplug').check { [true] = 'yes', [false] = 0 }",
                "{ [true]: string, [false]: string }: [false]: expected string, got 0",
            ),
        ],
    );
}

/// The names that the runtime inside a types module defines, in order.
fn runtime_names(module: &str) -> Vec<&str> {
    let (_, rest) = module.split_once("local t = (function()\n").unwrap();
    let (runtime, _) = rest.split_once("\nend)()").unwrap();
    runtime
        .lines()
        .filter_map(|line| line.strip_prefix("  "))
        .filter(|line| ["local ", "function ", "M.", "M["].iter().any(|start| line.starts_with(start)))
        .map(|line| line.trim_start_matches("local ").trim_start_matches("function "))
        .map(|line| line.split([' ', '(']).next().unwrap())
        .collect()
}

#[test]
fn holds_only_the_validators_and_the_functions_that_the_project_uses() {
    let types =
        |code: &str| built(&format!("--- @alias myplug.Name string\n{code}")).read(TYPES);
    let small = types("local types = require 'myplug.types'\nreturn types.check(arg, 'myplug.Name')\n");
    let used = [
        "M", "describe", "mismatch", "leaf", "basic", "M.string", "M.entries", "report", "resolve", "verify", "M.check",
    ];
    assert_eq!(runtime_names(&small), used);

    let direct = types("return require('myplug.types').check_json(arg, 'myplug.Name')\n");
    let used = [
        "M", "describe", "mismatch", "leaf", "basic", "M.string", "M.entries", "report", "resolve", "verify", "parse",
        "M.check_json",
    ];
    assert_eq!(runtime_names(&direct), used);

    let whole = types("local types = require 'myplug.types'\nreturn types\n");
    contains(&whole, "function M.check_list(");
    contains(&whole, "function M.refine(");
}

#[test]
fn says_to_run_a_build_for_a_check_that_it_does_not_have_yet() {
    let project = built(SETUP);
    let later = "\
local types = require 'myplug.types'
---@class myplug.Later
---@field at integer
return function(value) return types.check(value, 'myplug.Later') end
";
    project.write("lua/myplug/later.lua", later);
    let call = "require 'myplug.later' { at = 'x' }";
    contains(
        &project.outcome(call),
        "unknown class or alias 'myplug.Later': run `nvl build` after adding a check",
    );
    contains(&project.nvl(&["build"]).ok(), "built lua/myplug/types.lua");
    assert_eq!(project.outcome(call), "myplug.Later: .at: expected integer, got \"x\"");
}

#[test]
fn ignores_the_annotations_of_a_class_that_no_check_names() {
    let project = unbuilt(SETUP);
    project.write("lua/myplug/broken.lua", "---@class myplug.Broken\n---@field a string|\n");
    project.install(&[]);
    assert_eq!(project.outcome("require('myplug').setup { name = 'a' }"), "a");
}

#[test]
fn holds_only_the_classes_that_checks_through_this_module_name() {
    let project = built(SETUP);
    let dep = "\
local types = require 'dep.types'
---@class dep.Thing
---@field a string
return types.check({ a = '' }, 'dep.Thing')
";
    project.write("lua/myplug/vendor/dep/init.lua", dep);
    project.nvl(&["build"]).ok();
    let types = project.read(TYPES);
    contains(&types, "entries['myplug.Opts'] = ");
    assert!(!types.contains("entries['dep.Thing']"), "{types}");
}

#[test]
fn leaves_a_variable_alone_that_only_has_the_name_of_the_one_that_holds_the_types() {
    let other = "function M.other(types, name) return types.check({}, name) end\n\nreturn M\n";
    let project = unbuilt(&SETUP.replace("return M\n", other));
    project.nvl(&["build"]).ok();
    contains(&project.read(TYPES), "entries['myplug.Opts'] = ");
}

#[test]
fn fails_the_build_on_a_check_of_an_unknown_class_naming_the_check() {
    build_fails(
        "local types = require 'myplug.types'\n\nreturn types.check_list({}, 'myplug.Nope')\n",
        "nvl: lua/myplug/types.build.lua failed: lua/myplug/init.lua:3: unknown class or alias 'myplug.Nope'",
    );
    build_fails(
        "local types = require 'myplug.types'\nreturn pcall(types.check, {}, 'myplug.Nope')\n",
        "lua/myplug/init.lua:2: unknown class or alias 'myplug.Nope'",
    );
}

#[test]
fn checks_a_value_against_any_type_that_a_string_writes() {
    let init = format!(
        "{POINT}return {{
  function(v) return types.check(v, 'string[]?') and 'ok' end,
  function(v) return types.check(v, 'integer') and 'ok' end,
  function(v) return types.check(v, \"'n'|'v'\", 'mode') and 'ok' end,
  function(v) return types.check(v, 'myplug.Point[]') and 'ok' end,
  function(v) return types.check(v, '{{ size: integer, [string]: myplug.Point }}') and 'ok' end,
}}\n"
    );
    both(
        &init,
        &[
            ("require 'myplug'[1](nil)", "nil"),
            ("require 'myplug'[1]({ 'a' })", "ok"),
            ("require 'myplug'[1]({ 1 })", "string[]?: [1]: expected string, got 1"),
            ("require 'myplug'[2](1.5)", "integer: expected integer, got 1.5"),
            ("require 'myplug'[3]('v')", "ok"),
            ("require 'myplug'[3]('x')", "mode: expected 'n'|'v', got \"x\""),
            ("require 'myplug'[4]({ { x = 'a' } })", "myplug.Point[]: [1].x: expected number, got \"a\""),
            ("require 'myplug'[5]({ size = 1, a = { x = 1 } })", "ok"),
        ],
    );
}

#[test]
fn fails_the_build_on_a_type_that_no_check_can_test() {
    for (name, problem) in [
        ("string[", "cannot read type 'string['"),
        ("myplug.Nope[]", "the type 'myplug.Nope[]': unknown type 'myplug.Nope'"),
        ("fun(a: string)", "cannot check 'fun(a: string)': only a call shows what a function takes"),
        ("myplug.Box<string>", "generic types are not supported"),
    ] {
        build_fails(
            &format!("local types = require 'myplug.types'\nreturn types.check(1, '{name}')\n"),
            &format!("lua/myplug/init.lua:2: {problem}").replace(": generic types", ": the type 'myplug.Box<string>': cannot check 'myplug.Box<string>': generic types"),
        );
    }
    build_fails(
        "local types = require 'myplug.types'\ntypes.refine('string[]', function() return true end, 'x')\n",
        "lua/myplug/init.lua:2: 'string[]' is not the name of a class or an alias, which `refine` takes",
    );
}

#[test]
fn finds_a_check_through_a_variable_or_a_protected_call() {
    for (line, code) in [
        (3, "local check = types.check\nreturn check({}, 'myplug.Nope')"),
        (2, "return xpcall(types.check, print, {}, 'myplug.Nope')"),
        (3, "local try = pcall\nreturn try(types.check, {}, 'myplug.Nope')"),
    ] {
        build_fails(
            &format!("local types = require 'myplug.types'\n{code}\n"),
            &format!("lua/myplug/init.lua:{line}: unknown class or alias 'myplug.Nope'"),
        );
    }
}

#[test]
fn fails_the_build_on_a_use_of_a_check_that_does_not_say_which_class_it_names() {
    for code in ["return { types.check }", "local check = types.check; print(check)"] {
        build_fails(
            &format!("local types = require 'myplug.types'\n{code}\n"),
            "lua/myplug/init.lua:2: call `check` here with a type, because the build cannot follow it elsewhere",
        );
    }
}

#[test]
fn fails_the_build_on_a_refine_of_an_unknown_class_naming_the_call() {
    build_fails(
        "local types = require 'myplug.types'\n\ntypes.refine('myplug.Nope', function() return true end, 'x')\n",
        "lua/myplug/init.lua:3: unknown class or alias 'myplug.Nope'",
    );
}

#[test]
fn refines_a_class_through_the_built_module_with_no_check_of_its_fields() {
    let project = built(
        "\
local types = require 'myplug.types'
---@class myplug.Handle
---@field _ptr ffi.cdata*
---@class (exact) myplug.Opts
---@field handle myplug.Handle
local Handle = {}
types.refine('myplug.Handle', function(v) return getmetatable(v) == Handle end, 'a handle')
return function(opts) return types.check(opts, 'myplug.Opts') end
",
    );
    contains(&project.outcome("require 'myplug' { handle = {} }"), ".handle: expected a handle, got table");
}

#[test]
fn fails_the_build_on_a_class_it_cannot_check_naming_the_check_and_the_annotation() {
    build_fails(
        "\
local types = require 'myplug.types'
---@class myplug.Bad
---@field inner myplug.Missing
return types.check({}, 'myplug.Bad')
",
        "lua/myplug/init.lua:4: myplug/init.lua:3: field 'inner' of myplug.Bad: unknown type 'myplug.Missing'",
    );
}

#[test]
fn fails_the_build_on_a_class_name_that_is_not_a_literal() {
    build_fails(
        "local types = require 'myplug.types'\nreturn function(name, v) return types.check(v, name) end\n",
        "lua/myplug/init.lua:2: the type of a check must be a string literal",
    );
}

#[test]
fn fails_a_frozen_install_when_an_annotation_changed_after_the_build() {
    let project = built(SETUP);
    git(&project.root, &["init", "-q"]);
    git(&project.root, &["add", "-f", TYPES]);
    project.write("lua/myplug/init.lua", &SETUP.replace("name string", "name integer"));
    project.nvl(&["install", "--frozen"]).fails("would write lua/myplug/types.lua");
}

#[test]
fn names_the_new_module_when_a_build_script_requires_the_old_one() {
    let project = unbuilt(SETUP);
    project.write("lua/myplug/types.build.lua", "return require('myplug.vendor.nvl.types').generate()\n");
    project.nvl(&["build"]).fails("myplug.vendor.nvl.types is now nvl.types");
}

#[test]
fn writes_the_parts_of_the_runtime_that_it_holds_with_their_comments() {
    let runtime = read("src/types/lib.lua");
    let start = runtime.find("--- `T?`: nil").unwrap();
    let length = runtime[start..].find("\nend\n").unwrap();
    contains(&built(SETUP).read(TYPES).replace("\n  ", "\n"), &runtime[start..start + length]);
}

// ----------------------------------------------------------------------------
// In a bundle
// ----------------------------------------------------------------------------

#[test]
fn checks_values_in_a_bundle_as_development_does_without_the_source() {
    both(
        SETUP,
        &[
            ("require('myplug').setup { name = 'a' }", "a"),
            (
                "require('myplug').setup { name = 1, color = 'red' }",
                "myplug.Opts: 2 problems:\n  .color: unexpected key\n  .name: expected string, got 1",
            ),
        ],
    );
    assert_eq!(built(SETUP).keep_only_the_bundle().modules, 2);
}

#[test]
fn names_the_value_as_the_third_argument_says_in_development_and_in_a_bundle() {
    both(
        &SETUP.replace("(opts, 'myplug.Opts')", "(opts, 'myplug.Opts', 'opts')"),
        &[("require('myplug').setup { name = 1 }", "opts: .name: expected string, got 1")],
    );
}

#[test]
fn checks_a_list_in_development_and_in_a_bundle_which_carries_its_class() {
    both(
        &SETUP.replace("types.check(opts, 'myplug.Opts')", "types.check_list(opts, 'myplug.Opts')[1]"),
        &[
            ("require('myplug').setup { { name = 'a' } }", "a"),
            (
                "require('myplug').setup { { name = 'a' }, { name = 1 } }",
                "myplug.Opts[]: [2].name: expected string, got 1",
            ),
        ],
    );
}

const JSON: &str = "\
return {
  one = function(text) return types.check_json(text, 'myplug.Point').x end,
  all = function(text) return #types.check_json_list(text, 'myplug.Point') end,
}
";

#[test]
fn decodes_json_in_development_and_in_a_bundle_which_carries_its_classes() {
    both(
        &format!("{POINT}{JSON}"),
        &[
            ("require('myplug').one '{\"x\": 1}'", "1"),
            ("require('myplug').all '[{\"x\": 1}, {\"x\": 2}]'", "2"),
            ("require('myplug').one '{\"x\": \"a\"}'", "myplug.Point: .x: expected number, got \"a\""),
            (
                "require('myplug').all '[{\"x\": 1}, {\"x\": \"b\"}]'",
                "myplug.Point[]: [2].x: expected number, got \"b\"",
            ),
        ],
    );
}

const NO_DECODER: &str = "needs a library that decodes JSON: add \"neovim\" to `libs` in nvelope.json, or decode \
     the text and call `check`";

#[test]
fn fails_a_build_whose_libraries_decode_no_json_at_each_check_that_needs_one() {
    let project = unbuilt(&format!("{POINT}{JSON}"));
    project.write("nvelope.json", r#"{ "name": "myplug" }"#);
    let output = project.nvl(&["build"]);
    output.fails(&format!("lua/myplug/init.lua:5: `check_json` {NO_DECODER}"));
    output.fails(&format!("lua/myplug/init.lua:6: `check_json_list` {NO_DECODER}"));
}

#[test]
fn has_no_function_for_json_when_no_library_decodes_it() {
    let project = unbuilt("local types = require 'myplug.types'\nreturn types\n");
    project.write("nvelope.json", r#"{ "name": "myplug" }"#);
    project.nvl(&["build"]).ok();
    let whole = project.read(TYPES);
    contains(&whole, "function M.check_list(");
    assert!(!whole.contains("json"));
}

/// The project that runs a dependency says where, because an older dependency names no library.
#[test]
fn decodes_json_in_a_dependency_with_the_libraries_of_the_project_that_vendors_it() {
    let dep = Remote::new();
    let init = "\
local types = require 'dep.types'
--- @class dep.Point
--- @field x number
return function(text) return types.check_json(text, 'dep.Point').x end
";
    let files = [
        ("nvelope.json", r#"{ "name": "dep" }"#),
        ("lua/dep/types.build.lua", "return require('nvl.types').generate()\n"),
        ("lua/dep/init.lua", init),
    ];
    dep.commit(&files, Some("v1.0.0"));
    let project = Project::neovim(&[]);
    project.install(&[&dep.at("v1.0.0"), "dep"]);
    assert_eq!(project.lua_in_neovim("return require 'myplug.vendor.dep' '{\"x\": 2}'"), json!(2));

    let plain = Project::new(&[("nvelope.json", r#"{ "name": "myplug" }"#)]);
    let output = plain.nvl(&["install", &dep.at("v1.0.0"), "--as", "dep"]);
    output.fails(&format!("lua/dep/init.lua:4: `check_json` {NO_DECODER}"));
}

#[test]
fn bundles_another_project_with_the_libraries_of_that_project() {
    let project = built(&format!("{POINT}{JSON}"));
    let elsewhere = Project::new(&[]);
    let (root, out) = (project.path("lua"), project.beside("myplug.lua"));
    elsewhere.nvl(&["bundle", "myplug", "--root", &root, "--out", &out]).ok();
}

#[test]
fn checks_a_call_through_pcall_which_reports_no_location() {
    let check = "return function(value) return pcall(types.check, value, 'myplug.Point', 'point') end\n";
    let project = built(&format!("{POINT}{check}"));
    project.keep_only_the_bundle();
    assert_eq!(project.lua("return (require 'myplug' { x = 1 })"), json!(true));
    assert_eq!(
        project.lua("return { require 'myplug' { x = 'a' } }"),
        json!([false, "point: .x: expected number, got \"a\""])
    );
}

#[test]
fn carries_a_registry_of_the_checked_classes_and_of_no_other_class() {
    let source = "\
---@field mode myplug.Mode
---@alias myplug.Mode 'n'|'v'
---@class myplug.Unused
---@field a string
return types.check({ x = 1, mode = 'n' }, 'myplug.Point')
";
    let project = built(&format!("{POINT}{source}"));
    let bundle = project.keep_only_the_bundle().text();
    contains(&bundle, "local entries = t.entries");
    contains(&bundle, "entries['myplug.Point'] = t.record('myplug.Point', { mode = t.ref 'myplug.Mode'");
    contains(&bundle, "entries['myplug.Mode'] = t.union(t.literal 'n', t.literal 'v')");
    assert!(!bundle.contains("entries['myplug.Unused']"));
}

#[test]
fn carries_the_parents_of_a_checked_class() {
    let source = "\
local types = require 'myplug.types'
---@class myplug.Item : myplug.Base
---@field name string
return function(value) return types.check(value, 'myplug.Item').id end
";
    let project = unbuilt(source);
    project.write("lua/myplug/base.lua", "---@class myplug.Base\n---@field id integer\nreturn {}\n");
    project.install(&[]);
    project.keep_only_the_bundle();
    assert_eq!(project.outcome("require 'myplug' { id = 1, name = 'a' }"), "1");
    assert_eq!(
        project.outcome("require 'myplug' { id = 'x', name = 'a' }"),
        "myplug.Item: .id: expected integer, got \"x\""
    );
}

// ----------------------------------------------------------------------------
// Elsewhere
// ----------------------------------------------------------------------------

#[test]
fn checks_values_in_a_dependency_that_install_vendored() {
    let source = "\
local types = require 'dep.types'
---@class dep.Point
---@field x number
return { point = function(p) return types.check(p, 'dep.Point').x end }
";
    let dep = Remote::new();
    dep.commit(
        &[
            ("lua/dep/init.lua", source),
            ("lua/dep/types.build.lua", "return require('nvl.types').generate()\n"),
        ],
        Some("v1.0.0"),
    );
    let project =
        Project::new(&[("nvelope.json", r#"{ "name": "myplug" }"#), ("lua/myplug/init.lua", "return {}\n")]);
    project.install(&[&dep.at("v1.0.0"), "dep"]);
    assert_eq!(project.outcome("require('myplug.vendor.dep').point { x = 1 }"), "1");
    assert_eq!(
        project.outcome("require('myplug.vendor.dep').point { x = 'a' }"),
        "dep.Point: .x: expected number, got \"a\""
    );
}

#[test]
fn refuses_to_bundle_a_module_that_requires_a_module_of_nvl() {
    for module in ["nvl.types", "nvl.test"] {
        let project = Project::new(&[
            ("nvelope.json", r#"{ "name": "myplug" }"#),
            ("lua/myplug/init.lua", &format!("return require '{module}'\n")),
        ]);
        project
            .nvl(&["bundle", "--out", &project.beside("myplug.lua")])
            .fails(&format!("lua/myplug/init.lua: {module} exists only while nvl runs the code"));
    }
}

#[test]
fn gives_a_type_checker_the_checked_class_as_the_type_of_the_result() {
    let project = built(SETUP);
    let source = "\
local types = require 'myplug.types'
---@param raw unknown
return function(raw)
  local opts = types.check(raw, 'myplug.Opts')
  local checked = opts.missing
end
";
    project.write("lua/myplug/use.lua", source);
    let report = project.nvl(&["check"]).stdout;
    contains(&report, "undefined-field: `myplug.Opts` has no field `missing`");
    assert!(!report.contains("nvl.types"), "{report}");
}

#[test]
fn checks_a_build_script_against_the_type_of_generate() {
    let project = built(SETUP);
    project.write("lua/myplug/other.build.lua", "return require('nvl.types').generat()\n");
    contains(&project.nvl(&["check"]).stdout, "has no field `generat`");
}

#[test]
fn a_check_also_says_what_its_argument_is() {
    let project = built(&format!(
        "{POINT}
---@param point unknown
---@param names unknown
---@return number, string
return function(point, names)
  types.check(point, 'myplug.Point')
  types.check(names, 'string[]')
  for _, name in ipairs(names) do print(name:upper()) end
  if #names == 0 then return point.x, '' end
  return point.x, names
end
"
    ));
    let output = project.nvl(&["check"]);
    contains(&output.stdout, "init.lua:13:19: error: return-type-mismatch: expected `string` but found `string[]`");
    contains(&output.stderr, "1 error, 0 warnings");
    let error = project.lua("return select(2, pcall(require 'myplug', { x = 1 }, 5))");
    let error = error.as_str().unwrap();
    assert!(error.ends_with("init.lua:10: string[]: expected string[], got 5"), "{error}");
}
