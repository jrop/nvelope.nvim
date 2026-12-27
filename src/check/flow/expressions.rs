//! The types of expressions.
use crate::check::Checker;
use crate::check::place::Place;
use crate::check::program::constant;
use crate::check::relate::Lookup;
use crate::check::types::{Pack, Type, key_text};
use crate::literal::Key;
use crate::parser::{Edit, Kind, NodeId, Op};
use crate::types::syntax;

/// What a class calls the operator, as in `@operator add` and `__add`.
fn arithmetic_name(op: Op) -> Option<&'static str> {
    Some(match op {
        Op::Add => "add",
        Op::Subtract => "sub",
        Op::Multiply => "mul",
        Op::Divide => "div",
        Op::Modulo => "mod",
        Op::Power => "pow",
        _ => return None,
    })
}

fn fold(op: Op, a: f64, b: f64) -> Option<f64> {
    let value = match op {
        Op::Add => a + b,
        Op::Subtract => a - b,
        Op::Multiply => a * b,
        Op::Divide => a / b,
        Op::Modulo => a - (a / b).floor() * b,
        Op::Power => a.powf(b),
        _ => return None,
    };
    value.is_finite().then_some(value)
}

/// Casts and values
impl Checker {
    /// Whether a cast from one type to another says more or less about the same value.
    pub(super) fn may_cast(&self, from: &Type, to: &Type) -> bool {
        if from.is_var() {
            return from.bound().is_none_or(|bound| self.may_cast(&bound, to));
        }
        self.is_sub(from, to)
            || self.is_sub(to, from)
            || self.is_sub(&self.non_nil(from), to)
            || self.is_sub(&self.non_nil(to), from)
            // Later code may still fill in a table whose type nothing states.
            || from.open_shape().is_some() && self.overlap(from, to)
    }

    pub(super) fn cast_mismatch(&self, from: &Type, to: &Type) -> String {
        format!("cannot cast `{}` to `{}`", self.show(from), self.show(to))
    }

    fn check_cast(&self, node: NodeId, from: &Type, to: &Type, comment: usize) {
        let file = self.current();
        if from == to {
            let span = file.docs.comments[comment].span;
            let fix = || Some(vec![Edit { start: span.start, end: span.end, text: b" ".to_vec() }]);
            let message = || format!("the value already has the type `{}`", self.show(to));
            return self.report_at(file.tree().span(node), "redundant-cast", message, fix);
        }
        if !self.may_cast(from, to) {
            self.report(node, "cast-type-mismatch", || self.cast_mismatch(from, to));
        }
    }

    /// The type and the comment of the cast that follows `node`.
    fn cast_after(&self, node: NodeId) -> Option<(syntax::Type, usize)> {
        let file = self.current();
        let cast = file.docs.casts.get(&(file.tree().span(node).end as usize))?;
        Some((cast.value.clone(), cast.comment))
    }

    pub(super) fn has_cast(&self, node: NodeId) -> bool {
        let file = self.current();
        file.docs.casts.contains_key(&(file.tree().span(node).end as usize))
    }

    pub(super) fn expr(&self, node: NodeId, want: Option<&Type>) -> Type {
        let file = self.current();
        let kind = file.tree().kind(node);
        // A cast is about the last operand before it, so an operator is skipped here and its
        // operand takes the cast.
        let is_operator = matches!(kind, Kind::Binary { .. } | Kind::Unary { .. } | Kind::Conditional { .. });
        let cast = if is_operator { None } else { self.cast_after(node) };
        let cast = cast.map(|(to, comment)| (self.resolve(&to, &self.frame().vars), comment));
        let want = if cast.is_some() { None } else { want };
        let result = self.force(&self.evaluate(node, want));
        let names_value = match kind {
            Kind::Name { .. } => true,
            Kind::Index { op, .. } => matches!(op, Op::Dot | Op::Nav | Op::Bracket | Op::NavBracket),
            _ => false,
        };
        if names_value {
            self.see(node, cast.as_ref().map_or(&result, |(to, _)| to));
        }
        let Some((to, comment)) = cast else { return result };
        self.check_cast(node, &result, &to, comment);
        to
    }

    /// Every value that an expression gives, as alternatives.
    pub(super) fn multi(&self, node: NodeId, want: Option<&Type>) -> Vec<Pack> {
        let file = self.current();
        let cast = self.cast_after(node);
        match file.tree().kind(node) {
            Kind::Call { .. } => {
                let packs = self.call(node, want);
                let Some((to, comment)) = cast else { return packs };
                // A cast says what the first value is, which rules out some alternatives.
                let to = self.resolve(&to, &self.frame().vars);
                self.check_cast(node, &self.at(&packs, 0), &to, comment);
                let mut out = Vec::new();
                for mut pack in packs {
                    if self.overlap(&self.value_at(&pack, 0), &to) {
                        pack.items = std::iter::once(to.clone()).chain(pack.items.into_iter().skip(1)).collect();
                        out.push(pack);
                    }
                }
                if out.is_empty() { vec![Pack::of(vec![to])] } else { out }
            }
            Kind::Vararg { .. } if cast.is_none() => {
                vec![Pack::open(self.frame().vararg.clone().unwrap_or_else(|| self.any()))]
            }
            _ => vec![Pack::of(vec![self.expr(node, want)])],
        }
    }

    /// Every value that a list of expressions gives. `want` says what each position wants.
    pub(super) fn values(&self, nodes: &[NodeId], want: impl Fn(usize) -> Option<Type>) -> Vec<Pack> {
        let Some((last, others)) = nodes.split_last() else { return vec![Pack::default()] };
        let first: Vec<Type> =
            others.iter().enumerate().map(|(i, node)| self.expr(*node, want(i).as_ref())).collect();
        let mut packs = self.multi(*last, want(others.len()).as_ref());
        for pack in &mut packs {
            pack.items.splice(0..0, first.iter().cloned());
        }
        packs
    }

    fn evaluate(&self, node: NodeId, want: Option<&Type>) -> Type {
        let file = self.current();
        let tree = file.tree();
        match tree.kind(node) {
            Kind::Nil { .. } => self.nil(),
            Kind::String { .. } | Kind::Number { .. } | Kind::Boolean { .. } => {
                constant(tree, node).map_or_else(|| self.any(), |value| self.literal(value))
            }
            Kind::Vararg { .. } => {
                self.frame().vararg.as_ref().map_or_else(|| self.any(), |vararg| self.optional(vararg))
            }
            Kind::Paren { expression, .. } => self.expr(*expression, want),
            Kind::Name { .. } => self.variable(node),
            Kind::Conditional { condition, consequent, alternate, .. } => {
                self.expr(*condition, None);
                let before = self.copy_state();
                self.narrow(*condition, true);
                let yes = self.expr(*consequent, want);
                let after = self.swap_state(before);
                self.narrow(*condition, false);
                let no = self.expr(*alternate, want);
                let state = self.copy_state();
                self.swap_state(self.join(after, state));
                self.either(&yes, &no)
            }
            Kind::Call { .. } => self.at(&self.call(node, want), 0),
            Kind::Unary { op, right, .. } => self.unary(*op, *right),
            Kind::Binary { left, op, right, .. } => self.binary(*op, *left, *right, want),
            Kind::Index { .. } => self.index_expr(node),
            Kind::Table { .. } => match self.wanted_table(node, want).0 {
                Some(target) => self.build(node, &target),
                None => self.make_shape(node),
            },
            Kind::Function { body, .. } => {
                // The comment above a line is about the first function on it.
                let span = tree.span(node);
                let line = &tree.source[(span.start + 1 - span.column) as usize..span.start as usize];
                let doc = if has_function(line) { None } else { file.doc_at(span.line) };
                self.closure(node, *body, doc.filter(|doc| doc.has_signature), want)
            }
            Kind::Arrow { .. } => self.closure(node, node, None, want),
            _ => self.any(),
        }
    }

    fn variable(&self, node: NodeId) -> Type {
        let file = self.current();
        if let Some(binding) = self.binding(node) {
            return self.fact(self.root(binding)).unwrap_or_else(|| self.binding_type(binding));
        }
        let name = file.tree().node_text(node);
        let known = self.fact(self.global_place(name));
        known.or_else(|| self.global(&String::from_utf8_lossy(name))).unwrap_or_else(|| self.any())
    }
}

/// Whether the word `function` is in a line.
fn has_function(line: &[u8]) -> bool {
    let is_word = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'_';
    line.split(|byte| !is_word(byte)).any(|word| word == b"function")
}

/// Fields
impl Checker {
    /// `t` without nil, which it reports. `what` is what the code does with the value.
    pub(super) fn need(&self, node: NodeId, t: &Type, what: &str) -> Type {
        if t.is_unknown() {
            self.report(node, "need-check-unknown", || format!("cannot {what} a value of type `unknown`"));
            self.forgive(node);
            return self.any();
        }
        if !self.has_nil(t) {
            return t.clone();
        }
        self.report(node, "need-check-nil", || format!("`{}` may be nil", self.code(node)));
        let rest = self.non_nil(t);
        if let Some(place) = self.place(node) {
            self.know(place, rest.clone());
        }
        if rest.is_never() { self.any() } else { rest }
    }

    /// Reports an untyped variable once, not at each use.
    pub(super) fn forgive(&self, node: NodeId) {
        if let Some(place) = self.place(node) {
            self.know(place, self.any());
        }
    }

    /// The code of `node` on one line, without its middle when it is long.
    fn code(&self, node: NodeId) -> String {
        let file = self.current();
        let is_space = |byte: &u8| byte.is_ascii_whitespace() || *byte == 11;
        let mut text: Vec<u8> = Vec::new();
        for byte in file.tree().node_text(node) {
            if !is_space(byte) {
                text.push(*byte);
            } else if text.last() != Some(&b' ') {
                text.push(b' ');
            }
        }
        if text.len() > 48 {
            text = [&text[..20], b"...", &text[text.len() - 24..]].concat();
        }
        String::from_utf8_lossy(&text).into_owned()
    }

    pub(super) fn show_key(&self, key: &Lookup) -> String {
        match key {
            Lookup::Name(name) => key_text(name),
            Lookup::Type(key) => format!("[{}]", self.show(key)),
        }
    }

    /// Reports a field that the current file may not use. `node` is the index that names it.
    pub(super) fn check_access(&self, node: NodeId, object: &Type, key: &Lookup) {
        let Lookup::Name(Key::String(name)) = key else {
            return;
        };
        if self.is_quiet() || !self.current().is_shipped || self.may_use(object, name) {
            return;
        }
        self.report(node, "access-invisible", || {
            format!("`{}` is not for this file: a comment makes it private", self.show_key(key))
        });
    }

    /// Reports a read of a field that this file may not use, or that nobody should.
    pub(super) fn check_read(&self, node: NodeId, object: &Type, key: &Lookup) {
        self.check_access(node, object, key);
        let Lookup::Name(Key::String(name)) = key else {
            return;
        };
        if self.is_quiet() || !self.current().is_own {
            return;
        }
        let Some(why) = self.deprecation(object, name) else {
            return;
        };
        self.report(node, "deprecated", || {
            let why = if why.is_empty() { why } else { format!(": {why}") };
            format!("`{}` is deprecated{why}", self.show_key(key))
        });
    }

    pub(super) fn read_member(&self, node: NodeId, t: &Type, key: &Lookup) -> Type {
        if t.is_never() || t.is_any() {
            return t.clone();
        }
        let Some((found, is_indexed)) = self.member(t, key) else {
            if t.shape().is_none() || matches!(key, Lookup::Name(_)) {
                self.report(node, "undefined-field", || {
                    format!("`{}` has no field `{}`", self.show(t), self.show_key(key))
                });
            }
            return self.any();
        };
        if is_indexed && !found.is_any() { self.optional(&found) } else { found }
    }

    fn index_expr(&self, node: NodeId) -> Type {
        let file = self.current();
        let tree = file.tree();
        let Kind::Index { left, op, right, .. } = tree.kind(node) else { unreachable!("the node is an index") };
        let mut base = self.expr(*left, None);
        self.see(*left, &base);
        let is_optional = matches!(op, Op::Nav | Op::NavBracket) && self.has_nil(&base);
        base = if is_optional { self.non_nil(&base) } else { self.need(*left, &base, "index") };
        let mut has_nil_key = false;
        let key = if op.names_field() {
            Lookup::Name(Key::String(tree.node_text(*right).to_vec()))
        } else if let Some(value) = constant(tree, *right) {
            Lookup::Name(value)
        } else {
            let read = self.expr(*right, None);
            let read = if read.is_unknown() { self.any() } else { read };
            // Reading with a nil key is allowed, and gives nil.
            has_nil_key = self.has_nil(&read);
            let read = self.non_nil(&read);
            Lookup::Type(if read.is_never() { self.any() } else { read })
        };
        self.check_read(node, &base, &key);
        let fact = self.place(node).and_then(|place| self.fact(place));
        has_nil_key &= fact.is_none();
        let result = fact.unwrap_or_else(|| self.read_member(node, &base, &key));
        match &key {
            Lookup::Type(key) if key.literal().is_none() => self.record_all(node, &base),
            _ => self.record_read(node, &result),
        }
        self.optional_if(result, is_optional || has_nil_key)
    }
}

/// Operators
impl Checker {
    /// What an operator gives for a class that defines it.
    fn overloaded(&self, t: &Type, operator: &str) -> Option<Type> {
        self.members(t).iter().find_map(|member| {
            let class = member.class()?;
            if let Some(result) = self.class_operator(class, operator) {
                return Some(self.subst(&result, &self.class_map(member)));
            }
            let method = self.class_field(class, &Key::String(format!("__{operator}").into()))?;
            method.ty.is_fn().then(|| self.at(&self.returns(&method.ty), 0))
        })
    }

    pub(super) fn operand(&self, node: NodeId, t: &Type, wanted: &Type, what: &str) -> Type {
        if t.is_any() || t.is_never() {
            return t.clone();
        }
        let t = self.need(node, t, what);
        if self.is_sub(&t, wanted) {
            return t;
        }
        self.report(node, "operand-type-mismatch", || {
            format!("cannot {what} a value of type `{}`", self.show(&t))
        });
        self.any()
    }

    fn unary(&self, op: Op, right: NodeId) -> Type {
        let basic = self.basic();
        let value = self.expr(right, None);
        match op {
            Op::Not if self.truthy(&value).is_never() => return basic.yes.clone(),
            Op::Not if self.falsy(&value).is_never() => return basic.no.clone(),
            Op::Not => return basic.boolean.clone(),
            Op::Length => {
                let value = self.need(right, &value, "take the length of");
                let fits = self.is_sub(&value, &basic.string)
                    || self.is_sub(&self.writable(&value), &basic.table)
                    || value.is_any()
                    || value.is_var();
                if !fits {
                    self.report(right, "operand-type-mismatch", || {
                        format!("cannot take the length of `{}`", self.show(&value))
                    });
                }
                return self.integer();
            }
            _ => {}
        }
        if let Some(custom) = self.overloaded(&value, "unm") {
            return custom;
        }
        let value = self.operand(right, &value, &basic.number, "negate");
        match value.literal() {
            Some(Key::Number(number)) if op == Op::Subtract => self.literal(Key::Number(-number)),
            _ if value.is_any() => value,
            _ if self.is_sub(&value, &basic.integer) => self.integer(),
            _ => basic.number.clone(),
        }
    }

    pub(super) fn binary(&self, op: Op, left: NodeId, right: NodeId, want: Option<&Type>) -> Type {
        let basic = self.basic();
        match op {
            Op::And | Op::Or | Op::Coalesce => self.logical(op, left, right, want),
            Op::Equal | Op::NotEqual => {
                let (a, b) = (self.expr(left, None), self.expr(right, None));
                // A test for nil can guard against an older Neovim, or a caller without types.
                if !a.is_nil() && !b.is_nil() && !self.overlap(&a, &b) {
                    self.report(left, "never-equal", || {
                        format!("`{}` and `{}` are never equal", self.show(&a), self.show(&b))
                    });
                }
                basic.boolean.clone()
            }
            Op::Concat => {
                self.concatenate(left);
                let file = self.current();
                let mut last = right;
                while let Kind::Binary { left, op: Op::Concat, right, .. } = file.tree().kind(last) {
                    self.concatenate(*left);
                    last = *right;
                }
                self.concatenate(last);
                basic.string.clone()
            }
            Op::Less | Op::LessEqual | Op::Greater | Op::GreaterEqual => {
                let (a, b) = (self.expr(left, None), self.expr(right, None));
                self.check_order(left, right, &a, &b);
                basic.boolean.clone()
            }
            _ => self.arithmetic(op, left, right),
        }
    }

    /// Lua only orders two numbers, or two strings.
    pub(super) fn check_order(&self, left: NodeId, right: NodeId, a: &Type, b: &Type) {
        if ["lt", "le"].iter().any(|operator| self.overloaded(a, operator).is_some()) {
            return;
        }
        let basic = self.basic();
        let a = self.operand(left, a, &basic.text, "compare");
        let b = self.operand(right, b, &basic.text, "compare");
        let both_are = |kind: &Type| self.is_sub(&a, kind) && self.is_sub(&b, kind);
        if !both_are(&basic.number) && !both_are(&basic.string) && !(a.is_var() && a == b) {
            self.report(right, "operand-type-mismatch", || {
                format!("cannot compare `{}` with `{}`", self.show(&a), self.show(&b))
            });
        }
    }

    fn concatenate(&self, part: NodeId) {
        let t = self.expr(part, None);
        if self.overloaded(&t, "concat").is_none() {
            self.operand(part, &t, &self.basic().text, "concatenate");
        }
    }

    fn arithmetic(&self, op: Op, left: NodeId, right: NodeId) -> Type {
        let basic = self.basic();
        let (a, b) = (self.expr(left, None), self.expr(right, None));
        let name = arithmetic_name(op);
        if let Some(custom) = name.and_then(|name| self.overloaded(&a, name).or_else(|| self.overloaded(&b, name))) {
            return custom;
        }
        let a = self.operand(left, &a, &basic.number, "do arithmetic on");
        let b = self.operand(right, &b, &basic.number, "do arithmetic on");
        if name.is_none() {
            return self.integer();
        }
        if a.is_any() || b.is_any() {
            return if a.is_number() || b.is_number() { basic.number.clone() } else { self.any() };
        }
        if let (Some(Key::Number(a)), Some(Key::Number(b))) = (a.literal(), b.literal())
            && let Some(value) = fold(op, *a, *b)
        {
            return self.literal(Key::Number(value));
        }
        let is_whole = self.is_sub(&a, &basic.integer) && self.is_sub(&b, &basic.integer);
        if is_whole && !matches!(op, Op::Divide | Op::Power) { self.integer() } else { basic.number.clone() }
    }

    fn logical(&self, op: Op, left: NodeId, right: NodeId, want: Option<&Type>) -> Type {
        let file = self.current();
        let tree = file.tree();
        let first = self.expr(left, want.filter(|_| op != Op::And));
        let before = self.copy_state();
        if op == Op::Coalesce {
            self.narrow_place(left, false, |_| self.nil());
        } else {
            self.narrow(left, op == Op::And);
        }
        let is_skipped = self.is_dead();
        let mut wanted = want.cloned();
        if wanted.is_none() && op != Op::And {
            let others = self.filter(&first, |member| !member.is_nil() && member.open_shape().is_none());
            // The `{}` in `(value or {}).name` only stands for a missing value.
            let is_empty = matches!(tree.kind(tree.strip(right)), Kind::Table { fields, .. } if fields.items.is_empty());
            wanted = (!others.is_never() && (!is_empty || self.fits_empty(&others))).then_some(others);
        }
        let second = self.expr(right, wanted.as_ref());
        if is_skipped {
            self.swap_state(before);
        } else if second.is_never() {
            // An operand that never returns, as in `x or error()`, leaves only the paths where
            // the first operand decided.
            self.swap_state(before);
            self.narrow(left, op != Op::And);
        } else {
            let after = self.copy_state();
            self.swap_state(self.join(before, after));
        }
        match op {
            Op::And if first.is_any() => self.union(vec![self.nil(), self.basic().no.clone(), second]),
            Op::And => self.union(vec![self.falsy(&first), second]),
            Op::Coalesce => self.union(vec![self.non_nil(&first), second]),
            _ if first.is_unknown() => first,
            _ => self.union(vec![self.truthy(&first), second]),
        }
    }

    /// Whether `{}` has every field that one of the alternatives needs.
    fn fits_empty(&self, t: &Type) -> bool {
        self.members(t).iter().any(|member| self.is_sub(&self.basic().no_fields, member))
    }
}

/// What an expression reads
impl Checker {
    /// Adds each place that `node` reads to `out`.
    pub(super) fn places_in(&self, node: NodeId, out: &mut Vec<Place>) {
        let file = self.current();
        let node = file.tree().strip(node);
        if let Some(place) = self.place(node) {
            out.push(place);
            return;
        }
        match file.tree().kind(node) {
            Kind::Unary { right, .. } => self.places_in(*right, out),
            Kind::Binary { left, right, .. } | Kind::Index { left, right, .. } => {
                self.places_in(*left, out);
                self.places_in(*right, out);
            }
            Kind::Call { left, arguments, .. } => {
                self.places_in(*left, out);
                arguments.items.iter().for_each(|argument| self.places_in(*argument, out));
            }
            _ => {}
        }
    }

    /// Whether `node` reads from a variable that is `any`. The report about that variable also
    /// covers what comes out of it.
    pub(super) fn comes_from_any(&self, node: NodeId) -> bool {
        let file = self.current();
        let node = file.tree().strip(node);
        match file.tree().kind(node) {
            Kind::Name { .. } => self.binding(node).is_some_and(|binding| {
                self.fact(self.root(binding)).unwrap_or_else(|| self.binding_type(binding)).is_any()
            }),
            Kind::Index { left, .. } => self.comes_from_any(*left),
            Kind::Unary { right, .. } => self.comes_from_any(*right),
            Kind::Binary { left, right, .. } => self.comes_from_any(*left) || self.comes_from_any(*right),
            Kind::Call { left, arguments, .. } => {
                self.comes_from_any(*left) || arguments.items.iter().any(|argument| self.comes_from_any(*argument))
            }
            _ => false,
        }
    }
}
