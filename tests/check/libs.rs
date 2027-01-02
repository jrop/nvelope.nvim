//! What a project says about the host that runs it.
use crate::{check, project};
use nvelope::check::{Checker, with_deep_stack};
use nvelope::files::write;
use std::path::Path;

/// A made-up host, which the checker has never heard of.
const GAME: &str = "
--- @class game.Window
--- @field title string

game = {}
--- @param title string
--- @return game.Window
function game.open(title) end
";
const GAME_MANIFEST: &str = r#"{
  "lib": { "sources": ["../engine"], "called": { "scene.lua": ["draw"] }, "application": "levels" }
}"#;
const USES_GAME: &str = r#"{ "name": "demo", "libs": ["./types/game"] }"#;

fn lines(root: &Path) -> Vec<String> {
    let show = |finding: &nvelope::check::Finding| format!("{}:{} {}", finding.path, finding.span.line, finding.code);
    check(root).iter().map(show).collect()
}

#[test]
fn knows_only_lua_without_a_library() {
    let folder = project(&[
        ("nvelope.json", r#"{ "name": "demo" }"#),
        ("lua/demo/init.lua", "local text = string.format('%d', 1)\nreturn { text, jit.os, vim }\n"),
    ]);
    let found = check(&folder.0);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].message, "'vim' is not a known global: the library \"neovim\" has it, see `libs` in nvelope.json");
}

#[test]
fn reads_a_library_from_a_folder_of_the_project() {
    let folder = project(&[
        ("nvelope.json", USES_GAME),
        ("types/game/game.lua", GAME),
        ("lua/demo/init.lua", "local window = game.open(1)\nreturn window.title .. window.size\n"),
    ]);
    assert_eq!(lines(&folder.0), ["lua/demo/init.lua:1 param-type-mismatch", "lua/demo/init.lua:2 undefined-field"]);
}

#[test]
fn gives_a_callback_its_parameters_however_the_code_assigns_it() {
    let engine = "
--- @class engine
--- @field draw fun(dt: number)
engine = {}
--- @param dt number
function engine.update(dt) end
--- @type fun(dt: number)
engine.quit = nil

events = {}
--- @param key string
function events.pressed(key) end
";
    let source = "
function engine.draw(dt) return dt:upper() end
engine.draw = function(dt) return dt:upper() end
function engine.update(dt) return dt:upper() end
engine.update = function(dt) return dt:upper() end
function engine.quit(dt) return dt:upper() end
engine.quit = function(dt) return dt:upper() end
function events.pressed(key) return key.nope end
events.pressed = function(key) return key.nope end
";
    let folder = project(&[("nvelope.json", USES_GAME), ("types/game/game.lua", engine), ("lua/demo/init.lua", source)]);
    let wanted: Vec<_> = (1..=8).map(|line| format!("lua/demo/init.lua:{line} undefined-field")).collect();
    assert_eq!(lines(&folder.0), wanted);
}

#[test]
fn reads_the_sources_that_a_library_names() {
    let folder = project(&[
        ("nvelope.json", USES_GAME),
        ("types/game/nvelope.json", GAME_MANIFEST),
        ("types/game/game.lua", GAME),
        ("types/engine/engine/sound.lua", "--- @return integer\nfunction game.volume() return 1 end\nreturn { mute = true }\n"),
        ("lua/demo/init.lua", "local sound = require 'engine.sound'\nreturn sound.mute, game.volume():upper()\n"),
    ]);
    let found = lines(&folder.0);
    assert!(found.contains(&"lua/demo/init.lua:2 undefined-field".into()), "{found:?}");
    assert!(!found.iter().any(|line| line.contains("unresolved-require")), "{found:?}");
}

#[test]
fn keeps_the_functions_that_a_host_calls() {
    let scene = "local M = {}\nfunction M.draw() end\nfunction M.other() end\nreturn M\n";
    let files = [
        ("nvelope.json", USES_GAME),
        ("types/game/nvelope.json", GAME_MANIFEST),
        ("types/game/game.lua", GAME),
        ("lua/demo/_parts/scene.lua", scene),
    ];
    assert_eq!(lines(&project(&files).0), ["lua/demo/_parts/scene.lua:3 unused-function"]);
}

#[test]
fn knows_an_application_by_its_folder() {
    let game = format!("{GAME}--- @shares_name name\n--- @param name string\nfunction game.channel(name) end\n");
    let files = [
        ("nvelope.json", USES_GAME),
        ("types/game/nvelope.json", GAME_MANIFEST),
        ("types/game/game.lua", &game),
        ("lua/demo/init.lua", "game.channel('demo')\nreturn {}\n"),
    ];
    // Two projects can vendor the same library, but a user installs an application once.
    assert_eq!(lines(&project(&files).0), ["lua/demo/init.lua:1 shared-name"]);
    let application = [&files[..], &[("levels/first.txt", "")]].concat();
    assert!(lines(&project(&application).0).is_empty());
}

#[test]
fn reads_what_a_variable_of_the_environment_names() {
    let folder = project(&[
        ("nvelope.json", USES_GAME),
        ("types/game/nvelope.json", r#"{ "lib": { "sources": ["${NVL_TEST_NOT_SET}/lua"] } }"#),
        ("types/game/game.lua", GAME),
    ]);
    let error = with_deep_stack(|| Checker::open(&folder.0).err().expect("the variable is not set").0);
    assert!(error.contains("game") && error.contains("NVL_TEST_NOT_SET is not set"), "{error}");
}

#[test]
fn names_a_library_that_does_not_exist() {
    let folder = project(&[("nvelope.json", r#"{ "name": "demo", "libs": ["neovin"] }"#)]);
    let error = with_deep_stack(|| Checker::open(&folder.0).err().expect("no such library").0);
    assert_eq!(error, "nvelope.json: .libs[1]: no library \"neovin\": expected \"neovim\", \"neovim-plugins\", a dependency, or a folder such as \"./types\"");
}

#[test]
fn reads_a_library_again_when_it_changes() {
    let folder = project(&[
        ("nvelope.json", USES_GAME),
        ("types/game/game.lua", GAME),
        ("lua/demo/init.lua", "return game.open('a'), game.close()\n"),
    ]);
    with_deep_stack(|| {
        let checker = Checker::open(&folder.0).unwrap();
        assert!(!checker.is_outdated().unwrap());
        write(&folder.0.join("types/game/more.lua"), b"function game.close() end\n").unwrap();
        assert!(checker.is_outdated().unwrap());
        assert!(Checker::open(&folder.0).unwrap().check().unwrap().findings.is_empty());
    });
}

#[test]
fn the_definition_that_gives_the_type_says_who_may_use_it() {
    let host = "game = {}\ngame.typed_later = tonumber '1'\n--- @type integer\ngame.size = nil\n\
                --- @return integer\nfunction game.old() end\n";
    let engine = "--- @private\n--- @type integer\ngame.typed_later = 1\n--- @private\ngame.size = #'a'\n\
                  --- @deprecated use another\nfunction game.old() return 1 end\n";
    let folder = project(&[
        ("nvelope.json", USES_GAME),
        ("types/game/nvelope.json", GAME_MANIFEST),
        ("types/game/game.lua", host),
        ("types/engine/engine/size.lua", engine),
        ("lua/demo/init.lua", "local a = game.size + 1\nlocal b = game.typed_later + 1\nreturn { a, b, game.old() }\n"),
    ]);
    assert_eq!(lines(&folder.0), ["lua/demo/init.lua:2 access-invisible", "lua/demo/init.lua:3 deprecated"]);
}

#[test]
fn trusts_a_library_that_says_only_that_a_value_is_a_table() {
    let engine = "
--- @class game.Event
--- @field data table

game = {}
--- @return table[]
function game.levels() end
--- @return table<string, integer>
function game.sizes() end
--- @param options table
--- @return game.Event
function game.wait(options) end
--- @param callback fun(event: table)
function game.on(callback) end
--- @param message string
--- @param options? table
function game.notify(message, options) end
";
    let vendored = "
local M = {}
--- @return table
function M.read() return {} end
return M
";
    let source = "
local dep = require 'demo.vendor.dep'
--- @type { name: string }[]
local levels = game.levels()
local count = dep.read() --- @type { size: integer }
local data = game.wait(count).data --- @type { code: integer }
data.code = 1
for _, level in ipairs(game.levels()) do print(level.name) end
local size = game.sizes() --- @type table<string, string>
print(levels, size, game.wait({ 1 }), game.wait(_G), game.wait(1))
--- @param event { code: integer }
game.on(function(event) print(event.code + 1) end)
local notify = game.notify --- @type fun(message: string, options?: { level: integer })
game.notify = notify
--- @return string
return function() return count.size end
";
    let folder = project(&[
        ("nvelope.json", USES_GAME),
        ("types/game/game.lua", engine),
        ("lua/demo/vendor/dep.lua", vendored),
        ("lua/demo/init.lua", source),
    ]);
    assert_eq!(lines(&folder.0), [
        "lua/demo/init.lua:8 assign-type-mismatch",
        "lua/demo/init.lua:9 param-type-mismatch",
        "lua/demo/init.lua:15 return-type-mismatch",
    ]);
}
