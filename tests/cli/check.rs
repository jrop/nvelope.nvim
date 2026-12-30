use super::*;

#[test]
fn reports_findings_in_the_projects_own_lua_not_in_vendor_and_exits_1() {
    let project = Project::neovim(&[
        (
            "lua/myplug/init.lua",
            "local unused = 1\nreturn vim.fn.has \"nvim\" == 1 and undefined_thing\n",
        ),
        ("lua/myplug/broken.lua", "local = 1\n"),
        ("lua/myplug/vendor/dep.lua", "local unused = 1\ngoto x\n"),
        ("spec/myplug_spec.lua", "local function f() return 1 end\nreturn f\n"),
    ]);
    let output = project.nvl(&["check"]);
    assert_eq!(output.code, Some(1), "{output:#?}");
    let lines: Vec<&str> = output.stdout.lines().collect();
    assert!(lines[0].starts_with("lua/myplug/broken.lua:1:7: error: syntax: "), "{lines:?}");
    assert_eq!(
        lines[1..],
        [
            "lua/myplug/init.lua:1:7: warning: unused-local: 'unused' is never read",
            "lua/myplug/init.lua:2:35: error: undefined-global: 'undefined_thing' is not a known global",
        ]
    );
    assert_eq!(output.stderr, "2 errors, 1 warning in 3 files\n");
}

#[test]
fn turns_a_rule_off_by_its_code() {
    let source =
        "--- @diagnostic disable-next-line: unused-local\nlocal unused = 1\nlocal other = 1\n";
    let output = Project::neovim(&[("lua/myplug/init.lua", source)]).nvl(&["check"]);
    assert_eq!(output.stdout, "lua/myplug/init.lua:3:7: warning: unused-local: 'other' is never read\n");
    assert_eq!(output.stderr, "0 errors, 1 warning in 1 file\n");
}

#[test]
fn fails_on_an_error_and_on_a_warning_only_with_fail_on_warnings() {
    let code = |source: &str, options: &[&str]| {
        let project = Project::neovim(&[("lua/myplug/init.lua", source)]);
        project.nvl(&[&["check"], options].concat()).code
    };
    let (warning, error_too) = ("local unused = 1\n", "local unused = 'a' + 1\n");
    assert_eq!(code(warning, &[]), Some(0));
    assert_eq!(code(warning, &["--fail-on-warnings"]), Some(1));
    assert_eq!(code(error_too, &[]), Some(1));
    assert_eq!(code("return {}\n", &["--fail-on-warnings"]), Some(0));
}

#[test]
fn has_no_lint_command() {
    nvl(&["lint"]).fails("lint");
}

#[test]
fn exits_0_when_it_finds_nothing() {
    let project = Project::neovim(&[("lua/myplug/init.lua", "return {}\n")]);
    let output = project.nvl(&["check"]);
    assert_eq!(output.code, Some(0), "{output:#?}");
    assert_eq!(output.stdout, "");
    assert_eq!(output.stderr, "0 errors, 0 warnings in 1 file\n");
}

#[test]
fn reports_names_that_vendored_copies_would_share_only_in_the_lua_of_a_library() {
    let source = "return vim.api.nvim_create_augroup('mine', {})\n";
    let library = Project::neovim(&[("lua/mylib/init.lua", source), ("spec/mylib_spec.lua", source)]);
    let output = library.nvl(&["check"]);
    assert_eq!(output.code, Some(1), "{output:#?}");
    assert_eq!(
        output.stdout,
        "lua/mylib/init.lua:1:36: error: shared-name: every copy of this module shares this name; give each copy its own\n"
    );
    assert_eq!(output.stderr, "1 error, 0 warnings in 2 files\n");

    let plugin =
        Project::neovim(&[("lua/myplug/init.lua", source), ("plugin/myplug.lua", "require 'myplug'\n")]);
    let output = plugin.nvl(&["check"]);
    assert_eq!(output.stdout, "");
    assert_eq!(output.stderr, "0 errors, 0 warnings in 2 files\n");
}

#[test]
fn reports_each_shared_name_whatever_the_code_calls_what_makes_it() {
    let source = "\
local make, api, global = vim.api.nvim_create_augroup, vim.api, _G
local own = api.nvim_create_namespace ''
make('mine', {})
api.nvim_create_namespace 'mine'
make('mine.' .. own, {})
function _G.first() end
global.second = 1
_G['third'] = 1
_G[tostring(own)] = 1
_G.first.count = 1
return _G.first";
    let stdout = Project::neovim(&[("lua/mylib/init.lua", source)]).nvl(&["check"]).stdout;
    let found = stdout.lines().filter(|line| line.contains(": error: shared-name"));
    let lines: Vec<&str> = found.map(|line| line.split(':').nth(1).unwrap()).collect();
    assert_eq!(lines, ["3", "4", "6", "7", "8"]);
}

#[test]
fn reports_a_type_name_that_nothing_declares_and_a_type_that_it_cannot_read() {
    let source = "\
--- @class myplug.Opts<T>
--- @field mode myplug.Mode|dep.Thing
--- @field value T[]

--- @param opts myplug.Optz the options
--- @param buf vim.api.keyset.buf_attach|ffi.cdata*
--- @return table<string, string|>
return function(opts, buf) return { opts, buf } end
";
    let output = Project::neovim(&[
        ("lua/myplug/init.lua", source),
        ("lua/myplug/mode.lua", "--- @alias myplug.Mode 'n'|'v'\nreturn {}\n"),
        ("lua/myplug/vendor/dep.lua", "--- @class dep.Thing\n--- @field x Missing\nreturn {}\n"),
    ])
    .nvl(&["check"]);
    assert_eq!(output.code, Some(1), "{output:#?}");
    assert_eq!(
        output.stdout,
        "lua/myplug/init.lua:5:17: error: undefined-type: nothing declares the type 'myplug.Optz'\n\
         lua/myplug/init.lua:7:13: error: invalid-type: cannot read type 'table<string, string|>': expected a type\n"
    );
    assert_eq!(output.stderr, "2 errors, 0 warnings in 2 files\n");
}

#[test]
fn reports_as_a_command_and_exits_1_only_with_findings() {
    let output = Project::new(&[("lua/myplug/init.lua", "local x = 'a' + 1\nreturn x\n")]).nvl(&["check"]);
    assert_eq!(output.code, Some(1), "{output:#?}");
    assert_eq!(
        output.stdout,
        "lua/myplug/init.lua:1:11: error: operand-type-mismatch: cannot do arithmetic on a value of type `'a'`\n"
    );
    assert_eq!(output.stderr, "1 error, 0 warnings in 1 file\n");
    let project = Project::new(&[("lua/myplug/init.lua", "return {}\n")]);
    let output = project.nvl(&["check"]);
    assert_eq!(output.code, Some(0), "{output:#?}");
    assert_eq!(output.stdout, "");
    assert_eq!(output.stderr, "0 errors, 0 warnings in 1 file\n");
}

/// Neovim gives the program the terminal. On Windows, the program gets the pipe of this test
/// instead, which is no terminal.
#[cfg(unix)]
#[test]
fn colors_its_report_in_a_terminal() {
    let project = Project::new(&[("lua/myplug/init.lua", "return 'a' + 1\n")]);
    let script = "\
local out = {}
local function collect(_, data) vim.list_extend(out, data) end
local job = vim.fn.jobstart(vim.list_slice(arg, 1), { pty = true, width = 200, on_stdout = collect })
assert(vim.fn.jobwait({ job }, 10000)[1] == 1)
io.stdout:write(table.concat(out, '\\n'))
";
    let nvl = env!("CARGO_BIN_EXE_nvl");
    let arguments = ["--clean", "-l", &project.write_beside("terminal.lua", script), nvl, "-C", &project.root(), "check"];
    let report = finish(Command::new("nvim").args(arguments).env_remove("NO_COLOR")).ok();
    contains(&report, "\x1b[1mlua/myplug/init.lua\x1b[0m\x1b[2m:1:8:\x1b[0m");
    contains(&report, "\x1b[31merror\x1b[0m: operand-type-mismatch: ");
    contains(&report, "\x1b[36m`'a'`\x1b[0m");
    contains(&report, "\x1b[31m1 error, 0 warnings in 1 file\x1b[0m");
}

#[test]
fn does_not_fail_on_any_which_is_a_warning() {
    let project = Project::new(&[("lua/demo/init.lua", "return {} --- @type any\n")]);
    contains(&project.nvl(&["check"]).ok(), "warning: explicit-any");
}
