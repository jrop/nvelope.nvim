use super::*;

const DEP: (&str, &str) = ("dep.lua", "return 'bundled'\n");

/// What `source` returns once bundled, when only the bundle has `dep`.
#[track_caller]
fn bundled(source: &str) -> Json {
    run_entry(source, &[], &[DEP]).result.unwrap()
}

#[test]
fn resolves_a_protected_require_to_a_bundled_module() {
    assert_eq!(
        bundled("local ok, dep = pcall(require, 'dep')\nreturn { ok = ok, dep = dep }\n"),
        json!({ "ok": true, "dep": "bundled" })
    );
}

#[test]
fn resolves_a_protected_require_with_a_handler_to_a_bundled_module() {
    let source = "\
local ok, dep = xpcall(require, function(err) return err end, 'dep')
return { ok = ok, dep = dep }
";
    assert_eq!(bundled(source), json!({ "ok": true, "dep": "bundled" }));
}

#[test]
fn leaves_a_string_alone_whatever_it_says() {
    assert_eq!(bundled("return require 'dep' .. ' __nvl_link_1_()'\n"), json!("bundled __nvl_link_1_()"));
}

#[test]
fn leaves_a_shadowed_require_dynamic() {
    let source = "local function require(name) return 'local-' .. name end\nreturn require 'dep'\n";
    assert_eq!(bundled(source), json!("local-dep"));
}

#[test]
fn links_a_require_beside_fields_and_methods_that_share_its_name() {
    let source = "\
local t = { require = 1, pcall = 2 }
function t.xpcall() end
function t:require() end
return require 'dep'
";
    assert_eq!(bundled(source), json!("bundled"));
}

#[test]
fn links_the_calls_outside_the_scope_of_a_local_named_require() {
    let source = "\
local function own(require) return require 'dep' end
return { own(function(name) return 'own-' .. name end), require 'dep' }
";
    assert_eq!(bundled(source), json!(["own-dep", "bundled"]));
}

#[test]
fn links_a_require_under_another_name() {
    for source in [
        "local load = require\nreturn load 'dep'\n",
        "local require = require\nreturn require 'dep'\n",
        "local a, b = 1, require\nlocal c = b\nreturn c 'dep'\n",
        "return _G.require 'dep'\n",
        "return _G['require'] 'dep'\n",
        "return (require) 'dep'\n",
        "local load, try = require, pcall\nreturn select(2, try(load, 'dep'))\n",
    ] {
        assert_eq!(bundled(source), json!("bundled"), "{source}");
    }
}

#[test]
fn leaves_a_name_dynamic_when_it_can_hold_another_function() {
    for source in [
        "local load = require\nload = function(name) return 'own-' .. name end\nreturn load 'dep'\n",
        "local old = require\nrequire = function(name) return 'own-' .. name end\n\
         local value = require 'dep'\nrequire = old\nreturn value\n",
        "local old = require\n_G.require = function(name) return 'own-' .. name end\n\
         local value = require 'dep'\n_G.require = old\nreturn value\n",
    ] {
        assert_eq!(bundled(source), json!("own-dep"), "{source}");
    }
}

#[test]
fn embeds_a_file_through_a_renamed_require() {
    let source = "local load = require\nlocal embed = load 'demo.vendor.nvl.embed'\nreturn embed.text 'note.txt'\n";
    let project = Project::new(&[("lua/demo/init.lua", source), ("note.txt", "hello")]);
    assert_eq!(project.bundle_root("lua", Some("demo"), &[]).value(), json!("hello"));
}

#[test]
fn links_a_multi_line_require_and_keeps_the_lines_after_it_in_place() {
    let entry = run_entry("local dep = require(\n  'dep'\n)\nerror(dep)\n", &[], &[DEP]);
    contains(&entry.result.unwrap_err(), "bundled");
    assert_eq!(entry.line, Some(4));
}

#[test]
fn resolves_escaped_and_long_string_literals() {
    let source = "\
local escaped, long = require 'pkg\\46util', require [[pkg.util]]
return { escaped.name, long == escaped }
";
    let entry = run_entry(source, &[], &[("pkg/util.lua", "return { name = 'util' }\n")]);
    assert_eq!(*entry.value(), json!(["util", true]));
}

#[test]
fn passes_the_module_id_as_a_vararg() {
    let entry = run_entry("return require 'dep'\n", &[], &[("dep.lua", "return ...\n")]);
    assert_eq!(*entry.value(), json!("dep"));
}

#[test]
fn returns_true_for_a_module_with_no_return_value_as_require_does() {
    let entry = run_entry("return require 'side'\n", &[], &[("side.lua", "local value = 1\n")]);
    assert_eq!(*entry.value(), json!(true));
}
