//! Finds the other places in a file that use the variable or the field at a place.
use super::definition::{FieldUse, each_node, field_uses, name_at};
use super::Checker;
use crate::parser::{Kind, NodeId, Span, Tree, scope};
use std::collections::{HashMap, HashSet};

pub struct Highlight {
    pub span: Span,
    pub is_write: bool,
}

/// The names that a statement or a table gives a value.
pub(super) fn written_names(tree: &Tree) -> HashSet<NodeId> {
    let named = |target: NodeId| match tree.kind(target) {
        Kind::Index { right, .. } => *right,
        _ => target,
    };
    let mut out = HashSet::new();
    each_node(tree, |node, _| match tree.kind(node) {
        Kind::Assign { targets, .. } => out.extend(targets.items.iter().map(|target| named(*target))),
        Kind::CompoundAssign { target, .. } | Kind::FunctionStatement { target, .. } => {
            out.insert(named(*target));
        }
        Kind::NamedField { key, .. } => {
            out.insert(*key);
        }
        _ => {}
    });
    out
}

impl Checker {
    /// The uses of a field: the ones with the same name that have a definition in common. Two
    /// tables can each have a field `size`, so the name alone does not tell.
    fn same_field(&self, path: &str, name: NodeId, uses: &HashMap<NodeId, FieldUse>) -> Vec<NodeId> {
        let file = self.read(path);
        let tree = file.tree();
        let text = tree.node_text(name);
        let mut cached: HashMap<u32, HashSet<String>> = HashMap::new();
        let mut places = |field: &FieldUse| {
            let Some(object) = file.learned.names.borrow().get(&field.object).cloned() else {
                return HashSet::new();
            };
            let find = || {
                let origins = self.field_origins(&file, &object, text);
                let places: HashSet<String> = origins.iter().map(|origin| format!("{origin:?}")).collect();
                if !places.is_empty() {
                    return places;
                }
                // A type such as `{ x: integer }` in a comment has no place for each field, so
                // the type itself tells its fields from the others.
                let members = self.members(&self.non_nil(&object));
                members.iter().filter(|member| member.shape().is_some()).map(|shape| shape.id.to_string()).collect()
            };
            cached.entry(object.id).or_insert_with(find).clone()
        };
        let wanted = places(&uses[&name]);
        let same_name = uses.iter().filter(|(other, _)| tree.node_text(**other) == text);
        same_name.filter(|(_, field)| !places(field).is_disjoint(&wanted)).map(|(other, _)| *other).collect()
    }

    /// Each use of the name at the byte `at` of a file, in source order.
    pub fn highlights(&self, path: &str, at: usize) -> Vec<Highlight> {
        let source = self.source(&self.full_path(path));
        let tree = &source.tree;
        let Some(name) = name_at(tree, at) else { return Vec::new() };
        let (uses, scope) = (field_uses(tree), scope(tree, None));
        let mut same = if uses.contains_key(&name) {
            self.same_field(path, name, &uses)
        } else if let Some(binding) = scope.binding_of.get(&name) {
            scope.binding_of.iter().filter(|(_, of)| *of == binding).map(|(node, _)| *node).collect()
        } else if scope.globals.contains(&name) {
            let same_name = |other: &&NodeId| tree.node_text(**other) == tree.node_text(name);
            scope.globals.iter().filter(same_name).copied().collect()
        } else {
            Vec::new()
        };
        same.sort_by_key(|node| tree.span(*node).start);
        let mut written = written_names(tree);
        written.extend(scope.bindings.iter().filter_map(|binding| binding.declaration));
        let highlight = |node: NodeId| Highlight { span: tree.span(node), is_write: written.contains(&node) };
        same.into_iter().map(highlight).collect()
    }
}
