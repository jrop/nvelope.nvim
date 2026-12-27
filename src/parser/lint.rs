//! Rules about the style of code. Each one gives what it finds in source order.
use super::ast::{Kind, Next, NodeId, TokenId, Tree, Visit};
use super::edit::Edit;
use super::negate::negate;
use super::scope::Scope;
use super::token::Span;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub struct Problem {
    pub span: Span,
    pub message: Vec<u8>,
    /// Edits that cannot change what the code does.
    pub fix: Option<Vec<Edit>>,
}

fn problem(span: Span, message: impl Into<Vec<u8>>) -> Problem {
    Problem { span, message: message.into(), fix: None }
}

fn each_node(tree: &Tree, mut on: impl FnMut(NodeId)) {
    tree.visit(tree.root, |visit, node, _| {
        if visit == Visit::Enter {
            on(node);
        }
        Next::Go
    });
}

fn replace(tree: &Tree, token: TokenId, text: &str) -> Edit {
    let Span { start, end, .. } = tree[token].span;
    Edit { start, end, text: text.into() }
}

pub fn no_goto(tree: &Tree) -> Vec<Problem> {
    let mut out = Vec::new();
    each_node(tree, |node| match tree.kind(node) {
        Kind::Goto { .. } => {
            out.push(problem(tree.span(node), "use structured control flow instead of goto"));
        }
        Kind::Label { .. } => {
            out.push(problem(tree.span(node), "use structured control flow instead of labels"));
        }
        _ => {}
    });
    out
}

pub fn else_after_return(tree: &Tree) -> Vec<Problem> {
    // Without its `else`, the body shares its locals with the code below it. So a fix
    // is safe only when no code follows: neither a statement, nor the condition of an
    // `until`, which can read the locals of its loop.
    let (mut is_last, mut until_reads) = (HashSet::new(), HashSet::new());
    let mut out = Vec::new();
    let returns = |clause: &NodeId| {
        let Kind::IfClause { body, .. } = tree.kind(*clause) else { return false };
        let last = tree.statements(*body).last();
        last.is_some_and(|last| matches!(tree.kind(*last), Kind::Return { .. }))
    };
    each_node(tree, |node| match tree.kind(node) {
        Kind::Repeat { body, .. } => {
            until_reads.insert(*body);
        }
        Kind::Block { body } if !until_reads.contains(&node) => is_last.extend(body.last().copied()),
        Kind::If { clauses, else_token: Some(else_token), else_body: Some(body), end_token }
            if clauses.iter().all(returns) =>
        {
            let fix = vec![replace(tree, *else_token, "end"), replace(tree, *end_token, " ")];
            out.push(Problem {
                fix: is_last.contains(&node).then_some(fix),
                ..problem(tree.span(*body), "drop this else: every branch before it returns")
            });
        }
        _ => {}
    });
    out
}

pub fn if_wraps_function_body(tree: &Tree) -> Vec<Problem> {
    let mut out = Vec::new();
    each_node(tree, |node| {
        let Kind::FunctionBody { body, .. } = tree.kind(node) else { return };
        let Some(last) = tree.statements(*body).last() else { return };
        let Kind::If { clauses, else_body: None, end_token, .. } = tree.kind(*last) else { return };
        let [clause] = clauses[..] else { return };
        let Kind::IfClause { condition, then, body, .. } = tree.kind(clause) else { return };
        if tree.statements(*body).len() < 2 {
            return;
        }
        let mut fix = negate(tree, *condition);
        fix.push(replace(tree, *then, "then return end"));
        fix.push(replace(tree, *end_token, " "));
        let message = "invert this if and return early, so its body needs no nesting";
        out.push(Problem { fix: Some(fix), ..problem(tree.span(*last), message) });
    });
    out
}

/// Each function counts from zero.
pub fn nesting_depth(tree: &Tree, limit: usize) -> Vec<Problem> {
    let mut out = Vec::new();
    let mut depths = vec![0];
    tree.visit(tree.root, |visit, node, _| {
        let depth = depths.last_mut().expect("a chunk counts from zero");
        match (visit, tree.kind(node)) {
            (Visit::Enter, Kind::FunctionBody { .. } | Kind::Arrow { .. }) => depths.push(0),
            (Visit::Leave, Kind::FunctionBody { .. } | Kind::Arrow { .. }) => {
                depths.pop();
            }
            (
                _,
                Kind::If { .. }
                | Kind::While { .. }
                | Kind::Repeat { .. }
                | Kind::NumericFor { .. }
                | Kind::GenericFor { .. }
                | Kind::Do { .. },
            ) => {
                if visit == Visit::Leave {
                    *depth -= 1;
                    return Next::Go;
                }
                *depth += 1;
                if *depth > limit {
                    let message = format!("this block nests {depth} deep, more than the limit of {limit}");
                    out.push(problem(tree.span(node), message));
                }
            }
            _ => {}
        }
        Next::Go
    });
    out
}

pub fn unused_local(tree: &Tree, scope: &Scope) -> Vec<Problem> {
    let mut out = Vec::new();
    for binding in &scope.bindings {
        let Some(declaration) = binding.declaration else { continue };
        if binding.reads.is_empty() && !binding.name.starts_with(b"_") {
            let message = [b"'", binding.name, b"' is never read"].concat();
            out.push(problem(tree.span(declaration), message));
        }
    }
    out
}

/// The variables that hide another one of the same function. In `local opts = opts or {}`, the
/// new variable stands for the old one, so it does not count.
pub fn redefined_local(tree: &Tree, scope: &Scope) -> Vec<Problem> {
    let mut out = Vec::new();
    let mut values = HashMap::new();
    each_node(tree, |node| {
        if let Kind::Local { names, values: given, .. } = tree.kind(node) {
            values.extend(names.items.iter().map(|name| (*name, &given.items)));
        }
    });
    for binding in &scope.bindings {
        let (Some(declaration), Some(hidden)) = (binding.declaration, binding.hides) else {
            continue;
        };
        let hidden = &scope.bindings[hidden.0 as usize];
        let Some(first) = hidden.declaration else {
            continue;
        };
        let stands_for_it = values.get(&declaration).is_some_and(|given| {
            let mut spans = given.iter().map(|value| tree.span(*value).range());
            spans.any(|span| hidden.reads.iter().any(|read| span.contains(&(tree.span(*read).start as usize))))
        });
        if !stands_for_it && !binding.name.starts_with(b"_") {
            let line = tree.span(first).line.to_string();
            let message = [b"'", binding.name, b"' hides the one of line ", line.as_bytes()].concat();
            out.push(problem(tree.span(declaration), message));
        }
    }
    out
}

pub fn undefined_global(tree: &Tree, scope: &Scope, is_known: impl Fn(&[u8]) -> bool) -> Vec<Problem> {
    let mut out = Vec::new();
    for name in &scope.globals {
        let text = tree.node_text(*name);
        if !is_known(text) {
            out.push(problem(tree.span(*name), [b"'", text, b"' is not a known global"].concat()));
        }
    }
    out
}
