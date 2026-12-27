//! What a generated check says about a value, for each part of the annotations.
use super::*;

/// The module that checks every class and alias of some annotations.
struct Checks {
    project: Project,
    /// What runs the code of a test.
    lua: fn(&Project, &str) -> Json,
}

/// The class or the alias that a line of annotations declares.
fn declared(line: &str) -> Option<&str> {
    let tag = line.strip_prefix("---")?.trim_start();
    let rest = tag.strip_prefix("@class ").or_else(|| tag.strip_prefix("@alias "))?;
    let rest = rest.strip_prefix("(exact) ").unwrap_or(rest);
    let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.';
    Some(&rest[..rest.find(|c| !is_name(c)).unwrap_or(rest.len())])
}

/// A project whose build writes checks for all that `files` declare, and which refines the
/// names in `refined`.
fn project_of(files: &[(&str, &str)], refined: &[&str]) -> Project {
    let names = files.iter().flat_map(|(_, text)| text.lines()).filter_map(declared);
    let checks = names.map(|name| format!("types.check(nil, '{name}')\n"));
    let refines = refined.iter().map(|name| format!("types.refine('{name}', print, '')\n"));
    let uses: String = checks.chain(refines).collect();
    let project = Project::new(files);
    project.write("nvelope.json", r#"{ "name": "my", "libs": ["neovim"] }"#);
    project.write("lua/my/checks.build.lua", "return require('my.vendor.nvl.types').generate()\n");
    project.write("lua/my/uses.lua", &format!("local types = require 'my.checks'\n{uses}return types\n"));
    project
}

impl Checks {
    fn of(annotations: &str) -> Checks {
        Checks::refined(annotations, &[])
    }

    fn refined(annotations: &str, names: &[&str]) -> Checks {
        let project = project_of(&[("lua/my/types.lua", annotations)], names);
        project.nvl(&["build"]).ok();
        Checks { project, lua: Project::lua }
    }

    /// The same checks in Neovim, which decodes JSON.
    fn in_neovim(self) -> Checks {
        Checks { lua: Project::lua_in_neovim, ..self }
    }

    /// Runs `code`, whose first line is line 1, with the module as `t` and the error of a call
    /// as `failure`.
    #[track_caller]
    fn run(&self, code: &str) -> Json {
        let failure = "local function failure(f) local ok, e = pcall(f) assert(not ok, 'no error') return e end";
        (self.lua)(&self.project, &format!("local t = require 'my.checks' {failure} {code}"))
    }

    /// The check takes `value`, and returns the same value.
    #[track_caller]
    fn takes(&self, value: &str, name: &str) {
        let code = format!("local value = {value} return rawequal(t.check(value, '{name}'), value)");
        assert_eq!(self.run(&code), json!(true), "{value}");
    }

    /// The error of `call`.
    #[track_caller]
    fn error(&self, call: &str) -> String {
        let error = self.run(&format!("return failure(function() {call} end)"));
        error.as_str().unwrap().to_string()
    }

    /// The check of `value` fails, and says each of `parts`.
    #[track_caller]
    fn rejects(&self, value: &str, name: &str, parts: &[&str]) {
        let error = self.error(&format!("t.check({value}, '{name}')"));
        for part in parts {
            contains(&error, part);
        }
    }

    /// The error of `call`, which is on line 3, ends with `message` and names its line.
    #[track_caller]
    fn names_the_line(&self, call: &str, message: &str) {
        let error = self.run(&format!("return failure(function()\n\n{call}\nend)"));
        let error = error.as_str().unwrap();
        assert!(error.ends_with(&format!("run.lua:3: {message}")), "{error}");
    }
}

fn opts() -> Checks {
    Checks::of("---@class my.Opts\n---@field name string\n---@field level? integer\n")
}

#[test]
fn returns_the_value_it_was_given_when_it_matches_its_class() {
    opts().takes("setmetatable({ name = 'a' }, { __index = { greet = function() end } })", "my.Opts");
}

#[test]
fn reports_one_mismatch_on_one_line_naming_the_class_and_the_callers_line() {
    opts().names_the_line("t.check({ name = 1 }, 'my.Opts')", "my.Opts: .name: expected string, got 1");
}

#[test]
fn lists_every_mismatch_each_with_its_path() {
    opts().rejects(
        "{ name = true, level = 1.5 }",
        "my.Opts",
        &["my.Opts: 2 problems:\n  .level: expected integer, got 1.5\n  .name: expected string, got true"],
    );
}

#[test]
fn names_the_value_with_the_optional_third_argument_in_place_of_its_class() {
    let opts = opts();
    for (call, message) in [
        ("t.check({ name = 1 }, 'my.Opts', 'opts')", "opts: .name: expected string, got 1"),
        ("t.check('x', 'my.Opts', 'nvelope.json')", "nvelope.json: expected my.Opts, got \"x\""),
        ("t.check({ name = true, level = 1.5 }, 'my.Opts', 'opts')", "opts: 2 problems:\n  .level:"),
    ] {
        contains(&opts.error(call), message);
    }
}

#[test]
fn checks_each_item_of_a_list_against_the_class_naming_the_list_after_it() {
    let opts = opts();
    let same = "local list = { { name = 'a' }, { name = 'b' } } return rawequal(t.check_list(list, 'my.Opts'), list)";
    assert_eq!(opts.run(same), json!(true));
    assert_eq!(opts.run("return #t.check_list({}, 'my.Opts')"), json!(0));
    opts.names_the_line(
        "t.check_list({ { name = 'a' }, { name = 1 } }, 'my.Opts')",
        "my.Opts[]: [2].name: expected string, got 1",
    );
    contains(
        &opts.error("t.check_list({ { name = 1 } }, 'my.Opts', 'opts')"),
        "opts: [1].name: expected string, got 1",
    );
    contains(&opts.error("t.check_list('x', 'my.Opts')"), "my.Opts[]: expected my.Opts[], got \"x\"");
}

#[test]
fn reports_a_hole_in_a_list_up_to_its_largest_index() {
    contains(
        &opts().error("t.check_list({ [1] = { name = 'a' }, [3] = { name = 'c' } }, 'my.Opts')"),
        "my.Opts[]: [2]: expected my.Opts, got nil",
    );
    Checks::of("---@class my.Names\n---@field names string[]\n").rejects(
        "{ names = { [1] = 'a', [3] = 'c' } }",
        "my.Names",
        &[".names[2]: expected string, got nil"],
    );
}

#[test]
fn decodes_json_text_reading_null_as_nil_and_checks_the_value() {
    let opts = opts().in_neovim();
    let decoded = opts.run("return t.check_json('{\"name\": \"a\", \"level\": null}', 'my.Opts')");
    assert_eq!(decoded, json!({ "name": "a" }));
    opts.names_the_line(
        "t.check_json('{\"name\": 1}', 'my.Opts', 'opts.json')",
        "opts.json: .name: expected string, got 1",
    );
}

#[test]
fn reports_text_that_is_not_json_or_no_text_like_a_mismatch() {
    let opts = opts().in_neovim();
    opts.names_the_line(
        "t.check_json('{x', 'my.Opts')",
        "my.Opts: invalid JSON: Expected object key string but found invalid token at character 2",
    );
    contains(
        &opts.error("t.check_json(nil, 'my.Opts', 'gh output')"),
        "gh output: expected JSON text, got nil",
    );
}

#[test]
fn decodes_a_json_list_and_checks_each_item_reporting_a_null_item() {
    let opts = opts().in_neovim();
    let decoded = opts.run("return t.check_json_list('[{\"name\": \"a\"}]', 'my.Opts')");
    assert_eq!(decoded, json!([{ "name": "a" }]));
    contains(
        &opts.error("t.check_json_list('[{\"name\": \"a\"}, null, {\"name\": \"c\"}]', 'my.Opts')"),
        "my.Opts[]: [2]: expected my.Opts, got nil",
    );
    contains(&opts.error("t.check_json_list('[', 'my.Opts')"), "my.Opts[]: invalid JSON: ");
}

const UNKNOWN: &str = "unknown class or alias 'my.Nope': run `nvl build` after adding a check";

#[test]
fn names_an_unknown_class_at_a_list_check() {
    opts().names_the_line("t.check_list({}, 'my.Nope')", UNKNOWN);
}

#[test]
fn names_an_unknown_class_at_the_call() {
    opts().names_the_line("t.check({}, 'my.Nope')", UNKNOWN);
}

#[test]
fn reports_a_value_that_is_not_a_table_at_all() {
    opts().rejects("'x'", "my.Opts", &["my.Opts: expected my.Opts, got \"x\""]);
}

#[test]
fn checks_the_primitive_types() {
    let checks = Checks::of(
        "\
---@class my.All
---@field s string
---@field n number
---@field i integer
---@field b boolean
---@field f function
---@field fn fun(x: integer): string
---@field t table
---@field a any
---@field u unknown
---@field z nil
",
    );
    let good = "s = '', n = 1.5, i = 2, b = false, f = print, fn = print, t = {}, a = 1, u = 'x'";
    checks.takes(&format!("{{ {good} }}"), "my.All");
    for (bad, message) in [
        ("s = 1", ".s: expected string, got 1"),
        ("n = '1'", ".n: expected number, got \"1\""),
        ("i = 1.5", ".i: expected integer, got 1.5"),
        ("b = 0", ".b: expected boolean, got 0"),
        ("f = {}", ".f: expected function, got table"),
        ("fn = 'f'", ".fn: expected function, got \"f\""),
        ("t = 1", ".t: expected table, got 1"),
        ("z = 1", ".z: expected nil, got 1"),
    ] {
        let value = format!("(function() local all = {{ {good} }} all.{bad} return all end)()");
        checks.rejects(&value, "my.All", &[message]);
    }
}

#[test]
fn accepts_nil_for_an_optional_field_an_optional_type_or_a_union_with_nil() {
    let checks = Checks::of(
        "---@class my.Maybe\n---@field a? string\n---@field b string?\n---@field c string|nil\n---@field d string\n",
    );
    checks.takes("{ d = '' }", "my.Maybe");
    checks.rejects("{}", "my.Maybe", &["my.Maybe: .d: expected string, got nil"]);
}

#[test]
fn checks_literal_types_and_unions_of_them_in_the_words_of_the_annotation() {
    let checks = Checks::of(
        "---@class my.Lit\n---@field mode 'n'|'v' | \"x\"\n---@field on true\n---@field level 1|2\n",
    );
    checks.takes("{ mode = 'x', on = true, level = 2 }", "my.Lit");
    checks.rejects(
        "{ mode = 'i', on = false, level = 3 }",
        "my.Lit",
        &[
            ".mode: expected 'n'|'v'|'x', got \"i\"",
            ".on: expected true, got false",
            ".level: expected 1|2, got 3",
        ],
    );
}

#[test]
fn names_the_whole_union_when_no_alternative_has_the_type_of_the_value() {
    Checks::of("---@class my.Width\n---@field width 'auto'|integer\n").rejects(
        "{ width = 'wide' }",
        "my.Width",
        &[".width: expected 'auto'|integer, got \"wide\""],
    );
}

#[test]
fn checks_a_function_type_without_reading_the_types_it_names() {
    let checks = Checks::of("---@class my.Hook\n---@field run fun(x: T): other.Thing<T> called\n");
    checks.takes("{ run = print }", "my.Hook");
    checks.rejects("{ run = 1 }", "my.Hook", &[".run: expected function, got 1"]);
}

#[test]
fn checks_arrays_maps_tuples_and_table_shapes() {
    let checks = Checks::of(
        "\
---@class my.Shapes
---@field list string[]
---@field grid integer[][]
---@field map table<string, integer>
---@field pair [string, integer]
---@field point { x: number, y?: number }
",
    );
    checks.takes(
        "{ list = { 'a' }, grid = { { 1 }, {} }, map = { a = 1 }, pair = { 'a', 1 }, point = { x = 1 } }",
        "my.Shapes",
    );
    checks.rejects(
        "{ list = { 1 }, grid = { { 'x' } }, map = { a = 'b', [2] = 1 }, pair = { 1, 1, 3 }, point = { y = 1 } }",
        "my.Shapes",
        &[
            ".list[1]: expected string, got 1",
            ".grid[1][1]: expected integer, got \"x\"",
            ".map.a: expected integer, got \"b\"",
            ".map[2]: key expected string, got 2",
            ".pair[1]: expected string, got 1",
            ".pair[3]: unexpected key",
            ".point.x: expected number, got nil",
        ],
    );
}

#[test]
fn checks_a_readonly_type_like_the_type_inside_it() {
    let checks = Checks::of("--- @class C\n--- @field list Readonly<string[]>\n");
    checks.takes("{ list = { 'a' } }", "C");
    checks.rejects("{ list = { 1 } }", "C", &[".list[1]: expected string, got 1"]);
}

#[test]
fn checks_fields_whose_types_are_other_classes_including_the_class_itself() {
    let checks = Checks::of(
        "---@class my.Node\n---@field value integer\n---@field next? my.Node\n\n---@class my.List\n---@field head my.Node\n",
    );
    checks.takes("{ head = { value = 1, next = { value = 2 } } }", "my.List");
    checks.rejects(
        "{ head = { value = 1, next = { value = 'x' } } }",
        "my.List",
        &[".head.next.value: expected integer, got \"x\""],
    );
}

#[test]
fn reports_the_problems_of_the_one_alternative_that_takes_the_value() {
    let checks = Checks::of(
        "---@class my.Circle\n---@field radius number\n\n---@class my.Shape\n---@field shape my.Circle|string\n",
    );
    checks.takes("{ shape = 'square' }", "my.Shape");
    checks.rejects(
        "{ shape = { radius = 'x' } }",
        "my.Shape",
        &[".shape.radius: expected number, got \"x\""],
    );
    checks.rejects("{ shape = 1 }", "my.Shape", &[".shape: expected my.Circle|string, got 1"]);
}

#[test]
fn rejects_unknown_keys_only_in_an_exact_class() {
    let checks = Checks::of(
        "---@class (exact) my.Exact\n---@field name string\n\n---@class my.Open\n---@field name string\n",
    );
    checks.takes("{ name = '', extra = 1 }", "my.Open");
    checks.rejects("{ name = '', extra = 1 }", "my.Exact", &["my.Exact: .extra: unexpected key"]);
}

#[test]
fn checks_the_fields_a_class_inherits_and_an_exact_child_accepts_its_parents_fields() {
    let checks = Checks::of(
        "\
---@class my.Base
---@field id integer

---@class my.Named
---@field name string

---@class (exact) my.Item : my.Base, my.Named
---@field price number
",
    );
    checks.takes("{ id = 1, name = 'a', price = 2 }", "my.Item");
    checks.rejects(
        "{ id = 'x', price = 2, other = 1 }",
        "my.Item",
        &[
            ".id: expected integer, got \"x\"",
            ".name: expected string, got nil",
            ".other: unexpected key",
        ],
    );
}

#[test]
fn checks_one_line_aliases_and_aliases_written_as_a_list_of_alternatives() {
    let checks = Checks::of(
        "\
---@alias my.Mode 'n'|'v'

---@alias my.Level
---| 'low' # the quiet one
---|>'high'
---| integer

---@class my.Uses
---@field mode my.Mode
---@field level my.Level
",
    );
    checks.takes("{ mode = 'v', level = 'high' }", "my.Uses");
    checks.takes("{ mode = 'n', level = 3 }", "my.Uses");
    checks.takes("'low'", "my.Level");
    checks.rejects(
        "{ mode = 'x', level = 'mid' }",
        "my.Uses",
        &[".mode: expected 'n'|'v', got \"x\"", ".level: expected 'low'|'high'|integer, got \"mid\""],
    );
    checks.rejects("'x'", "my.Mode", &["my.Mode: expected 'n'|'v', got \"x\""]);
}

#[test]
fn picks_the_alternative_of_a_union_of_tables_whose_literal_fields_the_value_has() {
    let checks = Checks::of(
        "\
---@class (exact) my.Circle
---@field kind 'circle'
---@field r number

---@class (exact) my.Square
---@field kind 'square'
---@field side number

---@alias my.Shape my.Circle|my.Square

---@class my.Drawing
---@field shapes my.Shape[]
",
    );
    checks.takes("{ kind = 'square', side = 2 }", "my.Shape");
    checks.rejects(
        "{ kind = 'square', r = 2 }",
        "my.Shape",
        &["my.Shape: 2 problems:\n  .r: unexpected key\n  .side: expected number, got nil"],
    );
    checks.rejects(
        "{ shapes = { { kind = 'circle', r = 'big' } } }",
        "my.Drawing",
        &[".shapes[1].r: expected number, got \"big\""],
    );
    checks.rejects(
        "{ kind = 'hexagon' }",
        "my.Shape",
        &["my.Shape: expected my.Circle|my.Square, got table"],
    );
}

#[test]
fn checks_the_keys_and_values_of_an_index_field() {
    let checks = Checks::of("---@class my.Counts\n---@field total integer\n---@field [string] integer\n");
    checks.takes("{ total = 2, a = 1, b = 1 }", "my.Counts");
    checks.rejects(
        "{ total = 2, a = 'x', [1] = 1 }",
        "my.Counts",
        &[".a: expected integer, got \"x\"", "[1]: key expected string, got 1"],
    );
}

#[test]
fn checks_the_fields_of_a_parent_when_the_class_has_an_index_field() {
    Checks::of(
        "---@class my.Base\n---@field id integer\n\n---@class my.Counts : my.Base\n---@field [string] integer\n",
    )
    .rejects("{}", "my.Counts", &["my.Counts: .id: expected integer, got nil"]);
}

#[test]
fn reads_both_comment_spellings_access_modifiers_and_descriptions_after_a_type() {
    let checks = Checks::of(
        "\
--- @class my.Styled
--- @field private id integer the id
---@field public name string|nil # the name
---@field [\"quoted key\"] boolean
--- @field kind \"a\"|\"b\" which kind
",
    );
    checks.takes("{ id = 1, ['quoted key'] = true, kind = 'a' }", "my.Styled");
    checks.rejects(
        "{ id = 1, kind = 'a' }",
        "my.Styled",
        &["[\"quoted key\"]: expected boolean, got nil"],
    );
}

#[test]
fn checks_fields_named_after_lua_keywords() {
    let checks = Checks::of(
        "---@class my.Span\n---@field start integer\n---@field end integer\n---@field function? string\n",
    );
    checks.takes("{ start = 1, ['end'] = 2 }", "my.Span");
    checks.rejects("{ start = 1, ['end'] = 'x' }", "my.Span", &[".end: expected integer, got \"x\""]);
}

#[test]
fn merges_the_fields_of_a_class_declared_in_two_files() {
    let project = project_of(
        &[
            ("lua/my/a.lua", "---@class my.Split\n---@field a string\nlocal A = {}\n"),
            ("lua/my/b.lua", "---@class my.Split\n---@field b integer\nlocal B = {}\n"),
        ],
        &[],
    );
    project.nvl(&["build"]).ok();
    Checks { project, lua: Project::lua }.rejects(
        "{}",
        "my.Split",
        &[".a: expected string, got nil", ".b: expected integer, got nil"],
    );
}

#[test]
fn reads_annotations_only_from_lines_that_start_with_a_comment() {
    Checks::of("local s = '---@class my.InQuotes'\n").rejects(
        "{}",
        "my.InQuotes",
        &["unknown class or alias 'my.InQuotes'"],
    );
}

#[test]
fn attaches_fields_only_to_the_class_in_the_same_comment_block() {
    Checks::of("---@class my.Short\n---@field a string\nlocal Short = {}\n---@field b string\n")
        .takes("{ a = '' }", "my.Short");
}

#[test]
fn names_the_field_and_where_it_is_declared_when_its_type_cannot_be_checked() {
    let annotations = "\
---@class my.Box<T>
---@field value T

---@class my.Bad
---@field inner my.Missing

---@class my.Typo
---@field a string|
";
    let output = project_of(&[("lua/my/types.lua", annotations)], &[]).nvl(&["build"]);
    for problem in [
        "my/types.lua:5: field 'inner' of my.Bad: unknown type 'my.Missing'",
        "my/types.lua:1: my.Box is generic, and generic classes cannot be checked",
        "my/types.lua:8: field 'a' of my.Typo: cannot read type 'string|': expected a type after '|'",
    ] {
        output.fails(problem);
    }
}

#[test]
fn writes_each_class_as_the_combinator_calls_that_make_its_checker() {
    let checks = Checks::of("---@class (exact) my.Opts\n---@field mode? 'n'|'v'\n---@field [\"end\"] my.Opts");
    contains(
        &checks.project.read("lua/my/checks.lua"),
        "\
entries['my.Opts'] = t.record('my.Opts', {
  ['end'] = t.ref 'my.Opts',
  mode = t.optional(t.union(t.literal 'n', t.literal 'v')),
}, { exact = true })",
    );
}

// ----------------------------------------------------------------------------
// refine
// ----------------------------------------------------------------------------

#[test]
fn checks_a_refined_alias_against_its_type_then_against_its_predicate() {
    let checks = Checks::refined(
        "---@alias my.Opacity number\n---@class (exact) my.Opts\n---@field opacity? my.Opacity\n",
        &["my.Opacity"],
    );
    let refine = "\
local function is_opacity(v) return type(v) == 'number' and v >= 0 and v <= 1 end
t.refine('my.Opacity', is_opacity, 'a number in 0..1')
";
    let answers = checks.run(&format!(
        "{refine}
return {{
  t.check({{ opacity = 0.5 }}, 'my.Opts').opacity,
  failure(function() t.check({{ opacity = 'x' }}, 'my.Opts') end),
  failure(function() t.check({{ opacity = 2 }}, 'my.Opts') end),
}}"
    ));
    assert_eq!(answers[0], json!(0.5));
    contains(answers[1].as_str().unwrap(), ".opacity: expected number, got \"x\"");
    contains(answers[2].as_str().unwrap(), ".opacity: expected a number in 0..1, got 2");
}

#[test]
fn lets_the_predicate_of_a_refined_class_decide_without_checking_its_fields() {
    let checks = Checks::refined(
        "---@class my.Handle\n---@field _ptr my.Unknowable\n---@class (exact) my.Opts\n---@field handle my.Handle\n",
        &["my.Handle"],
    );
    let answers = checks.run(
        "
local Handle = {}
t.refine('my.Handle', function(v) return getmetatable(v) == Handle end, 'a handle')
return {
  t.check({ handle = setmetatable({}, Handle) }, 'my.Opts') ~= nil,
  failure(function() t.check({ handle = {} }, 'my.Opts') end),
}",
    );
    assert_eq!(answers[0], json!(true));
    contains(answers[1].as_str().unwrap(), ".handle: expected a handle, got table");
}

#[test]
fn names_what_a_refined_key_accepts() {
    let checks = Checks::refined(
        "---@alias my.Name string\n---@alias my.Names table<my.Name, true>\n",
        &["my.Name"],
    );
    let answers = checks.run(
        "
t.refine('my.Name', function(v) return v ~= '' end, 'a non-empty name')
return {
  t.check({ a = true }, 'my.Names').a,
  failure(function() t.check({ [''] = true }, 'my.Names') end),
}",
    );
    assert_eq!(answers[0], json!(true));
    contains(answers[1].as_str().unwrap(), "[\"\"]: key expected a non-empty name, got \"\"");
}

#[test]
fn fails_a_check_of_a_refined_name_whose_predicate_was_never_given() {
    Checks::refined("---@alias my.Opacity number\n", &["my.Opacity"]).rejects(
        "1",
        "my.Opacity",
        &["my.Opacity is refined, but types.refine('my.Opacity', ...) has not run"],
    );
}
