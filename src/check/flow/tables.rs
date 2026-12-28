//! Table constructors, and the fields that code gives a table.
use super::{FieldName, Handoff, field_parts};
use crate::check::Checker;
use crate::check::program::constant;
use crate::check::relate::Lookup;
use crate::check::state::Change;
use crate::check::types::{Entry, Field, Kind as TypeKind, Made, Origin, Pack, Shape, Type, key_text};
use crate::literal::Key;
use crate::parser::{Kind, NodeId, Tree};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

pub(super) fn fields_of(tree: &Tree, table: NodeId) -> &[NodeId] {
    match tree.kind(table) {
        Kind::Table { fields, .. } => &fields.items,
        _ => &[],
    }
}

fn position_key(position: usize) -> Key {
    Key::Number(position as f64)
}

/// Constructors
impl Checker {
    /// The one name that a table field can have.
    pub(super) fn field_name(&self, field: FieldName) -> Option<Key> {
        let file = self.current();
        match field {
            FieldName::Positional => None,
            FieldName::Named(key) => Some(Key::String(file.tree().node_text(key).to_vec())),
            FieldName::Computed(key) => {
                constant(file.tree(), key).or_else(|| self.look(key).literal().cloned())
            }
        }
    }

    /// Which alternative of `want` a table constructor builds, and whether several fit. Its
    /// literal fields, such as `kind = 'leaf'`, tell most of them apart.
    pub(super) fn wanted_table(&self, table: NodeId, want: Option<&Type>) -> (Option<Type>, bool) {
        let file = self.current();
        let tree = file.tree();
        let mut options = want.map(|want| self.members(want)).unwrap_or_default();
        options.retain(|member| match &member.kind {
            TypeKind::Shape(shape) => !shape.open,
            TypeKind::Array(_) | TypeKind::Map(..) | TypeKind::Tuple(_) | TypeKind::Class(..) => true,
            kind => matches!(kind, TypeKind::Intersection(_)),
        });
        let (mut names, mut has_items) = (BTreeMap::new(), false);
        for field in fields_of(tree, table) {
            let (name, value) = field_parts(tree, *field);
            has_items |= matches!(name, FieldName::Positional);
            if let Some(name) = self.field_name(name) {
                names.insert(name, value);
            }
        }
        let takes_items = |option: &Type| !has_items || self.member(option, &Lookup::Name(position_key(1))).is_some();
        if options.len() < 2 {
            return (options.pop().filter(takes_items), false);
        }
        let fits = |option: &Type| {
            self.takes_fields(tree, option, &names)
                && self.fields(option).unwrap_or_default().iter().all(|(name, wanted)| {
                    wanted.optional || wanted.ty.literal().is_none() || names.contains_key(name)
                })
        };
        options.retain(|option| takes_items(option) && fits(option));
        if options.len() == 1 { (options.pop(), false) } else { (None, true) }
    }

    /// Whether a type has each of the names, and takes the values that are literals.
    pub(in crate::check) fn takes_fields(&self, tree: &Tree, t: &Type, given: &BTreeMap<Key, NodeId>) -> bool {
        given.iter().all(|(name, value)| {
            self.member_type(t, &Lookup::Name(name.clone())).is_some_and(|got| {
                constant(tree, *value).is_none_or(|value| self.is_sub(&self.literal(value), &got))
            })
        })
    }

    /// The type of a field's value, and whether a comment gives it.
    pub(super) fn field_value(&self, table: NodeId, field: NodeId, want: Option<&Type>) -> (Type, bool) {
        let file = self.current();
        let tree = file.tree();
        let (_, value) = field_parts(tree, field);
        let span = tree.span(field);
        let is_below = span.line != tree.span(table).line;
        let doc = if is_below { file.doc_at(span.line) } else { None };
        if let (Kind::Function { body, .. }, Some(doc)) = (tree.kind(value), doc.filter(|doc| doc.has_signature)) {
            return (self.closure(value, *body, Some(doc), None), true);
        }
        let beside = file.trailing_doc(span);
        if let Some(module) = beside.and_then(|doc| doc.module.as_ref()) {
            return (self.module(module).unwrap_or_else(|| self.any()), false);
        }
        let declared = doc.and_then(|doc| doc.types.first()).or_else(|| beside?.types.first());
        if let Some(declared) = declared.filter(|_| is_below) {
            let t = self.resolve(declared, &self.frame().vars);
            let got = self.expr(value, Some(&t));
            self.fit(value, &got, &t, "assign-type-mismatch", None);
            return (t, true);
        }
        (self.expr(value, want), false)
    }

    /// Adds every value of a constructor's last item, which may be a call that returns several.
    /// `position` is how many items come before it.
    fn add_last(&self, shape: &Type, position: usize, packs: &[Pack]) {
        for pack in packs {
            for (i, t) in pack.items.iter().enumerate() {
                if packs.len() == 1 && !t.is_nil() {
                    self.add_field(shape, &position_key(position + i + 1), &self.widen(t), true, false, None);
                } else {
                    self.add_entry(shape, &self.integer(), t);
                }
            }
            if let Some(rest) = &pack.rest {
                self.add_entry(shape, &self.integer(), rest);
            }
        }
    }

    /// The table that an unannotated constructor makes. Later assignments may give it more
    /// fields.
    pub(super) fn make_shape(&self, table: NodeId) -> Type {
        let (file, frame) = (self.current(), self.frame());
        let tree = file.tree();
        let known = file.learned.shapes.borrow().get(&table).cloned();
        let shape = known.unwrap_or_else(|| {
            let made = self.new_type(TypeKind::Shape(Rc::new(Shape { open: true, ..Shape::default() })));
            file.learned.shapes.borrow_mut().insert(table, made.clone());
            made
        });
        let made = Made { file: file.id, frame: frame.id, depth: frame.depth.get() };
        shape.shape().expect("a constructor makes a shape").made.set(Some(made));
        self.see(table, &shape);
        let mut position = 0;
        let fields = fields_of(tree, table);
        for (i, field) in fields.iter().enumerate() {
            let (name, value) = field_parts(tree, *field);
            if let FieldName::Positional = name {
                if i + 1 == fields.len() {
                    self.add_last(&shape, position, &self.multi(value, None));
                } else {
                    let t = self.widen(&self.field_value(table, *field, None).0);
                    self.add_field(&shape, &position_key(position + 1), &t, true, false, None);
                }
                position += 1;
                continue;
            }
            let known = self.field_name(name);
            let (t, stated) = self.field_value(table, *field, None);
            if let FieldName::Named(key) = name {
                self.see(key, &t);
            }
            let (FieldName::Named(key) | FieldName::Computed(key)) = name else { continue };
            match known {
                Some(known) => self.add_field(&shape, &known, &t, true, stated, Some(key)),
                None => {
                    let key_type = self.need(key, &self.expr(key, None), "index with");
                    self.add_entry(&shape, &self.widen(&key_type), &self.widen(&t));
                }
            }
        }
        shape
    }

    /// Whether the fields that a type does not have may still be in a table of that type.
    fn is_extensible(&self, target: &Type) -> bool {
        if target.class().is_some_and(|class| self.is_extended(&class.name)) {
            return true;
        }
        // Its own methods may use fields that its type does not tell others about.
        let is_method = |field: &Field| {
            field.ty.function().is_some_and(|f| f.has_self())
        };
        target.shape().is_some() && self.fields(target).unwrap_or_default().values().any(is_method)
    }

    /// Checks a constructor against the type that its place wants.
    pub(super) fn build(&self, table: NodeId, target: &Type) -> Type {
        self.report_missing(table, target, &self.build_partly(table, target));
        target.clone()
    }

    /// The same, but gives the required fields that the constructor lacks.
    pub(super) fn build_partly(&self, table: NodeId, target: &Type) -> Vec<Key> {
        const CODE: &str = "assign-type-mismatch";
        let file = self.current();
        let tree = file.tree();
        self.see(table, target);
        let is_extensible = self.is_extensible(target);
        let (mut given, mut position) = (BTreeSet::new(), 0);
        let fields = fields_of(tree, table);
        for (i, field) in fields.iter().enumerate() {
            let (name, value) = field_parts(tree, *field);
            let key = if let FieldName::Positional = name {
                position += 1;
                Some(position_key(position))
            } else {
                self.field_name(name)
            };
            let read = match (&key, name) {
                (Some(key), _) => Lookup::Name(key.clone()),
                (None, FieldName::Computed(at) | FieldName::Named(at)) => {
                    let t = self.expr(at, None);
                    Lookup::Type(if self.has_nil(&t) { self.need(at, &t, "index with") } else { t })
                }
                (None, FieldName::Positional) => unreachable!("an item has a position"),
            };
            let wanted = self.member(target, &read);
            let wanted_type = wanted.as_ref().map(|(t, _)| t);
            if matches!(name, FieldName::Positional) && i + 1 == fields.len() {
                for pack in self.multi(value, wanted_type) {
                    if let Some(wanted) = wanted_type {
                        self.fit(value, &self.value_at(&pack, 0), &self.optional(wanted), CODE, None);
                    }
                }
            } else {
                let (t, _) = self.field_value(table, *field, wanted_type);
                if let FieldName::Named(key) = name {
                    self.see(key, &t);
                }
                if let Some((wanted, is_indexed)) = wanted {
                    self.fit(value, &t, &self.optional_if(wanted, is_indexed), CODE, None);
                } else if !is_extensible {
                    self.report(*field, "inject-field", || {
                        format!("`{}` has no field `{}`", self.show(target), self.show_key(&read))
                    });
                }
            }
            given.extend(key);
        }
        self.missing(target, &given)
    }

    fn missing(&self, target: &Type, given: &BTreeSet<Key>) -> Vec<Key> {
        let computed = target.class().and_then(|class| self.class_member(class, &Key::String("__index".into())));
        if computed.is_some_and(|field| field.ty.is_fn()) {
            return Vec::new();
        }
        let mut missing = Vec::new();
        for (name, wanted) in self.fields(target).unwrap_or_default() {
            let is_optional = wanted.optional || self.has_nil(&wanted.ty) || wanted.ty.is_any();
            let is_static = || target.class().is_some_and(|class| self.is_given(class, &name));
            if !is_optional && !given.contains(&name) && !is_static() {
                missing.push(name);
            }
        }
        missing
    }

    pub(super) fn report_missing(&self, node: NodeId, target: &Type, missing: &[Key]) {
        if missing.is_empty() {
            return;
        }
        let mut missing: Vec<String> = missing.iter().map(key_text).collect();
        missing.sort();
        self.report(node, "missing-fields", || {
            format!("`{}` needs `{}`", self.show(target), missing.join("`, `"))
        });
    }

    /// The items of a list that is written in place, such as `{ 'a', 'b' }`, or None when the
    /// values do not each give one item. No other code can reach the list, so `'a'` stays `'a'`
    /// and is not a `string`.
    pub(super) fn list_in_place(&self, node: NodeId) -> Option<Type> {
        let file = self.current();
        let tree = file.tree();
        let node = tree.strip(node);
        let fields = fields_of(tree, node);
        let (_, last) = field_parts(tree, *fields.last()?);
        let is_item = |field: &NodeId| matches!(tree.kind(*field), Kind::PositionalField { .. });
        let gives_several = matches!(tree.kind(tree.strip(last)), Kind::Vararg { .. } | Kind::Call { .. });
        if gives_several || !fields.iter().all(is_item) {
            return None;
        }
        let items = fields.iter().map(|field| self.field_value(node, *field, None).0).collect();
        Some(self.array(self.union(items)))
    }
}

/// Fields that code adds
impl Checker {
    /// Whether another file made the table. What this file adds to it is for this file only:
    /// the others see the table as its own file makes it, so what they see does not depend on
    /// which file runs first.
    fn is_foreign(&self, shape: &Shape) -> bool {
        shape.made.get().is_some_and(|made| made.file != self.current().id)
    }

    pub(super) fn add_entry(&self, t: &Type, key: &Type, val: &Type) {
        let Some(shape) = t.shape() else { return };
        if self.is_outside(t) {
            return self.note_kept(self.member_type(t, &Lookup::Type(key.clone())), val);
        }
        if self.is_foreign(shape) || val.is_nil() || val.is_never() {
            return;
        }
        let (key, mut val) = (self.non_nil(&self.widen(key)), self.non_nil(val));
        if matches!(val.literal(), Some(Key::Number(_))) {
            val = self.widen(&val);
        }
        let known = shape.index.borrow().first().cloned();
        let Some(known) = known else {
            shape.index.borrow_mut().push(Entry { key, val, optional: false });
            return;
        };
        if known.val.is_any() && !val.is_any() && !self.is_quiet() {
            return;
        }
        let entry = Entry { key: self.either(&known.key, &key), val: self.either(&known.val, &val), ..known };
        shape.index.borrow_mut()[0] = entry;
    }

    pub(super) fn origin(&self, node: NodeId) -> Origin {
        let file = self.current();
        let span = file.tree().span(node);
        Origin { path: file.path.clone(), line: span.line, column: span.column }
    }

    /// `is_certain` says whether every use of the table has the field, `is_stated` whether a
    /// comment gives its type, and `at` is the name in the code that adds it.
    pub(super) fn add_field(
        &self,
        table: &Type,
        name: &Key,
        t: &Type,
        is_certain: bool,
        is_stated: bool,
        at: Option<NodeId>,
    ) {
        let Some(shape) = table.shape() else { return };
        if self.is_outside(table) {
            return self.note_kept(self.member_type(table, &Lookup::Name(name.clone())), t);
        }
        let from = || at.map(|at| self.origin(at));
        if self.is_foreign(shape) {
            let file = self.current();
            let known = file.learned.added.borrow().get(&table.id).and_then(|fields| fields.get(name).cloned());
            let ty = known.as_ref().map_or_else(|| t.clone(), |known| self.either(&known.ty, t));
            let field = Field { ty, optional: false, stated: false, from: known.and_then(|known| known.from).or_else(from) };
            file.learned.added.borrow_mut().entry(table.id).or_default().insert(name.clone(), field);
            return;
        }
        let is_widened = !is_stated && matches!(t.literal(), Some(Key::Number(_) | Key::Boolean(_)));
        let kept = if is_widened { self.widen(t) } else { t.clone() };
        let known = shape.fields.borrow().get(name).cloned();
        let field = match known {
            None => Field { ty: kept, optional: !is_certain, stated: is_stated, from: from() },
            Some(known) => {
                let is_same_function = known.ty.is_fn() && kept.is_fn() && known.ty.body() == kept.body();
                Field {
                    ty: if is_same_function { kept } else { self.either(&known.ty, &kept) },
                    optional: known.optional && !is_certain,
                    stated: known.stated || is_stated,
                    from: known.from,
                }
            }
        };
        shape.fields.borrow_mut().insert(name.clone(), field);
    }

    /// Records that the table in `node` got the value `t` at `key`, which can be the name of any
    /// field when it is a `string`.
    pub(super) fn write_any_field(&self, node: NodeId, key: &Type, t: &Type) {
        if !self.members(key).iter().any(|key| key.is_string() && key.literal().is_none()) {
            return;
        }
        let Some(table) = self.place(node) else { return };
        let effects = self.frame().effects.clone();
        let mut all = effects.take();
        self.add_written_in(&mut all, table, t);
        *effects.borrow_mut() = all;
        self.add_change(Change::WrittenIn(table, t.clone()));
    }

    /// Gives an empty table the items that a function may put in it.
    pub(super) fn fill(&self, given: &Type, wanted: &Type) {
        if !given.open_shape().is_some_and(|shape| shape.fields.borrow().is_empty()) {
            return;
        }
        for member in self.members(wanted) {
            match &member.kind {
                TypeKind::Array(item) => self.add_entry(given, &self.integer(), item),
                TypeKind::Map(key, val) => self.add_entry(given, key, val),
                _ => {}
            }
        }
    }
}

/// Fit
impl Checker {
    /// The function type that `want` gives a function, when every function type in it says that
    /// the function does not suspend.
    fn only_plain_function(&self, want: &Type) -> Option<Type> {
        let mut plain = None;
        for member in self.members(want) {
            match member.function() {
                // A type that the checker found itself promises nothing.
                Some(function) if function.is_async || function.body.is_some() => return None,
                Some(_) => plain = Some(member.clone()),
                None if !member.is_nil() && self.is_sub(&self.basic().function, &member) => return None,
                None => {}
            }
        }
        plain
    }

    /// Reports a value that does not fit its place. `callee` is the function whose argument
    /// `node` is, and which one.
    pub(super) fn fit(
        &self,
        node: NodeId,
        got: &Type,
        want: &Type,
        code: &'static str,
        callee: Option<(&Type, usize)>,
    ) -> bool {
        if self.is_sub(got, want) {
            let plain = if got.is_fn() { self.only_plain_function(want) } else { None };
            if let Some(want) = plain.filter(|_| !self.is_dead()) {
                let callee = callee.map(|(callee, index)| (callee.clone(), index));
                self.frame().handoffs.borrow_mut().push(Handoff { node, function: got.clone(), want, callee });
            }
            return true;
        }
        self.report(node, code, || format!("expected `{}` but found `{}`", self.show(want), self.show(got)));
        if got.is_unknown() {
            self.forgive(node);
        }
        false
    }
}
