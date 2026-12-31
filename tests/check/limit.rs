//! Checks that come to an end.
use crate::{expects, project};
use nvelope::check::{Checker, Keeper, with_deep_stack};
use nvelope::files::write;

/// Each call runs the body again with the type of its own table, which is new in each run.
#[test]
fn a_function_that_calls_itself_with_new_tables_comes_to_an_end() {
    expects(
        r#"
--- @param node { n: number|string }
local function walk(node)
  node.n = 'x'
  local free = { n = 1 }
  walk(free)
  print(free.n + 1) -- expect: operand-type-mismatch
  local first = { n = 1 } --- @type { n: integer }
  walk(first) -- expect: param-type-mismatch
  local second = { n = 1 } --- @type { n: integer }
  walk(second) -- expect: param-type-mismatch
end
walk { n = 1 }
"#,
    );
}

#[test]
fn gives_up_a_file_that_takes_too_much_work_until_its_text_changes() {
    let comment = "--- @diagnostic disable-next-line: undefined-global\n";
    let large = "local n = 0\n".to_string() + &"n = n + 1\n".repeat(400) + comment + "print(nothing)\n";
    let folder = project(&[("lua/demo/large.lua", &large), ("lua/demo/small.lua", "print(1 + {})\n")]);
    with_deep_stack(|| {
        let mut keeper = Keeper::new(&folder.0).unwrap();
        keeper.most_steps = 300;
        let mut find = || {
            keeper.is_stale = true;
            let findings = keeper.ask(Checker::check).unwrap().findings;
            findings.iter().map(|one| format!("{}:{} {}", one.path, one.span.line, one.code)).collect::<Vec<_>>()
        };
        let small = "lua/demo/small.lua:1 operand-type-mismatch";
        assert_eq!(find(), ["lua/demo/large.lua:151 gave-up", small]);
        write(&folder.0.join("lua/demo/large.lua"), b"print(1)\n").unwrap();
        assert_eq!(find(), [small]);
    });
}

/// The search for unused functions looks into each type that a public module gives its users.
#[test]
fn gives_up_a_file_that_gives_its_users_types_without_end() {
    let fields: String = (0..400).map(|i| format!("--- @field f{i} {{ g{i}: integer }}\n")).collect();
    let large = format!("--- @class demo.Large\n{fields}local large = nil --[[@as demo.Large]]\nreturn large\n");
    let folder = project(&[("lua/demo/large.lua", &large), ("lua/demo/small.lua", "print(1 + {})\n")]);
    with_deep_stack(|| {
        let mut keeper = Keeper::new(&folder.0).unwrap();
        keeper.most_steps = 300;
        let findings = keeper.ask(Checker::check).unwrap().findings;
        let found: Vec<_> = findings.iter().map(|one| format!("{}:{} {}", one.path, one.span.line, one.code)).collect();
        assert_eq!(found, ["lua/demo/large.lua:403 gave-up", "lua/demo/small.lua:1 operand-type-mismatch"]);
    });
}
