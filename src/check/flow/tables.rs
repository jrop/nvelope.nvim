//! Table constructors, and the fields that code gives a table.
use super::calls::is_function;
use super::expressions::Spread;
use super::{FieldName, Fit, Handoff, field_parts};
use crate::check::{Checker, Code};
use crate::check::program::constant;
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

pub(super) fn position_key(position: usize) -> Key {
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
        let takes_items = |option: &Type| !has_items || self.member(option, &self.literal(position_key(1))).is_some();
        if options.len() < 2 {
            return (options.pop().filter(takes_items), false);
        }
        let is_tag = |t: &Type| self.members(t).iter().all(|member| member.literal().is_some());
        let has_tags = |option: &Type| {
            self.fields(option).unwrap_or_default().iter().all(|(name, wanted)| match names.get(name) {
                None => wanted.optional || !is_tag(&wanted.ty),
                Some(value) => constant(tree, *value).is_none_or(|value| {
                    !is_tag(&self.non_nil(&wanted.ty)) || self.is_sub(&self.literal(value), &wanted.ty)
                }),
            })
        };
        options.retain(|option| takes_items(option) && has_tags(option));
        // A name that the only alternative with these tags does not have is a mistake in it.
        if options.len() > 1 {
            options.retain(|option| self.takes_fields(tree, option, &names));
        }
        if options.len() == 1 { (options.pop(), false) } else { (None, true) }
    }

    /// Whether a type has each of the names, and takes the values that are literals.
    pub(in crate::check) fn takes_fields(&self, tree: &Tree, t: &Type, given: &BTreeMap<Key, NodeId>) -> bool {
        given.iter().all(|(name, value)| {
            self.member_type(t, &self.literal(name.clone())).is_some_and(|got| {
                constant(tree, *value).is_none_or(|value| self.is_sub(&self.literal(value), &got))
            })
        })
    }

    /// The type of a field's value, and whether a comment gives it.
    pub(super) fn field_value(&self, table: NodeId, field: NodeId, want: Option<&Type>) -> (Type, bool) {
        self.commented_value(table, field, want).unwrap_or_else(|| {
            let file = self.current();
            (self.expr(field_parts(file.tree(), field).1, want), false)
        })
    }

    /// The same, for a value that a comment describes.
    fn commented_value(&self, table: NodeId, field: NodeId, want: Option<&Type>) -> Option<(Type, bool)> {
        if let Some(stated) = self.stated_value(table, field, want) {
            return Some((stated, true));
        }
        let file = self.current();
        let module = file.trailing_doc(file.tree().span(field))?.module.as_ref()?;
        Some((self.module(module).unwrap_or_else(|| self.any()), false))
    }

    /// The items that a positional field gives, which are several for a call at the end.
    pub(super) fn field_items(&self, table: NodeId, field: NodeId, want: Option<&Type>) -> Spread {
        if let Some((t, _)) = self.commented_value(table, field, want) {
            return self.spread(&[Pack::of(vec![t])]);
        }
        let file = self.current();
        let (_, value) = field_parts(file.tree(), field);
        if fields_of(file.tree(), table).last() == Some(&field) {
            return self.spread(&self.multi(value, want));
        }
        self.spread(&[Pack::of(vec![self.expr(value, want)])])
    }

    /// The type that a comment gives a field's value.
    fn stated_value(&self, table: NodeId, field: NodeId, want: Option<&Type>) -> Option<Type> {
        let file = self.current();
        let tree = file.tree();
        let (_, value) = field_parts(tree, field);
        let span = tree.span(field);
        if span.line == tree.span(table).line {
            return None;
        }
        let doc = file.doc_at(span.line);
        if let (Some(body), Some(doc)) = (tree.function_body(value), doc.filter(|doc| doc.has_signature)) {
            return Some(self.closure(value, body, Some(doc), want));
        }
        let beside = file.trailing_doc(span);
        if beside.is_some_and(|doc| doc.module.is_some()) {
            return None;
        }
        let declared = doc.and_then(|doc| doc.types.first()).or_else(|| beside?.types.first())?;
        let t = self.resolve(declared, &self.frame().vars);
        let got = self.expr(value, Some(&t));
        self.fit(value, &got, &t, Code::AssignTypeMismatch, None);
        Some(t)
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
        for field in fields_of(tree, table) {
            let (name, _) = field_parts(tree, *field);
            if let FieldName::Positional = name {
                let Spread { items, least, rest } = self.field_items(table, *field, None);
                for (i, t) in items.iter().enumerate() {
                    position += 1;
                    if i < least && !t.is_nil() {
                        self.add_field(&shape, &position_key(position), &self.widen(t), true, false, None);
                    } else {
                        self.add_entry(&shape, &self.integer(), t);
                    }
                }
                if let Some(rest) = rest {
                    self.add_entry(&shape, &self.integer(), &rest);
                }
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

    /// Whether a table of a type may still have a field that the type does not have.
    fn may_have(&self, target: &Type, read: &Type) -> bool {
        if let Some(class) = target.class() {
            return self.child_classes(&class.name).iter().any(|child| self.member(child, read).is_some());
        }
        // Its own methods may use fields that its type does not tell others about.
        let is_method = |field: &Field| {
            field.ty.function().is_some_and(|f| f.has_self())
        };
        target.shape().is_some() && self.fields(target).unwrap_or_default().values().any(is_method)
    }

    /// Checks a constructor against the type that its place wants. Only that place is read-only,
    /// not the new table.
    pub(super) fn build(&self, table: NodeId, target: &Type) -> Type {
        self.report_missing(table, target, &self.build_partly(table, target, None));
        self.writable(target)
    }

    /// The same, but gives the required fields that the constructor lacks.
    /// `index` is where the metatable of the new table sends a read of a field that it lacks.
    pub(super) fn build_partly(&self, table: NodeId, target: &Type, index: Option<&Type>) -> Vec<Key> {
        const CODE: Code = Code::AssignTypeMismatch;
        let file = self.current();
        let tree = file.tree();
        self.see(table, target);
        let (mut given, mut position) = (BTreeSet::new(), 0);
        let fields = fields_of(tree, table);
        let mut keyed = Vec::new();
        for field in fields {
            let (name, _) = field_parts(tree, *field);
            let key = if let FieldName::Positional = name {
                position += 1;
                Some(position_key(position))
            } else {
                self.field_name(name)
            };
            keyed.push((*field, key));
        }
        if self.has_unsolved(target) {
            // The other fields say what the parameters of a function are.
            keyed.sort_by_key(|(field, _)| is_function(tree, field_parts(tree, *field).1));
        }
        for (field, key) in keyed {
            let (name, value) = field_parts(tree, field);
            let read = match (&key, name) {
                (Some(key), _) => self.literal(key.clone()),
                (None, FieldName::Computed(at) | FieldName::Named(at)) => {
                    let t = self.expr(at, None);
                    if self.has_nil(&t) { self.need(at, &t, "index with") } else { t }
                }
                (None, FieldName::Positional) => unreachable!("an item has a position"),
            };
            let wanted = self.member(target, &read);
            let wanted_type = wanted.as_ref().map(|(t, _)| t);
            let check = |read: &Type, wanted: Option<(Type, bool)>, t: &Type| {
                if let Some((wanted, is_indexed)) = wanted {
                    self.fit(value, t, &self.optional_if(wanted, is_indexed), CODE, None);
                } else if !self.may_have(target, read) {
                    self.report(field, Code::InjectField, || {
                        format!("`{}` has no field `{}`", self.show(target), self.show_key(read))
                    });
                }
            };
            if let (FieldName::Positional, Some(Key::Number(first))) = (name, &key) {
                let Spread { items, rest, .. } = self.field_items(table, field, wanted_type);
                let position = |i: usize| Key::Number(first + i as f64);
                for (i, t) in items.iter().enumerate() {
                    let read = self.literal(position(i));
                    check(&read, self.member(target, &read), t);
                    given.insert(position(i));
                }
                let read = self.literal(position(items.len()));
                if let Some((rest, wanted)) = rest.zip(self.member(target, &read)) {
                    check(&read, Some(wanted), &rest);
                }
                continue;
            }
            let (t, _) = self.field_value(table, field, wanted_type);
            if let FieldName::Named(key) = name {
                self.see(key, &t);
            }
            check(&read, wanted, &t);
            given.extend(key);
        }
        self.missing(target, &given, index)
    }

    fn missing(&self, target: &Type, given: &BTreeSet<Key>, index: Option<&Type>) -> Vec<Key> {
        let mut missing = Vec::new();
        let methods = if index.is_none() { self.methods(target) } else { Default::default() };
        for (name, wanted) in self.fields(target).unwrap_or_default().into_iter().chain(methods) {
            let is_optional = wanted.optional || self.has_nil(&wanted.ty) || wanted.ty.is_any();
            let is_static = || index.is_some_and(|index| self.finds(index, &name));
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
        self.report(node, Code::MissingFields, || {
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
            return self.note_kept(Some(self.items_so_far(t, key)), val);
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

    /// Records a field that the current file gives a table of another file.
    fn add_here(&self, table: &Type, name: &Key, t: &Type, from: Option<Origin>) {
        let file = self.current();
        let known = file.learned.added.borrow().get(table).and_then(|fields| fields.get(name).cloned());
        let ty = known.as_ref().map_or_else(|| t.clone(), |known| self.either(&known.ty, t));
        let field = Field { ty, optional: false, stated: false, from: known.and_then(|known| known.from).or(from) };
        file.learned.added.borrow_mut().entry(table.clone()).or_default().insert(name.clone(), field);
    }

    /// Records a global that no library declares.
    pub(super) fn add_global(&self, globals: &Type, name: &Key, t: &Type, at: NodeId) {
        if self.trial().is_none() {
            self.add_here(globals, name, &self.widen(t), Some(self.origin(at)));
        }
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
            return self.note_kept(self.member_type(table, &self.literal(name.clone())), t);
        }
        let from = || at.map(|at| self.origin(at));
        if self.is_foreign(shape) {
            return self.add_here(table, name, t, from());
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

    /// Makes the type of a table without a declared one as wide as the place `want` needs.
    fn widen_for(&self, t: &Type, want: &Type, takes: impl FnOnce() -> bool) {
        let open: Vec<Type> = self.members(t).into_iter().filter(|member| member.open_shape().is_some()).collect();
        if open.is_empty() {
            return;
        }
        let writes: Vec<(Type, Type)> = self.members(want).iter().flat_map(|member| self.writes_of(member)).collect();
        let lacks = |t: &Type, (key, val): &(Type, Type)| !self.has_room(t, key, val);
        if !open.iter().any(|t| writes.iter().any(|write| lacks(t, write))) || takes() {
            return;
        }
        for t in &open {
            for (key, val) in writes.iter().filter(|write| lacks(t, write)) {
                self.put(t, key, val);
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
                Some(function) if function.is_async || function.closure.is_some() => return None,
                Some(_) => plain = Some(member.clone()),
                None if !member.is_nil() && self.is_sub(&self.basic().function, &member) => return None,
                None => {}
            }
        }
        plain
    }

    /// Reports a field that no type of a place has, for a variable that only stands for the new
    /// table in it.
    fn check_spare_fields(&self, node: NodeId, got: &Type, want: &Type) {
        let is_used_once = |binding| self.current().source.usage.used_once.contains(&binding);
        let Some(shape) = got.open_shape().filter(|_| self.binding(node).is_some_and(is_used_once)) else { return };
        let options = self.members(&self.non_nil(want));
        let names_fields = |t: &Type| t.class().is_some() || t.shape().is_some_and(|shape| !shape.open);
        if options.is_empty() || !options.iter().all(names_fields) {
            return;
        }
        for name in shape.fields.borrow().keys() {
            let read = self.literal(name.clone());
            if !options.iter().any(|t| self.member(t, &read).is_some() || self.may_have(t, &read)) {
                self.report_no_field(node, want, &read);
            }
        }
    }

    /// Reports a value that does not fit its place. `callee` is the function whose argument
    /// `node` is, and which one.
    pub(super) fn fit(
        &self,
        node: NodeId,
        got: &Type,
        want: &Type,
        code: Code,
        callee: Option<(&Type, usize)>,
    ) -> bool {
        self.log("fit", || format!("`{}` is {}, and its place wants {}", self.code(node), self.show(got), self.show(want)));
        self.note_place(node, got, want);
        let fits = if self.is_dead() { self.is_sub(got, want) } else { self.constrain(got, want) };
        let takes = || callee.is_some_and(|(callee, i)| self.takes_table(callee, i, got));
        if fits || self.reads_fit(got, want) && takes() {
            self.widen_for(got, want, takes);
            self.check_spare_fields(node, got, want);
            if callee.is_none() && !got.is_fn() && self.has_unsolved(want) {
                self.flow().unsolved_fits.borrow_mut().push(Fit { node, got: got.clone(), want: want.clone(), code });
            }
            let plain = if got.is_fn() { self.only_plain_function(want) } else { None };
            if let Some(want) = plain.filter(|_| !self.is_dead()) {
                let callee = callee.map(|(callee, index)| (callee.clone(), index));
                self.frame().handoffs.borrow_mut().push(Handoff { node, function: got.clone(), want, callee });
            }
            return true;
        }
        self.report(node, code, || {
            format!("expected `{}` but found `{}`", self.show(&self.so_far(want)), self.show(&self.so_far(got)))
        });
        if got.is_unknown() {
            self.forgive(node);
        }
        false
    }
}
