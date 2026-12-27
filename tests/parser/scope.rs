use super::show::clean;
use nvelope::parser::{Kind, NodeId, Tree, scope};

fn at(tree: &Tree, node: NodeId) -> String {
    let span = tree.span(node);
    format!("{}:{}", span.line, span.column)
}

/// Each variable as `<name> <declared> r <reads> w <writes>`.
fn bindings(source: &str) -> Vec<String> {
    let tree = clean(source);
    let places = |nodes: &[NodeId]| nodes.iter().map(|node| format!(" {}", at(&tree, *node))).collect::<String>();
    let scope = scope(&tree, None);
    let line = |binding: &nvelope::parser::Binding| {
        let declared = binding.declaration.map_or("-".into(), |node| at(&tree, node));
        let name = String::from_utf8_lossy(binding.name);
        format!("{name} {declared} r{} w{}", places(&binding.reads), places(&binding.writes))
    };
    scope.bindings.iter().map(line).collect()
}

fn globals(source: &str) -> Vec<String> {
    let tree = clean(source);
    let name = |node: &NodeId| String::from_utf8_lossy(tree.node_text(*node)).into_owned();
    scope(&tree, None).globals.iter().map(|node| format!("{}@{}", name(node), at(&tree, *node))).collect()
}

#[test]
fn resolves_a_read_to_the_local_that_it_names() {
    assert_eq!(bindings("local x = 1\nreturn x"), ["x 1:7 r 2:8 w"]);
}

#[test]
fn resolves_the_values_of_a_local_before_its_names_so_an_inner_local_can_read_the_outer_one() {
    let source = "local x = 1\ndo local x = x + 1 return x end\nreturn x";
    assert_eq!(bindings(source), ["x 1:7 r 2:14 3:8 w", "x 2:10 r 2:27 w"]);
}

#[test]
fn records_assignment_targets_as_writes_and_names_with_no_local_as_globals() {
    let source = "local x\nx = 1\nx, y = 2, y";
    assert_eq!(bindings(source), ["x 1:7 r w 2:1 3:1"]);
    assert_eq!(globals(source), ["y@3:4", "y@3:11"]);
}

#[test]
fn records_the_target_of_a_compound_assignment_as_both_a_read_and_a_write() {
    assert_eq!(bindings("local n = 0\nn += 1"), ["n 1:7 r 2:1 w 2:1"]);
}

#[test]
fn lets_a_local_function_call_itself_and_scopes_its_parameters_to_its_body() {
    let source = "local function f(a, ...) return f(a) end\nreturn a";
    assert_eq!(bindings(source), ["f 1:16 r 1:33 w", "a 1:18 r 1:35 w"]);
}

#[test]
fn does_not_treat_field_names_named_table_keys_or_labels_as_variables() {
    let source = "local a = {}\ngoto done\n::done::\nreturn a.b, a:c(), { d = 1 }, a?.e, a?.:f()";
    assert_eq!(globals(source), Vec::<String>::new());
    assert_eq!(bindings(source), ["a 1:7 r 4:8 4:13 4:31 4:37 w"]);
}

#[test]
fn gives_a_method_an_implicit_self_and_counts_a_function_statement_as_a_write_to_its_name() {
    let source = "local t = {}\nfunction t:m() return self end\nlocal g\nfunction g() end";
    assert_eq!(bindings(source), ["t 1:7 r 2:10 w", "self - r 2:23 w", "g 3:7 r w 4:10"]);
}

#[test]
fn scopes_loop_variables_to_the_loop_body_after_the_loop_expressions() {
    let source = "local i = 10\nfor i = i, 20 do return i end\nfor k, v in pairs(k) do return k, v end";
    let wanted = ["i 1:7 r 2:9 w", "i 2:5 r 2:25 w", "k 3:5 r 3:32 w", "v 3:8 r 3:35 w"];
    assert_eq!(bindings(source), wanted);
    assert_eq!(globals(source), ["pairs@3:13", "k@3:19"]);
}

#[test]
fn lets_a_repeat_loops_condition_read_the_locals_of_its_body() {
    assert_eq!(bindings("repeat local done = true until done"), ["done 1:14 r 1:32 w"]);
}

#[test]
fn scopes_arrow_function_parameters_to_the_arrow_body() {
    let source = "return x -> x, |a, b| -> a + b, || -> do return y end, x";
    assert_eq!(bindings(source), ["x 1:8 r 1:13 w", "a 1:17 r 1:26 w", "b 1:20 r 1:30 w"]);
    assert_eq!(globals(source), ["y@1:49", "x@1:56"]);
}

#[test]
fn maps_the_declaration_each_read_and_each_write_of_a_binding_to_that_binding() {
    let tree = clean("local x = 1\nx = x");
    let scope = scope(&tree, None);
    let [ref binding] = scope.bindings[..] else { panic!("one binding") };
    let Kind::Assign { targets, values, .. } = tree.kind(tree.statements(tree.body())[1]) else {
        panic!("an assignment")
    };
    assert_eq!((&binding.writes, &binding.reads), (&targets.items, &values.items));
    for node in [binding.declaration.unwrap(), targets.items[0], values.items[0]] {
        assert_eq!(scope.binding_of[&node].0, 0);
    }
}

#[test]
fn reads_the_callee_of_a_nav_call_written_with_a_string_or_table_argument() {
    assert_eq!(globals("return a?.\"s\", b?.{}"), ["a@1:8", "b@1:16"]);
}
