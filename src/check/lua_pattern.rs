//! What a constant Lua pattern says about its matches.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Capture {
    Text,
    /// A `()` capture.
    Position,
}

pub struct Pattern {
    pub captures: Vec<Capture>,
    /// Whether the pattern matches every string.
    pub always: bool,
}

/// Where the set that starts at `from`, just after its `[`, has its `]`.
fn set_end(pattern: &[u8], from: usize) -> usize {
    let mut at = from + usize::from(pattern.get(from) == Some(&b'^')) + 1;
    while at < pattern.len() && pattern[at] != b']' {
        at += if pattern[at] == b'%' { 2 } else { 1 };
    }
    at
}

pub fn read(pattern: &[u8]) -> Pattern {
    let mut out = Pattern { captures: Vec::new(), always: true };
    let mut at = usize::from(pattern.first() == Some(&b'^'));
    while at < pattern.len() {
        let next = pattern.get(at + 1);
        let last = match (pattern[at], next) {
            (b'(', Some(b')')) => {
                out.captures.push(Capture::Position);
                at += 2;
                continue;
            }
            (b'(', _) => {
                out.captures.push(Capture::Text);
                at += 1;
                continue;
            }
            (b')', _) => {
                at += 1;
                continue;
            }
            (b'%', Some(b'b')) => {
                out.always = false;
                at += 4;
                continue;
            }
            (b'%', Some(b'f')) => {
                out.always = false;
                at = set_end(pattern, at + 3) + 1;
                continue;
            }
            (b'%', _) => at + 1,
            (b'[', _) => set_end(pattern, at + 1),
            _ => at,
        };
        let suffix = pattern.get(last + 1);
        let is_optional = matches!(suffix, Some(b'*' | b'-' | b'?'));
        out.always &= is_optional;
        at = last + 1 + usize::from(is_optional || suffix == Some(&b'+'));
    }
    out
}
