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

    let output = project.nvl(&["check"]);
    assert_eq!(
        output.stdout,
        "lua/myplug/main/init.lua:1:11: error: param-type-mismatch: expected `string` but found `1`\n"
    );
    assert_eq!(output.stderr, "1 error, 0 warnings in 1 file\n");
}

#[test]
fn says_how_to_get_a_dependency_that_is_not_installed() {
    let manifest = r#"{ "name": "myplug", "dev_dependencies": { "game": "me/game" }, "libs": ["game"] }"#;
    Project::new(&[("nvelope.json", manifest), ("lua/myplug/init.lua", "return {}\n")])
        .nvl(&["check"])
        .fails("nvelope.json: .libs[1]: the dependency \"game\" is not installed: run `nvl install`");
}

const WITH_PLUGINS: &str = r#"{ "name": "my", "libs": ["neovim", "neovim-plugins"] }"#;
const TREE: &str = "--- @class tree.Module\n--- @field size integer\nlocal M = { size = 1 }\nreturn M\n";
const USES_TREE: &str = "return require('tree').size:upper()\n";
const TREE_IS_KNOWN: &str = "init.lua:1:8: error: undefined-field: `integer` has no field `upper`\n";

/// `nvl check` for a user whose folders are beside the project.
fn check_as_user(project: &Project) -> Command {
    let mut command = project.nvl_command(&["check"]);
    project.set_user(&mut command);
    command
}

#[test]
fn finds_the_modules_of_installed_plugins() {
    for place in ["site/pack/core/opt", "site/pack/mine/start", "lazy"] {
        let project = Project::new(&[("nvelope.json", WITH_PLUGINS), ("init.lua", USES_TREE)]);
        project.write_beside(&format!("{}/{place}/tree.nvim/lua/tree/init.lua", data_of("nvim")), TREE);
        assert_eq!(finish(&mut check_as_user(&project)).stdout, TREE_IS_KNOWN, "{place}");

        project.write("nvelope.json", r#"{ "name": "my", "libs": ["neovim"] }"#);
        contains(&finish(&mut check_as_user(&project)).stdout, "unresolved-require: cannot find the module `tree`");
    }
}

#[test]
fn reads_the_plugins_of_the_neovim_that_a_config_belongs_to() {
    let project = Project::new(&[("nvelope.json", WITH_PLUGINS), ("init.lua", USES_TREE)]);
    project.write_beside(&format!("{}/lazy/tree.nvim/lua/tree.lua", data_of("other")), TREE);
    contains(&finish(&mut check_as_user(&project)).stdout, "unresolved-require");
    assert_eq!(finish(check_as_user(&project).env("NVIM_APPNAME", "other")).stdout, TREE_IS_KNOWN);

    project.write_beside("config/other/nvelope.json", WITH_PLUGINS);
    project.write_beside("config/other/init.lua", USES_TREE);
    let mut command = nvl_command(&["-C", &project.beside("config/other"), "check"]);
    project.set_user(&mut command);
    assert_eq!(finish(command.env("NVIM_APPNAME", "nvim")).stdout, TREE_IS_KNOWN);
}

#[test]
fn says_when_two_plugins_have_the_module_that_the_project_requires() {
    let project = Project::new(&[("nvelope.json", WITH_PLUGINS), ("init.lua", "return require 'tree'\n")]);
    let place = |plugin: &str| format!("{}/site/pack/core/opt/{plugin}/lua/tree.lua", data_of("nvim"));
    let first = project.write_beside(&place("tree.nvim"), TREE);
    let second = project.write_beside(&place("tree.nvim.bak"), TREE);
    let message = format!("unresolved-require: more than one installed plugin has the module `tree`: {first}, {second}");
    contains(&finish(&mut check_as_user(&project)).stdout, &message);

    project.write("init.lua", "return {}\n");
    finish(&mut check_as_user(&project)).ok();
}

#[test]
fn a_plugin_does_not_say_what_neovim_has() {
    let project = Project::new(&[
        ("nvelope.json", WITH_PLUGINS),
        ("init.lua", "vim.notify(1)\nreturn vim.of_a_plugin\n"),
    ]);
    let plugin = "--- @param n integer\nvim.notify = function(n) end\nvim.of_a_plugin = 1\n";
    project.write_beside(&format!("{}/lazy/tree.nvim/lua/tree.lua", data_of("nvim")), plugin);
    let found = finish(&mut check_as_user(&project)).stdout;
    contains(&found, "init.lua:1:12: error: param-type-mismatch");
    contains(&found, "init.lua:2:8: error: undefined-field");
}

#[test]
fn a_call_of_a_plugin_can_undo_a_test() {
    let source = "--- @class my.Node\n--- @field next? my.Node\n\n--- @param node my.Node\nreturn function(node)\n  \
                  if not node.next then return end\n  require('tree').visit(node)\n  return node.next.next\nend\n";
    let project = Project::new(&[("nvelope.json", WITH_PLUGINS), ("init.lua", source)]);
    let plugin = "--- @class tree.Visit\n--- @overload fun(node: table)\n\n--- @class tree.Module\n\
                  --- @field visit tree.Visit\nlocal M = {}\nreturn M\n";
    project.write_beside(&format!("{}/lazy/tree.nvim/lua/tree.lua", data_of("nvim")), plugin);
    contains(&finish(&mut check_as_user(&project)).stdout, "init.lua:8:10: error: need-check-nil");
}
