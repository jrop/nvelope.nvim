//! Removes the branches that a condition with a known value rules out.
use super::{Module, Replacement};
use crate::Result;
use crate::parser::{Constant, Kind, Next, NodeId, Op, Span, Tree, Visit};

const REMOVED_STATEMENT: &[u8] = b"do end";

fn static_value(tree: &Tree, node: NodeId) -> Option<Constant> {
    match tree.kind(node) {
        Kind::Paren { expression, .. } => static_value(tree, *expression),
        Kind::Unary { op: Op::Not, right, .. } => {
            Some(Constant::Boolean(!static_value(tree, *right)?.is_true()))
        }
        Kind::Binary { left, op, right, .. } => {
            let left = static_value(tree, *left)?;
            match op {
                Op::And if !left.is_true() => Some(left),
                Op::Or if left.is_true() => Some(left),
                Op::And | Op::Or => static_value(tree, *right),
                Op::Equal => Some(Constant::Boolean(left == static_value(tree, *right)?)),
                Op::NotEqual => Some(Constant::Boolean(left != static_value(tree, *right)?)),
                _ => None,
            }
        }
        _ => tree.constant(node),
    }
}

/// Whether the condition always holds or never does, when that is known.
fn truth(tree: &Tree, condition: NodeId) -> Option<bool> {
    static_value(tree, condition).map(|value| value.is_true())
}

/// One arm of an `if`.
struct Clause {
    /// The whole arm, from its keyword to the end of its body.
    whole: Span,
    keyword: Span,
    /// An `else` has neither.
    condition: Option<NodeId>,
    then: Option<Span>,
    body: NodeId,
    truth: Option<bool>,
}

struct Removal<'a> {
    tree: &'a Tree,
    out: Vec<Replacement>,
    /// What is left to look at: conditions and bodies of arms that stay.
    pending: Vec<NodeId>,
}

impl Removal<'_> {
    fn put(&mut self, span: Span, text: &[u8]) {
        if span.start < span.end || !text.is_empty() {
            self.out.push(Replacement { span, text: text.to_vec() });
        }
    }

    fn clauses(&self, clauses: &[NodeId], else_arm: Option<(Span, NodeId)>) -> Vec<Clause> {
        let tree = self.tree;
        let mut out = Vec::new();
        for clause in clauses {
            let Kind::IfClause { keyword, condition, then, body } = tree.kind(*clause) else { continue };
            out.push(Clause {
                whole: tree.span(*clause),
                keyword: tree[*keyword].span,
                condition: Some(*condition),
                then: Some(tree[*then].span),
                body: *body,
                truth: truth(tree, *condition),
            });
        }
        out.extend(else_arm.map(|(keyword, body)| Clause {
            whole: if tree.statements(body).is_empty() { keyword } else { keyword.to(tree.span(body)) },
            keyword,
            condition: None,
            then: None,
            body,
            truth: Some(true),
        }));
        out
    }

    /// Makes `clause` an arm without a condition.
    fn unconditional(&mut self, clause: &Clause, keyword: &[u8]) {
        self.put(clause.keyword, keyword);
        let condition = clause.condition.map(|condition| self.tree.span(condition));
        for span in condition.into_iter().chain(clause.then) {
            self.put(span, b"");
        }
    }

    fn fold_if(&mut self, statement: NodeId, clauses: Vec<Clause>) {
        // Nothing runs after the first arm that always does.
        let certain = clauses.iter().position(|clause| clause.truth == Some(true));
        let end = certain.map_or(clauses.len(), |certain| certain + 1);
        let is_kept = |(i, clause): (usize, &Clause)| i < end && clause.truth != Some(false);
        let kept: Vec<&Clause> =
            clauses.iter().enumerate().filter(|arm| is_kept(*arm)).map(|(_, clause)| clause).collect();
        let (Some(first), Some(last)) = (kept.first(), kept.last()) else {
            return self.put(self.tree.span(statement), REMOVED_STATEMENT);
        };
        for (_, clause) in clauses.iter().enumerate().filter(|arm| !is_kept(*arm)) {
            self.put(clause.whole, b"");
        }
        if first.truth == Some(true) {
            self.unconditional(first, b"do");
        } else {
            if self.tree.text(first.keyword) == b"elseif" {
                self.put(first.keyword, b"if");
            }
            if last.truth == Some(true) && last.condition.is_some() {
                self.unconditional(last, b"else");
            }
        }
        for clause in &kept {
            self.pending.extend(clause.condition.filter(|_| clause.truth.is_none()));
            self.pending.push(clause.body);
        }
    }
}

pub fn pass(module: &Module) -> Result<Vec<Replacement>> {
    let tree = module.tree;
    let mut removal = Removal { tree, out: Vec::new(), pending: vec![tree.root] };
    while let Some(root) = removal.pending.pop() {
        tree.visit(root, |visit, node, _| {
            if visit == Visit::Leave {
                return Next::Go;
            }
            match tree.kind(node) {
                Kind::If { clauses, else_token, else_body, .. } => {
                    let else_arm = else_token.map(|token| tree[token].span).zip(*else_body);
                    let clauses = removal.clauses(clauses, else_arm);
                    removal.fold_if(node, clauses);
                    Next::Skip
                }
                Kind::While { condition, .. } if truth(tree, *condition) == Some(false) => {
                    removal.put(tree.span(node), REMOVED_STATEMENT);
                    Next::Skip
                }
                _ => Next::Go,
            }
        });
    }
    Ok(removal.out)
}
