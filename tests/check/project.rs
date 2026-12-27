use crate::{Finding, check, expects, project};

#[test]
fn obeys_diagnostic_comments_and_cast() {
    expects(
        r#"
--- @param node demo.Node?
--- @param other demo.Node?
return function(node, other)
  --- @diagnostic disable-next-line: need-check-nil
  print(node.name)
  --- @diagnostic disable: need-check-nil
  print(node.next.name)
  --- @diagnostic enable: need-check-nil
  --- @cast other demo.Node
  print(other.name)
end
"#,
    );
}

#[test]
fn takes_only_what_neovim_ships_for_a_part_of_vim() {
    let folder = project(&[
        ("vim/demo/nvelope.json", r#"{ "libs": ["neovim"] }"#),
        ("vim/demo/lua/demo/init.lua", "function vim.no_such_thing() end\n"),
        ("vim/demo/lua/demo/use.lua", "vim.no_such_thing()\n"),
    ]);
    let codes: Vec<&str> = check(&folder.0.join("vim/demo")).iter().map(|finding| finding.code).collect();
    assert_eq!(codes, ["inject-field", "undefined-field"]);
}

#[test]
fn reports_a_file_that_does_not_parse_and_checks_the_rest() {
    let folder = project(&[
        ("lua/demo/broken.lua", "local x = 'a' + 1\nif x then return {} \n"),
        ("lua/demo/whole.lua", "return 'a' + 1\n"),
    ]);
    let found = check(&folder.0);
    let codes: Vec<(&str, &str)> = found.iter().map(|finding| (&*finding.path, finding.code)).collect();
    assert_eq!(codes, [("lua/demo/broken.lua", "syntax"), ("lua/demo/whole.lua", "operand-type-mismatch")]);
}

#[test]
fn modules_may_not_load_each_other() {
    let folder = project(&[
        ("lua/demo/a.lua", "local b = require 'demo.b'\nreturn { b = b }\n"),
        ("lua/demo/b.lua", "local load = require\nlocal c = load 'demo.c'\nreturn { c = c }\n"),
        ("lua/demo/c.lua", "if vim.g.demo then require('demo.a') end\nreturn {}\n"),
        ("lua/demo/user.lua", "return require 'demo.a'\n"),
        ("lua/demo/me.lua", "return require 'demo.me'\n"),
    ]);
    let found = check(&folder.0);
    let cycles = found.iter().filter(|finding| finding.code == "require-cycle");
    let show = |found: &Finding| format!("{}:{} {}", found.path, found.span.line, found.message);
    let shown: Vec<String> = cycles.map(show).collect();
    assert_eq!(
        shown,
        [
            "lua/demo/a.lua:1 these modules load each other: `demo.a` → `demo.b` → `demo.c` → `demo.a`",
            "lua/demo/b.lua:2 these modules load each other: `demo.b` → `demo.c` → `demo.a` → `demo.b`",
            "lua/demo/c.lua:1 these modules load each other: `demo.c` → `demo.a` → `demo.b` → `demo.c`",
            "lua/demo/me.lua:1 these modules load each other: `demo.me` → `demo.me`",
        ]
    );
}

#[test]
fn a_function_may_require_the_module_that_loads_its_own() {
    let folder = project(&[
        ("lua/demo/a.lua", "local b = require 'demo.b'\nreturn { b = b }\n"),
        ("lua/demo/b.lua", "return { a = function() return require 'demo.a' end }\n"),
        ("lua/demo/c.lua", "local ok, d = pcall(require, 'demo.d')\nreturn { ok and d }\n"),
        ("lua/demo/d.lua", "local c = require 'demo.c'\nreturn { c }\n"),
    ]);
    assert!(!check(&folder.0).iter().any(|finding| finding.code == "require-cycle"));
}

#[test]
fn compares_a_known_item_with_a_new_value_when_that_reads_another_file_first() {
    let x = "\
--- @class x.X
--- @field name string
local X = {}
function X.start() end
print 'loaded'
return X
";
    let a = "\
--- @param known { name: string, start: fun() }[]
--- @param given x.X[]
--- @param x x.X
return function(known, given, x)
  if not known[1] then return end
  given[1] = x
  return known[1].name
end
";
    let folder = project(&[("lua/a.lua", a), ("lua/x.lua", x)]);
    let errors: Vec<Finding> = check(&folder.0).into_iter().filter(|finding| finding.code != "unused-function").collect();
    assert!(errors.is_empty(), "{errors:?}");
}
