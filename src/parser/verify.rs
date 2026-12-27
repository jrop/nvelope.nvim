//! What LuaJIT refuses while it compiles a chunk whose grammar is right: jumps
//! without a target, writes to constants, a stray `...`, and too many variables.
use super::ast::{Diagnostic, Kind, Next, NodeId, TokenId, Tree, Visit};
use super::token::Span;
use std::collections::HashMap;

const MAX_LOCALS: usize = 200;
const MAX_UPVALUES: usize = 60;

/// The variables that LuaJIT keeps for itself in a `for` loop.
const HIDDEN_LOOP_VARIABLES: usize = 3;

pub fn verify(tree: &Tree) -> Vec<Diagnostic> {
    let mut verifier = Verifier {
        tree,
        functions: Vec::new(),
        scopes: Vec::new(),
        variables: HashMap::new(),
        errors: Vec::new(),
    };
    tree.visit(tree.root, |visit, node, parent| {
        match visit {
            Visit::Enter => verifier.enter(node, parent),
            Visit::Leave => verifier.leave(node, parent),
        }
        Next::Go
    });
    verifier.errors.sort_by_key(|error| error.span.start);
    verifier.errors
}

#[derive(Clone, Copy)]
struct Variable {
    function: usize,
    slot: usize,
    is_const: bool,
}

struct Function<'a> {
    /// The main function has none.
    line: Option<u32>,
    is_vararg: bool,
    /// The names of the locals in scope. A hidden one is empty.
    locals: Vec<&'a [u8]>,
    /// The function and the slot of each outer local that this function reads.
    upvalues: Vec<(usize, usize)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Jump<'a> {
    Break,
    Continue,
    Goto(&'a [u8]),
}

struct PendingJump<'a> {
    jump: Jump<'a>,
    span: Span,
    /// How many locals are in scope at the jump, or at the end of the innermost
    /// closed block around it.
    locals: usize,
}

struct Scope<'a> {
    kind: ScopeKind,
    first_local: usize,
    jumps: Vec<PendingJump<'a>>,
    labels: Vec<&'a [u8]>,
}

#[derive(Clone, Copy, PartialEq)]
enum ScopeKind {
    Function,
    Loop,
    Block,
    RepeatBody,
}

struct Verifier<'a> {
    tree: &'a Tree,
    functions: Vec<Function<'a>>,
    scopes: Vec<Scope<'a>>,
    /// The variables in scope by name, the innermost last.
    variables: HashMap<&'a [u8], Vec<Variable>>,
    errors: Vec<Diagnostic>,
}

impl<'a> Verifier<'a> {
    fn report(&mut self, span: Span, parts: &[&[u8]]) {
        self.errors.push(Diagnostic { span, message: parts.concat() });
    }

    fn function(&mut self) -> &mut Function<'a> {
        self.functions.last_mut().expect("a chunk is a function")
    }

    fn scope(&mut self) -> &mut Scope<'a> {
        self.scopes.last_mut().expect("a chunk opens a scope")
    }

    fn open_function(&mut self, line: Option<u32>, is_vararg: bool) {
        self.functions.push(Function { line, is_vararg, locals: vec![], upvalues: vec![] });
        self.open_scope(ScopeKind::Function);
    }

    fn open_scope(&mut self, kind: ScopeKind) {
        let first_local = self.function().locals.len();
        self.scopes.push(Scope { kind, first_local, jumps: vec![], labels: vec![] });
    }

    fn close_function(&mut self) {
        self.close_scope();
        self.functions.pop();
    }

    fn close_scope(&mut self) {
        let Some(Scope { kind, first_local, jumps, labels }) = self.scopes.pop() else { return };
        for name in self.function().locals.split_off(first_local) {
            self.variables.get_mut(name).and_then(Vec::pop);
        }
        for PendingJump { jump, span, .. } in jumps {
            // A label already took the jumps before it, so the others go back to it.
            let ends_here = match jump {
                Jump::Goto(name) => labels.contains(&name),
                Jump::Break | Jump::Continue => kind == ScopeKind::Loop,
            };
            if ends_here {
                continue;
            }
            if kind != ScopeKind::Function {
                self.scope().jumps.push(PendingJump { jump, span, locals: first_local });
                continue;
            }
            match jump {
                Jump::Break => self.report(span, &[b"no loop to break"]),
                Jump::Continue => self.report(span, &[b"no loop to continue"]),
                Jump::Goto(name) => self.report(span, &[b"undefined label '", name, b"'"]),
            }
        }
    }

    fn jump(&mut self, jump: Jump<'a>, span: Span) {
        let locals = self.function().locals.len();
        self.scope().jumps.push(PendingJump { jump, span, locals });
    }

    /// Ends the jumps of the innermost block that go forward to `target`, which has
    /// `locals` locals in scope.
    fn land(&mut self, target: Jump<'a>, locals: usize) {
        let jumps = std::mem::take(&mut self.scope().jumps);
        let (landed, others): (Vec<_>, Vec<_>) =
            jumps.into_iter().partition(|pending| pending.jump == target);
        self.scope().jumps = others;
        for pending in landed.into_iter().filter(|pending| pending.locals < locals) {
            let local = self.function().locals[pending.locals];
            let into: &[u8] = b"> jumps into the scope of local '";
            match target {
                Jump::Goto(name) => self.report(pending.span, &[b"<goto ", name, into, local, b"'"]),
                _ => self.report(pending.span, &[b"<continue", into, local, b"'"]),
            }
        }
    }

    fn label(&mut self, node: NodeId, name: NodeId, block: NodeId) {
        let text = self.tree.node_text(name);
        if self.scope().labels.contains(&text) {
            return self.report(self.tree.span(node), &[b"duplicate label '", text, b"'"]);
        }
        let mut after = self.tree.statements(block).iter().skip_while(|other| **other != node);
        let is_last = after
            .all(|other| matches!(self.tree.kind(*other), Kind::Label { .. } | Kind::Empty { .. }));
        // The locals of a block are out of scope at a label at its end. A repeat
        // loop still reads them in its condition.
        let is_outside = is_last && self.scope().kind != ScopeKind::RepeatBody;
        let locals =
            if is_outside { self.scope().first_local } else { self.function().locals.len() };
        self.land(Jump::Goto(text), locals);
        self.scope().labels.push(text);
    }

    fn report_limit(&mut self, function: usize, span: Span, limit: usize, what: &str) {
        let place = match self.functions[function].line {
            Some(line) => format!("function at line {line}"),
            None => "main function".to_string(),
        };
        self.report(span, &[format!("{place} has more than {limit} {what}").as_bytes()]);
    }

    /// Reports why `name` cannot be the local that comes after `before` new ones.
    fn check_new(&mut self, name: &'a [u8], span: Span, before: usize) {
        if self.lookup(name).is_some_and(|variable| variable.is_const) {
            self.report(span, &[b"attempt to re-declare const variable '", name, b"'"]);
        }
        if self.function().locals.len() + before == MAX_LOCALS {
            self.report_limit(self.functions.len() - 1, span, MAX_LOCALS, "local variables");
        }
    }

    fn declare(&mut self, name: &'a [u8], is_const: bool) {
        let function = self.functions.len() - 1;
        let slot = self.function().locals.len();
        self.function().locals.push(name);
        self.variables.entry(name).or_default().push(Variable { function, slot, is_const });
    }

    fn declare_names(&mut self, names: &[NodeId]) {
        for name in names {
            self.check_new(self.tree.node_text(*name), self.tree.span(*name), 0);
            self.declare(self.tree.node_text(*name), false);
        }
    }

    fn lookup(&self, name: &[u8]) -> Option<Variable> {
        self.variables.get(name)?.last().copied()
    }

    fn reference(&mut self, node: NodeId) {
        let Some(Variable { function, slot, .. }) = self.lookup(self.tree.node_text(node)) else {
            return;
        };
        for reader in (function + 1..self.functions.len()).rev() {
            let upvalues = &mut self.functions[reader].upvalues;
            if upvalues.contains(&(function, slot)) {
                return;
            }
            upvalues.push((function, slot));
            if upvalues.len() == MAX_UPVALUES + 1 {
                self.report_limit(reader, self.tree.span(node), MAX_UPVALUES, "upvalues");
            }
        }
    }

    fn assign(&mut self, target: NodeId) {
        if !matches!(self.tree.kind(target), Kind::Name { .. }) {
            return;
        }
        let name = self.tree.node_text(target);
        if self.lookup(name).is_some_and(|variable| variable.is_const) {
            let span = self.tree.span(target);
            self.report(span, &[b"attempt to assign to const variable '", name, b"'"]);
        }
    }

    fn is_const(&self, keyword: TokenId) -> bool {
        self.tree.token_text(keyword) == b"const"
    }

    fn enter(&mut self, node: NodeId, parent: Option<NodeId>) {
        let tree = self.tree;
        let span = tree.span(node);
        match tree.kind(node) {
            Kind::Chunk { .. } => self.open_function(None, true),
            Kind::FunctionBody { params, .. } => {
                let is_statement =
                    |parent: &NodeId| matches!(tree.kind(*parent), Kind::FunctionStatement { .. });
                let line = parent.filter(is_statement).map_or(span.line, |parent| tree.span(parent).line);
                self.open_function(Some(line), params.vararg.is_some());
                if tree.is_method_body(node, parent) {
                    self.check_new(b"self", span, 0);
                    self.declare(b"self", false);
                }
                self.declare_names(&params.names.items);
            }
            Kind::Arrow { params, .. } => {
                self.open_function(Some(span.line), params.vararg.is_some());
                self.declare_names(&params.names.items);
            }
            Kind::Repeat { .. } => self.open_scope(ScopeKind::Loop),
            Kind::Block { .. } => match parent.map(|parent| tree.kind(parent)) {
                Some(Kind::Chunk { .. } | Kind::FunctionBody { .. } | Kind::Arrow { .. }) => {}
                Some(Kind::Repeat { .. }) => self.open_scope(ScopeKind::RepeatBody),
                Some(Kind::While { .. }) => {
                    self.open_scope(ScopeKind::Loop);
                    self.open_scope(ScopeKind::Block);
                }
                Some(Kind::NumericFor { .. } | Kind::GenericFor { .. }) => {
                    self.open_scope(ScopeKind::Loop);
                    for _ in 0..HIDDEN_LOOP_VARIABLES {
                        self.check_new(b"", span, 0);
                        self.declare(b"", false);
                    }
                    self.declare_names(parent.map_or(&[], |parent| tree.body_names(parent)));
                    self.open_scope(ScopeKind::Block);
                }
                _ => self.open_scope(ScopeKind::Block),
            },
            Kind::Local { keyword, names, .. } => {
                for (i, name) in names.items.iter().enumerate() {
                    let text = tree.node_text(*name);
                    self.check_new(text, tree.span(*name), i);
                    let is_same = |other: &NodeId| tree.node_text(*other) == text;
                    if self.is_const(*keyword) && names.items[..i].iter().any(is_same) {
                        let message: &[u8] = b"attempt to re-declare const variable '";
                        self.report(tree.span(*name), &[message, text, b"'"]);
                    }
                }
            }
            Kind::LocalFunction { keyword, name, .. } => {
                self.check_new(tree.node_text(*name), tree.span(*name), 0);
                self.declare(tree.node_text(*name), self.is_const(*keyword));
            }
            Kind::Assign { targets, .. } => {
                targets.items.iter().for_each(|target| self.assign(*target));
            }
            Kind::CompoundAssign { target, .. } | Kind::FunctionStatement { target, .. } => {
                self.assign(*target);
            }
            Kind::Break { .. } => self.jump(Jump::Break, span),
            Kind::Continue { .. } => self.jump(Jump::Continue, span),
            Kind::Goto { label, .. } => self.jump(Jump::Goto(tree.node_text(*label)), span),
            Kind::Label { name, .. } => {
                if let Some(block) = parent {
                    self.label(node, *name, block);
                }
            }
            Kind::Vararg { .. } if !self.function().is_vararg => {
                self.report(span, &[b"cannot use '...' outside a vararg function near '...'"]);
            }
            Kind::Name { .. } if parent.is_some_and(|parent| tree.is_reference(node, parent)) => {
                self.reference(node);
            }
            _ => {}
        }
    }

    fn leave(&mut self, node: NodeId, parent: Option<NodeId>) {
        match self.tree.kind(node) {
            Kind::Chunk { .. } | Kind::FunctionBody { .. } | Kind::Arrow { .. } => self.close_function(),
            Kind::Repeat { .. } => {
                self.close_scope();
                self.close_scope();
            }
            Kind::Local { keyword, names, .. } => {
                for name in &names.items {
                    self.declare(self.tree.node_text(*name), self.is_const(*keyword));
                }
            }
            Kind::Block { .. } => match parent.map(|parent| self.tree.kind(parent)) {
                Some(Kind::Chunk { .. } | Kind::FunctionBody { .. } | Kind::Arrow { .. }) => {}
                Some(Kind::Repeat { .. }) => {
                    let locals = self.function().locals.len();
                    self.land(Jump::Continue, locals);
                }
                Some(Kind::While { .. } | Kind::NumericFor { .. } | Kind::GenericFor { .. }) => {
                    self.close_scope();
                    self.close_scope();
                }
                _ => self.close_scope(),
            },
            _ => {}
        }
    }
}
