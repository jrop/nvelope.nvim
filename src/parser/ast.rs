//! The syntax tree. Its nodes lie in one list and name each other by number, so
//! threads can share a tree.
use super::token::{Span, Token, TokenKind, Trivia};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TokenId(pub u32);

/// Items with the tokens between them: separator `i` follows item `i`, so a
/// trailing separator makes both lists the same length.
#[derive(Clone, Debug, Default)]
pub struct List {
    pub items: Vec<NodeId>,
    pub separators: Vec<TokenId>,
}

/// The canonical spelling of an operator, so `&&`, `||`, and `!=` are `And`, `Or`,
/// and `NotEqual`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    Or,
    And,
    Coalesce,
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    BitOr,
    /// Xor with two operands, and the complement with one.
    BitXor,
    BitAnd,
    ShiftLeft,
    ShiftRight,
    ShiftArithRight,
    Concat,
    Add,
    /// The difference of two operands, and the negation of one.
    Subtract,
    Multiply,
    Divide,
    Modulo,
    Power,
    Not,
    Length,
    /// `a.b`
    Dot,
    /// `a?.b`, and a call such as `a?."x"`
    Nav,
    /// `a:b`, which is always the callee of a call
    Colon,
    /// `a?.:b`
    NavColon,
    /// `a[b]`
    Bracket,
    /// `a?.[b]`
    NavBracket,
    /// `a(b)`
    Paren,
    /// `a?.(b)`
    NavParen,
}

impl Op {
    pub fn text(self) -> &'static str {
        use Op::*;
        match self {
            Or => "or",
            And => "and",
            Coalesce => "??",
            Equal => "==",
            NotEqual => "~=",
            Less => "<",
            LessEqual => "<=",
            Greater => ">",
            GreaterEqual => ">=",
            BitOr => "|",
            BitXor => "~",
            BitAnd => "&",
            ShiftLeft => "<<",
            ShiftRight => ">>",
            ShiftArithRight => "~>>",
            Concat => "..",
            Add => "+",
            Subtract => "-",
            Multiply => "*",
            Divide => "/",
            Modulo => "%",
            Power => "^",
            Not => "not",
            Length => "#",
            Dot => ".",
            Nav => "?.",
            Colon => ":",
            NavColon => "?.:",
            Bracket => "[",
            NavBracket => "?.[",
            Paren => "(",
            NavParen => "?.(",
        }
    }

    /// How tightly a binary operator binds to its left and to its right, from
    /// LuaJIT's `priority` table. A lower right power groups to the right.
    pub fn binary_powers(self) -> Option<(u8, u8)> {
        use Op::*;
        Some(match self {
            Or | Coalesce => (1, 1),
            And => (2, 2),
            Equal | NotEqual | Less | LessEqual | Greater | GreaterEqual => (3, 3),
            BitOr => (4, 4),
            BitXor => (5, 5),
            BitAnd => (6, 6),
            ShiftLeft | ShiftRight | ShiftArithRight => (7, 7),
            Concat => (9, 8),
            Add | Subtract => (10, 10),
            Multiply | Divide | Modulo => (11, 11),
            Power => (14, 13),
            _ => return None,
        })
    }

    /// Whether the operator indexes its left operand.
    pub fn is_index(self) -> bool {
        self.names_field() || matches!(self, Op::Bracket | Op::NavBracket)
    }

    /// Whether the right operand is the name of a field.
    pub fn names_field(self) -> bool {
        matches!(self, Op::Dot | Op::Nav | Op::Colon | Op::NavColon)
    }

    /// Whether the rest of the chain is skipped when the left operand is nil.
    pub fn is_guarded(self) -> bool {
        matches!(self, Op::Nav | Op::NavColon | Op::NavBracket | Op::NavParen)
    }
}

#[derive(Clone, Debug)]
pub struct Params {
    pub open: Option<TokenId>,
    pub names: List,
    pub vararg: Option<TokenId>,
    pub close: Option<TokenId>,
}

/// Every kind of node. The fields are in source order.
#[derive(Clone, Debug)]
pub enum Kind {
    /// Its trailing comments are the leading trivia of `eof`.
    Chunk { body: NodeId, eof: TokenId },
    Block { body: Vec<NodeId> },
    Name { name: TokenId },
    Number { token: TokenId },
    String { token: TokenId },
    Nil { token: TokenId },
    Boolean { token: TokenId },
    Vararg { token: TokenId },
    Unary { op: Op, op_token: TokenId, right: NodeId },
    Binary { left: NodeId, op: Op, op_token: TokenId, right: NodeId },
    /// `a.b`, `a:b`, `a[b]`, and the same after a `?.`
    Index { left: NodeId, op: Op, op_tokens: Vec<TokenId>, right: NodeId, close: Option<TokenId> },
    /// A call such as `f "x"` has no `op`. The callee of a method call is an index
    /// with a `:`.
    Call {
        left: NodeId,
        op: Option<Op>,
        op_tokens: Vec<TokenId>,
        arguments: List,
        close: Option<TokenId>,
    },
    Paren { open: TokenId, expression: NodeId, close: TokenId },
    Function { keyword: TokenId, body: NodeId },
    Table { open: TokenId, fields: List, close: TokenId },
    Conditional {
        condition: NodeId,
        question: TokenId,
        consequent: NodeId,
        colon: TokenId,
        alternate: NodeId,
    },
    /// `x -> e`, `|a, b| -> e`, and `|| -> e`. With a `do`, `body` is a block.
    Arrow {
        params: Params,
        arrow: TokenId,
        do_token: Option<TokenId>,
        body: NodeId,
        end_token: Option<TokenId>,
    },
    /// `keyword` is `local` or `const`.
    Local { keyword: TokenId, names: List, equal: Option<TokenId>, values: List },
    LocalFunction { keyword: TokenId, function: TokenId, name: NodeId, body: NodeId },
    Assign { targets: List, equal: TokenId, values: List },
    /// `op` is the binary operator that the assignment applies.
    CompoundAssign { target: NodeId, op: Op, op_token: TokenId, value: NodeId },
    CallStatement { expression: NodeId },
    Do { keyword: TokenId, body: NodeId, end_token: TokenId },
    While { keyword: TokenId, condition: NodeId, do_token: TokenId, body: NodeId, end_token: TokenId },
    Repeat { keyword: TokenId, body: NodeId, until: TokenId, condition: NodeId },
    IfClause { keyword: TokenId, condition: NodeId, then: TokenId, body: NodeId },
    If {
        clauses: Vec<NodeId>,
        else_token: Option<TokenId>,
        else_body: Option<NodeId>,
        end_token: TokenId,
    },
    NumericFor {
        keyword: TokenId,
        name: NodeId,
        equal: TokenId,
        from: NodeId,
        comma: TokenId,
        to: NodeId,
        step_comma: Option<TokenId>,
        step: Option<NodeId>,
        do_token: TokenId,
        body: NodeId,
        end_token: TokenId,
    },
    GenericFor {
        keyword: TokenId,
        names: List,
        in_token: TokenId,
        values: List,
        do_token: TokenId,
        body: NodeId,
        end_token: TokenId,
    },
    /// The implicit `self` of a method is not among the parameters.
    FunctionStatement { keyword: TokenId, target: NodeId, is_method: bool, body: NodeId },
    Return { keyword: TokenId, values: List },
    Break { keyword: TokenId },
    Continue { keyword: TokenId },
    Goto { keyword: TokenId, label: NodeId },
    Label { open: TokenId, name: NodeId, close: TokenId },
    /// A lone `;`, also one after a `return`.
    Empty { semicolon: TokenId },
    FunctionBody { params: Params, body: NodeId, end_token: TokenId },
    PositionalField { value: NodeId },
    NamedField { key: NodeId, equal: TokenId, value: NodeId },
    IndexedField { open: TokenId, key: NodeId, close: TokenId, equal: TokenId, value: NodeId },
}

#[derive(Clone, Debug)]
pub struct Node {
    pub kind: Kind,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Token(TokenId),
    Node(NodeId),
}

impl Kind {
    /// Calls `on` with each token and each child, in source order.
    pub fn each_part(&self, on: &mut dyn FnMut(Part)) {
        use Kind::*;
        use Part::{Node as N, Token as T};
        let list = |list: &List, on: &mut dyn FnMut(Part)| {
            for (i, item) in list.items.iter().enumerate() {
                on(N(*item));
                if let Some(separator) = list.separators.get(i) {
                    on(T(*separator));
                }
            }
        };
        let token = |token: &Option<TokenId>, on: &mut dyn FnMut(Part)| {
            if let Some(token) = token {
                on(T(*token));
            }
        };
        let params = |params: &Params, on: &mut dyn FnMut(Part)| {
            token(&params.open, on);
            list(&params.names, on);
            token(&params.vararg, on);
            token(&params.close, on);
        };
        match self {
            Chunk { body, eof } => {
                on(N(*body));
                on(T(*eof));
            }
            Block { body } => body.iter().for_each(|node| on(N(*node))),
            Name { name: token }
            | Number { token }
            | String { token }
            | Nil { token }
            | Boolean { token }
            | Vararg { token }
            | Break { keyword: token }
            | Continue { keyword: token }
            | Empty { semicolon: token } => on(T(*token)),
            Unary { op_token, right, .. } => {
                on(T(*op_token));
                on(N(*right));
            }
            Binary { left, op_token, right, .. } => {
                on(N(*left));
                on(T(*op_token));
                on(N(*right));
            }
            Index { left, op_tokens, right, close, .. } => {
                on(N(*left));
                op_tokens.iter().for_each(|token| on(T(*token)));
                on(N(*right));
                token(close, on);
            }
            Call { left, op_tokens, arguments, close, .. } => {
                on(N(*left));
                op_tokens.iter().for_each(|token| on(T(*token)));
                list(arguments, on);
                token(close, on);
            }
            Paren { open, expression, close } => {
                on(T(*open));
                on(N(*expression));
                on(T(*close));
            }
            Function { keyword, body } => {
                on(T(*keyword));
                on(N(*body));
            }
            Table { open, fields, close } => {
                on(T(*open));
                list(fields, on);
                on(T(*close));
            }
            Conditional { condition, question, consequent, colon, alternate } => {
                on(N(*condition));
                on(T(*question));
                on(N(*consequent));
                on(T(*colon));
                on(N(*alternate));
            }
            Arrow { params: header, arrow, do_token, body, end_token } => {
                params(header, on);
                on(T(*arrow));
                token(do_token, on);
                on(N(*body));
                token(end_token, on);
            }
            Local { keyword, names, equal, values } => {
                on(T(*keyword));
                list(names, on);
                token(equal, on);
                list(values, on);
            }
            LocalFunction { keyword, function, name, body } => {
                on(T(*keyword));
                on(T(*function));
                on(N(*name));
                on(N(*body));
            }
            Assign { targets, equal, values } => {
                list(targets, on);
                on(T(*equal));
                list(values, on);
            }
            CompoundAssign { target, op_token, value, .. } => {
                on(N(*target));
                on(T(*op_token));
                on(N(*value));
            }
            CallStatement { expression } => on(N(*expression)),
            Do { keyword, body, end_token } => {
                on(T(*keyword));
                on(N(*body));
                on(T(*end_token));
            }
            While { keyword, condition, do_token, body, end_token } => {
                on(T(*keyword));
                on(N(*condition));
                on(T(*do_token));
                on(N(*body));
                on(T(*end_token));
            }
            Repeat { keyword, body, until, condition } => {
                on(T(*keyword));
                on(N(*body));
                on(T(*until));
                on(N(*condition));
            }
            IfClause { keyword, condition, then, body } => {
                on(T(*keyword));
                on(N(*condition));
                on(T(*then));
                on(N(*body));
            }
            If { clauses, else_token, else_body, end_token } => {
                clauses.iter().for_each(|clause| on(N(*clause)));
                token(else_token, on);
                if let Some(body) = else_body {
                    on(N(*body));
                }
                on(T(*end_token));
            }
            NumericFor {
                keyword, name, equal, from, comma, to, step_comma, step, do_token, body, end_token,
            } => {
                on(T(*keyword));
                on(N(*name));
                on(T(*equal));
                on(N(*from));
                on(T(*comma));
                on(N(*to));
                token(step_comma, on);
                if let Some(step) = step {
                    on(N(*step));
                }
                on(T(*do_token));
                on(N(*body));
                on(T(*end_token));
            }
            GenericFor { keyword, names, in_token, values, do_token, body, end_token } => {
                on(T(*keyword));
                list(names, on);
                on(T(*in_token));
                list(values, on);
                on(T(*do_token));
                on(N(*body));
                on(T(*end_token));
            }
            FunctionStatement { keyword, target, body, .. } => {
                on(T(*keyword));
                on(N(*target));
                on(N(*body));
            }
            Return { keyword, values } => {
                on(T(*keyword));
                list(values, on);
            }
            Goto { keyword, label } => {
                on(T(*keyword));
                on(N(*label));
            }
            Label { open, name, close } => {
                on(T(*open));
                on(N(*name));
                on(T(*close));
            }
            FunctionBody { params: header, body, end_token } => {
                params(header, on);
                on(N(*body));
                on(T(*end_token));
            }
            PositionalField { value } => on(N(*value)),
            NamedField { key, equal, value } => {
                on(N(*key));
                on(T(*equal));
                on(N(*value));
            }
            IndexedField { open, key, close, equal, value } => {
                on(T(*open));
                on(N(*key));
                on(T(*close));
                on(T(*equal));
                on(N(*value));
            }
        }
    }
}

/// Why a source does not parse, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub span: Span,
    pub message: Vec<u8>,
}

/// What a visitor sees: a node before its children, or after them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visit {
    Enter,
    Leave,
}

/// What a visitor wants next. `Skip` skips the children of a node that it enters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Go,
    Skip,
    Stop,
}

#[derive(Clone, Debug)]
pub struct Tree {
    pub source: Vec<u8>,
    /// The tokens that the parser took, then the empty ones that stand for missing tokens.
    pub tokens: Vec<Token>,
    pub trivia: Vec<Trivia>,
    pub nodes: Vec<Node>,
    pub root: NodeId,
    pub errors: Vec<Diagnostic>,
}

impl std::ops::Index<NodeId> for Tree {
    type Output = Node;
    fn index(&self, id: NodeId) -> &Node {
        &self.nodes[id.0 as usize]
    }
}

impl std::ops::Index<TokenId> for Tree {
    type Output = Token;
    fn index(&self, id: TokenId) -> &Token {
        &self.tokens[id.0 as usize]
    }
}

/// Whether the access or call `node`, or any below it in the chain, starts with `?.`. A
/// parenthesis ends the chain, because `(a?.b).c` always indexes its result.
pub(super) fn is_guarded(nodes: &[Node], mut node: NodeId) -> bool {
    loop {
        let (left, op) = match &nodes[node.0 as usize].kind {
            Kind::Index { left, op, .. } => (*left, Some(*op)),
            Kind::Call { left, op, .. } => (*left, *op),
            _ => return false,
        };
        if op.is_some_and(Op::is_guarded) {
            return true;
        }
        node = left;
    }
}

impl Tree {
    /// Whether nil on the left of a `?.` in the chain `node` skips the rest of it.
    pub fn is_guarded(&self, node: NodeId) -> bool {
        is_guarded(&self.nodes, node)
    }

    pub fn kind(&self, node: NodeId) -> &Kind {
        &self[node].kind
    }

    pub fn span(&self, node: NodeId) -> Span {
        self[node].span
    }

    /// The node with the parameters and the body of the function that the expression `node`
    /// writes out, as `function(x) return x end` or as `x -> x`.
    pub fn function_body(&self, node: NodeId) -> Option<NodeId> {
        match self.kind(node) {
            Kind::Function { body, .. } => Some(*body),
            Kind::Arrow { .. } => Some(node),
            _ => None,
        }
    }

    pub fn text(&self, span: Span) -> &[u8] {
        &self.source[span.range()]
    }

    pub fn token_text(&self, token: TokenId) -> &[u8] {
        self.text(self[token].span)
    }

    pub fn node_text(&self, node: NodeId) -> &[u8] {
        self.text(self.span(node))
    }

    pub fn leading(&self, token: TokenId) -> &[Trivia] {
        let range = &self[token].leading;
        &self.trivia[range.start as usize..range.end as usize]
    }

    pub fn trailing(&self, token: TokenId) -> &[Trivia] {
        let range = &self[token].trailing;
        &self.trivia[range.start as usize..range.end as usize]
    }

    /// The statements of a block, and nothing for another node.
    pub fn statements(&self, block: NodeId) -> &[NodeId] {
        match self.kind(block) {
            Kind::Block { body } => body,
            _ => &[],
        }
    }

    pub fn body(&self) -> NodeId {
        match self.kind(self.root) {
            Kind::Chunk { body, .. } => *body,
            _ => self.root,
        }
    }

    pub fn eof(&self) -> TokenId {
        let at = self.tokens.iter().position(|token| token.kind == TokenKind::Eof);
        TokenId(at.expect("every source ends in an Eof token") as u32)
    }

    pub fn children(&self, node: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        self.kind(node).each_part(&mut |part| {
            if let Part::Node(child) = part {
                out.push(child);
            }
        });
        out
    }

    pub fn first_token(&self, node: NodeId) -> Option<TokenId> {
        self.edge_token(node, |parts| parts.first().copied())
    }

    pub fn last_token(&self, node: NodeId) -> Option<TokenId> {
        self.edge_token(node, |parts| parts.last().copied())
    }

    fn edge_token(&self, node: NodeId, pick: fn(&[Part]) -> Option<Part>) -> Option<TokenId> {
        let mut part = Part::Node(node);
        while let Part::Node(node) = part {
            let mut parts = Vec::new();
            self.kind(node).each_part(&mut |part| parts.push(part));
            part = pick(&parts)?;
        }
        match part {
            Part::Token(token) => Some(token),
            Part::Node(_) => None,
        }
    }

    /// Walks from `root` in source order, and calls `on` with each node and its
    /// parent. It does not recurse, because a chain such as `1 + 1 + ...` makes a
    /// tree that is deeper than any call stack.
    pub fn visit(&self, root: NodeId, mut on: impl FnMut(Visit, NodeId, Option<NodeId>) -> Next) {
        let mut pending = vec![(Visit::Enter, root)];
        let mut open: Vec<NodeId> = Vec::new();
        while let Some((visit, node)) = pending.pop() {
            if visit == Visit::Leave {
                open.pop();
            }
            let next = on(visit, node, open.last().copied());
            if next == Next::Stop {
                return;
            }
            if visit == Visit::Leave {
                continue;
            }
            open.push(node);
            pending.push((Visit::Leave, node));
            if next == Next::Skip {
                continue;
            }
            let first = pending.len();
            self.kind(node).each_part(&mut |part| {
                if let Part::Node(child) = part {
                    pending.push((Visit::Enter, child));
                }
            });
            pending[first..].reverse();
        }
    }
}
