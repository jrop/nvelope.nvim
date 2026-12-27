//! `remove` reads the manifest and the lock before it looks at its argument, so it checks them
//! without git and without the network.
use super::*;

fn remove(path: &str, text: &str) -> Output {
    Project::new(&[(path, text)]).nvl(&["remove", "dep"])
}

fn remove_with_entry(entry: Json) -> Output {
    remove("nvelope.json", &json!({ "dependencies": { "dep": entry } }).to_string())
}

fn lock(version: u32, kind: &str) -> String {
    let entry = json!({
        "source": "https://example.com/dep",
        "ref": "v1.0.0",
        "kind": kind,
        "commit": "a".repeat(40),
        "built_with": "0.1.0",
        "files": { "lua/myplug/vendor/dep.lua": "b".repeat(64) },
    });
    json!({ "lock_version": version, "dependencies": { "dep": entry } }).to_string()
}

#[test]
fn rejects_a_manifest_that_is_not_json() {
    remove("nvelope.json", "{").fails("nvelope.json is not valid JSON");
}

#[test]
fn rejects_a_manifest_that_is_not_an_object() {
    remove("nvelope.json", "\"x\"").fails("nvelope.json: expected nvelope.deps.Manifest, got \"x\"");
}

#[test]
fn rejects_an_object_entry_without_a_repo() {
    remove_with_entry(json!({ "ref": "v1" }))
        .fails("nvelope.json: .dependencies.dep.repo: expected string, got nil");
}

#[test]
fn rejects_an_unknown_field_in_an_object_entry() {
    remove_with_entry(json!({ "repo": "me/dep", "reop": "x" }))
        .fails("nvelope.json: .dependencies.dep.reop: unexpected key");
}

#[test]
fn reports_only_the_object_form_for_a_bad_object_entry() {
    let output = remove_with_entry(json!({ "repo": "me/dep", "exclude": "x" }));
    output.fails("nvelope.json: .dependencies.dep.exclude: expected string[], got \"x\"");
    assert!(!output.stderr.contains("alt"), "{}", output.stderr);
}

#[test]
fn names_both_forms_for_an_entry_of_another_type() {
    remove_with_entry(json!(42))
        .fails("nvelope.json: .dependencies.dep: expected string|nvelope.deps.DependencyObject, got 42");
}

#[test]
fn rejects_an_alias_listed_as_both_a_dependency_and_a_dev_dependency() {
    let manifest = json!({ "dependencies": { "dep": "me/dep" }, "dev_dependencies": { "dep": "me/dep" } });
    remove("nvelope.json", &manifest.to_string())
        .fails("An alias is listed in dependencies or dev_dependencies, not both");
}

#[test]
fn treats_a_null_field_as_absent() {
    remove("nvelope.json", r#"{"dependencies": null}"#).fails("dep is not a dependency");
}

#[test]
fn rejects_a_lock_in_an_unknown_format() {
    remove("nvelope.lock.json", &lock(2, "tag")).fails("nvelope.lock.json: .lock_version: expected 1, got 2");
}

#[test]
fn rejects_a_lock_entry_with_an_unknown_ref_kind() {
    remove("nvelope.lock.json", &lock(1, "commit"))
        .fails("nvelope.lock.json: .dependencies.dep.kind: expected 'tag'|'branch'|'rev', got \"commit\"");
}
