use super::*;
use nvelope::bundle::sha256;

const ENTRY: &[(&str, &str)] = &[("entry.lua", "return { answer = 42 }\n")];

// ----------------------------------------------------------------------------
// The output
// ----------------------------------------------------------------------------

#[test]
fn returns_the_named_module() {
    let project = Project::new(ENTRY);
    let bundle = project.bundle(Some("entry"), &[]);
    assert_eq!(bundle.returns, "entry");
    assert_eq!(bundle.value(), json!({ "answer": 42 }));
    contains(&bundle.text(), "\n-- returns: entry\n");
}

#[test]
fn returns_a_registry_with_a_loader_for_each_module_when_none_is_named() {
    let project = Project::new(ENTRY);
    let bundle = project.bundle(None, &[]);
    assert_eq!(bundle.returns, "registry");
    let answers = bundle.ask("local entry = (...)().entry return { type(entry), entry().answer }");
    assert_eq!(answers, json!(["function", 42]));
    contains(&bundle.text(), "\n-- returns: registry\n");
}

#[test]
fn names_a_registry_after_the_one_package_under_the_root() {
    let report = Project::new(&[("lua/pkg/init.lua", "return 1\n")]).nvl(&["bundle"]).ok();
    let bundle = Bundle::from_report(&report);
    assert_eq!((bundle.path.as_str(), bundle.returns.as_str()), ("dist/pkg.lua", "registry"));
}

#[test]
fn asks_for_an_output_when_a_registry_has_no_single_package_name() {
    Project::new(&[("lua/a.lua", "return 1\n"), ("lua/b.lua", "return 2\n")])
        .nvl(&["bundle"])
        .fails("pass --out");
}

#[test]
fn resolves_an_entry_given_as_a_dotted_module_path() {
    let project = Project::new(&[("pkg/mod.lua", "return 'pkg-mod'\n")]);
    assert_eq!(project.bundle(Some("pkg.mod"), &[]).value(), json!("pkg-mod"));
}

#[test]
fn resolves_an_entry_directory_via_init_lua() {
    let project = Project::new(&[("pkg/init.lua", "return 'pkg-init'\n")]);
    assert_eq!(project.bundle(Some("pkg"), &[]).value(), json!("pkg-init"));
}

#[test]
fn strips_a_utf_8_bom_and_a_shebang_from_module_sources() {
    let project = Project::new(&[("entry.lua", "\u{feff}#!/usr/bin/env -S nvim --clean -l\nreturn 7\n")]);
    assert_eq!(project.bundle(Some("entry"), &[]).value(), json!(7));
}

#[test]
fn bundles_required_modules_instead_of_using_the_host_searcher() {
    let project =
        Project::new(&[("entry.lua", "return require 'dep'\n"), ("dep.lua", "return { from = 'fixture' }\n")]);
    assert_eq!(project.bundle(Some("entry"), &[]).value(), json!({ "from": "fixture" }));
}

#[test]
fn falls_back_to_the_host_require_for_unknown_modules() {
    let project = Project::new(&[("entry.lua", "return require 'host'\n")]);
    let bundle = project.bundle(Some("entry"), &[]);
    assert_eq!(bundle.ask("package.loaded.host = 'from-host' return (...)()"), json!("from-host"));
}

#[test]
fn keeps_a_flat_module_and_a_same_named_init_module_distinct() {
    let project = Project::new(&[
        ("entry.lua", "return { flat = require 'shadow', init = require 'shadow.init' }\n"),
        ("shadow.lua", "return 'flat'\n"),
        ("shadow/init.lua", "return 'init'\n"),
    ]);
    let value = project.bundle(Some("entry"), &[]).value();
    assert_eq!(value, json!({ "flat": "flat", "init": "init" }));
}

#[test]
fn reports_a_require_cycle_instead_of_recursing_forever() {
    let entry =
        run_entry("return require 'loop'\n", &[], &[("loop.lua", "return require 'loop'\n")]);
    contains(&entry.result.unwrap_err(), "loop or previous error loading module 'loop'");
}

// ----------------------------------------------------------------------------
// Programs
// ----------------------------------------------------------------------------

#[test]
fn starts_a_program_with_a_shebang_and_a_modeline() {
    let text = Project::new(ENTRY).bundle(Some("entry"), &["--bin"]).text();
    let lines: Vec<&str> = text.lines().take(2).collect();
    assert_eq!(lines, ["#!/usr/bin/env -S nvim --clean -l", "-- vim: set ft=lua:"]);
}

/// A library that prints when its `main` runs.
fn printing_library() -> String {
    main_guarded("local M = {}\nfunction M.main() io.stdout:write('lib-main\\n') end")
}

#[test]
fn runs_the_entry_module_when_executed_as_the_main_script() {
    let entry = main_guarded("local M = {}\nfunction M.main() io.stdout:write('entry-main\\n') end");
    let project = Project::new(&[("entry.lua", &entry)]);
    assert_eq!(project.bundle(Some("entry"), &["--bin"]).run(&[]), "entry-main\n");
}

#[test]
fn returns_the_entry_module_when_loaded_as_a_library() {
    let entry =
        main_guarded("local M = { marker = 'entry' }\nfunction M.main() error 'main must not run' end");
    let project = Project::new(&[("entry.lua", &entry)]);
    let bundle = project.bundle(Some("entry"), &["--bin"]);
    let answers = bundle.ask("local entry = (...)() return { entry.marker, type(entry.main) }");
    assert_eq!(answers, json!(["entry", "function"]));
}

#[test]
fn runs_only_the_entry_main_guard_and_gives_libraries_an_empty_arg() {
    let entry = main_guarded(
        "\
local lib = require 'lib'
local M = {}
function M.main()
  io.stdout:write(('entry-main %s\\n'):format(arg[1]))
  io.stdout:write(('lib-arg %s\\n'):format(vim.inspect(lib.arg)))
end",
    );
    let lib = main_guarded("local M = { arg = arg }\nfunction M.main() io.stdout:write('lib-main\\n') end");
    let project = Project::new(&[("entry.lua", &entry), ("lib.lua", &lib)]);
    assert_eq!(project.bundle(Some("entry"), &["--bin"]).run(&["x"]), "entry-main x\nlib-arg {}\n");
}

/// The entry of the inner bundle keeps whatever `arg` encloses it, so the empty table of the
/// outer bundle must reach it.
#[test]
fn keeps_a_nested_bundle_from_running_its_main_guard() {
    let library = Project::new(&[("lib.lua", &printing_library())]);
    let entry = main_guarded(
        "require 'vendor.lib'\nlocal M = {}\nfunction M.main() io.stdout:write('entry-main\\n') end",
    );
    let inner = library.bundle(Some("lib"), &[]).text();
    let project = Project::new(&[("entry.lua", &entry), ("vendor/lib.lua", &inner)]);
    assert_eq!(project.bundle(Some("entry"), &["--bin"]).run(&[]), "entry-main\n");
}

#[test]
fn runs_the_entry_as_the_script_in_a_lua_without_neovim() {
    let entry = "\
local M = {}
function M.main() io.stdout:write(arg[1], ' ', require 'lib') end
if arg and arg[0] and debug.getinfo(1, 'S').source == '@' .. arg[0] then M.main() end
return M
";
    let project = Project::new(&[("entry.lua", entry), ("lib.lua", "return 'lib ' .. #arg\n")]);
    let bundle = project.bundle(Some("entry"), &["--bin"]);
    assert_eq!(bundle.run(&["x"]), "x lib 0");
    if let Some(output) = run_in_lua51(Path::new("."), &bundle.path, &["x"]) {
        assert_eq!(output, "x lib 0");
    }
}

/// A registry loads nothing on its own, so a script runs it under its own path, and then loads
/// the module from it.
#[test]
fn runs_no_main_guard_when_a_registry_is_executed() {
    let project = Project::new(&[("lib.lua", &printing_library())]);
    let registry = project.bundle(None, &[]);
    let runner = format!("arg[0] = [[{}]]\nreturn dofile(arg[0]).lib()\n", registry.path);
    assert_eq!(run_script(Path::new("."), &project.write_beside("runner.lua", &runner), &[]), "");
}

#[cfg(unix)]
#[test]
fn makes_the_output_executable() {
    use std::os::unix::fs::PermissionsExt;
    let project = Project::new(ENTRY);
    let bundle = project.bundle(Some("entry"), &["--bin"]);
    let mode = std::fs::metadata(&bundle.path).unwrap().permissions().mode();
    assert_ne!(mode & 0o100, 0);
}

/// The program needs nothing of the project that it comes from.
#[test]
fn bundles_a_tool_with_its_files_into_a_working_program() {
    let source = main_guarded(
        "\
local build = require 'tool.vendor.nvl.build'
local embed = require 'tool.vendor.nvl.embed'
local text = require 'tool.text'
local M = { upper = text.upper }
function M.main()
  if arg[1] == '--version' then return io.stdout:write('tool ', build.version, '\\n') end
  io.stdout:write(text.upper(embed.text 'docs/guide.md'))
end",
    );
    let remote = Remote::new();
    remote.commit(
        &[
            ("lua/tool/init.lua", &source),
            ("lua/tool/text.lua", "return { upper = string.upper }\n"),
            ("docs/guide.md", "the guide\n"),
        ],
        Some("v1.2.3"),
    );
    let elsewhere = Project::new(&[]);
    let program =
        elsewhere.write_beside("tool", &remote.0.bundle_root("lua", Some("tool"), &["--bin"]).text());
    drop(remote);
    assert_eq!(run_script(&elsewhere.root, &program, &["--version"]), "tool 1.2.3\n");
    assert_eq!(run_script(&elsewhere.root, &program, &[]), "THE GUIDE\n");
    assert_eq!(ask(&lua(), &program, "return (...)().upper 'x'"), json!("X"));
}

// ----------------------------------------------------------------------------
// A file that runs again
// ----------------------------------------------------------------------------

/// Runs a command-line tool such as a test runner: `test` runs the script that it is given,
/// and the script adds its cases through `require 'test'`. That executes the bundle a second
/// time, because `nvim -l` leaves `package.loaded` empty. The bundle is on the runtimepath as
/// `lua/test.lua`, so the script finds it, and not the source.
fn run_tool(state: &str) -> String {
    let tool = main_guarded(
        "\
local state = require 'test.state'
local M = {}
local own = {}
function M.it(name) table.insert(state.cases, name) end
function M.it_local(name) table.insert(own, name) end
function M.main()
  dofile(arg[1])
  io.stdout:write(('cases %d, entry-local %d\\n'):format(#state.cases, #own))
end",
    );
    let project = Project::new(&[
        ("src/test.lua", &tool),
        ("src/test/state.lua", state),
        ("cases.lua", "local t = require 'test'\nt.it 'works'\nt.it_local 'works'\n"),
    ]);
    let bundle = project.beside("lua/test.lua");
    nvl(&["bundle", "--root", &project.path("src"), "--out", &bundle, "test"]).ok();
    let runtime = format!("set rtp^={}", project.beside(""));
    let cases = project.path("cases.lua");
    neovim_output(Command::new("nvim").args(["--clean", "--cmd", &runtime, "-l", &bundle, &cases]))
}

#[test]
fn shares_every_library_module_with_the_script_run() {
    let stdout = run_tool("io.stdout:write('state loaded\\n')\nreturn { cases = {} }\n");
    assert_eq!(stdout, "state loaded\ncases 1, entry-local 0\n");
}

/// The script's `require` cannot return the running entry, so it evaluates the entry again,
/// and the locals of the entry are a second copy. `require` on the source does the same.
#[test]
fn evaluates_the_entry_again_so_state_local_to_the_entry_is_not_shared() {
    contains(&run_tool("return { cases = {} }\n"), "entry-local 0");
}

/// Both bundles hold a module `util`.
#[test]
fn keeps_a_nested_bundle_cache_apart_from_the_outer_one() {
    let library =
        Project::new(&[("lib.lua", "return { util = require 'util' }\n"), ("util.lua", "return 'inner'\n")]);
    let inner = library.bundle(Some("lib"), &[]).text();
    let source = "local util = require 'util'\nreturn { util, require('vendor.lib').util }\n";
    let entry = run_entry(source, &[], &[("util.lua", "return 'outer'\n"), ("vendor/lib.lua", &inner)]);
    assert_eq!(*entry.value(), json!(["outer", "inner"]));
}

// ----------------------------------------------------------------------------
// A module in two bundles
// ----------------------------------------------------------------------------

/// Loads the bundles of two projects in one Lua state, and returns what `code` says about
/// their values `a` and `b`.
fn compare(a: &[(&str, &str)], b: &[(&str, &str)], code: &str) -> Json {
    let lua = lua();
    for (name, files) in [("a", a), ("b", b)] {
        let project = Project::new(files);
        let bundle = project.bundle(Some("entry"), &[]);
        ask(&lua, &bundle.path, &format!("{name} = (...)()"));
    }
    to_json(&lua.load(code).eval().unwrap())
}

const USES_CANVAS: (&str, &str) = ("entry.lua", "return require 'canvas'\n");

#[test]
fn loads_once_when_both_bundles_hold_the_same_code() {
    let canvas = ("canvas.lua", "return { name = 'canvas' }\n");
    let files = [USES_CANVAS, canvas];
    assert_eq!(compare(&files, &files, "return a == b"), json!(true));
}

#[test]
fn loads_twice_when_a_module_it_requires_differs() {
    let canvas = ("canvas.lua", "return { color = require 'canvas.color' }\n");
    let red = [USES_CANVAS, canvas, ("canvas/color.lua", "return 'red'\n")];
    let blue = [USES_CANVAS, canvas, ("canvas/color.lua", "return 'blue'\n")];
    assert_eq!(compare(&red, &blue, "return { a.color, b.color }"), json!(["red", "blue"]));
}

/// An entry gets the script's `arg`, and a library gets an empty one.
#[test]
fn loads_twice_when_a_module_is_the_entry_of_one_and_a_library_of_the_other() {
    let tool = "return { argument = arg[1] or 'none' }\n";
    let (script, plugin) = (
        Project::new(&[("tool.lua", tool)]).bundle(Some("tool"), &[]).text(),
        Project::new(&[("tool.lua", tool), ("app.lua", "return require 'tool'\n")])
            .bundle(Some("app"), &[])
            .text(),
    );
    let run = "local script, plugin = ... arg = { 'given' } return { script().argument, plugin().argument }";
    let lua = lua();
    let bundles = (lua.load(script).into_function().unwrap(), lua.load(plugin).into_function().unwrap());
    assert_eq!(to_json(&lua.load(run).call(bundles).unwrap()), json!(["given", "none"]));
}

#[test]
fn links_the_modules_of_a_require_cycle_to_each_other() {
    let entry = run_entry(
        "return require('b').a.b().a == require 'a'\n",
        &[],
        &[
            ("a.lua", "return { b = function() return require 'b' end }\n"),
            ("b.lua", "return { a = require 'a' }\n"),
        ],
    );
    assert_eq!(*entry.value(), json!(true));
}

#[test]
fn shares_identical_modules_within_a_package_but_not_across_packages() {
    let entry = run_entry(
        "local x, y, z = require 'pkg.x', require 'pkg.y', require 'other.z'\nreturn { x == y, x == z }\n",
        &[],
        &[("pkg/x.lua", "return {}\n"), ("pkg/y.lua", "return {}\n"), ("other/z.lua", "return {}\n")],
    );
    assert_eq!(*entry.value(), json!([true, false]));
}

#[test]
fn holds_identical_modules_once() {
    let project = Project::new(&[
        ("entry.lua", "return { require 'pkg.x', require 'pkg.y' }\n"),
        ("pkg/x.lua", "return 'the same text'\n"),
        ("pkg/y.lua", "return 'the same text'\n"),
    ]);
    let bundle = project.bundle(Some("entry"), &[]);
    assert_eq!(bundle.text().matches("the same text").count(), 1);
    assert_eq!(bundle.value(), json!(["the same text", "the same text"]));
}

#[test]
fn treats_every_module_as_the_manifests_named_package() {
    let project = Project::new(&[
        ("nvelope.json", r#"{ "name": "myplug" }"#),
        ("lua/entry.lua", "return require 'one.x' == require 'two.y'\n"),
        ("lua/one/x.lua", "return {}\n"),
        ("lua/two/y.lua", "return {}\n"),
    ]);
    let report = project.nvl(&["bundle", "--out", &project.beside("entry.lua"), "entry"]).ok();
    assert_eq!(Bundle::from_report(&report).value(), json!(true));
}

// ----------------------------------------------------------------------------
// The registry
// ----------------------------------------------------------------------------

#[test]
fn loads_each_bundled_module_once_and_returns_its_value() {
    let project = Project::new(&[
        ("entry.lua", "return { dep = require 'dep' }\n"),
        ("dep.lua", "return { name = 'dep' }\n"),
    ]);
    let answers = project
        .bundle(None, &[])
        .ask("local all = (...)() return { all.dep() == all.entry().dep, all.dep().name }");
    assert_eq!(answers, json!([true, "dep"]));
}

#[test]
fn contains_every_bundled_module_id() {
    let project =
        Project::new(&[("entry.lua", "return { dep = require 'dep' }\n"), ("dep.lua", "return 'dep'\n")]);
    let answers = project
        .bundle(None, &[])
        .ask("local all = (...)() return { type(all.entry), type(all.dep), type(all.missing) }");
    assert_eq!(answers, json!(["function", "function", "nil"]));
}

#[test]
fn returns_true_for_a_bundled_module_with_no_return_value() {
    let project = Project::new(&[
        ("entry.lua", "return { side = require 'side_effect' }\n"),
        ("side_effect.lua", "local value = 1\n"),
    ]);
    let answers = project
        .bundle(None, &[])
        .ask("local all = (...)() return { all.entry().side, all.side_effect() }");
    assert_eq!(answers, json!([true, true]));
}

#[test]
fn names_each_module_after_its_hash_and_passes_the_id_it_was_required_by() {
    let project = Project::new(&[
        ("entry.lua", "return require 'myplugin.util'\n"),
        ("myplugin/util.lua", "return 'util'\n"),
    ]);
    let text = project.bundle(Some("entry"), &[]).text();
    let (before, _) = text.split_once("(\"myplugin.util\")").unwrap();
    let hash = &before[before.len() - 32..];
    assert!(hash.bytes().all(|byte| byte.is_ascii_hexdigit()), "{hash}");
    contains(&text, &format!("\n__mods._{hash} = function"));
    contains(&text, &format!("return __mods._{hash}(\"myplugin.util\")"));
    contains(&text, &format!("\"nvelope/1:{hash}\""));
}

// ----------------------------------------------------------------------------
// What stays out
// ----------------------------------------------------------------------------

#[test]
fn leaves_out_the_projects_own_dev_dependencies() {
    let locked = |repo: &str, path: &str, text: &str| {
        json!({
            "source": format!("https://github.com/{repo}"),
            "ref": "v1.0.0",
            "kind": "tag",
            "commit": "0".repeat(40),
            "built_with": "0.0.0",
            "storage": "fs",
            "files": { path: sha256(text.as_bytes()) },
        })
    };
    let (args, test) = ("lua/myplug/vendor/args.lua", "lua/myplug/vendor/test.lua");
    let manifest = json!({
        "name": "myplug",
        "dependencies": { "args": "me/args.nvim@v1.0.0" },
        "dev_dependencies": { "test": "me/test.nvim@v1.0.0" },
    });
    let lock = json!({
        "lock_version": 1,
        "dependencies": {
            "args": locked("me/args.nvim", args, "return 'args'\n"),
            "test": locked("me/test.nvim", test, "return 'test'\n"),
        },
    });
    let project = Project::new(&[
        ("nvelope.json", &manifest.to_string()),
        ("nvelope.lock.json", &lock.to_string()),
        ("lua/myplug/init.lua", "return {}\n"),
        (args, "return 'args'\n"),
        (test, "return 'test'\n"),
    ]);
    let report = project.nvl(&["bundle", "--out", &project.beside("myplug.lua")]).ok();
    let answers = Bundle::from_report(&report)
        .ask("local all = (...)() return { all['myplug.vendor.args'](), type(all['myplug.vendor.test']) }");
    assert_eq!(answers, json!(["args", "nil"]));
}

#[test]
fn skips_files_matching_an_exclude_glob() {
    let project = Project::new(&[
        ("entry.lua", "return { dep = require 'dep', skip = require 'vendor.skip' }\n"),
        ("dep.lua", "return 'bundled-dep'\n"),
        ("vendor/skip.lua", "return 'bundled-skip'\n"),
    ]);
    let bundle = project.bundle(Some("entry"), &["--exclude", "dep.lua"]);
    assert_eq!(bundle.modules, 2);
    assert_eq!(
        bundle.ask("package.loaded.dep = 'host-dep' return (...)()"),
        json!({ "dep": "host-dep", "skip": "bundled-skip" })
    );
}

#[test]
fn leaves_out_a_module_that_the_entry_never_reaches() {
    let project = Project::new(&[
        ("app.lua", "if __DEV__ then require('app.devtools') end\nreturn require('app.used')"),
        ("app/used.lua", "return 'used'"),
        ("app/devtools.lua", "return require('app.panel')"),
        ("app/panel.lua", "return 'panel'"),
    ]);
    let bundle = project.bundle(Some("app"), &["--define", "__DEV__=false"]);
    assert_eq!(bundle.modules, 2);
    assert!(!bundle.text().contains("panel"), "{}", bundle.text());
    assert_eq!(bundle.value(), json!("used"));
    assert_eq!(project.bundle(Some("app"), &["--define", "__DEV__=true"]).modules, 4);
}

#[test]
fn rejects_an_entry_that_is_excluded() {
    Project::new(ENTRY).bundle_fails(&["--exclude", "entry.lua"], "module \"entry\" is not in the bundle");
}

#[test]
fn rejects_an_invalid_exclude_glob() {
    Project::new(ENTRY).bundle_fails(&["--exclude", "["], "invalid --exclude glob");
}

// ----------------------------------------------------------------------------
// Where it goes, and what cannot be bundled
// ----------------------------------------------------------------------------

#[test]
fn creates_missing_output_directories() {
    let project = Project::new(ENTRY);
    let out = project.beside("nested/deeper/entry.lua");
    let report = nvl(&["bundle", "--root", &project.root(), "--out", &out, "entry"]).ok();
    assert_eq!(Bundle::from_report(&report).path, out);
    assert!(Path::new(&out).exists());
}

#[test]
fn rejects_an_output_path_inside_the_source_root() {
    let project = Project::new(ENTRY);
    nvl(&["bundle", "--root", &project.root(), "--out", &project.path("dist/entry.lua"), "entry"])
        .fails("must be outside the source root");
}

#[test]
fn names_the_source_file_of_a_syntax_error() {
    let project = Project::new(&[("entry.lua", "return 1\n"), ("broken.lua", "return {\n")]);
    project.bundle_fails(&[], &format!("syntax error in {}", project.path("broken.lua")));
}

#[test]
fn names_the_source_file_of_an_error_that_luajit_finds_only_when_it_compiles() {
    let project = Project::new(&[("entry.lua", "return 1\n"), ("broken.lua", "local x = 1\nbreak\n")]);
    let path = project.path("broken.lua");
    project.bundle_fails(&[], &format!("syntax error in {path}: {path}:2:"));
    project.bundle_fails(&[], ": no loop to break");
}

/// The lock pins a dependency by the hash of what it builds, so one tree must give the same
/// bytes wherever it is.
#[test]
fn builds_identical_bytes_from_two_checkouts_of_the_same_tree() {
    let build = || {
        let project = Project::new(&[
            ("lua/pkg/init.lua", "return require 'pkg.a_b' .. require 'pkg.a.b'\n"),
            ("lua/pkg/a_b.lua", "return 'underscore'\n"),
            ("lua/pkg/a/b.lua", "return 'dotted'\n"),
            ("lua/pkg/z/deep/mod.lua", "return 1\n"),
        ]);
        project.bundle_root("lua", Some("pkg"), &[]).text()
    };
    assert_eq!(build(), build());
}
