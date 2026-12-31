//! What a call proves about its arguments. The body of the function runs with the types that
//! the call gives, and what it knows about its parameters where it returns holds for the caller.
use super::Summary;
use super::calls::Argument;
use crate::check::{Checker, Code};
use crate::check::place::Place;
use crate::check::relate::Subst;
use crate::check::state::{Branches, Change, State, Told};
use crate::check::types::{Kind as TypeKind, Type};
use crate::parser::{BindingId, NodeId};
use std::collections::BTreeMap;
use std::rc::Rc;

/// What a body can test, as its caller names it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Subject {
    /// The argument at this position.
    Argument(usize),
    /// A place in a variable that the caller also sees.
    Around(Place),
}

type Facts = Vec<(Subject, Type)>;

/// A body, with the types of what it tests and what its type parameters stand for. Types are
/// named by their `id`.
pub type Tried = (NodeId, Vec<(Subject, Option<u32>)>, Vec<u32>);

/// What the arguments of a call are when its result is truthy, and when it is not. It is None for
/// a result that the function never gives.
#[derive(Default)]
pub struct Proof {
    yes: Option<Facts>,
    no: Option<Facts>,
}

/// The same about the places in the arguments, and what holds after either result.
pub(super) struct Proven {
    always: Told,
    by_result: [Told; 2],
}

/// Where a body returns
impl Checker {
    /// Checks the `@return_cast` where a body returns at `node`, and notes what a trial knows
    /// there. `value` is the type of the first value that the body gives, and `exit` is what holds
    /// when that is truthy, and when it is not.
    pub(super) fn note_exit(&self, node: NodeId, value: &Type, exit: Branches) {
        self.note_left();
        let frame = self.frame();
        let trial = self.trial_here().filter(|trial| frame.body == Some(trial.body));
        if trial.is_none() && frame.cast.is_none() {
            return;
        }
        let exit = self.possible(value, exit);
        if let Some((place, to)) = frame.cast.as_ref().filter(|_| exit.yes.dead.is_none()) {
            let from = self.fact_in(&exit.yes, *place).unwrap_or_else(|| self.unknown());
            if self.may_cast(&from, to) {
                self.check_claim(self.current().tree().span(node), &from, to, || None);
            } else {
                self.report(node, Code::CastTypeMismatch, || self.cast_mismatch(&from, to));
            }
        }
        let Some(trial) = trial else { return };
        let known = trial.exits.take();
        *trial.exits.borrow_mut() = Some(match known {
            Some(known) => Branches { yes: self.join(known.yes, exit.yes), no: self.join(known.no, exit.no) },
            None => exit,
        });
    }

    /// Notes what the variables around the body hold where it returns.
    fn note_left(&self) {
        let frame = self.frame();
        if self.is_dead() {
            return;
        }
        let known = frame.summary.left.take();
        let places: Vec<Place> = match &known {
            Some(known) => known.keys().copied().collect(),
            None => self.rewritten().map(|(_, place)| place).filter(|place| self.is_around(*place)).collect(),
        };
        let left = places.into_iter().filter_map(|place| {
            let now = self.fact(place)?;
            let before = known.as_ref().and_then(|known| known.get(&place));
            Some((place, before.map_or_else(|| now.clone(), |before| self.either(before, &now))))
        });
        *frame.summary.left.borrow_mut() = Some(left.collect());
    }

    /// The variables in sight that some nested function assigns.
    pub(super) fn rewritten(&self) -> impl Iterator<Item = (BindingId, Place)> {
        let visible = self.frame().visible.borrow().clone();
        let written = visible.into_iter().filter(|binding| self.has_closure_writes(*binding));
        written.map(|binding| (binding, self.root(binding)))
    }

    /// Notes that the body tests a parameter, or a variable around it, so what it knows may help its callers.
    pub(super) fn note_test(&self, place: Place) {
        let frame = self.frame();
        let param = frame.params.borrow().get(&place).and_then(|i| usize::try_from(*i).ok());
        if let Some(param) = param {
            frame.summary.tested.borrow_mut().insert(param);
        } else if self.is_around(place) {
            frame.summary.tested_around.borrow_mut().insert(place);
        }
    }
}

/// Calls
impl Checker {
    /// Whether a place has only variables from outside the function that runs.
    pub(super) fn is_around(&self, place: Place) -> bool {
        let Some(body) = self.frame().body else { return false };
        let file = self.current();
        let names = &file.source.names;
        let is_outside = |variable: &u32| match names.variable(BindingId(*variable)).declaration {
            Some(name) => !file.tree().span(body).range().contains(&(file.tree().span(name).start as usize)),
            None => names.self_of.get(&body) != Some(&BindingId(*variable)),
        };
        let variables = self.places.borrow().variables_of(place);
        !variables.is_empty() && variables.iter().all(is_outside)
    }

    /// The values that `known` and `t` both allow, as far as the types can say it.
    pub(super) fn narrowed(&self, known: &Type, t: &Type) -> Type {
        if known.is_any() || known.is_unknown() {
            return t.clone();
        }
        if self.is_sub(known, t) {
            return known.clone();
        }
        if self.is_sub(t, known) {
            return t.clone();
        }
        let rest = self.filter(known, |member| self.overlap(member, t));
        if rest.is_never() { t.clone() } else { rest }
    }

    /// `solved` is what the type parameters of `callee` stand for in the call.
    fn proof_of(&self, name: NodeId, callee: &Type, solved: &Subst, arguments: &[Argument]) -> Rc<Proof> {
        let function = callee.function().expect("only a function is called").clone();
        let Some((name, to)) = &function.cast else { return self.proof_in_body(name, callee, solved, arguments) };
        let Some(i) = function.params.iter().rposition(|param| param.name == *name) else { return Rc::default() };
        let Some(given) = arguments.get(i).map(|argument| self.type_of(argument)) else { return Rc::default() };
        let to = self.subst(to, solved);
        let no = self.filter(&given, |member| !member.is_nil() || !self.has_nil(&to));
        let subject = Subject::Argument(i);
        Rc::new(Proof { yes: Some(vec![(subject, to)]), no: Some(vec![(subject, no)]) })
    }

    /// A method is left out, because a child class can have another one.
    fn proof_in_body(&self, name: NodeId, callee: &Type, solved: &Subst, arguments: &[Argument]) -> Rc<Proof> {
        let function = callee.function().expect("only a function is called").clone();
        let is_read = function.body().is_some_and(|body| body.file.is_own);
        if !is_read || function.is_library || function.is_method() {
            return Rc::default();
        }
        let Some(summary) = self.summary_of(callee) else { return Rc::default() };
        let body = function.body().expect("it has a body").clone();
        let says_more = |t: &Type| {
            t.is_any() || t.is_unknown() || matches!(t.kind, TypeKind::Boolean) || self.members(t).len() > 1
        };
        let tested = summary.tested.borrow().clone().into_iter();
        let arguments = tested
            .filter(|i| !self.is_param_written(&function, *i))
            .filter_map(|i| Some((Subject::Argument(i), Some(self.type_of(arguments.get(i)?)))));
        let around = self.shared_with(name, callee, &summary).into_iter();
        let around = around.map(|place| (Subject::Around(place), self.type_in(place)));
        let given: Vec<(Subject, Option<Type>)> =
            arguments.chain(around).filter(|(_, t)| t.as_ref().is_none_or(says_more)).collect();
        if given.is_empty() {
            return Rc::default();
        }
        let types = given.iter().map(|(subject, t)| (*subject, t.as_ref().map(|t| t.id))).collect();
        let key = (body.node, types, solved.values().map(|t| t.id).collect());
        let learned = &body.file.learned;
        if let Some(known) = learned.proofs.borrow().get(&key) {
            return known.clone();
        }
        // What a function that calls itself proves would rest on itself.
        if !learned.trying.borrow_mut().insert((body.node, None)) {
            return Rc::default();
        }
        let mut copy = self.as_solved(callee, solved);
        for (subject, t) in &given {
            let Some(t) = t else { continue };
            match subject {
                Subject::Argument(i) => {
                    let param = &mut copy.params[*i];
                    (param.ty, param.optional, param.contextual) = (Some(t.clone()), false, true);
                }
                Subject::Around(place) => copy.closure_mut().env.state.add(Change::Holds(*place, t.clone())),
            }
        }
        self.log("ask", || format!("what does a call of `{}` prove?", self.code(name)));
        let exits = self.try_body(copy).exits;
        let facts = |state: &State| -> Option<Facts> {
            let known = given.iter().filter_map(|(subject, t)| {
                let place = match subject {
                    Subject::Argument(i) => self.param_place(callee, *i)?,
                    Subject::Around(place) => *place,
                };
                let fact = self.fact_in(state, place)?;
                (Some(&fact) != t.as_ref() && !fact.is_never()).then_some((*subject, fact))
            });
            state.dead.is_none().then(|| known.collect())
        };
        let proof = Rc::new(exits.map_or_else(Proof::default, |exits| Proof {
            yes: facts(&exits.yes),
            no: facts(&exits.no),
        }));
        learned.trying.borrow_mut().remove(&(body.node, None));
        learned.proofs.borrow_mut().insert(key, proof.clone());
        proof
    }

    /// The places which `callee` tests in the variables around it that are the ones that the
    /// current code sees. Each run of a function has its own variables, so another run can have
    /// made the function that a field or a parameter holds.
    fn shared_with(&self, name: NodeId, callee: &Type, summary: &Summary) -> Vec<Place> {
        let tested = summary.tested_around.borrow();
        tested.iter().filter(|place| self.is_shared(name, callee, **place)).copied().collect()
    }

    fn is_shared(&self, name: NodeId, callee: &Type, place: Place) -> bool {
        if !self.is_of_this_file(callee) {
            return false;
        }
        let file = self.current();
        let variables = self.places.borrow().variables_of(place);
        let is_of_file = variables.iter().all(|variable| file.source.usage.shared.contains(&BindingId(*variable)));
        let name_of = callee.function().and_then(|function| function.closure.as_ref()?.name_of);
        is_of_file || name_of.is_some() && name_of == self.binding(self.meaning(name))
    }

    fn is_of_this_file(&self, callee: &Type) -> bool {
        callee.body().is_some_and(|body| Rc::ptr_eq(&body.file, &self.current()))
    }

    /// What a call of `name` leaves in the variables that the current code sees too.
    pub(super) fn left_by(&self, name: NodeId, callee: &Type) -> BTreeMap<Place, Type> {
        if !self.is_of_this_file(callee) {
            return BTreeMap::new();
        }
        let left = self.summary_of(callee).and_then(|summary| summary.left.borrow().clone()).unwrap_or_default();
        let is_known = |place: &Place, t: &Type| !self.has_vars(t) && self.is_shared(name, callee, *place);
        left.into_iter().filter(|(place, t)| is_known(place, t)).map(|(place, t)| (place, self.widen(&t))).collect()
    }

    /// The type of a place without the code that reads it, or None for a field without a fact.
    fn type_in(&self, place: Place) -> Option<Type> {
        self.fact(place).or_else(|| {
            let variable = self.places.borrow().variable_at(place)?;
            Some(self.binding_type(BindingId(variable)))
        })
    }

    fn believe_facts(&self, facts: &Facts, arguments: &[Argument]) {
        for (subject, t) in facts {
            match subject {
                Subject::Argument(i) => {
                    let argument = &arguments[*i];
                    self.believe_value(argument.node, &self.type_of(argument), t);
                    self.narrow_place(argument.node, false, |known| self.narrowed(known, t));
                }
                Subject::Around(place) => {
                    self.note_test(*place);
                    if let (Some(was), Some(told)) = (self.type_in(*place), self.told_by(&self.copy_state(), *place))
                        && let Some(yes) = self.new_truth(&was, t)
                    {
                        self.believe(&told[usize::from(!yes)]);
                    }
                    self.believe(&Told { facts: vec![(*place, t.clone())], dead: None });
                }
            }
        }
    }

    /// What a call of `name` proves about the places in its arguments and around the function, as
    /// they are before the call changes anything.
    pub(super) fn proves(&self, name: NodeId, callee: &Type, solved: &Subst, arguments: &[Argument]) -> Option<Proven> {
        let proof = self.proof_of(name, callee, solved, arguments);
        if [&proof.yes, &proof.no].into_iter().flatten().all(Vec::is_empty) {
            return None;
        }
        let before = self.copy_state();
        let after = |facts: &Facts| {
            self.believe_facts(facts, arguments);
            self.swap_state(before.clone())
        };
        let (yes, no) = (proof.yes.as_ref().map(after), proof.no.as_ref().map(after));
        let always = match (&yes, &no) {
            (Some(yes), Some(no)) => self.join(yes.clone(), no.clone()),
            (one, other) => one.clone().or(other.clone())?,
        };
        let (yes, no) = (yes.unwrap_or(before.clone()), no.unwrap_or(before.clone()));
        let [always, _] = self.tell(&before, Branches { yes: always, no: State::default() });
        Some(Proven { always, by_result: self.tell(&before, Branches { yes, no }) })
    }

    /// Believes what a call proved, except about the places that it changed after `before`.
    pub(super) fn keep_proof(&self, call: NodeId, before: &State, proven: Option<Proven>) {
        let frame = self.frame();
        frame.told.borrow_mut().remove(&call);
        let Some(Proven { always, by_result }) = proven else { return };
        let after = self.copy_state();
        self.believe(&self.still_told(&after, before, &always));
        let told = by_result.map(|told| self.still_told(&after, before, &told));
        frame.told.borrow_mut().insert(call, (after, told));
    }
}
