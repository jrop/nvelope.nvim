//! `nvl publish`, from the outside: each test publishes a small project from its branch `src`.
use super::*;

/// A project on the branch `src`, whose branch `main` has the release v0.1.0 of the old way:
/// a tag on the source itself.
fn project(files: &[(&str, &str)]) -> Remote {
    let project = Project::new(&[
        ("nvelope.json", r#"{ "name": "myplug", "publish": {} }"#),
        (".gitignore", "/lua/myplug/types.lua\n"),
        ("lua/myplug/init.lua", "return { version = 1 }\n"),
    ]);
    let source = Remote::of(project);
    git(&source.0.root, &["config", "user.name", "t"]);
    git(&source.0.root, &["config", "user.email", "t@t"]);
    source.commit(files, Some("v0.1.0"));
    source.git(&["switch", "-q", "-c", "src"]);
    source
}

impl Remote {
    fn git(&self, arguments: &[&str]) -> String {
        git(&self.0.root, arguments)
    }

    #[track_caller]
    fn publish(&self, arguments: &[&str]) -> String {
        self.0.nvl(&[&["publish", "--yes"], arguments].concat()).ok()
    }

    /// The files of a commit.
    fn files(&self, reference: &str) -> Vec<String> {
        self.git(&["ls-tree", "-r", "--name-only", reference]).lines().map(str::to_string).collect()
    }

    fn show(&self, reference: &str, path: &str) -> String {
        self.git(&["show", &format!("{reference}:{path}")])
    }

    /// The version that each commit of a line has, the newest first.
    fn line(&self, name: &str) -> Vec<String> {
        let log = self.git(&["log", "--first-parent", "--format=%s", &format!("refs/heads/{name}")]);
        log.lines().map(str::to_string).collect()
    }
}

// ----------------------------------------------------------------------------
// What a release holds
// ----------------------------------------------------------------------------

#[test]
fn commits_the_project_as_plain_lua_and_leaves_the_working_directory_alone() {
    let source = project(&[
        ("lua/myplug/init.lua", "local M = {}\nfunction M.width(o) return o?.ui?.width ?? 80 end\nreturn M\n"),
        ("plugin/myplug.lua", "const x = 1\nvim.g.x = x\n"),
        ("spec/a_spec.lua", "return 1\n"),
        (".github/workflows/ci.yaml", "on: push\n"),
        ("README.md", "# myplug\n"),
    ]);
    let head = source.git(&["rev-parse", "HEAD"]);
    let out = source.publish(&["v0.2.0"]);
    contains(&out, "send it with: git push origin main v0.2.0 src/v0.2.0");
    assert_eq!(source.files("main"), ["README.md", "lua/myplug/init.lua", "nvelope.json", "plugin/myplug.lua"]);
    assert_eq!(source.show("main", "plugin/myplug.lua"), "local x = 1\nvim.g.x = x");
    source.0.write("published.lua", &source.show("main", "lua/myplug/init.lua"));
    let code = "local M = (...)() return { M.width { ui = { width = 5 } }, M.width {}, M.width() }";
    assert_eq!(ask(&lua(), &source.0.path("published.lua"), code), json!([5, 80, 80]));
    source.0.remove("published.lua");

    assert_eq!(source.git(&["status", "--porcelain"]), "");
    assert_eq!(source.git(&["branch", "--show-current"]), "src");
    assert_eq!(source.git(&["rev-parse", "v0.2.0^{commit}"]), source.git(&["rev-parse", "main"]));
    assert_eq!(source.git(&["rev-parse", "src/v0.2.0", "HEAD"]), format!("{head}\n{head}"));
}

#[test]
fn ships_the_runtime_dependencies_the_built_files_and_the_real_version_which_the_source_leaves_out() {
    let (dep, tool) = (vendored::package("dep"), vendored::package("tool"));
    let source = project(&[("lua/myplug/types.build.lua", "return { built = true }")]);
    source.0.write("nvelope.json", r#"{ "name": "myplug", "publish": {}, "virtual": ["build"] }"#);
    source.0.install(&[&dep.at("v1.0.0"), "dep"]);
    source.0.install(&[&tool.at("v1.0.0"), "tool", "--dev"]);
    source.0.nvl(&["build"]).ok();
    source.commit(&[], None);
    assert!(!source.files("HEAD").iter().any(|path| path.contains("vendor") || path.ends_with("types.lua")));

    source.publish(&["v0.2.0"]);
    let files = source.files("main");
    let has = |path: &str| files.iter().any(|file| file.contains(path));
    assert!(has("vendor/dep.lua") && has("/util.lua"), "{files:?}");
    assert!(!has("tool") && !has(".gitignore") && !has("types.build.lua"), "{files:?}");
    contains(&source.show("main", "lua/myplug/types.lua"), "built = true");
    let build = source.show("main", "lua/myplug/vendor/nvl/build.lua");
    contains(&build, "\"0.2.0\"");
    contains(&build, "\"production\"");
    contains(&build, &source.git(&["rev-parse", "src"]));
}

#[test]
fn gives_a_project_that_installs_the_release_what_the_source_does() {
    let source = project(&[("lua/myplug/init.lua", "return { n = nil ?? 3, dep = require 'myplug.vendor.dep' }\n")]);
    let dep = vendored::package("dep");
    source.0.install(&[&dep.at("v1.0.0"), "dep"]);
    source.commit(&[], None);
    source.publish(&["v0.2.0"]);
    let user = Project::new(&[("nvelope.json", r#"{ "name": "app" }"#), ("lua/app/init.lua", "return {}\n")]);
    // The newest version is the release. The tag of its source does not count.
    user.install(&[&source.url(), "myplug"]);
    assert_eq!(user.json("nvelope.json")["dependencies"]["myplug"]["ref"], "v0.2.0");
    assert_eq!(user.lua("local m = require 'app.vendor.myplug' return { m.n, type(m.dep) }"), json!([3, "table"]));
}

#[test]
fn leaves_out_what_the_settings_exclude() {
    let source = project(&[
        ("nvelope.json", r#"{ "name": "myplug", "publish": { "exclude": ["screenshots/**"] } }"#),
        ("screenshots/a.png", "png"),
        ("README.md", "# myplug\n"),
    ]);
    source.publish(&["v0.2.0"]);
    assert_eq!(source.files("main"), ["README.md", "lua/myplug/init.lua", "nvelope.json"]);
}

#[test]
fn rejects_a_setting_that_it_does_not_know() {
    let source = project(&[("nvelope.json", r#"{ "name": "myplug", "publish": { "excludes": [] } }"#)]);
    source.0.nvl(&["publish", "v0.2.0"]).fails("nvelope.json");
}

#[test]
#[cfg(unix)]
fn keeps_an_executable_file_executable_and_a_link_a_link() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let source = project(&[("bin/tool", "#!/bin/sh\n")]);
    std::fs::set_permissions(source.0.path("bin/tool"), std::fs::Permissions::from_mode(0o755)).unwrap();
    symlink("tool", source.0.path("bin/alias")).unwrap();
    source.commit(&[], None);
    source.publish(&["v0.2.0"]);
    let tree = source.git(&["ls-tree", "-r", "main", "bin/"]);
    let modes: Vec<&str> = tree.lines().map(|line| &line[..6]).collect();
    assert_eq!(modes, ["120000", "100755"]);
    assert_eq!(source.show("main", "bin/alias"), "tool");
}

#[test]
fn ships_the_files_as_they_are_and_says_which_changes_are_not_committed() {
    let source = project(&[("lua/myplug/old.lua", "return 0\n")]);
    source.0.write("lua/myplug/init.lua", "return { version = 2 }\n");
    source.0.write("lua/myplug/new.lua", "return 1\n");
    source.0.remove("lua/myplug/old.lua");
    let out = source.publish(&["v0.2.0"]);
    contains(&out, "with uncommitted changes in 2 files");
    contains(&out, "git does not track these, so they do not ship: lua/myplug/new.lua");
    assert_eq!(source.show("main", "lua/myplug/init.lua"), "return { version = 2 }");
    assert_eq!(source.files("main"), ["lua/myplug/init.lua", "nvelope.json"]);
    contains(&source.git(&["log", "-1", "--format=%b", "main"]), "with uncommitted changes in 2 files");
}

#[test]
fn ships_a_linked_dependency_with_a_warning() {
    let source = project(&[]);
    let dep = vendored::package("dep");
    source.0.install(&[&dep.at("v1.0.0"), "dep"]);
    source.commit(&[(".gitignore", "nvelope.local.json\n")], None);
    dep.0.write("lua/dep/init.lua", "return { linked = true }\n");
    source.0.nvl(&["link", "dep", &dep.relative()]).ok();
    contains(&source.publish(&["v0.2.0"]), "nvelope.local.json overrides dep, and those files ship");
    contains(&source.git(&["grep", "linked = true", "main"]), "vendor/");
    contains(&source.git(&["log", "-1", "--format=%b", "main"]), "Overridden: dep");
}

// ----------------------------------------------------------------------------
// Lines
// ----------------------------------------------------------------------------

#[test]
fn puts_the_newest_version_on_main_and_a_fix_of_an_older_one_on_a_line_of_its_own() {
    let source = project(&[]);
    source.publish(&["v0.2.0"]);
    source.commit(&[("lua/myplug/init.lua", "return { version = 3 }\n")], None);
    source.publish(&["v0.3.0"]);
    assert_eq!(source.line("main"), ["v0.3.0", "v0.2.0", "v0.1.0"]);

    source.git(&["switch", "-q", "-c", "src-0.2", "src/v0.2.0"]);
    source.commit(&[("lua/myplug/init.lua", "return { version = 2.1 }\n")], None);
    let main = source.git(&["rev-parse", "main"]);
    contains(&source.publish(&["v0.2.1"]), "v0.2 (new, from v0.2.0)");
    contains(&source.publish(&["v0.2.2"]), "v0.2 (after v0.2.1)");
    assert_eq!(source.line("v0.2"), ["v0.2.2", "v0.2.1", "v0.2.0", "v0.1.0"]);
    assert_eq!(source.show("v0.2.1", "lua/myplug/init.lua"), "return { version = 2.1 }");
    assert_eq!(source.git(&["rev-parse", "main"]), main);
}

#[test]
fn starts_main_when_the_project_has_no_release_yet() {
    let project = Project::new(&[("nvelope.json", r#"{ "name": "myplug" }"#), ("lua/myplug/init.lua", "return {}\n")]);
    let source = Remote::of(project);
    git(&source.0.root, &["config", "user.name", "t"]);
    git(&source.0.root, &["config", "user.email", "t@t"]);
    source.git(&["switch", "-q", "-c", "src"]);
    source.commit(&[], None);
    contains(&source.publish(&["v0.1.0"]), "main (new)");
    assert_eq!(source.line("main"), ["v0.1.0"]);
}

#[test]
fn puts_the_newest_version_on_the_branch_that_the_settings_name() {
    let source = project(&[]);
    source.git(&["branch", "-m", "main", "master"]);
    source.0.nvl(&["publish", "--yes", "v0.2.0"]).fails("there are releases, but no branch main");
    source.commit(&[("nvelope.json", r#"{ "name": "myplug", "publish": { "line": "master" } }"#)], None);
    contains(&source.publish(&["v0.2.0"]), "git push origin master v0.2.0 src/v0.2.0");
    assert_eq!(source.line("master"), ["v0.2.0", "v0.1.0"]);
}

#[test]
fn puts_a_pre_release_and_a_preview_only_on_a_line_that_the_user_names() {
    let source = project(&[]);
    source.0.nvl(&["publish", "v1.0.0-beta.1"]).fails("v1.0.0-beta.1 is a pre-release, so name its line");
    source.0.nvl(&["publish"]).fails("missing version");
    contains(&source.publish(&["v1.0.0-beta.1", "--line", "next"]), "next (new, from main)");
    source.commit(&[("lua/myplug/init.lua", "return { version = 9 }\n")], None);
    let tags = source.git(&["tag"]);
    contains(&source.publish(&["--line", "next"]), "git push origin next\n");
    assert_eq!(source.git(&["tag"]), tags);
    assert_eq!(source.line("next"), ["next", "v1.0.0-beta.1", "v0.1.0"]);
    assert_eq!(source.line("main"), ["v0.1.0"]);
    source.0.nvl(&["publish", "--yes", "--line", "next"]).fails("nothing to publish");
    contains(&source.publish(&["v1.0.0"]), "main (after v0.1.0)");
}

#[test]
fn follows_the_branch_of_the_remote_in_a_clone_that_has_no_main() {
    let source = project(&[]);
    source.publish(&["v0.2.0"]);
    let clone = Project::new(&[]);
    git(&clone.root, &["clone", "-q", "-b", "src", &source.url(), "."]);
    for (key, value) in [("user.name", "t"), ("user.email", "t@t")] {
        git(&clone.root, &["config", key, value]);
    }
    contains(&clone.nvl(&["publish", "--yes", "v0.3.0"]).ok(), "main (after v0.2.0)");
    let clone = Remote(clone);
    assert_eq!(clone.line("main"), ["v0.3.0", "v0.2.0", "v0.1.0"]);

    // Someone else publishes, so this clone and the remote now disagree.
    source.publish(&["v0.4.0"]);
    clone.git(&["fetch", "-q", "--tags"]);
    clone.0.nvl(&["publish", "--yes", "v0.5.0"]).fails("main and origin/main each have commits that the other lacks");
}

// ----------------------------------------------------------------------------
// The message
// ----------------------------------------------------------------------------

#[test]
fn drafts_the_message_from_the_commits_of_the_source_since_the_last_release() {
    let source = project(&[]);
    source.git(&["commit", "-q", "--allow-empty", "-m", "Add a thing"]);
    source.publish(&["v0.2.0"]);
    source.git(&["commit", "-q", "--allow-empty", "-m", "Fix the thing"]);
    source.git(&["commit", "-q", "--allow-empty", "-m", "Fix #2"]);
    source.publish(&["v0.3.0"]);
    let head = source.git(&["rev-parse", "HEAD"]);
    let message = |version: &str| source.git(&["log", "-1", "--format=%B", version]);
    contains(&message("v0.2.0"), "v0.2.0\n\n- Add a thing\n\nSource: ");
    assert_eq!(message("v0.3.0"), format!("v0.3.0\n\n- Fix #2\n- Fix the thing\n\nSource: {head}"));
}

/// Publishes v0.2.0 with an answer on stdin, and the shell command `editor` as the editor.
#[cfg(unix)]
fn publish_with(source: &Remote, answer: &str, editor: &str) -> Output {
    finish_with(source.0.nvl_command(&["publish", "v0.2.0"]).env("GIT_EDITOR", editor), answer)
}

#[test]
#[cfg(unix)]
fn asks_first_and_takes_the_message_from_the_editor() {
    let source = project(&[]);
    let nothing_is_published = |out: &str, why: &str| {
        contains(out, why);
        assert_eq!(source.git(&["tag"]), "v0.1.0");
        assert_eq!(source.line("main"), ["v0.1.0"]);
    };
    nothing_is_published(&publish_with(&source, "n\n", "false").ok(), "Publish? [y/N] nothing is published");
    let silent = publish_with(&source, "", "false");
    silent.fails("pass --yes to publish without the question");
    nothing_is_published(&silent.stdout, "");
    publish_with(&source, "y\n", "false").fails("the editor failed");
    nothing_is_published(&publish_with(&source, "y\n", "echo '# no' >").ok(), "the message is empty");
    publish_with(&source, "y\n", "echo 'Better words' >>").ok();
    let message = source.git(&["log", "-1", "--format=%B", "main"]);
    contains(&message, "v0.2.0\n");
    contains(&message, "Better words\n\nSource: ");
    assert!(!message.contains('#'), "{message}");
}

#[test]
fn shows_the_plan_and_changes_no_reference_in_a_dry_run() {
    let source = project(&[]);
    let before = source.git(&["for-each-ref"]);
    contains(&source.0.nvl(&["publish", "v0.2.0", "--dry-run"]).ok(), "main (after v0.1.0)");
    assert_eq!(source.git(&["for-each-ref"]), before);
}

// ----------------------------------------------------------------------------
// Refusals
// ----------------------------------------------------------------------------

#[test]
fn refuses_a_version_that_exists_or_that_the_line_is_past() {
    let source = project(&[]);
    source.publish(&["v0.2.0"]);
    let fails = |arguments: &[&str], message: &str| {
        source.0.nvl(&[&["publish", "--yes"], arguments].concat()).fails(message);
    };
    fails(&["v0.2.0"], "v0.2.0 exists already");
    fails(&["0.2.0"], "v0.2.0 exists already");
    fails(&["v0.1.1", "--line", "main"], "v0.1.1 is older than v0.2.0, which main already has");
    fails(&["newest"], "newest is not a version");
}

#[test]
fn refuses_to_write_the_branch_that_is_checked_out() {
    let source = project(&[]);
    source.git(&["switch", "-q", "main"]);
    source.0.nvl(&["publish", "--yes", "v0.2.0"]).fails("git switch -c src");
}

#[test]
fn refuses_code_that_lua_5_1_cannot_express_and_names_its_place() {
    let source = project(&[("lua/myplug/a.lua", "do goto done end\n::done::\n")]);
    source.0.nvl(&["publish", "--yes", "v0.2.0"]).fails("lua/myplug/a.lua: cannot compile: 1:4: Lua 5.1 has no goto");
}

#[test]
fn refuses_vendored_files_that_do_not_match_the_lock() {
    let source = project(&[]);
    source.0.install(&[&vendored::package("dep").at("v1.0.0"), "dep"]);
    source.commit(&[], None);
    source.0.write("lua/myplug/vendor/dep.lua", "return 'by hand'\n");
    source.0.nvl(&["publish", "--yes", "v0.2.0"]).fails("run `nvl install`");
}
