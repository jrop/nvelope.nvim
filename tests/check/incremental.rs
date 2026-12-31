//! A check after an edit, which starts from what the last one knows.
use crate::{check, project};
use nvelope::check::{Checker, Finding, with_deep_stack};
use nvelope::files::write;
use std::collections::BTreeMap;

const UTIL: &str = "\
local M = {}
--- @param text string
--- @return integer
function M.size(text) return #text end
return M
";
const MAIN: &str = "local util = require 'demo._util'\nreturn util.size('a') + 1\n";

/// The files that change, None for one that goes away, and the findings after that.
type Step<'a> = (&'a [(&'a str, Option<&'a str>)], &'a [&'a str]);

fn brief(findings: &[Finding]) -> Vec<String> {
    findings.iter().map(|finding| format!("{}:{} {}", finding.path, finding.span.line, finding.code)).collect()
}

/// Checks a project, then changes it step by step, and checks it again after each step with
/// what it knows from before. Each time, a new check has to agree.
fn expect_steps(files: &[(&str, &str)], steps: &[Step]) {
    let folder = project(files);
    with_deep_stack(|| {
        let checker = Checker::open(&folder.0).unwrap();
        checker.check().unwrap();
        for (i, (changes, wanted)) in steps.iter().enumerate() {
            for (path, text) in *changes {
                let path = folder.0.join(path);
                match text {
                    Some(text) => write(&path, text.as_bytes()).unwrap(),
                    None => std::fs::remove_file(&path).unwrap(),
                }
            }
            checker.hold(&BTreeMap::new());
            let found = brief(&checker.check().unwrap().findings);
            assert_eq!(brief(&check(&folder.0)), *wanted, "a new check, step {i}");
            assert_eq!(found, *wanted, "step {i}");
        }
    });
}

#[test]
fn checks_the_files_that_use_what_changed() {
    let util = "lua/demo/_util.lua";
    let (list, renamed) = (UTIL.replace("text string", "text integer[]"), UTIL.replace("M.size", "M.length"));
    expect_steps(
        &[("lua/demo/init.lua", MAIN), (util, UTIL)],
        &[
            (&[(util, Some(&list))], &["lua/demo/init.lua:2 param-type-mismatch"]),
            (&[(util, Some(UTIL))], &[]),
            (
                &[(util, Some(&renamed))],
                &["lua/demo/_util.lua:4 unused-function", "lua/demo/init.lua:2 undefined-field"],
            ),
        ],
    );
}

#[test]
fn notices_a_file_that_comes_or_goes() {
    expect_steps(
        &[("lua/demo/init.lua", MAIN)],
        &[
            (&[("lua/demo/_util.lua", Some(UTIL))], &[]),
            (&[("lua/demo/_util.lua", None)], &["lua/demo/init.lua:1 unresolved-require"]),
            (&[("lua/demo/_util/init.lua", Some(UTIL))], &[]),
        ],
    );
}

#[test]
fn follows_a_class_to_another_file() {
    let class = "--- @class demo.Box\n--- @field name string\nreturn {}\n";
    let use_it = "--- @param box demo.Box\nreturn function(box) return box.name:upper() end\n";
    let optional = class.replace("string", "string?");
    expect_steps(
        &[("lua/demo/init.lua", use_it), ("lua/demo/a.lua", class)],
        &[
            (&[("lua/demo/a.lua", Some("return {}\n"))], &["lua/demo/init.lua:1 undefined-type"]),
            (&[("lua/demo/b.lua", Some(class))], &[]),
            (&[("lua/demo/b.lua", Some(&optional))], &["lua/demo/init.lua:2 need-check-nil"]),
        ],
    );
}

#[test]
fn drops_a_field_that_the_code_of_a_class_no_longer_gives_it() {
    let class = "--- @class demo.Box\nlocal Box = {}\nBox.__index = Box\nBox.size = 1\n\
        function Box.new() return setmetatable({}, Box) end\nreturn Box\n";
    let use_it = "local Box = require 'demo.box'\nreturn Box.new().size + 1\n";
    let without = class.replace("Box.size = 1\n", "");
    expect_steps(
        &[("lua/demo/init.lua", use_it), ("lua/demo/box.lua", class)],
        &[
            (&[("lua/demo/box.lua", Some(&without))], &["lua/demo/init.lua:2 undefined-field"]),
            (&[("lua/demo/box.lua", Some(class))], &[]),
        ],
    );
}

#[test]
fn checks_files_that_require_each_other() {
    let a = "local M = {}\nfunction M.one() return 1 end\n\
        function M.two() return require('demo.b').two() + 1 end\nreturn M\n";
    let b = "local M = {}\nfunction M.two() return require('demo.a').one() + 1 end\nreturn M\n";
    let entry = "local a = require 'demo.a'\nreturn a.two() + 1\n";
    let (text, compares) = (a.replace("return 1 end", "return 'x' end"), b.replace(".one() + 1", ".one() == 1"));
    expect_steps(
        &[("lua/demo/init.lua", entry), ("lua/demo/a.lua", a), ("lua/demo/b.lua", b)],
        &[
            (&[("lua/demo/a.lua", Some(&text))], &["lua/demo/b.lua:2 operand-type-mismatch"]),
            (&[("lua/demo/a.lua", Some(a))], &[]),
            (&[("lua/demo/b.lua", Some(&compares))], &["lua/demo/a.lua:3 operand-type-mismatch"]),
        ],
    );
}

#[test]
fn keeps_a_table_as_its_own_file_makes_it() {
    let config = "return { size = 1 }\n";
    let writes = "local config = require 'demo.config'\nconfig.extra = 1\nreturn config.extra + 1\n";
    let reads = "local config = require 'demo.config'\nreturn config.extra\n";
    let undefined = &["lua/demo/a.lua:2 undefined-field", "lua/demo/z.lua:2 undefined-field"];
    expect_steps(
        &[
            ("lua/demo/init.lua", "return { require 'demo.m', require 'demo.a', require 'demo.z' }\n"),
            ("lua/demo/config.lua", config),
            ("lua/demo/a.lua", reads),
            ("lua/demo/m.lua", "return 1\n"),
            ("lua/demo/z.lua", reads),
        ],
        &[
            (&[("lua/demo/m.lua", Some(writes))], undefined),
            (&[("lua/demo/config.lua", Some("return { size = 1, extra = 2 }\n"))], &[]),
            (&[("lua/demo/config.lua", Some(config)), ("lua/demo/m.lua", Some("return 1\n"))], undefined),
        ],
    );
}

#[test]
fn says_again_which_comments_hide_nothing() {
    let hides = "--- @diagnostic disable-next-line: undefined-field\nreturn (require 'demo._util').nope\n";
    expect_steps(
        &[("lua/demo/init.lua", hides), ("lua/demo/_util.lua", "return { a = 1 }\n")],
        &[
            (
                &[("lua/demo/_util.lua", Some("return { a = 1, nope = 2 }\n"))],
                &["lua/demo/init.lua:1 unused-disable"],
            ),
            (&[("lua/demo/_util.lua", Some("return { a = 1 }\n"))], &[]),
        ],
    );
}

#[test]
fn visits_again_only_the_files_that_an_edit_changes_something_for() {
    let class = "--- @class demo.Box\n--- @field size integer\nreturn {}\n";
    let use_it = "--- @param box demo.Box\nreturn function(box) return box.size + 1 end\n";
    let folder = project(&[
        ("lua/demo/box.lua", class),
        ("lua/demo/user.lua", use_it),
        ("lua/demo/other.lua", "return 1\n"),
    ]);
    with_deep_stack(|| {
        let checker = Checker::open(&folder.0).unwrap();
        checker.check().unwrap();
        let visits_after = |text: &str| {
            write(&folder.0.join("lua/demo/box.lua"), text.as_bytes()).unwrap();
            checker.hold(&BTreeMap::new());
            std::iter::from_fn(|| checker.check_next().then_some(())).count()
        };
        assert_eq!(visits_after(class), 0);
        // The class stays the same, so its users do.
        assert_eq!(visits_after(&class.replace("return {}", "return { 1 }")), 1);
        assert_eq!(visits_after(&class.replace("integer", "number")), 2);
    });
}

/// Numbers that look random and are the same in each run.
struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % end as u64) as usize
    }
}

/// A module whose functions pass on what the modules with the numbers in `uses` return, or
/// which returns a text when it uses none.
fn passes_on(uses: &[usize]) -> String {
    let lines = uses.iter().enumerate().map(|(i, used)| {
        format!("--- @return integer\nfunction M.sum{i}() return require('demo.m{used}').value + 1 end\n")
    });
    let value = if uses.is_empty() { "'x'" } else { "1" };
    format!("local M = {{ value = {value} }}\n{}return M\n", lines.collect::<String>())
}

#[test]
fn agrees_with_a_new_check_after_each_edit_also_about_files_in_a_circle() {
    let mut random = Random(7);
    for _ in 0..10 {
        let count = 3 + random.below(8);
        let module = |random: &mut Random| {
            let uses: Vec<usize> = (0..random.below(4)).map(|_| random.below(count)).collect();
            passes_on(&uses)
        };
        let folder = project(&[]);
        let path = |i: usize| folder.0.join(format!("lua/demo/m{i}.lua"));
        for i in 0..count {
            write(&path(i), module(&mut random).as_bytes()).unwrap();
        }
        with_deep_stack(|| {
            let checker = Checker::open(&folder.0).unwrap();
            checker.check().unwrap();
            for _ in 0..6 {
                write(&path(random.below(count)), module(&mut random).as_bytes()).unwrap();
                checker.hold(&BTreeMap::new());
                let found = brief(&checker.check().unwrap().findings);
                assert_eq!(found, brief(&check(&folder.0)));
            }
        });
    }
}

#[test]
fn reports_only_the_syntax_error_of_a_file_that_hover_read() {
    let broken = "local n = 1\nlocal text = n .. {}\nif\n";
    let folder = project(&[("lua/demo/init.lua", broken)]);
    with_deep_stack(|| {
        let checker = Checker::open(&folder.0).unwrap();
        assert!(checker.hover("lua/demo/init.lua", 6).is_some());
        assert_eq!(brief(&checker.check().unwrap().findings), brief(&check(&folder.0)));
    });
}

#[test]
fn follows_a_file_that_becomes_a_definition_file_and_back() {
    let (types, main) = ("types/game.lua", "lua/demo/init.lua");
    let stub = |rest: &str| format!("game = {{}}\n--- @return integer\nfunction game.{rest}() end\n");
    let (code, definition, renamed) =
        (stub("now"), format!("---@meta\n{}", stub("now")), format!("---@meta\n{}", stub("time")));
    let as_code = &["lua/demo/init.lua:1 undefined-global", "types/game.lua:3 missing-return"];
    expect_steps(
        &[(main, "return game.now() + 1\n"), (types, &code)],
        &[
            (&[(types, Some(&definition))], &[]),
            (&[(types, Some(&renamed))], &["lua/demo/init.lua:1 undefined-field"]),
            (&[(types, Some(&definition))], &[]),
            (&[(types, Some(&code))], as_code),
            (&[(types, None)], &["lua/demo/init.lua:1 undefined-global"]),
            (&[(types, Some(&definition))], &[]),
        ],
    );
}
