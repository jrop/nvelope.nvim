use super::fuzz::{Random, lua_sources};
use nvelope::parser::{Kind, Next, TokenKind, Visit, parse, pretty as print};

fn pretty(source: &str) -> String {
    String::from_utf8(print(source.as_bytes()).unwrap()).unwrap()
}

/// The comments of a source, sorted, because a new layout may move one past another.
fn comments(source: &str) -> Vec<&str> {
    let trivia = parse(source.as_bytes()).trivia;
    let comments = trivia.iter().filter(|trivia| trivia.kind.is_comment());
    let mut out: Vec<&str> = comments.map(|trivia| source[trivia.span.range()].trim()).collect();
    out.sort();
    out
}

/// The bytecode of a source, without its lines.
fn bytecode(lua: &mlua::Lua, source: &str) -> Option<Vec<u8>> {
    let function = lua.load(source).set_name("x").into_function().ok()?;
    let dump: mlua::Function = lua.load("return string.dump").eval().unwrap();
    // It strips the lines, and writes the keys of a table in the same order each time.
    let bytecode: mlua::LuaString = dump.call((function, "sd")).unwrap();
    Some(bytecode.as_bytes().to_vec())
}

#[test]
fn normalizes_the_spaces_quotes_and_call_parentheses_of_a_statement() {
    assert_eq!(pretty("local   a,b=f(\"x\"),g({1})"), "local a, b = f 'x', g { 1 }\n");
    assert_eq!(pretty(r#"x = "it's""#), "x = \"it's\"\n");
    assert_eq!(pretty(r#"x = 'a\'b"c\"d'"#), "x = 'a\\'b\"c\"d'\n");
}

#[test]
fn keeps_the_parentheses_that_a_following_index_or_call_needs() {
    assert_eq!(pretty("x = f(\"a\").b"), "x = f('a').b\n");
    assert_eq!(pretty("x = f \"a\" (b)"), "x = f('a')(b)\n");
}

fn long() -> String {
    "x".repeat(60)
}

fn fit() -> String {
    "y".repeat(30)
}

#[test]
fn breaks_a_table_that_does_not_fit_and_joins_one_that_does() {
    assert_eq!(pretty("\nt = { a = 1,\n b = 2 }"), "t = { a = 1, b = 2 }\n");
    let (long, fit) = (long(), fit());
    let wanted = format!("return {{\n  {long},\n  {{ 1, 2 }},\n  {fit},\n}}\n");
    assert_eq!(pretty(&format!("return {{ {long}, {{ 1, 2 }}, {fit} }}")), wanted);
}

#[test]
fn keeps_a_table_open_that_the_user_opened_on_a_line_of_its_own() {
    assert_eq!(pretty("t = {\na, b }"), "t = {\n  a,\n  b,\n}\n");
}

#[test]
fn puts_a_short_body_on_one_line_and_any_other_on_lines_of_its_own() {
    assert_eq!(pretty("if a then\nreturn\nend"), "if a then return end\n");
    assert_eq!(pretty("if a then\nb += 1\nend"), "if a then b += 1 end\n");
    let source = "local function f(a)\nreturn a\nend";
    assert_eq!(pretty(source), "local function f(a) return a end\n");
    assert_eq!(pretty("function m:f() a() b() end"), "function m:f()\n  a()\n  b()\nend\n");
}

#[test]
fn keeps_the_arguments_around_a_function_or_table_that_spans_lines() {
    let wanted = "it('x', function()\n  a()\n  b()\nend)\n";
    assert_eq!(pretty("it(\"x\", function() a() b() end)"), wanted);
}

#[test]
fn puts_each_argument_on_its_own_line_when_they_do_not_fit() {
    let (long, fit) = (long(), fit().repeat(2));
    assert_eq!(pretty(&format!("f({long}, {fit}, 1)")), format!("f(\n  {long},\n  {fit},\n  1\n)\n"));
}

#[test]
fn breaks_an_operator_chain_before_its_loosest_operators() {
    let (long, fit) = (long(), fit());
    let source = format!("return a and {long} or b and {fit}");
    assert_eq!(pretty(&source), format!("return a and {long}\n  or b and {fit}\n"));
    let source = format!("if {long} and {fit}{fit} then a() b() end");
    let wanted = format!("if\n  {long}\n  and {fit}{fit}\nthen\n  a()\n  b()\nend\n");
    assert_eq!(pretty(&source), wanted);
}

#[test]
fn puts_a_value_on_the_line_after_its_equal_sign_when_it_fits_there() {
    let (long, fit) = (long(), fit());
    let source = format!("local {fit} = f({})", &long[2..]);
    assert_eq!(pretty(&source), format!("{source}\n"));
    let source = format!("local {fit} = f({})", &long[1..]);
    assert_eq!(pretty(&source), format!("local {fit} =\n  f({})\n", &long[1..]));
}

#[test]
fn puts_each_call_of_a_chain_that_does_not_fit_on_its_own_line() {
    let fit = fit();
    let source = format!("local r = vim.system({{ {fit} }}, {{ {fit}yy }}):wait()");
    let wanted = format!("local r = vim\n  .system({{ {fit} }}, {{ {fit}yy }})\n  :wait()\n");
    assert_eq!(pretty(&source), wanted);
}

#[test]
fn keeps_at_most_one_blank_line_and_none_at_the_edges_of_a_block() {
    let source = "\n\ndo\n\na()\n\n\n\nb()\n\nend\n\n";
    assert_eq!(pretty(source), "do\n  a()\n\n  b()\nend\n");
}

#[test]
fn keeps_each_comment_beside_the_code_it_is_written_beside() {
    let source = "-- above
local t = { -- opened
  a, -- first
  -- between
  b, -- last
  -- inside
}
x = tonumber(y) --[[@as integer]]

-- end of file
";
    assert_eq!(pretty(source), source);
}

#[test]
fn keeps_a_comment_above_the_operator_that_it_is_written_above() {
    let source = "local x = a\n  -- why\n  and b\n";
    assert_eq!(pretty(source), source);
}

#[test]
fn lays_out_a_program_that_only_a_compiler_rejects() {
    assert_eq!(pretty("if a then continue end"), "if a then continue end\n");
}

#[test]
fn keeps_a_comment_between_any_two_tokens() {
    let lua = mlua::Lua::new();
    let source = "local a, b = { 1; 2, k = v, [i] = 3, }, x and y or z;
local function f(p, ...) return p.q[1], ... end
if a then g { 1 } elseif b then h(1, function() end) else x = -y end
for i = 1, 10, 2 do t.u = (a + b) * c break end
repeat m:n(1, 2):o() until not a";
    let tokens = parse(source.as_bytes()).tokens;
    for comment in [" --[[ c ]] ", " -- c\n", "\n-- c\n"] {
        let (mut commented, mut count) = (String::new(), 0);
        for pair in tokens.windows(2) {
            commented += &source[pair[0].span.range()];
            // Lua 5.1 allows no line break before the parenthesis of a call.
            let before_call = pair[1].kind == TokenKind::LParen && comment.contains('\n');
            commented += if before_call { " " } else { comment };
            count += usize::from(!before_call);
        }
        let printed = pretty(&commented);
        assert_eq!(comments(&printed).len(), count, "{printed}");
        let before = bytecode(&lua, &commented).expect("the commented source loads");
        assert_eq!(bytecode(&lua, &printed), Some(before), "{printed}");
    }
}

#[test]
fn drops_semicolons_except_one_that_separates_a_statement_from_a_parenthesis() {
    assert_eq!(pretty("a();b(); -- c"), "a()\nb() -- c\n");
    assert_eq!(pretty("a = b; -- c\n;(f)()"), "a = b; -- c\n(f)()\n");
}

#[test]
fn sorts_each_run_of_top_level_requires_and_keeps_the_comment_above_it() {
    let source = "local b = require \"b\" -- b\nlocal a = require \"a\"\n\n-- note\n\
        local d = require \"d\"\nlocal C = require \"c\"";
    let wanted = "local a = require 'a'\nlocal b = require 'b' -- b\n\n-- note\n\
        local C = require 'c'\nlocal d = require 'd'\n";
    assert_eq!(pretty(source), wanted);
}

#[test]
fn leaves_a_statement_alone_after_stylua_ignore() {
    let source = "-- stylua: ignore\nlocal t = { 1,2,\n   3 } -- c\nlocal u = 1\n";
    assert_eq!(pretty(source), source);
}

#[test]
fn formats_the_luajit_extensions() {
    let source = "const f = |a, b| -> a ?? b
x += a?.b?.[1] ? -1 : - -2
for _, v in pairs(t) do
  if !v then continue end
  a:m?.(v)
end
";
    assert_eq!(pretty(source), source);
}

#[test]
fn lays_out_a_short_function_like_any_other_function() {
    let same = |source: &str| assert_eq!(pretty(source), source);
    same("on(|| -> do close() end)\n");
    same("map('n', 'q', || -> do x += 1 end, { desc = 'x' })\n");
    same("on(|| -> do end)\n");
    same("map('n', 'q', |a, b| -> do\n  a()\n  b()\nend, { desc = 'x' })\n");
    same("on(x -> do\n  if x then a() end\nend)\n");
    same("on(|| -> do\n  later(|| -> do close() end)\nend)\n");
    same("on(|| -> do\n  -- why\n  close()\nend)\n");
    let name = long();
    same(&format!("list:map(x -> {{\n  {name},\n  {name},\n}})\n"));
    same(&format!("map('n', x -> {{\n  {name},\n  {name},\n}}, 1)\n"));
}

#[test]
fn gives_an_empty_file_for_an_empty_chunk_and_keeps_a_shebang() {
    assert_eq!(pretty(" \n\n"), "");
    assert_eq!(pretty("#!/bin/lua\n\n\n\nx()"), "#!/bin/lua\n\nx()\n");
}

#[test]
fn raises_the_position_of_a_syntax_error() {
    let error = print(b"a()\nlocal = 1").unwrap_err();
    assert!(error.starts_with(b"2:7: "));
}

/// Statements whose tokens need care, and which the project's source lacks.
const TRICKY: &[&str] = &[
    "t[ [[x]] ] = f[ [==[y]==] ]",
    "x = - -y - -(-z)",
    "s = ('a'):rep(2) .. (1)..2",
    "f 'a' { 1 } [[b]]",
    "x = (f()), (...)",
    "x = 2 ^ -3 ^ (4 ^ 5), (2 ^ 3) ^ 4, not (a == b)",
];

const LAYOUTS: usize = 1500;

fn statements() -> Vec<String> {
    let mut out: Vec<String> = TRICKY.iter().map(|source| source.to_string()).collect();
    for source in lua_sources() {
        let tree = parse(&source);
        tree.visit(tree.root, |visit, node, parent| {
            let in_block = parent.is_some_and(|parent| matches!(tree.kind(parent), Kind::Block { .. }));
            let text = tree.node_text(node);
            if visit == Visit::Enter && in_block && text.len() < 1500 {
                out.extend(std::str::from_utf8(text).map(str::to_string));
            }
            Next::Go
        });
    }
    out
}

/// `source` with other spaces, line breaks and comments between its tokens.
fn scramble(source: &str, random: &mut Random) -> String {
    let gaps = [" ", "  ", "\n", "\n\n\n", "\n    "];
    let comment_rate = random.below(150);
    let mut out = String::new();
    let tokens = parse(source.as_bytes()).tokens;
    for (i, token) in tokens[..tokens.len() - 1].iter().enumerate() {
        out += &source[token.span.range()];
        let dice = random.below(1000);
        out += &match dice {
            _ if dice < comment_rate / 2 => format!(" --[[c{i}]] "),
            _ if dice < comment_rate => format!(" -- c{i}\n"),
            _ if dice < 400 => gaps[random.below(gaps.len())].to_string(),
            _ => " ".to_string(),
        };
    }
    out
}

#[test]
fn keeps_the_program_and_every_comment_whatever_the_layout() {
    let lua = mlua::Lua::new();
    let mut random = Random::seeded();
    let sources = statements();
    let mut checked = 0;
    for _ in 0..LAYOUTS {
        let source = scramble(&sources[random.below(sources.len())], &mut random);
        let Some(before) = bytecode(&lua, &source) else { continue };
        if !parse(source.as_bytes()).errors.is_empty() {
            continue;
        }
        checked += 1;
        let printed = pretty(&source);
        let after = bytecode(&lua, &printed);
        assert!(after == Some(before), "another program:\n{printed}\n--- of:\n{source}");
        assert_eq!(comments(&printed), comments(&source), "comments of:\n{source}");
    }
    assert!(checked > LAYOUTS / 2, "only {checked} layouts are valid Lua");
}
