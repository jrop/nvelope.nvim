//! Lists what a file declares, for an editor that shows the outline of a file.
use super::Checker;
use crate::parser::{Kind, Next, NodeId, Tree, Visit};
use crate::types::docs::SourceDocs;
use std::collections::HashMap;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SymbolKind {
    Class,
    Method,
    Field,
    Enum,
    Alias,
    Function,
    Variable,
}

pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    /// The bytes of all that declares it.
    pub range: Range<usize>,
    /// The bytes of its name.
    pub place: Range<usize>,
    pub children: Vec<Symbol>,
}

/// The types that the comments declare.
fn declared_types(docs: &SourceDocs) -> Vec<Symbol> {
    let comment_at = |start: usize| {
        let mut spans = docs.comments.iter().map(|comment| comment.span.range());
        spans.find(|span| span.contains(&start)).expect("a comment holds each tag")
    };
    let symbol = |name: &[u8], kind: SymbolKind, start: usize| Symbol {
        name: String::from_utf8_lossy(name).into_owned(),
        kind,
        range: comment_at(start),
        place: start..start + name.len(),
        children: Vec::new(),
    };
    let mut out = Vec::new();
    for doc in (0..docs.blocks.len()).map(|block| docs.doc(block)) {
        for class in &doc.classes {
            let mut found = symbol(class.name.as_bytes(), SymbolKind::Class, class.start);
            for field in &class.fields {
                if let Some(name) = field.name() {
                    found.children.push(symbol(name, SymbolKind::Field, field.start));
                }
            }
            found.range.end = found.children.last().map_or(found.range.end, |last| last.range.end);
            out.push(found);
        }
        out.extend(doc.aliases.iter().map(|alias| symbol(alias.name.as_bytes(), SymbolKind::Alias, alias.start)));
        out.extend(doc.enumeration.iter().map(|read| symbol(read.name.as_bytes(), SymbolKind::Enum, read.start)));
    }
    out
}

/// Collects the symbols of the code, in source order.
struct Lister<'a> {
    tree: &'a Tree,
    /// The symbols that a later node of the walk stands for, such as the value of a variable.
    waiting: HashMap<NodeId, Symbol>,
    /// The symbols around the current node, with the nodes that stand for them.
    open: Vec<(NodeId, Symbol)>,
    /// How many functions are around the current node.
    depth: usize,
    found: Vec<Symbol>,
}

impl Lister<'_> {
    /// A name that someone still has to write gives no symbol.
    fn add(&mut self, symbol: Symbol) {
        if symbol.name.is_empty() {
            return;
        }
        let around = self.open.last_mut().map(|(_, around)| &mut around.children);
        around.unwrap_or(&mut self.found).push(symbol);
    }

    fn is_function(&self, value: NodeId) -> bool {
        matches!(self.tree.kind(self.tree.strip(value)), Kind::Function { .. } | Kind::Arrow { .. })
    }

    /// The symbol of a variable or a field, which `range` declares.
    fn symbol(&self, target: NodeId, kind: SymbolKind, range: Range<usize>) -> Symbol {
        let named = match self.tree.kind(target) {
            Kind::Index { right, .. } => *right,
            _ => target,
        };
        let name = String::from_utf8_lossy(self.tree.node_text(target)).into_owned();
        Symbol { name, kind, range, place: self.tree.span(named).range(), children: Vec::new() }
    }

    /// Notes the targets of a statement. Inside a function, only the functions count.
    fn declare(&mut self, targets: &[NodeId], values: &[NodeId], kind: SymbolKind) {
        for (i, target) in targets.iter().enumerate() {
            let place = self.tree.span(*target).range();
            let Some(value) = values.get(i).copied() else {
                if self.depth == 0 {
                    self.add(self.symbol(*target, kind, place));
                }
                continue;
            };
            let kind = if self.is_function(value) { SymbolKind::Function } else { kind };
            if kind == SymbolKind::Function || self.depth == 0 {
                let range = place.start..self.tree.span(value).range().end;
                self.waiting.insert(value, self.symbol(*target, kind, range));
            }
        }
    }

    fn enter(&mut self, node: NodeId) {
        let range = self.tree.span(node).range();
        match self.tree.kind(node) {
            Kind::FunctionStatement { target, is_method, .. } => {
                let kind = if *is_method { SymbolKind::Method } else { SymbolKind::Function };
                self.waiting.insert(node, self.symbol(*target, kind, range));
            }
            Kind::LocalFunction { name, .. } => {
                self.waiting.insert(node, self.symbol(*name, SymbolKind::Function, range));
            }
            Kind::NamedField { key, value, .. } if self.is_function(*value) => {
                self.waiting.insert(node, self.symbol(*key, SymbolKind::Function, range));
            }
            Kind::Local { names, values, .. } => self.declare(&names.items, &values.items, SymbolKind::Variable),
            Kind::Assign { targets, values, .. } => self.declare(&targets.items, &values.items, SymbolKind::Field),
            Kind::FunctionBody { .. } | Kind::Arrow { .. } => self.depth += 1,
            _ => {}
        }
        if let Some(symbol) = self.waiting.remove(&node) {
            self.open.push((node, symbol));
        }
    }

    fn leave(&mut self, node: NodeId) {
        if matches!(self.tree.kind(node), Kind::FunctionBody { .. } | Kind::Arrow { .. }) {
            self.depth -= 1;
        }
        if let Some((_, symbol)) = self.open.pop_if(|(of, _)| *of == node) {
            self.add(symbol);
        }
    }
}

impl Checker {
    /// What a file declares, in source order: its types, its functions, and the variables and
    /// fields that its top level gives a value.
    pub fn symbols(&self, path: &str) -> Vec<Symbol> {
        let path = self.full_path(path);
        let (source, docs) = (self.source(&path), self.docs(&path));
        let tree = &source.tree;
        let mut lister =
            Lister { tree, waiting: HashMap::new(), open: Vec::new(), depth: 0, found: declared_types(&docs) };
        tree.visit(tree.root, |visit, node, _| {
            match visit {
                Visit::Enter => lister.enter(node),
                Visit::Leave => lister.leave(node),
            }
            Next::Go
        });
        let mut found = lister.found;
        found.sort_by_key(|symbol| symbol.range.start);
        found
    }
}
