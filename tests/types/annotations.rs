use nvelope::types::annotations::scan;
use nvelope::types::docs::SourceDocs;

/// The texts of the types that `lines` write, in order, and the names of the type parameters
/// that they declare.
fn written(lines: &[&str]) -> (Vec<String>, Vec<String>) {
    let docs = SourceDocs::new((lines.join("\n") + "\n").into_bytes().into());
    let (types, params) = docs.written();
    let types = types.into_iter().map(|read| read.text.clone()).collect();
    (types, params.into_iter().map(str::to_string).collect())
}

#[test]
fn reads_the_types_of_every_tag_that_holds_one() {
    let (types, _) = written(&[
        "--- @param a A the first",
        "--- @param ... B",
        "--- @return C? name, D rest",
        "--- @overload fun(): E",
        "local function f(a, ...) end",
        "local x = f() --- @type F, G",
        "local y = x --[[@as H]]",
        "--- @cast y +I, -?",
        "--- @cast y -J",
        "--- @generic T: K, U",
        "--- @operator add(L): M",
    ]);
    assert_eq!(types, ["A", "B", "C?", "D", "fun(): E", "F", "G", "H", "I", "J", "K", "L", "M"]);
}

#[test]
fn reads_the_types_that_declarations_hold() {
    let (types, _) = written(&[
        "--- @class (exact) my.Box<T: A>: B<T>, C",
        "--- @field [string] D",
        "--- @field private e? E",
        "--- @alias my.Alias<U> F",
        "--- @alias my.List",
        "--- | G # why",
    ]);
    assert_eq!(types, ["A", "B<T>", "C", "string", "D", "E", "F", "G"]);
}

#[test]
fn reads_a_line_that_a_type_continues_on_only_once() {
    let (types, _) = written(&["--- @alias my.Alias fun(x: A", "--- | B): C", "--- | D"]);
    assert_eq!(types, ["fun(x: A | B): C", "D"]);
}

#[test]
fn collects_the_type_parameters_that_a_source_declares() {
    let (_, params) = written(&[
        "--- @class my.Box<A>",
        "",
        "--- @alias my.Alias<B> B[]",
        "",
        "--- @generic C, D",
        "--- @param f fun<E>(x: E): C",
    ]);
    assert_eq!(params, ["A", "B", "C", "D", "E"]);
}

#[test]
fn ignores_annotations_inside_strings() {
    let lines = ["local s = [[", "---@class my.InString", "---@param x Nope", "]]"];
    assert_eq!(written(&lines).0, [""; 0]);
    let sources = [("my/a.lua".to_string(), lines.join("\n").into_bytes())];
    assert!(scan(&sources.into()).classes.is_empty());
}
