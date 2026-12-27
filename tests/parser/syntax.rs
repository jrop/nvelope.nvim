use super::show::*;
use nvelope::parser::{Kind, Next, TokenKind, Visit, parse};

#[test]
fn parses_a_local_declaration() {
    assert_eq!(statements("local x, y = 1, 2"), "(local x y = 1 2)");
}

#[test]
fn parses_const_declarations_and_const_functions() {
    assert_eq!(statements("const x, y = 1, 2"), "(const x y = 1 2)");
    assert_eq!(statements("const function f(a) return a end"), "(const-function f [a] (return a))");
}

#[test]
fn parses_local_functions_and_function_declarations() {
    let source = "local function f(a, ...) return a end";
    assert_eq!(statements(source), "(local-function f [a ...] (return a))");
    assert_eq!(statements("function t:m(a) return self end"), "(method (: t m) [a] (return self))");
}

#[test]
fn parses_assignments_and_call_statements() {
    assert_eq!(statements("a, b.c, (d).e = 1, 2, 3"), "(set a (. b c) (. (paren d) e) = 1 2 3)");
    assert_eq!(statements("print(1)"), "(do-call (call print 1))");
    assert_eq!(statements("obj:method(1)"), "(do-call (call (: obj method) 1))");
}

#[test]
fn parses_control_flow() {
    assert_eq!(statements("do local x = 1 end"), "(do (local x = 1))");
    assert_eq!(statements("while x do break end"), "(while x (break))");
    let repeat = "(repeat (set x = (- x 1)) until (== x 0))";
    assert_eq!(statements("repeat x = x - 1 until x == 0"), repeat);
    let source = "if a then x() elseif b then y() else z() end";
    let wanted = "(if (a then (do-call (call x))) (b then (do-call (call y))) else (do-call (call z)))";
    assert_eq!(statements(source), wanted);
}

#[test]
fn parses_numeric_and_generic_for_loops() {
    let numeric = "(for i = 1 10 2 (do-call (call print i)))";
    assert_eq!(statements("for i = 1, 10, 2 do print(i) end"), numeric);
    let generic = "(for k v in (call pairs t) (do-call (call print k v)))";
    assert_eq!(statements("for k, v in pairs(t) do print(k, v) end"), generic);
}

#[test]
fn parses_return_break_labels_and_luajit_goto() {
    assert_eq!(statements("return 1, 2"), "(return 1 2)");
    assert_eq!(statements("while x do break end"), "(while x (break))");
    assert_eq!(statements("::label::"), "(label label)");
    assert_eq!(statements("goto label\n::label::"), "(goto label) (label label)");
}

#[test]
fn allows_redundant_semicolons_after_a_last_statement() {
    for source in ["do return 1;; end", "while true do break;; end", "while true do continue;; end"] {
        assert!(!has_errors(source), "{source}");
    }
}

#[test]
fn keeps_every_semicolon_as_an_empty_statement() {
    assert_eq!(statements("f();;g()"), "(do-call (call f)) (;) (;) (do-call (call g))");
    assert_eq!(statements("return 1;;"), "(return 1) (;) (;)");
    assert_eq!(statements(";"), "(;)");
}

#[test]
fn stores_the_separators_of_every_separated_list() {
    use TokenKind::*;
    let kinds = |source: &str, matches: fn(&Kind) -> bool| token_kinds(&clean(source), matches);
    let local = |kind: &Kind| matches!(kind, Kind::Local { .. });
    assert_eq!(kinds("local a, b, c = 1, 2", local), [Local, Comma, Comma, Equal, Comma]);
    let table = |kind: &Kind| matches!(kind, Kind::Table { .. });
    assert_eq!(kinds("return { 1; 2, }", table), [LBrace, Semicolon, Comma, RBrace]);
    assert_eq!(kinds("return { 1; }", table), [LBrace, Semicolon, RBrace]);
    let body = |kind: &Kind| matches!(kind, Kind::FunctionBody { .. });
    let wanted = [LParen, Comma, Comma, Ellipsis, RParen, End];
    assert_eq!(kinds("return function(a, b, ...) end", body), wanted);
    let numeric = |kind: &Kind| matches!(kind, Kind::NumericFor { .. });
    assert_eq!(kinds("for i = 1, 2, 3 do end", numeric), [For, Equal, Comma, Comma, Do, End]);
    assert_eq!(kinds("for i = 1, 2 do end", numeric), [For, Equal, Comma, Do, End]);
    let call = |kind: &Kind| matches!(kind, Kind::Call { .. });
    assert_eq!(kinds("return f(a, b)", call), [LParen, Comma, RParen]);
    let assign = |kind: &Kind| matches!(kind, Kind::Assign { .. });
    assert_eq!(kinds("a, b = 1, 2", assign), [Comma, Equal, Comma]);
}

#[test]
fn keeps_goto_contextual() {
    assert_eq!(statements("local goto = 1"), "(local goto = 1)");
    assert_eq!(statements("goto = 1"), "(set goto = 1)");
    assert_eq!(statements("goto()"), "(do-call (call goto))");
}

#[test]
fn parses_continue_and_keeps_it_contextual() {
    assert_eq!(statements("while true do continue end"), "(while true (continue))");
    assert_eq!(statements("repeat continue until true"), "(repeat (continue) until true)");
    assert_eq!(statements("local continue = 1"), "(local continue = 1)");
    assert_eq!(statements("continue = 1"), "(set continue = 1)");
    assert_eq!(statements("continue()"), "(do-call (call continue))");
}

#[test]
fn parses_compound_assignments() {
    assert_eq!(statements("x += 1"), "(+= x 1)");
    assert_eq!(statements("x ~= 1"), "(~= x 1)");
    assert_eq!(statements("x ..= \"s\""), "(..= x \"s\")");
    assert_eq!(statements("x ~>>= 1"), "(~>>= x 1)");
    let compound = |kind: &Kind| matches!(kind, Kind::CompoundAssign { .. });
    assert_eq!(token_kinds(&clean("x += 1"), compound), [TokenKind::PlusEqual]);
    assert_eq!(token_kinds(&clean("x ~= 1"), compound), [TokenKind::NotEqual]);
}

#[test]
fn honors_operator_precedence() {
    assert_eq!(expression("1 + 2 * 3"), "(+ 1 (* 2 3))");
    assert_eq!(expression("a or b and c"), "(or a (and b c))");
}

#[test]
fn makes_exponentiation_and_concatenation_right_associative() {
    assert_eq!(expression("2 ^ 3 ^ 2"), "(^ 2 (^ 3 2))");
    assert_eq!(expression("1 .. 2 .. 3"), "(.. 1 (.. 2 3))");
}

#[test]
fn binds_unary_operators_between_multiplication_and_exponentiation() {
    assert_eq!(expression("-2 ^ 2"), "(- (^ 2 2))");
    assert_eq!(expression("not a == b"), "(== (not a) b)");
}

#[test]
fn parses_bitwise_shift_and_alias_operators() {
    assert_eq!(expression("1 | 2 & 3"), "(| 1 (& 2 3))");
    assert_eq!(expression("1 << 2 + 3"), "(<< 1 (+ 2 3))");
    assert_eq!(expression("~a"), "(~ a)");
}

#[test]
fn gives_aliases_their_canonical_operator_and_keeps_the_written_token() {
    let cases = [
        ("a && b", "(and a b)", TokenKind::AndAnd),
        ("a || b", "(or a b)", TokenKind::OrOr),
        ("a != b", "(~= a b)", TokenKind::BangEqual),
        ("!a", "(not a)", TokenKind::Bang),
    ];
    for (source, shown, token) in cases {
        assert_eq!(expression(source), shown);
        let operator = |kind: &Kind| matches!(kind, Kind::Binary { .. } | Kind::Unary { .. });
        assert_eq!(token_kinds(&clean(&format!("return {source}")), operator), [token]);
    }
}

#[test]
fn gives_coalesce_the_same_precedence_as_or() {
    assert_eq!(expression("a ?? b ?? c"), "(?? (?? a b) c)");
    assert_eq!(expression("a or b ?? c"), "(?? (or a b) c)");
}

#[test]
fn parses_right_associative_ternaries() {
    assert_eq!(expression("a ? b : c ? d : e"), "(? a b (? c d e))");
    assert_eq!(expression("a ? (b ? c : d) : e"), "(? a (paren (? b c d)) e)");
    assert!(has_errors("return a ? b:c() : d"));
    assert!(!has_errors("return a ? (b:c()) : d"));
}

#[test]
fn combines_a_nav_with_the_opener_after_it_into_one_suffix_operator() {
    use TokenKind::*;
    let cases: &[(&str, &str, &[TokenKind])] = &[
        ("a?.b", "(?. a b)", &[Nav]),
        ("a?.[1]", "(?.[ a 1)", &[Nav, LBracket, RBracket]),
        ("a?.(1)", "(?.( a 1)", &[Nav, LParen, RParen]),
        ("a?.\"x\"", "(?. a \"x\")", &[Nav]),
        ("a?.{}", "(?. a (table))", &[Nav]),
        ("a. b", "(. a b)", &[Dot]),
        ("a[1]", "([ a 1)", &[LBracket, RBracket]),
        ("f(1)", "(call f 1)", &[LParen, RParen]),
        ("f \"x\"", "(bare f \"x\")", &[]),
    ];
    for (source, shown, tokens) in cases {
        assert_eq!(expression(source), *shown);
        let suffix = |kind: &Kind| matches!(kind, Kind::Index { .. } | Kind::Call { .. });
        assert_eq!(token_kinds(&clean(&format!("return {source}")), suffix), *tokens);
    }
}

#[test]
fn allows_comments_and_whitespace_inside_a_combined_operator_as_luajit_does() {
    assert_eq!(expression("a?. [1]"), "(?.[ a 1)");
    assert_eq!(expression("a?.--[[x]](1)"), "(?.( a 1)");
    let tree = clean("return a?.--[[x]](1)");
    let nav = tree.tokens.iter().find(|token| token.kind == TokenKind::Nav).unwrap();
    assert_eq!(tree.trivia[nav.trailing.start as usize].kind, TokenKind::LongComment);
}

#[test]
fn stores_each_nav_once_on_the_access_it_is_written_in() {
    assert_eq!(expression("a?.b.c"), "(. (?. a b) c)");
    assert_eq!(expression("a?.[1]?.[2]"), "(?.[ (?.[ a 1) 2)");
    assert!(has_errors("return a?..b"));
}

#[test]
fn parses_arrow_functions() {
    assert_eq!(expression("x -> x + 1"), "(-> [x] (+ x 1))");
    assert_eq!(expression("|x, ...| -> x"), "(-> [x ...] x)");
    assert_eq!(expression("|| -> 1"), "(-> [] 1)");
    assert_eq!(expression("x -> do return x end"), "(-> [x] do (return x))");
}

#[test]
fn enforces_lua_51s_call_newline_rule() {
    for source in ["f\n(1)", "f()\n(1)", "a:b\n(1)", "a?.\n(1)", "(f)\n(1)"] {
        assert!(has_errors(source), "{source}");
    }
    for source in ["f(\n1)", "f\n{}", "f\n\"x\""] {
        assert!(!has_errors(source), "{source}");
    }
}

#[test]
fn represents_every_operator_application() {
    assert_eq!(expression("-a"), "(- a)");
    assert_eq!(expression("a + b"), "(+ a b)");
    assert_eq!(expression("a[b]"), "([ a b)");
    assert_eq!(expression("f(x)"), "(call f x)");
}

#[test]
fn parses_calls_indexes_and_call_sugar() {
    assert_eq!(expression("f(1)(2).x"), "(. (call (call f 1) 2) x)");
    assert_eq!(expression("f \"x\""), "(bare f \"x\")");
    assert_eq!(expression("f {}"), "(bare f (table))");
    assert_eq!(expression("obj:method \"x\""), "(bare (: obj method) \"x\")");
    assert_eq!(expression("obj:method {}"), "(bare (: obj method) (table))");
    assert_eq!(expression("io.stderr:write[[x]]"), "(bare (: (. io stderr) write) [[x]])");
}

#[test]
fn parses_a_method_call_as_a_call_whose_callee_is_a_colon_access() {
    assert_eq!(expression("obj:method(1)"), "(call (: obj method) 1)");
}

#[test]
fn accepts_nav_on_either_side_of_a_method_name_as_luajit_does() {
    assert_eq!(expression("a?.:m()"), "(call (?.: a m))");
    assert_eq!(expression("a:m?.()"), "(?.( (: a m))");
    assert_eq!(expression("a:m?.\"x\""), "(?. (: a m) \"x\")");
    assert_eq!(expression("a:m?.{}"), "(?. (: a m) (table))");
    assert_eq!(expression("a?.:m?.()"), "(?.( (?.: a m))");
    assert!(has_errors("return a:m?.b"));
}

#[test]
fn requires_a_prefix_expression_before_a_postfix_operator() {
    assert!(has_errors("return {}[1]"));
    assert!(!has_errors("return ({})[1]"));
}

#[test]
fn parses_table_fields_in_all_three_styles() {
    assert_eq!(expression("{ a = 1, [2] = 3, 4, }"), "(table a=1 [2]=3 4)");
    assert_eq!(expression("{ a }"), "(table a)");
}

#[test]
fn parses_function_expressions() {
    assert_eq!(expression("function(a, b, ...) return a end"), "(function [a b ...] (return a))");
}

#[test]
fn keeps_raw_numeric_text_in_the_ast() {
    for number in ["0x1p4", "1ULL", "0b101"] {
        assert_eq!(expression(number), number);
    }
}

#[test]
fn keeps_string_escapes_raw_in_the_ast() {
    assert_eq!(expression("\"\\u{1F600}\""), "\"\\u{1F600}\"");
}

#[test]
fn reports_a_missing_name_without_raising() {
    let tree = parse(b"local = 1");
    assert_eq!(messages(&tree), ["expected a name after 'local'"]);
    assert_eq!((tree.errors[0].span.line, tree.errors[0].span.column), (1, 7));
}

#[test]
fn recovers_and_reports_several_errors_from_one_chunk() {
    let tree = parse(b"local = 1\nif then\nend\nlocal y = )\nprint(y)\n");
    let lines: Vec<u32> = tree.errors.iter().map(|error| error.span.line).collect();
    assert_eq!(lines, [1, 2, 4]);
}

#[test]
fn rejects_invalid_assignment_targets() {
    for source in ["a() = 1", "f\"x\" = 2", "(a) = 1"] {
        assert!(has_errors(source), "{source}");
    }
    assert!(!has_errors("a.b = 1"));
    assert!(!has_errors("f{}[1] = 2"));
}

#[test]
fn allows_safe_navigation_on_single_assignment_targets_only() {
    for source in ["a?.b = 1", "a?.b += 1", "a?.b.c = 1", "(a?.b).c, d = 1, 2"] {
        assert!(!has_errors(source), "{source}");
    }
    for source in ["a?.b, c = 1, 2", "a, b?.c = 1, 2", "a?.b.c, d = 1, 2", "a?.b().c, d = 1, 2"] {
        assert!(has_errors(source), "{source}");
    }
}

#[test]
fn rejects_expression_statements_that_are_not_calls() {
    assert_eq!(messages(&parse(b"a.b")), ["expression statements must be function calls"]);
}

#[test]
fn rejects_a_safe_navigation_method_call_in_a_ternary_consequent() {
    let messages = messages(&parse(b"return a ? b?.:m() : c"));
    assert_eq!(messages[0], "method calls are not allowed in this position");
}

#[test]
fn requires_a_separator_between_table_fields() {
    assert_eq!(messages(&parse(b"return { 1 2 }"))[0], "expected ',' or '}' in a table constructor");
}

/// The source of what comes before the last `.` or `:`. A `|` in `marked` is where
/// a name is still to come.
fn left_of_missing(marked: &str) -> (Option<String>, usize) {
    let at = marked.find('|').unwrap();
    let source = marked.replacen('|', "", 1);
    let tree = parse(source.as_bytes());
    let mut left = None;
    tree.visit(tree.root, |visit, node, _| {
        if let (Visit::Enter, Kind::Index { left: object, right, .. }) = (visit, tree.kind(node))
            && tree.node_text(*right).is_empty()
        {
            assert_eq!(tree.span(*right).start as usize, at, "{marked}");
            left = Some(text(&tree, *object));
        }
        Next::Go
    });
    (left, tree.errors.len())
}

#[test]
fn keeps_what_it_read_of_a_statement_that_is_not_complete() {
    let cases = [
        ("foo.|", "foo", 1),
        ("foo:|", "foo", 1),
        ("foo?.|", "foo", 1),
        ("foo.sub.|", "foo.sub", 1),
        ("foo().|", "foo()", 1),
        ("local x = foo.|", "foo", 1),
        ("local x = foo.|\nlocal y = 1", "foo", 1),
        ("return foo.|", "foo", 1),
        ("print(foo.|", "foo", 1),
        ("print(foo.|)", "foo", 1),
        ("print(1, { a = foo.|", "foo", 1),
        ("if foo.| then end", "foo", 1),
        ("if foo.|\nlocal y = 1", "foo", 1),
        ("if foo.| == 1 then end", "foo", 1),
        ("for _, x in ipairs(foo.|) do end", "foo", 1),
        ("foo.| = 1", "foo", 1),
        ("function foo.|() end", "foo", 1),
        ("local t = {\n  [foo.|\n  [bar.b] = 1,\n}", "foo", 1),
        ("local t = { a = , b = foo.b, c }\nfoo.|", "foo", 2),
        ("on(, function() foo.| end)", "foo", 2),
    ];
    for (source, left, errors) in cases {
        assert_eq!(left_of_missing(source), (Some(left.to_string()), errors), "{source}");
    }
    // What is around the statement is not closed yet either.
    for source in [
        "local function f()\n  foo.|",
        "if x then\n  foo.|",
        "repeat\n  foo.|",
        "on(function()\n  foo.|",
        "return {\n  a = function()\n    foo.|",
    ] {
        assert_eq!(left_of_missing(source).0.as_deref(), Some("foo"), "{source}");
    }
}

#[test]
fn comes_to_an_end_on_any_part_of_a_source() {
    let source = "local t = { [a.b] = 1, c = f(x, function(y) return y.z end), 3 }\n\
        if t.a and not t:b() then repeat t.c = -1 until x ? y : z else goto done end ::done::\n\
        for i = 1, 2 do local s = \"a\" .. (i + 1) end for _, v in pairs(t) do v.x += 1 end\n";
    for start in 0..source.len() {
        for stop in (start..source.len()).step_by(7) {
            parse([&source[..start], &source[stop..]].concat().as_bytes());
        }
    }
}

#[test]
fn goes_on_right_after_a_statement_that_is_not_complete() {
    for broken in [
        "foo.", "foo.bar", "foo:bar", "print(foo.", "if foo.", "while foo", "return foo.", "local x = foo.",
        "if x = 1 then y() end", "local x =", "x =", "if", "f(1,",
    ] {
        let source = format!("local function f()\n  {broken}\n  local y = 2\nend\nlocal z = 3\n");
        let tree = parse(source.as_bytes());
        assert_eq!(tree.errors.len(), 1, "{broken}");
        let shown = node(&tree, tree.root);
        assert!(shown.starts_with("(local-function f []"), "{shown}");
        assert!(shown.ends_with(" (local y = 2)) (local z = 3)"), "{shown}");
    }
}

#[test]
fn reports_stray_block_terminators_at_the_top_level() {
    assert_eq!(messages(&parse(b"end")), ["unexpected 'end'"]);
}

#[test]
fn rejects_a_trailing_separator_outside_table_constructors() {
    for source in [
        "f(a,)", "local a, = 1", "local a = 1,", "return 1,", "a, = 1", "function f(a,) end",
        "for k, in t do end", "return |a,| -> a",
    ] {
        assert!(has_errors(source), "{source}");
    }
}
