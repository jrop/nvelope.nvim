use super::*;
use nvelope::bundle::sha256;
use nvelope::files::all_files;
use std::collections::BTreeMap;

const VENDORED: &str = "lua/myplug/vendor/dep.lua";
const LOCK: &str = "nvelope.lock.json";
const MANIFEST: &str = "nvelope.json";

pub fn myplug() -> Project {
    Project::new(&[("lua/myplug/init.lua", "return {}\n")])
}

/// Commits a package whose only module returns `value`.
fn publish(remote: &Remote, name: &str, value: &str, tag: Option<&str>) -> String {
    remote.commit(&[(&format!("lua/{name}/init.lua"), &format!("return '{value}'\n"))], tag)
}

/// A dependency `dep` whose v1.0.0 returns `dep`.
fn dep() -> Remote {
    let remote = Remote::new();
    publish(&remote, "dep", "dep", Some("v1.0.0"));
    remote
}

/// A project with this dependency.
fn with_dep(dep: &Remote, options: &[&str]) -> Project {
    let project = myplug();
    project.install(&[options, &[&dep.at("v1.0.0")]].concat());
    project
}

impl Project {
    /// What the package `alias` returns, which is vendored without an entry.
    #[track_caller]
    fn vendored(&self, alias: &str) -> Json {
        self.lua(&format!("return require('myplug.vendor.{alias}').{alias}()"))
    }

    pub fn locked(&self, alias: &str) -> Json {
        self.json(LOCK)["dependencies"][alias].clone()
    }

    fn manifest(&self, dependencies: Json) {
        let manifest = json!({ "name": "myplug", "dependencies": dependencies });
        self.write(MANIFEST, &manifest.to_string());
    }
}

fn short(commit: &str) -> &str {
    &commit[..7]
}

// ----------------------------------------------------------------------------
// install <repo>
// ----------------------------------------------------------------------------

#[test]
fn silences_diagnostics_in_the_vendored_file_under_its_locked_hash() {
    let project = with_dep(&dep(), &[]);
    contains(&project.read(VENDORED), "---@diagnostic disable");
    assert_eq!(project.vendored("dep"), json!("dep"));
    assert_eq!(project.locked("dep")["files"][VENDORED], sha256(project.read(VENDORED).as_bytes()));
}

#[test]
fn vendors_a_dependency_built_from_its_tag() {
    let dep = Remote::new();
    let commit = dep.commit(
        &[
            ("lua/dep/init.lua", "return { util = require 'dep.util' }\n"),
            ("lua/dep/util.lua", "return 'dep-util'\n"),
        ],
        Some("v1.0.0"),
    );
    let project = with_dep(&dep, &[]);

    assert_eq!(project.vendored("dep"), json!({ "util": "dep-util" }));
    assert_eq!(
        project.json(MANIFEST),
        json!({ "name": "myplug", "dependencies": { "dep": dep.at("v1.0.0") } })
    );
    let paths = all_files(&project.root.join("lua/myplug/vendor"));
    let paths = paths.iter().map(|path| path.replace('\\', "/"));
    let paths = paths.filter(|path| path.ends_with(".lua") && !path.starts_with("nvl/"));
    let hashes: BTreeMap<String, String> = paths
        .map(|path| format!("lua/myplug/vendor/{path}"))
        .map(|path| (path.clone(), sha256(project.read(&path).as_bytes())))
        .collect();
    assert_eq!(hashes.len(), 4);
    let version = nvl(&["--version"]).ok();
    let entry = json!({
        "source": dep.url(),
        "ref": "v1.0.0",
        "kind": "tag",
        "commit": commit,
        "built_with": version.split(' ').nth(1).unwrap(),
        "storage": "fs",
        "files": hashes,
    });
    assert_eq!(project.json(LOCK), json!({ "lock_version": 1, "dependencies": { "dep": entry } }));
}

#[test]
fn ignores_the_build_settings_in_the_dependencys_own_manifest() {
    let dep = dep();
    let manifest = r#"{ "name": "other", "build": { "entry": "dep", "bin": true } }"#;
    dep.commit(&[(MANIFEST, manifest)], Some("v1.0.0"));
    let project = with_dep(&dep, &[]);
    assert!(!project.read(VENDORED).starts_with("#!"));
    assert_eq!(project.vendored("dep"), json!("dep"));
}

#[test]
fn expands_owner_and_repo_to_its_github_url() {
    let dep = Remote::of(Project::named("jrop/dep.nvim", &[]));
    publish(&dep, "dep", "dep", Some("v1.0.0"));
    let project = myplug();
    let mut command = project.nvl_command(&["install", "jrop/dep.nvim@v1.0.0"]);
    finish(github_at(&mut command, &dep.0.folder.0)).ok();

    assert_eq!(project.vendored("dep"), json!("dep"));
    assert_eq!(project.json(MANIFEST)["dependencies"]["dep"], "jrop/dep.nvim@v1.0.0");
    assert_eq!(project.locked("dep")["source"], "https://github.com/jrop/dep.nvim");
}

/// Installs `dep`, which has these tags, without a ref. Each tag returns its name.
fn installs_newest(tags: &[&str], newest: &str) {
    let dep = Remote::new();
    for tag in tags {
        publish(&dep, "dep", tag, Some(tag));
    }
    let project = myplug();
    project.install(&[&dep.url()]);
    assert_eq!(project.vendored("dep"), json!(newest));
    assert_eq!(project.json(MANIFEST)["dependencies"]["dep"], dep.at(newest));
}

#[test]
fn resolves_a_missing_tag_to_the_newest_stable_tag() {
    installs_newest(&["v0.2.0", "v0.10.0", "v0.11.0-rc1"], "v0.10.0");
}

#[test]
fn ignores_tags_that_only_contain_a_version() {
    installs_newest(&["v0.1.0", "artifact-v0.1.0", "artifact-v0.2.0"], "v0.1.0");
}

#[test]
fn follows_a_branch_named_after_the_at_sign() {
    let dep = Remote::new();
    let old = publish(&dep, "dep", "old", None);
    let project = myplug();
    project.install(&[&dep.at("main")]);
    let locked = project.locked("dep");
    assert_eq!((&locked["ref"], &locked["kind"]), (&json!("main"), &json!("branch")));
    assert_eq!(locked["commit"], old);

    let new = publish(&dep, "dep", "new", None);
    let stdout = project.nvl(&["update"]).ok();
    assert_eq!(stdout, format!("updated dep {} -> {}\n", short(&old), short(&new)));
    assert_eq!(project.vendored("dep"), json!("new"));
    assert_eq!(project.json(MANIFEST)["dependencies"]["dep"], dep.at("main"));
}

#[test]
fn pins_a_full_commit_named_after_the_at_sign() {
    let dep = Remote::new();
    let first = publish(&dep, "dep", "first", None);
    publish(&dep, "dep", "second", None);
    let project = myplug();
    project.install(&[&dep.at(&first)]);

    assert_eq!(project.vendored("dep"), json!("first"));
    let locked = project.locked("dep");
    assert_eq!((&locked["kind"], &locked["commit"]), (&json!("rev"), &json!(first)));
    assert_eq!(project.nvl(&["outdated"]).ok(), format!("dep is pinned to {}\n", short(&first)));
}

#[test]
fn prefers_the_tag_when_a_tag_and_a_branch_share_a_name() {
    let dep = Remote::new();
    publish(&dep, "dep", "tag", Some("same"));
    publish(&dep, "dep", "branch", None);
    git(&dep.0.root, &["branch", "-f", "same"]);
    let project = myplug();
    project.install(&[&dep.at("same")]);
    assert_eq!(project.vendored("dep"), json!("tag"));
    assert_eq!(project.locked("dep")["kind"], "tag");
}

#[test]
fn rejects_a_ref_that_is_neither_a_tag_nor_a_branch() {
    let dep = dep();
    let message = format!("nope is neither a tag nor a branch of {}", dep.url());
    myplug().nvl(&["install", &dep.at("nope")]).fails(&message);
}

#[test]
fn builds_with_the_entry_root_and_excludes_given_on_the_command_line() {
    let dep = Remote::new();
    let commit = dep.commit(
        &[
            ("src/dep/init.lua", "return { core = require 'dep.core' }\n"),
            ("src/dep/core.lua", "return 'core'\n"),
            ("src/dep/_test/core_spec.lua", "error 'bundled a test'\n"),
        ],
        Some("v1.0.0"),
    );
    let project = myplug();
    let options = ["dep.core", "--root", "src", "--exclude", "**/_test/**"];
    let stdout = project.nvl(&[&["install", &dep.at("v1.0.0")], &options[..]].concat()).ok();
    assert_eq!(stdout, "installed dep into lua/myplug/vendor/dep.lua\n");

    assert_eq!(project.lua("return require 'myplug.vendor.dep'"), json!("core"));
    assert_eq!(
        project.json(MANIFEST)["dependencies"]["dep"],
        json!({
            "repo": dep.url(),
            "ref": "v1.0.0",
            "entry": "dep.core",
            "root": "src",
            "exclude": ["**/_test/**"],
        })
    );
    let locked = project.locked("dep");
    assert_eq!(locked["commit"], commit);
    assert!(!locked["files"].to_string().contains("_test"), "{locked}");
    assert_eq!((&locked["entry"], &locked["root"]), (&json!("dep.core"), &json!("src")));
    assert_eq!(locked["exclude"], json!(["**/_test/**"]));

    // The recorded settings give the same bytes from the lock.
    let bytes = project.read(VENDORED);
    project.remove(VENDORED);
    project.install(&[]);
    assert_eq!(project.read(VENDORED), bytes);
}

#[test]
fn builds_with_the_settings_an_object_entry_records() {
    let dep = Remote::new();
    dep.commit(
        &[
            ("src/dep/init.lua", "return { core = require 'dep.core' }\n"),
            ("src/dep/core.lua", "return 'core'\n"),
        ],
        Some("v1.0.0"),
    );
    let project = myplug();
    let entry = json!({ "repo": dep.url(), "ref": "v1.0.0", "root": "src", "entry": "dep.core" });
    project.manifest(json!({ "dep": entry }));
    project.install(&[]);
    assert_eq!(project.lua("return require 'myplug.vendor.dep'"), json!("core"));
}

const NOT_IN_THE_LOCK: &str =
    "lua/myplug/vendor/dep.lua exists but is not in the lock; move it, pass --as, or pass --force";

#[test]
fn refuses_to_overwrite_a_vendored_file_that_install_did_not_create() {
    let project = myplug();
    project.write(VENDORED, "return 'mine'\n");
    project.nvl(&["install", &dep().at("v1.0.0")]).fails(NOT_IN_THE_LOCK);
    assert_eq!(project.read(VENDORED), "return 'mine'\n");
}

#[test]
fn overwrites_a_vendored_file_that_install_did_not_create_under_force() {
    let project = myplug();
    project.write(VENDORED, "return 'mine'\n");
    project.install(&[&dep().at("v1.0.0"), "--force"]);
    assert_eq!(project.vendored("dep"), json!("dep"));
    assert!(project.locked("dep").is_object());
}

#[test]
fn overwrites_a_vendored_file_the_lock_does_not_know_under_a_bare_force() {
    let dep = dep();
    let project = with_dep(&dep, &[]);
    project.remove(LOCK);
    project.write(VENDORED, "return 'mine'\n");
    project.nvl(&["install"]).fails(NOT_IN_THE_LOCK);
    project.install(&["--force"]);
    assert_eq!(project.vendored("dep"), json!("dep"));
    assert!(project.locked("dep").is_object());
}

// ----------------------------------------------------------------------------
// Dev dependencies
// ----------------------------------------------------------------------------

#[test]
fn records_a_dependency_installed_with_dev_under_dev_dependencies() {
    let dep = dep();
    let project = with_dep(&dep, &["--dev"]);
    assert_eq!(project.vendored("dep"), json!("dep"));
    assert_eq!(
        project.json(MANIFEST),
        json!({ "name": "myplug", "dependencies": {}, "dev_dependencies": { "dep": dep.at("v1.0.0") } })
    );
}

#[test]
fn moves_an_alias_installed_again_without_dev_back_to_dependencies() {
    let dep = dep();
    let project = with_dep(&dep, &["--dev"]);
    project.install(&[&dep.at("v1.0.0")]);
    let manifest = project.json(MANIFEST);
    assert_eq!(manifest["dependencies"]["dep"], dep.at("v1.0.0"));
    assert_eq!(manifest.get("dev_dependencies"), None);
}

#[test]
fn restores_a_missing_dev_dependency_without_moving_it() {
    let dep = dep();
    let project = with_dep(&dep, &["--dev"]);
    project.remove(VENDORED);
    assert_eq!(project.nvl(&["install"]).ok(), "restored dep\n");
    assert_eq!(project.vendored("dep"), json!("dep"));
    assert_eq!(project.json(MANIFEST)["dev_dependencies"]["dep"], dep.at("v1.0.0"));
}

#[test]
fn restores_a_missing_dev_dependency_at_its_locked_commit_whatever_output_the_lock_records() {
    let dep = dep();
    let project = with_dep(&dep, &["--dev"]);
    let built = project.json(LOCK);
    let mut other = built.clone();
    let entry = &mut other["dependencies"]["dep"];
    entry["built_with"] = json!("0.0.1");
    for (path, hash) in entry["files"].as_object_mut().unwrap() {
        *hash = json!("0".repeat(64));
        project.remove(path);
    }
    project.write(LOCK, &other.to_string());

    contains(&project.nvl(&["install", "--frozen"]).ok(), "restored dep");
    assert_eq!(project.json(LOCK), other);
    project.install(&[]);
    assert_eq!(project.json(LOCK), built);
}

#[test]
fn updates_a_dev_dependency_and_keeps_it_under_dev_dependencies() {
    let dep = dep();
    let project = with_dep(&dep, &["--dev"]);
    publish(&dep, "dep", "newer", Some("v1.1.0"));
    assert_eq!(project.nvl(&["outdated"]).ok(), "dep v1.0.0 -> v1.1.0\n");
    project.nvl(&["update"]).ok();
    assert_eq!(project.vendored("dep"), json!("newer"));
    assert_eq!(project.json(MANIFEST)["dev_dependencies"], json!({ "dep": dep.at("v1.1.0") }));
}

#[test]
fn removes_a_dev_dependency() {
    let project = with_dep(&dep(), &["--dev"]);
    project.nvl(&["remove", "dep"]).ok();
    assert!(!project.has(VENDORED));
    assert_eq!(project.json(MANIFEST).get("dev_dependencies"), None);
    assert_eq!(project.json(LOCK)["dependencies"], json!({}));
}

#[test]
fn leaves_a_dependencys_own_dev_dependencies_out() {
    let tool = Remote::new();
    publish(&tool, "tool", "tool", Some("v1.0.0"));
    let library = Project::new(&[("lua/dep/init.lua", "return 'dep'\n")]);
    library.install(&["--dev", &tool.at("v1.0.0")]);
    let dep = Remote::of(library);
    dep.commit(&[], Some("v1.0.0"));

    let project = with_dep(&dep, &[]);
    assert_eq!(project.vendored("dep"), json!("dep"));
    let locked = project.locked("dep");
    assert_eq!(locked.get("dependencies"), None);
    assert!(!locked["files"].to_string().contains("tool"), "{locked}");
}

// ----------------------------------------------------------------------------
// install without a repository
// ----------------------------------------------------------------------------

#[test]
fn rebuilds_a_missing_vendored_file_from_its_locked_commit() {
    let dep = dep();
    let project = with_dep(&dep, &[]);
    let original = project.read(VENDORED);

    publish(&dep, "dep", "moved", Some("v1.0.0"));
    project.remove(VENDORED);
    project.install(&[]);
    assert_eq!(project.read(VENDORED), original);
    assert_eq!(project.vendored("dep"), json!("dep"));
}

#[test]
fn rebuilds_a_dependency_that_an_older_release_vendored_as_one_bundle() {
    let dep = Remote::new();
    let commit = publish(&dep, "dep", "dep", Some("v1.0.0"));
    let bundle = "return { dep = function() return 'old' end }\n";
    let manifest = json!({ "storage": "bundle", "dependencies": { "dep": dep.at("v1.0.0") } });
    let entry = json!({
        "source": dep.url(),
        "ref": "v1.0.0",
        "kind": "tag",
        "commit": commit,
        "built_with": "0.7.2",
        "sha256": sha256(bundle.as_bytes()),
    });
    let project = myplug();
    project.write(VENDORED, bundle);
    project.write(MANIFEST, &manifest.to_string());
    project.write(LOCK, &json!({ "lock_version": 1, "dependencies": { "dep": entry } }).to_string());

    project.install(&[]);
    assert_eq!(project.vendored("dep"), json!("dep"));
    let locked = project.locked("dep");
    assert_eq!(locked.get("sha256"), None);
    assert!(locked["files"][VENDORED].is_string());
}

#[test]
fn resolves_an_entry_whose_manifest_tag_was_edited() {
    let dep = dep();
    publish(&dep, "dep", "newer", Some("v2.0.0"));
    let project = with_dep(&dep, &[]);
    project.manifest(json!({ "dep": dep.at("v2.0.0") }));
    project.install(&[]);
    assert_eq!(project.vendored("dep"), json!("newer"));
    assert_eq!(project.locked("dep")["ref"], "v2.0.0");
}

#[test]
fn rebuilds_a_dependency_whose_repository_changed_under_the_same_tag() {
    let fork = Remote::new();
    publish(&fork, "dep", "fork", Some("v1.0.0"));
    let project = with_dep(&dep(), &[]);
    project.manifest(json!({ "dep": fork.at("v1.0.0") }));
    project.install(&[]);
    assert_eq!(project.vendored("dep"), json!("fork"));
}

#[test]
fn rebuilds_a_dependency_whose_settings_changed_under_the_same_tag() {
    let dep = Remote::new();
    dep.commit(&[("lua/a.lua", "return 'a'\n"), ("lua/b.lua", "return 'b'\n")], Some("v1.0.0"));
    let project = myplug();
    for entry in ["a", "b"] {
        project.manifest(json!({ "dep": { "repo": dep.url(), "ref": "v1.0.0", "entry": entry } }));
        project.install(&[]);
        assert_eq!(project.lua("return (require 'myplug.vendor.dep')"), json!(entry));
    }
}

#[test]
fn needs_no_network_when_every_vendored_file_matches_the_lock() {
    let project = with_dep(&dep(), &[]);
    // The repository is gone here.
    assert_eq!(project.nvl(&["install"]).ok(), "dependencies are up to date\n");
}

#[test]
fn fails_under_frozen_instead_of_changing_anything() {
    let project = with_dep(&dep(), &[]);
    project.install(&["--frozen"]);
    project.write(VENDORED, "return 'edited'\n");
    let lock = project.read(LOCK);
    project.nvl(&["install", "--frozen"]).fails("would restore dep");
    assert_eq!(project.read(VENDORED), "return 'edited'\n");
    assert_eq!(project.read(LOCK), lock);
}

#[test]
fn removes_a_vendored_file_whose_dependency_left_the_manifest() {
    let (keep, gone) = (Remote::new(), Remote::new());
    publish(&keep, "keep", "keep", Some("v1.0.0"));
    publish(&gone, "gone", "gone", Some("v1.0.0"));
    let project = myplug();
    project.write("lua/myplug/vendor/handwritten.lua", "return 'mine'\n");
    project.install(&[&keep.at("v1.0.0")]);
    project.install(&[&gone.at("v1.0.0")]);
    assert!(project.has("lua/myplug/vendor/gone.lua"));

    project.manifest(json!({ "keep": keep.at("v1.0.0") }));
    project.install(&[]);
    assert!(project.has("lua/myplug/vendor/keep.lua"));
    assert!(!project.has("lua/myplug/vendor/gone.lua"));
    assert!(!project.has("lua/myplug/vendor/handwritten.lua"));
    let locked = project.json(LOCK);
    assert_eq!(locked["dependencies"].as_object().unwrap().keys().collect::<Vec<_>>(), ["keep"]);
}

#[test]
fn fails_under_frozen_while_vendor_holds_a_file_that_install_did_not_write() {
    let project = with_dep(&dep(), &[]);
    let stray = "lua/myplug/vendor/old/dep.lua";
    project.write(stray, "return 'old'\n");
    project.nvl(&["install", "--frozen"]).fails("would delete lua/myplug/vendor/old/dep.lua");
    assert!(project.has(stray));

    project.install(&[]);
    assert!(!project.has("lua/myplug/vendor/old"));
    assert!(project.has(VENDORED));
}

// ----------------------------------------------------------------------------
// install during a merge conflict
// ----------------------------------------------------------------------------

/// Merges as git does, and leaves conflict markers in the `diff3` style, which also holds the
/// base.
fn merge(base: &str, ours: &str, theirs: &str) -> String {
    let folder = Project::new(&[("base", base), ("ours", ours), ("theirs", theirs)]);
    let arguments = ["merge-file", "--diff3", "-p", "ours", "base", "theirs"];
    let merged = finish(Command::new("git").current_dir(&folder.root).args(arguments)).stdout;
    contains(&merged, "<<<<<<<");
    merged
}

/// A project whose lock has conflicts. One side moved `a` to v2.0.0. The other side moved it
/// to v3.0.0 and added `b`, and the vendored files are of that side. The manifest has `b`, and
/// `a` at `a_ref`. Returns it with the repositories, which an install reads again.
fn conflicted(a_ref: &str) -> (Project, [Remote; 2]) {
    let (a, b) = (Remote::new(), Remote::new());
    for (value, tag) in [("a1", "v1.0.0"), ("a2", "v2.0.0"), ("a3", "v3.0.0")] {
        publish(&a, "a", value, Some(tag));
    }
    publish(&b, "b", "b1", Some("v1.0.0"));
    let project = myplug();
    let lock_with = |specs: &[String]| {
        for spec in specs {
            project.install(&[spec]);
        }
        project.read(LOCK)
    };
    let base = lock_with(&[a.at("v1.0.0")]);
    let ours = lock_with(&[a.at("v2.0.0")]);
    let theirs = lock_with(&[a.at("v3.0.0"), b.at("v1.0.0")]);
    project.write(LOCK, &merge(&base, &ours, &theirs));
    project.manifest(json!({ "a": a.at(a_ref), "b": b.at("v1.0.0") }));
    (project, [a, b])
}

#[test]
fn keeps_the_side_of_each_entry_that_matches_the_manifest() {
    let (project, _remotes) = conflicted("v2.0.0");
    assert_eq!(project.nvl(&["install"]).ok(), "restored a\n");
    assert_eq!(project.vendored("a"), json!("a2"));
    assert_eq!(project.vendored("b"), json!("b1"));
    assert_eq!(project.locked("a")["ref"], "v2.0.0");
    assert_eq!(project.locked("b")["ref"], "v1.0.0");
}

#[test]
fn deletes_the_files_that_only_the_other_side_vendored() {
    let (project, _remotes) = conflicted("v2.0.0");
    project.install(&[]);
    let vendor = project.root.join("lua/myplug/vendor");
    let paths = all_files(&vendor);
    let sources: String = paths.iter().map(|path| read(vendor.join(path).to_str().unwrap())).collect();
    contains(&sources, "'a2'");
    assert!(!sources.contains("'a3'"));
}

#[test]
fn fails_under_frozen_on_conflicts_even_when_every_vendored_file_matches() {
    let (project, _remotes) = conflicted("v3.0.0");
    let lock = project.read(LOCK);
    project
        .nvl(&["install", "--frozen"])
        .fails("install --frozen: would rewrite nvelope.lock.json, which has merge conflicts");
    assert_eq!(project.read(LOCK), lock);
}

#[test]
fn refuses_a_manifest_with_merge_conflicts_which_only_its_author_can_merge() {
    let project = myplug();
    project.write(
        MANIFEST,
        "\
{
<<<<<<< ours
  \"dependencies\": { \"a\": \"jrop/a.nvim@v2.0.0\" }
=======
  \"dependencies\": { \"a\": \"jrop/a.nvim@v3.0.0\" }
>>>>>>> theirs
}
",
    );
    project.nvl(&["install"]).fails("nvelope.json has merge conflicts; resolve them first");
}

// ----------------------------------------------------------------------------
// remove, update, outdated
// ----------------------------------------------------------------------------

#[test]
fn deletes_the_vendored_file_and_both_entries() {
    let project = with_dep(&dep(), &[]);
    project.nvl(&["remove", "dep"]).ok();
    assert!(!project.has(VENDORED));
    assert_eq!(project.json(MANIFEST)["dependencies"], json!({}));
    assert_eq!(project.json(LOCK)["dependencies"], json!({}));
}

#[test]
fn rejects_an_alias_that_is_not_a_dependency() {
    Project::new(&[]).nvl(&["remove", "nope"]).fails("nope is not a dependency");
}

#[test]
fn moves_a_tagged_dependency_to_its_newest_stable_tag() {
    let dep = dep();
    publish(&dep, "dep", "newer", Some("v1.1.0"));
    let project = with_dep(&dep, &[]);
    assert_eq!(project.nvl(&["update"]).ok(), "updated dep v1.0.0 -> v1.1.0\n");
    assert_eq!(project.vendored("dep"), json!("newer"));
    assert_eq!(project.json(MANIFEST)["dependencies"]["dep"], dep.at("v1.1.0"));
}

#[test]
fn moves_a_branch_to_its_new_head_and_leaves_a_rev_alone() {
    let (tracked, pinned) = (Remote::new(), Remote::new());
    let old = publish(&tracked, "tracked", "old", None);
    let rev = publish(&pinned, "pinned", "pinned", None);
    let project = myplug();
    project.manifest(json!({ "tracked": tracked.at("main"), "pinned": pinned.at(&rev) }));
    project.install(&[]);
    let new = publish(&tracked, "tracked", "new", None);
    publish(&pinned, "pinned", "later", None);

    let stdout = project.nvl(&["update"]).ok();
    assert_eq!(stdout, format!("updated tracked {} -> {}\n", short(&old), short(&new)));
    assert_eq!(project.vendored("tracked"), json!("new"));
    assert_eq!(project.vendored("pinned"), json!("pinned"));
}

#[test]
fn lists_newer_tags_and_branch_heads_without_changing_anything() {
    let (tagged, tracked, pinned) = (Remote::new(), Remote::new(), Remote::new());
    publish(&tagged, "tagged", "1", Some("v0.1.0"));
    publish(&tagged, "tagged", "2", Some("v0.2.0"));
    let old = publish(&tracked, "tracked", "1", None);
    let rev = publish(&pinned, "pinned", "1", None);
    let project = myplug();
    project.manifest(json!({
        "tagged": tagged.at("v0.1.0"),
        "tracked": tracked.at("main"),
        "pinned": pinned.at(&rev),
    }));
    project.install(&[]);
    let new = publish(&tracked, "tracked", "2", None);
    let manifest = project.read(MANIFEST);

    assert_eq!(
        project.nvl(&["outdated"]).ok(),
        format!(
            "pinned is pinned to {}\ntagged v0.1.0 -> v0.2.0\ntracked {} -> {}\n",
            short(&rev),
            short(&old),
            short(&new)
        )
    );
    assert_eq!(project.read(MANIFEST), manifest);
}

// ----------------------------------------------------------------------------
// ls
// ----------------------------------------------------------------------------

/// A repository whose package `name` vendors `dependency` and commits its files.
fn library(name: &str, dependency: Option<(&str, &Remote)>) -> Remote {
    let project = Project::new(&[(&format!("lua/{name}/init.lua"), "return {}\n")]);
    if let Some((alias, remote)) = dependency {
        project.install(&[&remote.at("v1.0.0"), alias]);
    }
    let remote = Remote::of(project);
    remote.commit(&[], Some("v1.0.0"));
    remote
}

#[test]
fn prints_the_dependencies_that_each_dependency_vendors_from_the_lock() {
    let leaf = library("leaf", None);
    let mid = library("mid", Some(("leaf", &leaf)));
    let outer = library("outer", Some(("mid", &mid)));
    let project = myplug();
    project.install(&[&outer.at("v1.0.0"), "outer"]);
    assert_eq!(
        project.nvl(&["ls"]).ok(),
        "myplug\n└── outer@v1.0.0\n    └── mid@v1.0.0\n        └── leaf@v1.0.0\n"
    );
}

#[test]
fn labels_a_dependency_whose_files_another_dependency_already_holds() {
    let shared = library("shared", None);
    let outer = library("outer", Some(("shared", &shared)));
    let project = myplug();
    project.install(&[&outer.at("v1.0.0"), "outer"]);
    project.install(&[&shared.at("v1.0.0"), "shared"]);
    assert_eq!(
        project.nvl(&["ls"]).ok(),
        "myplug\n├── outer@v1.0.0\n│   └── shared@v1.0.0\n└── shared@v1.0.0 deduped\n"
    );
}

#[test]
fn labels_a_dependency_that_install_has_yet_to_restore_as_in_a_fresh_clone() {
    let project = myplug();
    project.install(&["--dev", &library("tool", None).at("v1.0.0"), "tool"]);
    project.remove("lua/myplug/vendor/tool.lua");
    assert_eq!(project.nvl(&["ls"]).ok(), "myplug\n└── tool@v1.0.0 (not installed)\n");
}
