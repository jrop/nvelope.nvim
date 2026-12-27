use super::show::{clean, has_errors};
use nvelope::parser::{Kind, Next, NodeId, TokenKind, Tree, Visit};
use std::collections::HashMap;
use std::mem::{Discriminant, discriminant};

/// Sources that together produce every node kind. The span checks below are only as
/// strong as this coverage, so a test asserts that it stays complete.
const CORPUS: &[&str] = &[
    "local x, y = 1, \"s\"",
    "const c = nil",
    "local function f(a, ...) return a, ... end",
    "const function g() end",
    "x, t.y = true, false",
    "x += 1",
    "f \"x\"; f {}; o:m(1)",
    "do end",
    "while x do break end",
    "repeat continue until x",
    "if a then elseif b then else end",
    "for i = 1, 10, 2 do end",
    "for k, v in pairs(t) do end",
    "function a.b:c() end",
    "goto done ::done::",
    "return -x + (y) .. #t, function() end, { 1, k = 2, [3] = 4 }, ...",
    "return a ? b : c, x -> x, |a, b| -> a, || -> do end",
    "return a?.b.c, a?.[1], a?.(1), a?.:m(), a:m?.(), a?.:m?.\"x\"",
    "-- trailing comment only",
];

/// How many variants `Kind` has.
const NODE_KINDS: usize = 40;

fn each_node(tree: &Tree, mut on: impl FnMut(NodeId, Option<NodeId>)) {
    tree.visit(tree.root, |visit, node, parent| {
        if visit == Visit::Enter {
            on(node, parent);
        }
        Next::Go
    });
}

fn find(tree: &Tree, matches: impl Fn(&Kind) -> bool) -> NodeId {
    let mut found = None;
    each_node(tree, |node, _| found = found.or(matches(tree.kind(node)).then_some(node)));
    found.unwrap()
}

#[test]
fn covers_every_node_kind_in_the_corpus() {
    let mut seen: HashMap<Discriminant<Kind>, usize> = HashMap::new();
    for source in CORPUS {
        let tree = clean(source);
        each_node(&tree, |node, _| *seen.entry(discriminant(tree.kind(node))).or_default() += 1);
    }
    assert_eq!(seen.len(), NODE_KINDS);
}

#[test]
fn nests_every_child_inside_its_parent_with_siblings_in_source_order() {
    for source in CORPUS {
        let tree = clean(source);
        let mut previous: HashMap<NodeId, NodeId> = HashMap::new();
        each_node(&tree, |node, parent| {
            let Some(parent) = parent else { return };
            let (inner, outer) = (tree.span(node), tree.span(parent));
            assert!(inner.start >= outer.start, "child starts before parent: {source}");
            assert!(inner.end <= outer.end, "child ends after parent: {source}");
            if let Some(previous) = previous.insert(parent, node) {
                assert!(inner.start >= tree.span(previous).end, "siblings out of order: {source}");
            }
        });
    }
}

#[test]
fn spans_the_whole_chunk() {
    let source = "local x = 1";
    let tree = clean(source);
    assert_eq!(tree.span(tree.root).range(), 0..source.len());
    assert!(matches!(tree.kind(tree.body()), Kind::Block { .. }));
}

#[test]
fn gives_empty_blocks_a_zero_width_span() {
    let tree = clean("if a then end");
    let Kind::IfClause { body, .. } = tree.kind(find(&tree, |kind| matches!(kind, Kind::IfClause { .. })))
    else {
        unreachable!()
    };
    assert_eq!(tree.span(*body).range(), 10..10);
}

#[test]
fn spans_a_comment_only_chunk() {
    let source = "-- only a comment\n";
    let tree = clean(source);
    assert_eq!(tree.span(tree.root).range(), 0..source.len());
    assert_eq!(tree.statements(tree.body()), []);
}

#[test]
fn stores_the_key_tokens_on_nodes() {
    let kinds = |source: &str| {
        let tree = clean(source);
        tree.tokens[tree.first_token(tree.statements(tree.body())[0]).unwrap().0 as usize].kind
    };
    assert_eq!(kinds("local x = 1 + 2"), TokenKind::Local);
    assert_eq!(kinds("return 1"), TokenKind::Return);
    assert_eq!(kinds("do end"), TokenKind::Do);
    assert_eq!(kinds("if a then end"), TokenKind::If);
}

#[test]
fn attaches_leading_comments_to_the_first_token() {
    let tree = clean("-- lead\nlocal x = 1");
    let first = tree.first_token(tree.root).unwrap();
    assert_eq!(tree[first].span.line, 2);
    let kinds: Vec<TokenKind> = tree.leading(first).iter().map(|trivia| trivia.kind).collect();
    assert_eq!(kinds, [TokenKind::Comment, TokenKind::Newline]);
}

#[test]
fn ends_a_declaration_without_values_at_its_last_name() {
    let source = "local x, y";
    let tree = clean(source);
    let local = tree.statements(tree.body())[0];
    assert!(matches!(tree.kind(local), Kind::Local { equal: None, .. }));
    assert_eq!(tree.span(local).end as usize, source.len());
}

#[test]
fn records_start_and_end_positions() {
    let tree = clean("local x = 1");
    let span = tree.span(find(&tree, |kind| matches!(kind, Kind::Name { .. })));
    assert_eq!((span.line, span.column, span.end_line, span.end_column), (1, 7, 1, 8));
}

/// LuaJIT refuses more than 200 levels, and this parser says so before its own stack
/// runs out.
#[test]
fn refuses_what_nests_deeper_than_luajit_allows() {
    assert!(has_errors(&format!("return {}1{}", "(".repeat(100_000), ")".repeat(100_000))));
    assert!(has_errors(&"if x then ".repeat(100_000)));
}
