//! What is known at one point of a function: a chain of changes, where each one holds for the
//! code after it until a later one undoes it, as an inner scope hides a name of an outer one.
use super::Checker;
use super::place::{Place, Places, Step};
use super::types::{Pack, Type};
use crate::parser::NodeId;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// The expression that a variable was given.
pub struct Condition {
    pub node: NodeId,
    pub uses: Vec<Place>,
    /// What it says about other places when it is truthy, and when it is not.
    pub told: [Told; 2],
}

/// What a test of a variable says about other places.
pub struct Told {
    pub facts: Vec<(Place, Type)>,
    pub dead: Option<Dead>,
}

/// The values of a list of expressions.
pub struct Values {
    pub packs: Vec<Pack>,
    /// For each expression, the state after it, and what its first value says when it is truthy,
    /// and when it is not.
    pub told: Vec<(State, [Told; 2])>,
}

impl Values {
    /// A value that code does not test, such as a class.
    pub fn of(t: Type) -> Values {
        Values { packs: vec![Pack::of(vec![t])], told: Vec::new() }
    }
}

/// Values that vary together, such as those of one call, or two that are equal.
pub struct Group {
    /// Each place, by its position among the values.
    pub places: Rc<Vec<(usize, Place)>>,
    pub packs: Vec<Pack>,
}

impl Group {
    /// The last position of a place among the values.
    pub fn slot_of(&self, place: Place) -> Option<usize> {
        self.places.iter().rev().find(|(_, other)| *other == place).map(|(slot, _)| *slot)
    }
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

/// What code assigns.
#[derive(Clone)]
pub struct Write {
    pub value: Type,
    /// What the place can hold. Another path leads to it only when what is known there fits this.
    pub holds: Type,
}

/// What code may do to tables, whatever variables hold them.
#[derive(Clone, Default)]
pub struct Effects {
    /// What it assigns to fields, by the step that leads to them.
    pub fields: BTreeMap<Step, Write>,
    /// What it assigns in a table with a computed name, which can be any field of that table.
    pub tables: BTreeMap<Place, Type>,
    /// Whether it runs code that nothing describes, which may assign any field.
    pub unknown: bool,
    /// Whether it removes items from a list.
    pub shrinks: bool,
}

/// One thing that the code did, or that a test found out.
#[derive(Clone)]
pub enum Change {
    /// The place has a value of this type.
    Holds(Place, Type),
    /// The variable stands for an expression, so a test of it is a test of that.
    Means(Place, Rc<Condition>),
    OneOf(Place, Rc<Group>),
    /// The place got another value.
    Assigned(Place),
    /// Code changed tables that other places may hold too.
    Did(Rc<Effects>),
}

impl Change {
    /// Whether it can end what was known before it.
    fn can_undo(&self) -> bool {
        matches!(self, Change::Assigned(_) | Change::Did(_))
    }
}

struct Link {
    change: Change,
    before: Option<Rc<Link>>,
    /// How many changes there are up to this one.
    count: usize,
}

impl Drop for Link {
    /// Without this, dropping a long chain would call itself once for each link.
    fn drop(&mut self) {
        let mut next = self.before.take();
        while let Some(mut link) = next.and_then(Rc::into_inner) {
            next = link.before.take();
        }
    }
}

#[derive(Clone, Default)]
pub struct State {
    last: Option<Rc<Link>>,
    /// Why no run reaches this point, or None when one does.
    pub dead: Option<Dead>,
}

/// What holds after an expression that is truthy, and after one that is not.
pub struct Branches {
    pub yes: State,
    pub no: State,
}

impl State {
    pub fn dead(why: Dead) -> State {
        State { last: None, dead: Some(why) }
    }

    pub fn add(&mut self, change: Change) {
        let before = self.last.take();
        let count = before.as_ref().map_or(0, |link| link.count) + 1;
        self.last = Some(Rc::new(Link { change, before, count }));
    }

    fn links(&self) -> impl Iterator<Item = &Rc<Link>> {
        std::iter::successors(self.last.as_ref(), |link| link.before.as_ref())
    }

    /// Each change, the newest first.
    pub fn changes(&self) -> impl Iterator<Item = &Change> {
        self.links().map(|link| &link.change)
    }

    /// The changes that this state has after `base`, the newest first.
    fn since(&self, base: &State) -> impl Iterator<Item = &Change> {
        let count = base.last.as_ref().map_or(0, |link| link.count);
        self.links().take_while(move |link| link.count > count).map(|link| &link.change)
    }

    /// The changes that this state has after `base`, the oldest first.
    pub fn changes_after(&self, base: &State) -> Vec<Change> {
        let mut out: Vec<Change> = self.since(base).cloned().collect();
        out.reverse();
        out
    }

    /// Whether code gave some list an item after `then`.
    pub fn gains_items(&self, then: &State) -> bool {
        let adds = |effects: &Effects| effects.fields.contains_key(&Step::Item);
        self.since(then).any(|change| matches!(change, Change::Did(effects) if adds(effects)))
    }

    /// The point where two states went apart.
    fn fork(&self, other: &State) -> State {
        let (mut a, mut b) = (self.last.as_ref(), other.last.as_ref());
        while let (Some(x), Some(y)) = (a, b) {
            if Rc::ptr_eq(x, y) {
                return State { last: a.cloned(), dead: None };
            }
            if x.count >= y.count {
                a = x.before.as_ref();
            }
            if y.count >= x.count {
                b = y.before.as_ref();
            }
        }
        State::default()
    }
}

impl State {
    /// The names of the fields of a table that got a type.
    pub fn fields_of(&self, table: Place, places: &Places) -> BTreeSet<Vec<u8>> {
        let fields = held(self.changes()).into_iter().filter(|place| places.base(*place) == Some(table));
        let names = fields.filter_map(|place| match places.step(place) {
            Some(Step::Field(name)) => Some(name.clone()),
            _ => None,
        });
        names.collect()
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
    /// Whether nothing that was known about `place` survives `change`. `fact` is its type, when
    /// one is known.
    pub(super) fn undoes(&self, change: &Change, place: Place, fact: Option<&Type>) -> bool {
        match change {
            Change::Holds(..) | Change::Means(..) | Change::OneOf(..) => false,
            Change::Assigned(other) => self.places.borrow().depends(place, *other),
            Change::Did(effects) => self.is_undone_by(effects, place, fact),
        }
    }

    fn is_undone_by(&self, effects: &Effects, place: Place, fact: Option<&Type>) -> bool {
        let about = self.places.borrow().about(place);
        let (place, fact) = about.map_or((place, fact), |other| (other, None));
        self.forgets(effects, place) || self.written(effects, place, fact).next().is_some()
    }

    /// Whether what was known about `place` says nothing after code that did this.
    fn forgets(&self, effects: &Effects, place: Place) -> bool {
        // To compare two types can read another file, which adds places. So no borrow of
        // `places` lives until then.
        let is_length = {
            let places = self.places.borrow();
            let step = places.step(place);
            let is_length = step == Some(&Step::Length);
            if effects.unknown && step.is_some() || effects.shrinks && (is_length || places.goes_through_item(place)) {
                return true;
            }
            is_length
        };
        let ends_list = || effects.fields.get(&Step::Item).is_some_and(|write| self.has_nil(&write.value));
        is_length && ends_list() || self.moves(effects, place)
    }

    /// Whether code that did this may have put another table on the way to `place`.
    fn moves(&self, effects: &Effects, place: Place) -> bool {
        let Some(table) = self.places.borrow().base(place) else { return false };
        let write = self.places.borrow().step(table).and_then(|step| effects.fields.get(step));
        write.is_some_and(|write| self.overlap(&write.value, &self.basic().table)) || self.moves(effects, table)
    }

    /// What `place` may hold in place of `fact` after code that did this. Another path may reach
    /// the same table, and a computed name can be that of any field.
    fn written<'a>(
        &self,
        effects: &'a Effects,
        place: Place,
        fact: Option<&Type>,
    ) -> impl Iterator<Item = &'a Type> {
        let (write, added) = {
            let places = self.places.borrow();
            let write = places.step(place).and_then(|step| effects.fields.get(step));
            (write, places.base(place).and_then(|table| effects.tables.get(&table)))
        };
        // A number that is put in `rows[i][j]` is not put in `rows`, whose items are tables,
        // although both are items.
        let may_be_same = |Write { holds, .. }: &&Write| {
            let fits = |fact| self.is_sub(&self.non_nil(&self.widen(fact)), &self.widen(holds));
            fact.is_none_or(fits) || self.has_vars(holds)
        };
        let is_other = |value: &Type| fact.is_none_or(|fact| !self.is_sub(value, fact));
        let write = write.filter(|write| is_other(&write.value) && may_be_same(write)).map(|write| &write.value);
        write.into_iter().chain(added.filter(|value| is_other(value)))
    }

    /// `t`, or what the code in `later` may have put in its place. It is None when nothing is
    /// known about that.
    fn after_writes<'a>(&self, place: Place, t: &Type, later: impl Iterator<Item = &'a Effects>) -> Option<Type> {
        let mut now = vec![t.clone()];
        for effects in later {
            if self.forgets(effects, place) {
                return None;
            }
            now.extend(self.written(effects, place, Some(t)).cloned());
        }
        // A nil can say that a field still has to get its value, which the code may have given it.
        let is_open = |value: &Type| value.is_any() || value.is_unknown() || self.has_vars(value);
        let is_known = now.len() == 1 || !self.has_nil(t) && !now[1..].iter().any(is_open);
        is_known.then(|| self.union(now))
    }

    /// What `place` may hold when only the type `t` of the field says it. That type leaves out what
    /// code assigned a computed name in its table, because the assignment names no field.
    pub(super) fn with_computed(&self, state: &State, place: Place, t: Type) -> Type {
        let Some(table) = self.places.borrow().base(place) else { return t };
        let mut added = Vec::new();
        for change in state.changes() {
            match change {
                Change::Assigned(other) if self.places.borrow().depends(place, *other) => break,
                Change::Did(effects) => added.extend(effects.tables.get(&table).cloned()),
                _ => {}
            }
        }
        added.retain(|t| !t.is_any() && !t.is_unknown());
        added.push(t);
        self.union(added)
    }

    pub(super) fn fact_in(&self, state: &State, place: Place) -> Option<Type> {
        // Most places have no fact, so what code did counts only once there is one.
        let mut later = Vec::new();
        for change in state.changes() {
            match change {
                Change::Holds(other, t) if *other == place => {
                    if self.places.borrow().about(place).is_none() {
                        return self.after_writes(place, t, later.into_iter());
                    }
                    return (!later.iter().any(|effects| self.is_undone_by(effects, place, None))).then(|| t.clone());
                }
                Change::Did(effects) => later.push(&**effects),
                _ if self.undoes(change, place, None) => return None,
                _ => {}
            }
        }
        None
    }

    pub(super) fn group_in(&self, state: &State, place: Place) -> Option<Rc<Group>> {
        let of_place = state.changes().find_map(|change| match change {
            Change::OneOf(other, group) if *other == place => Some(Some(group.clone())),
            _ => self.undoes(change, place, None).then_some(None),
        });
        of_place.flatten()
    }

    /// The expression that a variable stands for, and the state in which it got it.
    pub(super) fn condition_in(&self, state: &State, variable: Place) -> Option<(Rc<Condition>, State)> {
        let link = state.links().find(|link| match &link.change {
            Change::Means(other, _) | Change::Assigned(other) => *other == variable,
            _ => false,
        })?;
        let Change::Means(_, condition) = &link.change else { return None };
        Some((condition.clone(), State { last: link.before.clone(), dead: None }))
    }

    /// The expression that a variable stands for, when it still means the same.
    pub(super) fn meaning_in(&self, state: &State, variable: Place) -> Option<Rc<Condition>> {
        let (condition, then) = self.condition_in(state, variable)?;
        self.are_unchanged(state, &then, &condition.uses).then_some(condition)
    }

    /// Whether the places still hold in `state` what they held in the earlier `then`.
    pub(super) fn are_unchanged(&self, state: &State, then: &State, places: &[Place]) -> bool {
        let later: Vec<&Change> = state.since(then).filter(|change| change.can_undo()).collect();
        let is_stale = |place: &Place| {
            let fact = self.fact_in(then, *place);
            later.iter().any(|change| self.undoes(change, *place, fact.as_ref()))
        };
        later.is_empty() || !places.iter().any(is_stale)
    }

    /// Whether code gave `place` another value after `then`, whatever happened to its fields.
    pub(super) fn is_assigned(&self, state: &State, then: &State, place: Place) -> bool {
        let places = self.places.borrow();
        state.since(then).any(|change| matches!(change, Change::Assigned(other) if places.depends(place, *other)))
    }

    /// What each result of a test says that was not known before it.
    pub(super) fn tell(&self, before: &State, branches: Branches) -> [Told; 2] {
        [branches.yes, branches.no].map(|branch| {
            let places = held(branch.since(before)).into_iter();
            let facts = places.filter_map(|place| Some((place, self.fact_in(&branch, place)?))).collect();
            Told { facts, dead: branch.dead }
        })
    }

    /// What a test of a variable says about places that did not change since it got its value.
    pub(super) fn told_by(&self, state: &State, variable: Place) -> Option<[Told; 2]> {
        let (condition, then) = self.condition_in(state, variable)?;
        Some(condition.told.each_ref().map(|told| self.still_told(state, &then, told)))
    }

    /// What is left of `told`, which held in `then`, in the later `state`.
    pub(super) fn still_told(&self, state: &State, then: &State, told: &Told) -> Told {
        let is_fresh = |(place, t): &&(Place, Type)| {
            !state.since(then).any(|change| self.undoes(change, *place, Some(t)))
        };
        Told { facts: told.facts.iter().filter(is_fresh).cloned().collect(), dead: told.dead }
    }

    /// What is known about these variables alone.
    pub(super) fn only_about(&self, state: &State, variables: &BTreeSet<Place>) -> State {
        let (mut out, mut done) = (State::default(), BTreeSet::new());
        let (mut conditions, mut groups) = (BTreeSet::new(), BTreeSet::new());
        for change in state.changes() {
            match change {
                Change::Holds(place, _) if variables.contains(place) && done.insert(*place) => out.add(change.clone()),
                Change::Assigned(place) => _ = done.insert(*place),
                Change::Means(place, _) if variables.contains(place) => _ = conditions.insert(*place),
                Change::OneOf(place, _) => _ = groups.insert(*place),
                _ => {}
            }
        }
        let known = held(out.changes());
        for place in conditions {
            if let Some(condition) = self.meaning_in(state, place)
                && condition.uses.iter().all(|place| known.contains(place))
            {
                out.add(Change::Means(place, condition));
            }
        }
        for place in groups {
            if let Some(group) = self.group_in(state, place)
                && group.places.iter().all(|(_, other)| known.contains(other))
            {
                out.add(Change::OneOf(place, group));
            }
        }
        out
    }

    /// What holds after either of two paths.
    pub(super) fn join(&self, a: State, b: State) -> State {
        self.log_dead_end(&a, &b);
        if a.dead == Some(Dead::Stopped) || a.dead.is_some() && b.dead.is_none() {
            return b;
        }
        if b.dead.is_some() {
            return a;
        }
        let fork = a.fork(&b);
        let mut out = fork.clone();
        for side in [&a, &b] {
            let changes: Vec<&Change> = side.since(&fork).collect();
            changes.iter().rev().filter(|change| change.can_undo()).for_each(|change| out.add((*change).clone()));
        }
        for place in held(a.since(&fork).chain(b.since(&fork))) {
            if let (Some(t), Some(other)) = (self.fact_in(&a, place), self.fact_in(&b, place)) {
                // The error of a failed call is `any` only where the code knows that it failed.
                let is_mixed = t != other && [&t, &other].contains(&&self.basic().failure);
                let both = if is_mixed { self.unknown() } else { self.either(&t, &other) };
                self.log_joined(place, [&t, &other], &both);
                out.add(Change::Holds(place, both));
            }
        }
        let grouped = a.since(&fork).chain(b.since(&fork)).filter_map(|change| match change {
            Change::OneOf(place, _) => Some(*place),
            _ => None,
        });
        let mut merged: Vec<Rc<Group>> = Vec::new();
        for place in grouped.collect::<BTreeSet<_>>() {
            let (Some(group), Some(other)) = (self.group_in(&a, place), self.group_in(&b, place)) else { continue };
            if !Rc::ptr_eq(&other.places, &group.places) {
                continue;
            }
            let known = merged.iter().find(|known| Rc::ptr_eq(&known.places, &group.places)).cloned();
            let both = known.unwrap_or_else(|| {
                merged.push(either_group(&group, &other));
                merged[merged.len() - 1].clone()
            });
            out.add(Change::OneOf(place, both));
        }
        out
    }
}

/// The places that got a type in `changes`.
fn held<'a>(changes: impl Iterator<Item = &'a Change>) -> BTreeSet<Place> {
    let place_of = |change: &Change| match change {
        Change::Holds(place, _) => Some(*place),
        _ => None,
    };
    changes.filter_map(place_of).collect()
}
