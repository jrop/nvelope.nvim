use std::ops::Range;

/// Declares the token kinds with the name that each one has in a message.
macro_rules! token_kinds {
    ($($kind:ident),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum TokenKind { $($kind),* }

        impl TokenKind {
            pub fn name(self) -> &'static str {
                match self { $(TokenKind::$kind => stringify!($kind)),* }
            }
        }
    };
}

// LuaJIT keeps `goto`, `const`, and `continue` contextual, so they are Names.
// `~=` is NotEqual also where a statement uses it as xor assignment.
token_kinds! {
    Unexpected, Eof,
    Whitespace, Newline, Comment, LongComment, Bom, Shebang, LineDirective,
    Name, Number, String, LongString,
    And, Break, Do, Else, Elseif, End, False, For, Function, If, In, Local, Nil, Not, Or, Repeat,
    Return, Then, True, Until, While,
    Plus, Minus, Star, Slash, Percent, Caret, Hash, Ampersand, Pipe, Tilde,
    ShiftLeft, ShiftRight, ShiftArithRight, Bang,
    Equal, EqualEqual, NotEqual, BangEqual, Less, LessEqual, Greater, GreaterEqual,
    AndAnd, OrOr, Arrow, Question, Coalesce, Nav,
    LParen, RParen, LBrace, RBrace, LBracket, RBracket,
    Semicolon, Colon, DoubleColon, Comma, Dot, Concat, Ellipsis,
    PlusEqual, MinusEqual, StarEqual, SlashEqual, PercentEqual, ConcatEqual,
    AmpersandEqual, PipeEqual, ShiftLeftEqual, ShiftRightEqual, ShiftArithRightEqual,
}

impl TokenKind {
    /// Whether the token carries source text but never reaches the parser.
    pub fn is_trivia(self) -> bool {
        use TokenKind::*;
        matches!(self, Whitespace | Newline | Comment | LongComment | Bom | Shebang | LineDirective)
    }

    pub fn is_comment(self) -> bool {
        matches!(self, TokenKind::Comment | TokenKind::LongComment)
    }
}

/// Where something is in a source. `start` and `end` are byte offsets from 0, and
/// `end` is just past the last byte. Lines and columns count from 1, in bytes.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: u32,
    pub end: u32,
    pub line: u32,
    pub column: u32,
    pub end_line: u32,
    pub end_column: u32,
}

impl Span {
    pub fn range(self) -> Range<usize> {
        self.start as usize..self.end as usize
    }

    /// The span from the start of this one to the end of `last`.
    pub fn to(self, last: Span) -> Span {
        Span { end: last.end, end_line: last.end_line, end_column: last.end_column, ..self }
    }

    /// Nothing, right before this span.
    pub fn before(self) -> Span {
        Span { end: self.start, end_line: self.line, end_column: self.column, ..self }
    }

    /// Nothing, right after this span.
    pub fn after(self) -> Span {
        Span { start: self.end, line: self.end_line, column: self.end_column, ..self }
    }
}

/// Every piece of trivia belongs to exactly one token: up to the first line break
/// it is `trailing` trivia of the token before it, and from that line break on it
/// is `leading` trivia of the token after it. Both are ranges in `Tree::trivia`.
#[derive(Clone, Debug)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
    pub leading: Range<u32>,
    pub trailing: Range<u32>,
}

#[derive(Clone, Copy, Debug)]
pub struct Trivia {
    pub kind: TokenKind,
    pub span: Span,
}
