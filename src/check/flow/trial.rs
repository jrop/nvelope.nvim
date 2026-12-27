//! What a call puts in its arguments, and whether a function only reads a table.
use super::calls::Argument;
use super::{Effects, Given, GivenTo, Runs, Trial, Visible};
use crate::check::Checker;
use crate::check::layer::Layer;
use crate::check::place::Step;
use crate::check::relate::Lookup;
use crate::check::types::{Function, Kind as TypeKind, Pack, Type};
use crate::literal::Key;
use crate::parser::NodeId;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet};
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
    /// Reports a call that can write the table of an argument.
    pub(super) fn change(&self, argument: &Argument) {
        let t = self.type_of(argument);
        if self.is_readonly(&t) {
            self.report(argument.node, "param-type-mismatch", || {
                format!("the function can change this `{}`", self.show(&t))
            });
        }
    }

    /// Records what the current function puts in the table of one of its parameters.
    pub(super) fn give(&self, table: NodeId, step: &Step, key: &Type, val: &Type) {
        let param = self.place(table).and_then(|place| self.frame().params.get(place));
        let Some((given, index)): Option<(GivenTo, isize)> = param else { return };
        let mut given = given.borrow_mut();
        let fields = given.entry(index).or_default();
        if val.is_any() {
            return;
        }
        let known = fields.get(step);
        let now = Given {
            key: known.map_or_else(|| key.clone(), |known| self.either(&known.key, key)),
            val: known.map_or_else(|| val.clone(), |known| self.either(&known.val, val)),
        };
        fields.insert(step.clone(), now);
    }

    /// What code may put in a table of the type `want`.
    fn writes_of(&self, want: &Type) -> BTreeMap<Step, Given> {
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

    /// Whether code can put `val` in a table. An item can go away, because each read of one
    /// expects that. A field that has to be there cannot, also when a key names it.
    fn may_hold(&self, table: &Type, step: &Step, key: &Type, val: &Type) -> bool {
        let Some((held, is_indexed)) = self.member(table, &read_of(step, key)) else { return true };
        self.is_sub(val, &self.optional_if(held, is_indexed || (*step == Step::Item && key.string_literal().is_none())))
    }

    /// What a function with a parameter of the type `want` may put in an argument of the type
    /// `got`. Of several alternatives, the one that `got` allows counts.
    fn allowed_writes(&self, want: &Type, got: &Type) -> BTreeMap<Step, Given> {
        let got = self.non_nil(got);
        let mut first = None;
        for alternative in self.members(want) {
            if alternative.is_nil() || !self.is_sub(&got, &alternative) {
                continue;
            }
            let writes = self.writes_of(&alternative);
            let fits = writes.iter().all(|(step, given)| {
                self.may_hold(&got, step, &given.key, &given.val)
            });
            if fits {
                return writes;
            }
            first.get_or_insert(writes);
        }
        first.unwrap_or_default()
    }

    /// What a call puts in its arguments. A `string[]` fits a parameter of the type
    /// `(string|integer)[]`, but a function that adds an integer would leave the caller with a
    /// list that is not a `string[]`. So a declared type is an error, and a table without one
    /// gets the wider type.
    pub(super) fn receive(&self, callee: &Type, arguments: &[Argument]) {
        let function = callee.function().expect("only a function is called").clone();
        let Some(body) = &function.body else {
            if !function.is_library {
                self.receive_allowed(&function, arguments);
            }
            return;
        };
        if !body.file.is_own {
            return;
        }
        for (i, argument) in arguments.iter().enumerate() {
            let t = self.type_of(argument);
            if self.is_readonly(&t) && !self.leaves_alone(callee, i, &t) {
                self.change(argument);
            }
        }
        self.effects_of(callee, &mut HashSet::new(), &mut Effects::default());
        let given = body.file.learned.runs.borrow().given.get(&body.node);
        let given = given.map(|given| given.borrow().clone()).unwrap_or_default();
        for (index, fields) in given {
            let argument = usize::try_from(index).ok().and_then(|index| arguments.get(index));
            let Some(argument) = argument.filter(|_| !(function.is_method && index == 0)) else { continue };
            for (step, given) in &fields {
                if !self.has_vars(&given.val) {
                    self.put(argument, step, &given.key, &given.val);
                }
            }
        }
    }

    /// What a function whose type is all that is known may put in its arguments: everything
    /// that its parameters allow.
    fn receive_allowed(&self, function: &Function, arguments: &[Argument]) {
        for (param, argument) in function.params.iter().zip(arguments) {
            let Some(want) = &param.ty else { continue };
            for (step, given) in self.allowed_writes(want, &self.type_of(argument)) {
                self.put(argument, &step, &given.key, &given.val);
            }
        }
    }

    fn widen_shape(&self, t: &Type, step: &Step, key: &Type, val: &Type) {
        if self.is_outside(t) {
            return;
        }
        let shape = t.shape().expect("only a shape gets fields");
        if let Step::Field(name) = step {
            let name = Key::String(name.clone());
            let is_known = shape.fields.borrow().contains_key(&name);
            if is_known {
                self.add_field(t, &name, val, false, false, None);
            }
            return;
        }
        self.add_entry(t, key, val);
        if !self.is_sub(&self.integer(), key) {
            return;
        }
        let mut fields = shape.fields.borrow().clone();
        for (_, field) in fields.iter_mut().filter(|(name, _)| matches!(name, Key::Number(_))) {
            field.ty = self.either(&field.ty, val);
        }
        *shape.fields.borrow_mut() = fields;
    }

    pub(super) fn put(&self, argument: &Argument, step: &Step, key: &Type, val: &Type) {
        self.give(argument.node, step, key, val);
        self.write_any_field(argument.node, key, val);
        for member in self.members(&self.type_of(argument)) {
            if member.open_shape().is_some() {
                self.widen_shape(&member, step, key, val);
                continue;
            }
            if member.is_any() || member.is_nil() || member.writable.is_some() {
                continue;
            }
            if !self.may_hold(&member, step, key, val) {
                self.report(argument.node, "param-type-mismatch", || {
                    format!("the function can put `{}` in this `{}`", self.show(val), self.show(&member))
                });
            }
        }
    }
}

/// Trials
impl Checker {
    /// Runs the body of a function with parameter `i` as `t`, and returns its errors and what
    /// it returns.
    fn try_with(&self, callee: &Type, i: usize, t: Type) -> (super::Errors, Rc<Vec<Pack>>) {
        let mut copy = callee.function().expect("only a function is tried").clone();
        copy.params[i].ty = Some(t);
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

    /// Whether a function only reads its argument `i`, which has the read-only type `got`. That
    /// is so when its body has no new errors with a read-only parameter.
    fn leaves_alone(&self, callee: &Type, i: usize, got: &Type) -> bool {
        let function = callee.function().expect("only a function is called").clone();
        let Some(param) = function.params.get(i) else { return true };
        // Calls say what an untyped parameter is, so its body is checked with that.
        if param.ty.is_none() && self.trial().is_none() {
            return true;
        }
        let from = param.ty.as_ref().unwrap_or(got);
        let to = self.readonly_with_vars(from);
        if param.ty.is_some() && *from == to {
            return true;
        }
        let body = function.body.as_ref().expect("the function has a body");
        let trials = &body.file.learned.trials;
        let key = (body.node, i, from.id);
        if let Some(known) = trials.borrow().get(&key) {
            return *known;
        }
        // A function that calls itself is judged by the rest of its body.
        trials.borrow_mut().insert(key, true);
        let rets = self.returns(callee);
        let (errors, given) = self.try_with(callee, i, to);
        let count = if function.stated { 0 } else { rets.first().map_or(1, |first| first.items.len().max(1)) };
        let mut is_alone = (0..count).all(|at| self.is_sub(&self.at(&given, at), &self.at(&rets, at)));
        if is_alone && !errors.is_empty() {
            let (usual, _) = self.try_with(callee, i, self.writable(from));
            is_alone = errors.is_subset(&usual);
        }
        trials.borrow_mut().insert(key, is_alone);
        is_alone
    }

    /// Whether a trial met a table that exists outside it.
    pub(super) fn is_outside(&self, shape: &Type) -> bool {
        self.trial().is_some_and(|trial| shape.id < trial.first_id)
    }

    /// Notes that the body of a trial keeps a value in a place that outlives the call and
    /// holds the type `known`.
    pub(super) fn note_kept(&self, known: Option<Type>, got: &Type) {
        let Some(trial) = self.trial().filter(|trial| trial.quiet == self.flow.quiet.get()) else { return };
        if known.is_some_and(|known| !self.is_sub(got, &known)) {
            trial.errors.borrow_mut().insert(KEPT);
        }
    }
}
