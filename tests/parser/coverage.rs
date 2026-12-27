use super::show::clean;
use nvelope::parser::{Next, Part, Span, Tree, Visit};

/// Requires that the tokens of a tree, with their comments and whitespace, cover its
/// source from the first byte to the last, with no gap and no overlap. So the parser
/// neither lost a token nor put one in the tree twice.
pub fn check_coverage(tree: &Tree) {
    let mut pieces: Vec<Span> = Vec::new();
    tree.visit(tree.root, |visit, node, _| {
        if visit == Visit::Enter {
            tree.kind(node).each_part(&mut |part| {
                let Part::Token(token) = part else { return };
                let trivia = tree.leading(token).iter().chain(tree.trailing(token));
                pieces.extend(trivia.map(|trivia| trivia.span).chain([tree[token].span]));
            });
        }
        Next::Go
    });
    pieces.sort_by_key(|piece| (piece.start, piece.end));
    let mut at = 0;
    for piece in pieces {
        assert_eq!(
            piece.start,
            at,
            "the tree does not hold byte {at} once, of:\n{}",
            String::from_utf8_lossy(&tree.source)
        );
        at = piece.end;
    }
    assert_eq!(at as usize, tree.source.len());
}

/// Sources chosen for the tokens a tree could most easily drop or repeat: separators,
/// semicolons, combined `?.` operators, and trivia in awkward places.
const CORPUS: &[&str] = &[
    "",
    "   \n\t",
    "-- only a comment",
    "#!/usr/bin/env luajit\nreturn 1\n",
    "\u{FEFF}return 1",
    "# 1 \"file.lua\"\nreturn 1",
    "local a , b = 1 ,2",
    "local x",
    "x, t.y = f(), ...",
    "f();;g();",
    "do return x;; end",
    "while x do break; end",
    "while x do continue ; end",
    "return { 1; 2, [k] = v, n = 3, }",
    "return {}",
    "return { 1; }",
    "return {\n  1,\n  2, -- last\n}",
    "for i = 1 , 10 , 2 do end",
    "for i = 1, 10 do end",
    "for k, v in pairs(t), u do end",
    "local function f(a, b, ...) return ... end",
    "function t.a.b:c(...) end",
    "return function(...) end, function() end",
    "return |a, ...| -> a, || -> 1, x -> do return x end",
    "return a?.b.c, a?. [1], a?.--[[x]](1), a?.\"s\", a?.{}",
    "return a:m(1, 2), a?.:m(), a:m?.(), a?.:m?.\"s\", io.stderr:write[[x]]",
    "x += 1; y ..= \"s\"; z ~= 2",
    "return a ? b : c, a ?? b, not a, !a, -a, #a, ~a, a && b || c != d",
    "return 2 ^ -3 .. \"x\" .. [==[long]==]",
    "goto done\n::done::",
    "if a then elseif b then else end",
    "repeat local x = 1 until x",
    "return (a)\n-- trailing\n",
    "local s = \"a\\\nb\" -- escaped newline\r\nreturn s\r\n",
    "return --[[ before ]] x --[==[ after ]==]",
    "local a --[[ before comma ]], b = 1 -- before semicolon\n; f()",
    "return { 1 --[[ before separator ]], 2 }",
];

#[test]
fn holds_every_token_and_comment_of_every_corpus_source_once() {
    CORPUS.iter().for_each(|source| check_coverage(&clean(source)));
}

#[test]
fn holds_every_token_of_a_tree_deeper_than_the_call_stack_allows() {
    check_coverage(&clean(&format!("return 1{}", "+1".repeat(20_000))));
}
