use super::ast::{Kind, NodeId, Op, TokenId, Tree};
use super::edit::Edit;
use super::token::Span;

/// Whether a value is certainly not NaN: a length or a written number.
fn is_ordered(tree: &Tree, node: NodeId) -> bool {
    matches!(tree.kind(node), Kind::Number { .. } | Kind::Unary { op: Op::Length, .. })
}

/// The operator that keeps every value of the negated condition the same.
/// `not (a < b)` is true for NaN, and `a >= b` is false, so `<` has one only between
/// numbers that are not NaN.
fn opposite_of(tree: &Tree, node: NodeId) -> Option<Op> {
    let Kind::Binary { left, op, right, .. } = tree.kind(node) else { return None };
    let order = match op {
        Op::And => return Some(Op::Or),
        Op::Or => return Some(Op::And),
        Op::Equal => return Some(Op::NotEqual),
        Op::NotEqual => return Some(Op::Equal),
        Op::Less => Op::GreaterEqual,
        Op::GreaterEqual => Op::Less,
        Op::Greater => Op::LessEqual,
        Op::LessEqual => Op::Greater,
        _ => return None,
    };
    (is_ordered(tree, *left) && is_ordered(tree, *right)).then_some(order)
}

fn binds_tightly(tree: &Tree, node: NodeId) -> bool {
    match tree.kind(node) {
        Kind::Name { .. }
        | Kind::Paren { .. }
        | Kind::Boolean { .. }
        | Kind::Nil { .. }
        | Kind::Unary { .. }
        | Kind::Call { .. } => true,
        Kind::Index { op, .. } => matches!(op, Op::Dot | Op::Bracket | Op::Colon),
        _ => false,
    }
}

/// Whether `inner` needs the parentheses around it, as an operand of `outer`.
fn needs_parens(tree: &Tree, inner: NodeId, outer: Option<Op>) -> bool {
    let Some(outer) = outer else { return false };
    match tree.kind(inner) {
        Kind::Binary { op, .. } => *op == Op::Coalesce || *op == Op::Or && outer == Op::And,
        Kind::Unary { .. } | Kind::Index { .. } | Kind::Call { .. } => false,
        _ => !binds_tightly(tree, inner),
    }
}

struct Negation<'a> {
    tree: &'a Tree,
    edits: Vec<Edit>,
}

impl Negation<'_> {
    fn replace(&mut self, token: TokenId, text: &str) {
        let Span { start, end, .. } = self.tree[token].span;
        self.edits.push(Edit { start, end, text: text.into() });
    }

    fn insert(&mut self, at: u32, text: &str) {
        self.edits.push(Edit { start: at, end: at, text: text.into() });
    }

    /// `outer` joins the result to its neighbor.
    fn negate(&mut self, node: NodeId, outer: Option<Op>) {
        let tree = self.tree;
        if let Kind::Paren { expression, .. } = tree.kind(node)
            && opposite_of(tree, *expression).is_some()
        {
            return self.negate(*expression, None);
        }
        if let Kind::Unary { op: Op::Not, op_token, right } = tree.kind(node) {
            self.replace(*op_token, " ");
            if let Kind::Paren { open, expression, close } = tree.kind(*right)
                && !needs_parens(tree, *expression, outer)
            {
                self.replace(*open, " ");
                self.replace(*close, " ");
            }
            return;
        }
        let Span { start, end, .. } = tree.span(node);
        let Some(opposite) = opposite_of(tree, node) else {
            let is_tight = binds_tightly(tree, node);
            self.insert(start, if is_tight { "not " } else { "not (" });
            if !is_tight {
                self.insert(end, ")");
            }
            return;
        };
        let Kind::Binary { left, op_token, right, .. } = tree.kind(node) else { return };
        if opposite == Op::Or && outer == Some(Op::And) {
            self.insert(start, "(");
            self.insert(end, ")");
        }
        if matches!(opposite, Op::And | Op::Or) {
            self.negate(*left, Some(opposite));
            self.negate(*right, Some(opposite));
        }
        self.replace(*op_token, opposite.text());
    }
}

/// The edits that make a condition true exactly when it was false. They change
/// single tokens, so the comments in the condition stay.
pub fn negate(tree: &Tree, condition: NodeId) -> Vec<Edit> {
    let mut negation = Negation { tree, edits: Vec::new() };
    negation.negate(condition, None);
    negation.edits
}
