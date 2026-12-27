//! What is known at one point of a function: the type of each place, such as `opts` or
//! `opts.on_done`, and what testing one place says about others.
use super::Checker;
use super::place::{Place, Step};
use super::types::{Pack, Type};
use crate::parser::NodeId;
use std::collections::BTreeMap;
use std::rc::Rc;

/// What a variable's truth stands for.
pub struct Condition {
    pub node: NodeId,
    pub uses: Vec<Place>,
}

/// The values of one call, which vary together.
pub struct Group {
    /// Each place, by its position among the values.
    pub places: Rc<Vec<(usize, Place)>>,
    pub packs: Vec<Pack>,
}

/// Why no run reaches a point.
#[derive(Clone, Copy, PartialEq)]
pub enum Dead {
    /// A statement before it never ends, or leaves the block.
    Stopped,
    /// The types leave no value for it, as after a test for each value of `'a'|'b'`. The code
    /// can still guard against a caller without types.
    NoValue,
}

#[derive(Clone, Default)]
pub struct State {
    pub facts: BTreeMap<Place, Type>,
    pub conditions: BTreeMap<Place, Rc<Condition>>,
    pub groups: BTreeMap<Place, Rc<Group>>,
    /// Why no run reaches this point, or None when one does.
    pub dead: Option<Dead>,
}

impl State {
    pub fn dead() -> State {
        State { dead: Some(Dead::Stopped), ..State::default() }
    }

    /// Forgets each place that is stale, and what a variable's truth says about it.
    fn forget_where(&mut self, is_stale: impl Fn(Place, Option<&Type>) -> bool) {
        let facts = &self.facts;
        self.conditions.retain(|_, condition| !condition.uses.iter().any(|place| is_stale(*place, facts.get(place))));
        self.facts.retain(|place, fact| !is_stale(*place, Some(fact)));
    }
}

/// What is left of the same call's results when one of two branches ran.
fn either_group(a: &Rc<Group>, b: &Rc<Group>) -> Rc<Group> {
    if Rc::ptr_eq(a, b) {
        return a.clone();
    }
    let mut packs = a.packs.clone();
    packs.extend(b.packs.iter().filter(|pack| !a.packs.contains(pack)).cloned());
    Rc::new(Group { places: a.places.clone(), packs })
}

impl Checker {
    /// Forgets the places inside `place`, and `place` itself.
    pub(super) fn forget_place(&self, state: &mut State, place: Place) {
        let places = self.places.borrow();
        state.facts.retain(|other, _| !places.depends(*other, place));
        state.conditions.retain(|other, condition| {
            *other != place && !condition.uses.iter().any(|part| places.depends(*part, place))
        });
        state.groups.remove(&place);
    }

    /// Forgets what is known about fields that other code may assign: those in `written`, by
    /// the step that leads to them, or all of them.
    pub(super) fn forget_fields(&self, state: &mut State, written: Option<&BTreeMap<Step, Type>>) {
        let step_of = |place| self.places.borrow().step(place).cloned();
        state.forget_where(|place, fact| {
            let Some(step) = step_of(place) else { return false };
            let Some(written) = written else { return true };
            let Some(value) = written.get(&step) else { return false };
            let Some(fact) = fact else { return true };
            // A number that is put in `rows[i][j]` is not put in `rows`, whose items are
            // tables, although both are items.
            let may_be_same = step != Step::Item
                || self.non_nil(value).is_never()
                || self.is_sub(&self.widen(fact), &self.widen(value));
            may_be_same && !self.is_sub(value, fact)
        });
    }

    /// Forgets the fields of `table` that disagree with `written`, which one of them now holds.
    pub(super) fn forget_fields_of(&self, state: &mut State, table: Place, written: &Type) {
        let places = self.places.borrow();
        state.forget_where(|place, fact| {
            places.base(place) == Some(table) && fact.is_none_or(|fact| !self.is_sub(written, fact))
        });
    }

    /// Forgets which items a list has, because code may have removed some. Without a list,
    /// this is about every one.
    pub(super) fn forget_items(&self, state: &mut State, list: Option<Place>) {
        let places = self.places.borrow();
        state.forget_where(|place, _| places.goes_through_item(place, list));
    }

    /// What holds after either of two paths.
    pub(super) fn join(&self, a: State, b: State) -> State {
        if a.dead == Some(Dead::Stopped) || a.dead.is_some() && b.dead.is_none() {
            return b;
        }
        if b.dead.is_some() {
            return a;
        }
        let mut out = State::default();
        for (place, t) in &a.facts {
            if let Some(other) = b.facts.get(place) {
                out.facts.insert(*place, self.either(t, other));
            }
        }
        for (place, condition) in a.conditions {
            if b.conditions.get(&place).is_some_and(|other| Rc::ptr_eq(other, &condition)) {
                out.conditions.insert(place, condition);
            }
        }
        let mut merged: Vec<Rc<Group>> = Vec::new();
        for (place, group) in &a.groups {
            let is_same = |other: &&Rc<Group>| Rc::ptr_eq(&other.places, &group.places);
            let Some(other) = b.groups.get(place).filter(is_same) else { continue };
            let known = merged.iter().find(is_same).cloned();
            let both = known.unwrap_or_else(|| {
                merged.push(either_group(group, other));
                merged[merged.len() - 1].clone()
            });
            out.groups.insert(*place, both);
        }
        out
    }
}
