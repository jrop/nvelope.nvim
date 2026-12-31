//! Calls: which signature fits, what a call gives, and what it may change.
use super::expressions::Spread;
use super::{Call, Coroutine, Fit, Summary};
use crate::check::{Checker, Code};
use crate::check::lua_format::{self, Conversion};
use crate::check::lua_pattern::{self, Capture};
use crate::check::place::Place;
use crate::check::program::File;
use crate::check::relate::Subst;
use crate::check::state::{Change, Dead, Effects, State, Write};
use crate::check::types::{BodyKey, ClassDecl, Closure, Function, Intrinsic, Kind as TypeKind, Pack, Param, Type};
use crate::literal::Key;
use crate::parser::{BindingId, Kind, Next, NodeId, Op, Tree, Visit};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

#[derive(Clone)]
pub(super) struct Argument {
    pub node: NodeId,
    /// None for a literal that waits for its parameter's type.
    pub ty: Option<Type>,
}

/// The arguments of a call.
#[derive(Clone)]
pub(super) struct Arguments {
    pub list: Vec<Argument>,
    /// The type of any further arguments.
    pub rest: Option<Type>,
    /// How many arguments the call has for certain.
    pub certain: usize,
}

/// How many type parameters and fits wait for a solution when a call starts.
#[derive(Clone, Copy)]
struct Start {
    vars: usize,
    fits: usize,
}

/// Where a call is, and what it calls.
#[derive(Clone, Copy)]
pub(super) struct Site {
    pub node: NodeId,
    pub callee: NodeId,
    /// Whether the first argument is the object of a method call.
    pub is_method: bool,
    /// Whether the call has one combination of types for its arguments.
    pub is_only: bool,
}

pub(super) fn is_function(tree: &Tree, node: NodeId) -> bool {
    matches!(tree.kind(tree.strip(node)), Kind::Function { .. } | Kind::Arrow { .. })
}

/// The call `make(...)` in a function that only does `return make(...)`.
fn passing_call(tree: &Tree, body: NodeId) -> Option<NodeId> {
    let value = match tree.kind(body) {
        Kind::FunctionBody { body: code, .. } => match tree.statements(*code) {
            [only] => match tree.kind(*only) {
                Kind::Return { values, .. } => values.items.first().filter(|_| values.items.len() == 1).copied()?,
                _ => return None,
            },
            _ => return None,
        },
        Kind::Arrow { body: value, .. } => *value,
        _ => return None,
    };
    let Kind::Call { arguments, .. } = tree.kind(value) else { return None };
    let passes_rest = matches!(&arguments.items[..], [only] if matches!(tree.kind(*only), Kind::Vararg { .. }));
    passes_rest.then_some(value)
}

/// Whether an argument has a literal that the parameter's type gives its type.
fn waits(tree: &Tree, node: NodeId) -> bool {
    let node = tree.strip(node);
    match tree.kind(node) {
        Kind::Binary { right, op: Op::And, .. } => waits(tree, *right),
        Kind::Binary { left, right, op: Op::Or, .. } => waits(tree, *right) || waits(tree, *left),
        Kind::Table { .. } => true,
        _ => is_function(tree, node),
    }
}

/// What a call runs
impl Checker {
    /// What the body of a function does, or None when nothing can run it now.
    pub(super) fn summary_of(&self, t: &Type) -> Option<Rc<Summary>> {
        let (body, is_running) = {
            let function = t.function()?;
            let closure = function.closure.as_ref()?;
            (closure.body.clone(), closure.is_running.get())
        };
        let known = || body.file.learned.runs.borrow().bodies.get(&body.node);
        if known().is_none() && !is_running && self.flow().nesting.get() < 20 {
            self.run_body(t);
        }
        known()
    }

    /// Whether calling `t` may suspend the coroutine that calls it. In the project's own code,
    /// the body says so as well as a comment.
    pub(in crate::check) fn suspends(&self, t: &Type, seen: &mut HashSet<BodyKey>) -> bool {
        if t.function().is_some_and(|function| function.is_async) {
            return true;
        }
        let Some(body) = t.body().filter(|body| body.file.is_own) else { return false };
        self.summary_of(t);
        self.body_suspends(&body.file, body.node, seen)
    }

    pub(super) fn body_suspends(&self, file: &Rc<File>, body: NodeId, seen: &mut HashSet<BodyKey>) -> bool {
        if !seen.insert((file.id, body)) {
            return false;
        }
        let Some(summary) = file.learned.runs.borrow().bodies.get(&body) else { return false };
        let calls = summary.calls.borrow().clone();
        calls.iter().any(|call| self.call_suspends(call, seen))
    }

    /// A callback suspends its caller only when the function that gets it calls it before it
    /// returns.
    fn call_suspends(&self, call: &Call, seen: &mut HashSet<BodyKey>) -> bool {
        let Some((callback, index)) = &call.callback else { return self.suspends(&call.callee, seen) };
        let is_called = |summary: Rc<Summary>| summary.params.borrow().contains(&(*index as isize));
        self.summary_of(&call.callee).is_some_and(is_called) && self.suspends(callback, seen)
    }

    /// Adds what calling `t` passes to `coroutine.yield` to `out`.
    fn add_yields(&self, t: &Type, seen: &mut HashSet<BodyKey>, out: &mut Vec<Pack>) {
        if t.intrinsic() == Some(Intrinsic::CoroutineYield) {
            return;
        }
        let Some(body) = t.body().filter(|body| body.file.is_own) else {
            if t.function().is_some_and(|function| function.is_async) {
                out.push(Pack::repeating(self.unknown()));
            }
            return;
        };
        if !seen.insert(body.key()) {
            return;
        }
        let Some(summary) = self.summary_of(t) else { return };
        out.extend(summary.yields.borrow().iter().cloned());
        let calls = summary.calls.borrow().clone();
        for call in calls.iter().filter(|call| self.call_suspends(call, &mut HashSet::new())) {
            self.add_yields(call.function(), seen, out);
        }
    }

    /// Adds what calling `t` may do to tables to `out`.
    pub(super) fn effects_of(&self, t: &Type, seen: &mut HashSet<BodyKey>, out: &mut Effects) {
        let Some((behavior, is_library, body)) = t.function().map(|function| {
            (function.behavior.clone(), function.is_library, function.body().cloned())
        }) else {
            out.unknown = true;
            return;
        };
        out.unknown |= behavior.is_some_and(|behavior| behavior.runs_code);
        if is_library || body.as_ref().is_some_and(|body| !body.file.is_own) {
            return;
        }
        let Some(body) = body else {
            out.unknown = true;
            return;
        };
        if !seen.insert(body.key()) {
            return;
        }
        let Some(summary) = self.summary_of(t) else { return };
        let effects = summary.effects.borrow().clone();
        self.add_effects(out, &effects);
        let calls = summary.calls.borrow().clone();
        for call in &calls {
            if out.unknown {
                break;
            }
            self.effects_of(call.function(), seen, out);
        }
    }

    pub(super) fn add_effects(&self, out: &mut Effects, more: &Effects) {
        for (step, Write { value, holds }) in &more.fields {
            let both = match out.fields.get(step) {
                Some(known) => {
                    Write { value: self.either(&known.value, value), holds: self.either(&known.holds, holds) }
                }
                None => Write { value: value.clone(), holds: holds.clone() },
            };
            out.fields.insert(step.clone(), both);
        }
        self.add_tables(&mut out.tables, &more.tables);
        out.unknown |= more.unknown;
        out.shrinks |= more.shrinks;
    }

    fn add_tables(&self, out: &mut BTreeMap<Place, Type>, more: &BTreeMap<Place, Type>) {
        for (table, t) in more {
            let both = out.get(table).map_or_else(|| t.clone(), |known| self.either(known, t));
            out.insert(*table, both);
        }
    }

    /// Forgets what a call may have changed. Without a callee, nothing describes the code that
    /// runs. `is_proven` says whether the call proved something that its own changes can end, and
    /// `left` what the callee leaves in the variables that the current code sees too.
    pub(super) fn after_call(
        &self,
        callee: Option<&Type>,
        arguments: &[Argument],
        is_proven: bool,
        left: &BTreeMap<Place, Type>,
    ) {
        let (file, frame) = (self.current(), self.frame());
        let callee = callee.cloned().unwrap_or_else(|| self.any());
        let types = self.types_of(arguments);
        // The code of a call, such as `extend(Child, Parent)`, can give the table of a class more.
        let writes = |function: &Function| {
            !function.is_library || function.behavior.as_ref().is_some_and(|behavior| !behavior.writes.is_empty())
        };
        if callee.function().is_none_or(|function| writes(&function)) {
            for class in arguments.iter().filter_map(|argument| self.class_table(argument.node)) {
                self.find_next_in(&class, Some(self.any()));
            }
        }
        let mut calls = vec![Call { callee: callee.clone(), callback: None }];
        let callbacks = types.iter().enumerate().filter(|(_, t)| t.body().is_some());
        calls.extend(callbacks.map(|(i, t)| Call { callee: callee.clone(), callback: Some((t.clone(), i)) }));
        frame.summary.calls.borrow_mut().extend(calls.iter().cloned());
        let is_known = |(_, place): &(BindingId, Place)| left.contains_key(place) || self.fact(*place).is_some();
        let captured: Vec<(BindingId, Place)> = self.rewritten().filter(is_known).collect();
        let has_fields = {
            let (state, places) = (frame.state.borrow(), self.places.borrow());
            let forgets_all = |change: &&Change| matches!(change, Change::Did(effects) if effects.unknown);
            let mut known = state.changes().take_while(|change| !forgets_all(change));
            let is_field = |place: &Place| places.step(*place).is_some();
            known.any(|change| match change {
                Change::Holds(place, _) => is_field(place),
                Change::Means(_, condition) => condition.uses.iter().any(is_field),
                _ => false,
            })
        };
        let is_open = |t: &Type| self.members(t).iter().any(|member| member.open_shape().is_some());
        let open = arguments.iter().zip(&types).filter(|(_, t)| is_open(t));
        let open: Vec<Place> = open.filter_map(|(argument, _)| self.place(argument.node)).collect();
        if !is_proven && !has_fields && captured.is_empty() && open.is_empty() {
            return;
        }
        let (mut total, mut seen) = (Effects::default(), HashSet::new());
        for call in &calls {
            self.effects_of(call.function(), &mut seen, &mut total);
        }
        total.unknown |= calls.iter().any(|call| self.call_suspends(call, &mut HashSet::new()));
        let is_unknown = total.unknown;
        // Any table that it gets can be the one that it writes with a computed key.
        if !total.tables.is_empty() {
            let any_table = self.union(total.tables.values().cloned().collect());
            self.add_tables(&mut total.tables, &open.into_iter().map(|table| (table, any_table.clone())).collect());
        }
        self.add_change(Change::Did(Rc::new(total)));
        let writes = |binding: &BindingId| {
            let writes_in = &file.source.usage.writes_in;
            seen.iter().any(|(id, body)| {
                *id == file.id && writes_in.get(body).is_some_and(|written| written.contains(binding))
            })
        };
        for (binding, place) in captured {
            if is_unknown || writes(&binding) {
                let t = self.binding_type(binding);
                let left = left.get(&place).filter(|_| !is_unknown);
                self.give_place(place, left.map_or_else(|| t.clone(), |left| self.narrowed(&t, left)));
            }
        }
    }
}

/// Coroutines
impl Checker {
    /// What a coroutine gives each time that something resumes it: what its body yields, and at
    /// the end what it returns.
    pub(super) fn resumed(&self, body: &Type) -> Vec<Pack> {
        let mut out = Vec::new();
        self.add_yields(body, &mut HashSet::new(), &mut out);
        let ends = |pack: &&Pack| !pack.items.first().is_some_and(Type::is_never);
        out.extend(self.returns(body).iter().filter(ends).cloned());
        self.tidy(out)
    }

    /// Records the values that a call sends to a coroutine.
    pub(super) fn send(&self, body: &Type, sent: &[Type]) {
        let Some(body) = body.body() else { return };
        let Some(coroutine) = body.file.learned.coroutines.borrow().get(&body.node).cloned() else { return };
        let pack = Pack::of(sent.iter().map(|t| self.widen(t)).collect());
        let frame = self.frame();
        let is_maker = coroutine.maker == frame.id;
        coroutine.is_shared.set(coroutine.is_shared.get() || !is_maker);
        if is_maker && frame.depth.get() == 0 && !coroutine.is_started.get() {
            *coroutine.first.borrow_mut() = Some(pack);
        } else {
            coroutine.sent.borrow_mut().push(pack);
        }
        coroutine.is_started.set(true);
    }

    fn own_coroutine(&self) -> Option<Rc<Coroutine>> {
        self.current().learned.coroutines.borrow().get(&self.frame().body?).cloned()
    }

    /// What `coroutine.yield` gives in the body that runs now, or None when code that the
    /// checker does not follow may resume it.
    fn received(&self) -> Option<Vec<Pack>> {
        let coroutine = self.own_coroutine()?;
        let mut out = coroutine.sent.borrow().clone();
        if coroutine.is_shared.get() {
            out.extend(coroutine.first.borrow().clone());
        }
        (!out.is_empty()).then(|| self.tidy(out))
    }

    /// Whether other code can get what a variable holds. A call of it cannot, and neither can a
    /// function that only resumes a thread or reads its status.
    pub(super) fn escapes(&self, binding: BindingId) -> bool {
        let file = self.current();
        let gives_away = |call: &NodeId| {
            let Kind::Call { left, .. } = file.tree().kind(*call) else { return true };
            !matches!(self.intrinsic_of(*left), Some(Intrinsic::CoroutineResume | Intrinsic::CoroutineStatus))
        };
        file.source.usage.given_to.get(&binding).into_iter().flatten().any(gives_away)
            || file.source.usage.escapes.contains(&binding)
    }

    /// Follows the coroutine that a new variable holds, when nothing else can.
    pub(super) fn follow_coroutine(&self, binding: BindingId, value: NodeId, t: &Type) {
        let Some(body) = t.coroutine().and_then(|body| body.body()) else { return };
        let file = self.current();
        let tree = file.tree();
        let Kind::Call { arguments, .. } = tree.kind(tree.strip(value)) else { return };
        let is_made_here = arguments.items.first().is_some_and(|first| is_function(tree, *first));
        if !is_made_here || self.has_writes(binding) || self.escapes(binding) {
            return;
        }
        let mut coroutines = body.file.learned.coroutines.borrow_mut();
        let known = coroutines.get(&body.node);
        let coroutine = Coroutine {
            maker: self.frame().id,
            is_started: Cell::new(false),
            first: RefCell::default(),
            is_shared: Cell::new(known.is_some_and(|known| known.is_shared.get())),
            sent: known.map(|known| known.sent.clone()).unwrap_or_default(),
        };
        coroutines.insert(body.node, Rc::new(coroutine));
    }
}

/// Signatures
impl Checker {
    pub(super) fn arguments(&self, list: &[NodeId]) -> Arguments {
        let file = self.current();
        let tree = file.tree();
        let mut out = Arguments { list: Vec::new(), rest: None, certain: list.len() };
        for (i, node) in list.iter().copied().enumerate() {
            if waits(tree, node) && !self.has_cast(node) {
                out.list.push(Argument { node, ty: None });
                continue;
            }
            if i + 1 < list.len() {
                out.list.push(Argument { node, ty: Some(self.operand_value(node, None)) });
                continue;
            }
            let Spread { items, least, rest } = self.spread(&self.multi(node, None));
            out.list.extend(items.into_iter().map(|t| Argument { node, ty: Some(t) }));
            out.rest = rest;
            if out.rest.is_some() || matches!(tree.kind(node), Kind::Vararg { .. }) {
                out.certain = i + least;
            }
        }
        out
    }

    fn accepts(&self, function: &Function, arguments: &Arguments) -> bool {
        self.ask(|| self.accepts_with(function, arguments, &self.unsolved_copies(&function.tparams)))
    }

    fn accepts_with(&self, function: &Function, arguments: &Arguments, vars: &Subst) -> bool {
        let list = &arguments.list;
        if list.len() > function.params.len() && function.vararg.is_none() {
            return false;
        }
        let file = self.current();
        let tree = file.tree();
        let basic = self.basic();
        (0..function.params.len()).all(|i| {
            let mut want = self.subst(&self.taken_type(function, i), vars);
            let Some(argument) = list.get(i) else {
                return arguments.rest.is_some() || self.has_nil(&want) || want.is_any();
            };
            let literal = tree.strip(argument.node);
            let got = match &argument.ty {
                Some(t) => self.writable(t),
                None if matches!(tree.kind(literal), Kind::Table { .. }) => basic.table.clone(),
                None => basic.function.clone(),
            };
            let fits = self.constrain(&got, &want);
            want = self.so_far(&want);
            if self.has_vars(&want) {
                if !want.is_var() && !got.is_any() && !self.overlap(&got, &want) {
                    return false;
                }
            } else if !fits {
                let is_table = got.is_plain_table() && self.is_sub(&basic.table, &self.non_nil(&want));
                if !is_table {
                    return false;
                }
            }
            if !got.is_plain_table() || argument.ty.is_some() {
                return true;
            }
            let (target, has_several) = self.wanted_table(literal, Some(&want));
            target.is_some()
                || has_several
                || want.is_any()
                || want.is_plain_table()
                || self.is_sub(&basic.table, &want)
        })
    }

    /// The signature of `callee` that the arguments fit.
    fn choose(&self, callee: &Type, arguments: &Arguments) -> Type {
        let function = callee.function().expect("only a function is called").clone();
        if function.overloads.is_empty() {
            return callee.clone();
        }
        let file = self.current();
        let tree = file.tree();
        // `names or {}` has to have a type before it can say which overload fits. Its place then
        // says more about the table, so the call reads it again.
        let (mut arguments, state) = (arguments.clone(), self.copy_state());
        for argument in arguments.list.iter_mut().filter(|argument| argument.ty.is_none()) {
            if matches!(tree.kind(tree.strip(argument.node)), Kind::Binary { .. }) {
                argument.ty = Some(self.quietly(|| self.expr(argument.node, None)));
            }
        }
        self.swap_state(state);
        let arguments = &arguments;
        let overloads: Vec<(&Type, Function)> = function
            .overloads
            .iter()
            .map(|overload| (overload, overload.function().expect("an overload is a function").clone()))
            .collect();
        // An overload for one literal, such as `format: '*a'`, says more than the rest.
        let has_literal = |overload: &Function| {
            let types = overload.params.iter().filter_map(|param| param.ty.as_ref());
            types.into_iter().any(|t| self.members(t).iter().any(|member| member.literal().is_some()))
        };
        for (overload, signature) in &overloads {
            if has_literal(signature) && self.accepts(signature, arguments) {
                return (*overload).clone();
            }
        }
        // A definition that takes `...` alone leaves it to its overloads to say more.
        let says_nothing = function.params.is_empty() && function.vararg.as_ref().is_some_and(Type::is_any);
        if !says_nothing && self.accepts(&function, arguments) {
            return callee.clone();
        }
        let count = arguments.list.len();
        let fitting = overloads.iter().find(|(_, signature)| self.accepts(signature, arguments));
        let fitting = fitting.or_else(|| {
            let has_count = |(_, signature): &&(&Type, Function)| signature.params.len() == count;
            overloads.iter().find(has_count).filter(|_| function.params.len() != count)
        });
        fitting.map_or_else(|| callee.clone(), |(overload, _)| (*overload).clone())
    }

    /// Whether `t` names `var` only as a key, such as `K` in `T[K]`.
    fn is_only_key(&self, t: &Type, var: &Type) -> bool {
        let TypeKind::Access(object, _) = &t.kind else { return false };
        object != var && (self.is_only_key(object, var) || !self.mentions(object, var))
    }

    /// A literal argument stands for its base type in a list, a table, or a function that the
    /// call returns, because later code may give those other values.
    fn settle(&self, var: &Type, t: Type, function: &Function) -> Type {
        let holds = |ret: &Type| {
            let ret = &self.filter(ret, |member| !self.is_only_key(member, var));
            ret != var && self.non_nil(ret) != *var && self.mentions(ret, var)
        };
        let mut rets = function.rets.iter().flat_map(|rets| rets.iter()).flat_map(|pack| &pack.items);
        let is_number = var.bound().is_some_and(|bound| bound.is_number());
        if is_number || rets.any(holds) { self.widen(&t) } else { t }
    }

    fn start_call(&self) -> Start {
        Start { vars: self.unsolved_count(), fits: self.flow().unsolved_fits.borrow().len() }
    }

    /// What each type parameter of a call stands for. `vars` holds the ones that it solves, and
    /// `want` is what the place of the result takes.
    fn solve_call(&self, start: Start, vars: &Subst, function: &Function, want: Option<&Type>) -> Subst {
        if let Some(want) = want {
            for first in function.rets.iter().flat_map(|rets| rets.iter()).filter_map(|pack| pack.items.first()) {
                self.constrain(&self.subst(first, vars), want);
            }
        }
        let mut solved = self.solve(start.vars);
        let writes = function.behavior.as_ref().is_some_and(|behavior| !behavior.writes.is_empty());
        let only_reads = function.is_library && !writes;
        for var in &function.tparams {
            let own = &vars[var];
            let bound = var.bound().map(|bound| self.subst(&self.subst(&bound, vars), &solved));
            let bound = bound.map(|bound| if only_reads { self.readonly(&bound) } else { bound });
            let t = match (solved[own].clone(), bound) {
                (t, _) if var.is_variadic() => t,
                // The argument that breaks the bound is what gets reported.
                (t, Some(bound)) if !self.is_sub(&t, &bound) => {
                    let rest = self.non_nil(&t);
                    if self.is_sub(&rest, &bound) { self.widen(&rest) } else { bound }
                }
                (t, _) => self.settle(var, t, function),
            };
            solved.insert(own.clone(), t);
        }
        self.log_solved("settle", vars.values(), &solved);
        let waiting = self.flow().unsolved_fits.borrow_mut().split_off(start.fits);
        for Fit { node, got, want, code } in waiting {
            self.fit(node, &self.subst(&got, &solved), &self.subst(&want, &solved), code, None);
        }
        solved
    }

    fn constrain_argument(&self, want: &Type, t: &Type) {
        let TypeKind::Template(inner) = &want.kind else {
            self.constrain(t, want);
            return;
        };
        if let TypeKind::Template(named) = &t.kind {
            self.constrain(named, inner);
        }
        if let Some(Ok(named)) = t.string_literal().map(|text| self.type_in_string(text)) {
            self.constrain(&named, inner);
        }
    }

    /// Checks the arguments of a call against a signature. Gives what the call returns, and what
    /// its type parameters stand for.
    pub(super) fn apply(
        &self,
        node: NodeId,
        callee: &Type,
        arguments: &mut [Argument],
        want: Option<&Type>,
    ) -> (Rc<Vec<Pack>>, Subst) {
        let file = self.current();
        let tree = file.tree();
        let function = callee.function().expect("only a function is called").clone();
        let count = function.params.len();
        let start = self.start_call();
        let vars = self.unsolved_copies(&function.tparams);
        let several = function.vararg.as_ref().and_then(|vararg| vars.get(vararg)).filter(|var| var.is_variadic());
        // The type parameter of a call around this one, such as that of `done` in
        // `await(function(done) done(err, result) end)`.
        let outer = function.vararg.as_ref().filter(|vararg| vararg.is_variadic() && vararg.is_unsolved());
        let wanted = |i: usize| match function.params.get(i) {
            Some(_) => Some(self.taken_type(&function, i)),
            None => function.vararg.clone().filter(|_| several.is_none() && outer.is_none()),
        };
        let mut wants: Vec<Option<Type>> =
            (0..arguments.len()).map(|i| wanted(i).map(|want| self.subst(&want, &vars))).collect();
        for (argument, want) in arguments.iter().zip(&wants).filter(|_| !vars.is_empty()) {
            if let (Some(t), Some(want)) = (&argument.ty, want) {
                self.constrain_argument(want, t);
            }
        }
        // The other arguments say what a function's parameters are, as in
        // `vim.tbl_map(function(name) ... end, { 'a', 'b' })`.
        let read = |arguments: &mut [Argument], i: usize| {
            let t = self.expr(arguments[i].node, wants[i].as_ref());
            if let Some(want) = wants[i].as_ref().filter(|_| !vars.is_empty()) {
                self.constrain_argument(want, &t);
            }
            arguments[i].ty = Some(t);
        };
        // The values for `...: A...` say it for `fun(...: A...)`.
        let is_told = |i: &usize| *i < count && is_function(tree, arguments[*i].node);
        let waiting = (0..arguments.len()).filter(|i| arguments[*i].ty.is_none());
        let (told, first): (Vec<usize>, Vec<usize>) = waiting.partition(is_told);
        first.into_iter().for_each(|i| read(arguments, i));
        let others = |arguments: &[Argument]| -> Vec<Type> {
            arguments.iter().skip(count).map(|argument| self.type_of(argument)).collect()
        };
        if let Some(several) = several {
            let given = others(arguments).iter().map(|t| self.widen(t)).collect();
            self.constrain(&self.pack(Pack::of(given)), several);
        }
        told.into_iter().for_each(|i| read(arguments, i));
        if let Some(outer) = outer {
            self.fit(node, &self.pack(Pack::of(others(arguments))), outer, Code::ParamTypeMismatch, None);
        }
        let map = self.solve_call(start, &vars, &function, want);
        for argument in arguments.iter_mut() {
            argument.ty = argument.ty.as_ref().map(|t| self.subst(t, &map));
        }
        if let Some(TypeKind::Pack(extra)) = several.and_then(|vararg| map.get(vararg)).map(|t| &t.kind) {
            for (i, want) in wants.iter_mut().enumerate().skip(count) {
                *want = extra.items.get(i - count).or(extra.rest.as_ref()).cloned();
            }
            if count + extra.items.len() > arguments.len() {
                let want = self.pack(extra.clone());
                self.fit(node, &self.pack(Pack::of(others(arguments))), &want, Code::ParamTypeMismatch, None);
            }
        }
        let intrinsic = function.behavior.as_ref().and_then(|behavior| behavior.intrinsic);
        for (i, argument) in arguments.iter().enumerate() {
            let Some(want) = wants[i].as_ref() else { continue };
            let want = self.subst(want, &map);
            let got = argument.ty.clone().unwrap_or_else(|| self.any());
            if want.is_template()
                && let Some(Err(message)) = got.string_literal().map(|text| self.type_in_string(text))
            {
                self.report(argument.node, Code::UndefinedType, || message);
            }
            self.fit(argument.node, &got, &want, Code::ParamTypeMismatch, Some((callee, i)));
        }
        let rets = self.returns(callee);
        if vars.is_empty() {
            return (rets, Subst::default());
        }
        let solved: Subst = vars.iter().map(|(var, own)| (var.clone(), map[own].clone())).collect();
        let mut map = solved.clone();
        if !self.takes_keys(callee, &map) {
            self.report(node, Code::ParamTypeMismatch, || {
                "the function writes a value that does not fit each field that the key can name".into()
            });
        }
        // What these return is a new table, so it is no longer read-only. Only a deep copy has
        // new tables inside it too.
        match intrinsic {
            Some(Intrinsic::DeepCopy) => map.values_mut().for_each(|t| *t = self.writable(t)),
            Some(Intrinsic::ShallowCopy | Intrinsic::Merge | Intrinsic::DeepMerge) => {
                map.values_mut().for_each(|t| *t = self.shallow_copy(t));
            }
            _ => {}
        }
        (Rc::new(rets.iter().map(|pack| self.subst_pack(pack, &map)).collect()), solved)
    }

    /// Checks the constructor in `setmetatable(table, class)`, and gives the type of the object
    /// and the required fields that it lacks. For a class `Box<T>` it is what
    /// `fun<T>(value: T): Box<T>` returns, with a parameter for each field in the constructor.
    pub(super) fn made_object(&self, table: NodeId, class: &Type, want: Option<&Type>) -> (Type, Vec<Key>) {
        let params = match &class.kind {
            // Only the class itself has its own type parameters as arguments.
            TypeKind::Class(decl, args) if *args == decl.params => decl.params.clone(),
            _ => Vec::new(),
        };
        let start = self.start_call();
        let vars = self.unsolved_copies(&params);
        let object = self.subst(class, &vars);
        let missing = self.build_partly(table, &object, self.index_of_meta(class).as_ref());
        let rets = Some(Rc::new(vec![Pack::of(vec![class.clone()])]));
        let function = Function { tparams: params, rets, ..Function::default() };
        // What nothing says stays the type parameter of the class, as in its own code.
        let solved = self.solve_call(start, &vars, &function, want.or(Some(class)));
        (self.subst(&object, &solved), missing)
    }

    /// What the place of a value takes, as far as its type is known. A table says itself what
    /// the type parameters in it are, so they stay as they are there.
    pub(super) fn wanted_at(&self, node: NodeId, want: &Type) -> Option<Type> {
        if !self.has_unsolved(want) {
            return Some(want.clone());
        }
        let file = self.current();
        let tree = file.tree();
        // Such a type parameter stands for the whole table.
        let is_whole = |want: &Type| {
            self.members(want).iter().any(|member| match &member.kind {
                TypeKind::Intersection(parts) => parts.iter().any(Type::is_unsolved),
                _ => member.is_unsolved(),
            })
        };
        let is_table = matches!(tree.kind(node), Kind::Table { .. });
        if is_table && !is_whole(want) {
            return Some(want.clone());
        }
        let want = self.so_far(want);
        let is_kept = is_function(tree, node) || !if is_table { is_whole(&want) } else { self.has_unsolved(&want) };
        is_kept.then_some(want)
    }

    /// Reads the body of a function, for what it says about the type parameters that the calls
    /// around it have still to solve.
    pub(super) fn learn_from_body(&self, t: &Type) {
        let can_run = t.function().is_some_and(|function| {
            function.closure.as_ref().is_some_and(|closure| closure.ran.is_none() && !closure.is_running.get())
        });
        if can_run {
            self.run_body(t);
        }
    }

    fn check_count(&self, site: Site, function: &Function, arguments: &Arguments) {
        let (count, given) = (function.params.len(), arguments.list.len());
        let method = usize::from(site.is_method);
        if given > count && function.vararg.is_none() {
            // A field declared as `fun()` may still be called with `:`.
            let is_only_self = site.is_method && !function.is_method() && given == count + 1;
            let contextual = function.closure.as_ref().and_then(|closure| closure.contextual.as_ref());
            let has_context = contextual.is_some_and(|wanted| !wanted.is_any());
            if !has_context && !is_only_self && count < arguments.certain + method {
                let extra = arguments.list[count].node;
                self.report(extra, Code::RedundantParameter, || {
                    format!("expected {} arguments but found {}", count as isize - method as isize, given - method)
                });
            }
            return;
        }
        if arguments.rest.is_some() {
            return;
        }
        // Lua's own functions can tell a missing argument from a nil.
        let is_needed = |t: &Type| {
            if t.is_any() { function.is_library } else { !self.has_nil(t) && !t.is_unknown() }
        };
        let missing = function.params.iter().skip(given);
        let missing = missing.filter(|param| !param.optional).find(|param| param.ty.as_ref().is_some_and(is_needed));
        if let Some(param) = missing {
            self.report(site.node, Code::MissingParameter, || format!("missing the argument `{}`", param.name));
        }
    }
}

/// Calls
impl Checker {
    /// The function that runs when code calls `t`, or None when nothing says which. It reports a
    /// value that Lua cannot call. `what` is what the code does with the value.
    pub(super) fn called(&self, node: NodeId, t: &Type, what: &str) -> Option<Type> {
        let defines_call = |class: &Rc<ClassDecl>| {
            !self.has_table(class)
                || self.class_called(class).is_some()
                || self.finds(t, &Key::String("__call".into()))
        };
        let function = self.call_of(t).filter(|_| t.class().is_none_or(defines_call));
        let function = function.map(|function| self.passed_on(function));
        let may_be_called =
            matches!(t.kind, TypeKind::Any | TypeKind::Function | TypeKind::Never | TypeKind::Table);
        if function.is_none() && !may_be_called {
            self.report(node, Code::CallNonCallable, || format!("cannot {what} a value of type `{}`", self.show(t)));
        }
        function
    }

    /// The function `t`, with the parameters of the one that it only passes its `...` on to.
    fn passed_on(&self, t: Type) -> Type {
        let function = t.function().expect("only a function is called").clone();
        let only_passes = |closure: &Closure| {
            let body = &closure.body;
            let is_loose = closure.has_untyped_rest && closure.contextual.is_none();
            is_loose && passing_call(body.file.tree(), body.node).is_some()
        };
        if !function.closure.as_ref().is_some_and(only_passes) {
            return t;
        }
        let other = self.summary_of(&t).and_then(|summary| summary.passes_on_to.borrow().clone());
        let Some(other) = other else { return t };
        let is_stated = function.closure.as_ref().is_some_and(|closure| closure.stated);
        let joined = |other: &Type| {
            let rets = if is_stated { function.rets.clone() } else { Some(self.returns(other)) };
            let other = other.function().expect("only a function takes arguments");
            Function {
                params: function.params.iter().chain(&other.params).cloned().collect(),
                tparams: function.tparams.iter().chain(&other.tparams).cloned().collect(),
                vararg: other.vararg.clone(),
                after_vararg: other.after_vararg,
                rets,
                ..function.clone()
            }
        };
        let overloads = other.function().expect("only a function takes arguments").overloads.clone();
        let overloads = overloads.iter().map(|overload| self.new_fn(joined(overload))).collect();
        self.new_fn(Function { overloads, ..joined(&other) })
    }

    /// Notes the function that the call `node` calls, when the body does nothing else than to pass
    /// its `...` on to it.
    fn note_passed_on(&self, node: NodeId, callee: &Type, is_method: bool) {
        let frame = self.frame();
        let is_only = frame.body.and_then(|body| passing_call(self.current().tree(), body)) == Some(node);
        let Some(other) = self.call_of(callee).filter(|_| is_only) else { return };
        let other = self.passed_on(other);
        *frame.summary.passes_on_to.borrow_mut() = Some(if is_method { self.without_self(&other) } else { other });
    }

    pub(super) fn call(&self, node: NodeId, want: Option<&Type>) -> Vec<Pack> {
        let mut skipped = None;
        let mut results = self.call_step(node, want, &mut skipped);
        if self.end_whole_chain(node, skipped) {
            results.insert(0, Pack::of(vec![self.nil()]));
        }
        results
    }

    pub(super) fn call_step(&self, node: NodeId, want: Option<&Type>, skipped: &mut Option<State>) -> Vec<Pack> {
        let file = self.current();
        let tree = file.tree();
        let Kind::Call { left, op, arguments: list, .. } = tree.kind(node) else { unreachable!("the node is a call") };
        let callee_node = *left;
        if let Some(intrinsic) = self.intrinsic_of(callee_node) {
            let result = self.special_call(intrinsic, node, &list.items, want);
            if let Some(result) = result {
                self.expr(callee_node, None); // Hover shows the function too.
                return result;
            }
        }
        let mut receiver = None;
        let mut callee;
        if let Kind::Index { left: object, op: colon @ (Op::Colon | Op::NavColon), .. } = tree.kind(callee_node) {
            let t = self.step(*object, skipped);
            self.see(*object, &t);
            let t = if *colon == Op::NavColon {
                self.skip_nil(*object, &t, skipped)
            } else {
                self.need(*object, &t, "call a method of")
            };
            let key = self.key_of(callee_node);
            self.check_read(callee_node, &t, &key);
            callee = self.read_member(callee_node, &t, &key);
            self.record_read(callee_node, &callee);
            receiver = Some(Argument { node: *object, ty: Some(t) });
        } else {
            callee = self.step(callee_node, skipped);
        }
        self.see(callee_node, &callee);
        if *op == Some(Op::NavParen) {
            callee = self.skip_nil(callee_node, &callee, skipped);
        } else if !callee.is_any() {
            callee = self.need(callee_node, &callee, "call");
        }
        if self.comes_from_any(node) {
            for argument in &list.items {
                if let Some(body) = tree.function_body(tree.strip(*argument)) {
                    file.learned.covered.borrow_mut().insert(body);
                }
            }
        }
        let mut arguments = self.arguments(&list.items);
        let is_method = receiver.is_some();
        self.note_passed_on(node, &callee, is_method);
        arguments.list.splice(0..0, receiver);
        let combinations = self.combinations(&callee, arguments);
        let site = Site { node, callee: callee_node, is_method, is_only: combinations.len() == 1 };
        let mut results = Vec::new();
        for given in combinations {
            results.extend(self.invoke(site, &callee, given, want));
        }
        results
    }

    /// The arguments of each call that `arguments` can make. Variables that one callback got
    /// together, such as an error and a result, fit an overload only in the combinations that
    /// exist.
    fn combinations(&self, callee: &Type, arguments: Arguments) -> Vec<Arguments> {
        let has_several = self.call_of(callee).is_some_and(|callee| self.calls(&callee).len() > 1);
        if !has_several {
            return vec![arguments];
        }
        let mut group = None;
        let mut slots: BTreeMap<usize, usize> = BTreeMap::new();
        for (i, argument) in arguments.list.iter().enumerate().filter(|(_, argument)| argument.ty.is_some()) {
            let Some(place) = self.place(argument.node) else { continue };
            let Some(found) = self.group_in(&self.copy_state(), place) else { continue };
            let group = group.get_or_insert_with(|| found.clone());
            if Rc::ptr_eq(group, &found) {
                slots.extend(group.places.iter().filter(|(_, other)| *other == place).map(|(slot, _)| (i, *slot)));
            }
        }
        let Some(group) = group.filter(|_| slots.len() > 1) else { return vec![arguments] };
        let combine = |pack: &Pack| {
            let mut given = arguments.clone();
            for (i, slot) in &slots {
                given.list[*i].ty = Some(self.at(std::slice::from_ref(pack), *slot));
            }
            // A nil at the end is the same as no argument.
            while let Some(last) = given.list.last()
                && slots.contains_key(&(given.list.len() - 1))
                && last.ty.as_ref().is_some_and(Type::is_nil)
            {
                given.list.pop();
            }
            given
        };
        group.packs.iter().map(combine).collect()
    }

    pub(super) fn invoke(&self, site: Site, callee: &Type, arguments: Arguments, want: Option<&Type>) -> Vec<Pack> {
        let frame = self.frame();
        let param = self.place(site.callee).and_then(|place| frame.params.borrow().get(&place).copied());
        if let Some(index) = param {
            frame.summary.params.borrow_mut().insert(index);
        }
        let mut arguments = arguments;
        let options = self.members(callee);
        let mut results: Vec<Pack> = Vec::new();
        for option in &options {
            let Some(base) = self.called(site.callee, option, "call") else {
                for argument in arguments.list.iter_mut().filter(|argument| argument.ty.is_none()) {
                    argument.ty = Some(self.expr(argument.node, Some(&self.any())));
                }
                results.push(Pack::repeating(self.any()));
                self.after_call(None, &arguments.list, false, &BTreeMap::new());
                continue;
            };
            let chosen = self.choose(&base, &arguments);
            if chosen != base {
                let stated = self.at(&self.returns(&base), 0);
                self.current().learned.stated.borrow_mut().insert(site.node, stated);
                let (is_library, behavior) = {
                    let base = base.function().expect("only a function is called");
                    (base.is_library, base.behavior.clone())
                };
                let mut chosen = chosen.function_mut().expect("an overload is a function");
                (chosen.is_library, chosen.behavior) = (is_library, behavior);
            }
            let function = chosen.function().expect("only a function is called").clone();
            if let Some(closure) = function.closure.as_ref().filter(|closure| closure.name_of.is_some())
                && self.trial().is_none()
            {
                self.pass(&function.params, closure, &arguments);
            }
            self.check_count(site, &function, &arguments);
            let behavior = function.behavior.clone().unwrap_or_default();
            self.check_shared_name(behavior.shares_name, &arguments.list);
            let mut given = arguments.list.clone();
            if let Some(rest) = arguments.rest.as_ref().filter(|rest| !rest.is_any()) {
                // In `f(...)`, each other parameter gets a value or nil.
                let other = Argument { node: site.node, ty: Some(self.optional(rest)) };
                given.resize(given.len().max(function.params.len()), other);
            }
            let (found, solved) = self.apply(site.node, &chosen, &mut given, want);
            self.check_runs_after(site.node, &chosen, &given);
            self.check_dumped(&chosen, behavior.intrinsic, &given);
            given.truncate(arguments.list.len());
            let types = self.types_of(&given);
            let merged = match behavior.intrinsic.filter(|_| arguments.rest.is_none()) {
                Some(Intrinsic::Merge) => self.merged(site.node, &types, false),
                Some(Intrinsic::DeepMerge) => self.merged(site.node, &types, true),
                _ => None,
            };
            let merged = merged.map(|table| vec![Pack::of(vec![table])]);
            match merged.or_else(|| self.matched(behavior.intrinsic, &function, &given, &types)) {
                Some(matched) => results.extend(matched),
                None => results.extend(found.iter().cloned()),
            }
            let is_known = options.len() == 1 && site.is_only;
            let proven = if is_known { self.proves(site.callee, &chosen, &solved, &given) } else { None };
            let before = self.copy_state();
            // An overload says only the types. The definition's body says the rest.
            let ran = if base.body().is_some() { &base } else { &chosen };
            let left = if is_known { self.left_by(site.callee, ran) } else { BTreeMap::new() };
            self.after_call(Some(ran), &given, proven.is_some(), &left);
            self.keep_proof(site.node, &before, proven);
            self.write_argument(&function, &behavior, &given);
            if let (Some(Intrinsic::Sort), [list]) = (behavior.intrinsic, &given[..])
                && let Some(item) = self.item_type(&self.type_of(list))
            {
                self.check_order(list.node, list.node, &item, &item);
            }
            if let (Some(Intrinsic::Validate), [_, value, kind, others @ ..]) = (behavior.intrinsic, &given[..]) {
                self.check_validated(value, kind, others.first());
            }
            if behavior.intrinsic == Some(Intrinsic::StringFormat) {
                let certain = arguments.certain + usize::from(site.is_method);
                self.check_format(site.node, &given, arguments.rest.is_some(), certain);
            }
        }
        if results.is_empty() {
            return vec![Pack::repeating(self.any())];
        }
        let never_returns = |pack: &Pack| pack.items.first().is_some_and(Type::is_never);
        if options.len() == 1 && results.iter().all(never_returns) {
            self.set_dead(Some(Dead::Stopped));
        }
        results
    }

    /// Records what a call gives the untyped parameters of a local function. A call from inside
    /// its own body gives other values each time, such as `n - 1`, so only their type counts.
    fn pass(&self, params: &[Param], closure: &Closure, arguments: &Arguments) {
        let body = &closure.body;
        for (i, _) in params.iter().enumerate().filter(|(_, param)| param.ty.is_none()) {
            let t = arguments.list.get(i).map_or_else(|| self.nil(), |argument| self.type_of(argument));
            let t = if closure.is_running.get() { self.widen(&t) } else { t };
            let known = body.file.learned.passed.borrow().get(&body.node).and_then(|passed| passed.get(&i).cloned());
            let t = known.map_or_else(|| t.clone(), |known| self.either(&known, &t));
            body.file.learned.passed.borrow_mut().entry(body.node).or_default().insert(i, t);
        }
        // The call itself checks what the function only passes on.
        let is_passed_on = body.file.learned.runs.borrow().bodies.get(&body.node).is_some_and(|summary| {
            summary.passes_on_to.borrow().is_some()
        });
        if closure.has_untyped_rest && !is_passed_on {
            let items = arguments.list.iter().skip(params.len()).map(|argument| self.type_of(argument));
            let given = Pack { items: items.collect(), rest: arguments.rest.clone() };
            let mut rests = body.file.learned.passed_rest.borrow_mut();
            let known = rests.entry(body.node).or_default();
            known.push(given);
            *known = self.tidy(std::mem::take(known));
        }
    }

    pub(super) fn type_of(&self, argument: &Argument) -> Type {
        argument.ty.clone().unwrap_or_else(|| self.any())
    }

    fn types_of(&self, arguments: &[Argument]) -> Vec<Type> {
        arguments.iter().map(|argument| self.type_of(argument)).collect()
    }

    /// Reports the variables that a function loses because the callee gives it to `string.dump`.
    fn check_dumped(&self, callee: &Type, intrinsic: Option<Intrinsic>, arguments: &[Argument]) {
        for (i, argument) in arguments.iter().enumerate() {
            let place = self.place(argument.node);
            let param = place.filter(|place| self.frame().params.borrow().contains_key(place));
            let body = argument.ty.as_ref().and_then(Type::body);
            if param.is_none() && body.is_none() {
                continue;
            }
            let dumped = match intrinsic {
                Some(Intrinsic::StringDump) if i == 0 => {
                    let file = self.current();
                    Some((self.below_root(&file.path).to_string(), file.tree().span(argument.node).line))
                }
                Some(_) => None,
                None => self.param_place(callee, i).and_then(|param| {
                    self.summary_of(callee)?.dumped.borrow().get(&param).cloned()
                }),
            };
            let Some(dumped) = dumped else { continue };
            if let Some(body) = body.filter(|body| Rc::ptr_eq(&body.file, &self.current())) {
                self.report_captured(body.node, &dumped);
            }
            if let Some(param) = param {
                self.frame().summary.dumped.borrow_mut().insert(param, dumped);
            }
        }
    }

    fn report_captured(&self, body: NodeId, (path, line): &(String, u32)) {
        let file = self.current();
        let (tree, names) = (file.tree(), &file.source.names);
        let own = tree.span(body);
        let mut seen = HashSet::new();
        tree.visit(body, |visit, node, _| {
            let Some(binding) = names.binding_of(node).filter(|_| visit == Visit::Enter) else { return Next::Go };
            let variable = names.variable(binding);
            // The implicit `self` belongs to the function that has it.
            let declared = variable.declaration.or_else(|| {
                names.self_of.iter().find(|(_, this)| **this == binding).map(|(function, _)| *function)
            });
            let is_own = declared.is_none_or(|node| (own.start..own.end).contains(&tree.span(node).start));
            if !is_own && seen.insert(binding) {
                self.report(node, Code::LostVariable, || {
                    let name = String::from_utf8_lossy(&variable.name);
                    format!(
                        "`{name}` is nil when the function runs, because `string.dump` at {path}:{line} \
                         keeps no variable from outside; pass it as an argument"
                    )
                });
            }
            Next::Go
        });
    }

    /// Reports a fixed name that every vendored copy of the file gives to the same thing. An
    /// empty name makes a new thing at each call.
    fn check_shared_name(&self, position: Option<usize>, arguments: &[Argument]) {
        let Some(name) = position.and_then(|position| arguments.get(position)) else { return };
        let is_fixed = name.ty.as_ref().and_then(Type::string_literal).is_some_and(|name| !name.is_empty());
        if is_fixed && self.current().is_vendorable {
            self.report(name.node, Code::SharedName, || {
                "every copy of this module shares this name; give each copy its own".into()
            });
        }
    }
}

/// Library functions whose arguments say more than their signature
impl Checker {
    /// What such a function returns. An example is `s:match '(%a+)()'`, which gives a string
    /// and an integer, or nothing.
    fn matched(
        &self,
        intrinsic: Option<Intrinsic>,
        function: &Function,
        arguments: &[Argument],
        types: &[Type],
    ) -> Option<Vec<Pack>> {
        let first = types.first();
        match intrinsic {
            Some(Intrinsic::CoroutineYield) => {
                self.frame().summary.yields.borrow_mut().push(Pack::of(types.to_vec()));
                return self.received();
            }
            // The body can give its own thread to any other code, which can then resume it.
            Some(Intrinsic::CoroutineRunning) => {
                if let Some(coroutine) = self.own_coroutine() {
                    coroutine.sent.borrow_mut().push(Pack::repeating(self.unknown()));
                }
            }
            _ => {}
        }
        if let Some(body) = &function.coroutine {
            self.send(body, types);
        }
        match intrinsic? {
            Intrinsic::CoroutineWrap => {
                let body = first.filter(|first| first.is_fn())?.clone();
                let wrapped = Function { vararg: Some(self.any()), coroutine: Some(body), ..Function::default() };
                Some(vec![Pack::of(vec![self.new_fn(wrapped)])])
            }
            Intrinsic::CoroutineCreate => {
                let body = first.filter(|first| first.is_fn())?.clone();
                Some(vec![Pack::of(vec![self.new_type(TypeKind::Thread(Some(body)))])])
            }
            Intrinsic::CoroutineResume => {
                let body = first?.coroutine()?;
                self.send(&body, &types[1..]);
                let basic = self.basic();
                let mut out = vec![Pack::of(vec![basic.no.clone(), basic.failure.clone()])];
                out.extend(self.resumed(&body).into_iter().map(|pack| self.after_success(pack)));
                Some(out)
            }
            Intrinsic::Unpack if arguments.len() == 1 => self.unpacked(first?),
            intrinsic @ (Intrinsic::StringMatch | Intrinsic::StringGmatch | Intrinsic::StringFind) => {
                self.captures(intrinsic, types)
            }
            _ => None,
        }
    }

    /// The results of a call that did not fail, after the `true` that says so.
    pub(super) fn after_success(&self, mut pack: Pack) -> Pack {
        pack.items.insert(0, self.basic().yes.clone());
        pack
    }

    fn unpacked(&self, list: &Type) -> Option<Vec<Pack>> {
        if let TypeKind::Union(members) = &list.kind {
            let each: Option<Vec<_>> = members.iter().map(|member| self.unpacked(member)).collect();
            return each.map(|packs| packs.concat());
        }
        if let TypeKind::Tuple(pack) = &list.kind {
            return Some(vec![pack.clone()]);
        }
        list.shape()?;
        let fields = self.fields(list)?;
        let items: Vec<Type> =
            (1..).map_while(|i| fields.get(&Key::Number(f64::from(i)))).map(|field| field.ty.clone()).collect();
        (!items.is_empty() && self.index_of(list).is_empty()).then(|| vec![Pack::of(items)])
    }

    fn captures(&self, intrinsic: Intrinsic, types: &[Type]) -> Option<Vec<Pack>> {
        let pattern = types.get(1)?.string_literal()?;
        let is_plain = types.get(3) == Some(&self.basic().yes);
        let pattern = lua_pattern::read(if is_plain { b"x" } else { pattern });
        let mut hit = if intrinsic == Intrinsic::StringFind { vec![self.integer(); 2] } else { Vec::new() };
        hit.extend(pattern.captures.iter().map(|capture| match capture {
            Capture::Text => self.basic().string.clone(),
            Capture::Position => self.integer(),
        }));
        if hit.is_empty() {
            hit.push(self.basic().string.clone());
        }
        if intrinsic == Intrinsic::StringGmatch {
            let rets = Some(Rc::new(vec![Pack::of(hit)]));
            return Some(vec![Pack::of(vec![self.new_fn(Function { rets, ..Function::default() })])]);
        }
        let mut out = vec![Pack::of(hit)];
        if !pattern.always || types.len() > 2 {
            out.push(Pack::of(vec![self.nil()]));
        }
        Some(out)
    }

    /// `arguments` holds the format, then its values.
    fn check_format(&self, node: NodeId, arguments: &[Argument], has_rest: bool, certain: usize) {
        let format = arguments.first().map(|format| self.type_of(format));
        let Some(format) = format.as_ref().and_then(Type::string_literal) else { return };
        let values = match lua_format::read(format) {
            Ok(values) => values,
            Err(problem) => {
                let problem = String::from_utf8_lossy(problem);
                return self.report(node, Code::InvalidFormat, || format!("`{problem}` is not a valid conversion"));
            }
        };
        let basic = self.basic();
        for (i, value) in values.iter().enumerate() {
            let Some(argument) = arguments.get(i + 1) else {
                if has_rest {
                    continue;
                }
                let count = values.len();
                return self.report(node, Code::MissingParameter, || format!("the format has {count} values, not {i}"));
            };
            let want = match value {
                Conversion::Any => &basic.unknown,
                Conversion::Text => &basic.text,
                Conversion::Number => &basic.number,
            };
            self.fit(argument.node, &self.type_of(argument), want, Code::ParamTypeMismatch, None);
        }
        if let Some(extra) = arguments.get(values.len() + 1).filter(|_| values.len() + 2 <= certain) {
            let message = || format!("the format has only {} values", values.len());
            self.report(extra.node, Code::RedundantParameter, message);
        }
    }
}
