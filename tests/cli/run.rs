//! `nvl run`. The scripts here are for `sh`.
use super::releases::{Releases, release};
use super::*;

fn project(scripts: Json) -> Project {
    let manifest = json!({ "name": "foo", "scripts": scripts });
    Project::new(&[("nvelope.json", &manifest.to_string())])
}

fn run_with(project: &Project, releases: &Releases, arguments: &[&str]) -> Output {
    finish(releases.serve(project.nvl_command(&["run"]).args(arguments)))
}

#[test]
fn runs_a_script_in_the_project_folder_and_exits_with_its_status() {
    let project = project(json!({ "where": "pwd", "fails": "echo no >&2; exit 3" }));
    let folder = project.nvl(&["run", "where"]).ok();
    assert_eq!(std::fs::canonicalize(folder.trim()).unwrap(), std::fs::canonicalize(&project.root).unwrap());

    let output = project.nvl(&["run", "fails"]);
    assert_eq!((output.code, output.stderr.as_str()), (Some(3), "no\n"));
}

#[test]
fn fails_when_a_signal_ends_the_script() {
    assert_eq!(project(json!({ "crash": "kill -SEGV $$" })).nvl(&["run", "crash"]).code, Some(139));
}

#[test]
fn passes_the_arguments_after_the_dashes_to_the_end_of_the_script_unsplit() {
    let project = project(json!({ "show": "true && printf '[%s]'" }));
    assert_eq!(
        project.nvl(&["run", "show", "--", "--filter", "it's a case"]).ok(),
        "[--filter][it's a case]"
    );
}

#[test]
fn lists_the_scripts_when_it_is_given_none() {
    let listed = project(json!({ "test": "nvim -l t.lua", "fmt": "stylua ." })).nvl(&["run"]).ok();
    assert_eq!(listed, "fmt   stylua .\ntest  nvim -l t.lua\n");
    assert_eq!(project(Json::Null).nvl(&["run"]).stdout, "nvelope.json has no scripts\n");
}

#[test]
fn names_the_problem_with_an_unknown_script_or_a_malformed_one() {
    let output = project(json!({ "fmt": "stylua ." })).nvl(&["run", "fnt"]);
    assert_eq!(output.code, Some(1));
    assert_eq!(output.stderr, "nvl: nvelope.json has no script fnt; its scripts are fmt\n");
    project(json!({ "fmt": ["stylua", "."] })).nvl(&["run", "fmt"]).fails("nvl: nvelope.json: scripts");
}

#[test]
fn runs_the_same_nvl_inside_a_script_even_when_path_has_none() {
    let project = project(json!({ "outer": "nvl run inner", "inner": "nvl --version" }));
    assert_eq!(project.nvl(&["run", "outer"]).ok(), nvl(&["--version"]).ok());
}

#[test]
fn gives_a_script_the_runtime_of_the_neovim_on_path() {
    let print = "+lua io.stdout:write(vim.env.VIMRUNTIME)";
    let mut nvim = Command::new("nvim");
    let runtime = finish(nvim.env_remove("VIMRUNTIME").args(["--clean", "--headless", print, "+q"])).ok();
    let project = project(json!({ "runtime": "echo \"$VIMRUNTIME\"" }));
    let mut command = project.nvl_command(&["run", "runtime"]);
    assert_eq!(finish(command.env_remove("VIMRUNTIME")).ok().trim(), runtime);
}

#[test]
fn gives_a_script_the_neovim_that_the_option_names() {
    let releases = Releases::new(&[release("v0.11.7")]);
    let project = project(json!({ "env": "nvim --env" }));
    let root = format!("{}/0.11.7/nvim-fake", releases.cache());
    assert_eq!(
        run_with(&project, &releases, &["--neovim", "0.11.7", "env"]).ok(),
        format!("{root}/bin/nvim\n{root}/share/nvim/runtime\n")
    );
}

#[test]
fn runs_a_script_on_each_listed_neovim_and_names_every_one_that_fails() {
    let releases = Releases::new(&[release("v0.10.4"), release("v0.11.7"), release("v0.12.0")]);
    let project = project(json!({ "t": r#"nvim t; case "$(nvim)" in *v0.11.7*) ;; *) exit 5;; esac"# }));
    let output = run_with(&project, &releases, &["--neovim", "0.10.4,0.11.7,0.12.0", "t"]);
    assert_eq!(output.code, Some(1));
    assert_eq!(
        output.stdout,
        "--- Neovim 0.10.4\nnvim v0.10.4 t\n--- Neovim 0.11.7\nnvim v0.11.7 t\n--- Neovim 0.12.0\nnvim v0.12.0 t\n"
    );
    assert_eq!(output.stderr, "nvl: t failed on Neovim 0.10.4, 0.12.0\n");
}

#[test]
fn checks_every_listed_version_before_it_runs_the_script() {
    let releases = Releases::new(&[release("v0.11.7")]);
    let project = project(json!({ "t": "echo ran" }));
    let output = run_with(&project, &releases, &["--neovim", "0.11.7,0.12", "t"]);
    output.fails("expected an exact version, such as 0.11.7, or nightly; got '0.12'");
    assert_eq!(output.stdout, "");
}

#[test]
fn stops_with_a_hint_to_install_when_a_vendored_dependency_is_missing() {
    let dep = Remote::new();
    dep.commit(&[("lua/dep.lua", "return {}\n")], Some("v1.0.0"));
    let project = project(json!({ "t": "echo ran" }));
    project.install(&["--dev", &dep.at("v1.0.0"), "dep"]);
    assert_eq!(project.nvl(&["run", "t"]).ok(), "ran\n");

    project.remove("lua/foo/vendor/dep.lua");
    let output = project.nvl(&["run", "t"]);
    assert_eq!(output.code, Some(1));
    assert_eq!((output.stdout.as_str(), output.stderr.as_str()), ("", "nvl: not installed: dep; run `nvl install`\n"));
}

#[test]
fn runs_a_lua_file_in_its_own_luajit_with_the_arguments_and_the_projects_modules() {
    let project = Project::new(&[
        ("nvelope.json", r#"{ "name": "words", "libs": ["./types/love"] }"#),
        ("types/love/love.lua", "love = {}\n"),
        ("lua/words.lua", "return { join = function(...) return table.concat({ ... }, '|') end }\n"),
        ("tools/show.lua", "print(jit.version ~= nil, vim, arg[0], arg[1], require('words').join(...))\nos.exit(3)\n"),
    ]);
    let output = project.nvl(&["run", "tools/show.lua", "--", "--a b", "c"]);
    assert_eq!(output.stdout, "true\tnil\ttools/show.lua\t--a b\t--a b|c\n");
    assert_eq!(output.code, Some(3));
}

#[test]
fn runs_a_lua_file_in_the_neovim_of_the_project() {
    let project = Project::neovim(&[
        ("lua/words.lua", "return { word = 'word' }\n"),
        ("tools/show.lua", "io.stdout:write(vim.fn.has 'nvim', ' ', arg[1], ' ', require('words').word)\n"),
    ]);
    assert_eq!(project.nvl(&["run", "tools/show.lua", "--", "a"]).ok(), "1 a word");
}

#[test]
fn runs_a_lua_file_on_each_listed_neovim() {
    let releases = Releases::new(&[release("v0.10.4"), release("v0.11.7")]);
    let project = Project::new(&[("a.lua", "")]);
    assert_eq!(
        run_with(&project, &releases, &["--neovim", "0.10.4,0.11.7", "a.lua", "--", "x"]).ok(),
        "--- Neovim 0.10.4\nnvim v0.10.4 --clean -l a.lua x\n--- Neovim 0.11.7\nnvim v0.11.7 --clean -l a.lua x\n"
    );
}

#[test]
fn names_the_problem_with_a_lua_file_that_is_missing_or_raises() {
    let project = Project::new(&[("a.lua", "error 'broke'\n")]);
    project.nvl(&["run", "b.lua"]).fails("nvl: cannot find b.lua");
    let output = project.nvl(&["run", "a.lua"]);
    output.fails("a.lua:1: broke\nstack traceback:");
}

#[test]
fn takes_the_extended_syntax_of_luajit_wherever_it_runs_lua_itself() {
    let syntax = "\
const none, list = nil, {}
local sum = 0
for i = 1, 4 do
  if i == 2 || i == 3 then continue end
  sum += i
end
local double = |a| -> a * 2
if sum != 5 or !list or none?.field?.deeper then error 'wrong' end
local out = sum == 5 && list ? double(none ?? 2) : 0
";
    let module = format!("{syntax}return out\n");
    let project = Project::new(&[
        ("lua/a.lua", &module),
        ("lua/b.build.lua", &format!("{syntax}return {{ out = out + require 'a' }}\n")),
        ("tool.lua", &format!("{syntax}print(out, require 'a')\n")),
        ("spec/a_spec.lua", &format!("{syntax}local Test = require 'nvl.test'\nTest.it('runs', function() Test.assert.equal(out, require 'a') end)\n")),
    ]);
    assert_eq!(project.nvl(&["run", "tool.lua"]).ok(), "4\t4\n");
    contains(&project.nvl(&["test"]).ok(), "1 passed, 0 failed");
    project.nvl(&["build"]).ok();
    contains(&project.read("lua/b.lua"), "out = 8");
}
