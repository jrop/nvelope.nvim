//! Lowers LuaJIT's syntax to Lua 5.1, the language that every Neovim build loads (see
//! `:h lua-compat`). The output may call the `bit` module, which every build has.
use super::ast::{Diagnostic, Kind, Next, NodeId, Op, TokenId, Tree, Visit};
use super::edit::{Edit, apply_edits};
use super::grammar::parse;
use super::lexer::code_point;
use super::read::number;
use super::scope::{Scope, scope};
use super::token::{Span, TokenKind};
use crate::number::format_g;
use std::cell::OnceCell;

type Lowered = Result<Option<Vec<Edit>>, Diagnostic>;

/// The tree of the lowered source. Each pass lowers the outermost extensions and
/// parses the result again, until a pass finds nothing left to lower. Fails on what
/// Lua 5.1 cannot express: `goto`, labels, and 64-bit integer and imaginary literals.
pub fn lower(mut tree: Tree) -> Result<Tree, Diagnostic> {
    loop {
        if let Some(error) = tree.errors.first() {
            return Err(error.clone());
        }
        let mut edits = syntax_edits(&tree)?;
        if edits.is_empty() {
            edits = token_edits(&tree)?;
        }
        if edits.is_empty() {
            return Ok(tree);
        }
        tree = parse(&apply_edits(&tree.source, &edits));
    }
}

fn fail<T>(span: Span, message: impl Into<Vec<u8>>) -> Result<T, Diagnostic> {
    Err(Diagnostic { span, message: message.into() })
}

fn replace(span: Span, text: Vec<u8>) -> Edit {
    Edit { start: span.start, end: span.end, text }
}

fn is_blank(text: &[u8], blanks: &[u8]) -> bool {
    text.iter().all(|byte| blanks.contains(byte))
}

fn trim_blanks(text: &[u8]) -> &[u8] {
    let start = text.iter().position(|byte| !b" \t".contains(byte));
    &text[start.unwrap_or(text.len())..]
}

fn bit_function(op: Op) -> Option<&'static [u8]> {
    Some(match op {
        Op::BitAnd => b"bit.band",
        Op::BitOr => b"bit.bor",
        Op::BitXor => b"bit.bxor",
        Op::ShiftLeft => b"bit.lshift",
        Op::ShiftRight => b"bit.rshift",
        Op::ShiftArithRight => b"bit.arshift",
        _ => return None,
    })
}

/// One step of a chain of indexes and calls.
#[derive(Clone, Copy)]
struct Suffix<'a> {
    node: NodeId,
    left: NodeId,
    op: Option<Op>,
    op_tokens: &'a [TokenId],
    close: Option<TokenId>,
    /// The arguments of a call.
    arguments: Option<&'a [NodeId]>,
}

struct Lowering<'a> {
    tree: &'a Tree,
    scope: OnceCell<Scope<'a>>,
}

fn syntax_edits(tree: &Tree) -> Result<Vec<Edit>, Diagnostic> {
    let lowering = Lowering { tree, scope: OnceCell::new() };
    let mut out = Ok(Vec::new());
    tree.visit(tree.root, |visit, node, parent| {
        let Ok(edits) = &mut out else { return Next::Stop };
        if visit == Visit::Leave {
            return Next::Go;
        }
        match lowering.node(node, parent) {
            Ok(None) => Next::Go,
            Ok(Some(found)) => {
                edits.extend(found);
                Next::Skip
            }
            Err(error) => {
                out = Err(error);
                Next::Stop
            }
        }
    });
    out
}

impl<'a> Lowering<'a> {
    fn text(&self, node: NodeId) -> &'a [u8] {
        self.tree.node_text(node)
    }

    fn between(&self, start: u32, end: u32) -> &'a [u8] {
        &self.tree.source[start as usize..end as usize]
    }

    fn replace(&self, node: NodeId, parts: &[&[u8]]) -> Lowered {
        Ok(Some(vec![replace(self.tree.span(node), parts.concat())]))
    }

    fn fresh_name(&self, base: &str) -> Vec<u8> {
        let source = &self.tree.source;
        let is_free = |name: &str| !source.windows(name.len()).any(|part| part == name.as_bytes());
        let numbered = (1..).map(|count| format!("{base}{count}"));
        let mut names = std::iter::once(base.to_string()).chain(numbered);
        names.find(|name| is_free(name)).expect("a source is finite").into_bytes()
    }

    fn node(&self, node: NodeId, parent: Option<NodeId>) -> Lowered {
        let tree = self.tree;
        let span = tree.span(node);
        match tree.kind(node) {
            Kind::Binary { left, op: Op::Coalesce, right, .. } => self.coalesce(node, *left, *right),
            Kind::Binary { left, op, op_token, right } => self.binary(node, *left, *op, *op_token, *right),
            Kind::Unary { op: Op::BitXor, op_token, right } => {
                let operand = self.between(tree[*op_token].span.end, tree.span(*right).end);
                self.replace(node, &[b"bit.bnot(", trim_blanks(operand), b")"])
            }
            Kind::Unary { op_token, .. } => Ok(self.standard_spelling(*op_token)),
            Kind::Index { .. } | Kind::Call { .. } => match self.guards(node).last() {
                Some(first) => self.navigation(node, first, parent),
                None => Ok(None),
            },
            Kind::Local { keyword, .. } | Kind::LocalFunction { keyword, .. } => {
                let is_const = tree.token_text(*keyword) == b"const";
                Ok(is_const.then(|| vec![replace(tree[*keyword].span, b"local".into())]))
            }
            Kind::Assign { targets, .. } if targets.items.len() == 1 => {
                self.guarded_assignment(node, targets.items[0])
            }
            Kind::CompoundAssign { target, op, op_token, value } => {
                match self.guarded_assignment(node, *target)? {
                    None => self.compound(node, *target, *op, *op_token, *value),
                    guarded => Ok(guarded),
                }
            }
            Kind::Arrow { .. } => self.arrow(node),
            Kind::Conditional { condition, consequent, alternate, .. } => {
                let [condition, yes, no] = [condition, consequent, alternate].map(|part| self.text(*part));
                self.replace(node, &[b"((", condition, b") and {", yes, b"} or {", no, b"})[1]"])
            }
            Kind::While { do_token, body, end_token, .. }
            | Kind::NumericFor { do_token, body, end_token, .. }
            | Kind::GenericFor { do_token, body, end_token, .. } => {
                let (continues, breaks) = self.own_exits(*body);
                Ok(self.continues(*do_token, *end_token, &continues, &breaks))
            }
            Kind::Repeat { keyword, body, until, condition } => {
                let (continues, breaks) = self.own_exits(*body);
                let read = self.body_local_read_by(*condition, *body);
                if let Some((read, first)) = read.zip(continues.first()) {
                    let message: &[u8] =
                        b"continue in a repeat loop whose until condition reads the body's local '";
                    return fail(tree.span(*first), [message, read, b"'"].concat());
                }
                Ok(self.continues(*keyword, *until, &continues, &breaks))
            }
            Kind::Continue { .. } => fail(span, "continue outside a loop"),
            Kind::Goto { .. } => fail(span, "Lua 5.1 has no goto"),
            Kind::Label { .. } => fail(span, "Lua 5.1 has no labels"),
            Kind::Block { body } => Ok(self.semicolons(body)),
            _ => Ok(None),
        }
    }

    /// A local can be read twice, because a read of one runs no code.
    fn is_local(&self, node: NodeId) -> bool {
        matches!(self.tree.kind(node), Kind::Name { .. })
            && self.scope.get_or_init(|| scope(self.tree, None)).binding_of.contains_key(&node)
    }

    /// Whether the node uses the `...` of the function around it.
    fn uses_vararg(&self, node: NodeId) -> bool {
        let mut found = false;
        self.tree.visit(node, |_, node, _| match self.tree.kind(node) {
            Kind::Vararg { .. } => {
                found = true;
                Next::Stop
            }
            Kind::FunctionBody { .. } | Kind::Arrow { .. } => Next::Skip,
            _ => Next::Go,
        });
        found
    }

    fn varargs(&self, node: NodeId) -> &'static [u8] {
        if self.uses_vararg(node) { b", ..." } else { b"" }
    }

    /// Whether the value is never false or nil, whatever the program does.
    fn is_always_true(&self, node: NodeId) -> bool {
        match self.tree.kind(node) {
            Kind::Number { .. }
            | Kind::String { .. }
            | Kind::Table { .. }
            | Kind::Function { .. } => true,
            Kind::Boolean { .. } => self.text(node) == b"true",
            Kind::Paren { expression, .. } => self.is_always_true(*expression),
            _ => false,
        }
    }

    fn coalesce(&self, node: NodeId, left: NodeId, right: NodeId) -> Lowered {
        if self.is_local(left) {
            let (left, default) = (self.text(left), self.text(right));
            if self.is_always_true(right) {
                return self.replace(node, &[b"(", left, b" == nil and ", default, b" or ", left, b")"]);
            }
            if default == b"false" {
                return self.replace(node, &[b"(", left, b" ~= nil and ", left, b")"]);
            }
        }
        let value = &self.fresh_name("__nvl_value")[..];
        let varargs = self.varargs(node);
        let (left, steps) = self.steps(left, value).unwrap_or((left, Vec::new()));
        let steps: Vec<u8> = steps
            .iter()
            .flat_map(|step| [b"if ", value, b" ~= nil then ", value, b" = ", step, b" end "].concat())
            .collect();
        self.replace(node, &[
            b"(function(", value, varargs, b") ", &steps, b"if ", value, b" == nil then return (", self.text(right),
            b") end return ", value, b" end)(", self.text(left), varargs, b")",
        ])
    }

    /// Replaces an alternate operator, such as `&&`, with the one of Lua 5.1.
    fn standard_spelling(&self, operator: TokenId) -> Option<Vec<Edit>> {
        let word: &[u8] = match self.tree[operator].kind {
            TokenKind::AndAnd => b"and",
            TokenKind::OrOr => b"or",
            TokenKind::BangEqual => b"~=",
            TokenKind::Bang => b"not",
            _ => return None,
        };
        let span = self.tree[operator].span;
        let source = &self.tree.source;
        let joins = |at: Option<usize>| {
            let byte = at.and_then(|at| source.get(at));
            word[0].is_ascii_alphabetic() && byte.is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        };
        let before: &[u8] = if joins((span.start as usize).checked_sub(1)) { b" " } else { b"" };
        let after: &[u8] = if joins(Some(span.end as usize)) { b" " } else { b"" };
        Some(vec![replace(span, [before, word, after].concat())])
    }

    fn binary(&self, node: NodeId, left: NodeId, op: Op, op_token: TokenId, right: NodeId) -> Lowered {
        let Some(function) = bit_function(op) else { return Ok(self.standard_spelling(op_token)) };
        let operator = self.tree[op_token].span;
        let gap = self.between(self.tree.span(left).end, operator.start);
        let gap = if is_blank(gap, b" \t") { b"" } else { gap };
        let operand = self.between(operator.end, self.tree.span(right).end);
        self.replace(node, &[function, b"(", self.text(left), gap, b",", operand, b")"])
    }

    fn suffix(&self, node: NodeId) -> Option<Suffix<'a>> {
        match self.tree.kind(node) {
            Kind::Index { left, op, op_tokens, close, .. } => {
                Some(Suffix { node, left: *left, op: Some(*op), op_tokens, close: *close, arguments: None })
            }
            Kind::Call { left, op, op_tokens, arguments, close } => {
                let arguments = Some(&arguments.items[..]);
                Some(Suffix { node, left: *left, op: *op, op_tokens, close: *close, arguments })
            }
            _ => None,
        }
    }

    /// The `?.` steps of a chain. The last step comes first.
    fn guards(&self, node: NodeId) -> impl Iterator<Item = Suffix<'a>> {
        let chain = std::iter::successors(self.suffix(node), |suffix| self.suffix(suffix.left));
        chain.filter(|suffix| suffix.op.is_some_and(Op::is_guarded))
    }

    /// Whether the statement `parent` takes more than one value from the call `node`.
    /// LuaJIT gives those of a call after a `?.` only to an assignment or a `for`, so a
    /// `return` or an argument gets one.
    fn takes_several(&self, node: NodeId, parent: NodeId) -> bool {
        let (wanted, values) = match self.tree.kind(parent) {
            Kind::Local { names, values, .. } => (names.items.len(), values),
            Kind::Assign { targets, values, .. } => (targets.items.len(), values),
            Kind::GenericFor { values, .. } => (3, values),
            _ => return false,
        };
        let is_call = matches!(self.tree.kind(node), Kind::Call { .. });
        is_call && values.items.last() == Some(&node) && wanted > values.items.len()
    }

    /// The name of the method that a `?.` calls, as in `a:m?.()`, and its object.
    fn guarded_method(&self, guard: Suffix) -> Option<(NodeId, NodeId)> {
        guard.arguments?;
        match self.tree.kind(guard.left) {
            Kind::Index { left, op: Op::Colon, right, .. } => Some((*left, *right)),
            _ => None,
        }
    }

    /// What follows the base of `guard` up to the end of `node`, without the `?`.
    fn unguarded_chain(&self, guard: Suffix, node: NodeId) -> Vec<u8> {
        let nav = self.tree[guard.op_tokens[0]].span;
        let is_field = guard.op == Some(Op::Nav) && guard.arguments.is_none();
        let dot: &[u8] = if is_field { b"." } else { b"" };
        let before = self.between(self.tree.span(guard.left).end, nav.start);
        [before, dot, self.between(nav.end, self.tree.span(node).end)].concat()
    }

    /// The base of a chain with `?.`, and what each `?.` reads from `value`, which holds what
    /// comes before it. So one function can take every step. A method that a `?.` calls needs
    /// its object too, so a chain with one has no steps.
    fn steps(&self, node: NodeId, value: &[u8]) -> Option<(NodeId, Vec<Vec<u8>>)> {
        let mut guards: Vec<Suffix> = self.guards(node).collect();
        guards.reverse();
        if guards.iter().any(|guard| self.guarded_method(*guard).is_some()) {
            return None;
        }
        let ends = guards.iter().skip(1).map(|next| next.left).chain([node]);
        let read = |(guard, end): (&Suffix, NodeId)| [value, &self.unguarded_chain(*guard, end)].concat();
        Some((guards.first()?.left, guards.iter().zip(ends).map(read).collect()))
    }

    fn arguments_of(&self, guard: Suffix) -> &'a [u8] {
        let Some(close) = guard.close else {
            return guard.arguments.and_then(|arguments| arguments.first()).map_or(b"", |only| self.text(*only));
        };
        let open = guard.op_tokens[guard.op_tokens.len() - 1];
        let text = self.between(self.tree[open].span.end, self.tree[close].span.start);
        if is_blank(text, b" \t\n\r\x0B\x0C") { b"" } else { text }
    }

    fn navigation(&self, node: NodeId, first: Suffix, parent: Option<NodeId>) -> Lowered {
        let is_statement =
            parent.is_some_and(|parent| matches!(self.tree.kind(parent), Kind::CallStatement { .. }));
        let takes_several = parent.is_some_and(|parent| self.takes_several(node, parent));
        let has_one_guard = self.guards(node).nth(1).is_none();
        if !is_statement && !takes_several && has_one_guard && self.is_local(first.left) {
            let base = self.text(first.left);
            let chain = self.unguarded_chain(first, node);
            return self.replace(node, &[b"((", base, b" ~= nil or nil) and ", base, &chain, b")"]);
        }
        // After the last `?.`, the function returns a plain call, which keeps all its values.
        let guard = self.guards(node).next().unwrap_or(first);
        let value = &self.fresh_name("__nvl_value")[..];
        let varargs = self.varargs(node);
        let (rest, argument) = if let Some((object, method)) = self.guarded_method(guard) {
            let found = &self.fresh_name("__nvl_method")[..];
            let arguments = self.arguments_of(guard);
            let comma: &[u8] = if arguments.is_empty() { b"" } else { b", " };
            let after = self.between(self.tree.span(guard.node).end, self.tree.span(node).end);
            let rest = [
                b"local ", found, b" = ", value, b".", self.text(method), b" if ", found,
                b" == nil then return nil end return ", found, b"(", value, comma, arguments, b")", after,
            ];
            (rest.concat(), object)
        } else if let Some((base, steps)) = self.steps(node, value) {
            let stop = [b"if ", value, b" == nil then return nil end "].concat();
            let (last, before) = steps.split_last().expect("the chain has a guard");
            let before = before.iter().flat_map(|step| [&stop, value, b" = ", step, b" "].concat());
            (before.chain([&stop[..], b"return ", last].concat()).collect(), base)
        } else {
            let chain = &self.unguarded_chain(guard, node)[..];
            let rest = [b"if ", value, b" == nil then return nil end return ", value, chain];
            (rest.concat(), guard.left)
        };
        // A statement that starts with a parenthesis could go on with the line before.
        let (open, close): (&[u8], &[u8]) = match self.tree.kind(node) {
            _ if is_statement => (b"do ", b" end"),
            Kind::Call { .. } if !takes_several => (b"(", b")"),
            _ => (b"", b""),
        };
        let argument = self.text(argument);
        self.replace(node, &[
            open, b"(function(", value, varargs, b") ", &rest, b" end)(", argument, varargs, b")", close,
        ])
    }

    /// An assignment through `?.` does nothing when the base is nil, and does not
    /// evaluate the value then.
    fn guarded_assignment(&self, statement: NodeId, target: NodeId) -> Lowered {
        let Some(guard) = self.guards(target).last() else { return Ok(None) };
        if self.guarded_method(guard).is_some() {
            let span = self.tree.span(guard.node);
            return fail(span, "a ?. method call cannot be part of an assignment target");
        }
        let value = &self.fresh_name("__nvl_value")[..];
        let chain = self.unguarded_chain(guard, target);
        let rest = self.between(self.tree.span(target).end, self.tree.span(statement).end);
        self.replace(statement, &[
            b"do local ", value, b" = ", self.text(guard.left), b"; if ", value, b" ~= nil then ", value,
            &chain, rest, b" end end",
        ])
    }

    fn compound(&self, node: NodeId, target: NodeId, op: Op, op_token: TokenId, value: NodeId) -> Lowered {
        let tree = self.tree;
        let operator = tree[op_token].span;
        let value = self.between(operator.end, tree.span(value).end);
        let combine = |read: &[u8]| match bit_function(op) {
            Some(function) => [function, b"(", read, b",", value, b")"].concat(),
            None => [read, b" ", op.text().as_bytes(), b" (", trim_blanks(value), b")"].concat(),
        };
        let Kind::Index { left, op: index, right, .. } = tree.kind(target) else {
            let before = self.between(tree.span(target).start, operator.start);
            return self.replace(node, &[before, b"= ", &combine(self.text(target))]);
        };
        let object = &self.fresh_name("__nvl_object")[..];
        let (left, right) = (self.text(*left), self.text(*right));
        if *index == Op::Dot {
            let field = [object, b".", right].concat();
            return self.replace(node, &[
                b"do local ", object, b" = ", left, b"; ", &field, b" = ", &combine(&field), b" end",
            ]);
        }
        let key = &self.fresh_name("__nvl_key")[..];
        let slot = [object, b"[", key, b"]"].concat();
        self.replace(node, &[
            b"do local ", object, b", ", key, b" = ", left, b", ", right, b"; ", &slot, b" = ",
            &combine(&slot), b" end",
        ])
    }

    fn arrow(&self, node: NodeId) -> Lowered {
        let Kind::Arrow { params, do_token, body, end_token, .. } = self.tree.kind(node) else {
            return Ok(None);
        };
        let mut names: Vec<&[u8]> = params.names.items.iter().map(|name| self.text(*name)).collect();
        if params.vararg.is_some() {
            names.push(b"...");
        }
        let names = names.join(&b", "[..]);
        let Some((do_token, end_token)) = do_token.zip(*end_token) else {
            return self.replace(node, &[b"function(", &names, b") return ", self.text(*body), b" end"]);
        };
        let body = self.between(self.tree[do_token].span.end, self.tree[end_token].span.start);
        self.replace(node, &[b"function(", &names, b")", body, b"end"])
    }

    /// The `continue` and `break` statements that end this loop, not an inner one.
    fn own_exits(&self, body: NodeId) -> (Vec<NodeId>, Vec<NodeId>) {
        let (mut continues, mut breaks) = (Vec::new(), Vec::new());
        self.tree.visit(body, |visit, node, _| {
            if visit == Visit::Leave {
                return Next::Go;
            }
            match self.tree.kind(node) {
                Kind::While { .. }
                | Kind::Repeat { .. }
                | Kind::NumericFor { .. }
                | Kind::GenericFor { .. }
                | Kind::FunctionBody { .. }
                | Kind::Arrow { .. } => return Next::Skip,
                Kind::Continue { .. } => continues.push(node),
                Kind::Break { .. } => breaks.push(node),
                _ => {}
            }
            Next::Go
        });
        (continues, breaks)
    }

    /// A local of the loop's body that its `until` condition reads. The lowering moves
    /// that body into a block of its own, where the condition cannot see it.
    fn body_local_read_by(&self, condition: NodeId, body: NodeId) -> Option<&'a [u8]> {
        let mut declared = Vec::new();
        for statement in self.tree.statements(body) {
            match self.tree.kind(*statement) {
                Kind::Local { names, .. } => declared.extend(names.items.iter().map(|name| self.text(*name))),
                Kind::LocalFunction { name, .. } => declared.push(self.text(*name)),
                _ => {}
            }
        }
        let mut read = None;
        self.tree.visit(condition, |_, node, _| {
            if matches!(self.tree.kind(node), Kind::Name { .. }) && declared.contains(&self.text(node)) {
                read = Some(self.text(node));
                return Next::Stop;
            }
            Next::Go
        });
        read
    }

    /// Lua 5.1 has no `continue`, so a `repeat ... until true` around the body gives
    /// it a loop to break out of.
    fn continues(
        &self,
        opener: TokenId,
        closer: TokenId,
        continues: &[NodeId],
        breaks: &[NodeId],
    ) -> Option<Vec<Edit>> {
        if continues.is_empty() {
            return None;
        }
        let exits = |nodes: &[NodeId], text: &[u8]| -> Vec<Edit> {
            nodes.iter().map(|node| replace(self.tree.span(*node), text.to_vec())).collect()
        };
        let (mut open, mut close) = (b" repeat".to_vec(), b"until true ".to_vec());
        let mut edits = exits(continues, b"do break end");
        if !breaks.is_empty() {
            let flag = &self.fresh_name("__nvl_break")[..];
            open = [b" local ", flag, b" = false repeat"].concat();
            close = [b"until true if ", flag, b" then break end "].concat();
            edits.extend(exits(breaks, &[b"do ", flag, b" = true break end"].concat()));
        }
        edits.push(replace(self.tree[opener].span.after(), open));
        edits.push(replace(self.tree[closer].span.before(), close));
        Some(edits)
    }

    /// Lua 5.1 takes a semicolon only after a statement.
    fn semicolons(&self, body: &[NodeId]) -> Option<Vec<Edit>> {
        let is_empty = |node: NodeId| matches!(self.tree.kind(node), Kind::Empty { .. });
        let mut edits = Vec::new();
        for (i, statement) in body.iter().enumerate() {
            if is_empty(*statement) && (i == 0 || is_empty(body[i - 1])) {
                edits.push(replace(self.tree.span(*statement), Vec::new()));
            }
        }
        (!edits.is_empty()).then_some(edits)
    }
}

fn token_edits(tree: &Tree) -> Result<Vec<Edit>, Diagnostic> {
    let mut edits = Vec::new();
    let pieces = tree.tokens.iter().map(|token| (token.kind, token.span));
    for (kind, span) in pieces.chain(tree.trivia.iter().map(|trivia| (trivia.kind, trivia.span))) {
        let text = tree.text(span);
        let lowered = match kind {
            TokenKind::Number => lowered_number(span, text)?,
            TokenKind::String => lowered_escapes(text),
            TokenKind::LongString | TokenKind::LongComment => releveled(text),
            TokenKind::Bom | TokenKind::LineDirective => Vec::new(),
            _ => continue,
        };
        if lowered != text {
            edits.push(replace(span, lowered));
        }
    }
    Ok(edits)
}

fn lowered_number(span: Span, text: &[u8]) -> Result<Vec<u8>, Diagnostic> {
    let text: String = text.iter().filter(|byte| **byte != b'_').map(|byte| *byte as char).collect();
    let lower = text.to_ascii_lowercase();
    if lower.ends_with("ll") || lower.ends_with("llu") || lower.ends_with("ull") {
        return fail(span, "Lua 5.1 has no 64-bit integer literals");
    }
    if lower.ends_with('i') {
        return fail(span, "Lua 5.1 has no imaginary number literals");
    }
    let is_plain = !lower.starts_with("0b") && !(lower.starts_with("0x") && lower.contains(['.', 'p']));
    let Some(value) = number(lower.as_bytes()).filter(|_| !is_plain) else { return Ok(text.into_bytes()) };
    let printed = if value % 1.0 == 0.0 { format!("{value:.0}") } else { format_g(value, 17) };
    Ok(printed.into_bytes())
}

/// Writes the escapes that only LuaJIT reads, `\x`, `\z`, and `\u{}`, the way Lua 5.1
/// reads them. Lua 5.1 loads them without an error, but gives other text.
fn lowered_escapes(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let escape = |out: &mut Vec<u8>, byte: u8| out.extend_from_slice(format!("\\{byte:03}").as_bytes());
    let mut at = 0;
    while at < text.len() {
        if text[at] != b'\\' {
            out.push(text[at]);
            at += 1;
            continue;
        }
        match text[at + 1] {
            b'x' => {
                let digits = &text[at + 2..at + 4];
                let digits = std::str::from_utf8(digits).ok();
                let byte = digits.and_then(|digits| u8::from_str_radix(digits, 16).ok());
                escape(&mut out, byte.expect("the lexer accepts only hex digits here"));
                at += 4;
            }
            b'z' => {
                let is_space = |byte: &u8| byte.is_ascii_whitespace() || *byte == 0x0B;
                at += 2 + text[at + 2..].iter().take_while(|byte| is_space(byte)).count();
            }
            b'u' => {
                let digits = &text[at + 3..];
                let length = digits.iter().take_while(|byte| **byte != b'}').count();
                let code = code_point(&digits[..length]).unwrap_or('\u{FFFD}');
                code.encode_utf8(&mut [0; 4]).bytes().for_each(|byte| escape(&mut out, byte));
                at += 4 + length;
            }
            other => {
                out.extend_from_slice(&[b'\\', other]);
                at += 2;
            }
        }
    }
    out
}

/// Lua 5.1 rejects `[[` inside a `[[...]]` string or comment, so such a text gets
/// the first bracket level that it does not close.
fn releveled(text: &[u8]) -> Vec<u8> {
    let dashes: &[u8] = if text.starts_with(b"--") { b"--" } else { b"" };
    let content = text[dashes.len()..].strip_prefix(b"[[").and_then(|text| text.strip_suffix(b"]]"));
    let contains = |text: &[u8], part: &[u8]| text.windows(part.len()).any(|window| window == part);
    let Some(content) = content.filter(|content| contains(content, b"[[")) else { return text.to_vec() };
    let closed = [content, b"]"].concat();
    let equals = (1..).map(|count| b"=".repeat(count));
    let equals = equals
        .into_iter()
        .find(|equals| !contains(&closed, &[b"]", &equals[..], b"]"].concat()))
        .expect("a text is finite");
    [dashes, b"[", &equals, b"[", content, b"]", &equals, b"]"].concat()
}
