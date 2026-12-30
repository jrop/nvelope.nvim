//! What describes `nvelope.json` to people and editors says what `nvl` does.
use nvelope::check::{Code, Level};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const REFERENCE: &str = include_str!("../docs/reference.md");

#[test]
fn the_schema_lists_each_code_whose_level_can_change() {
    let schema: Value = serde_json::from_str(include_str!("../assets/nvelope.schema.json")).unwrap();
    let levels = Level::ALL.map(Level::name);
    let codes = Code::ALL.iter().filter(|code| !code.is_fixed());
    let expected: Value = codes
        .map(|code| {
            let default = code.default_level().name();
            (code.name(), json!({ "description": code.about(), "default": default, "enum": levels }))
        })
        .collect();
    let listed = &schema["properties"]["diagnostics"]["properties"];
    assert_eq!(*listed, expected, "\nwrite this in the schema:\n{expected:#}");
}

#[test]
fn the_reference_names_each_code_and_lists_the_warnings() {
    let missing: Vec<&str> =
        Code::ALL.iter().map(|code| code.name()).filter(|name| !REFERENCE.contains(&format!("`{name}`"))).collect();
    assert_eq!(missing, [""; 0]);

    let (_, list) = REFERENCE.split_once("These codes are warnings, and all others are errors:\n\n").unwrap();
    let (list, _) = list.split_once("\n\n").unwrap();
    let listed: BTreeSet<&str> = list.split('`').skip(1).step_by(2).collect();
    let warnings = Code::ALL.iter().filter(|code| code.default_level() == Level::Warning);
    assert_eq!(listed, warnings.map(|code| code.name()).collect());
}
