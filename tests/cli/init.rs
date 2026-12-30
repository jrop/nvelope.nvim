//! `nvl init`.
use super::*;

fn init_with(project: &Project, arguments: &[&str], git_settings: &str) -> Output {
    let settings = project.write_beside("gitconfig", git_settings);
    let mut command = project.nvl_command(&[&["init"], arguments].concat());
    finish(command.env("GIT_CONFIG_GLOBAL", settings).env("GIT_CONFIG_NOSYSTEM", "1"))
}

/// For a user without settings of git.
fn init(project: &Project, arguments: &[&str]) -> Output {
    init_with(project, arguments, "")
}

/// A new project in a folder of the name `foo.nvim`.
fn foo() -> Project {
    let project = Project::named("foo.nvim", &[]);
    init(&project, &[]).ok();
    project
}

fn version() -> String {
    nvl(&["--version"]).ok().split(' ').nth(1).unwrap().to_string()
}

#[test]
fn scaffolds_a_project_that_passes_its_format_check_and_its_type_check() {
    let project = foo();
    project.nvl(&["run", "fmt:check"]).ok();
    project.nvl(&["check"]).ok();
}

#[test]
fn names_the_project_after_its_directory_and_needs_no_dependency() {
    let project = foo();
    let manifest = project.json("nvelope.json");
    assert_eq!(manifest["name"], "foo");
    assert_eq!(manifest["libs"], json!(["neovim"]));
    assert_eq!(manifest.get("dev_dependencies"), None);
    project.nvl(&["install", "--frozen"]).ok();
}

#[test]
fn names_the_schema_of_the_manifest_on_its_first_line() {
    let url = "https://github.com/jrop/nvelope.nvim/releases/latest/download/nvelope.schema.json";
    let project = foo();
    assert!(project.read("nvelope.json").starts_with(&format!("{{\n  \"$schema\": \"{url}\",\n")));
    let schema: Json = serde_json::from_str(include_str!("../../assets/nvelope.schema.json")).unwrap();
    for key in project.json("nvelope.json").as_object().unwrap().keys() {
        assert!(schema["properties"].get(key).is_some(), "{key}");
    }
}

#[test]
fn strips_a_leading_nvim_from_the_directory() {
    let project = Project::named("nvim-bar", &[]);
    init(&project, &[]).ok();
    assert_eq!(project.json("nvelope.json")["name"], "bar");
}

#[test]
fn takes_the_name_it_is_given_over_the_directory() {
    let project = Project::named("whatever.nvim", &[]);
    init(&project, &["baz"]).ok();
    assert_eq!(project.json("nvelope.json")["name"], "baz");
    assert!(project.has("lua/baz.lua"));
}

#[test]
fn creates_a_git_repository_in_the_project() {
    assert!(foo().has(".git"));
}

#[test]
fn has_git_ignore_the_local_manifest() {
    git(&foo().root, &["check-ignore", "nvelope.local.json"]);
}

#[test]
fn has_lua_language_server_read_the_build_outputs_git_ignores_but_not_dist() {
    let luarc = foo().json(".luarc.json");
    assert_eq!(luarc["workspace.useGitIgnore"], false);
    assert_eq!(luarc["workspace.ignoreDir"], json!(["dist", ".git"]));
}

#[test]
fn leaves_a_project_inside_a_git_work_tree_to_that_repository() {
    let project = Project::named("parent/foo.nvim", &[]);
    git(project.root.parent().unwrap(), &["init", "-q"]);
    init(&project, &[]).ok();
    assert!(!project.has(".git"));
}

#[test]
fn refuses_a_directory_that_already_has_a_manifest() {
    let manifest = "{ \"name\": \"mine\" }\n";
    let project = Project::named("foo.nvim", &[("nvelope.json", manifest)]);
    init(&project, &[]).fails("nvelope.json already exists");
    assert_eq!(project.read("nvelope.json"), manifest);
    assert!(!project.has("mise.toml"));
}

#[test]
fn keeps_the_files_a_directory_already_has_and_reports_each_one() {
    let project = Project::named("foo.nvim", &[(".gitignore", "node_modules/\n")]);
    contains(&init(&project, &[]).ok(), "kept .gitignore");
    assert_eq!(project.read(".gitignore"), "node_modules/\n");
    assert!(project.has("mise.toml"));
}

#[test]
fn warns_that_a_checkout_pins_a_version_that_may_be_unreleased() {
    let output = init(&Project::named("foo.nvim", &[]), &[]);
    let warning = format!("warning: pinned unreleased nvelope {} in mise.toml", version());
    contains(&output.stderr, &warning);
    output.ok();
}

#[test]
fn scaffolds_a_module_whose_spec_passes() {
    contains(&foo().nvl(&["test"]).ok(), "1 passed, 0 failed");
}

// ----------------------------------------------------------------------------
// .nvim.lua
// ----------------------------------------------------------------------------

/// Runs a script in Neovim, in the project, where `mise exec -- nvl` starts this nvl.
#[cfg(unix)]
fn run_with_mise(project: &Project, script: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let nvl = env!("CARGO_BIN_EXE_nvl");
    let mise = project.write_beside("bin/mise", &format!("#!/bin/sh\nshift 3\nexec '{nvl}' \"$@\"\n"));
    std::fs::set_permissions(&mise, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", project.beside("bin"), std::env::var("PATH").unwrap());
    let script = project.write_beside("script.lua", script);
    let mut nvim = Command::new("nvim");
    // `:make` starts the user's shell, whose own settings can put another mise first on `PATH`.
    nvim.env("SHELL", "/bin/sh");
    finish(nvim.current_dir(&project.root).env("PATH", path).args(["--clean", "-l", &script])).ok()
}

#[cfg(unix)]
#[test]
fn writes_settings_for_neovim_whose_make_lists_the_findings_of_a_check() {
    let project = foo();
    project.write("lua/foo.lua", "local M = {}\nlocal old = 1\nM.sum = 'a' + 1\nreturn M\n");
    let script = "\
dofile '.nvim.lua'
vim.cmd 'silent make!'
for _, item in ipairs(vim.fn.getqflist()) do
  if item.valid == 1 then
    io.stdout:write(('%s %d %d %s %s\\n'):format(vim.fn.bufname(item.bufnr), item.lnum, item.col, item.type, item.text))
  end
end
";
    let stdout = run_with_mise(&project, script);
    contains(&stdout, "lua/foo.lua 2 7 w unused-local: ");
    contains(&stdout, "lua/foo.lua 3 9 e operand-type-mismatch: ");
}

#[cfg(unix)]
#[test]
fn writes_settings_for_neovim_that_rebuild_and_reload_the_build_outputs_when_a_lua_file_is_saved() {
    let project = foo();
    let module = "\
local types = require 'foo.types'
---@class foo.Opts
---@field name string
return function(opts) return types.check(opts, 'foo.Opts') end
";
    project.write("lua/foo/opts.lua", module);
    project.write("lua/foo/types.build.lua", "return require('nvl.types').generate()\n");
    project.nvl(&["build"]).ok();
    let script = "\
vim.opt.rtp:prepend '.'
dofile '.nvim.lua'
local check = require 'foo.opts'
assert(not pcall(check, { name = 1 }))
vim.cmd.edit 'lua/foo/opts.lua'
vim.api.nvim_buf_set_lines(0, 2, 3, true, { '---@field name integer' })
vim.cmd 'silent write'
local ok = vim.wait(20000, function() return pcall(check, { name = 1 }) end, 50)
io.stdout:write(ok and 'reloaded' or 'stale')
";
    assert_eq!(run_with_mise(&project, script), "reloaded");
}

// ----------------------------------------------------------------------------
// Scripts and CI
// ----------------------------------------------------------------------------

const WORKFLOW: &str = ".github/workflows/ci.yaml";

#[test]
fn writes_a_github_workflow_that_runs_the_ci_script() {
    let workflow = foo().read(WORKFLOW);
    contains(&workflow, "jdx/mise-action");
    contains(&workflow, "run: nvl run ci");
}

#[test]
fn writes_a_github_workflow_that_restores_the_dependencies_first() {
    let workflow = foo().read(WORKFLOW);
    let install = workflow.find("run: nvl install --frozen").unwrap();
    assert!(install < workflow.find("run: nvl run ci").unwrap());
}

#[test]
fn pins_the_tools_for_mise_and_leaves_the_scripts_to_the_manifest() {
    let project = foo();
    let mise = project.read("mise.toml");
    contains(&mise, &format!("\"github:jrop/nvelope.nvim\" = \"{}\"", version()));
    assert!(!mise.contains("[tasks"), "{mise}");
    assert!(!mise.contains("emmylua"), "{mise}");
    let manifest = project.json("nvelope.json");
    let mut names: Vec<&String> = manifest["scripts"].as_object().unwrap().keys().collect();
    names.sort();
    assert_eq!(names, ["ci", "fmt", "fmt:check", "lint", "test", "test:all", "test:coverage"]);
}

#[test]
fn writes_a_lint_script_that_finds_nothing_to_report_in_the_new_project() {
    contains(&foo().nvl(&["run", "lint"]).stderr, "0 errors, 0 warnings");
}

#[test]
fn writes_a_test_script_that_builds_then_runs_the_specs_with_its_arguments() {
    let project = foo();
    project.write("lua/foo/data.build.lua", "return { answer = 42 }\n");
    let stdout = project.nvl(&["run", "test", "--", "--filter", "no such case"]).ok();
    contains(&stdout, "built lua/foo/data.lua");
    contains(&stdout, "0 passed");
    contains(&project.nvl(&["run", "test"]).ok(), "1 passed, 0 failed");
}

// ----------------------------------------------------------------------------
// Branches
// ----------------------------------------------------------------------------

fn branch(project: &Project) -> String {
    git(&project.root, &["symbolic-ref", "--short", "HEAD"])
}

fn publish_settings(project: &Project) -> Option<Json> {
    project.json("nvelope.json").get("publish").cloned()
}

#[test]
fn starts_a_new_repository_on_src_and_releases_to_main() {
    let project = Project::named("foo.nvim", &[]);
    let out = init(&project, &[]).ok();
    assert_eq!((branch(&project).as_str(), publish_settings(&project)), ("src", Some(json!({}))));
    contains(&out, "You write on the branch src. nvl publish writes plain Lua to main,");
    contains(&out, "Push main before src.");
}

#[test]
fn releases_to_the_default_branch_that_the_users_git_settings_name() {
    let project = Project::named("foo.nvim", &[]);
    init_with(&project, &[], "[init]\ndefaultBranch = trunk\n").ok();
    assert_eq!((branch(&project).as_str(), publish_settings(&project)), ("src", Some(json!({ "line": "trunk" }))));
}

#[test]
fn releases_to_the_first_branch_of_a_repository_without_commits() {
    let project = Project::named("foo.nvim", &[("README.md", "# foo\n")]);
    git(&project.root, &["init", "-q", "-b", "master"]);
    git(&project.root, &["add", "README.md"]);
    contains(&init(&project, &[]).ok(), "git push origin master v0.1.0 src/v0.1.0");
    assert_eq!((branch(&project).as_str(), publish_settings(&project)), ("src", Some(json!({ "line": "master" }))));
    assert_eq!(git(&project.root, &["diff", "--cached", "--name-only"]), "README.md");
}

#[test]
fn releases_to_main_when_the_first_branch_is_src_already() {
    let project = Project::named("foo.nvim", &[]);
    git(&project.root, &["init", "-q", "-b", "src"]);
    init(&project, &[]).ok();
    assert_eq!((branch(&project).as_str(), publish_settings(&project)), ("src", Some(json!({}))));
}

#[test]
fn tests_on_every_neovim_what_the_users_of_each_kind_of_project_install() {
    let test_all = |project: &Project| project.json("nvelope.json")["scripts"]["test:all"].as_str().unwrap().to_string();
    let versions = "nvl run --neovim 0.10.4,0.11.7,0.12.6,0.13.0,nightly test";
    assert_eq!(test_all(&foo()), format!("{versions} -- --lower"));
    let remote = Remote::new();
    remote.commit(&[("README.md", "# foo\n")], None);
    init(&remote.0, &[]).ok();
    assert_eq!(test_all(&remote.0), versions);
}

/// `init` changed no branch, left publishing off, and names `line` in the steps that turn it on.
#[track_caller]
fn leaves_publishing_off(project: &Project, line: &str) {
    let before = branch(project);
    let out = init(project, &[]).ok();
    assert_eq!((branch(project), publish_settings(project)), (before, None));
    contains(&out, &format!("nvl publish is off, because this repository has commits, and people may install {line}."));
}

#[test]
fn changes_no_branch_of_a_repository_with_commits_and_says_how_to_publish() {
    let remote = Remote::new();
    remote.commit(&[("README.md", "# foo\n")], None);
    leaves_publishing_off(&remote.0, "main");
}

#[test]
fn names_the_default_branch_of_the_remote_that_a_repository_was_cloned_from() {
    let remote = Remote::new();
    git(&remote.0.root, &["switch", "-q", "-c", "trunk"]);
    remote.commit(&[("README.md", "# foo\n")], None);
    let clone = Project::named("foo.nvim", &[]);
    git(&clone.root, &["clone", "-q", &remote.url(), "."]);
    git(&clone.root, &["switch", "-q", "-c", "idea"]);
    leaves_publishing_off(&clone, "trunk");
}

#[test]
fn takes_no_repository_for_new_when_only_its_current_branch_has_no_commits() {
    let remote = Remote::new();
    remote.commit(&[("README.md", "# foo\n")], None);
    git(&remote.0.root, &["switch", "-q", "--orphan", "fresh"]);
    leaves_publishing_off(&remote.0, "fresh");
}

#[test]
fn leaves_the_branches_of_a_repository_around_the_project_alone() {
    let project = Project::named("parent/foo.nvim", &[]);
    git(project.root.parent().unwrap(), &["init", "-q", "-b", "main"]);
    let out = init(&project, &[]).ok();
    assert_eq!((branch(&project).as_str(), publish_settings(&project)), ("main", None));
    assert_eq!(out, "initialized foo\n");
}

#[test]
fn prints_the_steps_of_a_first_release_that_work() {
    let (project, remote) = (Project::named("foo.nvim", &[]), Project::named("remote.git", &[]));
    git(&remote.root, &["init", "-q", "--bare"]);
    let out = init(&project, &[]).ok();
    git(&project.root, &["config", "user.name", "t"]);
    git(&project.root, &["config", "user.email", "t@t"]);
    git(&project.root, &["remote", "add", "origin", &remote.root()]);
    git(&project.root, &["add", "."]);
    git(&project.root, &["commit", "-q", "-m", "First version"]);
    contains(&out, "\n  nvl publish v0.1.0\n");
    project.nvl(&["publish", "v0.1.0", "--yes"]).ok();
    for push in out.lines().map(str::trim).filter(|line| line.starts_with("git push")) {
        git(&project.root, &push.split(' ').skip(1).collect::<Vec<_>>());
    }
    let released = git(&remote.root, &["ls-tree", "-r", "--name-only", "main"]);
    contains(&released, "lua/foo.lua");
    assert!(!released.contains("spec/"), "{released}");
    contains(&git(&remote.root, &["ls-tree", "-r", "--name-only", "src"]), "spec/foo_spec.lua");
}
