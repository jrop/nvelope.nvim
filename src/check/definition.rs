//! Says where the name at a place in the code is defined.
use super::origins::is_word;
use super::program::File;
use super::types::{Origin, Type};
use super::Checker;
use crate::parser::{Kind, Next, NodeId, Tree, Visit};
use std::collections::HashMap;
use std::rc::Rc;

/// A name that is the name of a field.
pub(super) struct FieldUse {
    /// What has the field: `box` in `box.name`, or the table in `{ name = 1 }`.
    pub object: NodeId,
    /// What stands for the value of the field: `box.name`, or the key.
    pub value: NodeId,
}

/// Calls `see` with each node of a tree and its parent, in source order.
pub(super) fn each_node(tree: &Tree, mut see: impl FnMut(NodeId, Option<NodeId>)) {
    tree.visit(tree.root, |visit, node, parent| {
        if visit == Visit::Enter {
            see(node, parent);
        }
        Next::Go
    });
}

/// Each name in the code that is the name of a field.
pub(super) fn field_uses(tree: &Tree) -> HashMap<NodeId, FieldUse> {
    let mut out = HashMap::new();
    each_node(tree, |node, parent| match tree.kind(node) {
        Kind::Index { left, op, right, .. } if op.names_field() && tree.name_of(*right).is_some() => {
            out.insert(*right, FieldUse { object: *left, value: node });
        }
        Kind::NamedField { key, .. } => {
            let table = parent.expect("a table has the field");
            out.insert(*key, FieldUse { object: table, value: *key });
        }
        _ => {}
    });
    out
}

/// The name that holds the byte `at`.
pub(super) fn name_at(tree: &Tree, at: usize) -> Option<NodeId> {
    let mut found = None;
    each_node(tree, |node, _| {
        if matches!(tree.kind(node), Kind::Name { .. }) && tree.span(node).range().contains(&at) {
            found = Some(node);
        }
    });
    found
}

/// The name of the module that a `require` or a `pcall(require, name)` loads, when the byte
/// `at` is in that name.
pub(super) fn required_at(file: &File, at: usize) -> Option<Vec<u8>> {
    let tree = file.tree();
    let (operations, names) = (file.learned.operations.borrow(), file.learned.names.borrow());
    let is_require = |node: &NodeId| names.get(node).and_then(Type::operation).as_deref() == Some("require");
    let mut found = None;
    each_node(tree, |node, _| {
        let Kind::Call { arguments, .. } = tree.kind(node) else { return };
        let name = match (operations.get(&node).map(String::as_str), &arguments.items[..]) {
            (Some("require"), [name, ..]) => name,
            (Some("pcall"), [function, name, ..]) if is_require(function) => name,
            _ => return,
        };
        if tree.span(*name).range().contains(&at) {
            found = tree.string_value(*name);
        }
    });
    found
}

impl Checker {
    /// The type that a comment names at the byte `at`.
    fn type_in_comment(&self, path: &str, at: usize) -> Option<String> {
        let docs = self.docs(path);
        let span = docs.comments.iter().map(|comment| comment.span.range()).find(|span| span.contains(&at))?;
        let is_part = |byte: &u8| is_word(*byte) || *byte == b'.';
        let before = docs.source[span.start..at].iter().rev().take_while(|byte| is_part(byte)).count();
        let text = docs.source[at - before..].iter().take_while(|byte| is_part(byte)).copied().collect();
        let text = String::from_utf8(text).expect("words are ASCII");
        let name = text.trim_end_matches('.');
        Some(name.to_string()).filter(|name| !name.is_empty())
    }

    /// Where the field `name` of a value is defined, as the code of `file` sees it.
    pub(super) fn field_origins(&self, file: &Rc<File>, object: &Type, name: &[u8]) -> Vec<Origin> {
        self.seen_from(file, || self.member_origins(&self.non_nil(object), name))
    }

    /// Where the name at the byte `at` of a file is defined.
    pub fn definition(&self, path: &str, at: usize) -> Vec<Origin> {
        let full = self.full_path(path);
        if let Some(named) = self.type_in_comment(&full, at) {
            return self.type_origins(&named, None);
        }
        let file = self.read(path);
        let tree = file.tree();
        let known = |node: NodeId| file.learned.names.borrow().get(&node).cloned();
        if let Some(module) = required_at(&file, at) {
            let found = self.find_module(&String::from_utf8_lossy(&module));
            return found.into_iter().map(|path| Origin { path, line: 1, column: 1 }).collect();
        }
        let Some(name) = name_at(tree, at) else { return Vec::new() };
        let text = tree.node_text(name);
        if let Some(field) = field_uses(tree).get(&name) {
            let Some(object) = known(field.object) else { return Vec::new() };
            let origins = self.field_origins(&file, &object, text);
            if !origins.is_empty() {
                return origins;
            }
            return known(field.value).map(|value| self.value_origins(&value)).unwrap_or_default();
        }
        let names = &file.source.names;
        match names.binding_of(name).map(|binding| names.variable(binding).declaration) {
            Some(Some(declaration)) => vec![self.node_origin(&full, tree.span(declaration))],
            // Nothing declares `self`, so its class is the next best place.
            Some(None) => known(name).map(|value| self.value_origins(&value)).unwrap_or_default(),
            None if known(name).is_some() => self.global_origins(&String::from_utf8_lossy(text)),
            None => Vec::new(),
        }
    }
}
