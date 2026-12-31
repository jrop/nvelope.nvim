//! The comments that turn findings off and on, such as
//! `--- @diagnostic disable-next-line: need-check-nil`.
use super::finding::{Code, Finding};
use super::program::File;
use crate::parser::{Edit, Span};
use crate::types::docs::{Comment, without_comment};
use std::collections::{BTreeMap, BTreeSet};

/// A code as a comment writes it, which may not exist.
pub struct Written {
    pub name: String,
    pub start: usize,
}

impl Written {
    fn end(&self) -> usize {
        self.start + self.name.len()
    }
}

pub struct Disable {
    pub span: Span,
    pub action: String,
    /// It is empty for all codes.
    pub codes: Vec<Written>,
}

/// The codes of the findings that each comment turned off, by where the comment starts.
type Uses = BTreeMap<u32, BTreeSet<String>>;

const ACTIONS: [&str; 4] = ["disable", "enable", "disable-line", "disable-next-line"];

/// The text at the start of `source[from..]` whose bytes are all as `is` says.
fn run(source: &[u8], from: usize, is: impl Fn(&u8) -> bool) -> &[u8] {
    let rest = source.get(from..).unwrap_or_default();
    &rest[..rest.iter().take_while(|byte| is(byte)).count()]
}

fn is_blank(byte: &u8) -> bool {
    matches!(byte, b' ' | b'\t')
}

/// Where the text after `mark` starts, with blanks on both sides of it.
fn after(source: &[u8], from: usize, mark: u8) -> Option<usize> {
    let at = from + run(source, from, is_blank).len();
    (source.get(at) == Some(&mark)).then(|| at + 1 + run(source, at + 1, is_blank).len())
}

/// The codes from `start` on, with commas between them.
pub fn codes_at(source: &[u8], start: usize) -> Vec<Written> {
    let mut next = Some(start);
    let mut codes = Vec::new();
    while let Some(start) = next {
        let is_word = |byte: &u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-');
        let name = run(source, start, is_word);
        if !name.first().is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_') {
            break;
        }
        codes.push(Written { name: String::from_utf8_lossy(name).into_owned(), start });
        next = after(source, start + name.len(), b',');
    }
    codes
}

pub fn read(source: &[u8], comments: &[Comment]) -> Vec<Disable> {
    let mut out = Vec::new();
    for comment in comments.iter().filter(|comment| comment.tag(source) == "diagnostic") {
        let action = run(source, comment.pos, |byte| byte.is_ascii_alphabetic() || *byte == b'-');
        if action.is_empty() {
            continue;
        }
        let end = comment.pos + action.len();
        let codes = codes_at(source, after(source, end, b':').unwrap_or(end + run(source, end, is_blank).len()));
        out.push(Disable { span: comment.span, action: String::from_utf8_lossy(action).into_owned(), codes });
    }
    out
}

impl Disable {
    fn names(&self, code: &str) -> bool {
        self.codes.is_empty() || self.codes.iter().any(|named| named.name == code)
    }

    /// Whether the comment is about a line of `part`, the first and the last line of some code.
    fn covers(&self, part: &(u32, u32)) -> bool {
        let line = self.span.line;
        match &*self.action {
            "disable" => line <= part.1,
            "disable-line" => part.0 <= line && line <= part.1,
            "disable-next-line" => part.0 <= line + 1 && line < part.1,
            _ => false,
        }
    }
}

/// The comment that turns off the findings called `code` on `line`. One about that line alone
/// goes before one about the rest of the file.
pub fn find<'a>(comments: impl IntoIterator<Item = &'a Disable>, line: u32, code: &str) -> Option<&'a Disable> {
    let mut switch = None;
    for comment in comments.into_iter().filter(|comment| comment.names(code)) {
        match &*comment.action {
            "disable-line" if comment.span.line == line => return Some(comment),
            "disable-next-line" if comment.span.line + 1 == line => return Some(comment),
            "disable" | "enable" if comment.span.line <= line => switch = Some(comment),
            _ => {}
        }
    }
    switch.filter(|comment| comment.action == "disable")
}

/// Whether a comment turns off a finding, which that comment is then used for.
fn hides<'a>(comments: impl IntoIterator<Item = &'a Disable>, line: u32, code: &str, uses: &mut Uses) -> bool {
    let Some(comment) = find(comments, line, code) else { return false };
    uses.entry(comment.span.start).or_default().insert(code.to_string());
    true
}

/// Whether an `enable` comment follows a `disable` that it ends. Without a code, this is about
/// all of them.
fn ends_disable(earlier: &[Disable], code: Option<&str>) -> bool {
    let mut is_off = false;
    for comment in earlier {
        let is_about_all = comment.codes.is_empty();
        match &*comment.action {
            "disable" if code.is_none_or(|code| comment.names(code)) => is_off = true,
            "enable" if code.map_or(is_about_all, |code| comment.names(code)) => is_off = false,
            _ => {}
        }
    }
    is_off
}

/// Why the comment has no effect, or None when it has one.
fn problem(
    source: &[u8],
    comment: &Disable,
    earlier: &[Disable],
    used: Option<&BTreeSet<String>>,
) -> Option<(String, Option<Vec<Edit>>)> {
    if !ACTIONS.contains(&&*comment.action) {
        return Some((format!("`{}` is not an action of @diagnostic", comment.action), None));
    }
    let is_enable = comment.action == "enable";
    let verb = if is_enable { "on" } else { "off" };
    let removal = without_comment(source, comment.span);
    let (Some(first), Some(last)) = (comment.codes.first(), comment.codes.last()) else {
        let is_used = if is_enable { ends_disable(earlier, None) } else { used.is_some() };
        return (!is_used).then(|| (format!("this comment turns {verb} nothing"), Some(vec![removal])));
    };
    let is_used = |code: &&str| {
        used.is_some_and(|used| used.contains(*code)) || is_enable && ends_disable(earlier, Some(code))
    };
    let (kept, unused): (Vec<&str>, Vec<&str>) = comment.codes.iter().map(|code| &*code.name).partition(is_used);
    if unused.is_empty() {
        return None;
    }
    let fix = if kept.is_empty() {
        removal
    } else {
        Edit { start: first.start as u32, end: last.end() as u32, text: kept.join(", ").into_bytes() }
    };
    Some((format!("this comment turns {verb} no `{}`", unused.join("`, `")), Some(vec![fix])))
}

/// Leaves out the findings of a file that its comments turn off. With `reports_unused`, it adds
/// the comments, or the codes in them, that have no effect. A comment about code that is not
/// checked may have one for another version of the host.
pub fn apply(file: &File, mut findings: Vec<Finding>, reports_unused: bool) -> Vec<Finding> {
    let mut uses = Uses::new();
    findings.retain(|finding| !hides(&file.disables, finding.span.line, finding.code.name(), &mut uses));
    if reports_unused {
        let unchecked = file.learned.unchecked.borrow();
        let about_unchecked = |comment: &Disable| unchecked.iter().any(|part| comment.covers(part));
        findings.extend(unused(&file.path, &file.docs.source, &file.disables, uses, about_unchecked));
    }
    findings
}

fn unused(
    path: &str,
    source: &[u8],
    comments: &[Disable],
    mut uses: Uses,
    is_excused: impl Fn(&Disable) -> bool,
) -> Vec<Finding> {
    const CODE: Code = Code::UnusedDisable;
    let mut out = Vec::new();
    // A comment can turn off what is said about a later one, which makes it used. So the last
    // comment goes first.
    for (i, comment) in comments.iter().enumerate().rev().filter(|(_, comment)| !is_excused(comment)) {
        let Some((message, fix)) = problem(source, comment, &comments[..i], uses.get(&comment.span.start)) else {
            continue;
        };
        let names_itself = !comment.codes.is_empty() && comment.names(CODE.name());
        let others = comments[..i].iter().chain(&comments[i + 1..]);
        if !names_itself && !hides(others, comment.span.line, CODE.name(), &mut uses) {
            out.push(Finding { path: path.to_string(), span: comment.span, code: CODE, message, fix });
        }
    }
    out
}
