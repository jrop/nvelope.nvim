//! Lays out a source anew. Only comments, blank lines, and tables that the user
//! opened on a line of their own carry over from the source's own layout.
use super::ast::{Kind, List, Next, NodeId, Op, Params, Part, TokenId, Tree, Visit};
use super::doc::{Doc, LINE, SOFT_LINE, choice, docs, group, indent, join, render};
use super::parse_syntax;
use super::token::{TokenKind, Trivia};
use Doc::HardLine;
use std::ops::Range;

const WIDTH: usize = 100;
const MAX_PASSES: usize = 10;

/// The new layout of `source`, or `<line>:<column>: <message>` for a syntax error.
///
/// A table that one pass breaks counts as opened by the user in the next, which can
/// change the lines around it, so passes repeat until the text stays the same.
pub fn pretty(source: &[u8]) -> Result<Vec<u8>, Vec<u8>> {
    let mut source = source.to_vec();
    for _ in 0..MAX_PASSES {
        let printed = pretty_once(&source)?;
        if printed == source {
            return Ok(printed);
        }
        source = printed;
    }
    Err(b"the layout does not settle".to_vec())
}

fn pretty_once(source: &[u8]) -> Result<Vec<u8>, Vec<u8>> {
    let tree = parse_syntax(source);
    if let Some(error) = tree.errors.first() {
        let place = format!("{}:{}: ", error.span.line, error.span.column);
        return Err([place.as_bytes(), &error.message].concat());
    }
    let leading = tree.tokens.iter().map(|token| token.leading.clone()).collect();
    let mut printer = Printer { tree: &tree, leading };
    let statements = printer.sort_requires(tree.statements(tree.body()));
    let content = printer.statements(&statements, tree.eof());
    Ok(content.map_or(Vec::new(), |content| render(&docs![content, HardLine], WIDTH)))
}

struct Printer<'a> {
    tree: &'a Tree,
    /// The trivia above each token that is still to be printed.
    leading: Vec<Range<u32>>,
}

fn has_comment(trivia: &[Trivia]) -> bool {
    trivia.iter().any(|trivia| trivia.kind.is_comment())
}

fn trim_end(text: &[u8]) -> &[u8] {
    let end = text.iter().rposition(|byte| !byte.is_ascii_whitespace() && *byte != 0x0B);
    &text[..end.map_or(0, |last| last + 1)]
}

fn trim_start(text: &[u8]) -> &[u8] {
    let start = text.iter().position(|byte| !byte.is_ascii_whitespace() && *byte != 0x0B);
    &text[start.unwrap_or(text.len())..]
}

/// Quotes with `'`, unless that needs more escapes than `"`.
fn requote(text: &[u8]) -> Vec<u8> {
    let content = &text[1..text.len() - 1];
    let count = |quote| content.iter().filter(|byte| **byte == quote).count();
    let quote = if count(b'\'') > count(b'"') { b'"' } else { b'\'' };
    let mut out = vec![quote];
    let mut bytes = content.iter().copied();
    while let Some(byte) = bytes.next() {
        if byte == quote {
            out.push(b'\\');
        }
        if byte != b'\\' {
            out.push(byte);
            continue;
        }
        let Some(escaped) = bytes.next() else { break };
        let is_other_quote = matches!(escaped, b'\'' | b'"') && escaped != quote;
        if !is_other_quote {
            out.push(b'\\');
        }
        out.push(escaped);
    }
    out.push(quote);
    out
}

/// The comments above a token, and what separates them from it.
struct Above<'a> {
    comments: Vec<Doc<'a>>,
    gap: Vec<Doc<'a>>,
}

/// The two ways to print operands and the operators between them.
struct Operands<'a> {
    inline: Doc<'a>,
    /// Each operator is on a line of its own.
    hung: Doc<'a>,
    must_hang: bool,
}

impl<'a> Printer<'a> {
    // Tokens and their comments

    fn leading(&self, token: TokenId) -> &'a [Trivia] {
        let range = &self.leading[token.0 as usize];
        &self.tree.trivia[range.start as usize..range.end as usize]
    }

    fn first_token(&self, node: NodeId) -> TokenId {
        self.tree.first_token(node).expect("a node that is printed has a token")
    }

    fn token_kind(&self, token: TokenId) -> TokenKind {
        self.tree[token].kind
    }

    fn text(&self, token: TokenId) -> Doc<'a> {
        Doc::Text(self.tree.token_text(token))
    }

    fn comment(&self, comment: &Trivia) -> Doc<'a> {
        let text = self.tree.text(comment.span);
        if comment.kind == TokenKind::LongComment { Doc::Text(text) } else { Doc::LineComment(trim_end(text)) }
    }

    /// The comments above a token, each on the line that it had. The user's blank
    /// lines stay, but at most one in a row. `blank_first` says whether one may come
    /// before all of it.
    fn above(&self, token: TokenId, blank_first: bool) -> Above<'a> {
        let mut comments = Vec::new();
        let mut line_breaks = 0;
        let gap = |has_comment: bool, line_breaks: usize| {
            let blank = line_breaks > 1 && (blank_first || has_comment);
            match (has_comment, line_breaks) {
                (false, _) if blank => vec![HardLine],
                (false, _) => vec![],
                (true, 0) => vec![Doc::from(" ")],
                (true, _) if blank => vec![HardLine, HardLine],
                (true, _) => vec![HardLine],
            }
        };
        for trivia in self.leading(token) {
            match trivia.kind {
                TokenKind::Newline => line_breaks += 1,
                TokenKind::Whitespace | TokenKind::Bom => {}
                _ => {
                    let gap = gap(!comments.is_empty(), line_breaks);
                    comments.push(docs![gap, self.comment(trivia)]);
                    line_breaks = 0;
                }
            }
        }
        let gap = gap(!comments.is_empty(), line_breaks);
        Above { comments, gap }
    }

    fn after(&self, token: TokenId) -> Doc<'a> {
        let mut out = Vec::new();
        let mut space = "";
        for trivia in self.tree.trailing(token) {
            match trivia.kind {
                TokenKind::Whitespace => space = " ",
                TokenKind::Comment => out.push(self.comment(trivia)),
                _ => {
                    out.push(Doc::from(space));
                    out.push(Doc::Text(self.tree.text(trivia.span)));
                    space = "";
                }
            }
        }
        out.into()
    }

    fn token(&self, token: TokenId) -> Doc<'a> {
        self.token_as(token, self.text(token))
    }

    fn token_as(&self, token: TokenId, text: Doc<'a>) -> Doc<'a> {
        if !has_comment(self.leading(token)) && !has_comment(self.tree.trailing(token)) {
            return text;
        }
        let Above { comments, gap } = self.above(token, false);
        docs![comments, gap, text, self.after(token)]
    }

    fn optional(&self, token: Option<TokenId>) -> Doc<'a> {
        token.map_or("".into(), |token| self.token(token))
    }

    fn tokens(&self, tokens: &[TokenId]) -> Doc<'a> {
        tokens.iter().map(|token| self.token(*token)).collect::<Vec<_>>().into()
    }

    /// Prints a token that closes a block, whose leading comments belong to the block.
    fn closer(&self, token: TokenId) -> Doc<'a> {
        docs![self.text(token), self.after(token)]
    }

    /// Prints the comments above a node apart from it, so that their line breaks do
    /// not break the node's own groups. The first token no longer holds them.
    fn take_above(&mut self, node: NodeId, allow_blank: bool) -> Doc<'a> {
        let token = self.first_token(node);
        let Above { comments, gap } = self.above(token, allow_blank);
        self.leading[token.0 as usize] = 0..0;
        docs![comments, gap]
    }

    // Expressions

    fn items(&mut self, list: &List) -> Vec<Doc<'a>> {
        let mut items = Vec::new();
        for (i, node) in list.items.iter().enumerate() {
            let item = self.expression(*node);
            items.push(docs![item, self.optional(list.separators.get(i).copied())]);
        }
        items
    }

    fn list(&mut self, list: &List) -> Doc<'a> {
        join(&self.items(list), " ")
    }

    /// Equal for the operators that share a chain.
    fn binary_level(&self, node: NodeId) -> Option<u8> {
        match self.tree.kind(node) {
            Kind::Binary { op, .. } => op.binary_powers().map(|(left, _)| left),
            _ => None,
        }
    }

    fn flatten(
        &mut self,
        mut node: NodeId,
        level: Option<u8>,
        operands: &mut Vec<Doc<'a>>,
        operators: &mut Vec<Doc<'a>>,
    ) -> bool {
        let mut chain = Vec::new();
        while let Kind::Binary { left, op_token, right, .. } = self.tree.kind(node) {
            if self.binary_level(node) != level {
                break;
            }
            chain.push((*op_token, *right));
            node = *left;
        }
        operands.push(self.expression(node));
        let mut must_hang = false;
        for (operator, right) in chain.into_iter().rev() {
            operators.push(self.token(operator));
            must_hang |= has_comment(self.leading(operator));
            must_hang |= self.flatten(right, level, operands, operators);
        }
        must_hang
    }

    /// `wrap` indents the lines after the first, or leaves them.
    fn operands(&mut self, node: NodeId, wrap: fn(Doc<'a>) -> Doc<'a>) -> Operands<'a> {
        let (mut operands, mut operators) = (Vec::new(), Vec::new());
        let level = self.binary_level(node);
        let mut must_hang = self.flatten(node, level, &mut operands, &mut operators);
        let mut parts = Vec::new();
        for (i, operator) in operators.into_iter().enumerate() {
            must_hang |= docs![operands[i].clone(), operator.clone()].ends_in_comment();
            parts.push(docs![operator, " ", operands[i + 1].clone()]);
        }
        let first = operands.swap_remove(0);
        let hung = docs![first.clone(), wrap(docs![HardLine, join(&parts, HardLine)])];
        Operands { inline: docs![first, " ", join(&parts, " ")], hung, must_hang }
    }

    /// Prints an expression between two delimiters, such as `(` and `)`. When it does
    /// not fit, it goes on lines of its own, with each operator starting one.
    fn delimited(&mut self, open: Doc<'a>, node: NodeId, close: Doc<'a>, space: &'a str) -> Doc<'a> {
        let Operands { inline, hung, must_hang } = if self.binary_level(node).is_some() {
            self.operands(node, |rest| rest)
        } else {
            let inline = self.expression(node);
            Operands { hung: inline.clone(), inline, must_hang: false }
        };
        let expanded =
            docs![open.clone(), indent(docs![HardLine, hung]), HardLine, close.clone()];
        if must_hang {
            return expanded;
        }
        choice([docs![open, space, inline, space, close], expanded])
    }

    fn table(&mut self, open: TokenId, list: &List, close: TokenId) -> Doc<'a> {
        let mut fields = Vec::new();
        for (i, field) in list.items.iter().enumerate() {
            let is_last = i + 1 == list.items.len();
            let above = self.take_above(*field, i > 0);
            let printed = self.expression(*field);
            let comma = if is_last { Doc::IfBroken(b",") } else { ",".into() };
            let comments = list.separators.get(i).map_or("".into(), |separator| {
                let Above { comments, .. } = self.above(*separator, false);
                docs![comments, self.after(*separator)]
            });
            fields.push(docs![above, printed, comma, comments]);
        }
        let dangling = self.above(close, !fields.is_empty()).comments;
        if fields.is_empty() && dangling.is_empty() {
            return docs![self.token(open), self.closer(close)];
        }
        if !dangling.is_empty() {
            fields.push(dangling.into());
        }
        let open_line = self.tree[open].span.line;
        let first = list.items.first();
        let opened_by_user = first.is_some_and(|field| self.tree.span(*field).line != open_line);
        let content =
            docs![self.token(open), indent(docs![LINE, join(&fields, LINE)]), LINE, self.text(close)];
        docs![group(content, opened_by_user), self.after(close)]
    }

    fn params(&mut self, params: &Params) -> Doc<'a> {
        let mut items = self.items(&params.names);
        items.extend(params.vararg.map(|vararg| self.token(vararg)));
        let content = if items.is_empty() {
            "".into()
        } else {
            docs![indent(docs![SOFT_LINE, join(&items, LINE)]), SOFT_LINE]
        };
        group(docs![self.optional(params.open), content, self.optional(params.close)], false)
    }

    fn any_node(&self, node: NodeId, matches: impl Fn(&Kind) -> bool) -> bool {
        let mut found = false;
        self.tree.visit(node, |visit, node, _| {
            found = found || visit == Visit::Enter && matches(self.tree.kind(node));
            if found { Next::Stop } else { Next::Go }
        });
        found
    }

    fn has_block_comment(&self, node: NodeId) -> bool {
        self.any_node(node, |kind| {
            let mut found = false;
            kind.each_part(&mut |part| {
                if let Part::Token(token) = part {
                    found |= has_comment(self.tree.trailing(token));
                }
            });
            found
        })
    }

    /// Whether a block is short enough in structure to go on its opener's line.
    fn is_simple_block(&self, block: NodeId) -> bool {
        let [statement] = self.tree.statements(block) else { return false };
        if self.has_block_comment(*statement) {
            return false;
        }
        match self.tree.kind(*statement) {
            Kind::CallStatement { .. }
            | Kind::CompoundAssign { .. }
            | Kind::Break { .. }
            | Kind::Continue { .. }
            | Kind::Goto { .. }
            | Kind::Return { .. } => true,
            Kind::Local { names: targets, values, .. } | Kind::Assign { targets, values, .. } => {
                targets.items.len() == 1 && values.items.len() <= 1
            }
            _ => false,
        }
    }

    /// `head` is everything up to the parameters.
    fn function(&mut self, head: Doc<'a>, body: NodeId) -> Doc<'a> {
        let tree = self.tree;
        let Kind::FunctionBody { params, body, end_token } = tree.kind(body) else { return head };
        let params = self.params(params);
        let Some(content) = self.block(*body, *end_token) else {
            return docs![head, params, " ", self.closer(*end_token)];
        };
        let content = docs![head, params, indent(docs![LINE, content]), LINE, "end"];
        docs![group(content, !self.is_short_body(*body)), self.after(*end_token)]
    }

    /// Whether the body of a function can go on the line of its parameters.
    fn is_short_body(&self, body: NodeId) -> bool {
        self.is_simple_block(body)
            && !self.any_node(body, |kind| {
                matches!(kind, Kind::Function { .. } | Kind::Arrow { do_token: Some(_), .. })
            })
    }

    /// Whether the parentheses of a call can stay on the first and last line of an argument.
    fn can_hug(&self, argument: NodeId) -> bool {
        match self.tree.kind(argument) {
            Kind::Function { .. } | Kind::Table { .. } => true,
            Kind::Arrow { do_token, body, .. } => do_token.is_some() || self.can_hug(*body),
            _ => false,
        }
    }

    fn arguments(&mut self, call: &Call<'a>, is_followed: bool) -> Doc<'a> {
        let after = call.close.map_or("".into(), |close| self.after(close));
        if let Some(bare) = self.bare_argument(call).filter(|_| !is_followed) {
            return docs![" ", self.expression(bare), after];
        }
        if call.op == Some(Op::Nav) {
            let operator = self.tokens(call.op_tokens);
            return docs![operator, self.expression(call.arguments.items[0])];
        }
        let open = if call.op_tokens.is_empty() { "(".into() } else { self.tokens(call.op_tokens) };
        let dangling = call.close.map_or(Vec::new(), |close| self.above(close, false).comments);
        if call.arguments.items.is_empty() && dangling.is_empty() {
            return docs![open, ")", after];
        }

        let mut arguments = Vec::new();
        let mut has_comments = !dangling.is_empty() || open.ends_in_comment();
        let mut has_complex = false;
        for (i, argument) in call.arguments.items.iter().enumerate() {
            has_comments |= has_comment(self.leading(self.first_token(*argument)));
            let above = self.take_above(*argument, false);
            let printed = self.expression(*argument);
            let kind = self.tree.kind(*argument);
            let is_long_text = matches!(kind, Kind::String { token }
                if self.tree.token_text(*token).contains(&b'\n'));
            has_complex |= is_long_text || !self.can_hug(*argument) && printed.must_break();
            let separator = self.optional(call.arguments.separators.get(i).copied());
            let argument = docs![above, printed, separator];
            has_comments |= argument.ends_in_comment();
            arguments.push(argument);
        }
        let is_table = matches!(self.tree.kind(call.arguments.items.first().copied()
            .unwrap_or(self.tree.root)), Kind::Table { .. });
        let hugged = docs![open.clone(), join(&arguments, " "), ")", after.clone()];
        let count = arguments.len();
        arguments.extend(dangling);
        let lines = indent(docs![HardLine, join(&arguments, HardLine)]);
        let expanded = docs![open, lines, HardLine, ")", after];
        if has_comments {
            return expanded;
        }
        if count == 1 && is_table {
            return hugged;
        }
        if has_complex && count > 1 {
            return expanded;
        }
        choice([hugged, expanded])
    }

    /// The argument of a call that needs no parentheses, such as `f 'x'` or `f {}`.
    fn bare_argument(&self, call: &Call) -> Option<NodeId> {
        let [argument] = call.arguments.items[..] else { return None };
        if !matches!(call.op, None | Some(Op::Paren)) {
            return None;
        }
        if !matches!(self.tree.kind(argument), Kind::String { .. } | Kind::Table { .. }) {
            return None;
        }
        let after_open = call.op_tokens.first().map_or(&[][..], |open| self.tree.trailing(*open));
        let before_close = call.close.map_or(&[][..], |close| self.leading(close));
        (!has_comment(after_open) && !has_comment(before_close)).then_some(argument)
    }

    /// The space that keeps a `[[` apart from a `[` before it.
    fn key_space(&self, key: NodeId) -> &'static str {
        if self.token_kind(self.first_token(key)) == TokenKind::LongString { " " } else { "" }
    }

    fn index(&mut self, op_tokens: &[TokenId], key: NodeId, close: Option<TokenId>) -> Doc<'a> {
        let operator = self.tokens(op_tokens);
        let printed = self.expression(key);
        let Some(close) = close else { return docs![operator, printed] };
        let space = self.key_space(key);
        docs![operator, space, printed, space, self.token(close)]
    }

    /// Prints a base expression followed by indexes and calls. A chain of several
    /// calls that does not fit puts each call on its own line.
    fn suffixes(&mut self, node: NodeId) -> Doc<'a> {
        let tree = self.tree;
        let mut suffixes = Vec::new();
        let mut base = node;
        loop {
            match tree.kind(base) {
                Kind::Index { left, op_tokens, right, close, .. } => {
                    suffixes.push(Suffix::Index { op_tokens, key: *right, close: *close });
                    base = *left;
                }
                Kind::Call { left, op, op_tokens, arguments, close } => {
                    let call = Call { op: *op, op_tokens, arguments, close: *close };
                    suffixes.push(Suffix::Call(call));
                    base = *left;
                }
                _ => break,
            }
        }
        suffixes.reverse();
        let mut links: Vec<Vec<Doc>> = Vec::new();
        let mut link: Vec<Doc> = Vec::new();
        let mut must_hang = false;
        let mut printed_base = self.expression(base);
        for (i, suffix) in suffixes.iter().enumerate() {
            let next = suffixes.get(i + 1);
            match suffix {
                Suffix::Call(call) => {
                    let arguments = self.arguments(call, next.is_some());
                    must_hang |= next.is_some() && arguments.must_break();
                    if link.is_empty() {
                        link = links.pop().unwrap_or_default();
                    }
                    link.push(arguments);
                    links.push(std::mem::take(&mut link));
                }
                Suffix::Index { op_tokens, key, close } => {
                    let index = self.index(op_tokens, *key, *close);
                    if links.is_empty() && matches!(next, Some(Suffix::Index { .. })) {
                        printed_base = docs![printed_base, index];
                    } else {
                        link.push(index);
                    }
                }
            }
        }
        let mut links: Vec<Doc> = links.into_iter().map(Doc::from).collect();
        let inline = docs![printed_base.clone(), links.clone(), link.clone()];
        if links.len() < 2 {
            return inline;
        }

        let is_short_name = matches!(tree.kind(base), Kind::Name { name } if {
            let name = tree.token_text(*name);
            name[0].is_ascii_uppercase() || name.len() <= 2
        });
        let keeps_first = is_short_name || matches!(suffixes[0], Suffix::Call(_));
        let is_long = links.len() > 2;
        let head =
            if keeps_first { docs![printed_base, links.remove(0)] } else { printed_base };
        if !link.is_empty() {
            links.push(link.into());
        }
        let hung = docs![head, indent(docs![HardLine, join(&links, HardLine)])];
        if must_hang && is_long { hung } else { choice([inline, hung]) }
    }

    fn arrow(&mut self, node: NodeId) -> Doc<'a> {
        let tree = self.tree;
        let Kind::Arrow { params, arrow, do_token, body, end_token } = tree.kind(node) else {
            return "".into();
        };
        let mut items = self.items(&params.names);
        items.extend(params.vararg.map(|vararg| self.token(vararg)));
        let open = self.optional(params.open);
        let close = self.optional(params.close);
        let head = docs![open, join(&items, " "), close, " ", self.token(*arrow), " "];
        let Some((do_token, end_token)) = do_token.zip(*end_token) else {
            return docs![head, self.expression(*body)];
        };
        let head = docs![head, self.token(do_token)];
        let Some(content) = self.block(*body, end_token) else {
            return docs![head, " ", self.closer(end_token)];
        };
        let content = docs![head, indent(docs![LINE, content]), LINE, "end"];
        docs![group(content, !self.is_short_body(*body)), self.after(end_token)]
    }

    fn expression(&mut self, node: NodeId) -> Doc<'a> {
        let tree = self.tree;
        match tree.kind(node) {
            Kind::String { token } if self.token_kind(*token) == TokenKind::String => {
                let text = requote(tree.token_text(*token));
                self.token_as(*token, Doc::Owned(text.into()))
            }
            Kind::Name { name: token }
            | Kind::Number { token }
            | Kind::String { token }
            | Kind::Nil { token }
            | Kind::Boolean { token }
            | Kind::Vararg { token } => self.token(*token),
            Kind::Table { open, fields, close } => self.table(*open, fields, *close),
            Kind::Paren { open, expression, close } => {
                let (open, close) = (self.token(*open), self.token(*close));
                if self.binary_level(*expression).is_some() {
                    return self.delimited(open, *expression, close, "");
                }
                docs![open, self.expression(*expression), close]
            }
            Kind::Function { keyword, body } => {
                let head = self.token(*keyword);
                self.function(head, *body)
            }
            Kind::Arrow { .. } => self.arrow(node),
            Kind::Conditional { condition, question, consequent, colon, alternate } => {
                let condition = self.expression(*condition);
                let consequent =
                    docs![LINE, self.token(*question), " ", self.expression(*consequent)];
                let alternate = docs![LINE, self.token(*colon), " ", self.expression(*alternate)];
                group(docs![condition, indent(docs![consequent, alternate])], false)
            }
            Kind::Binary { .. } => {
                let Operands { inline, hung, must_hang } = self.operands(node, indent);
                if must_hang { hung } else { choice([inline, hung]) }
            }
            Kind::Index { .. } | Kind::Call { .. } => self.suffixes(node),
            Kind::Unary { op_token, right, .. } => {
                let is_minus = |token| self.token_kind(token) == TokenKind::Minus;
                let is_word = self.token_kind(*op_token) == TokenKind::Not;
                let is_double_minus = is_minus(*op_token) && is_minus(self.first_token(*right));
                let space = if is_word || is_double_minus { " " } else { "" };
                docs![self.token(*op_token), space, self.expression(*right)]
            }
            Kind::PositionalField { value } => self.expression(*value),
            Kind::NamedField { key, equal, value } => {
                let key = self.expression(*key);
                docs![key, " ", self.token(*equal), " ", self.expression(*value)]
            }
            Kind::IndexedField { open, key, close, equal, value } => {
                let space = self.key_space(*key);
                let key = self.expression(*key);
                let key = docs![self.token(*open), space, key, space, self.token(*close)];
                docs![key, " ", self.token(*equal), " ", self.expression(*value)]
            }
            kind => unreachable!("not an expression: {kind:?}"),
        }
    }

    // Statements

    /// Whether `value` is better broken in place than moved to the line after its `=`.
    fn stays_inline(&self, value: NodeId) -> bool {
        match self.tree.kind(value) {
            Kind::Function { .. } | Kind::Arrow { .. } | Kind::Binary { .. } => true,
            Kind::Call { left, arguments, .. } => {
                let target = match self.tree.kind(*left) {
                    Kind::Index { left, .. } | Kind::Call { left, .. } => Some(*left),
                    _ => None,
                };
                let is_chain =
                    target.is_some_and(|node| matches!(self.tree.kind(node), Kind::Call { .. }));
                let is_function = |node: &NodeId| {
                    matches!(self.tree.kind(*node), Kind::Function { .. } | Kind::Arrow { .. })
                };
                is_chain || arguments.items.iter().any(is_function)
            }
            _ => false,
        }
    }

    /// Prints the values after an `=`.
    fn assigned(&mut self, values: &List) -> Doc<'a> {
        let items = self.items(values);
        let on_one_line = join(&items, " ");
        let inline = docs![" ", on_one_line.clone()];
        let next_line = indent(docs![HardLine, on_one_line]);
        if items.len() > 1 {
            return choice([inline, next_line, indent(docs![HardLine, join(&items, HardLine)])]);
        }
        if inline.must_break() || values.items.first().is_some_and(|value| self.stays_inline(*value)) {
            return inline;
        }
        choice([inline.clone(), next_line, inline])
    }

    /// Prints a block with the line break that starts each line, up to `closer`.
    fn body(&mut self, block: NodeId, closer: TokenId) -> Doc<'a> {
        let content = self.block(block, closer);
        docs![content.map_or("".into(), |content| indent(docs![HardLine, content])), HardLine]
    }

    fn if_statement(
        &mut self,
        clauses: &[NodeId],
        else_token: Option<TokenId>,
        else_body: Option<NodeId>,
        end_token: TokenId,
    ) -> Doc<'a> {
        let tree = self.tree;
        let mut out = Vec::new();
        for (i, clause) in clauses.iter().enumerate() {
            let Kind::IfClause { keyword, condition, then, body } = tree.kind(*clause) else { continue };
            let keyword = if i == 0 { self.token(*keyword) } else { self.closer(*keyword) };
            let then = self.token(*then);
            let head = self.delimited(keyword, *condition, then, " ");
            if clauses.len() == 1 && else_token.is_none() && self.is_simple_block(*body) {
                let body = self.block(*body, end_token).unwrap_or("".into());
                let content = docs![head, indent(docs![LINE, body]), LINE, self.text(end_token)];
                return docs![group(content, false), self.after(end_token)];
            }
            out.push(head);
            let next_keyword = clauses.get(i + 1).map(|next| self.first_token(*next));
            out.push(self.body(*body, next_keyword.or(else_token).unwrap_or(end_token)));
        }
        if let Some((token, body)) = else_token.zip(else_body) {
            out.push(self.closer(token));
            out.push(self.body(body, end_token));
        }
        out.push(self.closer(end_token));
        out.into()
    }

    fn statement_kind(&mut self, node: NodeId) -> Doc<'a> {
        let tree = self.tree;
        match tree.kind(node) {
            Kind::Local { keyword, names, equal, values } => {
                let names = docs![self.token(*keyword), " ", self.list(names)];
                let Some(equal) = equal else { return names };
                docs![names, " ", self.token(*equal), self.assigned(values)]
            }
            Kind::LocalFunction { keyword, function, name, body } => {
                let name = self.expression(*name);
                let head = docs![self.token(*keyword), " ", self.token(*function), " ", name];
                self.function(head, *body)
            }
            Kind::FunctionStatement { keyword, target, body, .. } => {
                let head = docs![self.token(*keyword), " ", self.expression(*target)];
                self.function(head, *body)
            }
            Kind::Assign { targets, equal, values } => {
                let targets = self.list(targets);
                docs![targets, " ", self.token(*equal), self.assigned(values)]
            }
            Kind::CompoundAssign { target, op_token, value, .. } => {
                let values = List { items: vec![*value], separators: Vec::new() };
                let target = self.expression(*target);
                docs![target, " ", self.token(*op_token), self.assigned(&values)]
            }
            Kind::CallStatement { expression } => self.expression(*expression),
            Kind::Do { keyword, body, end_token } => {
                let body = self.body(*body, *end_token);
                docs![self.token(*keyword), body, self.closer(*end_token)]
            }
            Kind::While { keyword, condition, do_token, body, end_token } => {
                let (keyword, do_token) = (self.token(*keyword), self.token(*do_token));
                let head = self.delimited(keyword, *condition, do_token, " ");
                docs![head, self.body(*body, *end_token), self.closer(*end_token)]
            }
            Kind::Repeat { keyword, body, until, condition } => {
                let body = self.body(*body, *until);
                let condition = self.expression(*condition);
                docs![self.token(*keyword), body, self.closer(*until), " ", condition]
            }
            Kind::If { clauses, else_token, else_body, end_token } => {
                self.if_statement(clauses, *else_token, *else_body, *end_token)
            }
            Kind::NumericFor {
                keyword, name, equal, from, comma, to, step_comma, step, do_token, body, end_token,
            } => {
                let name = docs![self.token(*keyword), " ", self.expression(*name), " "];
                let from = docs![self.token(*equal), " ", self.expression(*from), self.token(*comma)];
                let to = self.expression(*to);
                let step = step.map_or("".into(), |step| {
                    docs![self.optional(*step_comma), " ", self.expression(step)]
                });
                let head = docs![name, from, " ", to, step, " ", self.token(*do_token)];
                docs![head, self.body(*body, *end_token), self.closer(*end_token)]
            }
            Kind::GenericFor { keyword, names, in_token, values, do_token, body, end_token } => {
                let names = docs![self.token(*keyword), " ", self.list(names), " "];
                let values = docs![self.token(*in_token), " ", self.list(values), " "];
                let head = docs![names, values, self.token(*do_token)];
                docs![head, self.body(*body, *end_token), self.closer(*end_token)]
            }
            Kind::Return { keyword, values } => {
                if values.items.is_empty() {
                    return self.token(*keyword);
                }
                let items = self.items(values);
                let mut values = join(&items, " ");
                if items.len() > 1 {
                    values = choice([values, indent(docs![join(&items, HardLine)])]);
                }
                docs![self.token(*keyword), " ", values]
            }
            Kind::Break { keyword } | Kind::Continue { keyword } => self.token(*keyword),
            Kind::Goto { keyword, label } => {
                docs![self.token(*keyword), " ", self.expression(*label)]
            }
            Kind::Label { open, name, close } => {
                docs![self.token(*open), self.expression(*name), self.token(*close)]
            }
            kind => unreachable!("not a statement: {kind:?}"),
        }
    }

    /// Whether the user wants a statement left as it is. The marker is stylua's, so
    /// that both formatters leave the same code alone.
    fn is_ignored(&self, first: TokenId) -> bool {
        self.leading(first).iter().any(|trivia| {
            let text = self.tree.text(trivia.span).strip_prefix(b"--");
            text.is_some_and(|text| trim_end(trim_start(text)) == b"stylua: ignore")
        })
    }

    fn statement(&mut self, node: NodeId, allow_blank: bool) -> Doc<'a> {
        let is_ignored = self.is_ignored(self.first_token(node));
        let above = self.take_above(node, allow_blank);
        if !is_ignored {
            return docs![above, self.statement_kind(node)];
        }
        let after = self.tree.last_token(node).map_or("".into(), |last| self.after(last));
        docs![above, Doc::Text(self.tree.node_text(node)), after]
    }

    /// The local that a plain `local name = require 'module'` declares.
    fn required_name(&self, statement: NodeId) -> Option<&'a [u8]> {
        let Kind::Local { names, values, .. } = self.tree.kind(statement) else { return None };
        let ([name], [call]) = (&names.items[..], &values.items[..]) else { return None };
        let Kind::Call { left, .. } = self.tree.kind(*call) else { return None };
        let is_require = matches!(self.tree.kind(*left), Kind::Name { .. })
            && self.tree.node_text(*left) == b"require";
        is_require.then(|| self.tree.node_text(*name))
    }

    /// Sorts each run of adjacent `require` statements by the name that it declares.
    /// A blank line or a comment starts a new run, and stays where it is.
    fn sort_requires(&mut self, statements: &[NodeId]) -> Vec<NodeId> {
        let mut out = statements.to_vec();
        let mut start = 0;
        while start < out.len() {
            let mut end = start + 1;
            if self.required_name(out[start]).is_some() {
                while end < out.len() && self.goes_on(out[end]) {
                    end += 1;
                }
                self.sort_run(&mut out[start..end]);
            }
            start = end;
        }
        out
    }

    fn goes_on(&self, statement: NodeId) -> bool {
        let Above { comments, gap } = self.above(self.first_token(statement), true);
        comments.is_empty() && gap.is_empty() && self.required_name(statement).is_some()
    }

    fn sort_run(&mut self, run: &mut [NodeId]) {
        let above = self.leading[self.first_token(run[0]).0 as usize].clone();
        run.sort_by_key(|statement| self.required_name(*statement));
        for (i, statement) in run.iter().enumerate() {
            let first = self.first_token(*statement).0 as usize;
            self.leading[first] = if i == 0 { above.clone() } else { 0..0 };
        }
    }

    fn block(&mut self, block: NodeId, closer: TokenId) -> Option<Doc<'a>> {
        self.statements(self.tree.statements(block), closer)
    }

    /// Prints the statements and comments of a block, without the lines around it. An
    /// empty block gives nothing. `closer` is the token after the block.
    fn statements(&mut self, statements: &[NodeId], closer: TokenId) -> Option<Doc<'a>> {
        let mut lines: Vec<Doc> = Vec::new();
        // The statement right before a semicolon.
        let mut separated = None;
        let mut follows_code = false;
        for statement in statements {
            if let Kind::Empty { semicolon } = self.tree.kind(*statement) {
                if follows_code {
                    separated = lines.len().checked_sub(1);
                }
                follows_code = false;
                let comments = self.above(*semicolon, !lines.is_empty()).comments;
                if !comments.is_empty() {
                    lines.push(comments.into());
                }
                let last = lines.pop().unwrap_or("".into());
                lines.push(docs![last, self.after(*semicolon)]);
                continue;
            }
            // Without its semicolon, `a = b; (f)()` would call `b`.
            let is_paren = self.token_kind(self.first_token(*statement)) == TokenKind::LParen;
            if let Some(separated) = separated.take().filter(|_| is_paren) {
                lines[separated] = docs![lines[separated].clone(), ";"];
            }
            lines.push(self.statement(*statement, !lines.is_empty()));
            follows_code = true;
        }
        let dangling = self.above(closer, !lines.is_empty()).comments;
        if !dangling.is_empty() {
            lines.push(dangling.into());
        }
        (!lines.is_empty()).then(|| join(&lines, HardLine))
    }
}

struct Call<'a> {
    op: Option<Op>,
    op_tokens: &'a [TokenId],
    arguments: &'a List,
    close: Option<TokenId>,
}

enum Suffix<'a> {
    Index { op_tokens: &'a [TokenId], key: NodeId, close: Option<TokenId> },
    Call(Call<'a>),
}
