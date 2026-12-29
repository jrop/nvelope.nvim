//! Says which names can come at a place in the code: the members of the value before a `.` or a
//! `:`, the fields that a table can have, the modules in a `require`, or else the variables.
use super::Checker;
use super::definition::{each_node, name_at, required_at};
use super::origins::is_word;
use super::relate::Lookup;
use super::types::{Kind as TypeKind, Type};
use crate::literal::{Key, is_name};
use crate::parser::{Kind, NodeId, Token, Tree, Trivia, scope};
use std::collections::BTreeMap;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompletionKind {
    Field,
    Function,
    Method,
    Module,
    Variable,
}

pub struct Completion {
    pub name: String,
    pub kind: CompletionKind,
    /// The type as code.
    pub detail: String,
    /// The text above a function.
    pub text: String,
}

pub struct Completions {
    /// With the best ones first.
    pub items: Vec<Completion>,
    /// The bytes that an item takes the place of, when they are not just the word at the cursor.
    pub replaces: Option<Range<usize>>,
}

/// What reads a member of a value.
#[derive(Clone, Copy, PartialEq)]
enum Operator {
    Dot,
    Colon,
}

/// The operator at the end of the text between an object and the cursor, which can also have
/// a part of a name: `.`, `:`, and both after a `?.`.
fn typed_operator(typed: &[u8]) -> Option<Operator> {
    let name = typed.iter().rev().take_while(|byte| is_word(**byte)).count();
    let (last, rest) = typed[..typed.len() - name].trim_ascii_end().split_last()?;
    let rest = rest.strip_suffix(b".").unwrap_or(rest);
    if !rest.iter().all(|byte| byte.is_ascii_whitespace() || *byte == b'?') {
        return None;
    }
    match last {
        b'.' => Some(Operator::Dot),
        b':' => Some(Operator::Colon),
        _ => None,
    }
}

struct Member {
    object: NodeId,
    operator: Operator,
    /// Whether the name after the operator comes after the cursor.
    is_later: bool,
}

/// Finds the expression whose field or method the cursor is at, such as `box` in `box.na|me`
/// and in `box.|`.
fn member_at(tree: &Tree, at: usize) -> Option<Member> {
    let mut found = None;
    each_node(tree, |node, _| {
        let Kind::Index { left, right, .. } = tree.kind(node) else { return };
        if !matches!(tree.kind(*right), Kind::Name { .. }) {
            return;
        }
        let (object, name) = (tree.span(*left).range(), tree.span(*right).range());
        if at < object.end {
            return;
        }
        if at > name.end {
            // Spaces can come between the operator and a name that is still missing.
            let is_blank = tree.source[name.end..at].iter().all(u8::is_ascii_whitespace);
            if !name.is_empty() || !is_blank {
                return;
            }
        }
        if let Some(operator) = typed_operator(&tree.source[object.end..at]) {
            found = Some(Member { object: *left, operator, is_later: at < name.start });
        }
    });
    found
}

/// A place in a table constructor where a key can be, such as `na|` in `{ size = 1, na| }`.
struct KeyPlace {
    table: NodeId,
    /// The part of a name that is there.
    word: Range<usize>,
    /// Whether an `=` follows the name.
    has_value: bool,
}

fn key_place(tree: &Tree, at: usize) -> Option<KeyPlace> {
    let source = &tree.source;
    let start = at - source[..at].iter().rev().take_while(|byte| is_word(**byte)).count();
    let end = at + source[at..].iter().take_while(|byte| is_word(**byte)).count();
    let in_comment = |trivia: &Trivia| {
        let span = trivia.span.range();
        trivia.kind.is_comment() && span.start < at && at <= span.end
    };
    if source.get(start).is_some_and(u8::is_ascii_digit) || tree.trivia.iter().any(in_comment) {
        return None;
    }
    // A key comes right after the `{` or a separator.
    let is_before = |token: &Token| !token.span.range().is_empty() && token.span.end as usize <= start;
    let before = tree.tokens.iter().rposition(is_before)?;
    let is_inside = tree.tokens.get(before + 1).is_some_and(|next| (next.span.start as usize) < start);
    if is_inside {
        return None;
    }
    let mut table = None;
    each_node(tree, |node, _| {
        if let Kind::Table { open, fields, .. } = tree.kind(node)
            && (open.0 as usize == before || fields.separators.iter().any(|token| token.0 as usize == before))
        {
            table = Some(node);
        }
    });
    let after = source[end..].trim_ascii_start();
    let has_value = start < end && after.starts_with(b"=") && !after.starts_with(b"==");
    Some(KeyPlace { table: table?, word: start..end, has_value })
}

/// A string in quotes that the cursor is in.
struct Quoted {
    /// The bytes between the quotes, up to the cursor when nothing closes the string.
    text: Range<usize>,
    is_closed: bool,
}

fn quoted_at(tree: &Tree, at: usize) -> Option<Quoted> {
    let tokens = tree.tokens.iter().map(|token| token.span.range());
    // The parser leaves out a string that nothing closes.
    let mut spans = tokens.chain(tree.trivia.iter().map(|trivia| trivia.span.range()));
    spans.find_map(|span| {
        let quote = tree.source.get(span.start).filter(|byte| matches!(byte, b'\'' | b'"'))?;
        let start = span.start + 1;
        let is_closed = span.len() > 1 && tree.source[span.end - 1] == *quote;
        let end = if is_closed { span.end - 1 } else { span.end };
        let text = start..if is_closed { end } else { at };
        (start..=end).contains(&at).then_some(Quoted { text, is_closed })
    })
}

impl Checker {
    /// Whether `object:name()` can pass the object to a function.
    fn takes(&self, function: &Type, object: &Type) -> bool {
        self.calls(function).iter().filter_map(|call| call.function()).any(|call| {
            let wanted = match call.params.first() {
                Some(first) => first.ty.clone(),
                None if call.vararg.is_none() => return false,
                None => call.vararg.clone(),
            };
            wanted.is_none_or(|wanted| matches!(wanted.kind, TypeKind::Var { .. }) || self.is_sub(object, &wanted))
        })
    }

    fn completion(&self, name: &str, t: Option<&Type>, operator: Option<Operator>) -> Completion {
        let name = name.to_string();
        let Some(t) = t else {
            return Completion { name, kind: CompletionKind::Variable, detail: String::new(), text: String::new() };
        };
        let value = self.force(&self.non_nil(t));
        let kind = match operator {
            _ if value.is_namespace() => CompletionKind::Module,
            Some(Operator::Colon) if value.is_fn() => CompletionKind::Method,
            _ if value.is_fn() => CompletionKind::Function,
            Some(_) => CompletionKind::Field,
            None => CompletionKind::Variable,
        };
        Completion { name, kind, detail: self.signature_of(t), text: self.text_above(&value) }
    }

    /// The members of the value in `node`.
    fn member_completions(&self, path: &str, node: NodeId, operator: Operator) -> Vec<Completion> {
        let file = self.read(path);
        let Some(object) = file.learned.names.borrow().get(&node).cloned() else { return Vec::new() };
        let object = self.non_nil(&object);
        // What this file adds to a table of another file is part of the table here.
        self.seen_from(&file, || {
            let mut out = Vec::new();
            for name in self.member_names(&object).into_iter().filter(|name| is_name(name)) {
                let Some(member) = self.member_type(&object, &Lookup::Name(Key::String(name.clone()))) else {
                    continue;
                };
                let value = self.force(&self.non_nil(&member));
                if operator == Operator::Dot || value.is_fn() && self.takes(&value, &object) {
                    out.push(self.completion(&String::from_utf8_lossy(&name), Some(&member), Some(operator)));
                }
            }
            out
        })
    }

    /// The fields that a table does not have yet, by the type that its place wants.
    fn field_completions(&self, path: &str, place: &KeyPlace) -> Vec<Completion> {
        let file = self.read(path);
        let tree = file.tree();
        let Some(want) = file.learned.wanted.borrow().get(&place.table).cloned() else { return Vec::new() };
        let Kind::Table { fields, .. } = tree.kind(place.table) else { return Vec::new() };
        let mut given = BTreeMap::new();
        for field in &fields.items {
            if let Kind::NamedField { key, value, .. } = tree.kind(*field)
                && tree.span(*key).range() != place.word
            {
                given.insert(Key::String(tree.node_text(*key).to_vec()), *value);
            }
        }
        self.seen_from(&file, || {
            let mut out = BTreeMap::new();
            for option in self.members(&self.non_nil(&want)) {
                if !self.takes_fields(tree, &option, &given) {
                    continue;
                }
                for (key, field) in self.fields(&option).unwrap_or_default() {
                    let Key::String(name) = &key else { continue };
                    if !is_name(name) || given.contains_key(&key) || out.contains_key(name) {
                        continue;
                    }
                    let t = self.optional_if(field.ty, field.optional);
                    let mut found = self.completion(&String::from_utf8_lossy(name), Some(&t), Some(Operator::Dot));
                    let text = self.field_text(&option, name);
                    if !text.is_empty() {
                        found.text = text;
                    }
                    out.insert(name.clone(), found);
                }
            }
            out.into_values().collect()
        })
    }

    /// The names that can come where a key can be: a field, or a variable whose value is an item.
    fn key_completions(&self, path: &str, place: &KeyPlace) -> Vec<Completion> {
        if place.has_value {
            return self.field_completions(path, place);
        }
        let full = self.full_path(path);
        let source = self.text(&full);
        let Range { start, end } = place.word;
        // The part of a name is not an item yet, and it would hide what the table wants.
        let without = [&source[..start], &source[end..]].concat();
        let mut out = self.with_text(&full, without, || {
            let place = key_place(&self.source(&full).tree, start);
            place.map(|place| self.field_completions(path, &place)).unwrap_or_default()
        });
        out.extend(self.name_completions(path, end));
        out
    }

    /// The variables in scope at a name, and then the globals.
    fn variable_completions(&self, path: &str, node: NodeId) -> Vec<Completion> {
        let file = self.read(path);
        let tree = file.tree();
        let scope = scope(tree, Some(node));
        let Some(visible) = &scope.visible else { return Vec::new() };
        let visible: BTreeMap<_, _> = visible.iter().collect();
        self.seen_from(&file, || {
            let mut out = Vec::new();
            for (name, binding) in &visible {
                let binding = &scope.bindings[binding.0 as usize];
                // Nothing declares `self`, so its type is the one where the code reads it.
                let place = binding.declaration.or(binding.reads.first().copied());
                let t = place.and_then(|place| file.learned.names.borrow().get(&place).cloned());
                if is_name(name) {
                    out.push(self.completion(&String::from_utf8_lossy(name), t.as_ref(), None));
                }
            }
            for name in self.global_names() {
                if !visible.contains_key(&name.as_bytes())
                    && let Some(t) = self.global(&name)
                {
                    out.push(self.completion(&name, Some(&t), None));
                }
            }
            out
        })
    }

    /// Answers a question as if some text were at a place.
    fn with_added<T>(&self, path: &str, at: usize, added: &str, read: impl FnOnce() -> T) -> T {
        let source = self.text(path);
        self.with_text(path, [&source[..at], added.as_bytes(), &source[at..]].concat(), read)
    }

    /// The modules that the `require` around a string at the byte `at` can load.
    fn module_completions(&self, path: &str, at: usize) -> Vec<Completion> {
        let file = self.read(path);
        if required_at(&file, at).is_none() {
            return Vec::new();
        }
        let below_root = |path: String| path.strip_prefix(&format!("{}/", self.root)).map(str::to_string);
        self.seen_from(&file, || {
            let item = |(name, path): (String, Option<String>)| Completion {
                name,
                kind: CompletionKind::Module,
                detail: path.and_then(below_root).unwrap_or_default(),
                text: String::new(),
            };
            self.modules().into_iter().map(item).collect()
        })
    }

    /// The names that can come at the byte `at` of a file.
    pub fn completions(&self, path: &str, at: usize) -> Completions {
        let full = self.full_path(path);
        let source = self.source(&full);
        let Some(Quoted { text, is_closed }) = quoted_at(&source.tree, at) else {
            return Completions { items: self.code_completions(path, at), replaces: None };
        };
        let items = if is_closed {
            self.module_completions(path, at)
        } else {
            let quote = (source.tree.source[text.start - 1] as char).to_string();
            self.with_added(&full, at, &quote, || self.module_completions(path, at))
        };
        Completions { items, replaces: Some(text) }
    }

    /// The names that can come outside a string.
    fn code_completions(&self, path: &str, at: usize) -> Vec<Completion> {
        let full = self.full_path(path);
        let source = self.source(&full);
        match member_at(&source.tree, at) {
            // Lua reads a name on the next line as the field: `foo.` before `y = 2` assigns
            // `foo.y`. A `;` at the cursor keeps the two apart.
            Some(member) if member.is_later => {
                return self.with_added(&full, at, ";", || self.code_completions(path, at));
            }
            Some(member) => return self.member_completions(path, member.object, member.operator),
            None => {}
        }
        if let Some(place) = key_place(&source.tree, at) {
            return self.key_completions(path, &place);
        }
        self.name_completions(path, at)
    }

    /// The variables that can come at the byte `at`.
    fn name_completions(&self, path: &str, at: usize) -> Vec<Completion> {
        let full = self.full_path(path);
        let source = self.source(&full);
        let Some(before) = at.checked_sub(1) else { return self.completions_of_nothing(path, at) };
        if let Some(name) = name_at(&source.tree, before) {
            return self.variable_completions(path, name);
        }
        let last = source.tree.source[before];
        if is_word(last) || matches!(last, b'.' | b':') {
            return Vec::new();
        }
        self.completions_of_nothing(path, at)
    }

    /// The names that can come where nothing is written yet, which a name there shows.
    fn completions_of_nothing(&self, path: &str, at: usize) -> Vec<Completion> {
        let full = self.full_path(path);
        self.with_added(&full, at, "_", || {
            let added = name_at(&self.source(&full).tree, at);
            added.map(|name| self.variable_completions(path, name)).unwrap_or_default()
        })
    }
}
