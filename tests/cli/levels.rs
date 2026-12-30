//! `diagnostics` in `nvelope.json`, which gives codes other levels.
use super::*;

const UNUSED: &str = "local unused = 1\n";

/// A project that runs in Neovim, with a value of `diagnostics` and one module.
fn project(diagnostics: &Json, source: &str) -> Project {
    let manifest = json!({ "name": "myplug", "libs": ["neovim"], "diagnostics": diagnostics });
    Project::new(&[("nvelope.json", &manifest.to_string()), ("lua/myplug/init.lua", source)])
}

#[test]
fn a_warning_can_be_an_error_and_an_error_a_warning() {
    let levels = json!({ "unused-local": "error", "undefined-global": "warning" });
    let output = project(&levels, "local unused = 1\nprint(missing)\n").nvl(&["check"]);
    assert_eq!(output.code, Some(1), "{output:#?}");
    assert_eq!(
        output.stdout,
        "lua/myplug/init.lua:1:7: error: unused-local: 'unused' is never read\n\
         lua/myplug/init.lua:2:7: warning: undefined-global: 'missing' is not a known global\n"
    );
    assert_eq!(output.stderr, "1 error, 1 warning in 1 file\n");

    let lowered = project(&json!({ "undefined-global": "warning" }), "print(missing)\n");
    assert_eq!(lowered.nvl(&["check"]).code, Some(0));
    assert_eq!(lowered.nvl(&["check", "--fail-on-warnings"]).code, Some(1));
}

#[test]
fn a_code_that_is_off_has_no_findings_and_the_summary_counts_it() {
    let output = project(&json!({ "unused-local": "off" }), UNUSED).nvl(&["check", "--fail-on-warnings"]);
    assert_eq!(output.code, Some(0), "{output:#?}");
    assert_eq!(output.stdout, "");
    assert_eq!(output.stderr, "0 errors, 0 warnings in 1 file (1 code off)\n");

    let levels = json!({ "unused-local": "off", "no-goto": "off", "deprecated": "error" });
    let output = project(&levels, UNUSED).nvl(&["check"]);
    assert_eq!(output.stderr, "0 errors, 0 warnings in 1 file (2 codes off)\n");
}

#[test]
fn a_comment_for_a_code_that_is_off_is_still_used() {
    let source = format!("--- @diagnostic disable-next-line: unused-local\n{UNUSED}");
    let output = project(&json!({ "unused-local": "off" }), &source).nvl(&["check"]);
    assert_eq!(output.stdout, "");
}

#[test]
fn the_levels_hold_in_markdown_and_expect_still_finds_a_code_that_is_off() {
    let project = project(&json!({ "undefined-global": "off" }), "return {}\n");
    project.write("README.md", "```lua check\nprint(one)\nprint(two) -- expect: undefined-global\n```\n");
    assert_eq!(project.nvl(&["check"]).ok(), "");
}

#[test]
fn fix_leaves_a_code_that_is_off_alone() {
    let source = "return function(a)\n  if a then return 1 else return 2 end\nend\n";
    let levels = json!({ "else-after-return": "off", "missing-param-type": "off" });
    let project = project(&levels, source);
    project.nvl(&["check", "--fix"]).ok();
    assert_eq!(project.read("lua/myplug/init.lua"), source);
}

#[test]
fn refuses_an_unknown_code_an_unknown_level_and_a_level_for_a_file_that_was_not_checked() {
    let fails = |levels: Json, message: &str| project(&levels, UNUSED).nvl(&["check"]).fails(message);
    fails(json!({ "unused-locl": "off" }), "nvelope.json: .diagnostics[\"unused-locl\"]: unexpected key");
    fails(
        json!({ "unused-local": "info" }),
        "nvelope.json: .diagnostics[\"unused-local\"]: expected \"error\" or \"warning\" or \"off\", got \"info\"",
    );
    for code in ["syntax", "gave-up"] {
        fails(json!({ code: "off" }), "this level is fixed, because nothing else in the file was checked");
    }
}
