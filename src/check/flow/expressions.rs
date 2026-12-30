//! The types of expressions.
use super::calls::is_function;
use crate::check::{Checker, Code};
use crate::check::place::Place;
use crate::check::program::constant;
use crate::check::state::{Branches, Dead, State};
use crate::check::types::{Pack, Type, key_text};
use crate::literal::Key;
use crate::parser::{BindingId, Edit, Kind, NodeId, Op, Tree};
use crate::types::docs::InlineCast;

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
        self.reads_fit(from, to)
            || self.reads_fit(to, from)
            || self.reads_fit(&self.non_nil(from), to)
            || self.reads_fit(&self.non_nil(to), from)
            // Later code may still fill in a table whose type nothing states.
            || from.open_shape().is_some() && self.overlap(from, to)
    }

    pub(super) fn cast_mismatch(&self, from: &Type, to: &Type) -> String {
        format!("cannot cast `{}` to `{}`", self.show(from), self.show(to))
    }

    fn check_cast(&self, node: NodeId, from: &Type, to: &Type, cast: &InlineCast, is_only: bool) {
        let file = self.current();
        if self.is_same(from, to) {
            let span = file.docs.comments[cast.comment].span;
            let fix = || Some(vec![Edit { start: span.start, end: span.end, text: b" ".to_vec() }]);
            let message = || format!("the value already has the type `{}`", self.show(to));
            return self.report_at(file.tree().span(node), Code::RedundantCast, message, fix);
        }
        if !self.may_cast(from, to) {
            return self.report(node, Code::CastTypeMismatch, || self.cast_mismatch(from, to));
        }
        let fix = || self.check_after(node, to, cast).filter(|_| is_only);
        self.check_claim(file.tree().span(node), from, to, fix);
    }

    /// The cast that follows `node`.
    fn cast_after(&self, node: NodeId) -> Option<InlineCast> {
        let file = self.current();
        file.docs.casts.get(&(file.tree().span(node).end as usize)).cloned()
    }

    pub(super) fn has_cast(&self, node: NodeId) -> bool {
        let file = self.current();
        file.docs.casts.contains_key(&(file.tree().span(node).end as usize))
    }

    pub(super) fn expr(&self, node: NodeId, want: Option<&Type>) -> Type {
        self.run(node, want, false).0
    }

    /// The type of a condition, and what holds after each of its results.
    pub(super) fn test(&self, node: NodeId, want: Option<&Type>) -> (Type, Branches) {
        let (t, branches) = self.run(node, want, true);
        (t, branches.unwrap_or_else(|| self.split(node)))
    }

    /// Runs an expression, which leaves the state as it is after it. When `is_test`, it can also
    /// give what holds after each of its results. Otherwise `split` finds that.
    pub(super) fn run(&self, node: NodeId, want: Option<&Type>, is_test: bool) -> (Type, Option<Branches>) {
        let (t, branches) = self.run_and_cast(node, want, is_test);
        self.frame().values.borrow_mut().insert(node, t.clone());
        (t, branches)
    }

    fn run_and_cast(&self, node: NodeId, want: Option<&Type>, is_test: bool) -> (Type, Option<Branches>) {
        let file = self.current();
        let kind = file.tree().kind(node);
        // A cast is about the last operand before it, so an operator is skipped here and its
        // operand takes the cast.
        let is_operator = matches!(kind, Kind::Binary { .. } | Kind::Unary { .. } | Kind::Conditional { .. });
        let cast = if is_operator { None } else { self.cast_after(node) };
        let cast = cast.map(|cast| (self.resolve(&cast.value, &self.frame().vars), cast));
        let want = want.filter(|_| cast.is_none()).and_then(|want| self.wanted_at(node, want));
        let (result, branches) = self.evaluate(node, want.as_ref(), is_test);
        if want.is_some_and(|want| is_function(file.tree(), node) && self.has_unsolved(&want)) {
            self.learn_from_body(&result);
        }
        let result = self.force(&result);
        let names_value = match kind {
            Kind::Name { .. } => true,
            Kind::Index { op, .. } => matches!(op, Op::Dot | Op::Nav | Op::Bracket | Op::NavBracket),
            _ => false,
        };
        if names_value {
            self.see(node, cast.as_ref().map_or(&result, |(to, _)| to));
        }
        let Some((to, cast)) = cast else { return (result, branches) };
        self.check_cast(node, &result, &to, &cast, true);
        (to, branches)
    }

    /// Every value that an expression gives to a `return`, a call, or a table, as
    /// alternatives. LuaJIT gives those one value of a call after a `?.`.
    pub(super) fn multi(&self, node: NodeId, want: Option<&Type>) -> Vec<Pack> {
        let packs = self.all_values(node, want);
        if !self.current().tree().is_guarded(node) {
            return packs;
        }
        packs.iter().map(|pack| Pack::of(vec![self.value_at(pack, 0)])).collect()
    }

    /// Every value that an expression gives to an assignment or a `for`, as alternatives.
    fn all_values(&self, node: NodeId, want: Option<&Type>) -> Vec<Pack> {
        let file = self.current();
        let cast = self.cast_after(node);
        match file.tree().kind(node) {
            Kind::Call { .. } => {
                let packs = self.call(node, want);
                let Some(cast) = cast else { return packs };
                // A cast says what the first value is, which rules out some alternatives.
                let to = self.resolve(&cast.value, &self.frame().vars);
                // A check gives one value, so it would drop the others.
                let is_only = packs.iter().all(|pack| pack.rest.is_none() && pack.items.len() <= 1);
                self.check_cast(node, &self.at(&packs, 0), &to, &cast, is_only);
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
                self.frame().rest.clone()
            }
            _ => vec![Pack::of(vec![self.expr(node, want)])],
        }
    }

    /// Every value that a list of expressions gives to a `return` or a call. `want` says what
    /// each position wants.
    pub(super) fn values(&self, nodes: &[NodeId], want: impl Fn(usize) -> Option<Type>) -> Vec<Pack> {
        self.list(nodes, want, Self::multi)
    }

    /// Every value that a list of expressions gives to an assignment or a `for`.
    pub(super) fn assigned_values(&self, nodes: &[NodeId], want: impl Fn(usize) -> Option<Type>) -> Vec<Pack> {
        self.list(nodes, want, Self::all_values)
    }

    fn list(
        &self,
        nodes: &[NodeId],
        want: impl Fn(usize) -> Option<Type>,
        read_last: impl Fn(&Self, NodeId, Option<&Type>) -> Vec<Pack>,
    ) -> Vec<Pack> {
        let Some((last, others)) = nodes.split_last() else { return vec![Pack::default()] };
        let first: Vec<Type> =
            others.iter().enumerate().map(|(i, node)| self.expr(*node, want(i).as_ref())).collect();
        let mut packs = read_last(self, *last, want(others.len()).as_ref());
        for pack in &mut packs {
            pack.items.splice(0..0, first.iter().cloned());
        }
        packs
    }

    fn evaluate(&self, node: NodeId, want: Option<&Type>, is_test: bool) -> (Type, Option<Branches>) {
        let file = self.current();
        let tree = file.tree();
        let t = match tree.kind(node) {
            Kind::Paren { expression, .. } => return self.run(*expression, want, is_test),
            Kind::Unary { op: Op::Not, right, .. } => {
                let (value, branches) = if is_test {
                    let (value, Branches { yes, no }) = self.test(*right, None);
                    (value, Some(Branches { yes: no, no: yes }))
                } else {
                    (self.expr(*right, None), None)
                };
                return (self.negated(&value), branches);
            }
            Kind::Binary { left, op, right, .. } if matches!(op, Op::And | Op::Or | Op::Coalesce) => {
                return self.logical(*op, *left, *right, want, is_test);
            }
            Kind::Nil { .. } => self.nil(),
            Kind::String { .. } | Kind::Number { .. } | Kind::Boolean { .. } => {
                constant(tree, node).map_or_else(|| self.any(), |value| self.literal(value))
            }
            Kind::Vararg { .. } => self.at(&self.frame().rest, 0),
            Kind::Name { .. } => {
                self.check_has_value(node);
                self.variable(node)
            }
            Kind::Conditional { condition, consequent, alternate, .. } => {
                let (_, branches) = self.test(*condition, None);
                self.swap_state(branches.yes);
                let yes = self.expr(*consequent, want);
                let after = self.swap_state(branches.no);
                let no = self.expr(*alternate, want);
                let state = self.copy_state();
                self.swap_state(self.join(after, state));
                self.either(&yes, &no)
            }
            Kind::Call { .. } => self.at(&self.call(node, want), 0),
            Kind::Unary { op, right, .. } => self.unary(*op, *right),
            Kind::Binary { left, op, right, .. } => self.binary(*op, *left, *right, want),
            Kind::Index { .. } => self.index_expr(node),
            Kind::Table { .. } => {
                if let Some(want) = want {
                    self.see_wanted(node, want);
                }
                match self.wanted_table(node, want).0 {
                    Some(target) => self.build(node, &target),
                    None => self.make_shape(node),
                }
            }
            Kind::Function { .. } | Kind::Arrow { .. } => {
                let body = tree.function_body(node).expect("a function has a body");
                // The comment above a line is about the first function on it.
                let span = tree.span(node);
                let line = &tree.source[(span.start + 1 - span.column) as usize..span.start as usize];
                let doc = if has_function(line) { None } else { file.doc_at(span.line) };
                self.closure(node, body, doc.filter(|doc| doc.has_signature), want)
            }
            _ => self.any(),
        };
        (t, None)
    }

    /// `declared` when the place may not have a value yet. A declared type without nil says that
    /// each read gives a value, so nil only means that nothing assigned one.
    pub(super) fn if_unset(&self, declared: Type, place: Place) -> Option<Type> {
        let may_lack = self.fact(place).is_some_and(|t| self.has_nil(&t));
        (may_lack && !self.is_sub(&self.nil(), &declared)).then_some(declared)
    }

    pub(super) fn unset(&self, binding: BindingId) -> Option<Type> {
        self.if_unset(self.info(binding).declared?, self.root(binding))
    }

    /// The type of the field `name` of an object that code still has to fill, or None when the
    /// field has a value.
    pub(super) fn unset_field(&self, object: &Type, name: &Key, place: Place) -> Option<Type> {
        object.class()?;
        self.if_unset(self.member_type(object, &self.literal(name.clone()))?, place)
    }

    /// Reports the first read of a place that may not have a value yet.
    fn report_unset(&self, node: NodeId, place: Place, declared: &Type) {
        self.report(node, Code::UseBeforeAssign, || {
            format!("`{}` may not have a value yet, and its type has no nil", self.code(node))
        });
        self.know(place, declared.clone());
    }

    fn check_has_value(&self, node: NodeId) {
        let Some(binding) = self.binding(node) else { return };
        if let Some(declared) = self.unset(binding) {
            self.report_unset(node, self.root(binding), &declared);
        }
    }

    fn variable(&self, node: NodeId) -> Type {
        let file = self.current();
        if let Some(binding) = self.binding(node) {
            let known = self.unset(binding).or_else(|| self.fact(self.root(binding)));
            return known.unwrap_or_else(|| self.binding_type(binding));
        }
        let text = file.tree().node_text(node);
        let name = Key::String(text.to_vec());
        let known = self.fact(self.global_place(&name)).or_else(|| self.global(&String::from_utf8_lossy(text)));
        known.or_else(|| self.added_field(&self.namespace("_G"), &name)).unwrap_or_else(|| self.any())
    }
}

/// Whether a condition has a `not`, as in `if not name or name == ''`. When the type of `name`
/// has no nil, this still guards against a caller without types.
fn tests_for_nil(tree: &Tree, node: NodeId) -> bool {
    match tree.kind(tree.strip(node)) {
        Kind::Unary { op: Op::Not, .. } => true,
        Kind::Binary { left, op: Op::And, right, .. } => tests_for_nil(tree, *left) || tests_for_nil(tree, *right),
        _ => false,
    }
}

/// Whether the word `function` or the arrow of a short function is in a line.
fn has_function(line: &[u8]) -> bool {
    let is_word = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'_';
    line.split(|byte| !is_word(byte)).any(|word| word == b"function") || line.windows(2).any(|pair| pair == b"->")
}

/// Fields
impl Checker {
    /// `t` without nil, which it reports. `what` is what the code does with the value.
    pub(super) fn need(&self, node: NodeId, t: &Type, what: &str) -> Type {
        if t.is_unknown() {
            self.report(node, Code::NeedCheckUnknown, || format!("cannot {what} a value of type `unknown`"));
            self.forgive(node);
            return self.any();
        }
        if !self.has_nil(t) {
            return t.clone();
        }
        self.report(node, Code::NeedCheckNil, || format!("`{}` may be nil", self.code(node)));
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

    pub(super) fn show_key(&self, key: &Type) -> String {
        match key.literal() {
            Some(name) => key_text(name),
            None => format!("[{}]", self.show(key)),
        }
    }

    /// Reports a field that the current file may not use. `node` is the index that names it.
    pub(super) fn check_access(&self, node: NodeId, object: &Type, key: &Type) {
        let Some(name) = key.string_literal() else {
            return;
        };
        if self.is_quiet() || !self.current().is_shipped || self.may_use(object, name) {
            return;
        }
        self.report(node, Code::AccessInvisible, || {
            format!("`{}` is not for this file: a comment makes it private", self.show_key(key))
        });
    }

    /// Reports the alternatives of `object` that raise an error when Lua indexes them. A type
    /// with no other alternative lacks every field, which the read or the write reports.
    pub(super) fn check_object(&self, node: NodeId, object: &Type, key: &Type) {
        if !self.members(object).iter().any(Type::rejects_index) {
            return;
        }
        let rest = self.filter(object, |member| !member.rejects_index());
        if rest.is_never() {
            return;
        }
        let file = self.current();
        let Kind::Index { left, .. } = file.tree().kind(node) else { unreachable!("the node is an index") };
        self.report(node, Code::UndefinedField, || {
            let (code, bad) = (self.code(*left), self.show(&self.filter(object, Type::rejects_index)));
            format!("`{code}` may be `{bad}`, which has no field `{}`", self.show_key(key))
        });
        if let Some(place) = self.place(*left) {
            self.know(place, rest);
        }
    }

    /// Reports a read of a field that this file may not use, or that nobody should.
    pub(super) fn check_read(&self, node: NodeId, object: &Type, key: &Type) {
        self.check_object(node, object, key);
        self.check_access(node, object, key);
        let Some(name) = key.string_literal() else {
            return;
        };
        if self.is_quiet() || !self.current().is_own {
            return;
        }
        let Some(why) = self.deprecation(object, name) else {
            return;
        };
        self.report(node, Code::Deprecated, || {
            let why = if why.is_empty() { why } else { format!(": {why}") };
            format!("`{}` is deprecated{why}", self.show_key(key))
        });
    }

    pub(super) fn read_member(&self, node: NodeId, t: &Type, key: &Type) -> Type {
        if t.is_never() || t.is_any() {
            return t.clone();
        }
        let Some((found, is_indexed)) = self.member(t, key) else {
            if t.shape().is_none() || key.literal().is_some() {
                self.report(node, Code::UndefinedField, || {
                    format!("`{}` has no field `{}`", self.show(t), self.show_key(key))
                });
            }
            return self.any();
        };
        if is_indexed && !found.is_any() { self.optional(&found) } else { found }
    }

    /// The key that an index names, and whether it can be nil. `read` gives the type of a key
    /// that the code computes.
    fn read_key(&self, index: NodeId, read: impl FnOnce(NodeId) -> Type) -> (Type, bool) {
        let file = self.current();
        let tree = file.tree();
        let Kind::Index { op, right, .. } = tree.kind(index) else { unreachable!("the node is an index") };
        if op.names_field() {
            return (self.text_literal(tree.node_text(*right)), false);
        }
        if let Some(value) = constant(tree, *right) {
            return (self.literal(value), false);
        }
        let key = read(*right);
        let key = if key.is_unknown() { self.any() } else { key };
        let rest = self.non_nil(&key);
        (if rest.is_never() { self.any() } else { rest }, self.has_nil(&key))
    }

    /// The type of the key that an index reads. That of a name is a literal.
    pub(super) fn key_of(&self, index: NodeId) -> Type {
        self.read_key(index, |key| self.look(key)).0
    }

    /// Runs one step of a chain such as `a?.b.c`. A nil on the left of a `?.` skips the rest of
    /// the chain, so the steps after it run only where that value is not nil. `skipped` is the
    /// state of the paths that skip.
    pub(super) fn step(&self, node: NodeId, skipped: &mut Option<State>) -> Type {
        let file = self.current();
        let t = match file.tree().kind(node) {
            Kind::Index { .. } if !self.has_cast(node) => self.index_step(node, skipped),
            Kind::Call { .. } if !self.has_cast(node) => self.at(&self.call_step(node, None, skipped), 0),
            _ => return self.expr(node, None),
        };
        let t = self.force(&t);
        self.frame().values.borrow_mut().insert(node, t.clone());
        t
    }

    /// What is left of `t`, the value of `node`, after the `?.` that follows it.
    pub(super) fn skip_nil(&self, node: NodeId, t: &Type, skipped: &mut Option<State>) -> Type {
        if !self.has_nil(t) {
            return t.clone();
        }
        let state = self.copy_state();
        *skipped = Some(match skipped.take() {
            Some(before) => self.join(before, state),
            None => state,
        });
        self.narrow_place(node, false, |t| self.non_nil(t));
        self.non_nil(t)
    }

    /// Joins the paths that skipped a part of a chain, and says whether there are any.
    pub(super) fn end_chain(&self, skipped: Option<State>) -> bool {
        let Some(skipped) = skipped else { return false };
        self.swap_state(self.join(self.copy_state(), skipped));
        true
    }

    fn read_index(&self, node: NodeId, base: &Type, key: &Type, has_nil_key: bool) -> Type {
        let fact = self.place(node).and_then(|place| self.fact(place));
        // Reading with a nil key is allowed, and gives nil.
        let can_lack = has_nil_key && fact.is_none();
        self.optional_if(fact.unwrap_or_else(|| self.read_member(node, base, key)), can_lack)
    }

    fn index_expr(&self, node: NodeId) -> Type {
        let mut skipped = None;
        let t = self.index_step(node, &mut skipped);
        self.optional_if(t, self.end_chain(skipped))
    }

    fn index_step(&self, node: NodeId, skipped: &mut Option<State>) -> Type {
        let file = self.current();
        let Kind::Index { left, op, .. } = file.tree().kind(node) else { unreachable!("the node is an index") };
        let base = self.step(*left, skipped);
        self.see(*left, &base);
        let base = if op.is_guarded() {
            self.skip_nil(*left, &base, skipped)
        } else {
            self.need(*left, &base, "index")
        };
        let (key, has_nil_key) = self.read_key(node, |key| self.expr(key, None));
        self.check_read(node, &base, &key);
        let mut result = self.read_index(node, &base, &key, has_nil_key);
        if let (Some(name), Some(place)) = (key.literal(), self.place(node))
            && let Some(declared) = self.unset_field(&base, name, place)
        {
            self.report_unset(node, place, &declared);
            result = declared;
        }
        match key.literal() {
            None => self.record_all(node, &base),
            Some(_) => self.record_read(node, &result),
        }
        result
    }

    /// The type of an expression that ran, as far as the code knows it now. A variable or a
    /// field can have a smaller type than when it ran, because a test came after it. A part of
    /// an assignment's target did not run yet, so it runs here, without a trace.
    pub(super) fn look(&self, node: NodeId) -> Type {
        let file = self.current();
        let tree = file.tree();
        let t = match tree.kind(node) {
            _ if self.has_cast(node) => None,
            Kind::Paren { expression, .. } => return self.look(*expression),
            Kind::Name { .. } => Some(self.variable(node)),
            Kind::Index { .. } => {
                let (t, can_skip) = self.look_step(node);
                Some(self.optional_if(t, can_skip))
            }
            _ => None,
        };
        if let Some(t) = t {
            return self.force(&t);
        }
        let known = self.frame().values.borrow().get(&node).cloned();
        known.unwrap_or_else(|| {
            let before = self.copy_state();
            let t = self.quietly(|| self.expr(node, None));
            self.swap_state(before);
            t
        })
    }

    /// The type of one step of a chain where nothing skipped it, and whether a nil before a
    /// `?.` can skip it.
    pub(super) fn look_step(&self, node: NodeId) -> (Type, bool) {
        let file = self.current();
        let (left, is_guarded) = match file.tree().kind(node) {
            _ if self.has_cast(node) => return (self.look(node), false),
            Kind::Index { left, op, .. } => (*left, op.is_guarded()),
            Kind::Call { left, op, .. } => (*left, op.is_some_and(Op::is_guarded)),
            _ => return (self.look(node), false),
        };
        let (base, can_skip) = self.look_step(left);
        let can_skip = can_skip || is_guarded && self.has_nil(&base);
        if matches!(file.tree().kind(node), Kind::Call { .. }) {
            return (self.look(node), can_skip);
        }
        let rest = self.non_nil(&base);
        let base = if base.is_unknown() || rest.is_never() { self.any() } else { rest };
        let (key, has_nil_key) = self.read_key(node, |key| self.look(key));
        (self.quietly(|| self.read_index(node, &base, &key, has_nil_key)), can_skip)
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
        self.report(node, Code::OperandTypeMismatch, || {
            format!("cannot {what} a value of type `{}`", self.show(&t))
        });
        self.any()
    }

    fn negated(&self, value: &Type) -> Type {
        let basic = self.basic();
        if self.truthy(value).is_never() {
            return basic.yes.clone();
        }
        if self.falsy(value).is_never() { basic.no.clone() } else { basic.boolean.clone() }
    }

    fn unary(&self, op: Op, right: NodeId) -> Type {
        let basic = self.basic();
        let value = self.expr(right, None);
        if op == Op::Length {
            let value = self.need(right, &value, "take the length of");
            let fits = self.is_sub(&value, &basic.string)
                || self.is_sub(&self.writable(&value), &basic.table)
                || value.is_any()
                || value.is_var();
            if !fits {
                self.report(right, Code::OperandTypeMismatch, || {
                    format!("cannot take the length of `{}`", self.show(&value))
                });
            }
            return self.integer();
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
            Op::And | Op::Or | Op::Coalesce => self.logical(op, left, right, want, false).0,
            Op::Equal | Op::NotEqual => {
                let (a, b) = (self.expr(left, None), self.expr(right, None));
                // A test for nil can guard against an older Neovim, or a caller without types.
                if !a.is_nil() && !b.is_nil() && !self.overlap(&a, &b) {
                    self.report(left, Code::NeverEqual, || {
                        format!("`{}` and `{}` are never equal", self.show(&a), self.show(&b))
                    });
                }
                basic.boolean.clone()
            }
            Op::Concat => {
                self.concatenate(left, &self.expr(left, None));
                let file = self.current();
                let mut last = right;
                while let Kind::Binary { left, op: Op::Concat, right, .. } = file.tree().kind(last) {
                    self.concatenate(*left, &self.expr(*left, None));
                    last = *right;
                }
                self.concatenate(last, &self.expr(last, None));
                basic.string.clone()
            }
            Op::Less | Op::LessEqual | Op::Greater | Op::GreaterEqual => {
                let (a, b) = (self.expr(left, None), self.expr(right, None));
                self.check_order(left, right, &a, &b);
                basic.boolean.clone()
            }
            _ => self.arithmetic(op, left, &self.expr(left, None), right),
        }
    }

    /// What `target += value` gives. It runs only where nothing skips the target.
    pub(super) fn compound(&self, op: Op, target: NodeId, value: NodeId) -> Type {
        let old = self.step(target, &mut None);
        if op != Op::Concat {
            return self.arithmetic(op, target, &old, value);
        }
        self.concatenate(target, &old);
        self.concatenate(value, &self.expr(value, None));
        self.basic().string.clone()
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
            self.report(right, Code::OperandTypeMismatch, || {
                format!("cannot compare `{}` with `{}`", self.show(&a), self.show(&b))
            });
        }
    }

    fn concatenate(&self, part: NodeId, t: &Type) {
        if self.overloaded(t, "concat").is_none() {
            self.operand(part, t, &self.basic().text, "concatenate");
        }
    }

    fn arithmetic(&self, op: Op, left: NodeId, a: &Type, right: NodeId) -> Type {
        let basic = self.basic();
        let b = self.expr(right, None);
        let name = arithmetic_name(op);
        if let Some(custom) = name.and_then(|name| self.overloaded(a, name).or_else(|| self.overloaded(&b, name))) {
            return custom;
        }
        let a = self.operand(left, a, &basic.number, "do arithmetic on");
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

    fn logical(
        &self,
        op: Op,
        left: NodeId,
        right: NodeId,
        want: Option<&Type>,
        is_test: bool,
    ) -> (Type, Option<Branches>) {
        let file = self.current();
        let tree = file.tree();
        // `decided` holds when the first operand is the result, and `goes_on` when the second is.
        let (first, decided, goes_on) = match op {
            Op::Coalesce => {
                let first = self.expr(left, want);
                let decided = self.copy_state();
                self.narrow_place(left, false, |_| self.nil());
                (first, decided, self.copy_state())
            }
            Op::And => {
                let (first, branches) = self.test(left, None);
                (first, branches.no, branches.yes)
            }
            _ => {
                let (first, branches) = self.test(left, want);
                (first, branches.yes, branches.no)
            }
        };
        if op == Op::Or && !first.is_never() && self.truthy(&first).is_never() && !tests_for_nil(tree, left) {
            self.report(left, Code::NeverTrue, || {
                format!("this is always `{}`, so the `or` always gives its right side", self.show(&first))
            });
        }
        let is_skipped = goes_on.dead.is_some();
        self.swap_state(goes_on);
        let mut wanted = want.cloned();
        if wanted.is_none() && op != Op::And {
            let others = self.filter(&first, |member| !member.is_nil() && member.open_shape().is_none());
            // The `{}` in `(value or {}).name` only stands for a missing value.
            let is_empty = matches!(tree.kind(tree.strip(right)), Kind::Table { fields, .. } if fields.items.is_empty());
            wanted = (!others.is_never() && (!is_empty || self.fits_empty(&others))).then_some(others);
        }
        let (second, branches) = if is_test && op != Op::Coalesce {
            let (second, branches) = self.test(right, wanted.as_ref());
            (second, Some(branches))
        } else {
            (self.expr(right, wanted.as_ref()), None)
        };
        // An operand that never returns, as in `x or error()`, leaves only the paths where the
        // first operand decided.
        let is_reached = !is_skipped && !second.is_never();
        let after = if is_reached { self.copy_state() } else { State::dead(Dead::Stopped) };
        self.swap_state(self.join(decided.clone(), after.clone()));
        let branches = branches.map(|Branches { yes, no }| {
            let (yes, no) = if is_reached { (yes, no) } else { (after.clone(), after) };
            if op == Op::And {
                Branches { yes, no: self.join(decided, no) }
            } else {
                Branches { yes: self.join(decided, yes), no }
            }
        });
        let t = match op {
            Op::And if first.is_any() => self.union(vec![self.nil(), self.basic().no.clone(), second]),
            Op::And => self.union(vec![self.falsy(&first), second]),
            Op::Coalesce => self.union(vec![self.non_nil(&first), second]),
            _ if first.is_unknown() => first,
            _ => self.union(vec![self.truthy(&first), second]),
        };
        (t, branches)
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
