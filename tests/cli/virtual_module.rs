use super::*;

const EMBEDS_IN_DEP: &str =
    "local embed = require 'dep.vendor.nvl.embed'\nreturn { query = embed.text('queries/q.scm') }\n";

fn myplug(init: &str, files: &[(&str, &str)]) -> Project {
    let project = Project::new(files);
    project.write("nvelope.json", r#"{ "name": "myplug", "virtual": ["build", "embed"] }"#);
    project.write("lua/myplug/init.lua", init);
    project
}

/// A module that returns what the module `build` of the package `package` says.
fn build_facts(package: &str) -> String {
    format!(
        "local build = require '{package}.vendor.nvl.build'\n\
         return {{ mode = build.mode, version = build.version, commit = build.commit }}\n"
    )
}

/// git must take the development files, so the ignored ones are only of dev dependencies.
#[track_caller]
fn commits_development_files(project: &Project) {
    assert!(!project.read("lua/myplug/vendor/.gitignore").contains("/nvl/"));
}

#[test]
fn embeds_a_file_referenced_by_embed_text_in_a_production_bundle() {
    let source =
        "local embed = require 'my.vendor.nvl.embed'\nreturn { query = embed.text('queries/a.scm') }\n";
    let project =
        Project::new(&[("lua/my/init.lua", source), ("queries/a.scm", "(identifier) @variable\n")]);
    let value = project.bundle_root("lua", Some("my"), &[]).value();
    assert_eq!(value, json!({ "query": "(identifier) @variable\n" }));
}

#[test]
fn preserves_contents_and_line_numbers_when_the_file_has_quotes_and_newlines() {
    let source = "\
local embed = require 'my.vendor.nvl.embed'
local query = embed.text('queries/a.scm')
local value = query
error('boom')";
    let entry = run_entry(source, &[], &[("queries/a.scm", "line one \"quoted\"\nline two \\ end\n")]);
    contains(&entry.result.unwrap_err(), "boom");
    assert_eq!(entry.line, Some(4));
    contains(&entry.module, "line one \\\"quoted\\\"\\010line two \\\\ end\\010");
}

#[test]
fn inlines_build_metadata_in_a_production_bundle() {
    let remote = Remote::new();
    let commit = remote.commit(&[("lua/my/init.lua", &build_facts("my"))], Some("v1.2.3"));
    let value = remote.0.bundle_root("lua", Some("my"), &[]).value();
    assert_eq!(value, json!({ "mode": "production", "version": "1.2.3", "commit": commit }));
}

#[test]
fn removes_branches_chosen_by_build_mode_before_bundling() {
    let source = "\
local build = require 'my.vendor.nvl.build'
local embed = require 'my.vendor.nvl.embed'
local M = {}
if build.mode == 'production' then
  M.value = 'production branch'
else
  M.value = 'development branch'
  M.query = embed.text('queries/missing.scm')
end
return M
";
    let entry = run_entry(source, &[], &[]);
    assert_eq!(*entry.value(), json!({ "value": "production branch" }));
    assert!(!entry.module.contains("development branch"), "{}", entry.module);
}

#[test]
fn does_not_read_assets_inside_a_branch_removed_by_a_define() {
    let source = "\
local embed = require 'my.vendor.nvl.embed'
local M = {}
if __DEV__ then
  M.missing = embed.text('queries/missing.scm')
end
return M
";
    assert_eq!(*run_entry(source, &[("__DEV__", "false")], &[]).value(), json!({}));
}

#[test]
fn leaves_a_variable_alone_that_only_has_the_name_of_the_one_that_holds_a_module() {
    let source = "\
local embed = require 'my.vendor.nvl.embed'
local function read(embed, path) return embed.text(path) end
local fake = { text = function(path) return 'fake ' .. path end }
return { read(fake, 'a'), embed.text 'queries/a.scm' }
";
    assert_eq!(*run_entry(source, &[], &[("queries/a.scm", "real")]).value(), json!(["fake a", "real"]));
}

#[test]
fn rejects_a_missing_asset_a_dynamic_path_and_an_unknown_method() {
    for (kind, rest, message) in [
        ("embed", "return embed.text('queries/missing.scm')", "cannot embed queries/missing.scm"),
        ("embed", "local path = 'queries/a.scm'\nreturn embed.text(path)", "needs a literal path"),
        (
            "embed",
            "return embed.bytes('queries/a.scm')",
            "virtual module 'embed' has no method bytes",
        ),
        ("build", "return build.arch", "my.vendor.nvl.build has no field arch"),
        (
            "build",
            "build.version = 'changed'\nreturn build",
            "cannot assign to my.vendor.nvl.build, a module of constants",
        ),
    ] {
        let source = format!("local {kind} = require 'my.vendor.nvl.{kind}'\n{rest}");
        Project::new(&[("entry.lua", &source)]).bundle_fails(&[], message);
    }
}

#[test]
fn installs_the_virtual_modules_that_the_manifest_lists_for_git_to_commit() {
    let project = myplug("return {}\n", &[]);
    project.install(&[]);
    for kind in ["build", "embed"] {
        assert!(project.has(&format!("lua/myplug/vendor/nvl/{kind}.lua")), "{kind}");
    }
    commits_development_files(&project);
    let mode = project.in_neovim("io.stdout:write(require('myplug.vendor.nvl.build').mode)");
    assert_eq!(mode, "development");
}

#[test]
fn generates_a_development_build_module_with_development_values() {
    let project = myplug(&build_facts("myplug"), &[]);
    project.install(&[]);
    let code = "local b = require 'myplug' io.stdout:write(b.mode, ' ', b.version, ' ', b.commit)";
    assert_eq!(project.in_neovim(code), "development dev dev");
}

#[test]
fn reports_restored_virtual_module_files_during_install() {
    let project = myplug("return {}\n", &[]);
    project.install(&[]);
    let install = || project.nvl(&["install"]).ok();
    assert_eq!(install(), "dependencies are up to date\n");

    project.remove("lua/myplug/vendor/nvl/build.lua");
    assert_eq!(install(), "restored virtual module build\n");

    project.remove("lua/myplug/vendor/nvl/build.lua");
    project.remove("lua/myplug/vendor/nvl/embed.lua");
    assert_eq!(install(), "restored virtual module build\nrestored virtual module embed\n");
}

#[test]
fn fails_under_frozen_while_a_virtual_module_file_is_missing() {
    let project = myplug("return {}\n", &[]);
    project.install(&[]);
    project.remove("lua/myplug/vendor/nvl/build.lua");
    project.nvl(&["install", "--frozen"]).fails("would rewrite lua/myplug/vendor/nvl/build.lua");
    assert!(!project.has("lua/myplug/vendor/nvl/build.lua"));
}

#[test]
fn generates_and_restores_a_development_module_during_install() {
    let source = "local embed = require 'myplug.vendor.nvl.embed'\nreturn { query = embed.text('queries/a.scm') }\n";
    let project = myplug(source, &[("queries/a.scm", "development contents\n")]);
    let embed = "lua/myplug/vendor/nvl/embed.lua";
    let query = || project.in_neovim("io.stdout:write(require('myplug').query)");
    project.install(&[]);
    assert!(project.has(embed));
    commits_development_files(&project);
    assert_eq!(query(), "development contents\n");
    let contents = json!({ "query": "development contents\n" });
    assert_eq!(project.lua("return require 'myplug'"), contents);
    project.write("run.lua", "package.path = './lua/?.lua;lua/?/init.lua' io.stdout:write(require('myplug').query)");
    if let Some(output) = run_in_lua51(&project.root, "run.lua", &[]) {
        assert_eq!(output, "development contents\n");
    }
    project.remove("run.lua");

    let report = project.nvl(&["bundle", "--out", &project.beside("myplug.lua"), "myplug"]).ok();
    let bundle = Bundle::from_report(&report);
    assert_eq!(bundle.modules, 1);
    assert_eq!(bundle.value(), json!({ "query": "development contents\n" }));

    project.remove(embed);
    project.install(&[]);
    assert!(project.has(embed));
    assert_eq!(query(), "development contents\n");
}

#[test]
fn installs_no_virtual_module_that_the_manifest_does_not_list() {
    let project = myplug("return {}\n", &[]);
    project.install(&[]);
    project.write("nvelope.json", r#"{ "name": "myplug", "virtual": ["build"] }"#);
    project.nvl(&["install", "--frozen"]).fails("lua/myplug/vendor/nvl/embed.lua");
    project.install(&[]);
    assert!(project.has("lua/myplug/vendor/nvl/build.lua"));
    assert!(!project.has("lua/myplug/vendor/nvl/embed.lua"));

    project.write("nvelope.json", r#"{ "name": "myplug" }"#);
    project.install(&[]);
    assert!(!project.has("lua/myplug/vendor/nvl"));
}

#[test]
fn keeps_the_list_of_virtual_modules_when_install_writes_the_manifest() {
    let project = myplug("return {}\n", &[]);
    project.install(&[]);
    assert_eq!(project.json("nvelope.json")["virtual"], json!(["build", "embed"]));
}

#[test]
fn refuses_a_virtual_module_that_does_not_exist() {
    let project = myplug("return {}\n", &[]);
    project.write("nvelope.json", r#"{ "name": "myplug", "virtual": ["build", "types"] }"#);
    let message = r#"nvelope.json: .virtual[2]: expected "build" or "embed", got "types""#;
    project.nvl(&["install"]).fails(message);
}

#[test]
fn says_how_to_get_a_virtual_module_that_the_manifest_does_not_list() {
    let project = myplug("local embed = require 'myplug.vendor.nvl.embed'\nreturn embed.text 'a'\n", &[("a", "a")]);
    project.write("nvelope.json", r#"{ "name": "myplug" }"#);
    let advice = r#"add "embed" to `virtual` in nvelope.json"#;
    contains(&project.nvl(&["check"]).stdout, advice);
    project.nvl(&["bundle", "--out", &project.beside("myplug.lua"), "myplug"]).fails(advice);
}

/// Vendors a dependency that embeds a file into `project`, and returns what it embeds.
fn embedded_by_dependency(project: &Project) -> Json {
    let dep = Remote::new();
    dep.commit(
        &[("lua/dep/init.lua", EMBEDS_IN_DEP), ("queries/q.scm", "from dependency\n")],
        Some("v1.0.0"),
    );
    project.install(&[&dep.at("v1.0.0"), "dep"]);
    project.lua("return require('myplug.vendor.dep').query")
}

#[test]
fn evaluates_a_dependency_virtual_module_during_install() {
    let project = Project::new(&[("lua/myplug/init.lua", "return {}\n")]);
    assert_eq!(embedded_by_dependency(&project), json!("from dependency\n"));
}

#[test]
fn evaluates_a_virtual_module_in_a_dependency_of_a_project_with_a_manifest() {
    assert_eq!(embedded_by_dependency(&myplug("return {}\n", &[])), json!("from dependency\n"));
}

#[test]
fn inlines_dependency_build_metadata_from_its_tag_during_install() {
    let dep = Remote::new();
    let commit = dep.commit(&[("lua/dep/init.lua", &build_facts("dep"))], Some("v1.0.0"));
    let project = myplug("return {}\n", &[]);
    project.install(&[&dep.at("v1.0.0")]);
    assert_eq!(
        project.lua("return require('myplug.vendor.dep').dep()"),
        json!({ "mode": "production", "version": "1.0.0", "commit": commit })
    );
}
