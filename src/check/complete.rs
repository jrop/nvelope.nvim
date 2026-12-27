//! Says which names can come at a place in the code: the members of the value before a `.` or a
//! `:`, or else the variables.
use super::Checker;
use super::definition::{each_node, name_at};
use super::origins::is_word;
use super::relate::Lookup;
use super::types::{Kind as TypeKind, Type};
use crate::literal::{Key, is_name};
use crate::parser::{Kind, NodeId, Tree, scope};
use std::collections::BTreeMap;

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

    /// The names that can come at the byte `at` of a file, with the best ones first.
    pub fn completions(&self, path: &str, at: usize) -> Vec<Completion> {
        let full = self.full_path(path);
        let source = self.source(&full);
        match member_at(&source.tree, at) {
            // Lua reads a name on the next line as the field: `foo.` before `y = 2` assigns
            // `foo.y`. A `;` at the cursor keeps the two apart.
            Some(member) if member.is_later => {
                return self.with_added(&full, at, ";", || self.completions(path, at));
            }
            Some(member) => return self.member_completions(path, member.object, member.operator),
            None => {}
        }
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
