use super::*;

#[test]
fn reads_a_library_from_a_dependency_at_its_locked_commit() {
    let game = Remote::new();
    game.commit(
        &[
            ("nvelope.json", r#"{ "name": "game", "lib": { "called": { "init.lua": ["draw"] } } }"#),
            ("lua/game.lua", "game = {}\n--- @param title string\nfunction game.open(title) end\n"),
        ],
        Some("v1.0.0"),
    );
    let source = "game.open(1)\nlocal M = {}\nfunction M.draw() end\nreturn M\n";
    let project = Project::new(&[("lua/myplug/main/init.lua", source)]);
    project.install(&[&game.at("v1.0.0"), "--dev", "--as", "game"]);
    let mut manifest = project.json("nvelope.json");
    manifest["libs"] = json!(["game"]);
    project.write("nvelope.json", &manifest.to_string());

    assert_eq!(
        project.nvl(&["check"]).stdout,
        "lua/myplug/main/init.lua:1:11: error: param-type-mismatch: expected `string` but found `1`\n\
         1 error, 0 warnings in 1 file\n"
    );
}

#[test]
fn says_how_to_get_a_dependency_that_is_not_installed() {
    let manifest = r#"{ "name": "myplug", "dev_dependencies": { "game": "me/game" }, "libs": ["game"] }"#;
    Project::new(&[("nvelope.json", manifest), ("lua/myplug/init.lua", "return {}\n")])
        .nvl(&["check"])
        .fails("nvelope.json: .libs[1]: the dependency \"game\" is not installed: run `nvl install`");
}
