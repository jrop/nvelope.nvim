//! Says what each name in a file holds, as the check sees it at that place.
use super::program::File;
use super::types::{Kind as TypeKind, Pack, Type, key_text};
use super::Checker;
use crate::parser::{Kind, NodeId, Tree};
use std::collections::HashSet;
use std::rc::Rc;

/// How many fields of a table hover lists.
const MOST_FIELDS: usize = 20;

fn name_of(tree: &Tree, node: NodeId) -> String {
    let named = match tree.kind(node) {
        Kind::Index { right, .. } if tree.name_of(*right).is_some() => *right,
        _ => node,
    };
    String::from_utf8_lossy(tree.node_text(named)).into_owned()
}

impl Checker {
    /// A file of the project, by its path below the root, once it is known what its names
    /// hold.
    pub(super) fn read(&self, path: &str) -> Rc<File> {
        let file = self.file(&self.full_path(path));
        self.check_file(&file);
        file
    }

    /// Reads a file before something asks about it.
    pub fn prepare(&self, path: &str) {
        self.read(path);
    }

    /// The type as code, on one line. A function says what its body returns.
    pub(super) fn signature_of(&self, t: &Type) -> String {
        let Some(mut function) = t.function().map(|function| function.clone()) else { return self.show(t) };
        let rets = self.returns(t);
        let count = rets.iter().map(|pack| pack.items.len()).max().unwrap_or(0);
        let items = (0..count).map(|i| self.at(&rets, i)).collect();
        let rest = rets.iter().find_map(|pack| pack.rest.clone());
        function.rets = Some(Rc::new(vec![Pack { items, rest }]));
        function.is_async = self.suspends(t, &mut HashSet::new());
        self.show(&self.new_fn(function))
    }

    /// The type as code. A table lists its fields, one on each line.
    fn description(&self, t: &Type) -> String {
        if !matches!(t.kind, TypeKind::Class(..) | TypeKind::Shape(_)) {
            return self.signature_of(t);
        }
        let fields = self.fields(t).unwrap_or_default();
        if fields.is_empty() {
            return self.show(t);
        }
        let mut lines: Vec<String> = Vec::new();
        for (name, field) in fields.iter().take(MOST_FIELDS) {
            let mark = if field.optional { "?" } else { "" };
            lines.push(format!("  {}{mark}: {},", key_text(name), self.show(&field.ty)));
        }
        if fields.len() > MOST_FIELDS {
            lines.push("  ...".into());
        }
        let head = t.class().map(|_| self.show(t) + " ").unwrap_or_default();
        format!("{head}{{\n{}\n}}", lines.join("\n"))
    }

    /// The text above a function, up to the first tag.
    pub(super) fn text_above(&self, t: &Type) -> String {
        let Some(body) = t.body() else { return String::new() };
        let docs = &body.file.docs;
        let Some(block) = docs.before(body.file.tree().span(body.node).line) else { return String::new() };
        let comments = docs.comments[docs.blocks[block].comments.clone()].iter();
        let lines = comments.take_while(|comment| comment.tag(&docs.source).is_empty()).map(|comment| {
            let text = String::from_utf8_lossy(&docs.source[comment.span.range()]).into_owned();
            let text = text.strip_prefix("---").unwrap_or(&text);
            text.strip_prefix(' ').unwrap_or(text).to_string()
        });
        lines.collect::<Vec<_>>().join("\n").trim().to_string()
    }

    /// Markdown about the name at the byte `at` of a file.
    pub fn hover(&self, path: &str, at: usize) -> Option<String> {
        let file = self.read(path);
        let tree = file.tree();
        let names = file.learned.names.borrow().clone();
        // The smallest name wins, such as `box` in `box.name`.
        let holds = |node: &NodeId| {
            let is_name = matches!(tree.kind(*node), Kind::Name { .. } | Kind::Index { .. });
            is_name && tree.span(*node).range().contains(&at)
        };
        let best = *names.keys().filter(|node| holds(node)).min_by_key(|node| (tree.span(**node).range().len(), node.0))?;
        let t = &names[&best];
        self.seen_from(&file, || {
            let text = format!("```lua\n{}: {}\n```", name_of(tree, best), self.description(t));
            let above = self.text_above(t);
            Some(if above.is_empty() { text } else { format!("{text}\n\n{above}") })
        })
    }
}
