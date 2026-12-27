//! Modules of constants.
use super::*;

const CONSTANTS: (&str, &str) =
    ("const.lua", "-- constants\nreturn { debug = false, name = \"x\", n = 2, list = { 1 } }\n");

#[test]
fn folds_the_fields_of_a_module_that_returns_a_literal_table_into_the_reads() {
    let source = "\
local const = require 'const'
if const.debug then error \"dead\" end
return { const.name, const.n, #const.list }
";
    let entry = run_entry(source, &[], &[CONSTANTS]);
    assert_eq!(*entry.value(), json!(["x", 2, 1]));
    contains(&entry.module, "do end");
    contains(&entry.module, "return { \"x\", 2, #const.list }");
}

#[test]
fn rejects_a_read_of_a_field_the_module_lacks_and_an_assignment_to_one() {
    for (line, message) in [
        ("return const.nmae", "entry.lua:2: const has no field nmae"),
        ("const.n = 3", "entry.lua:2: cannot assign to const, a module of constants"),
    ] {
        let source = format!("local const = require 'const'\n{line}\n");
        Project::new(&[CONSTANTS, ("entry.lua", &source)]).bundle_fails(&[], message);
    }
}

#[test]
fn leaves_a_variable_alone_that_only_has_the_name_of_the_one_that_holds_the_constants() {
    let source = "\
local const = require 'const'
local function size(const) return const.n end
local changed = require 'const'
changed = { n = 7 }
return { size { n = 99 }, changed.n, const.n }
";
    assert_eq!(*run_entry(source, &[], &[CONSTANTS]).value(), json!([99, 7, 2]));
}

#[test]
fn folds_a_read_of_the_module_where_it_is_loaded() {
    let entry = run_entry("return (require 'const').n\n", &[], &[CONSTANTS]);
    assert_eq!(*entry.value(), json!(2));
    contains(&entry.module, "return 2");
}

#[test]
fn leaves_a_module_alone_unless_its_whole_body_returns_a_literal_table() {
    for module in [
        "local M = { n = 2 }\nreturn M\n",
        "return { n = 2, f = function() end }\n",
        "return { n = 2, [tostring(1)] = 1 }\n",
    ] {
        let entry = run_entry("local m = require 'm'\nreturn m.n\n", &[], &[("m.lua", module)]);
        assert_eq!(*entry.value(), json!(2), "{module}");
        contains(&entry.module, "return m.n");
    }
}
