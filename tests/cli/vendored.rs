use super::deps::myplug;
use super::*;
use nvelope::bundle::sha256;
use nvelope::files::all_files;

/// A repository with a package whose entry requires one submodule, which returns `{}`.
pub fn package(name: &str) -> Remote {
    let remote = Remote::new();
    commit_package(&remote, name);
    remote
}

fn commit_package(remote: &Remote, name: &str) -> String {
    remote.commit(
        &[
            (&format!("lua/{name}/init.lua"), &format!("return {{ util = require '{name}.util' }}\n")),
            (&format!("lua/{name}/util.lua"), "return {}\n"),
        ],
        Some("v1.0.0"),
    )
}

/// A project that vendors the package `dep` of `dep`.
fn with_dep(dep: &Remote) -> Project {
    let project = myplug();
    project.install(&[&dep.at("v1.0.0"), "dep"]);
    project
}

/// Vendors the package `dep` with these files, and runs `code` where it is.
fn vendored(files: &[(&str, &str)], code: &str) -> Json {
    let dep = Remote::new();
    dep.commit(files, Some("v1.0.0"));
    with_dep(&dep).lua(code)
}

const VENDOR: &str = "lua/myplug/vendor/";

impl Project {
    /// The files in the folders of `vendor/`, sorted.
    fn registry_files(&self) -> Vec<String> {
        let paths = all_files(&self.root.join(VENDOR));
        let paths = paths.iter().map(|path| path.replace('\\', "/"));
        let mut paths: Vec<String> = paths
            .filter(|path| path.contains('/') && path.ends_with(".lua") && !path.starts_with("nvl/"))
            .collect();
        paths.sort();
        paths
    }
}

// ----------------------------------------------------------------------------
// The files
// ----------------------------------------------------------------------------

/// This one runs in Neovim, which must find the files on the runtimepath.
#[test]
fn stores_each_module_once_and_keeps_identical_code_from_two_repos_apart() {
    let (one, two) = (package("one"), package("two"));
    let project = myplug();
    project.install(&[&one.at("v1.0.0"), "one"]);
    project.install(&[&one.at("v1.0.0"), "one", "--as", "again"]);
    project.install(&[&two.at("v1.0.0"), "two"]);
    assert_eq!(project.registry_files().len(), 4);
    let code = "\
local one = require 'myplug.vendor.one'
local again = require 'myplug.vendor.again'
local two = require 'myplug.vendor.two'
io.stdout:write(tostring(one == again), ' ', tostring(one.util == two.util))";
    assert_eq!(project.in_neovim(code), "true false");
}

#[test]
fn stores_dependencies_as_files_and_locks_the_hash_of_each() {
    let dep = package("dep");
    let project = with_dep(&dep);
    assert_eq!(
        project.json("nvelope.json")["dependencies"]["dep"],
        json!({ "repo": dep.url(), "ref": "v1.0.0", "entry": "dep" })
    );
    let locked = project.locked("dep");
    assert_eq!(locked["storage"], "fs");
    assert_eq!(locked.get("sha256"), None);
    let names = project.registry_files().into_iter().chain(["dep.lua".to_string()]);
    let hashes = names.map(|name| {
        let path = format!("{VENDOR}{name}");
        let hash = json!(sha256(project.read(&path).as_bytes()));
        (path, hash)
    });
    assert_eq!(locked["files"], Json::Object(hashes.collect()));
    assert!(project.read("lua/myplug/vendor/dep.lua").starts_with("---@diagnostic disable\n"));
}

#[test]
fn names_each_registry_file_after_its_repository_commit_and_source_path() {
    let dep = Remote::of(Project::named("jrop/dep.nvim", &[]));
    let commit = commit_package(&dep, "dep");
    let project = myplug();
    let mut command = project.nvl_command(&["install", "jrop/dep.nvim@v1.0.0", "dep"]);
    finish(github_at(&mut command, &dep.0.folder.0)).ok();

    let commit = &commit[..12];
    let folder = format!("github+com/jrop/dep+nvim@{commit}");
    assert_eq!(project.registry_files(), [format!("{folder}/dep/init.lua"), format!("{folder}/dep/util.lua")]);
    contains(
        &project.read("lua/myplug/vendor/dep.lua"),
        &format!("require 'myplug.vendor.github+com.jrop.dep+nvim@{commit}.dep'"),
    );
}

/// The error of a `require` of the dependency. On Windows, LuaJIT writes `\` in its path.
#[track_caller]
fn error_of_dep(project: &Project) -> String {
    let error = project.lua("return select(2, pcall(require, 'myplug.vendor.dep'))");
    error.as_str().unwrap().replace('\\', "/")
}

#[test]
fn reports_the_line_of_the_source_file_when_a_registry_module_fails() {
    let files = [
        ("lua/dep/init.lua", "return { util = require 'dep.util' }\n"),
        ("lua/dep/util.lua", "local M = {}\nerror 'boom'\nreturn M\n"),
    ];
    let dep = Remote::new();
    dep.commit(&files, Some("v1.0.0"));
    contains(&error_of_dep(&with_dep(&dep)), "/dep/util.lua:2: boom");
}

#[test]
fn reports_the_line_of_the_source_file_when_the_module_starts_with_a_shebang() {
    let source = "#!/usr/bin/env lua\nreturn debug.getinfo(1, 'l').currentline\n";
    assert_eq!(vendored(&[("lua/dep/init.lua", source)], "return require 'myplug.vendor.dep'"), json!(2));
}

#[test]
fn leaves_a_string_of_a_vendored_module_alone_whatever_it_says() {
    let source = "return \"'__nvelope_registry__.other'\"\n";
    assert_eq!(
        vendored(&[("lua/dep/init.lua", source)], "return require 'myplug.vendor.dep'"),
        json!("'__nvelope_registry__.other'")
    );
}

/// A project keeps the files that an older nvl wrote until something changes them.
#[test]
fn reads_the_source_from_a_registry_file_that_nvl_0_8_wrote() {
    let file = b"local __load = 1 return __load(\"key\", function(arg, ...) return {}\nend, ...)\n---@diagnostic disable\n";
    assert_eq!(nvelope::registry::source_of(file), Some(&b"return {}\n"[..]));
}

#[test]
fn lowers_each_vendored_module_to_lua_5_1_keeping_its_lines() {
    let dep = Remote::new();
    dep.commit(&[("lua/dep/init.lua", "local  t={n=1}\nt.n += 2\nerror(t.n ?? 0)\n")], Some("v1.0.0"));
    let project = with_dep(&dep);
    let text = project.read(&format!("{VENDOR}{}", project.registry_files()[0]));
    let lines: Vec<&str> = text.lines().collect();
    contains(lines[0], "function(__arg, ...) local arg = __arg local  t={n=1}");
    assert_eq!(lines[1], "do local __nvl_object = t; __nvl_object.n = __nvl_object.n + (2) end");
    contains(lines[2], "error((function(__nvl_value)");
    let error = error_of_dep(&project);
    assert!(error.ends_with("/dep/init.lua:3: 3"), "{error}");
}

const SHIM: &str = "lua/myplug/vendor/dep.lua";

#[test]
fn runs_the_entry_as_the_script_when_neovim_runs_its_shim() {
    let entry =
        main_guarded("local M = {}\nfunction M.main() io.stdout:write('main ', require 'dep.util') end");
    let dep = Remote::new();
    dep.commit(
        &[("lua/dep/init.lua", &entry), ("lua/dep/util.lua", "return 'util ' .. #arg\n")],
        Some("v1.0.0"),
    );
    let project = with_dep(&dep);
    assert_eq!(run_script(&project.root, SHIM, &["extra"]), "main util 0");
    assert_eq!(project.in_neovim("require 'myplug.vendor.dep' io.stdout:write 'quiet'"), "quiet");
}

#[test]
fn lets_the_script_require_its_own_shim_while_it_is_still_running() {
    let entry = main_guarded(
        "local M = { name = 'dep' }\nfunction M.main() io.stdout:write('main ', require('myplug.vendor.dep').name) end",
    );
    let dep = Remote::new();
    dep.commit(&[("lua/dep/init.lua", &entry)], Some("v1.0.0"));
    assert_eq!(run_script(&with_dep(&dep).root, SHIM, &[]), "main dep");
}

/// The entry of a tool that runs in any Lua.
const PLAIN_TOOL: &str = "\
local M = { name = 'dep' }
function M.main()
  io.stdout:write 'main '
  io.stdout:write(require 'dep.util', ' ', require('myplug.vendor.dep').name)
end
if arg and arg[0] and debug.getinfo(1, 'S').source == '@' .. arg[0] then M.main() end
return M
";

#[test]
fn runs_the_entry_as_the_script_in_a_lua_without_neovim() {
    let dep = Remote::new();
    dep.commit(
        &[("lua/dep/init.lua", PLAIN_TOOL), ("lua/dep/util.lua", "return 'util ' .. #arg\n")],
        Some("v1.0.0"),
    );
    let project = with_dep(&dep);
    let vendor = project.root.join(VENDOR);
    let absolute = project.path(SHIM);
    for (dir, shim) in [(&project.root, SHIM), (&project.root, "./lua/myplug/vendor/dep.lua"), (&project.root, &absolute)] {
        assert_eq!(run_script(dir, shim, &["extra"]), "main util 0 dep", "{shim} in Neovim");
        if let Some(output) = run_in_lua51(dir, shim, &["extra"]) {
            assert_eq!(output, "main util 0 dep", "{shim} in Lua 5.1");
        }
    }
    // From here, the script is its file name alone. It starts its entry, which then fails to
    // find `myplug`.
    let mut nvim = Command::new("nvim");
    let output = finish(nvim.current_dir(vendor).args(["--clean", "-l", "dep.lua"]));
    assert_eq!(output.stdout, "main ", "{}", output.stderr);
}

#[test]
fn links_a_submodule_that_requires_its_entry_back_to_the_same_instance() {
    let files = [
        ("lua/dep/init.lua", "return { util = function() return require 'dep.util' end }\n"),
        ("lua/dep/util.lua", "return { entry = function() return require 'dep' end }\n"),
    ];
    let code = "local dep = require 'myplug.vendor.dep' return dep.util().entry() == dep";
    assert_eq!(vendored(&files, code), json!(true));
}

#[test]
fn vendors_a_dependency_without_an_entry_as_a_table_of_loaders() {
    let project = myplug();
    project.install(&[&package("dep").at("v1.0.0")]);
    let code = "local dep = require 'myplug.vendor.dep' return dep.dep().util == dep['dep.util']()";
    assert_eq!(project.lua(code), json!(true));
}

#[test]
fn deletes_the_registry_files_that_no_dependency_reaches() {
    let (one, two) = (package("one"), package("two"));
    let project = myplug();
    project.install(&[&one.at("v1.0.0"), "one"]);
    let only_one = project.registry_files();
    project.install(&[&two.at("v1.0.0"), "two"]);
    project.nvl(&["remove", "two"]).ok();
    assert_eq!(project.registry_files(), only_one);

    let mut folders = vec![project.root.join(VENDOR)];
    while let Some(folder) = folders.pop() {
        let children: Vec<PathBuf> =
            std::fs::read_dir(&folder).unwrap().map(|child| child.unwrap().path()).collect();
        assert!(!children.is_empty(), "{} is empty", folder.display());
        folders.extend(children.into_iter().filter(|child| child.is_dir()));
    }
}

#[test]
fn vendors_a_repository_given_as_a_path_relative_to_the_project() {
    let dep = package("dep");
    let path = dep.relative();
    let project = myplug();
    project.install(&[&format!("{path}@v1.0.0"), "dep"]);
    assert_eq!(project.json("nvelope.json")["dependencies"]["dep"]["repo"], path);
    assert_eq!(project.locked("dep")["source"], path);
    assert_eq!(project.lua("return type(require 'myplug.vendor.dep')"), json!("table"));

    dep.commit(&[("lua/dep/util.lua", "return { version = 2 }\n")], Some("v2.0.0"));
    assert_eq!(project.nvl(&["update"]).ok(), "updated dep v1.0.0 -> v2.0.0\n");
    project.install(&["--frozen"]);
}

#[test]
fn deletes_every_file_in_vendor_that_install_did_not_write() {
    let project = myplug();
    project.write("lua/myplug/vendor/mine/util.lua", "return 'mine'\n");
    project.install(&[&package("dep").at("v1.0.0"), "dep"]);
    project.nvl(&["remove", "dep"]).ok();
    assert!(project.registry_files().is_empty());
}

// ----------------------------------------------------------------------------
// Bundles
// ----------------------------------------------------------------------------

/// A project that uses its dependency, and has a file in `vendor/` that no install wrote.
fn with_stray() -> Project {
    let project = with_dep(&package("dep"));
    project.write("lua/myplug/init.lua", "return require 'myplug.vendor.dep'\n");
    project.write("lua/myplug/vendor/stale/old.lua", "return 'old'\n");
    project
}

const BUNDLE: [&str; 4] = ["bundle", "myplug", "--out", "dist/myplug.lua"];

#[test]
fn refuses_to_build_while_vendor_holds_a_file_the_lock_does_not_record() {
    let project = with_stray();
    let output = project.nvl(&BUNDLE);
    output.fails("lua/myplug/vendor/stale/old.lua");
    output.fails("nvl install");
    assert!(!project.has("dist/myplug.lua"));
}

#[test]
fn builds_under_force_while_vendor_holds_a_file_the_lock_does_not_record() {
    let project = with_stray();
    project.nvl(&[&BUNDLE[..], &["--force"]].concat()).ok();
    assert!(project.has("dist/myplug.lua"));
}

#[test]
fn builds_a_tree_without_a_manifest_or_lock_whose_vendor_is_its_own() {
    let project = Project::new(&[
        ("lua/myplug/init.lua", "return require 'myplug.vendor.mine'\n"),
        ("lua/myplug/vendor/mine.lua", "return 'mine'\n"),
    ]);
    project.nvl(&BUNDLE).ok();
}

#[test]
fn inlines_a_dependencys_registry_files_when_the_project_is_bundled() {
    let project = with_dep(&package("dep"));
    project.write("lua/myplug/init.lua", "return require('myplug.vendor.dep').util\n");
    let out = project.beside("myplug.lua");
    project.nvl(&["bundle", "--out", &out, "myplug"]).ok();
    assert_eq!(project.lua(&format!("return type(dofile '{out}')")), json!("table"));
}

#[test]
fn leaves_a_dev_dependencys_registry_files_out_of_the_projects_build() {
    let project = with_dep(&package("dep"));
    project.install(&[&package("tool").at("v1.0.0"), "tool", "--dev"]);
    let report = project.nvl(&["bundle", "--out", &project.beside("myplug.lua")]).ok();
    let bundle = Bundle::from_report(&report);
    let answers = bundle.ask(
        "local all = (...)() return { type(all['myplug.vendor.dep']), type(all['myplug.vendor.tool']) }",
    );
    assert_eq!(answers, json!(["function", "nil"]));
    // The project, the shim of the dependency, and its two modules.
    assert_eq!(bundle.modules, 4);
}

// ----------------------------------------------------------------------------
// Later installs
// ----------------------------------------------------------------------------

#[test]
fn replaces_the_registry_files_of_a_dependency_that_update_moves() {
    let dep = package("dep");
    dep.commit(&[("lua/dep/util.lua", "return { version = 2 }\n")], Some("v2.0.0"));
    let project = with_dep(&dep);
    let (before, files) = (project.registry_files(), project.locked("dep")["files"].clone());
    project.nvl(&["update"]).ok();
    let after = project.registry_files();
    assert_eq!(after.len(), 2);
    assert!(before.iter().all(|path| !after.contains(path)), "{after:?}");
    assert_eq!(project.locked("dep")["ref"], "v2.0.0");
    assert_ne!(project.locked("dep")["files"], files);
    assert_eq!(project.lua("return require('myplug.vendor.dep').util.version"), json!(2));
}

#[test]
fn restores_registry_files_that_were_edited_or_deleted() {
    let dep = package("dep");
    let project = with_dep(&dep);
    let names = project.registry_files();
    let [first, second] = [&names[0], &names[1]].map(|name| format!("{VENDOR}{name}"));
    let original = project.read(&first);
    project.write(&first, &format!("{original}-- edited\n"));
    project.remove(&second);
    contains(&project.nvl(&["install"]).ok(), "restored dep");
    assert_eq!(project.registry_files(), names);
    assert_eq!(project.read(&first), original);
}

#[test]
fn needs_no_rebuild_when_every_registry_file_matches() {
    with_dep(&package("dep")).install(&["--frozen"]);
}

// ----------------------------------------------------------------------------
// Dependencies of dependencies
// ----------------------------------------------------------------------------

const USES_INNER: &str = "return { inner = require 'outer.vendor.inner' }\n";

/// A project that vendors `inner`, and is not yet a repository.
fn outer_of(inner: &Remote) -> Project {
    let project = Project::new(&[("lua/outer/init.lua", USES_INNER)]);
    project.install(&[&inner.at("v1.0.0"), "inner"]);
    project
}

fn tagged(project: Project) -> Remote {
    let remote = Remote::of(project);
    remote.commit(&[], Some("v1.0.0"));
    remote
}

const SHARES_INNER: &str = "\
local outer = require 'myplug.vendor.outer'
local inner = require 'myplug.vendor.inner'
return { outer.inner == inner, inner.util ~= nil }";

#[test]
fn rebuilds_the_dependencies_of_a_tag_that_predates_the_rename_from_source() {
    let inner = package("inner");
    let project = outer_of(&inner);
    for (new, old) in
        [("nvelope.json", "nvim-bundle.json"), ("nvelope.lock.json", "nvim-bundle.lock.json")]
    {
        std::fs::rename(project.path(new), project.path(old)).unwrap();
    }
    let outer = tagged(project);
    let project = myplug();
    project.install(&[&outer.at("v1.0.0"), "outer"]);
    let files = project.registry_files();
    assert!(files.iter().all(|path| !path.contains("/outer/vendor/")), "{files:?}");
    assert_eq!(project.lua("return require('myplug.vendor.outer').inner.util ~= nil"), json!(true));
}

#[test]
fn flattens_a_dependencys_own_dependencies_into_the_registry() {
    let inner = package("inner");
    let outer = tagged(outer_of(&inner));
    let project = myplug();
    project.install(&[&outer.at("v1.0.0"), "outer"]);
    let with_outer = project.registry_files();
    project.install(&[&inner.at("v1.0.0"), "inner"]);
    let nested = all_files(&outer.0.root.join("lua/outer/vendor"));
    let nested = nested.iter().map(|path| path.replace('\\', "/"));
    let nested: Vec<String> = nested
        .filter(|path| path.contains('/') && path.ends_with(".lua") && !path.starts_with("nvl/"))
        .collect();
    assert_eq!(nested.len(), 2);
    assert!(nested.iter().all(|path| with_outer.contains(path)), "{nested:?} {with_outer:?}");
    assert_eq!(project.registry_files(), with_outer);
    assert_eq!(project.lua(SHARES_INNER), json!([true, true]));
}

#[test]
fn builds_from_source_what_a_dependencys_older_lock_records_as_a_bundle() {
    let inner = Remote::new();
    let commit = commit_package(&inner, "inner");
    let entry = json!({ "repo": inner.url(), "ref": "v1.0.0", "entry": "inner" });
    let locked = json!({
        "source": inner.url(),
        "ref": "v1.0.0",
        "kind": "tag",
        "commit": commit,
        "built_with": "0.5.4",
        "entry": "inner",
        "sha256": "0".repeat(64),
    });
    let outer = tagged(Project::new(&[
        ("lua/outer/init.lua", USES_INNER),
        ("lua/outer/vendor/inner.lua", "return 'the bundle that an older release wrote'\n"),
        ("nvelope.json", &json!({ "dependencies": { "inner": entry } }).to_string()),
        (
            "nvelope.lock.json",
            &json!({ "lock_version": 1, "dependencies": { "inner": locked } }).to_string(),
        ),
    ]));
    let project = myplug();
    project.install(&[&outer.at("v1.0.0"), "outer"]);
    let with_outer = project.registry_files();
    project.install(&[&inner.at("v1.0.0"), "inner"]);
    assert_eq!(project.registry_files(), with_outer);
    assert_eq!(project.lua(SHARES_INNER), json!([true, true]));
}

// ----------------------------------------------------------------------------
// Dev dependencies, which git ignores
// ----------------------------------------------------------------------------

/// The patterns of `vendor/.gitignore`.
fn ignored(project: &Project) -> Vec<String> {
    let text = project.read("lua/myplug/vendor/.gitignore");
    text.lines().filter(|line| !line.is_empty() && !line.starts_with('#')).map(str::to_string).collect()
}

fn with_tool() -> (Project, Remote) {
    let (project, tool) = (myplug(), package("tool"));
    project.install(&[&tool.at("v1.0.0"), "tool", "--dev"]);
    (project, tool)
}

#[test]
fn lists_a_dev_dependencys_files_in_the_gitignore_of_vendor() {
    let (project, _tool) = with_tool();
    project.install(&[&package("dep").at("v1.0.0"), "dep"]);
    let locked = project.locked("tool");
    let mut patterns: Vec<&str> =
        locked["files"].as_object().unwrap().keys().map(|path| &path["lua/myplug/vendor".len()..]).collect();
    patterns.sort();
    assert_eq!(ignored(&project), patterns);
}

#[test]
fn keeps_tracking_a_file_that_a_dependency_shares_with_a_dev_dependency() {
    let dep = package("dep");
    let project = with_dep(&dep);
    project.install(&[&dep.at("v1.0.0"), "dep", "--as", "again", "--dev"]);
    assert_eq!(ignored(&project), ["/again.lua"]);
}

#[test]
fn passes_a_later_frozen_install_because_the_gitignore_of_vendor_is_not_a_stray() {
    with_tool().0.install(&["--frozen"]);
}

#[test]
fn restores_the_ignored_files_of_a_fresh_clone_under_a_frozen_install() {
    let (project, _tool) = with_tool();
    project.install(&[&package("dep").at("v1.0.0"), "dep"]);
    for pattern in ignored(&project) {
        project.remove(&format!("lua/myplug/vendor{pattern}"));
    }
    assert_eq!(project.nvl(&["install", "--frozen"]).ok(), "restored tool\n");
    assert_eq!(project.lua("return type(require('myplug.vendor.tool').util)"), json!("table"));
}

#[test]
fn fails_under_a_frozen_install_while_the_gitignore_of_vendor_is_out_of_date() {
    let (project, _tool) = with_tool();
    project.remove("lua/myplug/vendor/.gitignore");
    project.nvl(&["install", "--frozen"]).fails("would rewrite lua/myplug/vendor/.gitignore");
}

#[test]
fn tells_how_to_untrack_the_ignored_files_that_git_already_tracks() {
    let (project, _tool) = with_tool();
    git(&project.root, &["init", "-q"]);
    git(&project.root, &["add", "--force", "--all"]);
    git(&project.root, &["commit", "-q", "-m", "before nvelope ignored dev dependencies"]);
    let before = project.nvl(&["install"]).ok();
    let (_, command) = before.split_once("untrack them with: ").expect(&before);
    let command = command.lines().next().unwrap();
    let mut shell = Command::new("sh");
    finish(shell.current_dir(&project.root).args(["-c", command])).ok();
    assert_eq!(project.nvl(&["install"]).ok(), "dependencies are up to date\n");
}

// ----------------------------------------------------------------------------
// nvelope.local.json
// ----------------------------------------------------------------------------

const LOCAL: &str = "nvelope.local.json";
const UTIL: &str = "return require('myplug.vendor.dep').util";
const HAS_LOCKED_UTIL: &str = "return next(require('myplug.vendor.dep').util) == nil";

impl Project {
    fn override_with(&self, dependencies: Json) {
        self.write(LOCAL, &json!({ "dependencies": dependencies }).to_string());
    }
}

/// A project, and its dependency, whose uncommitted `util` returns `{ edited = true }`.
fn with_edited_dep() -> (Project, Remote) {
    let dep = package("dep");
    let project = with_dep(&dep);
    dep.0.write("lua/dep/util.lua", "return { edited = true }\n");
    (project, dep)
}

/// The same project, which uses that working tree.
fn with_overridden_dep() -> (Project, Remote) {
    let (project, dep) = with_edited_dep();
    project.override_with(json!({ "dep": dep.relative() }));
    (project, dep)
}

#[test]
fn vendors_the_uncommitted_working_tree_of_a_folder_it_names() {
    let (project, _dep) = with_overridden_dep();
    let records = || [project.read("nvelope.json"), project.read("nvelope.lock.json")];
    let before = records();
    project.install(&[]);
    assert_eq!(project.lua(UTIL), json!({ "edited": true }));
    assert_eq!(records(), before);
}

#[test]
fn restores_the_locked_files_once_the_override_is_gone() {
    let (project, _dep) = with_overridden_dep();
    let locked = project.registry_files();
    project.install(&[]);
    assert_ne!(project.registry_files(), locked);
    project.remove(LOCAL);
    project.install(&[]);
    assert_eq!(project.lua(HAS_LOCKED_UTIL), json!(true));
    assert_eq!(project.registry_files(), locked);
    project.install(&["--frozen"]);
}

#[test]
fn fails_on_an_alias_that_the_manifest_does_not_list_in_the_same_section() {
    let (project, dep) = with_edited_dep();
    project.write(LOCAL, &json!({ "dev_dependencies": { "dep": dep.relative() } }).to_string());
    project.nvl(&["install"]).fails(
        "nvelope.local.json overrides dep, which nvelope.json does not list in dev_dependencies",
    );
}

#[test]
fn also_replaces_the_copy_of_the_repo_that_another_dependency_vendors() {
    let inner = package("inner");
    let outer = tagged(outer_of(&inner));
    let project = myplug();
    project.install(&[&outer.at("v1.0.0"), "outer"]);
    project.install(&[&inner.at("v1.0.0"), "inner"]);
    inner.0.write("lua/inner/util.lua", "return { edited = true }\n");
    project.override_with(json!({ "inner": inner.relative() }));
    assert_eq!(
        project.nvl(&["install"]).ok(),
        "built inner from nvelope.local.json\nbuilt outer from nvelope.local.json\n"
    );
    assert_eq!(project.lua(SHARES_INNER), json!([true, true]));
    assert_eq!(project.lua("return require('myplug.vendor.inner').util.edited"), json!(true));
}

/// A URL names the same repository with `.git` at its end and without.
#[test]
fn also_replaces_a_copy_whose_url_has_no_git_at_its_end() {
    let inner = Remote::of(Project::named("inner.git", &[]));
    inner.commit(&[("lua/inner/init.lua", "return { edited = false }\n")], Some("v1.0.0"));
    let outer = Remote::new();
    let manifest = json!({
        "name": "outer",
        "dependencies": { "inner": inner.at("v1.0.0").replace(".git@", "@") },
    });
    outer.commit(
        &[
            ("nvelope.json", &manifest.to_string()),
            ("lua/outer/init.lua", "return (require 'outer.vendor.inner')\n"),
        ],
        None,
    );
    outer.0.install(&[]);
    outer.commit(&[], Some("v1.0.0"));

    let project = myplug();
    project.install(&[&outer.at("v1.0.0"), "outer"]);
    project.install(&[&inner.at("v1.0.0"), "inner"]);
    inner.0.write("lua/inner/init.lua", "return { edited = true }\n");
    project.override_with(json!({ "inner": inner.relative() }));
    project.install(&[]);
    assert_eq!(project.lua("return require('myplug.vendor.outer').edited"), json!(true));
}

#[test]
fn fails_a_frozen_install_while_it_overrides_a_dependency() {
    let (project, _dep) = with_overridden_dep();
    project.nvl(&["install", "--frozen"]).fails("install --frozen: nvelope.local.json overrides dep");
}

#[test]
fn refuses_to_build_while_it_overrides_a_dependency() {
    let (project, _dep) = with_overridden_dep();
    project.install(&[]);
    project
        .nvl(&BUNDLE)
        .fails("nvelope.local.json overrides dep; run `nvl unlink <alias>` for each before you bundle");
    assert!(!project.has("dist/myplug.lua"));
}

#[test]
fn builds_under_force_while_it_overrides_a_dependency() {
    let (project, _dep) = with_overridden_dep();
    project.write("lua/myplug/init.lua", "return require 'myplug.vendor.dep'\n");
    project.install(&[]);
    project.nvl(&[&BUNDLE[..], &["--force"]].concat()).ok();
    let load = format!("return dofile '{}'", project.path("dist/myplug.lua"));
    assert_eq!(project.lua(&load), json!({ "util": { "edited": true } }));
}

#[test]
fn marks_each_dependency_it_overrides_in_ls() {
    let (project, _dep) = with_overridden_dep();
    assert_eq!(project.nvl(&["ls"]).ok(), "myplug\n└── dep@v1.0.0 (local)\n");
}

#[test]
fn vendors_the_ref_of_an_override_that_names_one() {
    let (project, dep) = with_edited_dep();
    dep.commit(&[], None);
    git(&dep.0.root, &["branch", "-f", "feature"]);
    dep.0.write("lua/dep/util.lua", "return { later = true }\n");
    project.override_with(json!({ "dep": dep.at("feature") }));
    project.install(&[]);
    assert_eq!(project.lua(UTIL), json!({ "edited": true }));
}

#[test]
fn fails_on_a_field_other_than_the_two_dependency_sections() {
    let (project, _dep) = with_edited_dep();
    project.write(LOCAL, r#"{ "storage": "bundle" }"#);
    project.nvl(&["install"]).fails(
        "nvelope.local.json sets storage; it may set only dependencies and dev_dependencies",
    );
}

#[test]
fn rebuilds_only_the_override_when_install_runs_again() {
    let (project, _dep) = with_overridden_dep();
    project.install(&[]);
    assert_eq!(project.nvl(&["install"]).ok(), "built dep from nvelope.local.json\n");
}

#[test]
fn link_writes_the_override_and_vendors_it() {
    let (project, dep) = with_edited_dep();
    let stdout = project.nvl(&["link", "dep", &dep.relative()]).ok();
    assert_eq!(stdout, "built dep from nvelope.local.json\n");
    assert_eq!(project.json(LOCAL), json!({ "dependencies": { "dep": dep.relative() } }));
    assert_eq!(project.lua(UTIL), json!({ "edited": true }));
}

#[test]
fn unlink_removes_the_override_and_restores_the_locked_files() {
    let (project, dep) = with_edited_dep();
    let locked = project.registry_files();
    project.nvl(&["link", "dep", &dep.relative()]).ok();
    assert_eq!(project.nvl(&["unlink", "dep"]).ok(), "restored dep\n");
    assert!(!project.has(LOCAL));
    assert_eq!(project.lua(HAS_LOCKED_UTIL), json!(true));
    assert_eq!(project.registry_files(), locked);
}

#[test]
fn unlink_fails_on_an_alias_that_nothing_overrides() {
    let (project, _dep) = with_edited_dep();
    project.nvl(&["unlink", "dep"]).fails("nvelope.local.json does not override dep");
}

// ----------------------------------------------------------------------------
// A project that `nvl publish` publishes
// ----------------------------------------------------------------------------

/// A project with a dependency, a virtual module, and a build script, and its clone.
fn published() -> (Remote, Project, Remote) {
    let dep = package("dep");
    let source = Remote::of(Project::new(&[
        ("nvelope.json", r#"{ "name": "myplug", "publish": {}, "virtual": ["build"] }"#),
        (".gitignore", "/lua/myplug/data.lua\n"),
        ("lua/myplug/init.lua", "return {}\n"),
        ("lua/myplug/data.build.lua", "return { n = 1 }\n"),
    ]));
    source.0.install(&[&dep.at("v1.0.0"), "dep"]);
    source.commit(&[], None);
    let clone = Project::new(&[]);
    git(&clone.root, &["clone", "-q", &source.url(), "."]);
    (source, clone, dep)
}

#[test]
fn leaves_every_file_that_nvl_makes_out_of_git_and_restores_them_under_a_frozen_install() {
    let (source, clone, _dep) = published();
    let tracked = git(&source.0.root, &["ls-files"]);
    let own = [".gitignore", "lua/myplug/data.build.lua", "lua/myplug/init.lua", "nvelope.json", "nvelope.lock.json"];
    assert_eq!(tracked.lines().collect::<Vec<_>>(), own);
    clone.nvl(&["run", "x.lua"]).fails("cannot find x.lua");
    clone.nvl(&["test", "lua"]).fails("no spec files matched");

    clone.install(&["--frozen"]);
    let code = "return { type(require('myplug.vendor.dep').util), require('myplug.data').n, \
        require('myplug.vendor.nvl.build').version }";
    assert_eq!(clone.lua(code), json!(["table", 1, "dev"]));
    assert_eq!(git(&clone.root, &["status", "--porcelain"]), "");
    assert_eq!(clone.nvl(&["install", "--frozen"]).ok(), "dependencies are up to date\n");
}

#[test]
fn notices_vendored_files_that_are_older_than_the_lock() {
    let (source, clone, dep) = published();
    clone.write("spec/a_spec.lua", "return 1\n");
    clone.nvl(&["test"]).fails("not installed: dep; run `nvl install`");
    clone.install(&["--frozen"]);
    dep.commit(&[("lua/dep/util.lua", "return { 2 }\n")], Some("v2.0.0"));
    source.0.nvl(&["update"]).ok();
    source.commit(&[], None);
    git(&clone.root, &["pull", "-q"]);

    clone.nvl(&["test"]).fails("older than the lock: dep; run `nvl install`");
    contains(&clone.nvl(&["check"]).stderr, "nvl: warning: older than the lock: dep; run `nvl install`");
    clone.install(&["--frozen"]);
    assert!(!clone.nvl(&["check"]).stderr.contains("older than the lock"));
    clone.nvl(&["test"]).ok();
    assert_eq!(git(&clone.root, &["status", "--porcelain"]), "?? spec/");
}

#[test]
fn says_how_to_untrack_the_made_files_of_a_project_that_starts_to_publish() {
    let (project, _dep) = (with_dep(&package("dep")), ());
    project.write("lua/myplug/data.build.lua", "return { n = 1 }\n");
    project.install(&[]);
    let source = Remote::of(project);
    source.commit(&[], None);
    let mut manifest = source.0.json("nvelope.json");
    manifest["publish"] = json!({});
    source.0.write("nvelope.json", &manifest.to_string());
    let out = source.0.nvl(&["install"]).ok();
    contains(&out, "untrack them with: git rm -r --cached --quiet lua/myplug/vendor\n");
    contains(&out, "git rm --cached lua/myplug/data.lua");
    source.0.write(".gitignore", "/lua/myplug/data.lua\n");
    git(&source.0.root, &["rm", "-r", "--cached", "--quiet", "lua/myplug/vendor", "lua/myplug/data.lua"]);
    assert_eq!(source.0.nvl(&["install"]).ok(), "dependencies are up to date\n");
    assert!(!git(&source.0.root, &["ls-files"]).contains("vendor"));
}

#[test]
fn builds_a_dependency_from_a_branch_that_leaves_every_made_file_out() {
    let (source, _clone, _dep) = published();
    source.commit(&[("lua/myplug/init.lua", "return { require('myplug.data').n, type(require 'myplug.vendor.dep') }\n")], None);
    let user = Project::new(&[("nvelope.json", r#"{ "name": "app" }"#), ("lua/app/init.lua", "return {}\n")]);
    user.install(&[&source.at("main"), "myplug"]);
    assert_eq!(user.lua("return require 'app.vendor.myplug'"), json!([1, "table"]));
}
