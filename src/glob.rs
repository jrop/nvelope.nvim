//! Matches paths against the globs of the Language Server Protocol: `*` and `?` stay
//! in one path segment, `**` is any number of segments, `{a,b}` is a choice, and
//! `[a-z]` and `[!a-z]` are ranges.
use crate::{Result, bail};

#[derive(Clone, Debug)]
enum Token {
    Literal(char),
    Any,
    Class { negated: bool, ranges: Vec<(char, char)> },
    Star,
    /// `**/`
    Segments,
    /// `**` at the end
    Rest,
}

/// Matches a path that one of its alternatives matches.
#[derive(Debug)]
pub struct Glob(Vec<Vec<Token>>);

/// The alternatives of the `{...}` at the start of `text`, and what follows it.
fn choices(text: &str) -> Option<(Vec<&str>, &str)> {
    let (mut depth, mut from, mut out) = (0, 1, Vec::new());
    let mut chars = text.char_indices();
    while let Some((at, char)) = chars.next() {
        match char {
            '\\' => {
                chars.next()?;
            }
            '{' => depth += 1,
            ',' if depth == 1 => {
                out.push(&text[from..at]);
                from = at + 1;
            }
            '}' if depth == 1 => {
                out.push(&text[from..at]);
                return (out.len() > 1).then_some((out, &text[at + 1..]));
            }
            '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// The first `{` outside a `[...]`.
fn first_brace(text: &str) -> Option<usize> {
    let mut chars = text.char_indices();
    while let Some((at, char)) = chars.next() {
        match char {
            '\\' => {
                chars.next();
            }
            '[' => {
                chars.find(|(_, char)| *char == ']')?;
            }
            '{' => return Some(at),
            _ => {}
        }
    }
    None
}

/// `text` once for each way to choose from its braces.
fn expand(text: &str) -> Option<Vec<String>> {
    let Some(at) = first_brace(text) else { return Some(vec![text.to_string()]) };
    let (choices, rest) = choices(&text[at..])?;
    let mut out = Vec::new();
    for choice in choices {
        out.extend(expand(&format!("{}{choice}{rest}", &text[..at]))?);
    }
    Some(out)
}

/// The ranges of a `[...]` whose `[` is already read.
fn class(chars: &mut std::iter::Peekable<std::str::Chars>) -> Option<Token> {
    let negated = chars.next_if_eq(&'!').is_some();
    let mut ranges = Vec::new();
    loop {
        let from = chars.next()?;
        if from == ']' {
            return Some(Token::Class { negated, ranges });
        }
        let mut ahead = chars.clone();
        let to = ahead.next_if_eq(&'-').and_then(|_| ahead.next()).filter(|to| *to != ']');
        if to.is_some() {
            *chars = ahead;
        }
        ranges.push((from, to.unwrap_or(from)));
    }
}

fn tokens(text: &str) -> Option<Vec<Token>> {
    let mut out: Vec<Token> = Vec::new();
    let mut chars = text.chars().peekable();
    let mut starts_segment = true;
    while let Some(char) = chars.next() {
        let is_start = std::mem::replace(&mut starts_segment, char == '/');
        out.push(match char {
            '*' if chars.next_if_eq(&'*').is_none() => Token::Star,
            '*' if !is_start => return None,
            '*' => match chars.next() {
                None => Token::Rest,
                Some('/') => {
                    starts_segment = true;
                    Token::Segments
                }
                Some(_) => return None,
            },
            '?' => Token::Any,
            '[' => class(&mut chars)?,
            '\\' => Token::Literal(chars.next()?),
            ']' | '{' | '}' => return None,
            char => Token::Literal(char),
        });
    }
    Some(out)
}

/// `text` after each place where a path segment of it ends, itself included.
fn after_segments(text: &str) -> impl Iterator<Item = &str> {
    std::iter::once(text).chain(text.match_indices('/').map(|(at, _)| &text[at + 1..]))
}

fn matches(tokens: &[Token], text: &str) -> bool {
    let Some((token, tokens)) = tokens.split_first() else { return text.is_empty() };
    let next = text.chars().next();
    let rest = &text[next.map_or(0, char::len_utf8)..];
    let in_segment = next.is_some_and(|next| next != '/');
    match token {
        Token::Literal(char) => next == Some(*char) && matches(tokens, rest),
        Token::Any => in_segment && matches(tokens, rest),
        Token::Class { negated, ranges } => {
            let is_in = next.is_some_and(|next| ranges.iter().any(|(from, to)| (*from..=*to).contains(&next)));
            in_segment && is_in != *negated && matches(tokens, rest)
        }
        Token::Star => {
            let segment = text.find('/').unwrap_or(text.len());
            let mut ends = text[..segment].char_indices().map(|(at, _)| at).chain([segment]);
            ends.any(|at| matches(tokens, &text[at..]))
        }
        Token::Segments => after_segments(text).any(|text| matches(tokens, text)),
        Token::Rest => true,
    }
}

impl Glob {
    pub fn new(text: &str) -> Result<Glob> {
        let alternatives = expand(text).and_then(|all| all.iter().map(|text| tokens(text)).collect());
        match alternatives {
            Some(alternatives) => Ok(Glob(alternatives)),
            None => bail!("Invalid glob: {text}"),
        }
    }

    pub fn matches(&self, path: &str) -> bool {
        self.0.iter().any(|tokens| matches(tokens, path))
    }
}
