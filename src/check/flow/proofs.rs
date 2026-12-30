//! What a call proves about its arguments. The body of the function runs with the types that
//! the call gives, and what it knows about its parameters where it returns holds for the caller.
use super::calls::Argument;
use crate::check::{Checker, Code};
use crate::check::place::Place;
use crate::check::relate::Subst;
use crate::check::state::{Branches, Dead, State, Told};
use crate::check::types::{Kind as TypeKind, Type};
use crate::parser::{Kind, NodeId};
use std::rc::Rc;

/// The types of some arguments, by their position.
type Facts = Vec<(usize, Type)>;

/// A body, with the types of the arguments that it tests and what its type parameters stand for.
/// Types are named by their `id`.
pub type Tried = (NodeId, Vec<(usize, u32)>, Vec<u32>);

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
    pub(super) fn note_exit(&self, node: NodeId, value: &Type, mut exit: Branches) {
        let frame = self.frame();
        let trial = self.trial_here().filter(|trial| frame.body == Some(trial.body));
        if trial.is_none() && frame.cast.is_none() {
            return;
        }
        if self.truthy(value).is_never() {
            exit.yes = State::dead(Dead::Stopped);
        }
        if self.falsy(value).is_never() {
            exit.no = State::dead(Dead::Stopped);
        }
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

    /// Notes that the body tests a parameter, so what it knows may help its callers.
    pub(super) fn note_test(&self, place: Place) {
        let frame = self.frame();
        let param = frame.params.borrow().get(&place).and_then(|i| usize::try_from(*i).ok());
        frame.summary.tested.borrow_mut().extend(param);
    }
}

/// Calls
impl Checker {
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
    fn proof_of(&self, callee: &Type, solved: &Subst, arguments: &[Argument]) -> Rc<Proof> {
        let function = callee.function().expect("only a function is called").clone();
        let Some((name, to)) = &function.cast else { return self.proof_in_body(callee, solved, arguments) };
        let Some(i) = function.params.iter().rposition(|param| param.name == *name) else { return Rc::default() };
        let Some(given) = arguments.get(i).map(|argument| self.type_of(argument)) else { return Rc::default() };
        let to = self.subst(to, solved);
        let no = self.filter(&given, |member| !member.is_nil() || !self.has_nil(&to));
        Rc::new(Proof { yes: Some(vec![(i, to)]), no: Some(vec![(i, no)]) })
    }

    /// A method is left out, because a child class can have another one.
    fn proof_in_body(&self, callee: &Type, solved: &Subst, arguments: &[Argument]) -> Rc<Proof> {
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
        let given: Facts = tested
            .filter(|i| !self.is_param_written(&function, *i))
            .filter_map(|i| Some((i, self.type_of(arguments.get(i)?))))
            .filter(|(_, t)| says_more(t))
            .collect();
        if given.is_empty() {
            return Rc::default();
        }
        let types = given.iter().map(|(i, t)| (*i, t.id)).collect();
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
        for (i, t) in &given {
            let param = &mut copy.params[*i];
            (param.ty, param.optional, param.contextual) = (Some(t.clone()), false, true);
        }
        let exits = self.try_body(copy).exits;
        let facts = |state: &State| -> Option<Facts> {
            let known = given.iter().filter_map(|(i, t)| {
                let fact = self.fact_in(state, self.param_place(callee, *i)?)?;
                (fact != *t && !fact.is_never()).then_some((*i, fact))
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

    /// What holds after an argument, whose value the code computed, when it is truthy and when it
    /// is not.
    fn split_argument(&self, node: NodeId) -> Branches {
        let file = self.current();
        match file.tree().kind(file.tree().strip(node)) {
            Kind::Binary { .. } | Kind::Unary { .. } => self.quietly(|| self.test(node, None).1),
            _ => self.split(node),
        }
    }

    fn believe_facts(&self, facts: &Facts, arguments: &[Argument]) {
        for (i, t) in facts {
            let argument = &arguments[*i];
            let given = self.type_of(argument);
            let is_new = |part: fn(&Checker, &Type) -> Type| part(self, t).is_never() && !part(self, &given).is_never();
            if is_new(|checker, t| checker.falsy(t)) {
                self.swap_state(self.split_argument(argument.node).yes);
            } else if is_new(|checker, t| checker.truthy(t)) {
                self.swap_state(self.split_argument(argument.node).no);
            }
            self.narrow_place(argument.node, false, |known| self.narrowed(known, t));
        }
    }

    /// What a call proves about the places in its arguments, as they are before the call changes
    /// anything.
    pub(super) fn proves(&self, callee: &Type, solved: &Subst, arguments: &[Argument]) -> Option<Proven> {
        let proof = self.proof_of(callee, solved, arguments);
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
        frame.proofs.borrow_mut().remove(&call);
        let Some(Proven { always, by_result }) = proven else { return };
        let changes = self.copy_state().changes_after(before);
        let fresh = |told: Told| {
            let is_fresh = |(place, t): &(_, Type)| !changes.iter().any(|change| self.undoes(change, *place, Some(t)));
            Told { facts: told.facts.into_iter().filter(is_fresh).collect(), dead: told.dead }
        };
        self.believe(&fresh(always));
        frame.proofs.borrow_mut().insert(call, by_result.map(fresh));
    }
}
