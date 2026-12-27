//! `nvl init`. `jrop/test.nvim` is a small stand-in here, so these tests need no network. CI
//! also makes a project with the real one.
use super::*;
use nvelope::scaffold::TEST_REF;

/// Runs each `spec/*_spec.lua` file, as `test.nvim` does.
const RUNNER: &str = "\
local cases = require 'test.cases'
local M = { assert = { equal = function(got, want) assert(got == want) end } }
function M.describe(name, body) body() end
function M.it(name, body) cases[#cases + 1] = { name = name, body = body } end
function M.main()
  package.path = './lua/?.lua;./lua/?/init.lua;' .. package.path
  local filter = arg[1] == '--filter' and arg[2] or ''
  local passed = 0
  for _, path in ipairs(vim.fn.glob('spec/*_spec.lua', true, true)) do
    print(path)
    dofile(path)
  end
  for _, case in ipairs(cases) do
    if case.name:find(filter, 1, true) then
      case.body()
      passed = passed + 1
    end
  end
  io.stdout:write(passed .. ' passed, 0 failed\\n')
end";

/// A folder that stands in for GitHub.
fn hub() -> Remote {
    let test = Remote::of(Project::named("jrop/test.nvim", &[]));
    test.commit(
        &[("lua/test/init.lua", &main_guarded(RUNNER)), ("lua/test/cases.lua", "return {}\n")],
        Some(TEST_REF),
    );
    test
}

fn init_with(project: &Project, arguments: &[&str], hub: &Path) -> Output {
    finish(github_at(&mut project.nvl_command(&[&["init"], arguments].concat()), hub))
}

fn init(project: &Project, arguments: &[&str]) -> Output {
    init_with(project, arguments, &hub().0.folder.0)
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
fn names_the_project_after_its_directory_and_vendors_test_nvim_as_a_dev_dependency() {
    let project = foo();
    let manifest = project.json("nvelope.json");
    assert_eq!(manifest["name"], "foo");
    assert_eq!(manifest["libs"], json!(["neovim"]));
    assert_eq!(
        manifest["dev_dependencies"],
        json!({ "test": { "repo": "jrop/test.nvim", "ref": TEST_REF, "entry": "test" } })
    );
    assert!(project.has("lua/foo/vendor/test.lua"));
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
    assert!(project.has("lua/baz/vendor/test.lua"));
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
fn leaves_a_scaffold_that_install_completes_when_the_clone_fails() {
    let (project, empty) = (Project::named("foo.nvim", &[]), Project::new(&[]));
    init_with(&project, &[], &empty.root).fails("run `nvl install`");
    assert!(project.has("mise.toml"));
    finish(github_at(&mut project.nvl_command(&["install"]), &hub().0.folder.0)).ok();
    assert!(project.has("lua/foo/vendor/test.lua"));
}

#[test]
fn warns_that_a_checkout_pins_a_version_that_may_be_unreleased() {
    let output = init(&Project::named("foo.nvim", &[]), &[]);
    let warning = format!("warning: pinned unreleased nvelope {} in mise.toml", version());
    contains(&output.stderr, &warning);
    output.ok();
}

#[test]
fn scaffolds_a_module_whose_spec_passes_under_the_vendored_runner() {
    let project = foo();
    let stdout = run_script(&project.root, "lua/foo/vendor/test.lua", &[]);
    contains(&stdout, "1 passed, 0 failed");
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
    project.write("lua/foo/types.build.lua", "return require('foo.vendor.nvl.types').generate()\n");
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
fn writes_a_github_workflow_that_restores_the_dev_dependencies_first() {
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
    contains(&foo().nvl(&["run", "lint"]).ok(), "0 errors, 0 warnings");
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

/// git ignores the vendored runner, so a fresh clone lacks it.
#[test]
fn stops_a_script_with_a_hint_to_install_in_a_fresh_clone() {
    let project = foo();
    project.remove("lua/foo/vendor/test.lua");
    let output = project.nvl(&["run", "ci"]);
    assert_eq!(output.code, Some(1));
    assert_eq!(output.stderr, "nvl: not installed: test; run `nvl install`\n");
}
