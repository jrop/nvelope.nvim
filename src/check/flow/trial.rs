//! What code may write to a table, and whether a function takes a table as it is.
use super::calls::Argument;
use super::{Errors, Given, Runs, Trial, Visible};
use crate::check::Checker;
use crate::check::layer::Layer;
use crate::check::place::{Place, Step};
use crate::check::relate::{Lookup, Subst};
use crate::check::state::Change;
use crate::check::types::{Function, Kind as TypeKind, Pack, Type};
use crate::literal::Key;
use crate::parser::{BindingId, NodeId};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// The mark in the errors of a trial for a value that outlives the call.
const KEPT: (u32, &str) = (u32::MAX, "kept");

fn read_of(step: &Step, key: &Type) -> Lookup {
    match step {
        Step::Field(name) => Lookup::Name(Key::String(name.clone())),
        Step::Item => Lookup::Type(key.clone()),
    }
}

/// What functions put in tables
impl Checker {
    /// What code may put in a table of the type `want`.
    pub(in crate::check) fn writes_of(&self, want: &Type) -> BTreeMap<Step, Given> {
        let mut out = BTreeMap::new();
        if want.writable.is_some() {
            return out;
        }
        match &want.kind {
            TypeKind::Array(item) => {
                out.insert(Step::Item, Given { key: self.integer(), val: item.clone() });
            }
            TypeKind::Map(key, val) => {
                out.insert(Step::Item, Given { key: key.clone(), val: val.clone() });
            }
            TypeKind::Intersection(parts) => out.extend(parts.iter().flat_map(|part| self.writes_of(part))),
            TypeKind::Shape(_) | TypeKind::Class(..) => {
                for (name, field) in self.fields(want).unwrap_or_default() {
                    if let Key::String(text) = &name {
                        out.insert(Step::Field(text.clone()), Given { key: self.literal(name), val: field.ty });
                    }
                }
            }
            _ => {}
        }
        out.retain(|_, given| !given.val.is_any() && !given.val.is_unknown() && !self.has_vars(&given.val));
        out
    }

    /// What a value has to fit to go in a table with this key: the type of each place that the
    /// key can be, such as every item of a tuple. A key of the type `string` can be any name, so
    /// it says only that the value is one of the fields.
    pub(super) fn places_of(&self, table: &Type, key: &Lookup) -> Vec<Type> {
        let keys: Vec<Lookup> = match key {
            Lookup::Name(_) => vec![key.clone()],
            Lookup::Type(key) => self.members(key).into_iter().map(Lookup::from).collect(),
        };
        let places = |member: &Type| -> Vec<Type> {
            let reads = keys.iter().filter_map(|key| Some((key, self.member(member, key)?)));
            let each = reads.flat_map(|(key, (held, is_indexed))| match (&member.kind, key) {
                (TypeKind::Tuple(pack), Lookup::Type(_)) => pack.items.iter().chain(&pack.rest).cloned().collect(),
                _ => vec![self.optional_if(held, is_indexed)],
            });
            each.collect()
        };
        self.members(table).iter().flat_map(places).collect()
    }

    /// Whether code can put `val` in a table. An item can go away, because each read of one
    /// expects that. A field that has to be there cannot, also when a key names it.
    pub(in crate::check) fn may_hold(&self, table: &Type, step: &Step, key: &Type, val: &Type) -> bool {
        let is_item = *step == Step::Item && key.string_literal().is_none();
        let places = self.places_of(table, &read_of(step, key));
        places.into_iter().all(|held| self.is_sub(val, &self.optional_if(held, is_item)))
    }

    /// The items of a table without a declared type, which has none until code adds one.
    pub(super) fn items_so_far(&self, table: &Type, key: &Type) -> Type {
        let known = self.member_type(table, &Lookup::Type(key.clone())).filter(|items| !items.is_any());
        known.unwrap_or_else(|| self.never())
    }

    /// Whether a table without a declared type already has a place for a value.
    pub(super) fn has_room(&self, table: &Type, step: &Step, given: &Given) -> bool {
        match step {
            Step::Field(_) => self.may_hold(table, step, &given.key, &given.val),
            Step::Item => self.is_sub(&self.non_nil(&given.val), &self.items_so_far(table, &given.key)),
        }
    }

    fn widen_shape(&self, t: &Type, step: &Step, key: &Type, val: &Type) {
        let shape = t.shape().expect("only a shape gets fields");
        if let Step::Field(name) = step {
            if !self.may_hold(t, step, key, val) {
                self.add_field(t, &Key::String(name.clone()), val, false, false, None);
            }
            return;
        }
        self.add_entry(t, key, val);
        if self.is_outside(t) || !self.is_sub(&self.integer(), key) {
            return;
        }
        let mut fields = shape.fields.borrow().clone();
        for (_, field) in fields.iter_mut().filter(|(name, _)| matches!(name, Key::Number(_))) {
            field.ty = self.either(&field.ty, val);
        }
        *shape.fields.borrow_mut() = fields;
    }

    /// Gives each alternative of `t` without a declared type what code can put there.
    pub(super) fn put(&self, t: &Type, step: &Step, key: &Type, val: &Type) {
        for member in self.members(t).iter().filter(|member| member.open_shape().is_some()) {
            self.widen_shape(member, step, key, val);
        }
    }
}

/// Trials
impl Checker {
    /// Reports what is wrong in the body of a function for a call that one of its overloads
    /// allows.
    pub(super) fn check_overloads(&self, function: &Function) {
        for overload in &function.overloads {
            let call = overload.function().expect("an overload is a function").clone();
            let mut copy = function.clone();
            for (i, param) in copy.params.iter_mut().enumerate() {
                let given = call.params.get(i).map(|given| self.param_type(given));
                let given = given.or_else(|| call.vararg.as_ref().map(|vararg| self.optional(vararg)));
                (param.ty, param.optional, param.contextual) = (Some(given.unwrap_or_else(|| self.nil())), false, true);
            }
            (copy.stated, copy.rets) = (call.rets.is_some(), call.rets);
            let (errors, _) = self.try_body(copy);
            for ((_, code), (span, message)) in errors {
                let at = || format!("{message}, in a call as `{}`", self.show(overload));
                self.report_at(span, code, at, || None);
            }
        }
    }

    /// Runs the body of a copy of a function, and returns its errors and what it returns.
    fn try_body(&self, mut copy: Function) -> (Errors, Rc<Vec<Pack>>) {
        if !copy.stated {
            copy.rets = None;
        }
        copy.ran = None;
        copy.is_running = Rc::new(Cell::new(copy.is_running.get()));
        let body = copy.body.clone().expect("only a function with a body is tried");
        let outside: Option<Visible> = copy.env.as_ref().map(|env| env.visible.clone());
        let tried = self.new_fn(copy);
        let (flow, learned) = (&self.flow, &body.file.learned);
        let trial = Rc::new(Trial {
            file: body.file.clone(),
            body: body.node,
            outside,
            quiet: flow.quiet.get() + 1,
            first_id: tried.id,
            errors: RefCell::default(),
        });
        let over = Rc::new(Runs::over(&learned.runs.borrow()));
        let runs = learned.runs.replace(over);
        let over = Rc::new(Layer::over(&learned.info.borrow()));
        let info = learned.info.replace(over);
        let shapes = learned.shapes.take();
        let (outer, recording) = (flow.trial.replace(Some(trial.clone())), flow.recording.replace(true));
        self.run_body(&tried, true);
        *learned.runs.borrow_mut() = runs;
        *learned.info.borrow_mut() = info;
        *learned.shapes.borrow_mut() = shapes;
        *flow.trial.borrow_mut() = outer;
        flow.recording.set(recording);
        let rets = tried.function().and_then(|function| function.rets.clone());
        (trial.errors.take(), rets.unwrap_or_default())
    }

    /// Whether a function takes a table of the type `got` as its argument `i`, also when the
    /// type of the parameter lets it write more. That is so when its body only reads the table,
    /// or passes with a parameter of the type `got`.
    pub(in crate::check) fn takes_table(&self, callee: &Type, i: usize, got: &Type) -> bool {
        let function = callee.function().expect("only a function is called").clone();
        let Some(param) = function.params.get(i) else { return true };
        let Some(body) = function.body.as_ref().filter(|_| !function.is_library) else { return false };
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
            if self.calls_of(callee).is_some_and(|calls| calls.params.borrow().contains(&(i as isize))) {
                self.check_lacks(argument.node, callback, &lacking);
            }
        }
    }

    fn check_lacks(&self, node: NodeId, callee: &Type, lacks: &[(Place, String)]) {
        let function = callee.function().expect("only a function is called").clone();
        let is_tried = function.body.as_ref().is_some_and(|body| body.file.is_own) && !function.is_library;
        if !is_tried || lacks.is_empty() {
            return;
        }
        let places: Vec<Place> = lacks.iter().map(|(place, _)| *place).collect();
        let key = (None, Some(self.text_literal(format!("nvelope: lacks {places:?}")).id));
        let early = || Function { lacks: places.clone(), ..function.clone() };
        if !self.passes_as(callee, key, early, || function.clone()) {
            self.report(node, "use-before-assign", || {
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
            let declared = self.member_type(&table, &Lookup::Name(Key::String(field.clone())))?;
            self.if_unset(declared, place)?;
            Some(format!("{}.{}", name_of(binding), String::from_utf8_lossy(&field)))
        };
        places.into_iter().filter_map(|place| Some((place, lacks(place)?))).collect()
    }

    /// Whether the body of a function passes with `to` in place of the type `from` of parameter
    /// `i`.
    fn passes_with(&self, callee: &Type, i: usize, from: &Type, to: &Type) -> bool {
        if from == to {
            return true;
        }
        let with = |t: Type| {
            let mut copy = callee.function().expect("only a function is called").clone();
            // The body may still put another table in the parameter itself.
            (copy.params[i].ty, copy.params[i].contextual) = (Some(t), true);
            copy
        };
        // Each run of the code around a function can make the type of its parameter again.
        let key = (Some(i), if to.writable.as_ref() == Some(from) { None } else { Some(to.id) });
        self.passes_as(callee, key, || with(to.clone()), || with(self.writable(from)))
    }

    /// Whether the body of a generic function passes with what its type parameters stand for in
    /// a call. Only a key that can name several fields makes a difference.
    pub(super) fn takes_keys(&self, callee: &Type, solved: &Subst) -> bool {
        let function = callee.function().expect("only a function is called").clone();
        let has_several = |var: &Type| var.is_key() && self.members(&solved[var]).len() > 1;
        let is_tried = function.body.as_ref().is_some_and(|body| body.file.is_own) && !function.is_library;
        if !is_tried || !function.tparams.iter().any(has_several) {
            return true;
        }
        let types = function.tparams.iter().map(|var| solved[var].clone()).collect();
        let call = || {
            let mut copy = self.subst(callee, solved).function().expect("it stays a function").clone();
            let vars = copy.vars.iter().map(|(name, t)| (name.clone(), self.subst(t, solved)));
            copy.vars = Rc::new(vars.collect());
            copy
        };
        self.passes_as(callee, (None, Some(self.pack(Pack::of(types)).id)), call, || function.clone())
    }

    /// Whether the body of the function that `changed` makes has no errors that the `usual` one
    /// lacks, and returns nothing else than `callee`. `key` names the change.
    fn passes_as(
        &self,
        callee: &Type,
        key: (Option<usize>, Option<u32>),
        changed: impl Fn() -> Function,
        usual: impl Fn() -> Function,
    ) -> bool {
        let function = callee.function().expect("only a function is called").clone();
        let body = function.body.as_ref().expect("only a function with a body is tried");
        let (trials, trying) = (&body.file.learned.trials, &body.file.learned.trying);
        let (tried, key) = ((body.node, key.0), (body.node, key.0, key.1));
        if let Some(known) = trials.borrow().get(&key) {
            return *known;
        }
        // A function that calls itself is judged by the rest of its body. Each run can make new
        // types for that call, so the trials inside each other would not come to an end.
        if !trying.borrow_mut().insert(tried) {
            return true;
        }
        let rets = self.returns(callee);
        let (errors, given) = self.try_body(changed());
        let count = if function.stated { 0 } else { rets.first().map_or(1, |first| first.items.len().max(1)) };
        let mut passes = (0..count).all(|at| self.is_sub(&self.at(&given, at), &self.at(&rets, at)));
        if passes && !errors.is_empty() {
            let (usual, _) = self.try_body(usual());
            passes = errors.keys().all(|error| usual.contains_key(error));
        }
        trying.borrow_mut().remove(&tried);
        trials.borrow_mut().insert(key, passes);
        passes
    }

    /// The trial whose own body runs now, with every type known. The bodies that it calls and
    /// the first passes of its loops are quieter.
    pub(super) fn trial_here(&self) -> Option<Rc<Trial>> {
        self.trial().filter(|trial| trial.quiet == self.flow.quiet.get())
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
            trial.errors.borrow_mut().insert(KEPT, Default::default());
        }
    }
}
