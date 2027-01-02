//! What a test says about the places that it reads.
use super::calls::Argument;
use crate::check::{Checker, Code};
use crate::check::place::{Place, Step};
use crate::check::program::constant;
use crate::check::state::{Branches, Change, Dead, Group, State, Told};
use crate::check::types::{ClassDecl, Intrinsic, Kind as TypeKind, Pack, Type};
use crate::literal::Key;
use crate::parser::{Kind, NodeId, Op};
use std::rc::Rc;

/// The operator that says the same with its operands swapped.
fn flipped(op: Op) -> Op {
    match op {
        Op::Less => Op::Greater,
        Op::LessEqual => Op::GreaterEqual,
        Op::Greater => Op::Less,
        Op::GreaterEqual => Op::LessEqual,
        op => op,
    }
}

/// The comparison that is true when this one is false, unless an operand is NaN.
fn opposite(op: Op) -> Op {
    match op {
        Op::Equal => Op::NotEqual,
        Op::NotEqual => Op::Equal,
        Op::Less => Op::GreaterEqual,
        Op::LessEqual => Op::Greater,
        Op::Greater => Op::LessEqual,
        Op::GreaterEqual => Op::Less,
        op => op,
    }
}

/// Kinds and equality
impl Checker {
    /// Whether `type` returns `name` for the values of `t`.
    fn is_kind(&self, t: &Type, name: &[u8]) -> bool {
        use TypeKind::*;
        match (&t.kind, name) {
            (Literal(Key::String(_)) | String | Template(_), b"string") => true,
            (Literal(Key::Number(_)) | Number | Integer, b"number") => true,
            (Literal(Key::Boolean(_)) | Boolean, b"boolean") => true,
            (Nil, b"nil") | (Thread(_), b"thread") => true,
            (Fn(_) | Function, b"function") => true,
            (Userdata | Lightuserdata, b"userdata") | (Cdata, b"cdata") => true,
            (Intersection(_) | Table | Array(_) | Map(..) | Tuple(_), b"table") => true,
            (Shape(_) | Class(..) | Namespace(_), b"table") => true,
            (Class(..), b"userdata") => self.parents(t).iter().any(|parent| self.is_kind(parent, name)),
            _ => false,
        }
    }

    /// The plain type of the values for which `type` returns `name`.
    fn type_named(&self, name: &[u8]) -> Type {
        let basic = self.basic();
        match name {
            b"string" => &basic.string,
            b"number" => &basic.number,
            b"boolean" => &basic.boolean,
            b"nil" => &basic.nil,
            b"function" => &basic.function,
            b"thread" => &basic.thread,
            b"userdata" => &basic.userdata,
            b"table" => &basic.table,
            _ => &basic.any,
        }
        .clone()
    }

    fn by_kind(&self, t: &Type, name: &[u8], yes: bool) -> Type {
        self.filter_map(t, |member| match &member.kind {
            TypeKind::Any | TypeKind::Var { .. } if !yes => Some(member.clone()),
            // LuaJIT's own library gives these, and no part of `unknown` is only for them.
            TypeKind::Cdata if name == b"proto" => Some(member.clone()),
            TypeKind::Any => Some(match name {
                b"table" => self.basic().any_table.clone(),
                b"function" => self.basic().any_function.clone(),
                _ => self.type_named(name),
            }),
            TypeKind::Var { .. } => {
                let may_be = member.bound().is_none_or(|bound| !self.by_kind(&bound, name, true).is_never());
                may_be.then(|| member.clone())
            }
            _ => (self.is_kind(member, name) == yes).then(|| member.clone()),
        })
    }

    /// The members of `t` that may be equal to `other`, or that may differ from it.
    fn by_equality(&self, t: &Type, other: &Type, yes: bool) -> Type {
        if !yes {
            if other.literal().is_none() && !other.is_nil() {
                return t.clone();
            }
            return self.filter_map(t, |member| match (&member.kind, other.literal()) {
                _ if member == other => None,
                (TypeKind::Boolean, Some(Key::Boolean(value))) => Some(self.literal(Key::Boolean(!value))),
                _ => Some(member.clone()),
            });
        }
        if other.is_any() || other.is_unknown() {
            return t.clone();
        }
        self.filter_map(t, |member| {
            let is_unsure = member.is_any() || member.is_var();
            if is_unsure || self.is_sub(other, member) {
                return Some(other.clone());
            }
            self.overlap(member, other).then(|| member.clone())
        })
    }
}

/// Places
impl Checker {
    /// `may_be_absent` says whether the place can be empty in spite of its type.
    pub(super) fn refine(&self, place: Place, node: NodeId, t: Type, may_be_absent: bool) {
        self.note_test(place);
        let file = self.current();
        let node = file.tree().strip(node);
        // The nil in `a?.b` can stand for the one in `a`, which says nothing about the field.
        let is_skip = self.has_nil(&t) && file.tree().is_guarded(node) && {
            let (value, can_skip) = self.look_step(node);
            can_skip && !self.has_nil(&value)
        };
        let held = match &t {
            t if is_skip => self.non_nil(t),
            t if t.is_never() && may_be_absent => self.nil(),
            t => t.clone(),
        };
        if !is_skip || !held.is_never() {
            self.know(place, held);
        }
        if t.is_never() {
            if !may_be_absent {
                self.leave_no_value();
            }
            return;
        }
        if let Some(group) = self.group_in(&self.copy_state(), place) {
            self.refine_group(place, &group, &t);
        }
        let Kind::Index { left, .. } = file.tree().kind(node) else { return };
        let key = self.key_of(node);
        let parent = self.look(*left);
        if matches!(key.literal(), Some(Key::Number(i)) if *i >= 1.0)
            && !self.has_nil(&t)
            && let Some(list) = self.place(*left)
            && let TypeKind::Array(item) = &parent.kind
        {
            self.know(self.last_place(list), item.clone());
        }
        self.refine_parent(*left, &parent, &key, &t);
    }

    /// Notes that no value is left, as after a branch for each tag of a union. The first pass
    /// does not know every type yet, so it goes on.
    fn leave_no_value(&self) {
        if self.knows_types() {
            self.set_dead(Some(Dead::NoValue));
        }
    }

    fn knows_types(&self) -> bool {
        !self.is_quiet() || self.trial_here().is_some()
    }

    /// Keeps the alternatives of the union `parent`, which `node` holds, whose field `key` can have
    /// the type `t` that a test found. An example is the member whose `kind` is `'leaf'`.
    fn refine_parent(&self, node: NodeId, parent: &Type, key: &Type, t: &Type) {
        let members = self.members(parent);
        let Some(place) = self.place(node).filter(|_| members.len() > 1) else { return };
        let lacks_field = |t: &Type| !t.is_any() && self.member(t, key).is_none();
        if members.iter().all(lacks_field) {
            // The field is a mistake that is reported, so its value says nothing about the table.
            return;
        }
        let kept = self.filter(parent, |member| match self.member(member, key) {
            None => self.has_nil(t) || member.is_any(),
            Some((field, is_indexed)) => self.overlap(&self.optional_if(field, is_indexed), t),
        });
        if kept != *parent {
            self.refine(place, node, kept, false);
        }
    }

    fn refine_group(&self, place: Place, group: &Rc<Group>, t: &Type) {
        let slot = group.slot_of(place).unwrap_or(0);
        let fits = |pack: &&_| self.overlap(&self.at(std::slice::from_ref(*pack), slot), t);
        let packs: Vec<_> = group.packs.iter().filter(fits).cloned().collect();
        if packs.is_empty() || packs.len() == group.packs.len() {
            return;
        }
        let rest = Rc::new(Group { places: group.places.clone(), packs });
        for (slot, other) in group.places.iter() {
            let known = self.group_in(&self.copy_state(), *other);
            let is_same = known.is_some_and(|known| Rc::ptr_eq(&known, group));
            if !is_same {
                continue;
            }
            self.add_change(Change::OneOf(*other, rest.clone()));
            if *other == place {
                continue;
            }
            let now = self.at(&rest.packs, *slot);
            let fact = match self.fact(*other).filter(|known| !known.is_unknown()) {
                Some(known) => self.filter(&known, |member| self.overlap(member, &now)),
                None => now,
            };
            self.know(*other, fact);
        }
    }

    /// Notes that a place holds one of `t`.
    fn learn_about(&self, place: Place, t: &Type) {
        // A later test may already say more.
        let now = self.fact(place).map_or_else(|| t.clone(), |known| self.narrowed(&known, t));
        self.know(place, now);
    }

    /// Whether `node` is a global, or a field in one, under any name. An example is
    /// `api.nvim_echo` after `local api = vim.api`.
    pub(super) fn is_global(&self, node: NodeId) -> bool {
        let file = self.current();
        let tree = file.tree();
        let mut node = tree.strip(node);
        while let Kind::Binary { left, .. } | Kind::Index { left, .. } = tree.kind(node) {
            node = tree.strip(*left);
        }
        matches!(tree.kind(node), Kind::Name { .. })
            && self.binding(node).is_none_or(|binding| self.info(binding).is_global)
    }

    /// Whether an older Neovim may lack the value of `node`, which the types of this one
    /// always have. Examples are a function and a field of `vim`.
    pub(super) fn may_be_absent(&self, node: NodeId, t: &Type) -> bool {
        let file = self.current();
        let is_operator = matches!(
            file.tree().kind(file.tree().strip(node)),
            Kind::Index { .. } | Kind::Binary { .. } | Kind::Unary { .. } | Kind::Call { .. }
        );
        t.is_fn() || is_operator && self.is_global(node)
    }

    /// `asks_presence` says whether the test asks if there is a value.
    pub(super) fn narrow_place(&self, node: NodeId, asks_presence: bool, keep: impl Fn(&Type) -> Type) {
        if self.place(node).is_some() {
            self.narrow_held(node, &self.look(node), asks_presence, keep);
        }
    }

    /// The same, for a place that holds `t`.
    fn narrow_held(&self, node: NodeId, t: &Type, asks_presence: bool, keep: impl Fn(&Type) -> Type) {
        let Some(place) = self.place(node) else { return };
        let kept = keep(t);
        self.note_tested(node, t, &kept);
        self.refine(place, node, kept, asks_presence && self.may_be_absent(node, t));
        // The type `unknown` stays the same without its nil, so this is a fact of its own.
        if self.is_global_place(place) && keep(&self.nil()).is_never() {
            let presence = self.places.borrow_mut().presence(place);
            self.know(presence, self.basic().yes.clone());
        }
    }

    fn is_global_place(&self, place: Place) -> bool {
        matches!(self.places.borrow().step(place), Some(Step::Global(_)))
    }

    /// Whether the code that ran shows that a global has a value.
    pub(super) fn has_value(&self, global: Place) -> bool {
        let presence = self.places.borrow_mut().presence(global);
        self.fact(presence).is_some() || self.fact(global).is_some_and(|t| !self.may_be_nil(&t))
    }

    /// The intrinsic that `callee` holds, whatever the source calls it.
    /// An example is `type` for `kind_of`, after `local kind_of = type`.
    pub(super) fn intrinsic_of(&self, callee: NodeId) -> Option<Intrinsic> {
        self.place(callee)?;
        self.look(callee).intrinsic()
    }

    /// The arguments of `node`, when it calls `intrinsic`.
    pub(super) fn call_to(&self, node: NodeId, intrinsic: Intrinsic) -> Option<Vec<NodeId>> {
        let file = self.current();
        let Kind::Call { left, arguments, .. } = file.tree().kind(file.tree().strip(node)) else { return None };
        (self.intrinsic_of(*left) == Some(intrinsic)).then(|| arguments.items.clone())
    }

    /// The expression that a variable was given, when it still means the same.
    pub(super) fn meaning(&self, node: NodeId) -> NodeId {
        let file = self.current();
        let tree = file.tree();
        let node = tree.strip(node);
        if !matches!(tree.kind(node), Kind::Name { .. }) {
            return node;
        }
        let Some(place) = self.place(node) else { return node };
        let condition = self.meaning_in(&self.copy_state(), place);
        condition.map_or(node, |condition| self.meaning(condition.node))
    }
}

/// One value of an expression, and what each place in `Alternatives` holds when it has that value.
type Row = (Type, Vec<Type>);

/// What the value of an expression can be, and the places that it tells about.
struct Alternatives {
    places: Vec<Place>,
    rows: Vec<Row>,
}

/// Equal values
impl Checker {
    fn alternatives(&self, node: NodeId) -> Option<Alternatives> {
        let file = self.current();
        let node = file.tree().strip(node);
        if let Some(arguments) = self.call_to(node, Intrinsic::Type) {
            return self.kinds(node, *arguments.first()?);
        }
        let place = self.place(node)?;
        let meaning = self.meaning(node);
        let group = self.group_in(&self.copy_state(), place);
        if group.is_none() && self.call_to(meaning, Intrinsic::Type).is_some() {
            let Alternatives { mut places, mut rows } = self.alternatives(meaning)?;
            places.push(place);
            rows.iter_mut().for_each(|(value, held)| held.push(value.clone()));
            return Some(Alternatives { places, rows });
        }
        let Some(group) = group else {
            let rows = self.members(&self.look(node)).into_iter().map(|t| (t.clone(), vec![t])).collect();
            return Some(Alternatives { places: vec![place], rows });
        };
        let slot = group.slot_of(place)?;
        let row = |pack: &Pack| {
            let at = |slot| self.at(std::slice::from_ref(pack), slot);
            (at(slot), group.places.iter().map(|(slot, _)| at(*slot)).collect())
        };
        let places = group.places.iter().map(|(_, place)| *place).collect();
        Some(Alternatives { places, rows: group.packs.iter().map(row).collect() })
    }

    /// The same for `type(argument)`, whose value is `node`.
    fn kinds(&self, node: NodeId, argument: NodeId) -> Option<Alternatives> {
        let place = self.place(argument)?;
        let Alternatives { places, rows } = self.alternatives(argument)?;
        let slot = places.iter().rposition(|other| *other == place)?;
        let kinds = self.members(&self.look(node));
        let split = |(value, held): &Row| -> Vec<Row> {
            let of_kind = |kind: &Type| {
                let mut held = held.clone();
                held[slot] = self.by_kind(value, kind.string_literal()?, true);
                // No type names the values of kind `cdata` in an `any`, so nothing is learned about those.
                (!held[slot].is_never() && !held[slot].is_any()).then(|| (kind.clone(), held))
            };
            kinds.iter().filter_map(of_kind).collect()
        };
        Some(Alternatives { places, rows: rows.iter().flat_map(split).collect() })
    }

    /// Lets a test of one of two equal values say something about the other one too.
    fn link_equal(&self, left: NodeId, right: NodeId) {
        /// More combinations than this say too little for the work that they take.
        const MOST: usize = 32;
        let (Some(a), Some(b)) = (self.alternatives(left), self.alternatives(right)) else { return };
        if a.places.iter().any(|place| b.places.contains(place)) {
            return;
        }
        let slot_of = |node, places: &[Place]| {
            let place = self.place(node)?;
            places.iter().rposition(|other| *other == place)
        };
        let (at_left, at_right) = (slot_of(left, &a.places), slot_of(right, &b.places));
        let mut packs = Vec::new();
        for (value, held) in &a.rows {
            for (other, others) in b.rows.iter().filter(|(other, _)| self.overlap(value, other)) {
                let both = self.narrowed(value, other);
                let (mut held, mut others) = (held.clone(), others.clone());
                at_left.into_iter().for_each(|slot| held[slot] = both.clone());
                at_right.into_iter().for_each(|slot| others[slot] = both.clone());
                held.append(&mut others);
                packs.push(Pack::of(held));
            }
        }
        if packs.is_empty() || packs.len() > MOST {
            return;
        }
        let lacks_equal = |rows: &[Row], others: &[Row]| {
            rows.iter().any(|(value, _)| !others.iter().any(|(other, _)| self.overlap(value, other)))
        };
        let is_smaller = lacks_equal(&a.rows, &b.rows) || lacks_equal(&b.rows, &a.rows);
        let places: Vec<(usize, Place)> = a.places.iter().chain(&b.places).copied().enumerate().collect();
        for (slot, place) in places.iter().filter(|_| is_smaller) {
            self.learn_about(*place, &self.at(&packs, *slot));
        }
        self.link(places, &packs);
    }

    /// The values that two operands have together, when they vary together.
    pub(super) fn pairs(&self, left: NodeId, right: NodeId) -> Option<Vec<(Type, Type)>> {
        let (a, b) = (self.place(left)?, self.place(right)?);
        let state = self.copy_state();
        let (group, other) = (self.group_in(&state, a)?, self.group_in(&state, b)?);
        if !Rc::ptr_eq(&group, &other) {
            return None;
        }
        let (a, b) = (group.slot_of(a)?, group.slot_of(b)?);
        let pair = |pack: &Pack| {
            let pack = std::slice::from_ref(pack);
            (self.at(pack, a), self.at(pack, b))
        };
        Some(group.packs.iter().map(pair).collect())
    }
}

/// Conditions
impl Checker {
    fn narrow_equal(&self, left: NodeId, right: NodeId, yes: bool) {
        let file = self.current();
        let tree = file.tree();
        let meaning = self.meaning(left);
        if let Some(Key::String(name)) = constant(tree, right)
            && let Some(typed) = self.call_to(meaning, Intrinsic::Type).and_then(|arguments| arguments.first().copied())
        {
            self.narrow_place(typed, false, |t| self.by_kind(t, &name, yes));
            if meaning != left {
                let name = self.text_literal(name);
                self.narrow_place(left, false, |t| self.by_equality(t, &name, yes));
            }
            return;
        }
        let meta = self.call_to(meaning, Intrinsic::Getmetatable).and_then(|arguments| arguments.first().copied());
        let other = self.look(right);
        // The table of a class can be more than the class, such as callable. Its objects are not.
        let parts = match &other.kind {
            TypeKind::Intersection(parts) => &parts[..],
            _ => std::slice::from_ref(&other),
        };
        let class = || parts.iter().find(|part| part.class().is_some()).cloned();
        if let Some(meta) = meta
            && let Some(object) = instance_of(&other).or_else(class)
        {
            // An object of a child class has another metatable, and a plain table can stand for an
            // object that has no methods.
            let is_only = |class: &&Rc<ClassDecl>| {
                !self.methods(&object).is_empty() && self.child_classes(&class.name).is_empty()
            };
            let only = object.class().filter(is_only).map(|class| class.id);
            let is_other = |t: &Type| only.is_none() || t.class().map(|class| class.id) != only;
            self.narrow_place(meta, false, |t| if yes { object.clone() } else { self.filter(t, is_other) });
            return;
        }
        let was = self.look(left);
        self.narrow_place(left, other.is_nil(), |t| {
            let kept = self.by_equality(t, &other, yes);
            // Code that this source does not show may assign a field of an unannotated table,
            // so its value can be a new one.
            let base = match tree.kind(tree.strip(left)) {
                Kind::Index { left, .. } | Kind::Binary { left, .. } | Kind::Call { left, .. } => Some(*left),
                _ => None,
            };
            let is_open = |base| self.look(base).open_shape().is_some();
            if kept.is_never() && base.is_some_and(is_open) { other.clone() } else { kept }
        });
        if meaning != tree.strip(left) {
            self.narrow_place(meaning, other.is_nil(), |t| self.by_equality(t, &other, yes));
        }
        let now = self.by_equality(&was, &other, yes);
        // A test for nil can guard against an older Neovim, or a caller without types.
        let is_ruled_out = now.is_never() && !was.is_nil() && !other.is_nil();
        if is_ruled_out && self.place(left).or(self.place(right)).is_none() {
            self.leave_no_value();
        }
        self.believe_value(left, &was, &now);
    }

    /// Believes what the value of `node`, which was one of `was`, says about other places now that
    /// it is one of `now`.
    pub(super) fn believe_value(&self, node: NodeId, was: &Type, now: &Type) {
        let Some(yes) = self.new_truth(was, now) else { return };
        let node = self.current().tree().strip(node);
        match self.told_of(node) {
            Some(told) => self.believe(&told[usize::from(!yes)]),
            None => self.narrow(node, yes),
        }
    }

    /// Whether a value is truthy, when `now` says it and `was` did not.
    pub(super) fn new_truth(&self, was: &Type, now: &Type) -> Option<bool> {
        let decides = |part: fn(&Checker, &Type) -> Type| part(self, now).is_never() && !part(self, was).is_never();
        match (decides(Self::falsy), decides(Self::truthy)) {
            (true, false) if !now.is_never() => Some(true),
            (false, true) if !now.is_never() => Some(false),
            _ => None,
        }
    }

    /// What the value of `node`, which the code computed before, still says about other places.
    fn told_of(&self, node: NodeId) -> Option<[Told; 2]> {
        let state = self.copy_state();
        if matches!(self.current().tree().kind(node), Kind::Name { .. }) {
            return self.told_by(&state, self.place(node)?);
        }
        let frame = self.frame();
        let known = frame.told.borrow();
        let (then, told) = known.get(&node)?;
        Some(told.each_ref().map(|told| self.still_told(&state, then, told)))
    }

    /// `vim.validate('name', value, 'string', is_optional)`, which raises an error for a value of
    /// another kind.
    pub(super) fn check_validated(&self, value: &Argument, kind: &Argument, is_optional: Option<&Argument>) {
        let kind = self.type_of(kind);
        let Some(name) = kind.string_literal().filter(|name| *name != b"callable") else { return };
        let is_optional = is_optional.is_some_and(|option| self.type_of(option) == self.basic().yes);
        let valid = |t: &Type| self.optional_if(self.by_kind(t, name, true), is_optional && self.may_be_nil(t));
        let t = self.type_of(value);
        if self.non_nil(&valid(&t)).is_never() && !(is_optional && t.is_nil()) {
            self.report(value.node, Code::ParamTypeMismatch, || {
                format!("expected `{}` but found `{}`", String::from_utf8_lossy(name), self.show(&t))
            });
        } else {
            self.narrow_place(value.node, false, valid);
        }
    }

    pub(super) fn may_be_nil(&self, t: &Type) -> bool {
        self.has_nil(t) || t.is_any()
    }

    /// `value > 0`, or another test that says as much.
    fn narrow_sign(&self, op: Op, left: NodeId, right: NodeId, yes: bool) {
        let file = self.current();
        let (op, left, right) = match constant(file.tree(), right) {
            Some(_) => (op, left, right),
            None => (flipped(op), right, left),
        };
        let Some(Key::Number(least)) = constant(file.tree(), right) else { return };
        let is_positive = match if yes { op } else { opposite(op) } {
            Op::Greater => least >= 0.0,
            Op::GreaterEqual | Op::Equal => least > 0.0,
            _ => false,
        };
        if let Some(place) = self.place(left).filter(|_| is_positive) {
            self.know_positive(place);
        }
    }

    pub(super) fn know_positive(&self, place: Place) {
        let positive = self.places.borrow_mut().positive(place);
        self.know(positive, self.basic().yes.clone());
    }

    /// Whether `node` is a number above 0. `target` is the place that gets it, if any.
    pub(super) fn is_positive(&self, node: NodeId, target: Option<Place>) -> bool {
        let file = self.current();
        let tree = file.tree();
        let node = tree.strip(node);
        if let Some(Key::Number(number)) = constant(tree, node) {
            return number > 0.0;
        }
        if let Kind::Binary { left, op: Op::Add, right, .. } = tree.kind(node) {
            return self.is_sum_positive(*left, *right, target);
        }
        let Some(place) = self.place(node) else { return false };
        // In a loop, the code after this can still make another variable 0 for the next pass.
        let is_settled = target.is_none_or(|target| target == place) || self.frame().loops.borrow().is_empty();
        let positive = self.places.borrow_mut().positive(place);
        is_settled && self.fact(positive).is_some()
            || matches!(self.look(node).literal(), Some(Key::Number(number)) if *number > 0.0)
    }

    pub(super) fn is_sum_positive(&self, left: NodeId, right: NodeId, target: Option<Place>) -> bool {
        let is_sum = |a, b| self.is_positive(a, target) && self.is_length_or_more(b);
        is_sum(left, right) || is_sum(right, left)
    }

    /// Notes what an assignment gave `target`.
    pub(super) fn keep_sign(&self, target: NodeId, is_positive: bool) {
        if let Some(place) = self.place(target).filter(|_| is_positive) {
            self.know_positive(place);
        }
    }

    /// Whether `node` is a number that cannot be below 0.
    fn is_length_or_more(&self, node: NodeId) -> bool {
        let file = self.current();
        match file.tree().kind(self.meaning(node)) {
            Kind::Unary { op: Op::Length, .. } => true,
            _ => matches!(constant(file.tree(), node), Some(Key::Number(number)) if number >= 0.0),
        }
    }

    /// `#list` compared with a number, or an index compared with `#list`.
    fn narrow_length(&self, op: Op, left: NodeId, right: NodeId, yes: bool) {
        let file = self.current();
        let tree = file.tree();
        let (mut op, mut left, mut right) = (op, tree.strip(left), tree.strip(right));
        let measured = |side: NodeId| match tree.kind(self.meaning(side)) {
            Kind::Unary { op: Op::Length, right, .. } => Some(*right),
            _ => None,
        };
        if measured(left).is_none() {
            (op, left, right) = (flipped(op), right, left);
        }
        let Some(list_node) = measured(left) else { return };
        let count_place = match tree.kind(left) {
            Kind::Name { .. } => self.place(left),
            _ => None,
        };
        if !yes {
            op = opposite(op);
        }
        let Some(list) = self.place(list_node) else { return };
        let item = self.item_type(&self.non_nil(&self.look(list_node)));
        let Some(item) = item.filter(|item| !item.is_any()) else { return };
        if let Some(Key::Number(count)) = constant(tree, right) {
            let least = match op {
                Op::Greater => count + 1.0,
                Op::GreaterEqual | Op::Equal => count,
                Op::NotEqual if count == 0.0 => 1.0,
                _ => 0.0,
            };
            for i in (1..=8).map(f64::from).take_while(|i| *i <= least) {
                self.know(self.field_place(list, &Key::Number(i)), item.clone());
            }
            if least >= 1.0 {
                self.know(self.last_place(list), item.clone());
                if let Some(count) = count_place {
                    self.know(self.place_of_item(list, count), item);
                }
            }
            return;
        }
        if let (Some(index), Op::GreaterEqual | Op::Greater) = (self.place(right), op)
            && self.is_positive(right, None)
        {
            self.know(self.place_of_item(list, index), item);
        }
    }

    fn by_truth(&self, t: &Type, yes: bool) -> Type {
        if yes { self.truthy(t) } else { self.falsy(t) }
    }

    /// What holds from here on when the value that said this is truthy, and when it is not.
    pub(super) fn branches_of(&self, told: &[Told; 2]) -> Branches {
        let after = self.copy_state();
        let [yes, no] = [true, false].map(|yes| {
            self.log_branch(|| "the value".into(), yes, || self.believe(&told[usize::from(!yes)]));
            self.swap_state(after.clone())
        });
        Branches { yes, no }
    }

    /// What holds after `node`, whose value the code just computed, when it is truthy and when
    /// it is not.
    pub(super) fn split(&self, node: NodeId) -> Branches {
        let node = self.current().tree().strip(node);
        let after = self.copy_state();
        let told = self.told_of(node);
        let held = (self.place(node).is_some() && !self.is_dead()).then(|| self.look(node));
        let branch = |yes: bool| {
            self.swap_state(after.clone());
            if !self.is_dead() {
                if let Some(held) = &held {
                    self.narrow_held(node, held, true, |t| self.by_truth(t, yes));
                }
                self.narrow(node, yes);
            }
            if let Some(told) = &told {
                self.believe(&told[usize::from(!yes)]);
            }
            self.copy_state()
        };
        let what = || format!("`{}`", self.code(node));
        let yes = self.log_branch(what, true, || branch(true));
        let branches = Branches { yes, no: self.log_branch(what, false, || branch(false)) };
        self.swap_state(after);
        branches
    }

    /// What holds after a condition that has no conditions in it. Its type says whether it can be
    /// true, and whether it can be false. A variable or a field can lack its value in spite of
    /// its type, so `narrow` decides about those.
    pub(super) fn split_leaf(&self, node: NodeId, t: &Type) -> Branches {
        let branches = self.split(node);
        let file = self.current();
        let tree = file.tree();
        let is_stored = matches!(tree.kind(tree.strip(node)), Kind::Name { .. } | Kind::Index { .. });
        if is_stored || !self.knows_types() { branches } else { self.possible(t, branches) }
    }

    /// The branches that a value of the type `t` can lead to.
    pub(super) fn possible(&self, t: &Type, branches: Branches) -> Branches {
        let only = |part: Type, state: State| {
            if part.is_never() && state.dead.is_none() { State::dead(Dead::NoValue) } else { state }
        };
        Branches { yes: only(self.truthy(t), branches.yes), no: only(self.falsy(t), branches.no) }
    }

    pub(super) fn believe(&self, told: &Told) {
        if self.is_dead() {
            return;
        }
        for (place, t) in &told.facts {
            let state = self.copy_state();
            self.learn_about(*place, t);
            if let Some(group) = self.group_in(&state, *place) {
                self.refine_group(*place, &group, t);
            }
        }
        if told.dead.is_some() {
            self.set_dead(told.dead);
        }
    }

    /// Records what holds about the parts of `node` when it is truthy, or when it is not.
    fn narrow(&self, node: NodeId, yes: bool) {
        let file = self.current();
        let tree = file.tree();
        match tree.kind(node) {
            Kind::Boolean { .. } | Kind::Nil { .. } => {
                if (tree.node_text(node) == b"true") != yes {
                    self.set_dead(Some(Dead::Stopped));
                }
            }
            Kind::Call { left, arguments, .. } => self.narrow_call(*left, &arguments.items, yes),
            Kind::Binary { left, op: op @ (Op::Equal | Op::NotEqual), right, .. } => {
                let is_equal = (*op == Op::Equal) == yes;
                self.narrow_equal(*left, *right, is_equal);
                self.narrow_equal(*right, *left, is_equal);
                if is_equal {
                    self.link_equal(*left, *right);
                }
                self.narrow_sign(*op, *left, *right, yes);
                self.narrow_length(*op, *left, *right, yes);
            }
            Kind::Binary {
                left, op: op @ (Op::Less | Op::LessEqual | Op::Greater | Op::GreaterEqual), right, ..
            } => {
                self.narrow_sign(*op, *left, *right, yes);
                self.narrow_length(*op, *left, *right, yes);
            }
            Kind::Index { op, right, .. } => {
                // `map[key]` is nil for a nil key, so a value means that there is a key.
                let is_computed = *op == Op::Bracket && constant(tree, *right).is_none();
                if yes && is_computed && self.place(*right).is_some() {
                    self.narrow_place(*right, false, |t| self.non_nil(t));
                }
            }
            _ => {}
        }
    }

    fn narrow_call(&self, callee: NodeId, arguments: &[NodeId], yes: bool) {
        let has_items = match self.look(callee).intrinsic() {
            Some(Intrinsic::Next) => yes,
            Some(Intrinsic::IsEmpty) => !yes,
            _ => false,
        };
        if let (true, Some(list)) = (has_items, arguments.first()) {
            self.has_items(*list);
        }
    }

    /// Records that a list is not empty.
    fn has_items(&self, node: NodeId) {
        let Some(list) = self.place(node) else { return };
        let t = self.look(node);
        if let TypeKind::Array(item) = &t.kind {
            self.know(self.field_place(list, &Key::Number(1.0)), item.clone());
            self.know(self.last_place(list), item.clone());
        }
    }
}

/// What a prototype table makes.
pub(super) fn instance_of(t: &Type) -> Option<Type> {
    t.shape()?.instance.borrow().as_ref()?.upgrade().map(Type)
}
