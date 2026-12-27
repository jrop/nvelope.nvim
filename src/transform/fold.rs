//! Folds each read of a field of a constant module, one whose source returns a literal
//! table, into the value of the field, so the removal of dead code sees it.
use super::{Module, Replacement, each_node};
use crate::Result;
use crate::literal::{self, Fields, Key, Value};
use crate::parser::{Constant, Kind, Lexer, Next, NodeId, Op, TokenKind, Tree, parse};

/// The value of a literal, or nothing when `node` is not one. A nil has no value to
/// keep in a table.
fn literal_value(tree: &Tree, node: NodeId) -> Option<Option<Value>> {
    if let Kind::Unary { op: Op::Subtract, right, .. } = tree.kind(node) {
        let Some(Constant::Number(value)) = tree.constant(*right) else { return None };
        return Some(Some(Value::Number(-value)));
    }
    if let Kind::Table { fields, .. } = tree.kind(node) {
        return literal_table(tree, &fields.items).map(|fields| Some(Value::Table(fields)));
    }
    Some(match tree.constant(node)? {
        Constant::Nil => None,
        Constant::Boolean(value) => Some(Value::Boolean(value)),
        Constant::Number(value) => Some(Value::Number(value)),
        Constant::String(value) => Some(Value::String(value)),
    })
}

fn literal_table(tree: &Tree, fields: &[NodeId]) -> Option<Fields> {
    let (mut out, mut count) = (Fields::new(), 0.0);
    for field in fields {
        let (key, value) = match tree.kind(*field) {
            Kind::PositionalField { value } => {
                count += 1.0;
                (Key::Number(count), value)
            }
            Kind::NamedField { key, value, .. } => (Key::String(tree.node_text(*key).to_vec()), value),
            Kind::IndexedField { key, value, .. } => {
                let key = match literal_value(tree, *key)?? {
                    Value::String(key) => Key::String(key),
                    Value::Number(key) => Key::Number(key),
                    Value::Boolean(key) => Key::Boolean(key),
                    Value::Table(_) => return None,
                };
                (key, value)
            }
            _ => return None,
        };
        match literal_value(tree, *value)? {
            Some(value) => out.insert(key, value),
            None => out.remove(&key),
        };
    }
    Some(out)
}

/// The table that `source` returns, when its whole body is `return <literal table>`.
pub fn constant_module(source: &[u8]) -> Option<Fields> {
    // Few modules start with `return`, and tokens are faster to read than a tree.
    if Lexer::new(source).peek().kind != TokenKind::Return {
        return None;
    }
    let tree = parse(source);
    let [statement] = tree.statements(tree.body()) else { return None };
    let Kind::Return { values, .. } = tree.kind(*statement) else { return None };
    let [value] = values.items[..] else { return None };
    match literal_value(&tree, value).filter(|_| tree.errors.is_empty())?? {
        Value::Table(fields) => Some(fields),
        _ => None,
    }
}

pub fn pass(module: &Module) -> Result<Vec<Replacement>> {
    let mut out = Vec::new();
    if module.build.constants.is_empty() {
        return Ok(out);
    }
    each_node(module.tree, |node| {
        let Kind::Index { left, op: Op::Dot, right, .. } = module.tree.kind(node) else {
            return Ok(Next::Go);
        };
        let Some(id) = module.requires().module_of(*left) else { return Ok(Next::Go) };
        let Some(fields) = module.build.constants.get(id) else { return Ok(Next::Go) };
        let field = module.tree.node_text(*right);
        let Some(value) = fields.get(&Key::String(field.to_vec())) else {
            let field = String::from_utf8_lossy(field);
            return module.fail(node, format_args!("{id} has no field {field}"));
        };
        if module.is_assignment_target(node) {
            return module.fail(node, format_args!("cannot assign to {id}, a module of constants"));
        }
        if !matches!(value, Value::Table(_)) {
            out.push(Replacement { span: module.tree.span(node), text: literal::write(value) });
        }
        Ok(Next::Go)
    })?;
    Ok(out)
}
