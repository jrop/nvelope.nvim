//! Finds the calls of Lua's own `require`, whatever name a module gives it.
use crate::parser::{BindingId, Kind, Next, NodeId, Op, Scope, Tree, Visit, scope};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

/// A call that loads a module, such as `require 'a'` or `pcall(require, 'a')`.
pub struct RequireCall {
    /// The module id, when a string literal names it.
    pub module: Option<String>,
    /// For `pcall` and `xpcall`, the `require` that they get.
    pub passed: Option<NodeId>,
}

/// What a module loads, and where it keeps what it loaded.
pub struct Requires<'a> {
    tree: &'a Tree,
    pub scope: Scope<'a>,
    pub calls: HashMap<NodeId, RequireCall>,
    /// What the declaration of each local gives it.
    values: HashMap<BindingId, NodeId>,
    /// The globals that the module assigns.
    assigned: HashSet<Vec<u8>>,
}

impl<'a> Requires<'a> {
    pub fn new(tree: &'a Tree) -> Requires<'a> {
        let mut requires = Requires {
            tree,
            scope: scope(tree, None),
            calls: HashMap::new(),
            values: HashMap::new(),
            assigned: HashSet::new(),
        };
        requires.find_values();
        requires.find_calls();
        requires
    }

    fn find_values(&mut self) {
        let mut targets = Vec::new();
        for node in &self.tree.nodes {
            match &node.kind {
                Kind::Local { names, values, .. } => {
                    for (name, value) in names.items.iter().zip(&values.items) {
                        if let Some(binding) = self.scope.binding_of.get(name) {
                            self.values.insert(*binding, *value);
                        }
                    }
                }
                Kind::Assign { targets: assigned, .. } => targets.extend(&assigned.items),
                Kind::CompoundAssign { target, .. } | Kind::FunctionStatement { target, .. } => {
                    targets.push(*target);
                }
                _ => {}
            }
        }
        let names: Vec<_> = targets.iter().filter_map(|target| self.global_name(*target)).collect();
        self.assigned = names.into_iter().map(Cow::into_owned).collect();
    }

    fn find_calls(&mut self) {
        let mut calls = HashMap::new();
        self.tree.visit(self.tree.root, |visit, node, _| {
            if visit == Visit::Enter
                && let Some(call) = self.require_call(node)
            {
                calls.insert(node, call);
            }
            Next::Go
        });
        self.calls = calls;
    }

    fn require_call(&self, node: NodeId) -> Option<RequireCall> {
        let Kind::Call { left, op: None | Some(Op::Paren), arguments, .. } = self.tree.kind(node) else {
            return None;
        };
        let arguments = &arguments.items;
        let (function, before) = self.called(*left, arguments)?;
        if self.holds_global(function)?.as_ref() != b"require" {
            return None;
        }
        let passed = (before > 0).then_some(function);
        let is_certain = before > 0 || arguments.len() == 1;
        let id = arguments.get(before).filter(|_| is_certain);
        let id = id.and_then(|id| self.tree.string_value(*id));
        Some(RequireCall { module: id.and_then(|id| String::from_utf8(id).ok()), passed })
    }

    /// The function that a call runs, and how many arguments come before those of that function,
    /// as in `pcall(function, argument)`.
    pub fn called(&self, callee: NodeId, arguments: &[NodeId]) -> Option<(NodeId, usize)> {
        let before = match self.holds_global(callee).as_deref() {
            Some(b"pcall") => 1,
            Some(b"xpcall") => 2,
            _ => return Some((callee, 0)),
        };
        Some((*arguments.first()?, before))
    }

    /// The value that `node` always has: for a variable that nothing assigns after its
    /// declaration, the value there. So `a` stands for `require 'x'` after
    /// `local a = require 'x'`, unless a parameter is also called `a`.
    pub fn value(&self, mut node: NodeId) -> Option<NodeId> {
        loop {
            node = self.tree.strip(node);
            let Some(binding) = self.scope.binding_of.get(&node) else { return Some(node) };
            if !self.scope.bindings[binding.0 as usize].writes.is_empty() {
                return None;
            }
            node = *self.values.get(binding)?;
        }
    }

    /// The id of the module that `node` always holds.
    pub fn module_of(&self, node: NodeId) -> Option<&str> {
        let loaded = self.calls.get(&self.value(node)?)?;
        if loaded.passed.is_some() { None } else { loaded.module.as_deref() }
    }

    /// The global that `node` reads, as `name`, `_G.name`, or `_G['name']`.
    fn global_name(&self, node: NodeId) -> Option<Cow<'a, [u8]>> {
        let node = self.tree.strip(node);
        if let Some(name) = self.tree.name_of(node) {
            return (!self.scope.binding_of.contains_key(&node)).then_some(Cow::Borrowed(name));
        }
        let Kind::Index { left, op, right, .. } = self.tree.kind(node) else { return None };
        if self.global_name(*left)?.as_ref() != b"_G" {
            return None;
        }
        match op {
            Op::Dot => self.tree.name_of(*right).map(Cow::Borrowed),
            Op::Bracket => self.tree.string_value(*right).map(Cow::Owned),
            _ => None,
        }
    }

    /// The name of Lua's own global that `node` always holds, whatever the module calls
    /// it. An example is `pcall` for `try`, after `local try = pcall`.
    pub fn holds_global(&self, node: NodeId) -> Option<Cow<'a, [u8]>> {
        self.global_name(self.value(node)?).filter(|name| !self.assigned.contains(name.as_ref()))
    }
}
