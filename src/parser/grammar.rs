//! A recursive-descent parser for LuaJIT and its nightly extensions. It always
//! gives a tree, and reports what is wrong with the source beside it.
use super::ast::{Diagnostic, Kind, List, Node, NodeId, Op, Params, Part, TokenId, Tree};
use super::lexer::Lexer;
use super::token::{Span, Token, TokenKind};
use TokenKind as T;

/// What ends the statement that is being read. Reading goes on at the next one.
struct Failure {
    token: TokenId,
    message: Vec<u8>,
}

type Parsed<T = NodeId> = Result<T, Failure>;

/// LuaJIT's LJ_MAX_XLEVEL. It also keeps this parser's own stack small.
const MAX_LEVELS: u32 = 200;

struct Parser<'a> {
    source: &'a [u8],
    lexer: Lexer<'a>,
    tokens: Vec<Token>,
    nodes: Vec<Node>,
    errors: Vec<Diagnostic>,
    /// The next token, which is already in `tokens`.
    at: TokenId,
    last: Option<TokenId>,
    level: u32,
}

pub fn parse(source: &[u8]) -> Tree {
    let mut lexer = Lexer::new(source);
    let mut parser = Parser {
        source,
        tokens: vec![lexer.next()],
        lexer,
        nodes: Vec::new(),
        errors: Vec::new(),
        at: TokenId(0),
        last: None,
        level: 0,
    };
    let root = parser.chunk();
    let Parser { lexer, tokens, nodes, errors, .. } = parser;
    Tree { source: source.to_vec(), tokens, trivia: lexer.trivia, nodes, root, errors }
}

fn ends_block(kind: TokenKind) -> bool {
    matches!(kind, T::End | T::Else | T::Elseif | T::Until | T::Eof)
}

/// Whether a statement can start with `kind`. Lua reads a line break as a space,
/// so only together with one does this say that the last statement is over.
fn starts_statement(kind: TokenKind) -> bool {
    use T::*;
    matches!(
        kind,
        Local | Function | If | For | While | Repeat | Do | Return | Break | DoubleColon
            | Semicolon | Name | LParen
    )
}

fn starts_arguments(kind: TokenKind) -> bool {
    matches!(kind, T::LParen | T::String | T::LongString | T::LBrace)
}

fn compound_op(kind: TokenKind) -> Option<Op> {
    Some(match kind {
        T::PlusEqual => Op::Add,
        T::MinusEqual => Op::Subtract,
        T::StarEqual => Op::Multiply,
        T::SlashEqual => Op::Divide,
        T::PercentEqual => Op::Modulo,
        T::AmpersandEqual => Op::BitAnd,
        T::PipeEqual => Op::BitOr,
        T::NotEqual => Op::BitXor,
        T::ShiftLeftEqual => Op::ShiftLeft,
        T::ShiftRightEqual => Op::ShiftRight,
        T::ShiftArithRightEqual => Op::ShiftArithRight,
        T::ConcatEqual => Op::Concat,
        _ => return None,
    })
}

fn binary_op(kind: TokenKind) -> Option<Op> {
    Some(match kind {
        T::Or | T::OrOr => Op::Or,
        T::Coalesce => Op::Coalesce,
        T::And | T::AndAnd => Op::And,
        T::EqualEqual => Op::Equal,
        T::NotEqual | T::BangEqual => Op::NotEqual,
        T::Less => Op::Less,
        T::LessEqual => Op::LessEqual,
        T::Greater => Op::Greater,
        T::GreaterEqual => Op::GreaterEqual,
        T::Pipe => Op::BitOr,
        T::Tilde => Op::BitXor,
        T::Ampersand => Op::BitAnd,
        T::ShiftLeft => Op::ShiftLeft,
        T::ShiftRight => Op::ShiftRight,
        T::ShiftArithRight => Op::ShiftArithRight,
        T::Concat => Op::Concat,
        T::Plus => Op::Add,
        T::Minus => Op::Subtract,
        T::Star => Op::Multiply,
        T::Slash => Op::Divide,
        T::Percent => Op::Modulo,
        T::Caret => Op::Power,
        _ => return None,
    })
}

fn unary_op(kind: TokenKind) -> Option<Op> {
    Some(match kind {
        T::Minus => Op::Subtract,
        T::Not | T::Bang => Op::Not,
        T::Hash => Op::Length,
        T::Tilde => Op::BitXor,
        _ => return None,
    })
}

/// LuaJIT's UNARY_PRIORITY: looser than `^`, tighter than `*`.
const UNARY_POWER: u8 = 12;

impl Parser<'_> {
    // Tokens

    fn token(&self, id: TokenId) -> &Token {
        &self.tokens[id.0 as usize]
    }

    fn span(&self, id: TokenId) -> Span {
        self.token(id).span
    }

    fn text(&self, id: TokenId) -> &[u8] {
        &self.source[self.span(id).range()]
    }

    fn peek(&self) -> TokenId {
        self.at
    }

    fn peek_kind(&self) -> TokenKind {
        self.token(self.peek()).kind
    }

    fn lookahead_kind(&mut self) -> TokenKind {
        self.lexer.peek().kind
    }

    fn next(&mut self) -> TokenId {
        let token = self.peek();
        if self.peek_kind() != T::Eof {
            let next = self.lexer.next();
            self.at = self.add_token(next);
            self.last = Some(token);
        }
        token
    }

    fn add_token(&mut self, token: Token) -> TokenId {
        self.tokens.push(token);
        TokenId(self.tokens.len() as u32 - 1)
    }

    fn accept(&mut self, kind: TokenKind) -> Option<TokenId> {
        (self.peek_kind() == kind).then(|| self.next())
    }

    /// Reads a token of `kind`. When another one is there, this reports it and
    /// gives an empty token, so the tree keeps what comes before.
    fn expect(&mut self, kind: TokenKind, message: &str) -> TokenId {
        if self.peek_kind() == kind {
            return self.next();
        }
        self.report(self.peek(), message);
        self.missing(kind)
    }

    /// An empty token right after the last one.
    fn missing(&mut self, kind: TokenKind) -> TokenId {
        let span = self.span(self.last.unwrap_or(self.peek())).after();
        self.add_token(Token { kind, span, leading: 0..0, trailing: 0..0 })
    }

    fn is_missing(&self, id: TokenId) -> bool {
        let Token { kind, span, .. } = self.token(id);
        span.start == span.end && *kind != T::Eof
    }

    // Errors and recovery

    /// Records an error. Only the first one at a token counts, because the others
    /// follow from it: in `print(foo.` the name and the `)` are missing at one place.
    fn report(&mut self, token: TokenId, message: impl Into<Vec<u8>>) {
        if !self.is_stuck_at(token) {
            self.errors.push(Diagnostic { span: self.span(token), message: message.into() });
        }
    }

    fn is_stuck_at(&self, token: TokenId) -> bool {
        self.errors.last().is_some_and(|last| last.span.start == self.span(token).start)
    }

    fn is_at_line_end(&self) -> bool {
        self.last.is_some_and(|last| self.span(self.peek()).line > self.span(last).end_line)
    }

    fn quoted(&self, before: &str, token: TokenId, after: &str) -> Vec<u8> {
        [before.as_bytes(), b"'", self.text(token), b"'", after.as_bytes()].concat()
    }

    /// Skips to the end of the block, or to a statement on a later line than the
    /// error. A statement that read nothing loses its first token, so that reading
    /// goes on.
    fn synchronize(&mut self, first: TokenId) {
        if ends_block(self.peek_kind()) {
            return;
        }
        let has_read = self.peek() > first;
        if has_read && self.is_at_line_end() && starts_statement(self.peek_kind()) {
            return;
        }
        let skipped = self.next();
        let line = self.span(skipped).line;
        while !ends_block(self.peek_kind()) {
            if self.span(self.peek()).line > line && starts_statement(self.peek_kind()) {
                return;
            }
            self.next();
        }
    }

    // Nodes

    fn add(&mut self, kind: Kind) -> NodeId {
        let (mut first, mut last) = (None, None);
        kind.each_part(&mut |part| {
            first = first.or(Some(part));
            last = Some(part);
        });
        let span_of = |part: Part| match part {
            Part::Token(token) => self.span(token),
            Part::Node(node) => self.nodes[node.0 as usize].span,
        };
        let (first, last) = first.zip(last).expect("only an empty block has no parts");
        let span = span_of(first).to(span_of(last));
        self.add_at(kind, span)
    }

    fn add_at(&mut self, kind: Kind, span: Span) -> NodeId {
        self.nodes.push(Node { kind, span });
        NodeId(self.nodes.len() as u32 - 1)
    }

    /// An empty block has nothing to span, so it stands right before `anchor`.
    fn add_block(&mut self, body: Vec<NodeId>, anchor: Span) -> NodeId {
        if body.is_empty() {
            return self.add_at(Kind::Block { body }, anchor.before());
        }
        self.add(Kind::Block { body })
    }

    fn kind(&self, node: NodeId) -> &Kind {
        &self.nodes[node.0 as usize].kind
    }

    /// Runs `parse` one level deeper, as LuaJIT counts them.
    fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> Parsed<T>) -> Parsed<T> {
        if self.level + 1 >= MAX_LEVELS {
            return self.fail("chunk has too many syntax levels");
        }
        self.level += 1;
        let out = parse(self);
        self.level -= 1;
        out
    }

    fn fail<T>(&self, message: impl Into<Vec<u8>>) -> Parsed<T> {
        Err(Failure { token: self.peek(), message: message.into() })
    }

    // Blocks

    fn chunk(&mut self) -> NodeId {
        let mut body = Vec::new();
        loop {
            if let Err(failure) = self.block_into(&mut body) {
                self.report(failure.token, failure.message);
            }
            if self.peek_kind() == T::Eof {
                break;
            }
            let stray = self.next();
            self.report(stray, self.quoted("unexpected ", stray, ""));
        }
        let eof = self.peek();
        let leading = self.token(eof).leading.clone();
        let first_trivia = self.lexer.trivia[leading.start as usize..leading.end as usize].first();
        let anchor = first_trivia.map_or(self.span(eof), |trivia| trivia.span);
        let body = self.add_block(body, anchor);
        self.add(Kind::Chunk { body, eof })
    }

    fn block_into(&mut self, body: &mut Vec<NodeId>) -> Parsed<()> {
        self.nested(|parser| {
            while !ends_block(parser.peek_kind()) {
                parser.statement_into(body);
            }
            Ok(())
        })
    }

    /// Reads one statement. A syntax error is recorded, and reading goes on at the
    /// next plausible statement.
    fn statement_into(&mut self, body: &mut Vec<NodeId>) {
        if let Some(semicolon) = self.accept(T::Semicolon) {
            body.push(self.add(Kind::Empty { semicolon }));
            return;
        }
        let (first, level) = (self.peek(), self.level);
        let statement = match self.statement() {
            Ok(statement) => Some(statement),
            Err(failure) => {
                self.level = level;
                self.report(failure.token, failure.message);
                None
            }
        };
        body.extend(statement);
        if statement.is_none() || self.is_stuck_at(self.peek()) {
            return self.synchronize(first);
        }
        let is_last = statement.is_some_and(|statement| {
            matches!(self.kind(statement), Kind::Return { .. } | Kind::Break { .. } | Kind::Continue { .. })
        });
        if !is_last {
            return;
        }
        while let Some(semicolon) = self.accept(T::Semicolon) {
            body.push(self.add(Kind::Empty { semicolon }));
        }
        if !ends_block(self.peek_kind()) {
            let token = self.peek();
            let message = self.quoted("unexpected ", token, " after the last statement of a block");
            self.report(token, message);
        }
    }

    fn block(&mut self) -> Parsed {
        let anchor = self.span(self.peek());
        let mut body = Vec::new();
        self.block_into(&mut body)?;
        Ok(self.add_block(body, anchor))
    }

    /// Reads the block after `opening`, such as a `then`. When a line ends before
    /// its `then`, someone still writes that line, so what follows is not its block,
    /// and the result is false.
    fn block_after(&mut self, opening: TokenId) -> Parsed<(NodeId, bool)> {
        if self.is_missing(opening) && self.is_at_line_end() {
            let anchor = self.span(opening);
            return Ok((self.add_block(Vec::new(), anchor), false));
        }
        Ok((self.block()?, true))
    }

    /// Reads the block after `opening` and the `end` that closes it.
    fn closed_block(&mut self, opening: TokenId, message: &str) -> Parsed<(NodeId, TokenId)> {
        let (block, is_written) = self.block_after(opening)?;
        let end = if is_written { self.expect(T::End, message) } else { self.missing(T::End) };
        Ok((block, end))
    }

    // Statements

    fn statement(&mut self) -> Parsed {
        let token = self.peek();
        match self.peek_kind() {
            T::Local => return self.local_statement(),
            T::Function => return self.function_statement(),
            T::If => return self.if_statement(),
            T::While => return self.while_statement(),
            T::Repeat => return self.repeat_statement(),
            T::For => return self.for_statement(),
            T::Do => {
                let keyword = self.next();
                let body = self.block()?;
                let end_token = self.expect(T::End, "expected 'end' to close the do block");
                return Ok(self.add(Kind::Do { keyword, body, end_token }));
            }
            T::Return => return self.return_statement(),
            T::Break => {
                let keyword = self.next();
                return Ok(self.add(Kind::Break { keyword }));
            }
            T::DoubleColon => {
                let open = self.next();
                let name = self.expect_name("expected a label name");
                let close = self.expect(T::DoubleColon, "expected '::' after the label name");
                return Ok(self.add(Kind::Label { open, name, close }));
            }
            T::LParen => return self.expression_statement(),
            T::Name => {}
            _ => return self.fail(self.quoted("unexpected ", token, "")),
        }
        // LuaJIT's soft keywords are Names. Each one is a keyword only when the next
        // token could not go on with an expression.
        let next = self.lookahead_kind();
        match self.text(token) {
            b"goto" if next == T::Name => {
                let keyword = self.next();
                let label = self.expect_name("expected a label name after 'goto'");
                Ok(self.add(Kind::Goto { keyword, label }))
            }
            b"const" if matches!(next, T::Name | T::Function) => self.local_statement(),
            b"continue" if next == T::Semicolon || ends_block(next) => {
                let keyword = self.next();
                Ok(self.add(Kind::Continue { keyword }))
            }
            _ => self.expression_statement(),
        }
    }

    fn expect_name(&mut self, message: &str) -> NodeId {
        let name = self.expect(T::Name, message);
        self.add(Kind::Name { name })
    }

    fn name_list(&mut self, first: NodeId, message: &str) -> List {
        let mut list = List { items: vec![first], separators: Vec::new() };
        while let Some(comma) = self.accept(T::Comma) {
            list.separators.push(comma);
            list.items.push(self.expect_name(message));
        }
        list
    }

    /// Reads what `local` or `const` introduces.
    fn local_statement(&mut self) -> Parsed {
        let keyword = self.next();
        let word = std::string::String::from_utf8_lossy(self.text(keyword)).into_owned();
        if let Some(function) = self.accept(T::Function) {
            let name = self.expect_name(&format!("expected a name after '{word} function'"));
            let body = self.function_body()?;
            return Ok(self.add(Kind::LocalFunction { keyword, function, name, body }));
        }
        let first = self.expect_name(&format!("expected a name after '{word}'"));
        let names = self.name_list(first, "expected a name");
        let equal = self.accept(T::Equal);
        let values = self.optional_expressions(equal.is_some())?;
        Ok(self.add(Kind::Local { keyword, names, equal, values }))
    }

    fn function_statement(&mut self) -> Parsed {
        let keyword = self.next();
        let mut target = self.expect_name("expected a function name");
        while let Some(dot) = self.accept(T::Dot) {
            target = self.field(target, Op::Dot, vec![dot], "expected a field name after '.'");
        }
        let colon = self.accept(T::Colon);
        if let Some(colon) = colon {
            target = self.field(target, Op::Colon, vec![colon], "expected a method name after ':'");
        }
        let body = self.function_body()?;
        let is_method = colon.is_some();
        Ok(self.add(Kind::FunctionStatement { keyword, target, is_method, body }))
    }

    fn while_statement(&mut self) -> Parsed {
        let keyword = self.next();
        let condition = self.expression()?;
        let do_token = self.expect(T::Do, "expected 'do' after the condition");
        let (body, end_token) = self.closed_block(do_token, "expected 'end' to close the while loop")?;
        Ok(self.add(Kind::While { keyword, condition, do_token, body, end_token }))
    }

    fn repeat_statement(&mut self) -> Parsed {
        let keyword = self.next();
        let body = self.block()?;
        let until = self.expect(T::Until, "expected 'until' to close the repeat loop");
        let condition = if self.is_missing(until) { self.missing_nil() } else { self.expression()? };
        Ok(self.add(Kind::Repeat { keyword, body, until, condition }))
    }

    fn if_clause(&mut self) -> Parsed<(NodeId, bool)> {
        let keyword = self.next();
        let condition = self.expression()?;
        let then = self.expect(T::Then, "expected 'then' after the condition");
        let (body, is_written) = self.block_after(then)?;
        Ok((self.add(Kind::IfClause { keyword, condition, then, body }), is_written))
    }

    fn if_statement(&mut self) -> Parsed {
        let (clause, is_written) = self.if_clause()?;
        let mut clauses = vec![clause];
        if !is_written {
            let end_token = self.missing(T::End);
            return Ok(self.add(Kind::If { clauses, else_token: None, else_body: None, end_token }));
        }
        while self.peek_kind() == T::Elseif {
            clauses.push(self.if_clause()?.0);
        }
        let else_token = self.accept(T::Else);
        let else_body = else_token.map(|_| self.block()).transpose()?;
        let end_token = self.expect(T::End, "expected 'end' to close the if");
        Ok(self.add(Kind::If { clauses, else_token, else_body, end_token }))
    }

    fn for_statement(&mut self) -> Parsed {
        let keyword = self.next();
        let name = self.expect_name("expected a loop variable");
        let Some(equal) = self.accept(T::Equal) else { return self.generic_for(keyword, name) };
        let from = self.expression()?;
        let comma = self.expect(T::Comma, "expected ',' after the initial value");
        let to = self.expression()?;
        let step_comma = self.accept(T::Comma);
        let step = step_comma.map(|_| self.expression()).transpose()?;
        let do_token = self.expect(T::Do, "expected 'do' in a numeric for loop");
        let (body, end_token) = self.closed_block(do_token, "expected 'end' to close the for loop")?;
        Ok(self.add(Kind::NumericFor {
            keyword, name, equal, from, comma, to, step_comma, step, do_token, body, end_token,
        }))
    }

    fn generic_for(&mut self, keyword: TokenId, first: NodeId) -> Parsed {
        let names = self.name_list(first, "expected a loop variable");
        let in_token = self.expect(T::In, "expected 'in' in a generic for loop");
        let values = self.expressions()?;
        let do_token = self.expect(T::Do, "expected 'do' in a generic for loop");
        let (body, end_token) = self.closed_block(do_token, "expected 'end' to close the for loop")?;
        Ok(self.add(Kind::GenericFor { keyword, names, in_token, values, do_token, body, end_token }))
    }

    fn return_statement(&mut self) -> Parsed {
        let keyword = self.next();
        let next = self.peek_kind();
        let values = self.optional_expressions(!ends_block(next) && next != T::Semicolon)?;
        Ok(self.add(Kind::Return { keyword, values }))
    }

    /// Reads a call or an assignment. The left side is a chain of suffixes and not a
    /// full expression, because `a ~= b` is an xor assignment here.
    fn expression_statement(&mut self) -> Parsed {
        let first = self.suffixed_expression(false)?;
        if matches!(self.kind(first), Kind::Call { .. }) {
            return Ok(self.add(Kind::CallStatement { expression: first }));
        }
        let token = self.peek();
        if let Some(op) = compound_op(self.peek_kind()) {
            if !self.is_assignable(first) {
                self.report(token, "cannot assign to this expression");
            }
            let op_token = self.next();
            let value = self.expression()?;
            return Ok(self.add(Kind::CompoundAssign { target: first, op, op_token, value }));
        }
        if !matches!(self.peek_kind(), T::Comma | T::Equal) {
            self.report(token, "expression statements must be function calls");
            let expression = self.call_to_come(first);
            return Ok(self.add(Kind::CallStatement { expression }));
        }
        self.assignment(first)
    }

    /// A call without arguments, for one that is not complete.
    fn call_to_come(&mut self, left: NodeId) -> NodeId {
        let op_tokens = vec![self.missing(T::LParen)];
        let close = Some(self.missing(T::RParen));
        self.add(Kind::Call { left, op: Some(Op::Paren), op_tokens, arguments: List::default(), close })
    }

    fn assignment(&mut self, first: NodeId) -> Parsed {
        let mut targets = List { items: vec![first], separators: Vec::new() };
        while let Some(comma) = self.accept(T::Comma) {
            targets.separators.push(comma);
            targets.items.push(self.suffixed_expression(false)?);
        }
        let equal = self.expect(T::Equal, "expected '=' in an assignment");
        if !targets.items.iter().all(|target| self.is_assignable(*target)) {
            self.report(equal, "cannot assign to this expression");
        }
        if targets.items.len() > 1 && targets.items.iter().any(|target| self.is_guarded(*target)) {
            self.report(equal, "safe navigation is incompatible with parallel assignment");
        }
        let values = self.expressions()?;
        Ok(self.add(Kind::Assign { targets, equal, values }))
    }

    fn is_assignable(&self, node: NodeId) -> bool {
        matches!(self.kind(node), Kind::Name { .. } | Kind::Index { .. })
    }

    /// Whether the access, or any below it in the chain, starts with `?.`. A
    /// parenthesis ends the chain, because `(a?.b).c` always indexes its result.
    fn is_guarded(&self, mut node: NodeId) -> bool {
        loop {
            let (left, op) = match self.kind(node) {
                Kind::Index { left, op, .. } => (*left, Some(*op)),
                Kind::Call { left, op, .. } => (*left, *op),
                _ => return false,
            };
            if op.is_some_and(Op::is_guarded) {
                return true;
            }
            node = left;
        }
    }

    /// Reads names up to a closing delimiter, and leaves that one to the caller.
    fn param_names(&mut self) -> (List, Option<TokenId>) {
        let mut names = List::default();
        let vararg = self.accept(T::Ellipsis);
        if vararg.is_some() || self.peek_kind() != T::Name {
            return (names, vararg);
        }
        names.items.push(self.expect_name(""));
        while let Some(comma) = self.accept(T::Comma) {
            names.separators.push(comma);
            if let Some(vararg) = self.accept(T::Ellipsis) {
                return (names, Some(vararg));
            }
            names.items.push(self.expect_name("expected a parameter name"));
        }
        (names, None)
    }

    fn function_body(&mut self) -> Parsed {
        let open = self.expect(T::LParen, "expected '(' to start the parameter list");
        let (names, vararg) = self.param_names();
        let close = self.expect(T::RParen, "expected ')' after the parameter list");
        let (body, end_token) = self.closed_block(close, "expected 'end' to close the function")?;
        let params = Params { open: Some(open), names, vararg, close: Some(close) };
        Ok(self.add(Kind::FunctionBody { params, body, end_token }))
    }

    // Expressions

    fn expression(&mut self) -> Parsed {
        self.operators(0, false)
    }

    /// Reads an expression whose binary operators bind tighter than `limit`.
    /// `no_colon` leaves a `:` for the ternary around the expression.
    fn operators(&mut self, limit: u8, no_colon: bool) -> Parsed {
        self.nested(|parser| {
            let mut left = parser.suffixed_expression(no_colon)?;
            while let Some(op) = binary_op(parser.peek_kind()) {
                let Some((power, right_power)) = op.binary_powers() else { break };
                if power <= limit {
                    break;
                }
                let op_token = parser.next();
                let right = parser.operators(right_power, no_colon)?;
                left = parser.add(Kind::Binary { left, op, op_token, right });
            }
            if limit > 0 {
                return Ok(left);
            }
            let Some(question) = parser.accept(T::Question) else { return Ok(left) };
            let consequent = parser.operators(0, true)?;
            let colon = parser.expect(T::Colon, "expected ':' in a conditional expression");
            let alternate = parser.operators(0, false)?;
            Ok(parser.add(Kind::Conditional { condition: left, question, consequent, colon, alternate }))
        })
    }

    fn optional_expressions(&mut self, present: bool) -> Parsed<List> {
        if present { self.expressions() } else { Ok(List::default()) }
    }

    fn expressions(&mut self) -> Parsed<List> {
        let mut list = List { items: vec![self.expression()?], separators: Vec::new() };
        while let Some(comma) = self.accept(T::Comma) {
            list.separators.push(comma);
            list.items.push(self.expression()?);
        }
        Ok(list)
    }

    fn suffixed_expression(&mut self, no_colon: bool) -> Parsed {
        let mut left = self.simple_expression(no_colon)?;
        loop {
            // A literal or a table needs parentheses before it can be indexed.
            let takes_suffix = matches!(
                self.kind(left),
                Kind::Name { .. } | Kind::Paren { .. } | Kind::Index { .. } | Kind::Call { .. }
            );
            if !takes_suffix || self.is_stuck_at(self.peek()) {
                return Ok(left);
            }
            match self.suffix(left, no_colon)? {
                Some(suffixed) => left = suffixed,
                None => return Ok(left),
            }
        }
    }

    /// Reads one suffix of `object`, if one is next. A `?.` belongs to the opener
    /// after it.
    fn suffix(&mut self, object: NodeId, no_colon: bool) -> Parsed<Option<NodeId>> {
        let nav = self.accept(T::Nav);
        let kind = self.peek_kind();
        let suffix = match (kind, nav) {
            (T::Name, Some(nav)) => {
                self.field(object, Op::Nav, vec![nav], "expected a field name after '?.'")
            }
            (T::Dot, None) => {
                let dot = self.next();
                self.field(object, Op::Dot, vec![dot], "expected a field name after '.'")
            }
            (T::LBracket, _) => self.index(object, nav)?,
            (T::Colon, Some(_)) if no_colon => {
                return self.fail("method calls are not allowed in this position");
            }
            (T::Colon, None) if no_colon => return Ok(None),
            (T::Colon, _) => self.method_call(object, nav)?,
            _ if starts_arguments(kind) => self.call(object, nav)?,
            (_, Some(nav)) => {
                self.field(object, Op::Nav, vec![nav], "expected a field or index after '?.'")
            }
            _ => return Ok(None),
        };
        Ok(Some(suffix))
    }

    fn simple_expression(&mut self, no_colon: bool) -> Parsed {
        let token = self.peek();
        let kind = self.peek_kind();
        let atom = match kind {
            T::Nil => Some(Kind::Nil { token }),
            T::True | T::False => Some(Kind::Boolean { token }),
            T::Number => Some(Kind::Number { token }),
            T::String | T::LongString => Some(Kind::String { token }),
            T::Ellipsis => Some(Kind::Vararg { token }),
            T::Name => Some(Kind::Name { name: token }),
            _ => None,
        };
        if let Some(atom) = atom {
            self.next();
            let atom = self.add(atom);
            let arrow = if kind == T::Name { self.accept(T::Arrow) } else { None };
            let Some(arrow) = arrow else { return Ok(atom) };
            let names = List { items: vec![atom], separators: Vec::new() };
            let params = Params { open: None, names, vararg: None, close: None };
            return self.arrow_function(params, arrow, no_colon);
        }
        match kind {
            T::LParen => {
                let open = self.next();
                let expression = self.expression()?;
                let close = self.expect(T::RParen, "expected ')'");
                return Ok(self.add(Kind::Paren { open, expression, close }));
            }
            T::Function => {
                let keyword = self.next();
                let body = self.function_body()?;
                return Ok(self.add(Kind::Function { keyword, body }));
            }
            T::LBrace => return self.table(),
            T::OrOr => {
                let open = Some(self.next());
                let arrow = self.expect(T::Arrow, "expected '->' after '||'");
                let params = Params { open, names: List::default(), vararg: None, close: None };
                return self.arrow_function(params, arrow, no_colon);
            }
            T::Pipe => {
                let open = Some(self.next());
                let (names, vararg) = self.param_names();
                let close = Some(self.expect(T::Pipe, "expected '|' to close the parameter list"));
                let arrow = self.expect(T::Arrow, "expected '->' after the parameter list");
                return self.arrow_function(Params { open, names, vararg, close }, arrow, no_colon);
            }
            _ => {}
        }
        if let Some(op) = unary_op(kind) {
            let op_token = self.next();
            let right = self.operators(UNARY_POWER, no_colon)?;
            return Ok(self.add(Kind::Unary { op, op_token, right }));
        }
        self.report(token, "expected an expression");
        Ok(self.missing_nil())
    }

    fn missing_nil(&mut self) -> NodeId {
        let token = self.missing(T::Nil);
        self.add(Kind::Nil { token })
    }

    fn field(&mut self, left: NodeId, op: Op, op_tokens: Vec<TokenId>, message: &str) -> NodeId {
        let right = self.expect_name(message);
        self.add(Kind::Index { left, op, op_tokens, right, close: None })
    }

    fn index(&mut self, left: NodeId, nav: Option<TokenId>) -> Parsed {
        let open = self.next();
        let right = self.expression()?;
        let close = Some(self.expect(T::RBracket, "expected ']'"));
        let op = if nav.is_some() { Op::NavBracket } else { Op::Bracket };
        let op_tokens = nav.into_iter().chain([open]).collect();
        Ok(self.add(Kind::Index { left, op, op_tokens, right, close }))
    }

    fn call(&mut self, left: NodeId, nav: Option<TokenId>) -> Parsed {
        let open = self.peek();
        if self.peek_kind() != T::LParen {
            let arguments = List { items: vec![self.simple_expression(false)?], separators: Vec::new() };
            let op = nav.map(|_| Op::Nav);
            let op_tokens = nav.into_iter().collect();
            return Ok(self.add(Kind::Call { left, op, op_tokens, arguments, close: None }));
        }
        // Lua 5.1 refuses a `(` on another line than the callee, because that could
        // also start the next statement.
        if self.last.is_some_and(|last| self.span(last).line != self.span(open).line) {
            return self.fail("ambiguous syntax: a function call cannot start on a new line");
        }
        self.next();
        let arguments = self.optional_expressions(self.peek_kind() != T::RParen)?;
        let close = Some(self.expect(T::RParen, "expected ')'"));
        let op = Some(if nav.is_some() { Op::NavParen } else { Op::Paren });
        let op_tokens = nav.into_iter().chain([open]).collect();
        Ok(self.add(Kind::Call { left, op, op_tokens, arguments, close }))
    }

    /// Reads `object:name(args)` as a call whose callee is the `:` access. A `?.`
    /// may also stand before the arguments, as in `a:m?.(x)`.
    fn method_call(&mut self, object: NodeId, nav: Option<TokenId>) -> Parsed {
        let colon = self.next();
        let op = if nav.is_some() { Op::NavColon } else { Op::Colon };
        let op_tokens = nav.into_iter().chain([colon]).collect();
        let method = self.field(object, op, op_tokens, "expected a method name after ':'");
        let call_nav = self.accept(T::Nav);
        if !starts_arguments(self.peek_kind()) {
            self.report(self.peek(), "expected arguments after a method name");
            return Ok(self.call_to_come(method));
        }
        self.call(method, call_nav)
    }

    fn arrow_function(&mut self, params: Params, arrow: TokenId, no_colon: bool) -> Parsed {
        let do_token = self.accept(T::Do);
        if do_token.is_none() {
            let body = self.operators(0, no_colon)?;
            return Ok(self.add(Kind::Arrow { params, arrow, do_token, body, end_token: None }));
        }
        let body = self.block()?;
        let end_token = Some(self.expect(T::End, "expected 'end' to close the arrow function body"));
        Ok(self.add(Kind::Arrow { params, arrow, do_token, body, end_token }))
    }

    /// Skips the rest of a table field with an error: up to its separator, the end
    /// of the table, or the next line.
    fn skip_field(&mut self) {
        while !self.is_at_line_end() {
            let kind = self.peek_kind();
            if kind == T::RBrace || ends_block(kind) {
                return;
            }
            self.next();
            if matches!(kind, T::Comma | T::Semicolon) {
                return;
            }
        }
    }

    fn table(&mut self) -> Parsed {
        let open = self.next();
        let mut fields = List::default();
        while self.peek_kind() != T::RBrace && !ends_block(self.peek_kind()) {
            let first = self.peek();
            fields.items.push(self.table_field()?);
            let separator = self.peek();
            let kind = self.peek_kind();
            if separator == first {
                self.next();
            }
            if matches!(kind, T::Comma | T::Semicolon) {
                fields.separators.push(self.next());
            } else if kind != T::RBrace {
                self.report(separator, "expected ',' or '}' in a table constructor");
                self.skip_field();
            }
        }
        let close = self.expect(T::RBrace, "expected '}'");
        Ok(self.add(Kind::Table { open, fields, close }))
    }

    fn table_field(&mut self) -> Parsed {
        if let Some(open) = self.accept(T::LBracket) {
            let key = self.expression()?;
            let close = self.expect(T::RBracket, "expected ']'");
            let equal = self.expect(T::Equal, "expected '=' after an indexed key");
            let value = self.expression()?;
            return Ok(self.add(Kind::IndexedField { open, key, close, equal, value }));
        }
        if self.peek_kind() == T::Name && self.lookahead_kind() == T::Equal {
            let key = self.expect_name("");
            let equal = self.next();
            let value = self.expression()?;
            return Ok(self.add(Kind::NamedField { key, equal, value }));
        }
        let value = self.expression()?;
        Ok(self.add(Kind::PositionalField { value }))
    }
}
