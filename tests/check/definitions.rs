//! Files of the project that open with `---@meta`, and describe code that is somewhere else.
use crate::{check, project};
use nvelope::check::{Checker, Finding, with_deep_stack};
use std::collections::BTreeMap;

const GAME: &str = "\
---@meta

--- @class game.Window
--- @field title string

--- @class gamelib
game = {}

--- @param title string
--- @return game.Window
function game.open(title) end
";
const MAIN: &str = "local window = game.open(1)\nreturn window.title .. window.size\n";

fn found(files: &[(&str, &str)]) -> Vec<String> {
    let show = |finding: &Finding| format!("{}:{} {}", finding.path, finding.span.line, finding.code);
    check(&project(files).0).iter().map(show).collect()
}

#[test]
fn describes_globals_for_the_project_whichever_file_comes_first() {
    for path in ["a.lua", "lua/demo/a.lua", "lua/demo/z.lua", "types/game.lua"] {
        assert_eq!(
            found(&[(path, GAME), ("lua/demo/init.lua", MAIN)]),
            ["lua/demo/init.lua:1 param-type-mismatch", "lua/demo/init.lua:2 undefined-field"],
            "{path}"
        );
    }
}

fn messages(files: &[(&str, &str)]) -> Vec<String> {
    let show = |finding: &Finding| format!("{}:{} {}: {}", finding.path, finding.span.line, finding.code, finding.message);
    check(&project(files).0).iter().map(show).collect()
}

#[test]
fn reports_a_mistake_in_an_annotation_but_not_the_form_of_a_stub() {
    let stubs = "---@meta\nvar = nil\n--- @param size demo.Missing\n--- @return integer\nfunction var.get(size, more) end\n";
    assert_eq!(found(&[("types/var.lua", stubs)]), ["types/var.lua:3 undefined-type"]);
}

#[test]
fn gives_a_callback_its_parameters_however_the_code_assigns_it() {
    let stubs = "---@meta\ngame = {}\n--- @param dt number\nfunction game.update(dt) end\n";
    let source = "function game.update(dt) return dt:upper() end\ngame.update = function(dt) return dt:upper() end\n";
    assert_eq!(
        found(&[("types/game.lua", stubs), ("lua/demo/init.lua", source)]),
        ["lua/demo/init.lua:1 undefined-field", "lua/demo/init.lua:2 undefined-field"]
    );
}

#[test]
fn reports_code_that_nothing_checks() {
    let code = "---@meta\ngame = {}\nfunction game.stub() end\nfunction game.run()\n  local function f() return 1 end\n  f()\nend\n";
    assert_eq!(
        messages(&[("types/game.lua", code)]),
        ["types/game.lua:5 definition-body: nothing checks this code, because the file opens with `---@meta`"]
    );
}

#[test]
fn reports_a_global_that_has_another_type_in_another_source() {
    let first = "---@meta\ngame = {}\n--- @return number\nfunction game.now() end\n--- @return string\nfunction game.name() end\n";
    let second = "---@meta\ngame = {}\n--- @return string\nfunction game.now() end\n--- @return string\nfunction game.name() end\n";
    let main = "return game.now():upper()\n";
    assert_eq!(
        messages(&[("types/a.lua", first), ("types/b.lua", second), ("lua/demo/init.lua", main)]),
        [
            "lua/demo/init.lua:1 undefined-field: `number` has no field `upper`",
            "types/b.lua:4 duplicate-type: `game.now` is `fun(): string` here, and `fun(): number` in types/a.lua",
        ]
    );
}

#[test]
fn a_library_wins_over_a_definition_file() {
    let library = "game = {}\n--- @return number\nfunction game.now() end\n";
    let definition = "---@meta\n--- @return string\nfunction game.now() end\n--- @return integer\nfunction string.upper(s) end\n--- @return string\nfunction game.name() end\n";
    let main = "print(game.name():upper())\nreturn game.now():upper()\n";
    let files = [
        ("nvelope.json", r#"{ "name": "demo", "libs": ["./types/game"] }"#),
        ("types/game/game.lua", library),
        ("a.lua", definition),
        ("lua/demo/init.lua", main),
    ];
    assert_eq!(found(&files), ["a.lua:3 duplicate-type", "a.lua:5 duplicate-type", "lua/demo/init.lua:2 undefined-field"]);
}

#[test]
fn the_sources_of_a_library_win_too() {
    let files = [
        ("nvelope.json", r#"{ "name": "demo", "libs": ["./types/game"] }"#),
        ("types/game/nvelope.json", r#"{ "lib": { "sources": ["../engine"] } }"#),
        ("types/game/game.lua", "game = {}\n"),
        ("types/engine/sound.lua", "--- @return integer\nfunction game.volume() return 1 end\n"),
        ("a.lua", "---@meta\n--- @return string\nfunction game.volume() end\n"),
        ("lua/demo/init.lua", "return game.volume():upper()\n"),
    ];
    let found = found(&files);
    assert!(found.contains(&"a.lua:3 duplicate-type".into()), "{found:?}");
    assert!(found.contains(&"lua/demo/init.lua:1 undefined-field".into()), "{found:?}");
}

#[test]
fn the_definitions_of_a_dependency_say_nothing_about_the_project() {
    let files = [("lua/demo/vendor/dep/game.lua", GAME), ("lua/demo/init.lua", "return game\n")];
    assert_eq!(found(&files), ["lua/demo/init.lua:1 undefined-global"]);
}

#[test]
fn an_edit_that_is_not_saved_counts() {
    let folder = project(&[("types/game.lua", GAME), ("lua/demo/init.lua", "return game.now() + 1\n")]);
    let edited = format!("{GAME}\n--- @return integer\nfunction game.now() end\n");
    with_deep_stack(|| {
        let checker = Checker::open(&folder.0).unwrap();
        assert_eq!(checker.check().unwrap().findings.len(), 1);
        checker.hold(&BTreeMap::from([("types/game.lua".into(), edited.into())]));
        let findings = checker.check().unwrap().findings;
        assert!(findings.is_empty(), "{findings:#?}");
    });
}
