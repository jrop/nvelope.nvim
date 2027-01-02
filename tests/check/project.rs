use crate::{Code, Finding, check, expects, project};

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
    let codes: Vec<&str> = check(&folder.0.join("vim/demo")).iter().map(|finding| finding.code.name()).collect();
    assert_eq!(codes, ["inject-field", "undefined-field"]);
}

#[test]
fn reports_a_file_that_does_not_parse_and_checks_the_rest() {
    let folder = project(&[
        ("lua/demo/broken.lua", "local x = 'a' + 1\nif x then return {} \n"),
        ("lua/demo/whole.lua", "return 'a' + 1\n"),
    ]);
    let found = check(&folder.0);
    let codes: Vec<(&str, &str)> = found.iter().map(|finding| (&*finding.path, finding.code.name())).collect();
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
    let cycles = found.iter().filter(|finding| finding.code == Code::RequireCycle);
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
fn modules_that_return_only_each_other_do_not_hang_the_check() {
    let folder = project(&[
        ("lua/me.lua", "return require 'me'\n"),
        ("lua/one.lua", "return require 'two'\n"),
        ("lua/two.lua", "return require 'one'\n"),
    ]);
    assert!(check(&folder.0).iter().all(|finding| finding.code == Code::RequireCycle));
}

#[test]
fn a_function_may_require_the_module_that_loads_its_own() {
    let folder = project(&[
        ("lua/demo/a.lua", "local b = require 'demo.b'\nreturn { b = b }\n"),
        ("lua/demo/b.lua", "return { a = function() return require 'demo.a' end }\n"),
        ("lua/demo/c.lua", "local ok, d = pcall(require, 'demo.d')\nreturn { ok and d }\n"),
        ("lua/demo/d.lua", "local c = require 'demo.c'\nreturn { c }\n"),
    ]);
    assert!(!check(&folder.0).iter().any(|finding| finding.code == Code::RequireCycle));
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
    let errors: Vec<Finding> = check(&folder.0).into_iter().filter(|finding| finding.code != Code::UnusedFunction).collect();
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn finds_the_same_in_a_class_that_a_comparison_reads_first() {
    let class = "\
--- @class demo.Box
local Box = {}
Box.__index = Box

--- @param t { n: number|string }
--- @return number|string
--- @overload fun(t: { n: integer }): integer
local function pick(t) return t.n end

function Box:get()
  local t = { n = 1 } --- @type { n: integer }
  return pick(t)
end

return Box
";
    let user = "\
--- @param t { box: { get: fun(box: demo.Box): number|string } }
local function takes(t) return t.box.get end

--- @param box demo.Box
return function(box)
  local held = { box = box }
  takes(held)
  return box:get() + 1
end
";
    for path in ["lua/demo/a_class.lua", "lua/demo/z_class.lua"] {
        let folder = project(&[(path, class), ("lua/demo/user.lua", user)]);
        let found = check(&folder.0);
        assert!(found.is_empty(), "with the class in {path}: {found:#?}");
    }
}

#[test]
fn takes_no_types_from_a_git_submodule() {
    let folder = project(&[
        ("lua/demo/types.lua", "--- @class demo.Options\n--- @field cwd? string\nreturn {}\n"),
        ("lua/demo/init.lua", "--- @type demo.Options\nlocal options = {}\nreturn options\n"),
        ("lua/demo/dep/.git", "gitdir: ../../../.git/modules/lua/demo/dep\n"),
        ("lua/demo/dep/types.lua", "--- @class demo.Options\n--- @field cwd string\nreturn {}\n"),
    ]);
    let found = check(&folder.0);
    assert!(found.is_empty(), "{found:#?}");
}

fn messages(files: &[(&str, &str)]) -> Vec<String> {
    let found = check(&project(files).0);
    found.iter().map(|found| format!("{}:{} {}: {}", found.path, found.span.line, found.code, found.message)).collect()
}

#[test]
fn reports_a_class_whose_field_has_another_type_in_another_file() {
    let vendored = "--- @class dep.Options\n--- @field cwd? string\n--- @field size integer\nreturn {}\n";
    let copied = "--- @class dep.Options\n--- @field size integer\n--- @field cwd string\nreturn {}\n";
    assert_eq!(
        messages(&[("lua/demo/vendor/dep.lua", vendored), ("types/dep.lua", copied)]),
        [
            "types/dep.lua:3 duplicate-type: `dep.Options.cwd` is `string` here, and `string?` in \
             lua/demo/vendor/dep.lua"
        ]
    );
}

#[test]
fn reports_an_alias_with_other_values_in_another_file() {
    let (two, three) = ("--- @alias demo.Mode 'a'|'b'\nreturn {}\n", "--- @alias demo.Mode 'a'|'b'|'c'\nreturn {}\n");
    assert_eq!(
        messages(&[("lua/demo/a.lua", two), ("lua/demo/b.lua", three)]),
        ["lua/demo/b.lua:1 duplicate-type: `demo.Mode` is `'a'|'b'|'c'` here, and `'a'|'b'` in lua/demo/a.lua"]
    );
}

#[test]
fn lets_several_files_describe_one_type_when_they_agree() {
    let list = "--- @class dep.List<T>\n--- @field items T[]\n--- @field on? fun(item: T)\n";
    let old = "--- @class dep.Old\n--- @field size string\n--- @alias dep.Id string\nreturn {}\n";
    let new = "--- @class dep.Old\n--- @field size integer\n--- @alias dep.Id integer\nreturn {}\n";
    let found = messages(&[
        ("lua/demo/vendor/a.lua", old),
        ("lua/demo/vendor/b.lua", new),
        ("lua/demo/vendor/list.lua", &format!("{list}--- @alias dep.Name string?\nreturn {{}}\n")),
        ("types/list.lua", &format!("{list}--- @field size integer\n--- @alias dep.Name nil|string\nreturn {{}}\n")),
    ]);
    assert!(found.is_empty(), "{found:#?}");
}
