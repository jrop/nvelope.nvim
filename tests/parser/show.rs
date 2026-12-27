//! Writes a syntax tree as nested lists, such as `(return (+ 1 (* 2 3)))`.
use nvelope::parser::{Kind, List, NodeId, Op, Params, Part, TokenKind, Tree, Visit, Next, parse};

pub fn text(tree: &Tree, node: NodeId) -> String {
    String::from_utf8_lossy(tree.node_text(node)).into_owned()
}

fn list(tree: &Tree, list: &List) -> String {
    list.items.iter().map(|item| format!(" {}", node(tree, *item))).collect()
}

fn params(tree: &Tree, params: &Params) -> String {
    let vararg = if params.vararg.is_some() { " ..." } else { "" };
    format!("[{}{vararg}]", list(tree, &params.names)).replacen("[ ", "[", 1)
}

fn all(tree: &Tree, nodes: &[NodeId]) -> String {
    nodes.iter().map(|item| format!(" {}", node(tree, *item))).collect()
}

pub fn node(tree: &Tree, id: NodeId) -> String {
    let show = |id: &NodeId| node(tree, *id);
    match tree.kind(id) {
        Kind::Chunk { body, .. } => show(body),
        Kind::Block { body } => all(tree, body).trim_start().to_string(),
        Kind::Name { .. }
        | Kind::Number { .. }
        | Kind::String { .. }
        | Kind::Nil { .. }
        | Kind::Boolean { .. }
        | Kind::Vararg { .. } => text(tree, id),
        Kind::Unary { op, right, .. } => format!("({} {})", op.text(), show(right)),
        Kind::Binary { left, op, right, .. } => format!("({} {} {})", op.text(), show(left), show(right)),
        Kind::Index { left, op, right, .. } => format!("({} {} {})", op.text(), show(left), show(right)),
        Kind::Call { left, op, arguments, .. } => {
            let name = match op {
                None => "bare",
                Some(Op::Paren) => "call",
                Some(op) => op.text(),
            };
            format!("({name} {}{})", show(left), list(tree, arguments))
        }
        Kind::Paren { expression, .. } => format!("(paren {})", show(expression)),
        Kind::Function { body, .. } => format!("(function {})", show(body)),
        Kind::Table { fields, .. } => format!("(table{})", list(tree, fields)),
        Kind::Conditional { condition, consequent, alternate, .. } => {
            format!("(? {} {} {})", show(condition), show(consequent), show(alternate))
        }
        Kind::Arrow { params: header, do_token, body, .. } => {
            let word = if do_token.is_some() { "do " } else { "" };
            format!("(-> {} {word}{})", params(tree, header), show(body))
        }
        Kind::Local { keyword, names, values, .. } => {
            let keyword = String::from_utf8_lossy(tree.token_text(*keyword));
            format!("({keyword}{} ={})", list(tree, names), list(tree, values))
        }
        Kind::LocalFunction { keyword, name, body, .. } => {
            let keyword = String::from_utf8_lossy(tree.token_text(*keyword));
            format!("({keyword}-function {} {})", show(name), show(body))
        }
        Kind::Assign { targets, values, .. } => format!("(set{} ={})", list(tree, targets), list(tree, values)),
        Kind::CompoundAssign { target, op, value, .. } => {
            format!("({}= {} {})", op.text(), show(target), show(value))
        }
        Kind::CallStatement { expression } => format!("(do-call {})", show(expression)),
        Kind::Do { body, .. } => format!("(do {})", show(body)),
        Kind::While { condition, body, .. } => format!("(while {} {})", show(condition), show(body)),
        Kind::Repeat { body, condition, .. } => format!("(repeat {} until {})", show(body), show(condition)),
        Kind::IfClause { condition, body, .. } => format!("({} then {})", show(condition), show(body)),
        Kind::If { clauses, else_body, .. } => {
            let other = else_body.map_or(String::new(), |body| format!(" else {}", show(&body)));
            format!("(if{}{other})", all(tree, clauses))
        }
        Kind::NumericFor { name, from, to, step, body, .. } => {
            let step = step.map_or(String::new(), |step| format!(" {}", show(&step)));
            format!("(for {} = {} {}{step} {})", show(name), show(from), show(to), show(body))
        }
        Kind::GenericFor { names, values, body, .. } => {
            format!("(for{} in{} {})", list(tree, names), list(tree, values), show(body))
        }
        Kind::FunctionStatement { target, is_method, body, .. } => {
            let word = if *is_method { "method" } else { "function" };
            format!("({word} {} {})", show(target), show(body))
        }
        Kind::Return { values, .. } => format!("(return{})", list(tree, values)),
        Kind::Break { .. } => "(break)".into(),
        Kind::Continue { .. } => "(continue)".into(),
        Kind::Goto { label, .. } => format!("(goto {})", show(label)),
        Kind::Label { name, .. } => format!("(label {})", show(name)),
        Kind::Empty { .. } => "(;)".into(),
        Kind::FunctionBody { params: header, body, .. } => format!("{} {}", params(tree, header), show(body)),
        Kind::PositionalField { value } => show(value),
        Kind::NamedField { key, value, .. } => format!("{}={}", show(key), show(value)),
        Kind::IndexedField { key, value, .. } => format!("[{}]={}", show(key), show(value)),
    }
}

/// The tree of a source without errors.
pub fn clean(source: &str) -> Tree {
    let tree = parse(source.as_bytes());
    assert_eq!(messages(&tree), Vec::<String>::new(), "{source}");
    tree
}

pub fn messages(tree: &Tree) -> Vec<String> {
    let message = |message: &[u8]| String::from_utf8_lossy(message).into_owned();
    tree.errors.iter().map(|error| message(&error.message)).collect()
}

pub fn statements(source: &str) -> String {
    let tree = clean(source);
    node(&tree, tree.root)
}

/// The expression after a `return`.
pub fn expression(source: &str) -> String {
    let shown = statements(&format!("return {source}"));
    shown.strip_prefix("(return ").unwrap().strip_suffix(')').unwrap().to_string()
}

pub fn has_errors(source: &str) -> bool {
    !parse(source.as_bytes()).errors.is_empty()
}

/// The kinds of the tokens that the first node of `matches` holds itself.
pub fn token_kinds(tree: &Tree, matches: impl Fn(&Kind) -> bool) -> Vec<TokenKind> {
    let mut out = None;
    tree.visit(tree.root, |visit, node, _| {
        if visit == Visit::Enter && matches(tree.kind(node)) {
            let mut kinds = Vec::new();
            tree.kind(node).each_part(&mut |part| {
                if let Part::Token(token) = part {
                    kinds.push(tree[token].kind);
                }
            });
            out = Some(kinds);
            return Next::Stop;
        }
        Next::Go
    });
    out.expect("the source has such a node")
}
