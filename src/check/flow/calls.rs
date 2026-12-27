//! Calls: which signature fits, what a call gives, and what it may change.
use super::{Call, Calls, Coroutine, Effects};
use crate::check::Checker;
use crate::check::lua_format::{self, Value};
use crate::check::lua_pattern::{self, Capture};
use crate::check::place::{Place, Step};
use crate::check::program::File;
use crate::check::relate::{Solver, Subst};
use crate::check::state::{Change, Dead, State};
use crate::check::types::{BodyKey, Function, Kind as TypeKind, Pack, Type};
use crate::literal::Key;
use crate::parser::{BindingId, Kind, NodeId, Op, Tree};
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

/// Where a call is, and what it calls.
#[derive(Clone, Copy)]
pub(super) struct Site {
    pub node: NodeId,
    pub callee: NodeId,
    /// Whether the first argument is the object of a method call.
    pub is_method: bool,
}

pub(super) fn is_function(tree: &Tree, node: NodeId) -> bool {
    matches!(tree.kind(tree.strip(node)), Kind::Function { .. } | Kind::Arrow { .. })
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
    /// What the body of a function calls, or None when nothing can run it now.
    pub(super) fn calls_of(&self, t: &Type) -> Option<Rc<Calls>> {
        let (body, is_running, waits) = {
            let function = t.function()?;
            (function.body.clone()?, function.is_running.get(), function.waits)
        };
        let known = || body.file.learned.runs.borrow().calls.get(&body.node);
        if known().is_none() && !is_running && self.flow.nesting.get() < 20 {
            self.run_body(t, !waits);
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
        self.calls_of(t);
        self.body_suspends(&body.file, body.node, seen)
    }

    pub(super) fn body_suspends(&self, file: &Rc<File>, body: NodeId, seen: &mut HashSet<BodyKey>) -> bool {
        if !seen.insert((file.id, body)) {
            return false;
        }
        let Some(calls) = file.learned.runs.borrow().calls.get(&body) else { return false };
        let list = calls.list.borrow().clone();
        list.iter().any(|call| self.call_suspends(call, seen))
    }

    /// A callback suspends its caller only when the function that gets it calls it before it
    /// returns.
    fn call_suspends(&self, call: &Call, seen: &mut HashSet<BodyKey>) -> bool {
        let Some((callback, index)) = &call.callback else { return self.suspends(&call.callee, seen) };
        let calls = self.calls_of(&call.callee);
        calls.is_some_and(|calls| calls.params.borrow().contains(&(*index as isize))) && self.suspends(callback, seen)
    }

    /// Whether any of the current body's calls after the first `skipped` suspends the
    /// coroutine.
    pub(super) fn any_suspends(&self, skipped: usize) -> bool {
        let list = self.frame().calls.list.borrow()[skipped..].to_vec();
        list.iter().any(|call| self.call_suspends(call, &mut HashSet::new()))
    }

    /// Adds what calling `t` passes to `coroutine.yield` to `out`.
    fn add_yields(&self, t: &Type, seen: &mut HashSet<BodyKey>, out: &mut Vec<Pack>) {
        if t.operation().as_deref() == Some("coroutine.yield") {
            return;
        }
        let Some(body) = t.body().filter(|body| body.file.is_own) else {
            if t.function().is_some_and(|function| function.is_async) {
                out.push(Pack::open(self.unknown()));
            }
            return;
        };
        if !seen.insert(body.key()) {
            return;
        }
        let Some(calls) = self.calls_of(t) else { return };
        out.extend(calls.yields.borrow().iter().cloned());
        let list = calls.list.borrow().clone();
        for call in &list {
            if self.call_suspends(call, &mut HashSet::new()) {
                self.add_yields(call.callback.as_ref().map_or(&call.callee, |(callback, _)| callback), seen, out);
            }
        }
    }

    /// Adds what calling `t` may change to `out`.
    pub(super) fn effects_of(&self, t: &Type, seen: &mut HashSet<BodyKey>, out: &mut Effects) {
        let Some((facts, is_library, body, is_running, waits)) = t.function().map(|function| {
            let body = function.body.clone();
            (function.facts.clone(), function.is_library, body, function.is_running.get(), function.waits)
        }) else {
            out.unknown = true;
            return;
        };
        out.unknown |= facts.is_some_and(|facts| facts.runs_code);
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
        let known = || body.file.learned.runs.borrow().effects.get(&body.node);
        if known().is_none() && !is_running && self.flow.nesting.get() < 20 {
            self.run_body(t, !waits);
        }
        let Some(effects) = known() else { return };
        let effects = effects.borrow().clone();
        out.unknown |= effects.unknown;
        out.shrinks |= effects.shrinks;
        for (step, t) in &effects.fields {
            self.add_written(out, step, t);
        }
        for (table, t) in &effects.tables {
            self.add_written_in(out, *table, t);
        }
        for callee in &effects.calls {
            if out.unknown {
                break;
            }
            self.effects_of(callee, seen, out);
        }
    }

    pub(super) fn add_written(&self, effects: &mut Effects, step: &Step, t: &Type) {
        let written = effects.fields.get(step).map_or_else(|| t.clone(), |known| self.either(known, t));
        effects.fields.insert(step.clone(), written);
    }

    pub(super) fn add_written_in(&self, effects: &mut Effects, table: Place, t: &Type) {
        let written = effects.tables.get(&table).map_or_else(|| t.clone(), |known| self.either(known, t));
        effects.tables.insert(table, written);
    }

    /// Forgets what a call may have changed. Without a callee, nothing describes the code that
    /// runs.
    pub(super) fn after_call(&self, callee: Option<&Type>, arguments: &[Type]) {
        let (file, frame) = (self.current(), self.frame());
        let before = frame.calls.list.borrow().len();
        let mut callees = vec![callee.cloned().unwrap_or_else(|| self.any())];
        let mut calls = Vec::new();
        calls.extend(callee.map(|callee| Call { callee: callee.clone(), callback: None }));
        for (i, t) in arguments.iter().enumerate().filter(|(_, t)| t.body().is_some()) {
            callees.push(t.clone());
            calls.extend(callee.map(|callee| Call { callee: callee.clone(), callback: Some((t.clone(), i)) }));
        }
        frame.calls.list.borrow_mut().extend(calls);
        {
            let effects = frame.effects.clone();
            let mut effects = effects.borrow_mut();
            for callee in &callees {
                match callee.function() {
                    Some(function) if function.is_library => {
                        if function.facts.as_ref().is_some_and(|facts| facts.runs_code) {
                            effects.calls.insert(callee.clone());
                        }
                    }
                    Some(function) if function.body.is_some() => {
                        effects.calls.insert(callee.clone());
                    }
                    _ => effects.unknown = true,
                }
            }
        }
        let captured: Vec<(BindingId, Place)> = {
            let closure_writes = &file.source.usage.closure_writes;
            let visible = frame.visible.borrow();
            let written = visible.iter().filter(|binding| closure_writes.contains(binding));
            written.map(|binding| (*binding, self.root(*binding))).filter(|(_, place)| self.fact(*place).is_some()).collect()
        };
        let has_fields = {
            let (state, places) = (frame.state.borrow(), self.places.borrow());
            let mut known = state.changes().take_while(|change| !matches!(change, Change::AllWritten));
            known.any(|change| matches!(change, Change::Holds(place, _) if places.step(*place).is_some()))
        };
        if !has_fields && captured.is_empty() {
            return;
        }
        let (mut total, mut seen) = (Effects::default(), HashSet::new());
        for callee in &callees {
            self.effects_of(callee, &mut seen, &mut total);
        }
        total.unknown = total.unknown || self.any_suspends(before);
        if has_fields {
            self.forget_effects(&total);
        }
        let writes = |binding: &BindingId| {
            let writes_in = &file.source.usage.writes_in;
            seen.iter().any(|(id, body)| {
                *id == file.id && writes_in.get(body).is_some_and(|written| written.contains(binding))
            })
        };
        for (binding, place) in captured {
            if total.unknown || writes(&binding) {
                self.give_place(place, self.binding_type(binding));
            }
        }
    }

    pub(super) fn forget_effects(&self, effects: &Effects) {
        if effects.unknown {
            self.add_change(Change::AllWritten);
        } else if !effects.fields.is_empty() {
            self.add_change(Change::Written(Rc::new(effects.fields.clone())));
        }
        if !effects.unknown {
            effects.tables.iter().for_each(|(table, t)| self.add_change(Change::WrittenIn(*table, t.clone())));
        }
        if effects.shrinks {
            self.add_change(Change::Removed(None));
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
            !matches!(self.operation_of(*left).as_deref(), Some("coroutine.resume" | "coroutine.status"))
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
                out.list.push(Argument { node, ty: Some(self.expr(node, None)) });
                continue;
            }
            let packs = self.multi(node, None);
            let least = packs.iter().map(|pack| pack.items.len()).min().unwrap_or(0);
            let most = packs.iter().map(|pack| pack.items.len()).max().unwrap_or(0).max(1);
            out.rest = packs.iter().rev().find_map(|pack| pack.rest.clone());
            if !(packs.len() == 1 && least == 0 && out.rest.is_some()) {
                out.list.extend((0..most).map(|j| Argument { node, ty: Some(self.at(&packs, j)) }));
            }
            if out.rest.is_some() || matches!(tree.kind(node), Kind::Vararg { .. }) {
                out.certain = i + least;
            }
        }
        out
    }

    fn solver(&self, function: &Function) -> Option<Solver> {
        let vars = || function.tparams.iter().cloned().collect();
        (!function.tparams.is_empty()).then(|| Solver { vars: vars(), ..Solver::default() })
    }

    fn accepts(&self, function: &Function, arguments: &Arguments) -> bool {
        let list = &arguments.list;
        if list.len() > function.params.len() && function.vararg.is_none() {
            return false;
        }
        let file = self.current();
        let tree = file.tree();
        let basic = self.basic();
        let mut solver = self.solver(function);
        function.params.iter().enumerate().all(|(i, param)| {
            let mut want = self.optional_if(param.ty.clone().unwrap_or_else(|| self.any()), param.optional);
            if want.is_template() {
                want = basic.string.clone();
            }
            let Some(argument) = list.get(i) else {
                return arguments.rest.is_some() || self.has_nil(&want) || want.is_any();
            };
            let literal = tree.strip(argument.node);
            let got = match &argument.ty {
                Some(t) => self.writable(t),
                None if matches!(tree.kind(literal), Kind::Table { .. }) => basic.table.clone(),
                None => basic.function.clone(),
            };
            if let Some(solver) = &mut solver {
                self.infer(solver, &want, &got);
                want = self.subst(&want, &self.solve(solver));
            }
            if self.has_vars(&want) {
                if !want.is_var() && !got.is_any() && !self.overlap(&got, &want) {
                    return false;
                }
            } else if !self.is_sub(&got, &want) {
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
    fn choose(&self, callee: &Type, arguments: &mut Arguments) -> Type {
        let function = callee.function().expect("only a function is called").clone();
        if function.overloads.is_empty() {
            return callee.clone();
        }
        let file = self.current();
        let tree = file.tree();
        // `names or {}` has to have a type before it can say which overload fits.
        for argument in arguments.list.iter_mut().filter(|argument| argument.ty.is_none()) {
            if matches!(tree.kind(tree.strip(argument.node)), Kind::Binary { .. }) {
                argument.ty = Some(self.expr(argument.node, None));
            }
        }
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

    /// A literal argument stands for its base type in a list or table that the call returns,
    /// because later code may put other values there.
    fn settle(&self, var: &Type, t: Type, function: &Function) -> Type {
        let holds = |ret: &Type| {
            let ret = &self.filter(ret, |member| !self.is_only_key(member, var));
            ret != var && self.non_nil(ret) != *var && !ret.is_fn() && self.mentions(ret, var)
        };
        let mut rets = function.rets.iter().flat_map(|rets| rets.iter()).flat_map(|pack| &pack.items);
        let is_number = var.bound().is_some_and(|bound| bound.is_number());
        if is_number || rets.any(holds) { self.widen(&t) } else { t }
    }

    /// What each type parameter stands for in a call.
    fn solve_call(&self, solver: &Solver, function: &Function, want: Option<&Type>) -> Subst {
        let mut map = self.solve(solver);
        // Only what the arguments leave open comes from the place of the result.
        if let (Some(want), Some(mut from_result)) = (want, self.solver(function)) {
            for pack in function.rets.iter().flat_map(|rets| rets.iter()) {
                if let Some(first) = pack.items.first() {
                    self.infer(&mut from_result, first, want);
                }
            }
            for (var, t) in self.solve(&from_result) {
                map.entry(var).or_insert(t);
            }
        }
        for var in &solver.vars {
            let bound = var.bound();
            let solved = match (map.remove(var), bound) {
                (None, _) if var.is_variadic() => self.pack(Pack::open(self.unknown())),
                (None, bound) => bound.unwrap_or_else(|| self.unknown()),
                // The argument that breaks the bound is what gets reported.
                (Some(solved), Some(bound)) if !self.is_sub(&solved, &bound) => {
                    let rest = self.non_nil(&solved);
                    if self.is_sub(&rest, &bound) { self.widen(&rest) } else { bound }
                }
                (Some(solved), _) if var.is_variadic() => solved,
                (Some(solved), _) => self.settle(var, solved, function),
            };
            map.insert(var.clone(), solved);
        }
        map
    }

    fn infer_argument(&self, solver: &mut Solver, want: &Type, t: &Type) {
        let TypeKind::Template(inner) = &want.kind else { return self.infer(solver, want, t) };
        let class = t.string_literal().and_then(|name| self.declared(&String::from_utf8_lossy(name), Vec::new()));
        if let Some(class) = class {
            self.infer(solver, inner, &class);
        }
    }

    /// Checks the arguments of a call against a signature, and gives what the call returns.
    fn apply(&self, callee: &Type, arguments: &mut [Argument], want: Option<&Type>) -> Rc<Vec<Pack>> {
        let file = self.current();
        let tree = file.tree();
        let function = callee.function().expect("only a function is called").clone();
        let count = function.params.len();
        let mut solver = self.solver(&function);
        let several = function.vararg.clone().filter(|vararg| {
            vararg.is_variadic() && solver.as_ref().is_some_and(|solver| solver.vars.contains(vararg))
        });
        let wanted = |i: usize| match function.params.get(i) {
            Some(param) => Some(self.optional_if(param.ty.clone().unwrap_or_else(|| self.any()), param.optional)),
            None => function.vararg.clone().filter(|_| several.is_none()),
        };
        let mut wants: Vec<Option<Type>> = (0..arguments.len()).map(wanted).collect();
        if let Some(solver) = &mut solver {
            for (argument, want) in arguments.iter().zip(&wants) {
                if let (Some(t), Some(want)) = (&argument.ty, want) {
                    self.infer_argument(solver, want, t);
                }
            }
            if let Some(vararg) = several.as_ref().filter(|vararg| !solver.found.contains_key(vararg)) {
                let given = arguments.iter().skip(count).map(|argument| {
                    argument.ty.as_ref().map_or_else(|| self.any(), |t| self.widen(t))
                });
                let given = Pack::of(given.collect());
                self.infer_pack(solver, &Pack::of(vec![vararg.clone()]), &given, 0);
            }
        }
        let mut is_built = vec![false; arguments.len()];
        // The other arguments say what a function's parameters are, as in
        // `vim.tbl_map(function(name) ... end, { 'a', 'b' })`.
        for reads_functions in [false, true] {
            for (i, argument) in arguments.iter_mut().enumerate() {
                if argument.ty.is_none() && (reads_functions || !is_function(tree, argument.node)) {
                    let (t, built) = self.read_argument(argument.node, wants[i].as_ref(), solver.as_ref());
                    if let (Some(solver), Some(want)) = (&mut solver, &wants[i]) {
                        self.infer_argument(solver, want, &t);
                    }
                    (argument.ty, is_built[i]) = (Some(t), built);
                }
            }
        }
        let mut map = solver.map(|solver| self.solve_call(&solver, &function, want)).unwrap_or_default();
        if let Some(TypeKind::Pack(extra)) = several.and_then(|vararg| map.get(&vararg)).map(|t| &t.kind) {
            for (i, want) in wants.iter_mut().enumerate().skip(count) {
                *want = extra.items.get(i - count).or(extra.rest.as_ref()).cloned();
            }
        }
        let operation = function.facts.as_ref().and_then(|facts| facts.operation.as_deref());
        for (i, argument) in arguments.iter().enumerate() {
            // A table that is still being filled takes any item.
            let list = arguments[0].ty.as_ref();
            let is_filled = operation == Some("append") && list.is_some_and(|list| list.open_shape().is_some());
            let Some(want) = wants[i].as_ref().filter(|want| !want.is_template() && !is_built[i] && !is_filled) else {
                continue;
            };
            let want = self.subst(want, &map);
            let got = argument.ty.clone().unwrap_or_else(|| self.any());
            // What the function does with the table says whether it takes a read-only one.
            // Without a body, only its type can say so.
            let given = self.writable(&got);
            let fits = self.fit(argument.node, &given, &want, "param-type-mismatch", Some((callee, i)));
            let is_unseen = function.body.is_none() && !function.is_library;
            if fits && is_unseen && !self.is_sub(&self.readonly(&got), &want) {
                self.change(argument);
            }
            // Lua's and Neovim's own functions only read such a table.
            if !function.is_library {
                self.fill(&got, &want);
            }
        }
        let rets = self.returns(callee);
        if map.is_empty() {
            return rets;
        }
        // What these return is a new table, so it is no longer read-only. Only a deep copy has
        // new tables inside it too.
        match operation {
            Some("deep_copy") => map.values_mut().for_each(|t| *t = self.writable(t)),
            Some("shallow_copy" | "merge" | "deep_merge") => map.values_mut().for_each(|t| *t = self.shallow_copy(t)),
            _ => {}
        }
        Rc::new(rets.iter().map(|pack| self.subst_pack(pack, &map)).collect())
    }

    /// The type of an argument that waited for its parameter's type, and whether that type
    /// already checked it.
    fn read_argument(&self, node: NodeId, want: Option<&Type>, solver: Option<&Solver>) -> (Type, bool) {
        let file = self.current();
        let tree = file.tree();
        let target = want.map(|want| {
            let Some(solver) = solver else { return want.clone() };
            let mut solved = self.solve(solver);
            if is_function(tree, node) {
                // The function can take any number of values that nothing describes yet.
                for var in solver.vars.iter().filter(|var| var.is_variadic()) {
                    solved.entry(var.clone()).or_insert_with(|| self.pack(Pack::open(self.unknown())));
                }
            }
            self.subst(want, &solved)
        });
        let is_open = target.as_ref().is_some_and(|target| self.has_vars(target));
        let literal = tree.strip(node);
        let kind = tree.kind(literal);
        if !matches!(kind, Kind::Table { .. }) {
            let is_operator = matches!(kind, Kind::Binary { .. });
            return (self.expr(node, target.as_ref().filter(|_| !(is_open && is_operator))), false);
        }
        if is_open {
            return (self.make_shape(literal), false);
        }
        let got = self.expr(node, target.as_ref());
        let is_built = target.is_some_and(|target| self.is_sub(&got, &target));
        (got, is_built)
    }

    fn check_count(&self, site: Site, function: &Function, arguments: &Arguments) {
        let (count, given) = (function.params.len(), arguments.list.len());
        let method = usize::from(site.is_method);
        if given > count && function.vararg.is_none() {
            // A field declared as `fun()` may still be called with `:`.
            let is_only_self = site.is_method && !function.is_method && given == count + 1;
            if function.contextual.is_none() && !is_only_self && count < arguments.certain + method {
                let extra = arguments.list[count].node;
                self.report(extra, "redundant-parameter", || {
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
            self.report(site.node, "missing-parameter", || format!("missing the argument `{}`", param.name));
        }
    }
}

/// Calls
impl Checker {
    pub(super) fn call(&self, node: NodeId, want: Option<&Type>) -> Vec<Pack> {
        let mut skipped = None;
        let mut results = self.call_step(node, want, &mut skipped);
        if self.end_chain(skipped) {
            results.insert(0, Pack::of(vec![self.nil()]));
        }
        results
    }

    pub(super) fn call_step(&self, node: NodeId, want: Option<&Type>, skipped: &mut Option<State>) -> Vec<Pack> {
        let file = self.current();
        let tree = file.tree();
        let Kind::Call { left, op, arguments: list, .. } = tree.kind(node) else { unreachable!("the node is a call") };
        let callee_node = *left;
        let operation = self.operation_of(callee_node);
        if let Some(operation) = operation {
            let result = self.special_call(&operation, node, &list.items);
            file.learned.operations.borrow_mut().insert(node, operation);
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
                if let Kind::Function { body, .. } = tree.kind(tree.strip(*argument)) {
                    file.learned.covered.borrow_mut().insert(*body);
                }
            }
        }
        let mut arguments = self.arguments(&list.items);
        let site = Site { node, callee: callee_node, is_method: receiver.is_some() };
        arguments.list.splice(0..0, receiver);
        let mut results = Vec::new();
        for given in self.combinations(&callee, arguments) {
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
        let param = self.place(site.callee).and_then(|place| frame.params.get(place));
        if let Some((_, index)) = param.filter(|(given, _)| Rc::ptr_eq(given, &frame.given)) {
            frame.calls.params.borrow_mut().insert(index);
        }
        let mut arguments = arguments;
        let options = self.members(callee);
        let mut results: Vec<Pack> = Vec::new();
        for option in &options {
            let Some(base) = self.call_of(option) else {
                let is_open = matches!(
                    option.kind,
                    TypeKind::Any | TypeKind::Function | TypeKind::Never | TypeKind::Table
                );
                if !is_open {
                    self.report(site.callee, "call-non-callable", || {
                        format!("cannot call a value of type `{}`", self.show(option))
                    });
                }
                for argument in arguments.list.iter_mut().filter(|argument| argument.ty.is_none()) {
                    argument.ty = Some(self.expr(argument.node, Some(&self.any())));
                }
                results.push(Pack::open(self.any()));
                self.after_call(None, &self.types_of(&arguments.list));
                continue;
            };
            let chosen = self.choose(&base, &mut arguments);
            if chosen != base {
                let (is_library, facts) = {
                    let base = base.function().expect("only a function is called");
                    (base.is_library, base.facts.clone())
                };
                let mut chosen = chosen.function_mut().expect("an overload is a function");
                (chosen.is_library, chosen.facts) = (is_library, facts);
            }
            let function = chosen.function().expect("only a function is called").clone();
            if function.name_of.is_some() && self.trial().is_none() {
                self.pass(&function, &arguments.list);
            }
            self.check_count(site, &function, &arguments);
            let facts = function.facts.clone().unwrap_or_default();
            self.check_shared_name(facts.shares_name, &arguments.list);
            let mut given = arguments.list.clone();
            let found = self.apply(&chosen, &mut given, want);
            let types = self.types_of(&given);
            let merged = match facts.operation.as_deref().filter(|_| arguments.rest.is_none()) {
                Some("merge") => self.merged(site.node, &types, false),
                Some("deep_merge") => self.merged(site.node, &types, true),
                _ => None,
            };
            let merged = merged.map(|table| vec![Pack::of(vec![table])]);
            match merged.or_else(|| self.matched(facts.operation.as_deref(), &function, &given, &types)) {
                Some(matched) => results.extend(matched),
                None => results.extend(found.iter().cloned()),
            }
            // An overload says only the types. The definition's body says the rest.
            self.after_call(Some(if base.body().is_some() { &base } else { &chosen }), &types);
            self.write_argument(&function, &facts, &given);
            if let (Some("sort"), [list]) = (facts.operation.as_deref(), &given[..])
                && let Some(item) = self.item_type(&self.type_of(list))
            {
                self.check_order(list.node, list.node, &item, &item);
            }
            self.receive(&chosen, &given);
            if facts.operation.as_deref() == Some("string.format") {
                let certain = arguments.certain + usize::from(site.is_method);
                self.check_format(site.node, &given, arguments.rest.is_some(), certain);
            }
        }
        if results.is_empty() {
            return vec![Pack::open(self.any())];
        }
        let never_returns = |pack: &Pack| pack.items.first().is_some_and(Type::is_never);
        if options.len() == 1 && results.iter().all(never_returns) {
            self.set_dead(Some(Dead::Stopped));
        }
        results
    }

    /// Records what a call gives the untyped parameters of a local function.
    fn pass(&self, function: &Function, arguments: &[Argument]) {
        let body = function.body.as_ref().expect("a local function has a body");
        for (i, _) in function.params.iter().enumerate().filter(|(_, param)| param.ty.is_none()) {
            let t = arguments.get(i).map_or_else(|| self.nil(), |argument| self.type_of(argument));
            let known = body.file.learned.passed.borrow().get(&body.node).and_then(|passed| passed.get(&i).cloned());
            let t = known.map_or_else(|| t.clone(), |known| self.either(&known, &t));
            body.file.learned.passed.borrow_mut().entry(body.node).or_default().insert(i, t);
        }
    }

    pub(super) fn type_of(&self, argument: &Argument) -> Type {
        argument.ty.clone().unwrap_or_else(|| self.any())
    }

    fn types_of(&self, arguments: &[Argument]) -> Vec<Type> {
        arguments.iter().map(|argument| self.type_of(argument)).collect()
    }

    /// Reports a fixed name that every vendored copy of the file gives to the same thing. An
    /// empty name makes a new thing at each call.
    fn check_shared_name(&self, position: Option<usize>, arguments: &[Argument]) {
        let Some(name) = position.and_then(|position| arguments.get(position)) else { return };
        let is_fixed = name.ty.as_ref().and_then(Type::string_literal).is_some_and(|name| !name.is_empty());
        if is_fixed && self.current().is_vendorable {
            self.report(name.node, "shared-name", || {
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
        operation: Option<&str>,
        function: &Function,
        arguments: &[Argument],
        types: &[Type],
    ) -> Option<Vec<Pack>> {
        let first = types.first();
        match operation {
            Some("string.byte") if (1..=2).contains(&arguments.len()) => {
                let byte = self.place(arguments[0].node).and_then(|text| match arguments.get(1) {
                    Some(at) => self.item_place(text, at.node),
                    None => Some(self.field_place(text, &Key::Number(1.0))),
                });
                let is_known = byte.is_some_and(|byte| self.fact(byte).is_some());
                return Some(vec![Pack::of(vec![self.optional_if(self.integer(), !is_known)])]);
            }
            Some("coroutine.yield") => {
                self.frame().calls.yields.borrow_mut().push(Pack::of(types.to_vec()));
                return self.received();
            }
            // The body can give its own thread to any other code, which can then resume it.
            Some("coroutine.running") => {
                if let Some(coroutine) = self.own_coroutine() {
                    coroutine.sent.borrow_mut().push(Pack::open(self.unknown()));
                }
            }
            _ => {}
        }
        if let Some(body) = &function.coroutine {
            self.send(body, types);
        }
        match operation? {
            "coroutine.wrap" => {
                let body = first.filter(|first| first.is_fn())?.clone();
                let wrapped = Function { vararg: Some(self.any()), coroutine: Some(body), ..Function::default() };
                Some(vec![Pack::of(vec![self.new_fn(wrapped)])])
            }
            "coroutine.create" => {
                Some(vec![Pack::of(vec![self.new_thread(first.filter(|first| first.is_fn())?.clone())])])
            }
            "coroutine.resume" => {
                let body = first?.coroutine()?;
                self.send(&body, &types[1..]);
                let basic = self.basic();
                let mut out = vec![Pack::of(vec![basic.no.clone(), basic.failure.clone()])];
                out.extend(self.resumed(&body).into_iter().map(|pack| self.after_success(pack)));
                Some(out)
            }
            "unpack" if arguments.len() == 1 => self.unpacked(first?),
            operation @ ("string.match" | "string.gmatch" | "string.find") => self.captures(operation, types),
            _ => None,
        }
    }

    /// The results of a call that did not fail, after the `true` that says so.
    pub(super) fn after_success(&self, mut pack: Pack) -> Pack {
        pack.items.insert(0, self.basic().yes.clone());
        pack
    }

    fn unpacked(&self, list: &Type) -> Option<Vec<Pack>> {
        if let TypeKind::Tuple(pack) = &list.kind {
            return Some(vec![pack.clone()]);
        }
        list.shape()?;
        let fields = self.fields(list)?;
        let items: Vec<Type> =
            (1..).map_while(|i| fields.get(&Key::Number(f64::from(i)))).map(|field| field.ty.clone()).collect();
        (!items.is_empty() && self.index_of(list).is_empty()).then(|| vec![Pack::of(items)])
    }

    fn captures(&self, operation: &str, types: &[Type]) -> Option<Vec<Pack>> {
        let pattern = types.get(1)?.string_literal()?;
        let is_plain = types.get(3) == Some(&self.basic().yes);
        let pattern = lua_pattern::read(if is_plain { b"x" } else { pattern });
        let mut hit = if operation == "string.find" { vec![self.integer(); 2] } else { Vec::new() };
        hit.extend(pattern.captures.iter().map(|capture| match capture {
            Capture::Text => self.basic().string.clone(),
            Capture::Position => self.integer(),
        }));
        if hit.is_empty() {
            hit.push(self.basic().string.clone());
        }
        if operation == "string.gmatch" {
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
                return self.report(node, "invalid-format", || format!("`{problem}` is not a valid conversion"));
            }
        };
        let basic = self.basic();
        for (i, value) in values.iter().enumerate() {
            let Some(argument) = arguments.get(i + 1) else {
                if has_rest {
                    continue;
                }
                let count = values.len();
                return self.report(node, "missing-parameter", || format!("the format has {count} values, not {i}"));
            };
            let want = match value {
                Value::Any => &basic.unknown,
                Value::Text => &basic.text,
                Value::Number => &basic.number,
            };
            self.fit(argument.node, &self.type_of(argument), want, "param-type-mismatch", None);
        }
        if let Some(extra) = arguments.get(values.len() + 1).filter(|_| values.len() + 2 <= certain) {
            let message = || format!("the format has only {} values", values.len());
            self.report(extra.node, "redundant-parameter", message);
        }
    }
}
