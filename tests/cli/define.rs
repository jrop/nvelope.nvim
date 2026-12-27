use super::*;

const ENTRY: &[(&str, &str)] = &[("entry.lua", "return 1\n")];

#[test]
fn replaces_a_global_name_and_a_dotted_path() {
    let defines = [("__DEV__", "false"), ("vim.g.env", "\"production\"")];
    let entry = run_entry("return { dev = __DEV__, env = vim.g.env }\n", &defines, &[]);
    assert_eq!(*entry.value(), json!({ "dev": false, "env": "production" }));
}

#[test]
fn leaves_strings_comments_table_keys_and_field_names_alone() {
    let source =
        "-- __DEV__ in a comment\nlocal t = { __DEV__ = 1 }\nlocal s = \"__DEV__\"\nreturn { t.__DEV__, s }\n";
    let module = run_entry(source, &[("__DEV__", "false")], &[]).module;
    for part in ["-- __DEV__ in a comment", "{ __DEV__ = 1 }", "\"__DEV__\"", "t.__DEV__"] {
        contains(&module, part);
    }
}

#[test]
fn leaves_a_name_that_the_module_declares_itself() {
    for source in [
        "local __DEV__ = \"local\"\nreturn __DEV__\n",
        "local function __DEV__() return \"local\" end\nreturn __DEV__()\n",
        "local function f(__DEV__) return __DEV__ end\nreturn f(\"local\")\n",
        "for _, __DEV__ in ipairs { \"local\" } do return __DEV__ end\n",
    ] {
        assert_eq!(*run_entry(source, &[("__DEV__", "false")], &[]).value(), json!("local"), "{source}");
    }
}

#[test]
fn replaces_a_global_beside_a_variable_of_the_same_name() {
    let source = "local function f(__DEV__) return __DEV__ end\nreturn { f(\"local\"), __DEV__ }\n";
    assert_eq!(*run_entry(source, &[("__DEV__", "false")], &[]).value(), json!(["local", false]));
}

#[test]
fn parenthesizes_a_value_that_is_indexed_or_called() {
    let defines = [
        ("vim.g.env", "\"production\""),
        ("vim.g.cfg", "{ level = 2 }"),
        ("vim.g.make", "function() return 3 end"),
    ];
    let entry = run_entry("return { vim.g.env:upper(), vim.g.cfg.level, vim.g.make() }\n", &defines, &[]);
    assert_eq!(*entry.value(), json!(["PRODUCTION", 2, 3]));
    contains(&entry.module, "(\"production\"):upper()");
}

#[test]
fn replaces_the_longest_key_that_matches() {
    let defines = [("vim.g", "{ other = \"from vim.g\" }"), ("vim.g.env", "\"production\"")];
    let entry = run_entry("return { vim.g.env, vim.g.other }\n", &defines, &[]);
    assert_eq!(*entry.value(), json!(["production", "from vim.g"]));
}

#[test]
fn replaces_a_key_that_spans_lines_and_keeps_the_lines_after_it_in_place() {
    let entry = run_entry("local env = vim.g\n  .env\nerror(env)\n", &[("vim.g.env", "\"prod\"")], &[]);
    contains(&entry.result.unwrap_err(), "prod");
    assert_eq!(entry.line, Some(3));
}

/// Without the `;`, `("x")` continues `tostring` on the line before as a call.
#[test]
fn ends_the_previous_statement_before_a_value_that_starts_a_statement() {
    let source = "\
local seen
local s = tostring
-- a comment between
vim.g.log:gsub(\".\", function(c) seen = c end)
return { s ~= nil, seen }
";
    assert_eq!(*run_entry(source, &[("vim.g.log", "\"x\"")], &[]).value(), json!([true, "x"]));
}

#[test]
fn adds_no_semicolon_before_the_first_statement_of_a_block() {
    let source = "local seen\ndo vim.g.log:gsub(\".\", function(c) seen = c end) end\nreturn seen\n";
    let entry = run_entry(source, &[("vim.g.log", "\"x\"")], &[]);
    assert_eq!(*entry.value(), json!("x"));
    contains(&entry.module, "do (\"x\"):gsub");
}

#[test]
fn links_a_require_that_a_define_value_contains() {
    let dep = [("dep.lua", "return \"bundled\"\n")];
    let entry = run_entry("return DEP\n", &[("DEP", "require(\"dep\")")], &dep);
    assert_eq!(*entry.value(), json!("bundled"));
}

#[test]
fn ignores_a_key_that_matches_nothing() {
    assert_eq!(*run_entry("return 1\n", &[("__UNUSED__", "true")], &[]).value(), json!(1));
}

#[test]
fn rejects_an_assignment_to_a_defined_key_or_a_field_through_it() {
    for source in ["vim.g.env = \"x\"\n", "vim.g.env.y = 1\n", "function vim.g.env() end\n"] {
        Project::new(&[("entry.lua", source)])
            .bundle_fails(&["--define", "vim.g.env=1"], "assigns to vim.g.env, which --define replaces");
    }
}

#[test]
fn rejects_a_malformed_define() {
    let project = Project::new(ENTRY);
    for (define, message) in [
        ("nokey", "--define needs <key>=<value>, got \"nokey\""),
        ("vim.g[1]=1", "Expected a global name or a dotted path"),
        ("require=1", "require, pcall, and xpcall cannot be defined"),
        ("x=1, 2", "Expected one Lua expression on one line"),
        ("x=y) (z", "Expected one Lua expression on one line"),
    ] {
        project.bundle_fails(&["--define", define], message);
    }
    project.bundle_fails(&["--define", "x=1", "--define", "x=2"], "--define x is given twice");
}
