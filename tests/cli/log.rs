//! `nvl log`, which only a debug build has.
use super::*;

#[track_caller]
fn log(code: &str) -> String {
    let project = Project::new(&[("nvelope.json", r#"{ "name": "my" }"#), ("lua/my/init.lua", code)]);
    project.nvl(&["log", "lua/my/init.lua"]).ok()
}

/// Fails unless the log has all of `lines`, in this order. How they are aligned does not matter.
#[track_caller]
fn has_in_order(log: &str, lines: &[&str]) {
    let words = |line: &str| line.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut rest = log.lines().map(words);
    for line in lines {
        assert!(rest.any(|other| other == *line), "no {line:?} at its place in:\n{log}");
    }
}

#[test]
fn shows_each_statement_and_what_it_proves() {
    let log = log("--- @param box { name?: string }
local function show(box)
  if not box.name then return end
  print(box.name)
end
return show
");
    has_in_order(
        &log,
        &[
            "3 if not box.name then return end",
            "if `box.name` is truthy | -> holds box.name: string",
            "if `box.name` is falsy | -> holds box.name: nil",
            "3 return",
            "-> dead no run goes on from here",
            "-> join one path ended, so what the other one knows is true from here",
            "4 print(box.name)",
        ],
    );
}

#[test]
fn shows_how_two_paths_become_one() {
    let log = log("local value
if math.random() > 0.5 then
  value = 1
else
  value = 'x'
end
return value
");
    has_in_order(&log, &["-> join value: 1 on one path, 'x' on the other, so 1|'x'", "7 return value"]);
}

#[test]
fn shows_how_a_call_solves_its_type_parameters() {
    let log = log("--- @generic T
--- @param item T
--- @return T[]
local function list(item) return { item } end
return list('a')
");
    has_in_order(
        &log,
        &[
            "-> solve T is not known yet",
            "-> limit 'a' goes into T",
            "-> solved T = 'a'",
            "-> settle T = string",
        ],
    );
}

#[test]
fn shows_what_a_trial_tries_and_what_comes_out() {
    let log = log("--- @param list (string|integer)[]
local function add(list) list[#list + 1] = 1 end
--- @type string[]
local names = {}
add(names)
return names
");
    has_in_order(
        &log,
        &[
            "-> ask does the function only read `list`?",
            "trial | -> body fun(list: Readonly<(integer|string)[]>)",
            "2 trial | list[#list + 1] = 1",
            "-> answer no",
            "-> report param-type-mismatch: expected `(integer|string)[]` but found `string[]`",
        ],
    );
}

#[test]
fn refuses_a_file_that_it_cannot_check() {
    let project = Project::new(&[("nvelope.json", r#"{ "name": "my" }"#), ("lua/my/init.lua", "local =\n")]);
    project.nvl(&["log"]).fails("missing file (for example: nvl log lua/myplugin/init.lua)");
    project.nvl(&["log", "lua/my/other.lua"]).fails("lua/my/other.lua is not a Lua file of this project");
    project.nvl(&["log", "lua/my/init.lua"]).fails("lua/my/init.lua:1:7: ");
}

#[test]
fn does_not_name_a_table_of_another_file() {
    let fill = "local a, b, c, d = 1, 2, 3, 4
local M = { a, b, c, d }
--- @param map table<string, integer>
--- @param key string
function M.fill(map, key) map[key] = 1 end
return M
";
    let calls = "local box = {}
box.name = 'x'
require('my.fill').fill({}, 'x')
return box
";
    let project = Project::new(&[
        ("nvelope.json", r#"{ "name": "my" }"#),
        ("lua/my/fill.lua", fill),
        ("lua/my/init.lua", calls),
    ]);
    let log = project.nvl(&["log", "lua/my/init.lua"]).ok();
    has_in_order(&log, &["-> effect writes 1 in each item, writes 1 in any field of a table"]);
}

#[test]
fn shows_a_type_of_a_comment_once_after_a_loop() {
    let log = log("--- @param make? fun(): string
--- @param box? { size: integer }
return function(make, box)
  for _ = 1, 2 do
    if make then print(make()) end
    if box then print(box.size) end
  end
end
");
    assert!(!log.contains("fun(): string|fun(): string") && !log.contains("(fun(): string)|(fun(): string)"), "{log}");
    assert!(!log.contains("{ size: integer }|{ size: integer }"), "{log}");
}
