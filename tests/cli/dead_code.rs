use super::*;

fn run(source: &str) -> Entry {
    run_entry(source, &[], &[])
}

#[test]
fn removes_a_statement_whose_condition_is_false() {
    let entry = run("if false then error(\"dead\") end\nwhile false do error(\"dead\") end\nreturn 1\n");
    assert_eq!(*entry.value(), json!(1));
    assert_eq!(entry.module, "do end\ndo end\nreturn 1\n");
}

#[test]
fn keeps_a_true_branch_as_a_block() {
    let entry = run("\
local r = {}
if true then local hidden = 1; r.inside = hidden else r.other = 1 end
r.outside = hidden
if true then return r end
return \"late\"
");
    assert_eq!(*entry.value(), json!({ "inside": 1 }));
    assert!(!entry.module.contains("r.other"), "{}", entry.module);
    contains(&entry.module, "do   return r end");
}

#[test]
fn makes_the_first_kept_elseif_the_if() {
    let entry = run("if false then return 1 elseif vim.g.flag then return 2 else return 3 end\n");
    assert_eq!(*entry.value(), json!(3));
    assert_eq!(entry.module, " if vim.g.flag then return 2 else return 3 end\n");
}

#[test]
fn makes_a_true_elseif_the_else_and_drops_the_arms_after_it() {
    let entry = run(
        "if vim.g.flag then return 1 elseif true then return 2 elseif vim.g.other then return 3 else return 4 end\n",
    );
    assert_eq!(*entry.value(), json!(2));
    assert_eq!(entry.module, "if vim.g.flag then return 1 else   return 2   end\n");
}

#[test]
fn evaluates_literals_not_comparisons_and_a_short_circuit_that_skips_its_right_side() {
    let entry = run("\
local r = {}
if \"a\" == \"a\" then r.eq = true end
if 1 ~= 1 then r.ne = true end
if not nil then r.not_nil = true end
if 0 then r.zero = true end
if false and error(\"never runs\") then r.and_ = true end
if true or error(\"never runs\") then r.or_ = true end
if (false) then r.paren = true end
return r
");
    assert_eq!(*entry.value(), json!({ "eq": true, "not_nil": true, "zero": true, "or_": true }));
}

#[test]
fn keeps_a_condition_that_depends_on_the_program() {
    let source = "\
local x = vim.g.flag
if x then end
if vim.g.flag == \"a\" then end
if true and vim.g.flag then end
if {} then end
if f and f() then end
";
    assert_eq!(run(source).module, source);
}

#[test]
fn removes_a_branch_chosen_by_a_define() {
    let source = "if vim.g.env == \"production\" then return \"prod\" else return \"dev\" end\n";
    let entry = run_entry(source, &[("vim.g.env", "\"production\"")], &[]);
    assert_eq!(*entry.value(), json!("prod"));
    assert!(!entry.module.contains("\"dev\""), "{}", entry.module);
}

#[test]
fn skips_everything_inside_a_removed_branch() {
    let entry = run("\
if false then
  if true then error(\"dead\") elseif false then error(\"dead\") end
  local dep = require \"missing.module\"
end
return \"ok\"
");
    assert_eq!(*entry.value(), json!("ok"));
}

/// Without the `do end`, `("x"):upper()` continues `tostring` on the line before as a call.
#[test]
fn keeps_a_removed_statement_from_joining_its_neighbors() {
    let entry = run("local s = tostring\nif false then end\nreturn (\"x\"):upper()\n");
    assert_eq!(*entry.value(), json!("X"));
}

#[test]
fn keeps_the_lines_after_a_removed_branch_in_place() {
    assert_eq!(run("if false then\n  local a = 1\n  local b = 2\nend\nerror(\"here\")\n").line, Some(5));
}
