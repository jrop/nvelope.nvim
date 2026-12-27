//! Splits a source into tokens. A source is bytes, because Lua gives its text no
//! encoding.
use super::token::{Span, Token, TokenKind, Trivia};
use TokenKind::*;

const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// Longest match first among those that start with the same byte. Comments, `#`
/// directives, and a leading `[` are read before this table.
const OPERATORS: &[(&[u8], TokenKind)] = &[
    (b"...", Ellipsis),
    (b"..=", ConcatEqual),
    (b"..", Concat),
    (b".", Dot),
    (b"~>>=", ShiftArithRightEqual),
    (b"~>>", ShiftArithRight),
    (b"~=", NotEqual),
    (b"~", Tilde),
    (b"<<=", ShiftLeftEqual),
    (b"<<", ShiftLeft),
    (b"<=", LessEqual),
    (b"<", Less),
    (b">>=", ShiftRightEqual),
    (b">>", ShiftRight),
    (b">=", GreaterEqual),
    (b">", Greater),
    (b"==", EqualEqual),
    (b"=", Equal),
    (b"!=", BangEqual),
    (b"!", Bang),
    (b"&&", AndAnd),
    (b"&=", AmpersandEqual),
    (b"&", Ampersand),
    (b"||", OrOr),
    (b"|=", PipeEqual),
    (b"|", Pipe),
    (b"?.", Nav),
    (b"??", Coalesce),
    (b"?", Question),
    (b"::", DoubleColon),
    (b":", Colon),
    (b"->", Arrow),
    (b"-=", MinusEqual),
    (b"-", Minus),
    (b"+=", PlusEqual),
    (b"+", Plus),
    (b"*=", StarEqual),
    (b"*", Star),
    (b"/=", SlashEqual),
    (b"/", Slash),
    (b"%=", PercentEqual),
    (b"%", Percent),
    (b"^", Caret),
    (b"(", LParen),
    (b")", RParen),
    (b"{", LBrace),
    (b"}", RBrace),
    (b"]", RBracket),
    (b";", Semicolon),
    (b",", Comma),
];

fn keyword(text: &[u8]) -> Option<TokenKind> {
    Some(match text {
        b"and" => And,
        b"break" => Break,
        b"do" => Do,
        b"else" => Else,
        b"elseif" => Elseif,
        b"end" => End,
        b"false" => False,
        b"for" => For,
        b"function" => Function,
        b"if" => If,
        b"in" => In,
        b"local" => Local,
        b"nil" => Nil,
        b"not" => Not,
        b"or" => Or,
        b"repeat" => Repeat,
        b"return" => Return,
        b"then" => Then,
        b"true" => True,
        b"until" => Until,
        b"while" => While,
        _ => return None,
    })
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | 0x0B | 0x0C)
}

fn is_line_break(byte: u8) -> bool {
    matches!(byte, b'\r' | b'\n')
}

fn is_name_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn is_name(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// The first offset from `from` on whose byte `stops` accepts, or the end.
fn find(source: &[u8], from: usize, stops: impl Fn(u8) -> bool) -> usize {
    let from = from.min(source.len());
    source[from..].iter().position(|byte| stops(*byte)).map_or(source.len(), |at| from + at)
}

/// The offset past the line break at `pos`. LuaJIT reads CRLF and LFCR as one.
fn line_break_end(source: &[u8], pos: usize) -> usize {
    match source.get(pos..pos + 2) {
        Some(b"\r\n" | b"\n\r") => pos + 2,
        _ => pos + 1,
    }
}

/// Reads the `[==[ ... ]==]` that opens at `pos` as a token of `kind`, if one
/// does. One without its closer is Unexpected up to the end of the source.
fn long_bracket(source: &[u8], pos: usize, kind: TokenKind) -> Option<(TokenKind, usize)> {
    if source.get(pos) != Some(&b'[') {
        return None;
    }
    let opener = find(source, pos + 1, |byte| byte != b'=');
    if source.get(opener) != Some(&b'[') {
        return None;
    }
    let mut closer = source[pos..=opener].to_vec();
    closer.iter_mut().filter(|byte| **byte == b'[').for_each(|byte| *byte = b']');
    let body = opener + 1;
    match source[body..].windows(closer.len()).position(|window| window == closer) {
        Some(at) => Some((kind, body + at + closer.len())),
        None => Some((Unexpected, source.len())),
    }
}

/// The offset past the escape whose backslash is at `pos`, if LuaJIT accepts it.
fn escape_end(source: &[u8], pos: usize) -> Option<usize> {
    let after = &source[pos + 1..];
    match *after.first()? {
        b'a' | b'b' | b'f' | b'n' | b'r' | b't' | b'v' | b'\\' | b'"' | b'\'' => Some(pos + 2),
        b'\n' | b'\r' => Some(line_break_end(source, pos + 1)),
        b'z' => Some(find(source, pos + 2, |byte| !is_space(byte) && !is_line_break(byte))),
        b'x' => {
            let is_valid = after.len() > 2 && after[1..3].iter().all(u8::is_ascii_hexdigit);
            is_valid.then_some(pos + 4)
        }
        b'u' => {
            if after.get(1) != Some(&b'{') {
                return None;
            }
            let digits = pos + 3;
            let close = find(source, digits, |byte| !byte.is_ascii_hexdigit());
            if close == digits || source.get(close) != Some(&b'}') {
                return None;
            }
            // UTF-16 surrogates have no UTF-8 encoding, so LuaJIT rejects them.
            code_point(&source[digits..close])?;
            Some(close + 1)
        }
        b'0'..=b'9' => {
            let count = after.iter().take(3).take_while(|byte| byte.is_ascii_digit()).count();
            decimal(&after[..count]).filter(|value| *value <= 255).map(|_| pos + 1 + count)
        }
        _ => None,
    }
}

fn decimal(digits: &[u8]) -> Option<u32> {
    std::str::from_utf8(digits).ok()?.parse().ok()
}

pub(super) fn code_point(hex_digits: &[u8]) -> Option<char> {
    let digits = std::str::from_utf8(hex_digits).ok()?.trim_start_matches('0');
    char::from_u32(if digits.is_empty() { 0 } else { u32::from_str_radix(digits, 16).ok()? })
}

/// Reads a quoted string. An unescaped line break ends it as invalid, and one with
/// a bad escape still reaches to its closing quote.
fn short_string(source: &[u8], pos: usize) -> (usize, bool) {
    let quote = source[pos];
    let mut from = pos + 1;
    loop {
        let at = find(source, from, |byte| byte == quote || byte == b'\\' || is_line_break(byte));
        match source.get(at) {
            Some(byte) if *byte == quote => return (at + 1, true),
            Some(b'\\') => {}
            _ => return (at, false),
        }
        let Some(after) = escape_end(source, at) else {
            let end = find(source, at, |byte| byte == quote || is_line_break(byte));
            return (if source.get(end) == Some(&quote) { end + 1 } else { end }, false);
        };
        from = after;
    }
}

/// The end of the longest run that can be a number. LuaJIT takes underscores
/// anywhere, and a sign right after an exponent marker.
fn number_end(source: &[u8], pos: usize) -> usize {
    let mut end = pos;
    loop {
        end = find(source, end, |byte| !is_name(byte) && byte != b'.');
        let last = source[pos..end].iter().rev().find(|byte| **byte != b'_');
        let ends_in_exponent = matches!(last, Some(b'e' | b'E' | b'p' | b'P'));
        if !ends_in_exponent || !matches!(source.get(end), Some(b'+' | b'-')) {
            return end;
        }
        end += 1;
    }
}

/// Whether `text` is digits with at most one `.` among them, then an exponent
/// where `marker` starts one.
fn is_float(text: &[u8], marker: u8, is_digit: fn(&u8) -> bool) -> bool {
    let (mantissa, exponent) = match text.iter().position(|byte| *byte == marker) {
        Some(at) => (&text[..at], Some(&text[at + 1..])),
        None => (text, None),
    };
    let dots = mantissa.iter().filter(|byte| **byte == b'.').count();
    let digits = mantissa.iter().filter(|byte| is_digit(byte)).count();
    let is_exponent = exponent.is_none_or(|digits| {
        let digits = digits.strip_prefix(b"+").or(digits.strip_prefix(b"-")).unwrap_or(digits);
        !digits.is_empty() && digits.iter().all(u8::is_ascii_digit)
    });
    dots <= 1 && digits > 0 && dots + digits == mantissa.len() && is_exponent
}

fn is_integer(text: &[u8]) -> bool {
    let (digits, is_digit): (&[u8], fn(&u8) -> bool) = if let Some(rest) = text.strip_prefix(b"0x") {
        (rest, u8::is_ascii_hexdigit)
    } else if let Some(rest) = text.strip_prefix(b"0b") {
        (rest, |byte| matches!(byte, b'0' | b'1'))
    } else {
        (text, u8::is_ascii_digit)
    };
    !digits.is_empty() && digits.iter().all(is_digit)
}

/// `ll` and `ull` make a 64-bit integer, so they follow only an integer. `i` makes
/// an imaginary number, and follows any.
fn is_number(literal: &[u8]) -> bool {
    let text: Vec<u8> =
        literal.iter().filter(|byte| **byte != b'_').map(u8::to_ascii_lowercase).collect();
    for suffix in [b"ull".as_slice(), b"llu", b"ll"] {
        if let Some(integer) = text.strip_suffix(suffix).filter(|rest| !rest.is_empty()) {
            return is_integer(integer);
        }
    }
    let text = text.strip_suffix(b"i").filter(|rest| !rest.is_empty()).unwrap_or(&text);
    let is_real = match text.strip_prefix(b"0x") {
        Some(rest) => is_float(rest, b'p', u8::is_ascii_hexdigit),
        None => is_float(text, b'e', u8::is_ascii_digit),
    };
    is_integer(text) || is_real
}

fn is_chunk_start(source: &[u8], pos: usize) -> bool {
    pos == 0 || pos == UTF8_BOM.len() && source.starts_with(UTF8_BOM)
}

/// The end of the `# line "file"` directive whose `#` is at `pos`, if it is one.
fn line_directive_end(source: &[u8], pos: usize) -> Option<usize> {
    let is_blank = |byte: u8| byte == b' ' || byte == b'\t';
    let number = find(source, pos + 1, |byte| !is_blank(byte));
    let number_end = find(source, number, |byte| !byte.is_ascii_digit());
    if number == number_end {
        return None;
    }
    let mut end = find(source, number_end, |byte| !is_blank(byte));
    if source.get(end) == Some(&b'"') {
        let (string_end, is_valid) = short_string(source, end);
        // An escaped line break is valid in a string but not in a directive.
        if !is_valid || source[end..string_end].iter().any(|byte| is_line_break(*byte)) {
            return None;
        }
        end = find(source, string_end, |byte| !is_blank(byte));
    }
    source.get(end).is_none_or(|byte| is_line_break(*byte)).then_some(end)
}

/// The kind and the end of the token at `pos`, which must lie inside the source.
/// The result is `None` when no token starts there.
fn scan(source: &[u8], pos: usize) -> Option<(TokenKind, usize)> {
    let byte = source[pos];
    let next = source.get(pos + 1).copied();
    if is_space(byte) {
        return Some((Whitespace, find(source, pos, |byte| !is_space(byte))));
    }
    if is_line_break(byte) {
        let end = if source[pos..].starts_with(b"\r\n") { pos + 2 } else { pos + 1 };
        return Some((Newline, end));
    }
    if is_name_start(byte) {
        let end = find(source, pos, |byte| !is_name(byte));
        return Some((keyword(&source[pos..end]).unwrap_or(Name), end));
    }
    if byte.is_ascii_digit() || byte == b'.' && next.is_some_and(|next| next.is_ascii_digit()) {
        let end = number_end(source, pos);
        return Some((if is_number(&source[pos..end]) { Number } else { Unexpected }, end));
    }
    if pos == 0 && source.starts_with(UTF8_BOM) {
        return Some((Bom, UTF8_BOM.len()));
    }
    if byte == b'#' {
        if is_chunk_start(source, pos) && next == Some(b'!') {
            return Some((Shebang, find(source, pos, is_line_break)));
        }
        let is_line_start = is_chunk_start(source, pos) || is_line_break(source[pos - 1]);
        let directive = if is_line_start { line_directive_end(source, pos) } else { None };
        return Some(directive.map_or((Hash, pos + 1), |end| (LineDirective, end)));
    }
    if byte == b'-' && next == Some(b'-') {
        let long = long_bracket(source, pos + 2, LongComment);
        return Some(long.unwrap_or_else(|| (Comment, find(source, pos, is_line_break))));
    }
    if byte == b'[' {
        return Some(long_bracket(source, pos, LongString).unwrap_or((LBracket, pos + 1)));
    }
    if byte == b'\'' || byte == b'"' {
        let (end, is_valid) = short_string(source, pos);
        return Some((if is_valid { String } else { Unexpected }, end));
    }
    let operator = OPERATORS.iter().find(|(text, _)| source[pos..].starts_with(text));
    operator.map(|(text, kind)| (*kind, pos + text.len()))
}

/// Finds the line and column of offsets.
#[derive(Clone)]
pub struct Lines {
    starts: Vec<usize>,
    last: usize,
}

impl Lines {
    fn new(source: &[u8]) -> Lines {
        let mut starts = vec![0];
        let mut pos = find(source, 0, is_line_break);
        while pos < source.len() {
            let start = line_break_end(source, pos);
            starts.push(start);
            pos = find(source, start, is_line_break);
        }
        Lines { starts, last: 0 }
    }

    pub fn position(&self, offset: usize) -> (u32, u32) {
        let line = self.starts.partition_point(|start| *start <= offset);
        (line as u32, (offset - self.starts[line - 1]) as u32 + 1)
    }

    /// The same, but faster for offsets that mostly grow.
    fn next_position(&mut self, offset: usize) -> (u32, u32) {
        while self.starts[self.last] > offset {
            self.last -= 1;
        }
        while self.starts.get(self.last + 1).is_some_and(|start| *start <= offset) {
            self.last += 1;
        }
        (self.last as u32 + 1, (offset - self.starts[self.last]) as u32 + 1)
    }

    fn span(&mut self, start: usize, end: usize) -> Span {
        let (line, column) = self.next_position(start);
        let (end_line, end_column) = self.next_position(end);
        Span { start: start as u32, end: end as u32, line, column, end_line, end_column }
    }
}

/// Reads one piece after the other. Bytes that start no token run together, so one
/// Unexpected token covers them all.
#[derive(Clone)]
struct Pieces<'a> {
    source: &'a [u8],
    lines: Lines,
    pos: usize,
}

impl Iterator for Pieces<'_> {
    type Item = Trivia;

    fn next(&mut self) -> Option<Trivia> {
        let start = self.pos;
        if start >= self.source.len() {
            return None;
        }
        let (kind, end) = scan(self.source, start).unwrap_or_else(|| {
            let end = (start + 1..self.source.len()).find(|at| scan(self.source, *at).is_some());
            (Unexpected, end.unwrap_or(self.source.len()))
        });
        self.pos = end;
        Some(Trivia { kind, span: self.lines.span(start, end) })
    }
}

fn pieces(source: &[u8]) -> Pieces<'_> {
    Pieces { source, lines: Lines::new(source), pos: 0 }
}

/// Reads one token at a time, only when something asks for it.
#[derive(Clone)]
pub struct Lexer<'a> {
    pieces: Pieces<'a>,
    /// The piece that ended the trivia after the last token.
    ahead: Option<Trivia>,
    peeked: Option<Token>,
    /// The trivia of the tokens so far, which the tokens name by index.
    pub trivia: Vec<Trivia>,
}

impl<'a> Lexer<'a> {
    pub fn new(source: &'a [u8]) -> Lexer<'a> {
        Lexer { pieces: pieces(source), ahead: None, peeked: None, trivia: Vec::new() }
    }

    pub fn peek(&mut self) -> &Token {
        if self.peeked.is_none() {
            self.peeked = Some(self.read());
        }
        self.peeked.as_ref().expect("a token was just read")
    }

    /// At the end of the source, this gives an Eof each time.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Token {
        let token = self.peek().clone();
        self.peeked = None;
        token
    }

    fn piece(&mut self) -> Option<Trivia> {
        self.ahead.take().or_else(|| self.pieces.next())
    }

    /// The trivia up to the first line break after a token belongs to it, and the
    /// rest to the next token.
    fn read(&mut self) -> Token {
        let leading = self.trivia.len() as u32;
        let mut piece = self.piece();
        while let Some(trivia) = piece.take_if(|piece| piece.kind.is_trivia()) {
            self.trivia.push(trivia);
            piece = self.piece();
        }
        let at = self.trivia.len() as u32;
        let Some(Trivia { kind, span }) = piece else {
            let end = self.pieces.source.len();
            let span = self.pieces.lines.span(end, end);
            return Token { kind: Eof, span, leading: leading..at, trailing: at..at };
        };
        self.ahead = self.pieces.next();
        while let Some(trivia) =
            self.ahead.take_if(|piece| piece.kind.is_trivia() && piece.kind != Newline)
        {
            self.trivia.push(trivia);
            self.ahead = self.pieces.next();
        }
        Token { kind, span, leading: leading..at, trailing: at..self.trivia.len() as u32 }
    }
}

/// The comments of a source, in order, and each dotted name that stands where code
/// can define it: after `function`, or before a `=` or a `,`. An example is `vim.g`
/// in `vim.g, vim.b = {}, {}`, and also in `f(vim.g, 1)`, which only the syntax
/// tree can tell apart.
pub struct Outline {
    pub comments: Vec<Trivia>,
    pub definable: std::collections::BTreeSet<Vec<u8>>,
    pub lines: Lines,
}

pub fn outline(source: &[u8]) -> Outline {
    let (mut comments, mut definable) = (Vec::new(), std::collections::BTreeSet::new());
    let mut pieces = pieces(source);
    // The last two tokens of code, the dotted name that ends at `last`, and the
    // token before that name.
    let (mut last, mut before) = (None, None);
    let mut path: Option<Vec<u8>> = None;
    let mut opener = None;
    for Trivia { kind, span } in pieces.by_ref() {
        if kind.is_comment() {
            comments.push(Trivia { kind, span });
        }
        if kind.is_trivia() {
            continue;
        }
        let text = &source[span.range()];
        if kind == Name {
            if last != Some(Dot) {
                (path, opener) = (Some(text.to_vec()), last);
            } else if let Some(path) = &mut path {
                path.push(b'.');
                path.extend_from_slice(text);
            }
        } else if kind != Dot || last != Some(Name) {
            let is_target = matches!(kind, Equal | Comma) || opener == Some(Function);
            if let Some(path) = path.take().filter(|_| before == Some(Dot) && is_target) {
                definable.insert(path);
            }
        }
        (last, before) = (Some(kind), last);
    }
    Outline { comments, definable, lines: pieces.lines }
}
