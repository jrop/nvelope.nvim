//! What assignments do to variables and fields.
use crate::check::{Checker, Code};
use crate::check::globals::defines;
use crate::check::place::Step;
use crate::check::program::constant;
use crate::check::state::{Change, Effects, State, Write};
use crate::check::types::{ClassDecl, Field, Kind as TypeKind, Shape, Type};
use crate::literal::Key;
use crate::parser::{BindingId, Kind, NodeId, Op};
use std::rc::Rc;

/// Whether a type is `any`, or a list, a map, or a union that holds `any`.
pub(super) fn holds_any(t: &Type) -> bool {
    let holds = |list: &[Type]| list.iter().any(holds_any);
    match &t.kind {
        TypeKind::Any => true,
        TypeKind::Array(item) => holds_any(item),
        TypeKind::Map(key, val) => holds_any(key) || holds_any(val),
        TypeKind::Tuple(pack) => holds(&pack.items),
        TypeKind::Class(_, args) => holds(args),
        TypeKind::Union(members) | TypeKind::Intersection(members) => holds(members),
        _ => false,
    }
}

/// Whether a comment gives the type of a field, so that an assignment must fit that type
/// instead of adding to it.
fn states(shape: &Shape, key: &Type) -> bool {
    let Some(name) = key.literal() else { return false };
    shape.fields.borrow().get(name).is_some_and(|field| field.stated)
}

/// A number that counts from the length of a list.
pub(super) struct Count {
    pub list: NodeId,
    /// How much more than the length it is.
    pub past: f64,
    /// The state in which a variable got the length, or None when the code reads it here.
    read_in: Option<State>,
}

/// Variables
impl Checker {
    /// Whether a finding is about `node`, or a cast in the source gives its type.
    fn is_reported(&self, node: NodeId) -> bool {
        const FIRST: Code = Code::ALL[0];
        let file = self.current();
        let span = file.tree().span(node);
        self.has_cast(node) || file.learned.findings.borrow().range((span.start, FIRST)..(span.end, FIRST)).next().is_some()
    }

    /// Reports a variable that is `any` although no annotation says so.
    pub(super) fn check_implicit(&self, binding: BindingId, t: &Type, name: NodeId, value: Option<NodeId>) {
        let file = self.current();
        let variable = file.source.names.variable(binding);
        if !t.is_any() || self.is_quiet() || !variable.is_read || self.info(binding).declared.is_some() {
            return;
        }
        if value.is_some_and(|value| self.comes_from_any(value) || self.is_reported(value)) {
            return;
        }
        self.report(name, Code::ImplicitAny, || {
            let name = String::from_utf8_lossy(&variable.name);
            format!("nothing checks `{name}`, because its value is `any`: write its real type, or `unknown`")
        });
    }

    /// What a place with a declared type holds after an assignment.
    pub(super) fn assigned(&self, got: &Type, declared: &Type) -> Type {
        if got.is_any() || got.is_unknown() {
            return declared.clone();
        }
        let is_bare = got.is_plain_table() || got.is_plain_function();
        let is_known = !is_bare && got.shape().is_none() && !holds_any(got);
        if is_known && self.is_sub(got, declared) {
            let writable = self.filter(declared, |member| member.writable.is_none());
            return if self.is_sub(got, &writable) { got.clone() } else { self.readonly(got) };
        }
        if self.has_nil(got) { declared.clone() } else { self.non_nil(declared) }
    }

    /// The type that an assignment to `node` must fit. When that assignment is what gives a field its
    /// type, only a parent of the class can say it: a function would get its parameters from itself.
    pub(super) fn wanted(&self, node: NodeId) -> Option<Type> {
        let file = self.current();
        let node = file.tree().strip(node);
        let Kind::Index { left, right, .. } = file.tree().kind(node) else {
            return self.info(self.binding(node)?).declared;
        };
        let base = self.non_nil(&self.look(*left));
        if base.is_any() || base.is_never() || base.is_unknown() {
            return None;
        }
        let key = self.key_of(node);
        if self.is_new_global(&base, &key) {
            return None;
        }
        if base.open_shape().is_some_and(|shape| !states(shape, &key)) {
            return None;
        }
        let field = key.literal().and_then(|name| match (base.shape(), base.class()) {
            (Some(shape), _) => shape.fields.borrow().get(name).cloned(),
            (_, Some(class)) => self.class_member(class, name),
            _ => None,
        });
        let is_from_here = field.is_some_and(|field| field.from == Some(self.origin(*right)));
        let holders = if is_from_here { self.parents(&base) } else { vec![base] };
        let (found, is_indexed) = holders.iter().find_map(|holder| self.member(holder, &key))?;
        Some(self.optional_if(found, is_indexed))
    }

    /// Whether `key` of `base` is a global that no library declares, so that it is what the code
    /// gives it.
    fn is_new_global(&self, base: &Type, key: &Type) -> bool {
        let Some(Key::String(name)) = key.literal() else { return false };
        is_environment(base) && self.global(&String::from_utf8_lossy(name)).is_none()
    }

    /// `is_stated` says whether a comment gives the type `got`.
    pub(super) fn assign(&self, node: NodeId, got: &Type, value: Option<NodeId>, is_stated: bool) {
        let file = self.current();
        let node = file.tree().strip(node);
        self.see(node, got);
        if matches!(file.tree().kind(node), Kind::Index { .. }) {
            return self.assign_field(node, got, value, is_stated);
        }
        let Some(binding) = self.binding(node) else { return self.assign_global(node, got, value, is_stated) };
        let mut got = got.clone();
        let info = self.info(binding);
        if let Some(declared) = &info.declared {
            self.fit(value.unwrap_or(node), &got, declared, Code::AssignTypeMismatch, None);
            got = self.assigned(&got, declared);
        } else if self.trial().is_some_and(|trial| trial.outside.borrow().contains(&binding)) {
            self.note_kept(info.recorded, &got);
        }
        self.check_implicit(binding, &got, node, value);
        let place = self.root(binding);
        self.give_place(place, got.clone());
        self.record(binding, &got);
    }
}

/// Whether the fields of a table are the globals.
fn is_environment(t: &Type) -> bool {
    matches!(&t.kind, TypeKind::Namespace(path) if path == "_G")
}

/// The steps that lead to what `base` holds under `key`. A variable can hold `_G`, so a global is
/// also a field with that name.
fn steps_to(base: &Type, key: Option<&Key>) -> impl Iterator<Item = Step> {
    let global = match key {
        Some(Key::String(name)) if is_environment(base) => Some(Step::Global(name.clone())),
        _ => None,
    };
    std::iter::once(Step::of(key)).chain(global)
}

/// Fields
impl Checker {
    /// A global is a field of `_G`.
    fn assign_global(&self, node: NodeId, got: &Type, value: Option<NodeId>, is_stated: bool) {
        let (file, globals) = (self.current(), self.namespace("_G"));
        let (text, name) = (file.text(node), Key::String(file.tree().node_text(node).to_vec()));
        if self.global(&text).is_none() && defines(&self.global_writes(&file.path), &text) {
            self.check_shared_global(node);
        }
        let now = self.assign_declared(node, &globals, &self.literal(name.clone()), got, value, is_stated);
        let place = self.global_place(&name);
        self.add_change(Change::Assigned(place));
        let write = self.write_of(&globals, &self.literal(name.clone()), &now);
        let fields = steps_to(&globals, Some(&name)).map(|step| (step, write.clone())).collect();
        self.note_effects(node, Effects { fields, ..Effects::default() });
        self.know(place, now);
    }

    fn check_shared_global(&self, node: NodeId) {
        if self.current().is_vendorable {
            self.report(node, Code::SharedName, || {
                "every copy of this module writes this global; give each copy its own name".into()
            });
        }
    }

    fn assign_field(&self, node: NodeId, got: &Type, value: Option<NodeId>, is_stated: bool) {
        let file = self.current();
        let tree = file.tree();
        let Kind::Index { left, op, right, .. } = tree.kind(node) else { unreachable!("the target is an index") };
        let (left, right) = (*left, *right);
        // The statement joins the paths that skip it.
        let base = self.step(left, &mut None);
        let base = if op.is_guarded() { self.non_nil(&base) } else { self.need(left, &base, "index") };
        self.see(left, &base);
        let is_computed = !op.names_field() && constant(tree, right).is_none();
        let key = if is_computed { self.need_key(right) } else { self.key_of(node) };
        self.check_object(node, &base, &key);
        self.check_access(node, &base, &key);
        let place = self.place(node);
        let writes_last = matches!(self.past_last(left, right), Some(0.0 | 1.0));
        if key.string_literal().is_some() && is_environment(&base) {
            self.check_shared_global(node);
        }
        if base.class().is_some() || base.shape().is_some() {
            file.learned.followed.borrow_mut().insert(node);
        }
        if self.is_readonly(&base) {
            return self.report(node, Code::Readonly, || format!("cannot write to this `{}`", self.show(&base)));
        }
        if let Some(target) = self.write_target(&base) {
            let Some(wanted) = self.places_of(&target, &key).into_iter().find(|t| !self.is_sub(got, t)) else {
                if self.member(&target, &key).is_none() {
                    self.report_no_field(node, &base, &key);
                }
                return;
            };
            self.fit(value.unwrap_or(node), got, &wanted, Code::AssignTypeMismatch, None);
            return;
        }
        let mut now = got.clone();
        if let Some(shape) = base.open_shape().filter(|shape| !states(shape, &key)) {
            match key.literal() {
                None if got.is_nil() => {
                    for name in self.members(&key).iter().filter(|name| self.member(&base, name).is_some()) {
                        if let Some(name) = name.literal() {
                            self.add_field(&base, name, got, false, is_stated, None);
                        }
                    }
                }
                None | Some(Key::Number(_)) => self.add_entry(&base, &key, got),
                Some(name) => {
                    let frame = self.frame();
                    let is_here = |made: crate::check::types::Made| {
                        made.frame == frame.id && made.depth == frame.depth.get()
                    };
                    let is_certain = shape.made.get().is_some_and(is_here);
                    self.add_field(&base, name, got, is_certain, is_stated, Some(right));
                }
            }
        } else if !base.is_any() && !base.is_never() && !base.is_plain_table() {
            now = self.assign_declared(node, &base, &key, got, value, is_stated);
        }
        // A key of the type `'left'|'right'` reaches the fields with those names.
        let keys = self.members(&key);
        let steps = keys.iter().flat_map(|key| steps_to(&base, key.literal())).chain(is_computed.then_some(Step::Item));
        let table = if keys.iter().any(Type::is_string) { self.place(left) } else { None };
        if let Some(place) = place {
            self.add_change(Change::Assigned(place));
        }
        let write = self.write_of(&base, &key, &now);
        self.note_effects(left, Effects {
            fields: steps.map(|step| (step, write.clone())).collect(),
            tables: table.map(|table| (table, now.clone())).into_iter().collect(),
            ..Effects::default()
        });
        // The last item is another one after a nil, and nothing is known about that one.
        let last = self.place(left).filter(|_| writes_last).map(|list| self.last_place(list));
        if let Some(place) = place.filter(|place| last != Some(*place) && (!now.is_any() || value.is_some())) {
            self.know(place, now.clone());
        }
        if let Some(last) = last.filter(|_| !now.is_nil()) {
            self.know(last, now);
        }
    }

    /// What code writes that gives `base` the value `now` under `key`.
    fn write_of(&self, base: &Type, key: &Type, now: &Type) -> Write {
        let place = self.member(base, key).filter(|(found, _)| !found.is_any());
        let holds = place.map_or_else(|| now.clone(), |(found, is_indexed)| self.optional_if(found, is_indexed));
        Write { value: now.clone(), holds: self.either(&holds, now) }
    }

    /// The table that a write goes to instead, as the `__newindex` of a class says in Lua.
    fn write_target(&self, t: &Type) -> Option<Type> {
        match &t.kind {
            TypeKind::Intersection(parts) => parts.iter().find_map(|part| self.write_target(part)),
            TypeKind::Class(class, _) => self.class_operator(class, "newindex"),
            _ => None,
        }
    }

    pub(super) fn report_no_field(&self, node: NodeId, base: &Type, key: &Type) {
        self.report(node, Code::InjectField, || {
            format!("`{}` has no field `{}`", self.show(base), self.show_key(key))
        });
    }

    /// Gives a field of a type that a comment declares a value, and returns what it holds then.
    fn assign_declared(
        &self,
        node: NodeId,
        base: &Type,
        key: &Type,
        got: &Type,
        value: Option<NodeId>,
        is_stated: bool,
    ) -> Type {
        let file = self.current();
        let tree = file.tree();
        let (class, at, is_past_last) = match tree.kind(node) {
            // A cast may have made the variable more than the class, such as callable.
            Kind::Index { left, right, .. } => {
                (self.class_table(*left), *right, self.past_last(*left, *right).is_some_and(|by| by >= 0.0))
            }
            _ => (None, node, false),
        };
        if let (Some(class), None) = (&class, key.literal()) {
            self.find_next_in(class, Some(self.any()));
        }
        if let (Some(class), Some(name)) = (class.as_ref().and_then(Type::class), key.literal()) {
            self.provide(class, name);
            let is_declared = class.declared.borrow().contains_key(name);
            if !is_declared && self.trial().is_some() {
                self.note_kept(self.class_member(class, name).map(|field| field.ty), got);
                return got.clone();
            }
            if !is_declared {
                self.add_member(class, name, got, is_stated, at);
                return got.clone();
            }
        }
        if let Some(name) = key.literal().filter(|_| self.is_new_global(base, key)) {
            self.add_global(base, name, got, at);
            return got.clone();
        }
        let Some((declared, is_indexed)) = self.member(base, key) else {
            if !base.is_var() {
                self.report_no_field(node, base, key);
            }
            return got.clone();
        };
        if got.is_nil() && is_indexed && matches!(base.kind, TypeKind::Array(_) | TypeKind::Tuple(_)) {
            if !is_past_last {
                self.report(node, Code::AssignTypeMismatch, || {
                    "a nil inside a list ends it early; use table.remove".into()
                });
            }
            return self.nil();
        }
        let allowed = self.optional_if(declared, is_indexed);
        // The table and the key can each be one alternative of a union, so the value has to fit
        // whichever they are. A table without a declared type becomes wider.
        let (open, stated) = self.members(base).into_iter().partition::<Vec<_>, _>(|t| t.open_shape().is_some());
        open.iter().for_each(|t| self.put(t, key, got));
        let mut each = stated.iter().flat_map(|member| self.places_of(member, key));
        let wanted = each.find(|t| !self.is_sub(got, t)).unwrap_or_else(|| allowed.clone());
        self.fit(value.unwrap_or(node), got, &wanted, Code::AssignTypeMismatch, None);
        self.assigned(got, &allowed)
    }

    /// Records that the code of the current file assigns a field of a class.
    pub(super) fn provide(&self, class: &ClassDecl, name: &Key) {
        self.current().learned.classes.borrow_mut().entry(class.id).or_default().given.insert(name.clone());
    }

    /// Adds a field that no comment declares. `at` is the name in the code that adds it.
    pub(super) fn add_member(&self, class: &Rc<ClassDecl>, name: &Key, t: &Type, is_stated: bool, at: NodeId) {
        // A function without `self`, such as `new`, belongs to one class.
        let is_own = t.function().is_some_and(|function| !function.has_self());
        if !self.is_quiet()
            && !is_own
            && let Some(message) = self.override_mismatch(class, name, t)
        {
            self.report(at, Code::OverrideTypeMismatch, || message);
        }
        if let Key::String(text) = name {
            self.check_metamethod(class, text, t, at);
        }
        let ty = if !is_stated && t.literal().is_some() { self.widen(t) } else { t.clone() };
        let field = Field { from: Some(self.origin(at)), ..Field::new(ty, false) };
        self.current().learned.classes.borrow_mut().entry(class.id).or_default().members.insert(name.clone(), field);
    }

    /// Reports a field such as `__add` that gives something else than the class says about that
    /// operator.
    pub(super) fn check_metamethod(&self, class: &ClassDecl, name: &[u8], t: &Type, at: NodeId) {
        if self.is_quiet() {
            return;
        }
        let Some(operator) = name.strip_prefix(b"__").and_then(|name| std::str::from_utf8(name).ok()) else { return };
        let (got, wanted) = match operator {
            "call" if t.is_fn() => (self.without_self(t), self.class_call(class)),
            _ => (t.clone(), self.class_operator(class, operator).map(|result| self.callable(vec![result]))),
        };
        if let Some(wanted) = wanted {
            self.fit(at, &got, &wanted, Code::AssignTypeMismatch, None);
        }
    }

    /// Runs `read`, which evaluates what a statement assigns to `targets`. A function in it runs
    /// after the assignment, as in `id = on_event(function() stop(id) end)`.
    pub(super) fn while_assigning<T>(&self, targets: &[NodeId], read: impl FnOnce() -> T) -> T {
        let before = self.flow().assigning.borrow().clone();
        let mut assigning = (*before).clone();
        assigning.extend(targets.iter().filter_map(|target| self.binding(*target)));
        *self.flow().assigning.borrow_mut() = assigning.into();
        let out = read();
        *self.flow().assigning.borrow_mut() = before;
        out
    }

    /// The length that `node` counts from, as in `#list + 1`.
    pub(super) fn counted_from(&self, node: NodeId) -> Option<Count> {
        let file = self.current();
        let tree = file.tree();
        let node = tree.strip(node);
        let (counted, by, op) = match tree.kind(node) {
            Kind::Name { .. } => {
                let (state, variable) = (self.copy_state(), self.place(node)?);
                let count = self.counted_from(self.meaning_in(&state, variable)?.node)?;
                let (_, then) = self.condition_in(&state, variable)?;
                return Some(Count { read_in: count.read_in.or(Some(then)), ..count });
            }
            Kind::Unary { op: Op::Length, right, .. } => {
                return Some(Count { list: *right, past: 0.0, read_in: None });
            }
            Kind::Binary { left, op: op @ (Op::Add | Op::Subtract), right, .. } => match constant(tree, *right) {
                Some(Key::Number(by)) => (*left, by, *op),
                _ => match constant(tree, *left)? {
                    Key::Number(by) if *op == Op::Add => (*right, by, *op),
                    _ => return None,
                },
            },
            _ => return None,
        };
        let count = self.counted_from(counted)?;
        Some(Count { past: if op == Op::Add { count.past + by } else { count.past - by }, ..count })
    }

    /// How far `key` goes past the last item of `list`: 0 for that item, and 1 for a new one.
    fn past_last(&self, list: NodeId, key: NodeId) -> Option<f64> {
        let count = self.counted_from(key)?;
        let is_longer = count.read_in.is_some_and(|then| self.copy_state().gains_items(&then));
        (!is_longer && self.place(count.list)? == self.place(list)?).then_some(count.past)
    }
}
