//! What assignments do to variables and fields.
use crate::check::Checker;
use crate::check::place::Step;
use crate::check::program::constant;
use crate::check::relate::Lookup;
use crate::check::state::Change;
use crate::check::types::{ClassDecl, Field, Kind as TypeKind, Pack, Shape, Type};
use crate::literal::Key;
use crate::parser::{BindingId, Kind, NodeId, Op};
use std::collections::BTreeMap;
use std::rc::Rc;

/// Whether a type is `any`, or a list, a map, or a union that holds `any`.
fn holds_any(t: &Type) -> bool {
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
fn states(shape: &Shape, key: &Lookup) -> bool {
    let Lookup::Name(name) = key else { return false };
    shape.fields.borrow().get(name).is_some_and(|field| field.stated)
}

/// Variables
impl Checker {
    /// Whether a finding is about `node`, or a cast in the source gives its type.
    fn is_reported(&self, node: NodeId) -> bool {
        let file = self.current();
        let span = file.tree().span(node);
        let mut reported = file.learned.reported.borrow().clone().into_iter();
        self.has_cast(node) || reported.any(|start| (span.start..span.end).contains(&start))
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
        self.report(name, "implicit-any", || {
            let name = String::from_utf8_lossy(&variable.name);
            format!("nothing checks `{name}`, because its value is `any`: write its real type, or `unknown`")
        });
    }

    /// What a place with a declared type holds after an assignment.
    pub(super) fn assigned(&self, got: &Type, declared: &Type) -> Type {
        if got.is_any() || got.is_unknown() {
            return declared.clone();
        }
        let is_known = !got.is_plain_table() && got.shape().is_none() && !holds_any(got);
        if is_known && self.is_sub(got, declared) {
            let open = self.filter(declared, |member| member.writable.is_none());
            return if self.is_sub(got, &open) { got.clone() } else { self.readonly(got) };
        }
        if self.has_nil(got) { declared.clone() } else { self.non_nil(declared) }
    }

    /// The type that an assignment to `node` must fit.
    pub(super) fn wanted(&self, node: NodeId) -> Option<Type> {
        let file = self.current();
        let node = file.tree().strip(node);
        let Kind::Index { left, .. } = file.tree().kind(node) else {
            return self.info(self.binding(node)?).declared;
        };
        let base = self.non_nil(&self.look(*left));
        if base.is_any() || base.is_never() || base.is_unknown() {
            return None;
        }
        let mut key = self.key_of(node);
        if base.open_shape().is_some_and(|shape| !states(shape, &key)) {
            return None;
        }
        if let Lookup::Type(t) = &key {
            key = Lookup::Type(self.non_nil(t));
        }
        let (found, is_indexed) = self.member(&base, &key)?;
        Some(self.optional_if(found, is_indexed))
    }

    /// `is_stated` says whether a comment gives the type `got`.
    pub(super) fn assign(&self, node: NodeId, got: &Type, value: Option<NodeId>, is_stated: bool) {
        let file = self.current();
        let node = file.tree().strip(node);
        self.see(node, got);
        if matches!(file.tree().kind(node), Kind::Index { .. }) {
            return self.assign_field(node, got, value, is_stated);
        }
        let Some(binding) = self.binding(node) else { return };
        let mut got = got.clone();
        let info = self.info(binding);
        if let Some(declared) = &info.declared {
            self.fit(value.unwrap_or(node), &got, declared, "assign-type-mismatch", None);
            got = self.assigned(&got, declared);
        } else if self.trial().and_then(|trial| trial.outside.clone()).is_some_and(|outside| outside.borrow().contains(&binding)) {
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

/// Fields
impl Checker {
    fn assign_field(&self, node: NodeId, got: &Type, value: Option<NodeId>, is_stated: bool) {
        let file = self.current();
        let tree = file.tree();
        let Kind::Index { left, op, right, .. } = tree.kind(node) else { unreachable!("the target is an index") };
        let (left, right) = (*left, *right);
        // The statement joins the paths that skip it.
        let base = self.step(left, &mut None);
        let base = if op.is_guarded() { self.non_nil(&base) } else { self.need(left, &base, "index") };
        self.see(left, &base);
        let mut key = self.key_of(node);
        if let Lookup::Type(_) = key {
            key = Lookup::Type(self.need(right, &self.expr(right, None), "index with"));
        }
        self.check_object(node, &base, &key);
        self.check_access(node, &base, &key);
        let place = self.place(node);
        let (step, key_type) = self.step_at(&key);
        if matches!(step, Step::Field(_)) && file.is_vendorable && is_environment(&base) {
            self.report(node, "shared-name", || {
                "every copy of this module writes this global; give each copy its own name".into()
            });
        }
        if base.class().is_some() || base.shape().is_some() {
            file.learned.followed.borrow_mut().insert(node);
        }
        if self.is_readonly(&base) {
            return self.report(node, "readonly", || format!("cannot write to this `{}`", self.show(&base)));
        }
        if let Some(target) = self.write_target(&base) {
            let Some(wanted) = self.places_of(&target, &key).into_iter().find(|t| !self.is_sub(got, t)) else {
                if self.member(&target, &key).is_none() {
                    self.report_no_field(node, &base, &key);
                }
                return;
            };
            self.fit(value.unwrap_or(node), got, &wanted, "assign-type-mismatch", None);
            return;
        }
        let mut now = got.clone();
        if let Some(shape) = base.open_shape().filter(|shape| !states(shape, &key)) {
            match &key {
                Lookup::Type(key) if got.is_nil() => {
                    let names = self.members(key).into_iter().filter_map(|key| key.literal().cloned());
                    for name in names.filter(|name| self.member(&base, &Lookup::Name(name.clone())).is_some()) {
                        self.add_field(&base, &name, got, false, is_stated, None);
                    }
                }
                Lookup::Type(key) => self.add_entry(&base, key, got),
                Lookup::Name(Key::Number(_)) => self.add_entry(&base, &self.integer(), got),
                Lookup::Name(name) => {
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
        let mut written = BTreeMap::from([(step, now.clone())]);
        // A key of the type `'left'|'right'` reaches the fields with those names.
        let keys = self.members(&key_type);
        let names = keys.iter().filter_map(Type::string_literal);
        written.extend(names.map(|name| (Step::Field(name.to_vec()), now.clone())));
        {
            let effects = self.frame().effects.clone();
            let mut all = effects.take();
            for (step, t) in &written {
                self.add_written(&mut all, step, t);
            }
            *effects.borrow_mut() = all;
        }
        if let Some(place) = place {
            self.add_change(Change::Assigned(place));
        }
        self.add_change(Change::Written(Rc::new(written)));
        self.write_any_field(left, &key_type, &now);
        if let Some(place) = place.filter(|_| !now.is_any() || value.is_some()) {
            self.know(place, now.clone());
        }
        let is_operator = matches!(
            tree.kind(tree.strip(right)),
            Kind::Binary { .. } | Kind::Unary { .. } | Kind::Index { .. } | Kind::Call { .. }
        );
        if matches!(key, Lookup::Type(_)) && is_operator && let Some(list) = self.place(left) {
            self.know(self.last_place(list), now);
        }
    }

    /// The table that a write goes to instead, as the `__newindex` of a class says in Lua.
    fn write_target(&self, t: &Type) -> Option<Type> {
        match &t.kind {
            TypeKind::Intersection(parts) => parts.iter().find_map(|part| self.write_target(part)),
            TypeKind::Class(class, _) => self.class_operator(class, "newindex"),
            _ => None,
        }
    }

    pub(super) fn report_no_field(&self, node: NodeId, base: &Type, key: &Lookup) {
        self.report(node, "inject-field", || {
            format!("`{}` has no field `{}`", self.show(base), self.show_key(key))
        });
    }

    /// Where a write with this key goes, and the type of the key.
    fn step_at(&self, key: &Lookup) -> (Step, Type) {
        match key {
            Lookup::Name(Key::String(name)) => (Step::Field(name.clone()), self.literal(Key::String(name.clone()))),
            Lookup::Name(Key::Number(_)) => (Step::Item, self.integer()),
            Lookup::Name(name) => (Step::Item, self.literal(name.clone())),
            Lookup::Type(key) => (Step::Item, key.clone()),
        }
    }

    /// Gives a field of a type that a comment declares a value, and returns what it holds then.
    fn assign_declared(
        &self,
        node: NodeId,
        base: &Type,
        key: &Lookup,
        got: &Type,
        value: Option<NodeId>,
        is_stated: bool,
    ) -> Type {
        let file = self.current();
        let tree = file.tree();
        let Kind::Index { left, right, .. } = tree.kind(node) else { unreachable!("the target is an index") };
        // A cast may have made the variable more than the class, such as callable.
        let class = self.class_table(*left);
        if let (Some(class), Lookup::Type(_)) = (&class, key) {
            self.find_next_in(class, Some(self.any()));
        }
        if let (Some(class), Lookup::Name(name)) = (class.as_ref().and_then(Type::class), key) {
            self.provide(class, name);
            let is_declared = class.declared.borrow().contains_key(name);
            if !is_declared && self.trial().is_some() {
                self.note_kept(self.class_member(class, name).map(|field| field.ty), got);
                return got.clone();
            }
            if !is_declared {
                self.add_member(class, name, got, is_stated, *right);
                return got.clone();
            }
        }
        // As in a table without a declared type, a new global is what the code gives it.
        if let Lookup::Name(only @ Key::String(name)) = key
            && is_environment(base)
            && self.global(&String::from_utf8_lossy(name)).is_none()
        {
            self.add_global(base, only, got, *right);
            return got.clone();
        }
        let Some((declared, is_indexed)) = self.member(base, key) else {
            if !base.is_var() {
                self.report_no_field(node, base, key);
            }
            return got.clone();
        };
        if got.is_nil() && is_indexed && matches!(base.kind, TypeKind::Array(_) | TypeKind::Tuple(_)) {
            if !matches!(tree.kind(tree.strip(*right)), Kind::Unary { op: Op::Length, .. }) {
                self.report(node, "assign-type-mismatch", || {
                    "a nil inside a list ends it early; use table.remove".into()
                });
            }
            return self.nil();
        }
        let allowed = self.optional_if(declared, is_indexed);
        // The table and the key can each be one alternative of a union, so the value has to fit
        // whichever they are. A table without a declared type becomes wider.
        let (open, stated) = self.members(base).into_iter().partition::<Vec<_>, _>(|t| t.open_shape().is_some());
        let (step, key_type) = self.step_at(key);
        open.iter().for_each(|t| self.put(t, &step, &key_type, got));
        let mut each = stated.iter().flat_map(|member| self.places_of(member, key));
        let wanted = each.find(|t| !self.is_sub(got, t)).unwrap_or_else(|| allowed.clone());
        self.fit(value.unwrap_or(node), got, &wanted, "assign-type-mismatch", None);
        self.assigned(got, &allowed)
    }

    /// Records that the code of the current file assigns a field of a class.
    pub(super) fn provide(&self, class: &ClassDecl, name: &Key) {
        self.current().learned.provided.borrow_mut().entry(class.id).or_default().insert(name.clone());
    }

    /// Adds a field that no comment declares. `at` is the name in the code that adds it.
    pub(super) fn add_member(&self, class: &Rc<ClassDecl>, name: &Key, t: &Type, is_stated: bool, at: NodeId) {
        // A function without `self`, such as `new`, belongs to one class.
        let is_own = t.function().is_some_and(|function| !function.has_self());
        if !self.is_quiet()
            && !is_own
            && let Some(message) = self.override_mismatch(class, name, t)
        {
            self.report(at, "override-type-mismatch", || message);
        }
        if let Key::String(text) = name {
            self.check_metamethod(class, text, t, at);
        }
        let ty = if !is_stated && t.literal().is_some() { self.widen(t) } else { t.clone() };
        let field = Field { from: Some(self.origin(at)), ..Field::new(ty, false) };
        self.current().learned.members.borrow_mut().entry(class.id).or_default().insert(name.clone(), field);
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
            self.fit(at, &got, &wanted, "assign-type-mismatch", None);
        }
    }

    /// Runs `read`, which evaluates what a statement assigns to `targets`. A function in it runs
    /// after the assignment, as in `id = on_event(function() stop(id) end)`.
    pub(super) fn while_assigning(&self, targets: &[NodeId], read: impl FnOnce() -> Vec<Pack>) -> Vec<Pack> {
        let before = self.flow.assigning.borrow().clone();
        let mut assigning = (*before).clone();
        assigning.extend(targets.iter().filter_map(|target| self.binding(*target)));
        *self.flow.assigning.borrow_mut() = assigning.into();
        let packs = read();
        *self.flow.assigning.borrow_mut() = before;
        packs
    }

    /// Whether `node` is 1 or more for certain, as in `1` and `#list + 1`.
    pub(super) fn is_index(&self, node: NodeId) -> bool {
        let file = self.current();
        let tree = file.tree();
        if let Some(Key::Number(value)) = constant(tree, node) {
            return value >= 1.0;
        }
        let Kind::Binary { left, op: Op::Add, right, .. } = tree.kind(node) else { return false };
        matches!(tree.kind(tree.strip(*left)), Kind::Unary { op: Op::Length, .. }) && self.is_index(tree.strip(*right))
    }
}
