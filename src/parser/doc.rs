//! Pretty printing after Wadler's "A prettier printer". A `Doc` describes a text and
//! the places where it may break. `render` picks the breaks that fit a width.
use std::rc::Rc;

#[derive(Clone, Debug)]
pub enum Doc<'a> {
    Text(&'a [u8]),
    Owned(Rc<[u8]>),
    /// Prints its parts in order.
    List(Rc<[Doc<'a>]>),
    /// Prints `flat` when its group stays on one line.
    Line { flat: &'static [u8] },
    HardLine,
    Indent(Rc<Doc<'a>>),
    /// Prints on one line when it fits, and otherwise breaks each of its own lines.
    /// A broken group breaks even when it fits.
    Group { content: Rc<Doc<'a>>, broken: bool, ends_in_comment: bool },
    /// Prints the first option whose first line fits, else the last option. The first
    /// option is the flattest one, and the second breaks earliest.
    Choice(Rc<[Doc<'a>]>),
    /// Prints only when its group breaks.
    IfBroken(&'static [u8]),
    /// A `--` comment. It waits for the next line break, so that no code can end up
    /// inside it, and the next line of its group cannot stay flat.
    LineComment(&'a [u8]),
}

pub const LINE: Doc<'static> = Doc::Line { flat: b" " };
pub const SOFT_LINE: Doc<'static> = Doc::Line { flat: b"" };

const INDENT: usize = 2;

impl<'a> From<&'a str> for Doc<'a> {
    fn from(text: &'a str) -> Self {
        Doc::Text(text.as_bytes())
    }
}

impl<'a> From<Vec<Doc<'a>>> for Doc<'a> {
    fn from(parts: Vec<Doc<'a>>) -> Self {
        Doc::List(parts.into())
    }
}

/// A list of docs, from anything that is one.
macro_rules! docs {
    ($($part:expr),* $(,)?) => { $crate::parser::doc::Doc::from(vec![$($crate::parser::doc::Doc::from($part)),*]) };
}
pub(super) use docs;

struct Scan {
    /// Whether a line in the doc cannot stay flat.
    breaks: bool,
    ends_in_comment: bool,
}

impl<'a> Doc<'a> {
    fn scan(&self, after_comment: bool) -> Scan {
        let stays = |ends_in_comment| Scan { breaks: false, ends_in_comment };
        match self {
            Doc::Text(_) | Doc::Owned(_) | Doc::IfBroken(_) => stays(after_comment),
            Doc::Line { .. } => Scan { breaks: after_comment, ends_in_comment: false },
            Doc::HardLine => Scan { breaks: true, ends_in_comment: false },
            Doc::LineComment(_) => stays(true),
            Doc::Group { broken, ends_in_comment, .. } => {
                Scan { breaks: *broken, ends_in_comment: after_comment || *ends_in_comment }
            }
            Doc::Indent(content) => content.scan(after_comment),
            Doc::Choice(options) => options[0].scan(after_comment),
            Doc::List(parts) => parts.iter().fold(stays(after_comment), |before, part| {
                let scan = part.scan(before.ends_in_comment);
                Scan { breaks: before.breaks || scan.breaks, ..scan }
            }),
        }
    }

    pub fn must_break(&self) -> bool {
        self.scan(false).breaks
    }

    pub fn ends_in_comment(&self) -> bool {
        self.scan(false).ends_in_comment
    }
}

pub fn indent<'a>(content: impl Into<Doc<'a>>) -> Doc<'a> {
    Doc::Indent(Rc::new(content.into()))
}

pub fn group(content: Doc, broken: bool) -> Doc {
    let Scan { breaks, ends_in_comment } = content.scan(false);
    Doc::Group { content: Rc::new(content), broken: broken || breaks, ends_in_comment }
}

pub fn choice<const N: usize>(options: [Doc; N]) -> Doc {
    Doc::Choice(Rc::new(options))
}

pub fn join<'a>(docs: &[Doc<'a>], separator: impl Into<Doc<'a>>) -> Doc<'a> {
    let separator = separator.into();
    let mut out = Vec::with_capacity(docs.len() * 2);
    for (i, doc) in docs.iter().enumerate() {
        if i > 0 {
            out.push(separator.clone());
        }
        out.push(doc.clone());
    }
    out.into()
}

#[derive(Clone, Copy)]
struct Item<'d, 'a> {
    indent: usize,
    flat: bool,
    docs: &'d [Doc<'a>],
}

impl<'d, 'a> Item<'d, 'a> {
    fn with(self, doc: &'d Doc<'a>) -> Self {
        Item { docs: std::slice::from_ref(doc), ..self }
    }

    /// Splits off the first doc, and keeps the others on `stack` for later.
    fn first(self, stack: &mut Vec<Self>) -> Option<&'d Doc<'a>> {
        let (first, others) = self.docs.split_first()?;
        if !others.is_empty() {
            stack.push(Item { docs: others, ..self });
        }
        Some(first)
    }
}

/// Whether the first line of `candidate`, and what follows it on that line, fits. A
/// candidate that starts with a line break is measured from the line after it.
fn fits(candidate: Item, rest: &[Item], mut column: usize, width: usize) -> bool {
    let mut stack = vec![candidate];
    let mut rest = rest.iter().rev();
    let mut at_start = true;
    while column <= width {
        let Some(item) = stack.pop().or_else(|| rest.next().copied()) else { return true };
        let Some(doc) = item.first(&mut stack) else { continue };
        let is_flat_line = matches!(doc, Doc::Line { .. }) && item.flat;
        match doc {
            Doc::Text(_) | Doc::Owned(_) => {
                let text = text_of(doc);
                if let Some(line_end) = text.iter().position(|byte| *byte == b'\n') {
                    return column + line_end <= width;
                }
                column += text.len();
                at_start = at_start && text.is_empty();
            }
            Doc::Line { flat } if is_flat_line => {
                column += flat.len();
                at_start = false;
            }
            Doc::Line { .. } | Doc::HardLine => {
                if !at_start {
                    return true;
                }
                (column, at_start) = (item.indent, false);
            }
            Doc::List(parts) => stack.push(Item { docs: parts, ..item }),
            Doc::Indent(content) => {
                stack.push(Item { indent: item.indent + INDENT, ..item.with(content) });
            }
            Doc::Group { content, broken, .. } => {
                stack.push(Item { flat: !broken, ..item.with(content) });
            }
            Doc::Choice(options) => stack.push(item.with(&options[usize::from(!item.flat)])),
            Doc::IfBroken(text) if !item.flat => column += text.len(),
            Doc::IfBroken(_) | Doc::LineComment(_) => {}
        }
    }
    false
}

fn text_of<'d>(doc: &'d Doc) -> &'d [u8] {
    match doc {
        Doc::Text(text) => text,
        Doc::Owned(text) => text,
        _ => b"",
    }
}

#[derive(Default)]
struct Output<'a> {
    text: Vec<u8>,
    column: usize,
    /// Whether the last write was one space, so a comment needs no other.
    ends_in_space: bool,
    comments: Vec<&'a [u8]>,
    /// The indentation of a line that has no text yet.
    pending_indent: Option<usize>,
    line_indent: usize,
}

impl Output<'_> {
    fn write(&mut self, text: &[u8]) {
        if text.is_empty() {
            return;
        }
        if let Some(indent) = self.pending_indent.take() {
            self.text.resize(self.text.len() + indent, b' ');
            self.line_indent = indent;
        }
        self.text.extend_from_slice(text);
        self.ends_in_space = text == b" ";
        self.column = match text.iter().rposition(|byte| *byte == b'\n') {
            Some(line_end) => text.len() - line_end - 1,
            None => self.column + text.len(),
        };
    }

    fn break_line(&mut self, indent: usize) {
        self.text.push(b'\n');
        self.ends_in_space = false;
        (self.column, self.pending_indent) = (indent, Some(indent));
    }

    /// Prints the waiting comments, the first beside the code before it.
    fn flush_comments(&mut self) {
        let indent = self.pending_indent.unwrap_or(self.line_indent);
        for (i, comment) in std::mem::take(&mut self.comments).into_iter().enumerate() {
            if i > 0 {
                self.break_line(indent);
            }
            if self.pending_indent.is_none() && !self.text.is_empty() && !self.ends_in_space {
                self.write(b" ");
            }
            self.write(comment);
        }
    }
}

pub fn render(doc: &Doc, width: usize) -> Vec<u8> {
    let mut out = Output::default();
    let mut stack = vec![Item { indent: 0, flat: false, docs: std::slice::from_ref(doc) }];
    while let Some(item) = stack.pop() {
        let Some(doc) = item.first(&mut stack) else { continue };
        match doc {
            Doc::Text(_) | Doc::Owned(_) => out.write(text_of(doc)),
            Doc::Line { flat } if item.flat => out.write(flat),
            Doc::Line { .. } | Doc::HardLine => {
                out.flush_comments();
                out.break_line(item.indent);
            }
            Doc::LineComment(text) => out.comments.push(text),
            Doc::IfBroken(text) if !item.flat => out.write(text),
            Doc::IfBroken(_) => {}
            Doc::List(parts) => stack.push(Item { docs: parts, ..item }),
            Doc::Indent(content) => {
                stack.push(Item { indent: item.indent + INDENT, ..item.with(content) });
            }
            Doc::Group { content, broken, .. } => {
                let flat = Item { flat: true, ..item.with(content) };
                let stays_flat = !broken && (item.flat || fits(flat, &stack, out.column, width));
                stack.push(Item { flat: stays_flat, ..flat });
            }
            Doc::Choice(options) => {
                let fits_here = |option: &&Doc| {
                    let flat = Item { flat: true, docs: std::slice::from_ref(*option), ..item };
                    item.flat || fits(flat, &stack, out.column, width)
                };
                let (last, others) = options.split_last().expect("a choice has options");
                stack.push(item.with(others.iter().find(fits_here).unwrap_or(last)));
            }
        }
    }
    out.flush_comments();
    out.text
}
