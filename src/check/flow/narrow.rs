//! What a test says about the places that it reads.
use super::calls::Argument;
use crate::check::Checker;
use crate::check::place::Place;
use crate::check::program::constant;
use crate::check::relate::Lookup;
use crate::check::state::{Branches, Change, Dead, Group, Told};
use crate::check::types::{ClassDecl, Kind as TypeKind, Type};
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
            (Literal(Key::String(_)) | String, b"string") => true,
            (Literal(Key::Number(_)) | Number | Integer, b"number") => true,
            (Literal(Key::Boolean(_)) | Boolean, b"boolean") => true,
            (Nil, b"nil") | (Thread, b"thread") => true,
            (Fn(_) | Function, b"function") => true,
            (Userdata | Lightuserdata, b"userdata") => true,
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
            TypeKind::Any | TypeKind::Unknown | TypeKind::Var { .. } if !yes => Some(member.clone()),
            TypeKind::Any | TypeKind::Unknown => (name != b"cdata").then(|| self.type_named(name)),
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
            let is_open = member.is_any() || member.is_unknown() || member.is_var();
            if is_open || self.is_sub(other, member) {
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
        let file = self.current();
        let node = file.tree().strip(node);
        // The nil in `a?.b` can stand for the one in `a`, which says nothing about the field.
        let is_skip = self.has_nil(&t) && file.tree().is_guarded(node) && {
            let (value, can_skip) = self.look_step(node);
            can_skip && !self.has_nil(&value)
        };
        let held = if is_skip { self.non_nil(&t) } else { t.clone() };
        if !is_skip || !held.is_never() {
            self.know(place, held);
        }
        if t.is_never() {
            // No value is left, as after a branch for each tag of a union. The first pass does
            // not know every type yet, so it goes on.
            if (!self.is_quiet() || self.trial_here().is_some()) && !may_be_absent {
                self.set_dead(Some(Dead::NoValue));
            }
            return;
        }
        if let Some(group) = self.group_in(&self.copy_state(), place) {
            self.refine_group(place, &group, &t);
        }
        let Kind::Index { left, .. } = file.tree().kind(node) else { return };
        let key = self.key_of(node);
        if matches!(key, Lookup::Name(Key::Number(i)) if i >= 1.0)
            && !self.has_nil(&t)
            && let Some(list) = self.place(*left)
            && let TypeKind::Array(item) = &self.look(*left).kind
        {
            self.know(self.last_place(list), item.clone());
        }
        self.refine_parent(*left, |member| match self.member(member, &key) {
            None => self.has_nil(&t) || member.is_any() || member.is_unknown(),
            Some((field, is_indexed)) => self.overlap(&self.optional_if(field, is_indexed), &t),
        });
    }

    /// Keeps the alternatives of a union whose field can have the type that a test found, such
    /// as the member whose `kind` is `'leaf'`.
    fn refine_parent(&self, node: NodeId, keep: impl Fn(&Type) -> bool) {
        let Some(place) = self.place(node) else { return };
        let t = self.look(node);
        if self.members(&t).len() < 2 {
            return;
        }
        let kept = self.filter(&t, keep);
        if kept != t {
            self.refine(place, node, kept, false);
        }
    }

    fn refine_group(&self, place: Place, group: &Rc<Group>, t: &Type) {
        let slot = group.places.iter().rev().find(|(_, other)| *other == place).map_or(0, |(slot, _)| *slot);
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
    fn may_be_absent(&self, node: NodeId, t: &Type) -> bool {
        let file = self.current();
        let is_operator = matches!(
            file.tree().kind(file.tree().strip(node)),
            Kind::Index { .. } | Kind::Binary { .. } | Kind::Unary { .. } | Kind::Call { .. }
        );
        t.is_fn() || is_operator && self.is_global(node)
    }

    /// `asks_presence` says whether the test asks if there is a value.
    pub(super) fn narrow_place(&self, node: NodeId, asks_presence: bool, keep: impl FnOnce(&Type) -> Type) {
        let Some(place) = self.place(node) else { return };
        let t = self.look(node);
        self.refine(place, node, keep(&t), asks_presence && self.may_be_absent(node, &t));
    }

    /// The operation of the library function that `callee` holds, whatever the source calls it.
    /// An example is `type` for `kind_of`, after `local kind_of = type`.
    pub(super) fn operation_of(&self, callee: NodeId) -> Option<String> {
        self.place(callee)?;
        self.look(callee).operation()
    }

    /// The arguments of `node`, when it calls a function that does `operation`.
    pub(super) fn call_to(&self, node: NodeId, operation: &str) -> Option<Vec<NodeId>> {
        let file = self.current();
        let Kind::Call { left, arguments, .. } = file.tree().kind(file.tree().strip(node)) else { return None };
        (self.operation_of(*left).as_deref() == Some(operation)).then(|| arguments.items.clone())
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
        condition.map_or(node, |condition| tree.strip(condition.node))
    }
}

/// Conditions
impl Checker {
    fn narrow_equal(&self, left: NodeId, right: NodeId, yes: bool) {
        let file = self.current();
        let tree = file.tree();
        let meaning = self.meaning(left);
        if let Some(Key::String(name)) = constant(tree, right)
            && let Some(typed) = self.call_to(meaning, "type").and_then(|arguments| arguments.first().copied())
        {
            self.narrow_place(typed, false, |t| self.by_kind(t, &name, yes));
            if meaning != left {
                self.narrow_place(left, false, |t| self.by_equality(t, &self.text_literal(name), yes));
            }
            return;
        }
        if matches!(tree.kind(right), Kind::Nil { .. })
            && let Some(list) = self.call_to(meaning, "next").and_then(|arguments| arguments.first().copied())
        {
            if !yes {
                self.has_items(list);
            }
            return;
        }
        let meta = self.call_to(meaning, "getmetatable").and_then(|arguments| arguments.first().copied());
        let other = self.look(right);
        if let Some(meta) = meta
            && let Some(object) = instance_of(&other).or_else(|| other.class().is_some().then(|| other.clone()))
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
            self.report(value.node, "param-type-mismatch", || {
                format!("expected `{}` but found `{}`", String::from_utf8_lossy(name), self.show(&t))
            });
        } else {
            self.narrow_place(value.node, false, valid);
        }
    }

    fn may_be_nil(&self, t: &Type) -> bool {
        self.has_nil(t) || t.is_any() || t.is_unknown()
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
        let held = self.non_nil(&self.look(list_node));
        // An index within a string gives a byte.
        let item = if held.is_string() { Some(self.integer()) } else { self.item_type(&held) };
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
        if let (Some(index), Op::GreaterEqual | Op::Greater) = (self.place(right), op) {
            self.know(self.place_of_item(list, index), item);
        }
    }

    fn by_truth(&self, t: &Type, yes: bool) -> Type {
        if yes { self.truthy(t) } else { self.falsy(t) }
    }

    /// What holds after `node`, whose value the code just computed, when it is truthy and when
    /// it is not.
    pub(super) fn split(&self, node: NodeId) -> Branches {
        let node = self.current().tree().strip(node);
        let after = self.copy_state();
        let told = matches!(self.current().tree().kind(node), Kind::Name { .. })
            .then(|| self.told_by(&after, self.place(node)?))
            .flatten();
        let branch = |yes: bool| {
            self.swap_state(after.clone());
            if !self.is_dead() {
                self.narrow(node, yes);
            }
            if let Some(told) = &told {
                self.believe(&told[usize::from(!yes)]);
            }
            self.copy_state()
        };
        let branches = Branches { yes: branch(true), no: branch(false) };
        self.swap_state(after);
        branches
    }

    fn believe(&self, told: &Told) {
        if self.is_dead() {
            return;
        }
        for (place, t) in &told.facts {
            let state = self.copy_state();
            // A later test may already say more.
            let now = match self.fact_in(&state, *place) {
                Some(known) if self.is_sub(&known, t) => known,
                Some(known) if !self.is_sub(t, &known) => {
                    let rest = self.filter(&known, |member| self.overlap(member, t));
                    if rest.is_never() { t.clone() } else { rest }
                }
                _ => t.clone(),
            };
            self.know(*place, now);
            if let Some(group) = self.group_in(&state, *place) {
                self.refine_group(*place, &group, t);
            }
        }
        if told.dead.is_some() {
            self.set_dead(told.dead);
        }
    }

    /// Records what holds when `node` is truthy, or when it is not.
    fn narrow(&self, node: NodeId, yes: bool) {
        let file = self.current();
        let tree = file.tree();
        match tree.kind(node) {
            Kind::Name { .. } => self.narrow_place(node, true, |t| self.by_truth(t, yes)),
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
                self.narrow_length(*op, *left, *right, yes);
            }
            Kind::Binary {
                left, op: op @ (Op::Less | Op::LessEqual | Op::Greater | Op::GreaterEqual), right, ..
            } => self.narrow_length(*op, *left, *right, yes),
            Kind::Index { op, right, .. } => {
                if self.place(node).is_some() {
                    self.narrow_place(node, true, |t| self.by_truth(t, yes));
                }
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
        let callee = self.look(callee);
        let cast = callee.function().and_then(|function| {
            let (name, to) = function.cast.clone()?;
            let index = function.params.iter().rposition(|param| param.name == name)?;
            Some((*arguments.get(index)?, to))
        });
        if let Some((argument, to)) = cast {
            self.narrow_place(argument, false, |t| {
                if yes {
                    return to.clone();
                }
                self.filter(t, |member| !member.is_nil() || !self.has_nil(&to))
            });
            return;
        }
        let has_items = match callee.operation().as_deref() {
            Some("next") => yes,
            Some("is_empty") => !yes,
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
