//! Says what the call around a place takes.
use super::definition::each_node;
use super::Checker;
use crate::parser::{Kind, NodeId, Op, Tree};

pub struct Signature {
    /// Such as `add(a: integer): boolean`.
    pub label: String,
    /// How long the part of `label` before the first parameter is.
    pub before: usize,
    /// Each parameter as `label` shows it, with `, ` between them.
    pub params: Vec<String>,
    /// The text above the function.
    pub text: String,
}

pub struct SignatureHelp {
    /// One for each overload.
    pub signatures: Vec<Signature>,
    /// The first signature that takes as many arguments as the call has.
    pub best: usize,
    /// The argument at the place, from 0. One for `...` counts as that parameter.
    pub argument: usize,
}

/// Where the arguments of a call start, when a `(` comes after its callee.
fn after_paren(source: &[u8], callee_end: usize) -> Option<usize> {
    let mut rest = source[callee_end..].trim_ascii_start();
    rest = rest.strip_prefix(b"?").unwrap_or(rest);
    rest = rest.strip_prefix(b".").unwrap_or(rest).trim_ascii_start();
    Some(source.len() - rest.strip_prefix(b"(")?.len())
}

/// The innermost call with the place between its `(` and `)`.
fn call_at(tree: &Tree, at: usize) -> Option<NodeId> {
    let mut found = None;
    each_node(tree, |node, _| match tree.kind(node) {
        Kind::Call { left, close: Some(close), .. } => {
            let start = after_paren(&tree.source, tree.span(*left).end as usize);
            if start.is_none_or(|start| at < start) {
                return;
            }
            let close = tree[*close].span.range();
            // Without a `)`, the call goes on until something else is written.
            let goes_on = || close.is_empty() && tree.source[close.start..at].trim_ascii().is_empty();
            if at <= close.start || goes_on() {
                found = Some(node);
            }
        }
        // The code of a function is not an argument of the call that takes the function.
        Kind::FunctionBody { .. } => {
            let span = tree.span(node).range();
            if span.start < at && at < span.end {
                found = None;
            }
        }
        _ => {}
    });
    found
}

/// How many commas between the arguments come before the place.
fn argument_at(tree: &Tree, arguments: &[NodeId], at: usize) -> usize {
    let mut current = 0;
    for (i, argument) in arguments.iter().enumerate() {
        let start = tree.span(*argument).end as usize;
        let end = arguments.get(i + 1).map_or(at, |next| at.min(tree.span(*next).start as usize));
        if start < end && tree.source[start..end].contains(&b',') {
            current = i + 1;
        }
    }
    current
}

impl Checker {
    /// What the call around the byte `at` of a file takes.
    pub fn signature_help(&self, path: &str, at: usize) -> Option<SignatureHelp> {
        let source = self.source(&self.full_path(path));
        let call = call_at(&source.tree, at)?;
        let file = self.read(path);
        let tree = file.tree();
        let Kind::Call { left: callee, arguments, .. } = tree.kind(call) else { return None };
        let t = file.learned.names.borrow().get(callee).cloned()?;
        let (named, is_method) = match tree.kind(*callee) {
            Kind::Index { op, right, .. } if op.names_field() => (*right, matches!(op, Op::Colon | Op::NavColon)),
            _ => (*callee, false),
        };
        let name = tree.name_of(named).map_or("fun".into(), String::from_utf8_lossy);
        let mut argument = argument_at(tree, &arguments.items, at) + usize::from(is_method);
        let (mut signatures, mut best) = (Vec::new(), None);
        self.seen_from(&file, || {
            let mains = self.members(&self.non_nil(&t)).into_iter().filter_map(|member| self.call_of(&member));
            for one in mains.flat_map(|main| self.calls(&main)) {
                let Some(mut function) = one.function().map(|function| function.clone()) else { continue };
                let params = self.show_params(&function, 1);
                let takes_all = function.vararg.is_some() || argument < params.len();
                // Each overload has a signature of its own.
                function.overloads.clear();
                let label = self.signature_of(&self.new_fn(function)).replacen("fun(", &format!("{name}("), 1);
                let before = label.find('(').expect("a function has parameters") + 1;
                if takes_all {
                    best.get_or_insert(signatures.len());
                }
                signatures.push(Signature { label, before, params, text: self.text_above(&one) });
            }
        });
        let best = best.unwrap_or(0);
        let params = &signatures.get(best)?.params;
        if argument >= params.len() && params.last().is_some_and(|last| last == "...") {
            argument = params.len() - 1;
        }
        Some(SignatureHelp { signatures, best, argument })
    }
}
