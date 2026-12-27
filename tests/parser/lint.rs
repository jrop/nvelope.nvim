use super::show::clean;
use nvelope::parser::lint::*;
use nvelope::parser::{apply_edits, pretty, scope};

fn shown(problems: Vec<Problem>) -> Vec<String> {
    let line = |problem: &Problem| {
        let message = String::from_utf8_lossy(&problem.message);
        format!("{}:{} {message}", problem.span.line, problem.span.column)
    };
    problems.iter().map(line).collect()
}

#[test]
fn reports_each_goto_and_label() {
    let found = no_goto(&clean("goto done\n::done::"));
    let wanted = [
        "1:1 use structured control flow instead of goto",
        "2:1 use structured control flow instead of labels",
    ];
    assert_eq!(shown(found), wanted);
}

#[test]
fn reports_an_else_whose_every_preceding_branch_returns() {
    let source = "if a then return 1 elseif b then return 2 else return 3 end\n\
        if a then return 1 elseif b then f() else return 3 end\n\
        if a then return 1 end";
    let wanted = ["1:48 drop this else: every branch before it returns"];
    assert_eq!(shown(else_after_return(&clean(source))), wanted);
}

#[test]
fn reports_an_if_that_ends_a_function_and_holds_the_rest_of_its_work_suggesting_an_early_return() {
    let source = "local function f(x)\n  local y = x\n  if y then\n    a()\n    b()\n  end\nend\n\
        local function g(x) if x then a() end end\n\
        local function h(x) if x then a() b() else c() end end\n\
        local function i(x) if x then a() b() end c() end";
    let wanted = ["3:3 invert this if and return early, so its body needs no nesting"];
    assert_eq!(shown(if_wraps_function_body(&clean(source))), wanted);
}

#[test]
fn reports_blocks_nested_deeper_than_the_limit_counting_from_zero_in_each_function() {
    let source = "if a then\n  while b do\n    for i = 1, 2 do\n      \
        local f = function() if c then do end end end\n    end\n  end\nend";
    let wanted = ["3:5 this block nests 3 deep, more than the limit of 2"];
    assert_eq!(shown(nesting_depth(&clean(source), 2)), wanted);
}

#[test]
fn reports_locals_that_are_never_read_unless_their_names_start_with_an_underscore() {
    let tree = clean("local a, _b = 1, 2\nlocal c = 3\nc = 4\nlocal function f(x) return 1 end\nreturn f");
    let wanted = ["1:7 'a' is never read", "2:7 'c' is never read", "4:18 'x' is never read"];
    assert_eq!(shown(unused_local(&tree, &scope(&tree, None))), wanted);
}

#[test]
fn reports_globals_that_are_not_in_the_callers_list() {
    let tree = clean("print(x, bit.band(1, 2))\ny = vim.fn");
    let is_known = |name: &[u8]| [&b"print"[..], b"bit", b"vim"].contains(&name);
    let wanted = ["1:7 'x' is not a known global", "2:1 'y' is not a known global"];
    assert_eq!(shown(undefined_global(&tree, &scope(&tree, None), is_known)), wanted);
}

/// What `if_wraps_function_body` turns a condition into.
fn negated(condition: &str) -> String {
    let source =
        format!("return function(a, b, c)\n  if {condition} then\n    print(a)\n    print(b, c)\n  end\nend\n");
    let tree = clean(&source);
    let fix = if_wraps_function_body(&tree).remove(0).fix.unwrap();
    let fixed = String::from_utf8(pretty(&apply_edits(source.as_bytes(), &fix)).unwrap()).unwrap();
    let start = fixed.find("\n  if").expect(&fixed) + "\n  if".len();
    let end = fixed.find("then").expect(&fixed);
    fixed[start..end].split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn stays_easy_to_read() {
    let wanted = [
        ("a", "not a"),
        ("not a", "a"),
        ("a.b[1]", "not a.b[1]"),
        ("a:b()", "not a:b()"),
        ("a == b", "a ~= b"),
        ("a and b ~= c", "not a or b == c"),
        ("not (a and b)", "a and b"),
        ("a and b or c", "(not a or not b) and not c"),
        ("not a and b or c", "(a or not b) and not c"),
        ("not (a or b) or c", "(a or b) and not c"),
        ("a < b", "not (a < b)"),
        ("#a > 0 and b", "#a <= 0 or not b"),
        ("a > 0", "not (a > 0)"),
    ];
    for (condition, negation) in wanted {
        assert_eq!(negated(condition), negation, "{condition}");
    }
}

struct Random(u64);

impl Random {
    /// A number from 0 up to `limit`.
    fn below(&mut self, limit: usize) -> usize {
        self.0 = (self.0 * 1_103_515_245 + 12_345) % 2_147_483_648;
        (self.0 / 65_536) as usize % limit
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

fn random_condition(random: &mut Random, depth: usize) -> String {
    let names = ["a", "b", "c"];
    let kind = if depth == 0 { 0 } else { random.below(8) };
    let operators: &[&str] = match kind {
        0 => return random.pick(&names).to_string(),
        1 => &["<", ">="],
        2 => &["==", "~="],
        _ => &["and", "or"],
    };
    if kind < 3 {
        return format!("{} {} {}", random.pick(&names), random.pick(operators), random.pick(&names));
    }
    let left = random_condition(random, depth - 1);
    match kind {
        3 => format!("not ({left})"),
        4 => format!("({left})"),
        _ => format!("{left} {} {}", random.pick(operators), random_condition(random, depth - 1)),
    }
}

/// Fails unless the negation of `condition` is its opposite for these values.
fn check_opposite(lua: &mlua::Lua, condition: &str, values: [mlua::Value; 3]) {
    let inverted = negated(condition);
    let source = format!("local a, b, c = ... return not ({condition}), not not ({inverted})");
    let [a, b, c] = values;
    let (wanted, got): (bool, bool) = lua.load(source).call((a, b, c)).unwrap();
    assert_eq!(got, wanted, "{condition} became {inverted}");
}

#[test]
fn is_true_exactly_when_the_original_is_false_also_for_nan() {
    let lua = mlua::Lua::new();
    let mut random = Random(42);
    for _ in 0..300 {
        let condition = random_condition(&mut random, 4);
        for _ in 0..9 {
            let values = [(); 3].map(|()| mlua::Value::Number([0.0, 1.0, f64::NAN][random.below(3)]));
            check_opposite(&lua, &condition, values);
        }
    }
}

#[test]
fn is_still_right_when_the_operands_are_nil_or_false() {
    let lua = mlua::Lua::new();
    for condition in ["a and b or c", "not (a or b) and c", "a == b or not c"] {
        for bits in 0..8 {
            let b = if bits & 2 > 0 { mlua::Value::Boolean(true) } else { mlua::Value::Nil };
            let values = [mlua::Value::Boolean(bits & 1 > 0), b, mlua::Value::Boolean(bits & 4 > 0)];
            check_opposite(&lua, condition, values);
        }
    }
}
