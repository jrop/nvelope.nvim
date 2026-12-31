//! What code may write to a table, and whether a function takes a table as it is.
use super::calls::Argument;
use super::assign::holds_any;
use super::{Errors, Mode, Runs, Trial, Uses, Variation};
use crate::check::{Checker, Code};
use crate::check::layer::Layer;
use crate::check::place::{Place, Step};
use crate::check::relate::Subst;
use crate::check::state::{Branches, Change};
use crate::check::types::{Function, Kind as TypeKind, Pack, Type};
use crate::literal::Key;
use crate::parser::{BindingId, NodeId};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// What the run of a body with a variation shows.
pub(super) struct Outcome {
    errors: Errors,
    keeps: bool,
    rets: Rc<Vec<Pack>>,
    pub exits: Option<Branches>,
    pub uses: BTreeMap<Place, Uses>,
}

/// What functions put in tables
impl Checker {
    /// What code may put in a table of the type `want`, by the type of the key.
    pub(in crate::check) fn writes_of(&self, want: &Type) -> BTreeMap<Type, Type> {
        let mut out = BTreeMap::new();
        if want.writable.is_some() {
            return out;
        }
        match &want.kind {
            TypeKind::Array(item) => _ = out.insert(self.integer(), item.clone()),
            TypeKind::Map(key, val) => _ = out.insert(key.clone(), val.clone()),
            TypeKind::Intersection(parts) => out.extend(parts.iter().flat_map(|part| self.writes_of(part))),
            TypeKind::Shape(_) | TypeKind::Class(..) => {
                for (name, field) in self.fields(want).unwrap_or_default() {
                    if let Key::String(_) = &name {
                        out.insert(self.literal(name), field.ty);
                    }
                }
            }
            _ => {}
        }
        out.retain(|_, val| !val.is_any() && !val.is_unknown() && !self.has_vars(val));
        out
    }

    /// What a value has to fit to go in a table with this key: the type of each place that the
    /// key can be, such as every item of a tuple. A key of the type `string` can be any name, so
    /// it says only that the value is one of the fields.
    pub(super) fn places_of(&self, table: &Type, key: &Type) -> Vec<Type> {
        let keys = self.members(key);
        let places = |member: &Type| -> Vec<Type> {
            let reads = keys.iter().filter_map(|key| Some((key, self.member(member, key)?)));
            let each = reads.flat_map(|(key, (held, is_indexed))| match (&member.kind, key.literal()) {
                (TypeKind::Tuple(pack), None) => pack.items.iter().chain(&pack.rest).cloned().collect(),
                _ => vec![self.optional_if(held, is_indexed)],
            });
            each.collect()
        };
        self.members(table).iter().flat_map(places).collect()
    }

    /// Whether code can put `val` in a table. An item can go away, because each read of one
    /// expects that. A field that has to be there cannot, also when a key names it.
    pub(in crate::check) fn may_hold(&self, table: &Type, key: &Type, val: &Type) -> bool {
        let is_item = key.string_literal().is_none();
        self.places_of(table, key).into_iter().all(|held| self.is_sub(val, &self.optional_if(held, is_item)))
    }

    /// The items of a table without a declared type, which has none until code adds one.
    pub(super) fn items_so_far(&self, table: &Type, key: &Type) -> Type {
        let known = self.member_type(table, key).filter(|items| !items.is_any());
        known.unwrap_or_else(|| self.never())
    }

    /// Whether a table without a declared type already has a place for a value.
    pub(super) fn has_room(&self, table: &Type, key: &Type, val: &Type) -> bool {
        if key.string_literal().is_some() {
            return self.may_hold(table, key, val);
        }
        self.is_sub(&self.non_nil(val), &self.items_so_far(table, key))
    }

    fn widen_shape(&self, t: &Type, key: &Type, val: &Type) {
        let shape = t.shape().expect("only a shape gets fields");
        if let Some(name @ Key::String(_)) = key.literal() {
            if !self.may_hold(t, key, val) {
                self.add_field(t, name, val, false, false, None);
            }
            return;
        }
        self.add_entry(t, key, val);
        if self.is_outside(t) || !self.is_sub(&self.integer(), &self.widen(key)) {
            return;
        }
        let mut fields = shape.fields.borrow().clone();
        for (_, field) in fields.iter_mut().filter(|(name, _)| matches!(name, Key::Number(_))) {
            field.ty = self.either(&field.ty, val);
        }
        *shape.fields.borrow_mut() = fields;
    }

    /// Gives each alternative of `t` without a declared type what code can put there.
    pub(super) fn put(&self, t: &Type, key: &Type, val: &Type) {
        for member in self.members(t).iter().filter(|member| member.open_shape().is_some()) {
            self.widen_shape(member, key, val);
        }
    }
}

/// Trials
impl Checker {
    /// Reports what is wrong in the body of a function for a call that one of its overloads
    /// allows.
    pub(super) fn check_overloads(&self, function: &Function) {
        for overload in &function.overloads {
            self.log("ask", || format!("does the body work for a call as `{}`?", self.show(overload)));
            let call = overload.function().expect("an overload is a function").clone();
            let mut copy = function.clone();
            for (i, param) in copy.params.iter_mut().enumerate() {
                let given = call.params.get(i).map(|given| self.param_type(given));
                let given = given.or_else(|| call.vararg.as_ref().map(|vararg| self.optional(vararg)));
                (param.ty, param.optional, param.contextual) = (Some(given.unwrap_or_else(|| self.nil())), false, true);
            }
            (copy.closure_mut().stated, copy.rets) = (call.rets.is_some(), call.rets);
            for ((_, code), (span, message)) in self.try_body(copy).errors {
                let at = || format!("{message}, in a call as `{}`", self.show(overload));
                self.report_at(span, code, at, || None);
            }
        }
    }

    /// Runs the body of a copy of a function.
    pub(super) fn try_body(&self, mut copy: Function) -> Outcome {
        let closure = copy.closure_mut();
        closure.ran = None;
        closure.is_running = Rc::new(Cell::new(closure.is_running.get()));
        let (body, outside) = (closure.body.clone(), closure.env.visible.clone());
        if !closure.stated {
            copy.rets = None;
        }
        let tried = self.new_fn(copy);
        let (flow, learned) = (self.flow(), &body.file.learned);
        let trial = Rc::new(Trial {
            file: body.file.clone(),
            body: body.node,
            outside,
            first_id: tried.id,
            errors: RefCell::default(),
            keeps: Cell::default(),
            exits: RefCell::default(),
            uses: RefCell::default(),
        });
        let over = Rc::new(Runs::over(&learned.runs.borrow()));
        let runs = learned.runs.replace(over);
        let over = Rc::new(Layer::over(&learned.info.borrow()));
        let info = learned.info.replace(over);
        let shapes = learned.shapes.take();
        let outer = flow.trial.replace(Some(trial.clone()));
        self.log_in(|| "trial | ".into(), || self.in_mode(Mode::Report, || self.run_body(&tried)));
        *learned.runs.borrow_mut() = runs;
        *learned.info.borrow_mut() = info;
        *learned.shapes.borrow_mut() = shapes;
        *flow.trial.borrow_mut() = outer;
        let rets = tried.function().and_then(|function| function.rets.clone());
        Outcome {
            errors: trial.errors.take(),
            keeps: trial.keeps.get(),
            rets: rets.unwrap_or_default(),
            exits: trial.exits.take(),
            uses: trial.uses.take(),
        }
    }

    /// Whether a function takes a table of the type `got` as its argument `i`, also when the
    /// type of the parameter lets it write more. That is so when its body only reads the table,
    /// or passes with a parameter of the type `got`.
    pub(in crate::check) fn takes_table(&self, callee: &Type, i: usize, got: &Type) -> bool {
        let function = callee.function().expect("only a function is called").clone();
        let Some(param) = function.params.get(i) else { return true };
        let Some(body) = function.body().filter(|_| !function.is_library) else { return false };
        // Calls say what an untyped parameter is, so its body is checked with that.
        if !body.file.is_own || param.ty.is_none() && self.trial().is_none() {
            return true;
        }
        let from = param.ty.as_ref().unwrap_or(got);
        let read = self.readonly_with_vars(from);
        self.passes_with(callee, i, from, &read) || !self.has_vars(from) && self.passes_with(callee, i, from, got)
    }

    /// Reports a call that runs a function before what the function reads has a value.
    pub(super) fn check_runs_after(&self, node: NodeId, callee: &Type, arguments: &[Argument]) {
        let lacking = self.lacking();
        if lacking.is_empty() || self.is_quiet() && self.trial_here().is_none() {
            return;
        }
        let is_captured = |t: &Type| t.body().is_some_and(|body| Rc::ptr_eq(&body.file, &self.current()));
        let captured = |t: &Type| if is_captured(t) { lacking.clone() } else { Vec::new() };
        let mut lacks = captured(callee);
        for (i, argument) in arguments.iter().enumerate() {
            let Some(table) = self.place(argument.node) else { continue };
            let Some(param) = self.param_place(callee, i) else { continue };
            let fields = lacking.iter().filter(|(place, _)| self.places.borrow().base(*place) == Some(table));
            let fields: Vec<_> = fields.cloned().collect();
            lacks.extend(fields.into_iter().filter_map(|(place, name)| {
                let Some(Step::Field(field)) = self.places.borrow().step(place).cloned() else { return None };
                Some((self.field_place(param, &Key::String(field)), name))
            }));
        }
        self.check_lacks(node, callee, &lacks);
        for (i, argument) in arguments.iter().enumerate() {
            let Some(callback) = argument.ty.as_ref().filter(|t| is_captured(t)) else { continue };
            if self.summary_of(callee).is_some_and(|summary| summary.params.borrow().contains(&(i as isize))) {
                self.check_lacks(argument.node, callback, &lacking);
            }
        }
    }

    fn check_lacks(&self, node: NodeId, callee: &Type, lacks: &[(Place, String)]) {
        let function = callee.function().expect("only a function is called").clone();
        let is_tried = function.body().is_some_and(|body| body.file.is_own) && !function.is_library;
        if !is_tried || lacks.is_empty() {
            return;
        }
        let places: Vec<Place> = lacks.iter().map(|(place, _)| *place).collect();
        let variation = Variation::Lacks(places.clone());
        let early = || {
            let mut copy = function.clone();
            copy.closure_mut().lacks.clone_from(&places);
            copy
        };
        if !self.passes_as(callee, variation, early, || function.clone()) {
            self.report(node, Code::UseBeforeAssign, || {
                let names: BTreeSet<&str> = lacks.iter().map(|(_, name)| &name[..]).collect();
                let names = names.into_iter().collect::<Vec<_>>().join("` or `");
                format!("the function reads `{names}`, which may not have a value yet")
            });
        }
    }

    /// The variables, and the fields of tables in variables, that only later code gives a value.
    fn lacking(&self) -> Vec<(Place, String)> {
        let state = self.copy_state();
        let maybe_nil = |change: &Change| match change {
            Change::Holds(place, t) if self.has_nil(t) => Some(*place),
            _ => None,
        };
        let places: BTreeSet<Place> = state.changes().filter_map(maybe_nil).collect();
        if places.is_empty() {
            return Vec::new();
        }
        let (file, frame) = (self.current(), self.frame());
        let visible = frame.visible.borrow().clone();
        let variables = visible.into_iter().map(|binding| (self.root(binding), binding));
        let variables: BTreeMap<Place, BindingId> = variables.collect();
        let name_of = |binding: BindingId| {
            String::from_utf8_lossy(&file.source.names.variable(binding).name).into_owned()
        };
        let lacks = |place: Place| {
            if let Some(binding) = variables.get(&place) {
                return self.unset(*binding).map(|_| name_of(*binding));
            }
            let (base, step) = (self.places.borrow().base(place)?, self.places.borrow().step(place).cloned());
            let (binding, Some(Step::Field(field))) = (*variables.get(&base)?, step) else { return None };
            let table = self.fact(base).unwrap_or_else(|| self.binding_type(binding));
            let declared = self.member_type(&table, &self.text_literal(field.clone()))?;
            self.if_unset(declared, place)?;
            Some(format!("{}.{}", name_of(binding), String::from_utf8_lossy(&field)))
        };
        places.into_iter().filter_map(|place| Some((place, lacks(place)?))).collect()
    }

    /// Whether the body of a function passes with `to` in place of the type `from` of parameter
    /// `i`.
    pub(super) fn passes_with(&self, callee: &Type, i: usize, from: &Type, to: &Type) -> bool {
        if from == to {
            return true;
        }
        let with = |t: Type| {
            let mut copy = callee.function().expect("only a function is called").clone();
            // The body may still put another table in the parameter itself.
            (copy.params[i].ty, copy.params[i].contextual) = (Some(t), true);
            copy
        };
        // Each run of the code around a function can make the type of its parameter again. Without
        // a name of its own for this trial, the check of tuis.nvim took 10 s in place of 2.4 s.
        let is_readonly = to.writable.as_ref() == Some(from);
        let variation = if is_readonly { Variation::Readonly(i) } else { Variation::Param(i, to.id) };
        self.passes_as(callee, variation, || with(to.clone()), || with(self.writable(from)))
    }

    /// Whether the body of a generic function passes with what its type parameters stand for in
    /// a call. Only a key that can name several fields makes a difference.
    pub(super) fn takes_keys(&self, callee: &Type, solved: &Subst) -> bool {
        let function = callee.function().expect("only a function is called").clone();
        let has_several = |var: &Type| var.is_key() && self.members(&solved[var]).len() > 1;
        let is_tried = function.body().is_some_and(|body| body.file.is_own) && !function.is_library;
        if !is_tried || !function.tparams.iter().any(has_several) {
            return true;
        }
        let types = function.tparams.iter().map(|var| solved[var].id).collect();
        self.passes_as(callee, Variation::Solved(types), || self.as_solved(callee, solved), || function.clone())
    }

    /// A generic function in which each type parameter is what it stands for in a call.
    pub(super) fn as_solved(&self, callee: &Type, solved: &Subst) -> Function {
        let mut copy = self.subst(callee, solved).function().expect("it stays a function").clone();
        let closure = copy.closure_mut();
        let vars = closure.vars.iter().map(|(name, t)| (name.clone(), self.subst(t, solved)));
        closure.vars = Rc::new(vars.collect());
        copy
    }

    /// Whether the body of the function that `changed` makes has no errors that the `usual` one
    /// lacks, and returns nothing else than `callee`. `variation` names the change.
    fn passes_as(
        &self,
        callee: &Type,
        variation: Variation,
        changed: impl Fn() -> Function,
        usual: impl Fn() -> Function,
    ) -> bool {
        let function = callee.function().expect("only a function is called").clone();
        let closure = function.closure.as_ref().expect("only a function with a body is tried");
        let body = &closure.body;
        let (trials, trying) = (&body.file.learned.trials, &body.file.learned.trying);
        let (tried, key) = ((body.node, variation.param()), (body.node, variation));
        if let Some(known) = trials.borrow().get(&key) {
            return *known;
        }
        // A function that calls itself is judged by the rest of its body. Each run can make new
        // types for that call, so the trials inside each other would not come to an end.
        if !trying.borrow_mut().insert(tried) {
            return true;
        }
        let rets = self.returns(callee);
        self.log_question(&function, &key.1);
        let outcome = self.try_body(changed());
        let count = if closure.stated { 0 } else { rets.first().map_or(1, |first| first.items.len().max(1)) };
        let mut passes = (0..count).all(|at| self.is_sub(&self.at(&outcome.rets, at), &self.at(&rets, at)));
        if passes && (outcome.keeps || !outcome.errors.is_empty()) {
            self.log("ask", || "are the errors there without the change too?".into());
            let usual = self.try_body(usual());
            let is_usual = |error| usual.errors.contains_key(error);
            passes = (usual.keeps || !outcome.keeps) && outcome.errors.keys().all(is_usual);
        }
        self.log("answer", || if passes { "yes" } else { "no" }.into());
        trying.borrow_mut().remove(&tried);
        trials.borrow_mut().insert(key, passes);
        passes
    }

    /// The trial whose own body runs now, with every type known. The bodies that it calls and
    /// the first passes of its loops only learn.
    pub(super) fn trial_here(&self) -> Option<Rc<Trial>> {
        self.trial().filter(|_| self.flow().mode.get() == Mode::Report)
    }

    /// Notes that a value goes to a place of the type `want`.
    pub(super) fn note_place(&self, node: NodeId, got: &Type, want: &Type) {
        if !holds_any(want) && !want.is_unknown() && !self.has_vars(want) {
            self.note_use(node, got, |uses| uses.places.push(want.clone()));
        }
    }

    /// Notes that a test finds out whether a value is a `kept`.
    pub(super) fn note_tested(&self, node: NodeId, got: &Type, kept: &Type) {
        if !kept.is_any() && !kept.is_never() {
            self.note_use(node, got, |uses| uses.tested.push(kept.clone()));
        }
    }

    fn note_use(&self, node: NodeId, got: &Type, add: impl FnOnce(&mut Uses)) {
        if got.is_any() && let (Some(trial), Some(place)) = (self.trial_here(), self.place(node)) {
            add(trial.uses.borrow_mut().entry(place).or_default());
        }
    }

    /// Whether a trial met a table that exists outside it.
    pub(super) fn is_outside(&self, shape: &Type) -> bool {
        self.trial().is_some_and(|trial| shape.id < trial.first_id)
    }

    /// Notes that the body of a trial keeps a value in a place that outlives the call and
    /// holds the type `known`.
    pub(super) fn note_kept(&self, known: Option<Type>, got: &Type) {
        let Some(trial) = self.trial_here() else { return };
        if known.is_some_and(|known| !self.is_sub(got, &known)) {
            trial.keeps.set(true);
        }
    }
}
