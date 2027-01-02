//! The rules about how the code is written, which need no types.
use super::finding::{Code, Finding};
use super::globals::{Standard, defines, global_writes};
use super::names::Names;
use super::libraries::offered;
use super::program::{Declaration, File, constant, key_of};
use super::signals::Query;
use super::types::{ClassDecl, Type, key_text};
use super::Checker;
use crate::literal::Key;
use crate::parser::lint::Problem;
use crate::parser::{Kind, Next, Span, Tree, Visit, lint, scope};
use crate::types::docs::{DocAlias, DocClass, DocField};
use crate::types::syntax::{Field, FieldKey, TypeKind, TypeParam};
use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;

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

pub fn code(path: &str, tree: &Tree, names: &Names, standard: &Standard) -> Vec<Finding> {
    let scope = scope(tree, None);
    let own = global_writes(tree, names);
    let is_known = |name: &[u8]| {
        std::str::from_utf8(name).is_ok_and(|name| standard.declares(name) || defines(&own, name))
    };
    let rules = [
        (Code::NoGoto, lint::no_goto(tree)),
        (Code::ElseAfterReturn, lint::else_after_return(tree)),
        (Code::IfWrapsFunctionBody, lint::if_wraps_function_body(tree)),
        (Code::NestingDepth, lint::nesting_depth(tree, NESTING_LIMIT)),
        (Code::UnusedLocal, lint::unused_local(tree, &scope)),
        (Code::DuplicateIndex, duplicate_index(tree)),
        (Code::RedefinedLocal, lint::redefined_local(tree, &scope)),
        (Code::UndefinedGlobal, lint::undefined_global(tree, &scope, is_known)),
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
    for finding in out.iter_mut().filter(|finding| finding.code == Code::UndefinedGlobal) {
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
        // Where a limit such as `T: table` is, which only says what a type parameter can stand for.
        let mut limits = HashSet::new();
        let mut add_limits = |params: &[TypeParam]| {
            for bound in params.iter().filter_map(|param| param.bound.as_ref()) {
                bound.each(&mut |node| {
                    limits.insert(node.start);
                });
            }
        };
        (0..file.docs.blocks.len()).for_each(|block| add_limits(&file.docs.doc(block).type_params));
        for written in &types {
            written.each(&mut |node| if let TypeKind::Function(function) = &node.kind {
                add_limits(&function.type_params);
            });
        }
        let mut report = |start: usize, code, message: String| {
            let span = file.position(start);
            out.push(Finding { path: file.path.clone(), span, code, message, fix: None });
        };
        let docs = (0..file.docs.blocks.len()).map(|block| file.docs.doc(block));
        for param in docs.flat_map(|doc| &doc.repeated_params) {
            let message = format!("another `@param` already describes `{}`", param.name);
            report(param.start, Code::DuplicateDocParam, message);
        }
        let docs = (0..file.docs.blocks.len()).map(|block| file.docs.doc(block));
        for class in docs.flat_map(|doc| &doc.classes) {
            let Some(decl) = self.declarations(&class.name).class.borrow().clone() else { continue };
            if let Some((start, message)) = self.other_field_type(file, class, &decl) {
                report(start, Code::DuplicateType, message);
            }
            for declared in &class.fields {
                if let FieldKey::Literal(key) = &declared.field.key
                    && let Some(field) = self.class_field(&decl, &key_of(key))
                    && let t = self.optional_if(field.ty, field.optional)
                    && let Some(message) = self.override_mismatch(&decl, &key_of(key), &t)
                {
                    report(declared.start, Code::OverrideTypeMismatch, message);
                }
            }
        }
        let docs = (0..file.docs.blocks.len()).map(|block| file.docs.doc(block));
        for alias in docs.flat_map(|doc| &doc.aliases) {
            if let Some(message) = self.other_alias(file, alias) {
                report(alias.start, Code::DuplicateType, message);
            }
        }
        for written in types {
            written.each(&mut |node| match &node.kind {
                TypeKind::Invalid(message) => report(node.start, Code::InvalidType, message.clone()),
                TypeKind::Name { name, args } => {
                    if !params.contains(&**name) && !self.is_type(name) {
                        let message = format!("nothing declares the type '{name}'");
                        report(node.start, Code::UndefinedType, message);
                    }
                    if name == "any" {
                        let message = "nothing checks a value of type `any`: write its real type, or `unknown`";
                        report(node.start, Code::ExplicitAny, message.into());
                    }
                    let is_bare = args.is_none() && !limits.contains(&node.start);
                    let message = match &**name {
                        "table" => "nothing says what a `table` holds: write its fields, or a type such as `table<string, integer>`",
                        "function" => "nothing checks a call of a `function`: write a type such as `fun(name: string): integer`",
                        _ => return,
                    };
                    if is_bare {
                        report(node.start, Code::BareType, message.into());
                    }
                }
                TypeKind::Function(function) => {
                    for param in function.params.iter().filter(|param| param.value.is_none()) {
                        let is_named = param.name.starts_with(|c: char| c.is_ascii_alphabetic());
                        if is_named && param.name != "self" {
                            let message = format!("the parameter `{}` has no type, so it is `any`", param.name);
                            report(node.start, Code::ImplicitAny, message);
                        }
                    }
                }
                _ => {}
            });
        }
        out
    }

    /// What a definition file says that has no effect: code in a function, and a global whose type
    /// another source decides.
    pub(super) fn check_definitions(&self, file: &Rc<File>) -> Vec<Finding> {
        let tree = file.tree();
        let mut out = Vec::new();
        let mut report = |span, code, message| {
            out.push(Finding { path: file.path.clone(), span, code, message, fix: None });
        };
        tree.visit(tree.root, |visit, node, _| {
            let Kind::FunctionBody { body, .. } = tree.kind(node) else { return Next::Go };
            if visit == Visit::Enter && let Some(first) = tree.statements(*body).first() {
                let message = "nothing checks this code, because the file opens with `---@meta`";
                report(tree.span(*first), Code::DefinitionBody, message.into());
            }
            Next::Skip
        });
        for (name, writes) in self.global_writes(&file.path).iter() {
            let Some((source, _)) = self.typed_by(name).filter(|(source, _)| *source != file.path) else { continue };
            for write in writes {
                if let Some(here) = self.defined(file, name, *write)
                    && let Some(there) = self.global(name)
                    && let Some(message) = self.contradiction(name, &here, &there, &source)
                {
                    report(tree.span(write.statement), Code::DuplicateType, message);
                }
            }
        }
        out
    }

    /// The other sources that declare a type. Of two own files, only the later one names the
    /// other, so that a pair gives one finding.
    fn other_declarations(&self, file: &File, name: &str) -> Vec<(String, Rc<Declaration>)> {
        let own = self.own();
        let paths = self.listed(Query::Names, name);
        let others = paths.iter().filter(|path| **path != file.path && (**path < file.path || !own.has(path)));
        others.map(|path| (path.clone(), self.declaration(path, name))).collect()
    }

    /// The first field of `class` whose type in another source is not the one here, and where
    /// it is. Several sources can add fields to one class, but the check uses only one type of
    /// a field.
    fn other_field_type(&self, file: &File, class: &DocClass, decl: &ClassDecl) -> Option<(usize, String)> {
        let type_of = |field: &Field| self.optional_if(self.resolve(&field.value, &decl.vars), field.optional);
        self.other_declarations(file, &class.name).iter().find_map(|(path, other)| {
            let classes = other.blocks.iter().flat_map(|block| &other.docs.doc(*block).classes);
            let theirs: Vec<&DocField> =
                classes.filter(|other| other.name == class.name).flat_map(|other| &other.fields).collect();
            class.fields.iter().find_map(|field| {
                let FieldKey::Literal(key) = &field.field.key else { return None };
                let same = theirs.iter().find(|other| other.field.key == field.field.key)?;
                let name = format!("{}.{}", class.name, key_text(&key_of(key)));
                Some((field.start, self.contradiction(&name, &type_of(&field.field), &type_of(&same.field), path)?))
            })
        })
    }

    /// What to say about an alias that stands for another type in another source.
    fn other_alias(&self, file: &File, alias: &DocAlias) -> Option<String> {
        let (_, vars) = self.type_vars(&alias.params, None);
        let type_of = |alias: &DocAlias| self.union(alias.types.iter().map(|read| self.resolve(read, &vars)).collect());
        self.other_declarations(file, &alias.name).iter().find_map(|(path, other)| {
            let mut aliases = other.blocks.iter().flat_map(|block| &other.docs.doc(*block).aliases);
            let same = aliases.find(|other| other.name == alias.name)?;
            self.contradiction(&alias.name, &type_of(alias), &type_of(same), path)
        })
    }

    /// What to say when `name` has the type `here` in one source, and one that does not mean the
    /// same in the source `path`.
    fn contradiction(&self, name: &str, here: &Type, there: &Type, path: &str) -> Option<String> {
        let is_same = self.is_sub(here, there) && self.is_sub(there, here);
        (!is_same).then(|| {
            let (here, there, path) = (self.show(here), self.show(there), self.below_root(path));
            format!("`{name}` is `{here}` here, and `{there}` in {path}")
        })
    }
}

impl File {
    /// The place of one byte of the source.
    pub fn position(&self, start: usize) -> Span {
        self.docs.span(start)
    }
}
