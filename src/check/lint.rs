//! The rules about how the code is written, which need no types.
use super::finding::Finding;
use super::globals::Standard;
use super::libraries::offered;
use super::program::{File, constant, key_of};
use super::types::key_text;
use super::Checker;
use crate::literal::Key;
use crate::parser::lint::Problem;
use crate::parser::{Kind, Span, Tree, lint, scope};
use crate::types::syntax::{FieldKey, TypeKind};
use std::collections::BTreeSet;

const NESTING_LIMIT: usize = 4;

/// The keys that a table constructor writes a second time, which replaces the first value.
fn duplicate_index(tree: &Tree) -> Vec<Problem> {
    let mut out = Vec::new();
    let tables = tree.nodes.iter().filter_map(|node| match &node.kind {
        Kind::Table { fields, .. } => Some(&fields.items),
        _ => None,
    });
    for fields in tables {
        let (mut known, mut position) = (BTreeSet::new(), 0);
        for field in fields {
            let key = match tree.kind(*field) {
                Kind::NamedField { key, .. } => Some(Key::String(tree.node_text(*key).to_vec())),
                Kind::IndexedField { key, .. } => constant(tree, *key),
                _ => {
                    position += 1;
                    Some(Key::Number(f64::from(position)))
                }
            };
            let Some(key) = key else { continue };
            let message = format!("the table already has the key `{}`", key_text(&key));
            if !known.insert(key) {
                out.push(Problem { span: tree.span(*field), message: message.into(), fix: None });
            }
        }
    }
    out
}

pub fn code(path: &str, tree: &Tree, standard: &Standard) -> Vec<Finding> {
    let scope = scope(tree, None);
    let is_known = |name: &[u8]| std::str::from_utf8(name).is_ok_and(|name| standard.declares(name));
    let rules = [
        ("no-goto", lint::no_goto(tree)),
        ("else-after-return", lint::else_after_return(tree)),
        ("if-wraps-function-body", lint::if_wraps_function_body(tree)),
        ("nesting-depth", lint::nesting_depth(tree, NESTING_LIMIT)),
        ("unused-local", lint::unused_local(tree, &scope)),
        ("duplicate-index", duplicate_index(tree)),
        ("redefined-local", lint::redefined_local(tree, &scope)),
        ("undefined-global", lint::undefined_global(tree, &scope, is_known)),
    ];
    let mut out = Vec::new();
    for (code, problems) in rules {
        out.extend(problems.into_iter().map(|problem| Finding {
            path: path.to_string(),
            span: problem.span,
            code,
            message: String::from_utf8_lossy(&problem.message).into_owned(),
            fix: problem.fix,
        }));
    }
    for finding in out.iter_mut().filter(|finding| finding.code == "undefined-global") {
        let name = String::from_utf8_lossy(&tree.source[finding.span.range()]);
        if let Some(library) = offered(&name) {
            finding.message += &format!(": the library \"{library}\" has it, see `libs` in nvelope.json");
        }
    }
    out
}

impl Checker {
    /// The types of a file that cannot be read, that nothing declares, or that are `any`, also
    /// where a parameter has no type. A type parameter counts as declared in its whole source,
    /// not only in its scope.
    pub(super) fn check_annotations(&self, file: &File) -> Vec<Finding> {
        let mut out = Vec::new();
        let (types, params) = file.docs.written();
        let mut report = |start: usize, code, message: String| {
            let span = file.position(start);
            out.push(Finding { path: file.path.clone(), span, code, message, fix: None });
        };
        let docs = (0..file.docs.blocks.len()).map(|block| file.docs.doc(block));
        for param in docs.flat_map(|doc| &doc.repeated_params) {
            let message = format!("another `@param` already describes `{}`", param.name);
            report(param.start, "duplicate-doc-param", message);
        }
        let docs = (0..file.docs.blocks.len()).map(|block| file.docs.doc(block));
        for class in docs.flat_map(|doc| &doc.classes) {
            let Some(decl) = self.declarations(&class.name).class.borrow().clone() else { continue };
            for declared in &class.fields {
                if let FieldKey::Literal(key) = &declared.field.key
                    && let Some(field) = self.class_field(&decl, &key_of(key))
                    && let t = self.optional_if(field.ty, field.optional)
                    && let Some(message) = self.override_mismatch(&decl, &key_of(key), &t)
                {
                    report(declared.start, "override-type-mismatch", message);
                }
            }
        }
        for written in types {
            written.each(&mut |node| match &node.kind {
                TypeKind::Invalid(message) => report(node.start, "invalid-type", message.clone()),
                TypeKind::Name { name, .. } => {
                    if !params.contains(&**name) && !self.is_type(name) {
                        let message = format!("nothing declares the type '{name}'");
                        report(node.start, "undefined-type", message);
                    }
                    if name == "any" {
                        let message = "nothing checks a value of type `any`: write its real type, or `unknown`";
                        report(node.start, "explicit-any", message.into());
                    }
                }
                TypeKind::Function(function) => {
                    for param in function.params.iter().filter(|param| param.value.is_none()) {
                        let is_named = param.name.starts_with(|c: char| c.is_ascii_alphabetic());
                        if is_named && param.name != "self" {
                            let message = format!("the parameter `{}` has no type, so it is `any`", param.name);
                            report(node.start, "implicit-any", message);
                        }
                    }
                }
                _ => {}
            });
        }
        out
    }
}

impl File {
    /// The place of one byte of the source.
    pub fn position(&self, start: usize) -> Span {
        let (line, column) = self.docs.lines.position(start);
        Span { start: start as u32, end: start as u32 + 1, line, column, end_line: line, end_column: column + 1 }
    }
}
