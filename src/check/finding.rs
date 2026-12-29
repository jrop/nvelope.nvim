use crate::parser::{Edit, Span};

/// The codes about code that works but needs a cleanup. Every other finding is an error: the
/// program may do the wrong thing, or the checker cannot tell.
const WARNINGS: [&str; 18] = [
    "access-invisible",
    "deprecated",
    "discard-returns",
    "duplicate-type",
    "else-after-return",
    "explicit-any",
    "if-wraps-function-body",
    "implicit-any",
    "missing-async",
    "nesting-depth",
    "never-true",
    "no-goto",
    "redefined-local",
    "redundant-cast",
    "unreachable-code",
    "unused-disable",
    "unused-function",
    "unused-local",
];

#[derive(Clone, Debug)]
pub struct Finding {
    pub path: String,
    pub span: Span,
    pub code: &'static str,
    pub message: String,
    /// Edits that cannot change what the code does.
    pub fix: Option<Vec<Edit>>,
}

impl Finding {
    pub fn is_warning(&self) -> bool {
        WARNINGS.contains(&self.code)
    }
}
