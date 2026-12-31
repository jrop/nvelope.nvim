//! What each name of a source refers to, and what the functions do with the variables.
use crate::parser::{BindingId, Kind, Next, NodeId, Tree, Visit, scope};
use std::collections::{HashMap, HashSet};

pub struct Variable {
    pub name: Vec<u8>,
    /// The implicit `self` of a method has none.
    pub declaration: Option<NodeId>,
    pub is_read: bool,
    pub writes: Vec<NodeId>,
}

#[derive(Default)]
pub struct Names {
    pub variables: Vec<Variable>,
    /// The variable of each declaration, read, and write, by node.
    binding_of: Vec<Option<BindingId>>,
    /// The implicit `self` of each method, by its function body.
    pub self_of: HashMap<NodeId, BindingId>,
}

impl Names {
    pub fn new(tree: &Tree) -> Names {
        let scope = scope(tree, None);
        let mut binding_of = vec![None; tree.nodes.len()];
        for (node, binding) in &scope.binding_of {
            binding_of[node.0 as usize] = Some(*binding);
        }
        let variables = scope.bindings.into_iter().map(|binding| Variable {
            name: binding.name.to_vec(),
            declaration: binding.declaration,
            is_read: !binding.reads.is_empty(),
            writes: binding.writes,
        });
        Names { variables: variables.collect(), binding_of, self_of: scope.self_of }
    }

    pub fn binding_of(&self, node: NodeId) -> Option<BindingId> {
        self.binding_of[node.0 as usize]
    }

    pub fn variable(&self, binding: BindingId) -> &Variable {
        &self.variables[binding.0 as usize]
    }

    /// The variables, by number.
    pub fn all(&self) -> impl Iterator<Item = (BindingId, &Variable)> {
        self.variables.iter().enumerate().map(|(i, variable)| (BindingId(i as u32), variable))
    }
}

/// How the code uses its variables.
#[derive(Default)]
pub struct Usage {
    /// The variables that a nested function assigns.
    pub closure_writes: HashSet<BindingId>,
    /// What each function and loop assigns.
    pub writes_in: HashMap<NodeId, Vec<BindingId>>,
    /// The variables outside each function and loop, so every function of the file shares them.
    pub shared: HashSet<BindingId>,
    /// The variables used other than by a call, or as its first argument.
    pub escapes: HashSet<BindingId>,
    /// The calls whose first argument is the variable.
    pub given_to: HashMap<BindingId, Vec<NodeId>>,
    /// What each declaration gives its variable.
    pub values: HashMap<BindingId, NodeId>,
    /// The variables of a new table that the code only sets fields of, and then uses once. Such
    /// a variable says no more than its table in that place would.
    pub used_once: HashSet<BindingId>,
}

impl Usage {
    pub fn new(tree: &Tree, names: &Names) -> Usage {
        let mut out = Usage::default();
        let written: HashSet<NodeId> = names.variables.iter().flat_map(|variable| variable.writes.clone()).collect();
        // The functions and loops around the current node, and whether each is a function.
        let mut open: Vec<(NodeId, bool)> = Vec::new();
        let mut declared_in: HashMap<BindingId, Option<NodeId>> = HashMap::new();
        let mut callees: HashSet<NodeId> = HashSet::new();
        let mut call_of: HashMap<NodeId, NodeId> = HashMap::new();
        let mut writes: Vec<(BindingId, Option<NodeId>)> = Vec::new();
        let mut filled = HashSet::new();
        let mut uses: HashMap<BindingId, usize> = HashMap::new();
        tree.visit(tree.root, |visit, node, _| {
            let kind = tree.kind(node);
            let is_function = matches!(kind, Kind::FunctionBody { .. } | Kind::Arrow { .. });
            let is_loop = matches!(
                kind,
                Kind::While { .. } | Kind::Repeat { .. } | Kind::NumericFor { .. } | Kind::GenericFor { .. }
            );
            if visit == Visit::Leave {
                if is_function || is_loop {
                    open.pop();
                }
                return Next::Go;
            }
            if is_function || is_loop {
                open.push((node, is_function));
                out.writes_in.insert(node, Vec::new());
            }
            if let Kind::Call { left, arguments, .. } = kind {
                callees.insert(*left);
                if let Some(first) = arguments.items.first() {
                    call_of.insert(*first, node);
                }
            }
            if let Kind::Local { names: declared, values, .. } = kind {
                let given = declared.items.iter().zip(&values.items);
                out.values.extend(given.filter_map(|(name, value)| Some((names.binding_of(*name)?, *value))));
            }
            if let Kind::Assign { targets, .. } = kind {
                filled.extend(targets.items.iter().filter_map(|target| match tree.kind(*target) {
                    Kind::Index { left, .. } => Some(*left),
                    _ => None,
                }));
            }
            let Some(binding) = names.binding_of(node) else { return Next::Go };
            if names.variable(binding).declaration != Some(node) && !filled.contains(&node) {
                *uses.entry(binding).or_default() += 1;
            }
            let owner = open.iter().rev().find(|(_, is_function)| *is_function).map(|(node, _)| *node);
            if written.contains(&node) {
                writes.push((binding, owner));
                for (body, _) in &open {
                    out.writes_in.entry(*body).or_default().push(binding);
                }
            } else if names.variable(binding).declaration == Some(node) {
                declared_in.insert(binding, owner);
                if open.is_empty() {
                    out.shared.insert(binding);
                }
            } else if let Some(call) = call_of.get(&node) {
                out.given_to.entry(binding).or_default().push(*call);
            } else if !callees.contains(&node) {
                out.escapes.insert(binding);
            }
            Next::Go
        });
        let tables = out.values.iter().filter(|(_, value)| matches!(tree.kind(**value), Kind::Table { .. }));
        out.used_once = tables.map(|(binding, _)| *binding).filter(|binding| uses.get(binding) == Some(&1)).collect();
        for (binding, owner) in writes {
            if declared_in.get(&binding).copied().flatten() != owner {
                out.closure_writes.insert(binding);
            }
        }
        out
    }
}
