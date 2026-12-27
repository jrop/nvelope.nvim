//! Writes values as Lua code.
use crate::number::format_g;
use crate::parser::{Lexer, TokenKind};
use std::cmp::Ordering;
use std::collections::BTreeMap;

/// What a file can hold as Lua code.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    String(Vec<u8>),
    Number(f64),
    Boolean(bool),
    Table(Fields),
}

pub type Fields = BTreeMap<Key, Value>;

/// Keys sort by type, numbers before strings, so that no output depends on the order
/// in which Lua walks a table.
#[derive(Clone, Debug)]
pub enum Key {
    Number(f64),
    String(Vec<u8>),
    Boolean(bool),
}

impl Key {
    fn rank(&self) -> u8 {
        match self {
            Key::Number(_) => 0,
            Key::String(_) => 1,
            Key::Boolean(_) => 2,
        }
    }
}

impl Ord for Key {
    fn cmp(&self, other: &Key) -> Ordering {
        match (self, other) {
            (Key::Number(a), Key::Number(b)) => a.total_cmp(b),
            (Key::String(a), Key::String(b)) => a.cmp(b),
            (Key::Boolean(a), Key::Boolean(b)) => a.cmp(b),
            _ => self.rank().cmp(&other.rank()),
        }
    }
}

impl PartialOrd for Key {
    fn partial_cmp(&self, other: &Key) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Key {
    fn eq(&self, other: &Key) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Key {}

/// `text` as `string.format('%q', text)` writes it in LuaJIT.
pub fn quote(text: &[u8]) -> Vec<u8> {
    let mut out = vec![b'"'];
    for (i, byte) in text.iter().enumerate() {
        match byte {
            b'"' | b'\\' | b'\n' => out.extend_from_slice(&[b'\\', *byte]),
            0..=31 | 127 => {
                let joins_digit = text.get(i + 1).is_some_and(u8::is_ascii_digit);
                let code = if joins_digit { format!("\\{byte:03}") } else { format!("\\{byte}") };
                out.extend_from_slice(code.as_bytes());
            }
            _ => out.push(*byte),
        }
    }
    out.push(b'"');
    out
}

/// `text` in quotes, on one line.
pub fn string(text: &[u8]) -> Vec<u8> {
    // The only raw line breaks in quotes are the ones after a backslash.
    quote(text).into_iter().map(|byte| if byte == b'\n' { b'n' } else { byte }).collect()
}

/// A number, with as many digits as it takes to read the same number back.
pub fn number(value: f64) -> String {
    let short = format_g(value, 14);
    if short.parse() == Ok(value) || !value.is_finite() { short } else { format_g(value, 17) }
}

pub fn is_name(text: &[u8]) -> bool {
    let first = Lexer::new(text).next();
    first.kind == TokenKind::Name && first.span.range() == (0..text.len())
}

/// `key` as it stands before the `=` of a table field.
pub fn key(key: &Key) -> Vec<u8> {
    let inner = match key {
        Key::String(name) if is_name(name) => return name.clone(),
        Key::String(name) => string(name),
        Key::Number(value) => number(*value).into_bytes(),
        Key::Boolean(value) => value.to_string().into_bytes(),
    };
    [b"[", &inner[..], b"]"].concat()
}

/// Whether the keys are 1, 2, and so on.
pub fn is_list(keys: impl Iterator<Item = Key>) -> bool {
    keys.zip(1..).all(|(key, index)| key == Key::Number(f64::from(index)))
}

pub fn write(value: &Value) -> Vec<u8> {
    write_indented(value, "")
}

fn write_indented(value: &Value, outer: &str) -> Vec<u8> {
    let fields = match value {
        Value::String(text) => return string(text),
        Value::Number(value) => return number(*value).into_bytes(),
        Value::Boolean(value) => return value.to_string().into_bytes(),
        Value::Table(fields) if fields.is_empty() => return b"{}".to_vec(),
        Value::Table(fields) => fields,
    };
    let is_list = is_list(fields.keys().cloned());
    let inner = format!("{outer}  ");
    let mut out = b"{\n".to_vec();
    for (name, item) in fields {
        out.extend_from_slice(inner.as_bytes());
        if !is_list {
            out.extend_from_slice(&key(name));
            out.extend_from_slice(b" = ");
        }
        out.extend_from_slice(&write_indented(item, &inner));
        out.extend_from_slice(b",\n");
    }
    out.extend_from_slice(outer.as_bytes());
    out.push(b'}');
    out
}
