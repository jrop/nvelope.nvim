//! A lossless parser for LuaJIT that recovers from errors.
pub mod ast;
mod doc;
mod edit;
mod grammar;
mod lexer;
pub mod lint;
mod lower;
mod negate;
mod pretty;
mod read;
mod scope;
mod token;
mod verify;

pub use ast::{Diagnostic, Kind, List, Next, Node, NodeId, Op, Params, Part, TokenId, Tree, Visit};
pub use edit::{Edit, apply_edits};
pub use grammar::parse as parse_syntax;
pub use lexer::{Lexer, Lines, Outline, outline};
pub use lower::lower;
pub use pretty::pretty;
pub use read::Constant;
pub use scope::{Binding, BindingId, Scope, scope};
pub use token::{Span, Token, TokenKind, Trivia};

/// Parses `source` as LuaJIT does, so its errors include those that LuaJIT only
/// finds while it compiles, such as a `goto` without its label.
pub fn parse(source: &[u8]) -> Tree {
    let mut tree = parse_syntax(source);
    if tree.errors.is_empty() {
        tree.errors = verify::verify(&tree);
    }
    tree
}
