//! Reads what a single node says: the name, the path, or the value that it writes.
use super::ast::{Kind, NodeId, Op, Tree};
use super::lexer::code_point;

/// The value that a literal writes.
#[derive(Clone, Debug, PartialEq)]
pub enum Constant {
    Nil,
    Boolean(bool),
    Number(f64),
    String(Vec<u8>),
}

impl Constant {
    pub fn is_true(&self) -> bool {
        !matches!(self, Constant::Nil | Constant::Boolean(false))
    }
}

impl Tree {
    /// `node` without the parentheses around it.
    pub fn strip(&self, mut node: NodeId) -> NodeId {
        while let Kind::Paren { expression, .. } = self.kind(node) {
            node = *expression;
        }
        node
    }

    /// The name, when `node` is a plain name.
    pub fn name_of(&self, node: NodeId) -> Option<&[u8]> {
        matches!(self.kind(node), Kind::Name { .. }).then(|| self.node_text(node))
    }

    /// The path that `node` spells, such as `vim.api.nvim_echo`, and the name that it
    /// starts with.
    pub fn dotted(&self, node: NodeId) -> Option<(Vec<u8>, NodeId)> {
        if let Kind::Index { left, op: Op::Dot, right, .. } = self.kind(node) {
            let (path, root) = self.dotted(*left)?;
            return Some(([&path, &b"."[..], self.name_of(*right)?].concat(), root));
        }
        Some((self.name_of(node)?.to_vec(), node))
    }

    /// The value of a literal. A 64-bit or imaginary number, such as `1LL`, has none,
    /// because it is not a plain Lua value.
    pub fn constant(&self, node: NodeId) -> Option<Constant> {
        Some(match self.kind(node) {
            Kind::Nil { .. } => Constant::Nil,
            Kind::Boolean { .. } => Constant::Boolean(self.node_text(node) == b"true"),
            Kind::Number { .. } => Constant::Number(number(self.node_text(node))?),
            Kind::String { .. } => Constant::String(string(self.node_text(node))),
            _ => return None,
        })
    }

    /// The value of a string literal.
    pub fn string_value(&self, node: NodeId) -> Option<Vec<u8>> {
        match self.constant(node)? {
            Constant::String(value) => Some(value),
            _ => None,
        }
    }
}

fn digit(byte: u8) -> f64 {
    f64::from((byte as char).to_digit(16).unwrap_or(0))
}

/// The value of `<digits>[.<digits>][p<exponent>]`, in hexadecimal.
fn hexadecimal(text: &str) -> f64 {
    if let Ok(value) = u64::from_str_radix(text, 16) {
        return value as f64;
    }
    let (mantissa, exponent) = text.split_once('p').unwrap_or((text, "0"));
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let value = whole.bytes().chain(fraction.bytes()).fold(0.0, |value, byte| value * 16.0 + digit(byte));
    let exponent: i32 = exponent.parse().unwrap_or(i32::MAX);
    let exponent = exponent.saturating_sub(4 * fraction.len() as i32);
    // Alone, a power such as 2^-1050 is too small for its reciprocal, so it goes in halves.
    value * 2f64.powi(exponent / 2) * 2f64.powi(exponent - exponent / 2)
}

/// The value of a number, unless it is a 64-bit integer or an imaginary number.
pub fn number(text: &[u8]) -> Option<f64> {
    let text: String =
        text.iter().filter(|byte| **byte != b'_').map(|byte| byte.to_ascii_lowercase() as char).collect();
    if let Some(digits) = text.strip_prefix("0b") {
        return u64::from_str_radix(digits, 2).ok().map(|value| value as f64);
    }
    if text.ends_with(['l', 'u', 'i']) {
        return None;
    }
    match text.strip_prefix("0x") {
        Some(digits) => Some(hexadecimal(digits)),
        None => text.parse().ok(),
    }
}

/// How many bytes the line break at the start of `text` takes, or 0.
fn line_break(text: &[u8]) -> usize {
    match text {
        [b'\r', b'\n', ..] | [b'\n', b'\r', ..] => 2,
        [b'\r' | b'\n', ..] => 1,
        _ => 0,
    }
}

fn long_string(text: &[u8]) -> Vec<u8> {
    let bracket = 2 + text[1..].iter().take_while(|byte| **byte == b'=').count();
    let mut rest = &text[bracket..text.len() - bracket];
    rest = &rest[line_break(rest)..];
    let mut out = Vec::with_capacity(rest.len());
    while let Some(byte) = rest.first() {
        let width = line_break(rest);
        out.push(if width > 0 { b'\n' } else { *byte });
        rest = &rest[width.max(1)..];
    }
    out
}

/// The value of a string literal that the lexer accepted, as it is written.
fn string(text: &[u8]) -> Vec<u8> {
    if text[0] == b'[' {
        return long_string(text);
    }
    let mut rest = &text[1..text.len() - 1];
    let mut out = Vec::with_capacity(rest.len());
    while let Some(at) = rest.iter().position(|byte| *byte == b'\\') {
        out.extend_from_slice(&rest[..at]);
        rest = &rest[at + 1..];
        let (value, width) = match rest[0] {
            b'a' => (7, 1),
            b'b' => (8, 1),
            b'f' => (12, 1),
            b'n' => (b'\n', 1),
            b'r' => (b'\r', 1),
            b't' => (b'\t', 1),
            b'v' => (11, 1),
            b'x' => ((digit(rest[1]) * 16.0 + digit(rest[2])) as u8, 3),
            b'0'..=b'9' => {
                let digits = rest.iter().take(3).take_while(|byte| byte.is_ascii_digit());
                let (value, width) = digits.fold((0u32, 0), |(value, width), byte| {
                    (value * 10 + u32::from(byte - b'0'), width + 1)
                });
                (value as u8, width)
            }
            b'z' => {
                let is_space = |byte: &&u8| byte.is_ascii_whitespace() || **byte == 11;
                rest = &rest[1 + rest[1..].iter().take_while(is_space).count()..];
                continue;
            }
            b'u' => {
                let length = rest.iter().take_while(|byte| **byte != b'}').count();
                let code = code_point(&rest[2..length]).unwrap_or('\u{FFFD}');
                out.extend_from_slice(code.encode_utf8(&mut [0; 4]).as_bytes());
                rest = &rest[length + 1..];
                continue;
            }
            b'\r' | b'\n' => (b'\n', line_break(rest)),
            other => (other, 1),
        };
        out.push(value);
        rest = &rest[width..];
    }
    out.extend_from_slice(rest);
    out
}
