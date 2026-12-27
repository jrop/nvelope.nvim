//! Says what each token of a file is, for an editor that colors the code. The parser of an
//! editor can be older than the syntax, and then reads `const` as a variable.
use super::Checker;
use crate::parser::{Kind, List, Next, NodeId, Part, Span, TokenKind, Tree, Visit};
use crate::types::syntax::TokenType;
use std::collections::{HashMap, HashSet};

pub struct TypedToken {
    /// It never goes over the end of a line.
    pub span: Span,
    pub kind: TokenType,
}

/// What the names are, from the code around them.
struct Roles<'a> {
    tree: &'a Tree,
    /// The names that a call, a function, a field, or a label uses. A label has no type.
    of: HashMap<NodeId, Option<TokenType>>,
    /// The names in the parameters of the functions.
    parameters: HashSet<NodeId>,
}

impl Roles<'_> {
    /// Notes the name that `target` ends with, such as `b` in `a.b`.
    fn name(&mut self, target: NodeId, role: TokenType) {
        match self.tree.kind(target) {
            Kind::Index { op, right, .. } if op.names_field() => self.of.insert(*right, Some(role)),
            Kind::Name { .. } => self.of.insert(target, Some(role)),
            _ => None,
        };
    }

    fn is_function(&self, value: NodeId) -> bool {
        matches!(self.tree.kind(self.tree.strip(value)), Kind::Function { .. } | Kind::Arrow { .. })
    }

    fn assign(&mut self, targets: &List, values: &List) {
        for (target, value) in targets.items.iter().zip(&values.items) {
            if self.is_function(*value) {
                self.name(*target, TokenType::Function);
            }
        }
    }

    /// Notes what `node` says about its names. The walk comes to a node before its children,
    /// so the outer node decides: `b` in `a.b()` is a function, and not only a property.
    fn enter(&mut self, node: NodeId) {
        match self.tree.kind(node) {
            Kind::Index { op, right, .. } if op.names_field() => {
                self.of.entry(*right).or_insert(Some(TokenType::Property));
            }
            Kind::Call { left, .. } => {
                let is_method = matches!(self.tree.kind(*left), Kind::Index { op, .. } if op.text().ends_with(':'));
                self.name(*left, if is_method { TokenType::Method } else { TokenType::Function });
            }
            Kind::FunctionStatement { target, is_method, .. } => {
                self.name(*target, if *is_method { TokenType::Method } else { TokenType::Function });
            }
            Kind::LocalFunction { name, .. } => self.name(*name, TokenType::Function),
            Kind::Local { names, values, .. } => self.assign(names, values),
            Kind::Assign { targets, values, .. } => self.assign(targets, values),
            Kind::NamedField { key, value, .. } => {
                let is_function = self.is_function(*value);
                self.name(*key, if is_function { TokenType::Function } else { TokenType::Property });
            }
            Kind::FunctionBody { params, .. } | Kind::Arrow { params, .. } => {
                self.parameters.extend(&params.names.items);
            }
            Kind::Goto { label, .. } | Kind::Label { name: label, .. } => _ = self.of.insert(*label, None),
            _ => {}
        }
    }
}

/// The type of a token of the code that is not a name. Brackets, separators, strings, and constants have
/// none: every editor reads those.
fn type_of(kind: &Kind, token: TokenKind, text: &[u8]) -> Option<TokenType> {
    use TokenKind::*;
    match token {
        Number => Some(TokenType::Number),
        // The other colons belong to a method and to a label.
        Colon if !matches!(kind, Kind::Conditional { .. }) => None,
        LParen | RParen | LBrace | RBrace | LBracket | RBracket | Semicolon | DoubleColon | Comma | Dot => None,
        String | LongString | Nil | True | False | Ellipsis | Eof | Unexpected => None,
        _ if text.first()?.is_ascii_alphabetic() => Some(TokenType::Keyword),
        _ => Some(TokenType::Operator),
    }
}

impl Checker {
    /// The tokens of the code and the annotations of a file that have a type, in source order.
    pub fn typed_tokens(&self, path: &str) -> Vec<TypedToken> {
        let path = self.full_path(path);
        let (source, docs) = (self.source(&path), self.docs(&path));
        let tree = &source.tree;
        let mut roles = Roles { tree, of: HashMap::new(), parameters: HashSet::new() };
        let mut out = Vec::new();
        tree.visit(tree.root, |visit, node, _| {
            if visit == Visit::Leave {
                return Next::Go;
            }
            roles.enter(node);
            let kind = tree.kind(node);
            if let Kind::Name { name } = kind {
                let declaration = source.names.binding_of(node).and_then(|id| source.names.variable(id).declaration);
                let is_parameter = declaration.is_some_and(|name| roles.parameters.contains(&name));
                let by_scope = if is_parameter { TokenType::Parameter } else { TokenType::Variable };
                let role = roles.of.get(&node).copied().unwrap_or(Some(by_scope));
                out.extend(role.map(|kind| TypedToken { span: tree[*name].span, kind }));
                return Next::Go;
            }
            kind.each_part(&mut |part| {
                if let Part::Token(id) = part
                    && let Some(kind) = type_of(kind, tree[id].kind, tree.token_text(id))
                {
                    out.push(TypedToken { span: tree[id].span, kind });
                }
            });
            Next::Go
        });
        // Code that is not complete has empty tokens in the place of the missing ones.
        out.retain(|token| !token.span.range().is_empty());
        for word in (0..docs.blocks.len()).flat_map(|block| &docs.doc(block).words) {
            let mut span = docs.span(word.range.start);
            span.end = word.range.end as u32;
            span.end_column += word.range.len() as u32 - 1;
            out.push(TypedToken { span, kind: word.kind });
        }
        out.sort_by_key(|token| token.span.start);
        out
    }
}
