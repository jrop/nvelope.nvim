//! Replaces each read of a global name or dotted path that the build defines.
use super::{Module, Replacement, each_node};
use crate::parser::{Kind, Next, NodeId, Op};
use crate::{Result, bail};

fn is_field_or_label_name(module: &Module, node: NodeId) -> bool {
    let Some(parent) = module.parent(node) else { return false };
    match module.tree.kind(parent) {
        Kind::Index { op, right, .. } => op.names_field() && *right == node,
        Kind::NamedField { key, .. } => *key == node,
        Kind::Label { .. } | Kind::Goto { .. } => true,
        _ => false,
    }
}

/// The index or call that has `node` as its left side.
fn suffix_on(module: &Module, node: NodeId) -> Option<NodeId> {
    module.parent(node).filter(|parent| match module.tree.kind(*parent) {
        Kind::Index { left, op, .. } => {
            *left == node && matches!(op, Op::Dot | Op::Bracket | Op::Colon)
        }
        Kind::Call { left, .. } => *left == node,
        _ => false,
    })
}

fn is_defined(module: &Module, node: NodeId) -> Option<(String, NodeId)> {
    let (key, root) = module.tree.dotted(node)?;
    let key = String::from_utf8(key).ok()?;
    module.build.define.contains_key(&key).then_some((key, root))
}

fn is_in_longer_key(module: &Module, node: NodeId) -> bool {
    let mut above = suffix_on(module, node);
    while let Some(parent) = above.filter(|parent| module.tree.dotted(*parent).is_some()) {
        if is_defined(module, parent).is_some() {
            return true;
        }
        above = suffix_on(module, parent);
    }
    false
}

fn replacement(module: &Module, node: NodeId) -> Result<Option<Vec<u8>>> {
    let Some((key, root)) = is_defined(module, node) else { return Ok(None) };
    if module.requires().scope.binding_of.contains_key(&root)
        || is_field_or_label_name(module, node)
        || is_in_longer_key(module, node)
    {
        return Ok(None);
    }
    if module.is_assignment_target(node) {
        bail!("{} assigns to {key}, which --define replaces", module.path);
    }
    let value = &module.build.define[&key];
    let value = if suffix_on(module, node).is_some() { format!("({value})") } else { value.clone() };
    Ok(Some(value.into_bytes()))
}

pub fn pass(module: &Module) -> Result<Vec<Replacement>> {
    let mut out = Vec::new();
    if module.build.define.is_empty() {
        return Ok(out);
    }
    each_node(module.tree, |node| {
        if let Some(text) = replacement(module, node)? {
            out.push(Replacement { span: module.tree.span(node), text });
        }
        Ok(Next::Go)
    })?;
    Ok(out)
}
