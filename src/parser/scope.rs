//! Finds the variable that each name refers to.
use super::ast::{Kind, Next, NodeId, Tree, Visit};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BindingId(pub u32);

#[derive(Clone, Debug)]
pub struct Binding<'a> {
    pub name: &'a [u8],
    /// The implicit `self` of a method has none.
    pub declaration: Option<NodeId>,
    pub reads: Vec<NodeId>,
    pub writes: Vec<NodeId>,
    /// The variable of the same function that has the same name, which it hides.
    pub hides: Option<BindingId>,
}

#[derive(Debug, Default)]
pub struct Scope<'a> {
    pub bindings: Vec<Binding<'a>>,
    /// The binding of each declaration, read, and write.
    pub binding_of: HashMap<NodeId, BindingId>,
    pub globals: Vec<NodeId>,
    /// The implicit `self` of each method, by its function body.
    pub self_of: HashMap<NodeId, BindingId>,
    /// The variables that the name `at` can refer to.
    pub visible: Option<HashMap<&'a [u8], BindingId>>,
}

impl Tree {
    /// Whether the name `node` refers to a variable. The others declare one, or
    /// name a field, a table key, or a label.
    pub fn is_reference(&self, node: NodeId, parent: NodeId) -> bool {
        match self.kind(parent) {
            Kind::Local { names, .. } | Kind::GenericFor { names, .. } => !names.items.contains(&node),
            Kind::FunctionBody { params, .. } | Kind::Arrow { params, .. } => {
                !params.names.items.contains(&node)
            }
            Kind::LocalFunction { name, .. }
            | Kind::NumericFor { name, .. }
            | Kind::Label { name, .. }
            | Kind::Goto { label: name, .. }
            | Kind::NamedField { key: name, .. } => *name != node,
            Kind::Index { op, right, .. } => !op.names_field() || *right != node,
            _ => true,
        }
    }

    /// The names that `node` declares in its body.
    pub(super) fn body_names(&self, node: NodeId) -> &[NodeId] {
        match self.kind(node) {
            Kind::FunctionBody { params, .. } => &params.names.items,
            Kind::NumericFor { name, .. } => std::slice::from_ref(name),
            Kind::GenericFor { names, .. } => &names.items,
            _ => &[],
        }
    }

    pub(super) fn is_method_body(&self, body: NodeId, parent: Option<NodeId>) -> bool {
        matches!(parent.map(|parent| self.kind(parent)),
            Some(Kind::FunctionStatement { is_method: true, body: method, .. }) if *method == body)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Use {
    Read,
    Write,
    ReadWrite,
}

struct Resolver<'a> {
    tree: &'a Tree,
    out: Scope<'a>,
    open: Vec<HashMap<&'a [u8], BindingId>>,
    /// How many scopes are open around each open function.
    around: Vec<usize>,
}

impl<'a> Resolver<'a> {
    fn bind(&mut self, name: &'a [u8], declaration: Option<NodeId>) -> BindingId {
        let binding = BindingId(self.out.bindings.len() as u32);
        let around = self.around.last().copied().unwrap_or(0);
        let hides = self.open[around..].iter().rev().find_map(|scope| scope.get(name)).copied();
        self.out.bindings.push(Binding { name, declaration, reads: vec![], writes: vec![], hides });
        if let Some(declaration) = declaration {
            self.out.binding_of.insert(declaration, binding);
        }
        self.open.last_mut().expect("a chunk opens a scope").insert(name, binding);
        binding
    }

    fn declare(&mut self, names: &[NodeId]) {
        for name in names {
            self.bind(self.tree.node_text(*name), Some(*name));
        }
    }

    fn usage(&self, node: NodeId, parent: NodeId) -> Use {
        match self.tree.kind(parent) {
            Kind::Assign { targets, .. } if targets.items.contains(&node) => Use::Write,
            Kind::FunctionStatement { target, .. } if *target == node => Use::Write,
            Kind::CompoundAssign { target, .. } if *target == node => Use::ReadWrite,
            _ => Use::Read,
        }
    }

    fn reference(&mut self, node: NodeId, parent: NodeId, at: Option<NodeId>) {
        if Some(node) == at {
            let visible = self.open.iter().flat_map(|scope| scope.iter().map(|(name, id)| (*name, *id)));
            self.out.visible = Some(visible.collect());
        }
        let name = self.tree.node_text(node);
        let Some(id) = self.open.iter().rev().find_map(|scope| scope.get(name)).copied() else {
            self.out.globals.push(node);
            return;
        };
        let usage = self.usage(node, parent);
        let binding = &mut self.out.bindings[id.0 as usize];
        if usage != Use::Read {
            binding.writes.push(node);
        }
        if usage != Use::Write {
            binding.reads.push(node);
        }
        self.out.binding_of.insert(node, id);
    }
}

/// `at` is a name of the tree, to find the variables that it can refer to.
pub fn scope(tree: &Tree, at: Option<NodeId>) -> Scope<'_> {
    let mut resolver = Resolver { tree, out: Scope::default(), open: Vec::new(), around: Vec::new() };
    let mut methods = Vec::new();
    tree.visit(tree.root, |visit, node, parent| {
        if matches!(tree.kind(node), Kind::FunctionBody { .. } | Kind::Arrow { .. }) {
            match visit {
                Visit::Enter => resolver.around.push(resolver.open.len()),
                Visit::Leave => _ = resolver.around.pop(),
            }
        }
        match (visit, tree.kind(node)) {
            (Visit::Enter, Kind::FunctionBody { .. }) if tree.is_method_body(node, parent) => {
                methods.push(node);
            }
            (Visit::Enter, Kind::Block { .. }) => {
                resolver.open.push(HashMap::new());
                let Some(parent) = parent else { return Next::Go };
                if methods.last() == Some(&parent) {
                    methods.pop();
                    let binding = resolver.bind(b"self", None);
                    resolver.out.self_of.insert(parent, binding);
                }
                resolver.declare(tree.body_names(parent));
            }
            (Visit::Enter, Kind::Arrow { params, .. }) => {
                resolver.open.push(HashMap::new());
                resolver.declare(&params.names.items);
            }
            (Visit::Enter, Kind::LocalFunction { name, .. }) => resolver.declare(&[*name]),
            (Visit::Enter, Kind::Name { .. }) => {
                if let Some(parent) = parent.filter(|parent| tree.is_reference(node, *parent)) {
                    resolver.reference(node, parent, at);
                }
            }
            (Visit::Leave, Kind::Local { names, .. }) => resolver.declare(&names.items),
            (Visit::Leave, Kind::Repeat { .. } | Kind::Arrow { .. }) => {
                resolver.open.pop();
            }
            // The condition of a repeat loop reads the locals of its body.
            (Visit::Leave, Kind::Block { .. }) => {
                let is_repeat = |parent| matches!(tree.kind(parent), Kind::Repeat { .. });
                if !parent.is_some_and(is_repeat) {
                    resolver.open.pop();
                }
            }
            _ => {}
        }
        Next::Go
    });
    resolver.out
}
