//! `nvl check` in the Lua blocks of Markdown files.
use super::*;

const UTIL: &str = "\
local M = {}

--- @param name string
--- @return string
function M.greet(name) return 'hello, ' .. name end

return M
";

/// What `nvl check` prints for a project with one module and a README.
fn findings(readme: &str) -> Vec<String> {
    let project = Project::neovim(&[("lua/myplug/init.lua", UTIL), ("README.md", readme)]);
    let output = project.nvl(&["check"]);
    assert!(output.stderr.contains(" in "), "{output:#?}");
    output.stdout.lines().map(str::to_string).collect()
}

#[test]
fn reports_a_syntax_error_in_a_block_where_the_markdown_has_it() {
    let project = Project::neovim(&[("docs/guide.md", "# Guide\n\n```lua\nlocal x = 1\nlocal = 2\n```\n")]);
    let output = project.nvl(&["check"]);
    assert_eq!(output.code, Some(1), "{output:#?}");
    assert!(output.stdout.starts_with("docs/guide.md:5:7: error: syntax: "), "{output:#?}");
    contains(&output.stdout, "; `lua nocheck` skips this block\n");
    assert_eq!(output.stderr, "1 error, 0 warnings in 1 file\n");
}

#[test]
fn reads_only_the_syntax_of_a_block_without_a_mark() {
    assert_eq!(findings("```lua\nM.setup { width = missing }\n```\n"), [""; 0]);
}

#[test]
fn reads_a_block_that_is_an_expression() {
    let table = "{\n  'folke/flash.nvim',\n  opts = {},\n  keys = { { 's', function() return 1 end } },\n}";
    for code in [table, "-- A plugin.\n{ 'a' }", "vim.bo.filetype", "'text'"] {
        assert_eq!(findings(&format!("# Demo\n\n```lua\n{code}\n```\n")), Vec::<String>::new(), "{code}");
    }
}

/// A block that is neither a program nor an expression is read as the one that it is closer to.
#[test]
fn reports_the_mistake_in_a_block_as_what_it_seems_to_be() {
    let of = |code: &str| findings(&format!("- One:\n\n  ```lua\n{code}\n  ```\n"));
    let skip = "`lua nocheck` skips this block";
    assert_eq!(of("  {\n    a = 1,\n    b = = 2,\n    c = 3,\n  }"), [format!("README.md:6:9: error: syntax: expected an expression; {skip}")]);
    assert_eq!(of("  { 'a' },"), [format!("README.md:5:1: error: syntax: expected an expression; {skip}")]);
    assert_eq!(of("  local a = 1\n  local b = = 2"), [format!("README.md:5:13: error: syntax: expected an expression; {skip}")]);
}

#[test]
fn checks_an_expression_with_check_against_the_project() {
    let readme = "```lua check\n{\n  size = nothing,\n}\n```\n";
    assert_eq!(findings(readme), ["README.md:3:10: error: undefined-global: 'nothing' is not a known global"]);
}

#[test]
fn skips_a_block_with_nocheck_and_a_block_in_another_language() {
    let readme = "```lua nocheck\n{ width = 80 }\n```\n\n```text\nlocal = 1\n```\n\n```luau\nlocal = 1\n```\n";
    assert_eq!(findings(readme), [""; 0]);
}

#[test]
fn checks_a_block_with_check_against_the_project() {
    let readme = "Text.\n\n```lua check\nlocal myplug = require 'myplug'\nprint(myplug.greet(1), missing)\n```\n";
    assert_eq!(
        findings(readme),
        [
            "README.md:5:20: error: param-type-mismatch: expected `string` but found `1`",
            "README.md:5:24: error: undefined-global: 'missing' is not a known global",
        ]
    );
}

#[test]
fn counts_the_columns_of_a_block_in_a_list_from_the_start_of_the_line() {
    let readme = "1. Step:\n\n   ```lua check\n   print(missing)\n   ```\n\n2. Next.\n";
    assert_eq!(findings(readme), ["README.md:4:10: error: undefined-global: 'missing' is not a known global"]);
}

#[test]
fn ends_a_block_at_a_fence_like_the_one_that_starts_it() {
    let readme = "````md\n```lua check\nmissing()\n```\n````\n\n~~~lua check\nprint [[\n```\n]]\nmissing()\n~~~\nlocal = 1\n";
    assert_eq!(findings(readme), ["README.md:11:1: error: undefined-global: 'missing' is not a known global"]);
}

#[test]
fn keeps_blocks_apart_from_each_other_and_from_the_project() {
    let block = "```lua check\n--- @class myplug.Node\n--- @field name string\nlocal Node = {}\nprint(Node)\n```\n";
    let other = "```lua check\n--- @type myplug.Node\nlocal node = {}\nprint(node)\n```\n";
    let project = Project::neovim(&[
        ("lua/myplug/init.lua", "--- @param node myplug.Node\nreturn function(node) print(node) end\n"),
        ("README.md", &format!("{block}\n{block}\n{other}")),
    ]);
    let stdout = project.nvl(&["check"]).stdout;
    let codes: Vec<&str> = stdout.lines().filter_map(|line| line.split(": ").nth(2)).collect();
    assert_eq!(codes, ["undefined-type", "undefined-type"], "{stdout}");
}

#[test]
fn lets_an_example_define_what_it_does_not_use() {
    let readme = "```lua check\nlocal M = {}\nlocal width = 80\nfunction M.setup() end\n```\n";
    assert_eq!(findings(readme), [""; 0]);
}

#[test]
fn expects_the_finding_that_a_line_names() {
    let readme = "\
```lua check
--- @type string[]
local names = {}
print(names[1]:upper()) -- expect: need-check-nil a list can be empty
missing(other) -- expect: undefined-global
local unused = 1 -- expect: unused-local
```
";
    assert_eq!(findings(readme), [""; 0]);
}

#[test]
fn reports_a_named_finding_that_the_line_does_not_have() {
    let readme = "```lua check\nprint(missing) -- expect: undefined-global, need-check-nil\nprint(1) -- expect: undefined-global\n```\n";
    let project = Project::neovim(&[("README.md", readme)]);
    let output = project.nvl(&["check"]);
    assert_eq!(output.code, Some(1), "{output:#?}");
    assert_eq!(
        output.stdout,
        "README.md:2:45: error: unmet-expect: no `need-check-nil` is on this line\n\
         README.md:3:21: error: unmet-expect: no `undefined-global` is on this line\n"
    );
    assert_eq!(output.stderr, "2 errors, 0 warnings in 1 file\n");
}

#[test]
fn turns_a_finding_off_with_a_diagnostic_comment() {
    let readme = "```lua check\n--- @diagnostic disable-next-line: undefined-global\nprint(missing)\n```\n";
    assert_eq!(findings(readme), [""; 0]);
}

#[test]
fn leaves_vendored_and_hidden_markdown_alone() {
    let broken = "```lua\nlocal = 1\n```\n";
    let project = Project::neovim(&[
        ("lua/myplug/vendor/dep/README.md", broken),
        ("node_modules/x/README.md", broken),
        (".github/README.md", broken),
        ("lua/myplug/init.lua", UTIL),
    ]);
    let output = project.nvl(&["check"]);
    assert_eq!(output.code, Some(0), "{output:#?}");
    assert_eq!(output.stdout, "");
    assert_eq!(output.stderr, "0 errors, 0 warnings in 1 file\n");
}

#[test]
fn does_not_change_markdown_with_fix() {
    let readme = "```lua check\nlocal name = 'a' --[[@as string]]\nprint(name --[[@as string]])\n```\n";
    let project = Project::neovim(&[("README.md", readme)]);
    project.nvl(&["check", "--fix"]).ok();
    assert_eq!(project.read("README.md"), readme);
}
