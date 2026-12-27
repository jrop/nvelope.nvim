//! The top-level statements of a source that only define a value, such as `local x = {}` or
//! `function M.f() end`. Such a statement can go when nothing uses what it defines. Any other
//! statement does something when it runs.
use super::Checker;
use super::program::File;
use super::relate::Lookup;
use super::types::{Kind as TypeKind, Type};
use crate::literal::Key;
use crate::parser::{BindingId, Kind, NodeId, Op, Tree};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub struct Definition {
    pub file: Rc<File>,
    pub statement: NodeId,
    /// The variables that it declares or assigns.
    pub bindings: Vec<BindingId>,
    /// What it sets when it sets a field instead.
    pub field: Option<FieldDefinition>,
}

/// The field that a statement such as `function M.f() end` sets.
pub struct FieldDefinition {
    /// The `M.f`.
    pub target: NodeId,
    /// The variable that holds the table.
    pub table: BindingId,
    pub name: Vec<u8>,
    /// The function that it puts there.
    pub body: Option<NodeId>,
}

/// The base and the name when `target` is `M.name`, `M:name`, or `M['name']`.
pub fn field_of(tree: &Tree, target: NodeId) -> Option<(NodeId, Vec<u8>)> {
    let Kind::Index { left, op, right, .. } = tree.kind(target) else { return None };
    match op {
        Op::Dot | Op::Colon | Op::Nav => Some((*left, tree.node_text(*right).to_vec())),
        Op::Bracket | Op::NavBracket => Some((*left, tree.string_value(*right)?)),
        _ => None,
    }
}

/// Tells whether evaluating an expression only makes a value. It gives up on anything that
/// could raise an error or run unknown code.
struct Quiet<'a> {
    checker: &'a Checker,
    file: &'a File,
    /// The body of each variable that always holds one function.
    functions: HashMap<BindingId, NodeId>,
    /// Whether calling the function only makes a value.
    known: RefCell<HashMap<BindingId, bool>>,
}

impl Quiet<'_> {
    fn is_quiet(&self, node: NodeId) -> bool {
        let tree = self.file.tree();
        match tree.kind(node) {
            Kind::Paren { expression, .. } => self.is_quiet(*expression),
            Kind::Name { .. } => {
                self.file.source.names.binding_of(node).is_some() || self.global_type(node).is_some()
            }
            Kind::Table { fields, .. } => fields.items.iter().all(|field| match tree.kind(*field) {
                Kind::PositionalField { value } | Kind::NamedField { value, .. } => self.is_quiet(*value),
                // A computed key may be nil, which raises an error.
                Kind::IndexedField { key, value, .. } => {
                    matches!(tree.kind(*key), Kind::String { .. } | Kind::Number { .. }) && self.is_quiet(*value)
                }
                _ => false,
            }),
            Kind::Nil { .. }
            | Kind::Boolean { .. }
            | Kind::Number { .. }
            | Kind::String { .. }
            | Kind::Vararg { .. }
            | Kind::Function { .. }
            | Kind::Arrow { .. } => true,
            Kind::Call { left, op, arguments, .. } => {
                op.is_none_or(|op| op == Op::Paren)
                    && arguments.items.iter().all(|argument| self.is_quiet(*argument))
                    && self.is_quiet_function(*left)
            }
            Kind::Binary { left, op: Op::And | Op::Or, right, .. } => self.is_quiet(*left) && self.is_quiet(*right),
            Kind::Unary { op: Op::Not, right, .. } => self.is_quiet(*right),
            _ => self.global_type(node).is_some(),
        }
    }

    /// The type of a global that exists, or of a field in one, and whether the field may be
    /// missing. An example is `vim.log.levels.WARN`. A read of any other may read a field of
    /// nil, which fails.
    fn global_type(&self, node: NodeId) -> Option<(Type, bool)> {
        let tree = self.file.tree();
        match tree.kind(node) {
            Kind::Name { .. } if self.file.source.names.binding_of(node).is_none() => {
                Some((self.checker.global(&self.file.text(node))?, false))
            }
            Kind::Index { left, op: Op::Dot, right, .. } => {
                let (base, may_be_nil) = self.global_type(*left)?;
                let base = self.checker.force(&base);
                use TypeKind::*;
                let has_fields = matches!(
                    base.kind,
                    Any | Array(_) | Class(..) | Map(..) | Namespace(_) | Shape(_) | Table | Tuple(_)
                );
                if may_be_nil || !has_fields {
                    return None;
                }
                self.checker.member(&base, &Lookup::Name(Key::String(tree.node_text(*right).to_vec())))
            }
            _ => None,
        }
    }

    fn is_quiet_function(&self, callee: NodeId) -> bool {
        let Some(binding) = self.file.source.names.binding_of(callee) else { return false };
        let Some(body) = self.functions.get(&binding) else { return false };
        if let Some(known) = self.known.borrow().get(&binding) {
            return *known;
        }
        // A function that calls itself may never return.
        self.known.borrow_mut().insert(binding, false);
        let is_quiet = self.is_quiet_body(*body);
        self.known.borrow_mut().insert(binding, is_quiet);
        is_quiet
    }

    fn is_quiet_body(&self, body: NodeId) -> bool {
        let tree = self.file.tree();
        let Kind::FunctionBody { body, .. } = tree.kind(body) else { return false };
        tree.statements(*body).iter().all(|statement| match tree.kind(*statement) {
            Kind::Local { values, .. } | Kind::Return { values, .. } => {
                values.items.iter().all(|value| self.is_quiet(*value))
            }
            Kind::LocalFunction { .. } => true,
            _ => false,
        })
    }

    fn definition(&self, file: &Rc<File>, statement: NodeId) -> Option<Definition> {
        let tree = file.tree();
        let (targets, values, body): (&[NodeId], &[NodeId], Option<NodeId>) = match tree.kind(statement) {
            Kind::Local { names, values, .. } => (&names.items, &values.items, None),
            Kind::Assign { targets, values, .. } => (&targets.items, &values.items, None),
            Kind::FunctionStatement { target, body, .. } => (std::slice::from_ref(target), &[], Some(*body)),
            Kind::LocalFunction { name, body, .. } => (std::slice::from_ref(name), &[], Some(*body)),
            _ => return None,
        };
        if !values.iter().all(|value| self.is_quiet(*value)) {
            return None;
        }
        let names = &file.source.names;
        let mut out = Definition { file: file.clone(), statement, bindings: Vec::new(), field: None };
        for target in targets {
            if let Some(binding) = names.binding_of(*target) {
                out.bindings.push(binding);
                continue;
            }
            let (base, name) = field_of(tree, *target)?;
            let table = names.binding_of(base).filter(|_| targets.len() == 1)?;
            let written = values.first().and_then(|value| match tree.kind(*value) {
                Kind::Function { body, .. } => Some(*body),
                _ => None,
            });
            out.field = Some(FieldDefinition { target: *target, table, name, body: body.or(written) });
        }
        Some(out)
    }
}

impl Checker {
    /// The definitions of a source, and the variables that always hold a table made here.
    pub(super) fn find_definitions(&self, file: &Rc<File>) -> (Vec<Definition>, HashSet<BindingId>) {
        let tree = file.tree();
        let (mut tables, mut functions) = (HashSet::new(), HashMap::new());
        let constant = |name: NodeId| {
            let binding = file.source.names.binding_of(name)?;
            file.source.names.variable(binding).writes.is_empty().then_some(binding)
        };
        for statement in tree.statements(tree.body()) {
            match tree.kind(*statement) {
                Kind::LocalFunction { name, body, .. } => {
                    functions.extend(constant(*name).map(|binding| (binding, *body)));
                }
                Kind::Local { names, values, .. } => {
                    for (name, value) in names.items.iter().zip(&values.items) {
                        match tree.kind(*value) {
                            Kind::Table { .. } => tables.extend(constant(*name)),
                            Kind::Function { body, .. } => {
                                functions.extend(constant(*name).map(|binding| (binding, *body)));
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        let quiet = Quiet { checker: self, file, functions, known: RefCell::default() };
        let statements = tree.statements(tree.body()).iter();
        (statements.filter_map(|statement| quiet.definition(file, *statement)).collect(), tables)
    }
}
