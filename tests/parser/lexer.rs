use nvelope::parser::{Lexer, Token, TokenKind::*, TokenKind, Trivia};

struct Lexed {
    source: Vec<u8>,
    tokens: Vec<Token>,
    trivia: Vec<Trivia>,
}

impl Lexed {
    fn new(source: impl AsRef<[u8]>) -> Lexed {
        let mut lexer = Lexer::new(source.as_ref());
        let mut tokens = vec![lexer.next()];
        while tokens[tokens.len() - 1].kind != Eof {
            tokens.push(lexer.next());
        }
        Lexed { source: source.as_ref().to_vec(), tokens, trivia: lexer.trivia }
    }

    fn text(&self, token: usize) -> &str {
        std::str::from_utf8(&self.source[self.tokens[token].span.range()]).unwrap()
    }

    fn trivia(&self, range: &std::ops::Range<u32>) -> Vec<(TokenKind, &str)> {
        let trivia = &self.trivia[range.start as usize..range.end as usize];
        let text = |trivia: &Trivia| std::str::from_utf8(&self.source[trivia.span.range()]).unwrap();
        trivia.iter().map(|trivia| (trivia.kind, text(trivia))).collect()
    }

    fn leading(&self, token: usize) -> Vec<(TokenKind, &str)> {
        self.trivia(&self.tokens[token].leading)
    }

    fn trailing(&self, token: usize) -> Vec<(TokenKind, &str)> {
        self.trivia(&self.tokens[token].trailing)
    }

    fn kinds(&self) -> Vec<TokenKind> {
        self.tokens.iter().map(|token| token.kind).collect()
    }
}

fn first(source: impl AsRef<[u8]>) -> TokenKind {
    Lexed::new(source).tokens[0].kind
}

#[test]
fn reads_one_token_without_skipping_trivia() {
    let lexed = Lexed::new("  name");
    assert_eq!(lexed.leading(0), [(Whitespace, "  ")]);
    assert_eq!((lexed.tokens[0].kind, lexed.tokens[0].span.start), (Name, 2));
}

#[test]
fn emits_eof_at_the_end_of_the_source() {
    let lexed = Lexed::new("");
    assert_eq!(lexed.kinds(), [Eof]);
    assert_eq!((lexed.tokens[0].span.start, lexed.tokens[0].span.end), (0, 0));
}

#[test]
fn accumulates_unknown_bytes_into_one_unexpected_token() {
    let lexed = Lexed::new("$@#name");
    assert_eq!(lexed.kinds(), [Unexpected, Hash, Name, Eof]);
    assert_eq!(lexed.text(0), "$@");
    assert_eq!((lexed.tokens[0].span.start, lexed.tokens[0].span.end), (0, 2));
}

#[test]
fn does_not_merge_a_malformed_literal_with_following_input() {
    let lexed = Lexed::new("123abc name");
    assert_eq!(lexed.kinds(), [Unexpected, Name, Eof]);
    assert_eq!(lexed.text(0), "123abc");
}

#[test]
fn gathers_the_trivia_before_a_token_as_its_leading_trivia() {
    let lexed = Lexed::new("  -- lead\n  local");
    let wanted = [(Whitespace, "  "), (Comment, "-- lead"), (Newline, "\n"), (Whitespace, "  ")];
    assert_eq!(lexed.leading(0), wanted);
    let token = &lexed.tokens[0];
    assert_eq!((token.kind, token.span.line, token.span.column), (Local, 2, 3));
}

#[test]
fn splits_the_trivia_between_two_tokens_at_the_first_line_break() {
    let lexed = Lexed::new("a, -- note\r\n\n  b --[[x]] c");
    assert_eq!(lexed.trailing(1), [(Whitespace, " "), (Comment, "-- note")]);
    assert_eq!(lexed.leading(2), [(Newline, "\r\n"), (Newline, "\n"), (Whitespace, "  ")]);
    assert_eq!(lexed.trailing(2), [(Whitespace, " "), (LongComment, "--[[x]]"), (Whitespace, " ")]);
    assert_eq!(lexed.leading(3), []);
}

#[test]
fn leaves_the_last_line_break_to_eof() {
    let lexed = Lexed::new("name -- tail\n");
    assert_eq!(lexed.kinds(), [Name, Eof]);
    assert_eq!((lexed.trailing(0).len(), lexed.leading(1).len()), (2, 1));
}

fn position(source: &str, token: usize) -> (u32, u32, u32, u32) {
    let span = Lexed::new(source).tokens[token].span;
    (span.line, span.column, span.end_line, span.end_column)
}

#[test]
fn tracks_line_and_column_across_crlf() {
    assert_eq!(position("a\r\nb", 0), (1, 1, 1, 2));
    assert_eq!(position("a\r\nb", 1), (2, 1, 2, 2));
}

#[test]
fn treats_lfcr_as_one_line_break_too() {
    assert_eq!(position("a\n\rb", 1), (2, 1, 2, 2));
}

#[test]
fn resolves_an_arbitrary_offset_after_mixed_line_breaks() {
    assert_eq!(position("a\nb\r\nc", 1), (2, 1, 2, 2));
    assert_eq!(position("a\nb\r\nc", 2), (3, 1, 3, 2));
}

#[test]
fn attributes_an_offset_inside_a_crlf_pair_to_the_line_that_ends_there() {
    // The line break of `\n\r` starts a line after it, and one lone byte of it does not.
    let trivia = Lexed::new("a\n\rb").trivia;
    let places: Vec<_> = trivia.iter().map(|trivia| (trivia.span.line, trivia.span.column)).collect();
    assert_eq!(places, [(1, 2), (1, 3)]);
}

#[test]
fn accepts_luajit_numeric_forms() {
    let cases = [
        "0", "123", "1.5", ".5", "5.", "1e2", "1e+2", "1e-2", "0x1", "0x1p4", "0x1.8", "0x.8", "0x1.",
        "0b101", "0b101LL", "1LL", "1ULL", "1ull", "1LLU", "1i", "1.5i", "0x1p4i", "1_000", "0x1_0",
        "1e_+2", "1e+_2", "0x__1", "1_LL",
    ];
    for source in cases {
        assert_eq!(first(source), Number, "{source}");
    }
}

#[test]
fn rejects_malformed_numeric_literals() {
    let cases = [
        "0x", "0b", "0b2", "1e", "1e+", "123abc", "0x10g", "1L", "1U", "1.5LL", "1e2LL", "0x1p4LL",
        "1LLL", "1..2", "1...2", "0x.p1",
    ];
    for source in cases {
        assert_eq!(first(source), Unexpected, "{source}");
    }
}

#[test]
fn accepts_luajit_escape_sequences() {
    let cases = [
        r#""""#, r#""a""#, r#""\x41""#, r#""\65""#, r#""\u{41}""#, r#""\u{1F600}""#, r#""\z  a""#,
        "\"a\\z\n b\"", "\"a\\\nb\"", "\"a\\\r\nb\"", "\"a\\\n\rb\"",
    ];
    for source in cases {
        assert_eq!(Lexed::new(source).kinds(), [String, Eof], "{source}");
    }
    for source in ["[[hello]]", "[==[hello]==]"] {
        assert_eq!(Lexed::new(source).kinds(), [LongString, Eof], "{source}");
    }
}

#[test]
fn rejects_malformed_strings() {
    let cases = [
        r#""\x4""#, r#""\xZZ""#, r#""\256""#, r#""\u{}""#, r#""\u{110000}""#, r#""\u{D800}""#,
        r#""\u{DFFF}""#, r#""\q""#, "\"a\nb\"", "[[unterminated",
    ];
    for source in cases {
        assert_eq!(first(source), Unexpected, "{source}");
    }
}

#[test]
fn ends_an_invalid_string_at_the_line_break_after_a_bad_escape() {
    let lexed = Lexed::new("\"\\q x\ny\"");
    assert_eq!((lexed.tokens[0].kind, lexed.text(0)), (Unexpected, "\"\\q x"));
    assert_eq!((lexed.tokens[1].kind, lexed.tokens[1].span.line), (Name, 2));
}

#[test]
fn distinguishes_short_and_long_comments() {
    let comment = |source: &str| Lexed::new(source).trivia[0].kind;
    assert_eq!(comment("-- short\nx"), Comment);
    assert_eq!(comment("--[[ long ]]x"), LongComment);
    assert_eq!(comment("--[==[ long ]==]x"), LongComment);
    assert_eq!(comment("--[not long"), Comment);
}

#[test]
fn reports_an_unterminated_long_comment_as_unexpected() {
    assert_eq!(first("--[[ open"), Unexpected);
}

#[test]
fn lexes_the_extended_operator_set() {
    let cases = [
        ("&&", AndAnd), ("||", OrOr), ("!", Bang), ("!=", BangEqual), ("&", Ampersand), ("|", Pipe),
        ("~", Tilde), ("<<", ShiftLeft), (">>", ShiftRight), ("~>>", ShiftArithRight), ("?.", Nav),
        ("??", Coalesce), ("?", Question), ("->", Arrow), ("+=", PlusEqual), ("-=", MinusEqual),
        ("*=", StarEqual), ("/=", SlashEqual), ("%=", PercentEqual), ("..=", ConcatEqual),
        ("&=", AmpersandEqual), ("|=", PipeEqual), ("<<=", ShiftLeftEqual), (">>=", ShiftRightEqual),
        ("~>>=", ShiftArithRightEqual), ("~=", NotEqual),
    ];
    for (source, kind) in cases {
        assert_eq!(Lexed::new(source).kinds(), [kind, Eof], "{source}");
    }
}

#[test]
fn skips_a_shebang_line() {
    let lexed = Lexed::new("#!/usr/bin/env luajit\nreturn 1");
    assert_eq!((lexed.tokens[0].kind, lexed.leading(0)[0].0), (Return, Shebang));
}

#[test]
fn skips_a_utf8_bom() {
    let lexed = Lexed::new("\u{FEFF}return 1");
    assert_eq!((lexed.tokens[0].kind, lexed.leading(0)[0].0), (Return, Bom));
}

#[test]
fn skips_a_line_directive() {
    let lexed = Lexed::new("# 42 \"foo.lua\"\nreturn 1");
    assert_eq!((lexed.tokens[0].kind, lexed.leading(0)[0].0), (Return, LineDirective));
}

#[test]
fn leaves_an_ordinary_length_operator_alone() {
    assert_eq!(first("#t"), Hash);
    assert_eq!(Lexed::new("x # 42").kinds(), [Name, Hash, Number, Eof]);
}

fn next_text<'a>(lexer: &mut Lexer, source: &'a str) -> &'a str {
    &source[lexer.next().span.range()]
}

#[test]
fn returns_the_same_token_from_repeated_peeks() {
    let source = "name rest";
    let mut lexer = Lexer::new(source.as_bytes());
    let first = lexer.peek().span.range();
    assert_eq!(lexer.peek().span.range(), first);
    assert_eq!(next_text(&mut lexer, source), "name");
    assert_eq!(&source[lexer.peek().span.range()], "rest");
}

#[test]
fn reads_no_further_than_the_token_it_gives() {
    let source = "one -- a\ntwo -- b\nthree";
    let mut lexer = Lexer::new(source.as_bytes());
    assert_eq!(next_text(&mut lexer, source), "one");
    assert_eq!(lexer.trivia.len(), 2);
    assert_eq!(next_text(&mut lexer, source), "two");
    assert_eq!(lexer.trivia.len(), 5);
}

#[test]
fn save_and_restore_rewind_both_position_and_the_peek_cache() {
    let source = "one two";
    let mut lexer = Lexer::new(source.as_bytes());
    lexer.peek();
    let saved = lexer.clone();
    assert_eq!(next_text(&mut lexer, source), "one");
    assert_eq!(next_text(&mut lexer, source), "two");
    lexer = saved;
    assert_eq!(next_text(&mut lexer, source), "one");
}

#[test]
fn keeps_positions_correct_after_a_lookahead_is_restored() {
    let mut lexer = Lexer::new(b"a\nb\nc");
    assert_eq!(lexer.next().span.line, 1);
    let saved = lexer.clone();
    assert_eq!(lexer.peek().span.line, 2);
    lexer = saved;
    let second = lexer.next().span;
    assert_eq!((second.line, second.column), (2, 1));
    assert_eq!((second.end_line, second.end_column), (2, 2));
}
