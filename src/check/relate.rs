//! How types relate: which values fit where, what a class holds, and what a call's arguments
//! say about its type parameters.
use super::Checker;
use super::types::{ClassDecl, Entry, Limits, Field, Fields, Function, Kind, Pack, Param, Type};
use crate::literal::Key;
use std::collections::BTreeMap;
use std::rc::Rc;

/// What stands in the place of each type parameter.
pub type Subst = BTreeMap<Type, Type>;

/// What names a member: a field's name, or the type of a computed key.
#[derive(Clone, Debug)]
pub enum Lookup {
    Name(Key),
    Type(Type),
}

impl From<Type> for Lookup {
    fn from(key: Type) -> Lookup {
        match key.literal() {
            Some(value) => Lookup::Name(value.clone()),
            None => Lookup::Type(key),
        }
    }
}

impl From<&str> for Lookup {
    fn from(name: &str) -> Lookup {
        Lookup::Name(Key::String(name.into()))
    }
}

/// The type that a read gives, and whether the key may be missing at runtime.
pub type Found = (Type, bool);

/// A fact about a type parameter: a value that goes into it, or a type that takes its values.
pub struct Learned {
    var: Type,
    is_lower: bool,
}

fn holds_tables(t: &Type) -> bool {
    use Kind::*;
    matches!(
        t.kind,
        Class(..) | Shape(_) | Array(_) | Map(..) | Tuple(_) | Table | Namespace(_) | Intersection(_)
    )
}

/// Which parameter of `wanted` says what a function with `count` parameters gets as number
/// `i`, or None when `...` does.
fn param_at(wanted: &Function, count: usize, i: usize) -> Option<usize> {
    let after = wanted.after_vararg.unwrap_or(0);
    let params = wanted.params.len();
    if after == 0 || i + after < params {
        return Some(i);
    }
    (i + after >= count).then(|| i + params - count)
}

/// The types from the one at `start` on, as one type.
fn pack_from(checker: &Checker, got: &Pack, start: usize) -> Type {
    match got.items.get(start) {
        Some(pack) if matches!(pack.kind, Kind::Pack(_)) => pack.clone(),
        _ => {
            let items = got.items.get(start..).unwrap_or_default().to_vec();
            checker.pack(Pack { items, rest: got.rest.clone() })
        }
    }
}

/// Substitution
impl Checker {
    pub(super) fn subst_pack(&self, pack: &Pack, map: &Subst) -> Pack {
        let mut out = Pack::default();
        for item in &pack.items {
            let new = self.subst(item, map);
            match &new.kind {
                Kind::Pack(inner) => {
                    out.items.extend(inner.items.iter().cloned());
                    out.rest = inner.rest.clone();
                }
                _ => out.items.push(new),
            }
        }
        if let Some(rest) = &pack.rest {
            let rest = self.subst(rest, map);
            match &rest.kind {
                Kind::Pack(inner) => {
                    out.items.extend(inner.items.iter().cloned());
                    out.rest = inner.rest.clone();
                }
                _ => out.rest = Some(rest),
            }
        }
        out
    }

    /// Whether `t` holds a type parameter.
    pub(super) fn has_vars(&self, t: &Type) -> bool {
        if let Some(known) = self.with_vars.borrow().get(&t.id) {
            return *known;
        }
        self.with_vars.borrow_mut().insert(t.id, false);
        let any = |list: &[Type]| list.iter().any(|inner| self.has_vars(inner));
        let in_pack = |pack: &Pack| any(&pack.items) || pack.rest.as_ref().is_some_and(|rest| self.has_vars(rest));
        let found = t.writable.as_ref().is_some_and(|writable| self.has_vars(writable))
            || match &t.kind {
                Kind::Var { .. } | Kind::Mapped { .. } | Kind::Access(..) | Kind::Keyof(_) => true,
                Kind::Union(list) | Kind::Intersection(list) | Kind::Class(_, list) | Kind::Ref(_, list) => any(list),
                Kind::Array(item) | Kind::Template(item) => self.has_vars(item),
                Kind::Map(key, val) => self.has_vars(key) || self.has_vars(val),
                Kind::Tuple(pack) | Kind::Pack(pack) => in_pack(pack),
                Kind::Fn(function) => {
                    let function = function.borrow().clone();
                    function.vararg.iter().any(|t| self.has_vars(t))
                        || function.params.iter().filter_map(|param| param.ty.as_ref()).any(|t| self.has_vars(t))
                        || function.rets.iter().flat_map(|rets| rets.iter()).any(in_pack)
                        || any(&function.overloads)
                }
                Kind::Shape(shape) if !shape.open => {
                    shape.fields.borrow().values().any(|field| self.has_vars(&field.ty))
                        || shape.index.borrow().iter().any(|entry| self.has_vars(&entry.key) || self.has_vars(&entry.val))
                }
                _ => false,
            };
        self.with_vars.borrow_mut().insert(t.id, found);
        found
    }

    pub(super) fn subst(&self, t: &Type, map: &Subst) -> Type {
        if map.is_empty() || !self.has_vars(t) {
            return t.clone();
        }
        if let Some(writable) = &t.writable {
            return self.readonly(&self.subst(writable, map));
        }
        let each = |list: &[Type]| -> Vec<Type> { list.iter().map(|inner| self.subst(inner, map)).collect() };
        match &t.kind {
            Kind::Var { .. } => map.get(t).unwrap_or(t).clone(),
            Kind::Union(members) => self.union(each(members)),
            Kind::Intersection(members) => self.intersection(each(members)),
            Kind::Array(item) => self.array(self.subst(item, map)),
            Kind::Template(name) => {
                let new = self.subst(name, map);
                if new == *name { t.clone() } else { self.new_type(Kind::Template(new)) }
            }
            Kind::Map(key, val) => self.map(self.subst(key, map), self.subst(val, map)),
            Kind::Tuple(pack) => self.tuple(self.subst_pack(pack, map)),
            Kind::Pack(pack) => self.pack(self.subst_pack(pack, map)),
            Kind::Class(decl, args) => self.class(decl, each(args)),
            Kind::Ref(decl, args) => self.reference(decl, each(args)),
            Kind::Fn(function) => {
                let function = function.borrow().clone();
                self.subst_function(t, function, map)
            }
            Kind::Shape(shape) => {
                let mut fields = shape.fields.borrow().clone();
                for field in fields.values_mut() {
                    field.ty = self.subst(&field.ty, map);
                    field.stated = false;
                }
                let index: Vec<Entry> =
                    shape.index.borrow().iter().map(|entry| self.subst_entry(entry, map)).collect();
                let has_same_fields =
                    shape.fields.borrow().values().zip(fields.values()).all(|(old, new)| old.ty == new.ty);
                let is_same = |(old, new): (&Entry, &Entry)| old.key == new.key && old.val == new.val;
                if has_same_fields && shape.index.borrow().iter().zip(&index).all(is_same) {
                    return t.clone();
                }
                self.new_shape(fields, index)
            }
            Kind::Keyof(inner) => {
                let new = self.subst(inner, map);
                if new.is_unsolved() || new.is_var() {
                    return if new == *inner { t.clone() } else { self.new_type(Kind::Keyof(new)) };
                }
                let Some(fields) = self.fields(&new) else {
                    return self.basic().string.clone();
                };
                self.union(fields.into_keys().map(|name| self.literal(name)).collect())
            }
            Kind::Access(object, key) => {
                let (new, new_key) = (self.subst(object, map), self.subst(key, map));
                if [&new, &new_key].iter().any(|t| t.is_unsolved() || t.is_var()) {
                    let is_same = new == *object && new_key == *key;
                    return if is_same { t.clone() } else { self.access(new, new_key) };
                }
                self.member_type(&new, &new_key.into()).unwrap_or_else(|| self.any())
            }
            Kind::Mapped { key, keys, val } => {
                let is_same = |part: &Type| self.subst(part, map) == *part;
                let waits = matches!(&keys.kind, Kind::Keyof(source) if source.is_unsolved());
                if waits && is_same(keys) && is_same(val) { t.clone() } else { self.subst_mapped(key, keys, val, map) }
            }
            _ => t.clone(),
        }
    }

    fn subst_entry(&self, entry: &Entry, map: &Subst) -> Entry {
        Entry { key: self.subst(&entry.key, map), val: self.subst(&entry.val, map), optional: entry.optional }
    }

    /// `t`, which is `function`, with other types in the places of its type parameters.
    fn subst_function(&self, t: &Type, mut function: Function, map: &Subst) -> Type {
        let parts = |function: &Function| {
            let params: Vec<_> = function.params.iter().map(|param| param.ty.clone()).collect();
            (params, function.vararg.clone(), function.rets.clone(), function.overloads.clone())
        };
        let before = parts(&function);
        for param in &mut function.params {
            param.ty = param.ty.as_ref().map(|t| self.subst(t, map));
            param.contextual = false;
        }
        if let Some(vararg) = function.vararg.take() {
            let vararg = self.subst(&vararg, map);
            if let Kind::Pack(pack) = &vararg.kind {
                let before = function.params.len() - function.after_vararg.unwrap_or(0);
                let added = pack.items.iter().enumerate().map(|(i, t)| Param {
                    name: format!("_{}", i + 1),
                    ty: Some(t.clone()),
                    optional: false,
                    contextual: false,
                });
                function.params.splice(before..before, added);
                function.vararg = pack.rest.clone();
            } else {
                function.vararg = Some(vararg);
            }
        }
        function.rets = function.rets.map(|rets| Rc::new(rets.iter().map(|pack| self.subst_pack(pack, map)).collect()));
        function.overloads = function.overloads.iter().map(|overload| self.subst(overload, map)).collect();
        if parts(&function) == before { t.clone() } else { self.new_fn(function) }
    }

    pub(super) fn subst_mapped(&self, key: &Type, keys: &Type, val: &Type, map: &Subst) -> Type {
        let source = match &keys.kind {
            Kind::Keyof(inner) => Some(self.subst(inner, map)),
            _ => None,
        };
        if let Some(source) = source.as_ref().filter(|source| source.is_unsolved()) {
            let keys = self.new_type(Kind::Keyof(source.clone()));
            return self.new_type(Kind::Mapped { key: key.clone(), keys, val: self.subst(val, map) });
        }
        let Some(fields) = source.as_ref().and_then(|source| self.fields(source)) else {
            if source.is_some_and(|source| source.is_any()) {
                return self.any();
            }
            return self.map(self.basic().string.clone(), self.subst(val, map));
        };
        let value = |name: Key| {
            let mut inner = map.clone();
            inner.insert(key.clone(), self.literal(name.clone()));
            (name, Field::new(self.subst(val, &inner), false))
        };
        self.new_shape(fields.into_keys().map(value).collect(), Vec::new())
    }
}

/// Members
impl Checker {
    /// What the type parameters of a class stand for in `t`.
    pub(super) fn class_map(&self, t: &Type) -> Subst {
        let Kind::Class(decl, args) = &t.kind else { return Subst::new() };
        let mut map = Subst::from([(self.basic().this.clone(), t.clone())]);
        for (i, param) in decl.params.iter().enumerate() {
            let given = if param.is_variadic() {
                match args.get(i..).unwrap_or_default() {
                    [only] if matches!(only.kind, Kind::Pack(_)) => only.clone(),
                    [only] if only.is_never() => self.pack(Pack::default()),
                    rest => self.pack(Pack::of(rest.to_vec())),
                }
            } else {
                args.get(i).cloned().unwrap_or_else(|| self.any())
            };
            map.insert(param.clone(), given);
        }
        map
    }

    /// The parents of a class, with the arguments it gives them.
    pub(super) fn parents(&self, t: &Type) -> Vec<Type> {
        let Some(decl) = t.class() else { return Vec::new() };
        let map = self.class_map(t);
        self.class_parents(decl).iter().map(|parent| self.force(&self.subst(parent, &map))).collect()
    }

    /// Every field that a class or a shape declares by name, or None for a type that is
    /// neither.
    pub(super) fn fields(&self, t: &Type) -> Option<Fields> {
        let mut out = Fields::new();
        self.add_fields_of(t, &mut out).then_some(out)
    }

    fn add_fields_of(&self, t: &Type, out: &mut Fields) -> bool {
        let t = self.force(t);
        if let Some(writable) = &t.writable {
            let Some(fields) = self.fields(writable) else { return false };
            for (name, field) in fields {
                out.entry(name).or_insert_with(|| Field { ty: self.readonly(&field.ty), stated: false, ..field });
            }
            return true;
        }
        match &t.kind {
            Kind::Shape(shape) => {
                for (name, field) in shape.fields.borrow().iter() {
                    out.entry(name.clone()).or_insert_with(|| field.clone());
                }
            }
            Kind::Intersection(members) => members.iter().for_each(|member| {
                self.add_fields_of(member, out);
            }),
            Kind::Tuple(pack) => {
                for (i, item) in pack.items.iter().enumerate() {
                    out.entry(Key::Number(i as f64 + 1.0)).or_insert_with(|| Field::new(item.clone(), false));
                }
            }
            Kind::Namespace(path) => {
                for (name, ty) in self.namespace_fields(path) {
                    out.entry(name).or_insert_with(|| Field::new(ty, false));
                }
            }
            Kind::Class(decl, _) => {
                let map = self.class_map(&t);
                let names: Vec<Key> = decl.declared.borrow().keys().cloned().collect();
                for name in names.into_iter().filter(|name| !out.contains_key(name)).collect::<Vec<_>>() {
                    let field = self.class_field(decl, &name).expect("a declared field has a type");
                    out.insert(name, Field::new(self.subst(&field.ty, &map), field.optional));
                }
                for parent in self.parents(&t) {
                    self.add_fields_of(&parent, out);
                }
            }
            _ => return false,
        }
        true
    }

    fn entry_for(&self, entries: &[Entry], key: &Type) -> Option<Found> {
        let fits = |entry: &&Entry| key.is_any() || key.is_unknown() || self.is_sub(key, &entry.key);
        let found: Vec<&Entry> = entries.iter().filter(fits).collect();
        if found.is_empty() {
            return None;
        }
        let vals = found.iter().map(|entry| entry.val.clone()).collect();
        Some((self.union(vals), found.iter().any(|entry| entry.optional)))
    }

    /// The `[K]: V` entries that a class or a shape itself declares.
    pub(super) fn index_of(&self, t: &Type) -> Vec<Entry> {
        let mut entries = match &t.kind {
            Kind::Shape(shape) => {
                let mut entries = shape.index.borrow().clone();
                // An `__index` that is a function gives what it returns for each key.
                if let Some(meta) = shape.meta.borrow().as_ref().filter(|meta| meta.is_fn()) {
                    let val = self.non_nil(&self.at(&self.returns(meta), 0));
                    entries.push(Entry { key: self.any(), val, optional: false });
                }
                entries
            }
            Kind::Class(decl, _) => self.class_index(decl),
            _ => Vec::new(),
        };
        if t.writable.is_some() {
            entries.iter_mut().for_each(|entry| entry.val = self.readonly(&entry.val));
        }
        entries
    }

    /// A new table with what `t` holds. The tables inside are the same ones, so they stay
    /// read-only.
    pub(super) fn shallow_copy(&self, t: &Type) -> Type {
        self.filter_map(t, |member| {
            if member.writable.is_none() {
                return Some(member.clone());
            }
            Some(match &member.kind {
                Kind::Array(item) => self.array(item.clone()),
                Kind::Map(key, val) => self.map(key.clone(), val.clone()),
                Kind::Tuple(pack) => self.tuple(pack.clone()),
                _ => match self.fields(member) {
                    Some(fields) => self.new_shape(fields, self.index_of(member)),
                    None => member.clone(),
                },
            })
        })
    }

    pub(super) fn member_type(&self, t: &Type, key: &Lookup) -> Option<Type> {
        self.member(t, key).map(|(found, _)| found)
    }

    pub(super) fn item_type(&self, t: &Type) -> Option<Type> {
        self.member_type(t, &Lookup::Type(self.integer()))
    }

    /// What each alternative gives, as one type, or None when none of them has the key.
    fn member_of_any<'a>(&self, reads: impl Iterator<Item = Option<Found>> + 'a) -> Option<Found> {
        let (mut out, mut is_indexed, mut is_found) = (Vec::new(), false, false);
        for read in reads {
            is_found |= read.is_some();
            let (got, maybe) = read.unwrap_or_else(|| (self.nil(), false));
            is_indexed |= maybe;
            out.push(got);
        }
        is_found.then(|| (self.union(out), is_indexed))
    }

    /// The type that reading `t[key]` gives, or None when `t` has no such key.
    pub(super) fn member(&self, t: &Type, key: &Lookup) -> Option<Found> {
        if let Lookup::Type(only) = key
            && let Some(name) = only.literal()
        {
            return self.member(t, &Lookup::Name(name.clone()));
        }
        let t = self.force(t);
        if let Some(writable) = &t.writable
            && !matches!(t.kind, Kind::Array(_) | Kind::Map(..) | Kind::Tuple(_))
        {
            let (got, is_indexed) = self.member(writable, key)?;
            return Some((self.readonly(&got), is_indexed));
        }
        if let Lookup::Type(key) = key
            && let Kind::Union(parts) = &key.kind
            && matches!(t.kind, Kind::Shape(_) | Kind::Class(..))
        {
            return self.member_of_any(parts.iter().map(|part| self.member(&t, &part.clone().into())));
        }
        let key_type = || match key {
            Lookup::Name(name) => self.literal(name.clone()),
            Lookup::Type(key) => key.clone(),
        };
        let is_computed = matches!(key, Lookup::Type(_));
        let number = &self.basic().number;
        match &t.kind {
            Kind::Any | Kind::Table | Kind::Userdata => Some((self.any(), false)),
            // Lua raises an error for these alternatives, and the reader is told so elsewhere.
            Kind::Union(_) => {
                let members = self.members(&t);
                let indexed = members.iter().filter(|member| !member.rejects_index());
                self.member_of_any(indexed.map(|member| self.member(member, key)))
            }
            Kind::Intersection(members) => members.iter().find_map(|member| self.member(member, key)),
            Kind::String | Kind::Literal(Key::String(_)) => self.member(&self.namespace("string"), key),
            Kind::Namespace(path) => {
                let found = self.namespace_member(path, key);
                if is_computed { found.or_else(|| Some((self.any(), false))) } else { found }
            }
            Kind::Array(item) => {
                let key = key_type();
                (key.is_any() || self.is_sub(&key, number)).then(|| (item.clone(), true))
            }
            Kind::Map(keys, val) => self.map_member(keys, val, &key_type()),
            Kind::Tuple(pack) => {
                if let Lookup::Name(Key::Number(i)) = key {
                    let item = (*i >= 1.0 && i.fract() == 0.0).then(|| pack.items.get(*i as usize - 1)).flatten();
                    let rest = || pack.rest.clone().map(|rest| (rest, true));
                    return item.map(|item| (item.clone(), false)).or_else(rest);
                }
                if !is_computed || !self.is_sub(&key_type(), number) {
                    return None;
                }
                let all: Vec<Type> = pack.rest.iter().chain(&pack.items).cloned().collect();
                (!all.is_empty()).then(|| (self.union(all), true))
            }
            Kind::Shape(_) => self.shape_member(&t, key),
            Kind::Class(decl, _) => self.class_member_read(&t, decl, key),
            Kind::Var { .. } => {
                // `T` has every key of the type `K: keyof T`.
                if let Lookup::Type(key) = key
                    && key.is_var()
                    && key.bound().is_some_and(|bound| matches!(&bound.kind, Kind::Keyof(of) if *of == t))
                {
                    return Some((self.access(t.clone(), key.clone()), false));
                }
                self.member(&t.bound()?, key)
            }
            _ => None,
        }
    }

    fn map_member(&self, keys: &Type, val: &Type, key: &Type) -> Option<Found> {
        (key.is_any() || self.is_sub(key, keys) || self.overlap(key, keys)).then(|| (val.clone(), true))
    }

    fn shape_member(&self, t: &Type, key: &Lookup) -> Option<Found> {
        let shape = t.shape()?;
        let index = shape.index.borrow().clone();
        match key {
            Lookup::Name(name) => {
                if let Some(field) = shape.fields.borrow().get(name) {
                    return Some((self.optional_if(field.ty.clone(), field.optional), false));
                }
                if shape.open
                    && let Some(added) = self.added_field(t, name)
                {
                    return Some((added, false));
                }
                if let Some((found, _)) = self.entry_for(&index, &self.literal(name.clone())) {
                    return Some((found, true));
                }
                let meta = shape.meta.borrow().clone()?;
                if meta.is_fn() { Some((self.at(&self.returns(&meta), 0), false)) } else { self.member(&meta, key) }
            }
            Lookup::Type(key) => {
                let fields = shape.fields.borrow().clone();
                let fits = |name: &Key| key.is_any() || self.is_sub(&self.literal(name.clone()), key);
                let mut all: Vec<Type> =
                    fields.iter().filter(|(name, _)| fits(name)).map(|(_, field)| field.ty.clone()).collect();
                all.extend(self.entry_for(&index, key).map(|(found, _)| found));
                if !all.is_empty() {
                    return Some((self.union(all), true));
                }
                shape.open.then(|| (self.any(), false))
            }
        }
    }

    fn class_member_read(&self, t: &Type, decl: &Rc<ClassDecl>, key: &Lookup) -> Option<Found> {
        let map = self.class_map(t);
        if let Lookup::Name(name) = key
            && let Some(field) = self.class_field(decl, name)
        {
            return Some((self.optional_if(self.subst(&field.ty, &map), field.optional), false));
        }
        let entries: Vec<Entry> = self.class_index(decl).iter().map(|entry| self.subst_entry(entry, &map)).collect();
        let parents = self.parents(t);
        let inherited = |wants_indexed: bool| {
            let reads = parents.iter().filter_map(|parent| self.member(parent, key));
            reads.into_iter().find(|(_, is_indexed)| wants_indexed || !is_indexed)
        };
        let key_type = match key {
            Lookup::Name(name) => self.literal(name.clone()),
            Lookup::Type(key) => key.clone(),
        };
        let names_it = |parent: &Type| match key {
            Lookup::Name(name) => self.fields(parent).is_some_and(|fields| fields.contains_key(name)),
            Lookup::Type(_) => false,
        };
        // `@field [string] T` promises a value for each key, as a metatable can.
        // `@field [string]? T` does not. The index of a class comes before that of its parent,
        // but after a field that the parent names.
        let own = self.entry_for(&entries, &key_type);
        if own.is_some() && !parents.iter().any(names_it) {
            return own;
        }
        if let Some(found) = inherited(false) {
            return Some(found);
        }
        if matches!(key, Lookup::Type(_)) && self.is_sub(&key_type, &self.basic().number) {
            let names: Vec<Key> =
                decl.declared.borrow().keys().filter(|name| matches!(name, Key::Number(_))).cloned().collect();
            let items: Vec<Type> = names
                .iter()
                .filter_map(|name| self.class_field(decl, name))
                .map(|field| self.subst(&field.ty, &map))
                .collect();
            if !items.is_empty() {
                return Some((self.union(items), true));
            }
        }
        if key_type.is_any() {
            return Some((self.any(), false));
        }
        inherited(true)
    }
}

/// Assignability
impl Checker {
    /// Drops the answers of `is_sub`, which hold until a source changes.
    pub(super) fn forget_relations(&self) {
        self.subs.borrow_mut().clear();
        self.with_vars.borrow_mut().clear();
    }

    /// Whether every one of `items` fits. To learn, it goes on after one that does not.
    fn every<T>(&self, learns: bool, items: impl IntoIterator<Item = T>, fits: impl Fn(T) -> bool) -> bool {
        let mut all = true;
        for item in items {
            all &= fits(item);
            if !all && !learns {
                return false;
            }
        }
        all
    }

    /// Whether one of `items` fits. One that does not teaches nothing.
    fn some<T>(&self, items: impl IntoIterator<Item = T>, fits: impl Fn(T) -> bool) -> bool {
        items.into_iter().any(|item| {
            let start = self.learned.borrow().len();
            let does_fit = fits(item);
            if !does_fit {
                self.unlearn(start);
            }
            does_fit
        })
    }

    /// Whether an object of a generic class has a function that takes values of the type
    /// parameter `var`, so that a wider argument gives it values that it does not take. A method
    /// may take less.
    fn is_taken(&self, class: &ClassDecl, var: &Type) -> bool {
        let names: Vec<Key> = class.declared.borrow().keys().cloned().collect();
        names.iter().filter_map(|name| self.class_field(class, name)).any(|field| {
            field.ty.function().is_some_and(|function| {
                let takes = |param: &Param| param.ty.as_ref().is_some_and(|t| self.mentions(t, var));
                !function.has_self() && function.params.iter().any(takes)
            })
        })
    }

    /// Whether a table without the class `b` as its metatable has the methods of its objects.
    fn has_methods(&self, a: &Type, b: &Type) -> bool {
        self.methods(b).keys().all(|name| self.member_type(a, &Lookup::Name(name.clone())).is_some())
    }

    fn fields_fit(&self, a: &Type, b: &Type, learns: bool) -> bool {
        self.every(learns, self.fields(b).unwrap_or_default(), |(name, want)| {
            match self.member_type(a, &Lookup::Name(name)) {
                None => want.optional || want.ty.is_any() || self.has_nil(&want.ty),
                Some(got) => self.relate(&got, &self.optional_if(want.ty, want.optional), learns),
            }
        })
    }

    fn entries_fit(&self, a: &Type, key: &Type, val: &Type, learns: bool) -> bool {
        let integer = &self.basic().integer;
        let fits = |given_key: &Type, given: &Type| {
            self.relate(given_key, key, learns) && self.relate(given, val, learns)
        };
        match &a.kind {
            Kind::Array(item) => fits(integer, item),
            Kind::Map(keys, vals) => fits(keys, vals),
            Kind::Tuple(pack) => self.every(learns, pack.items.iter().chain(&pack.rest), |item| fits(integer, item)),
            Kind::Shape(_) | Kind::Class(..) => {
                let name_of = |name: Key| {
                    let name = self.literal(name);
                    if key.is_unsolved() { self.widen(&name) } else { name }
                };
                let fields = self.fields(a).unwrap_or_default();
                let named = self.every(learns, fields, |(name, field)| fits(&name_of(name), &self.non_nil(&field.ty)));
                self.every(learns, self.index_of(a), |entry| fits(&entry.key, &entry.val)) && named
            }
            _ => false,
        }
    }

    fn functions_fit(&self, a: &Type, b: &Type, learns: bool) -> bool {
        let (Some(from), Some(to)) = (a.function().map(|f| f.clone()), b.function().map(|f| f.clone())) else {
            return false;
        };
        let takes = self.params_fit(a, &to, 0, from.is_method || to.is_method, learns);
        (takes || learns) && self.returns_fit(a, &to, learns) && takes
    }

    pub(super) fn param_type(&self, param: &Param) -> Type {
        self.optional_if(param.ty.clone().unwrap_or_else(|| self.any()), param.optional)
    }

    /// What a function takes as argument `i`. A library function only reads its tables, except
    /// those that `@writes` names.
    pub(super) fn taken_type(&self, function: &Function, i: usize) -> Type {
        let t = self.param_type(&function.params[i]);
        let writes = function.facts.as_ref().is_some_and(|facts| facts.writes.contains(&i));
        if function.is_library && !writes { self.readonly_with_vars(&t) } else { t }
    }

    /// Whether `callee` takes each argument that `to` takes, after the first `skipped` ones. Other
    /// languages let a method take less, which `is_lenient` allows.
    fn params_fit(&self, callee: &Type, to: &Function, skipped: usize, is_lenient: bool, learns: bool) -> bool {
        let from = callee.function().expect("only a function takes arguments").clone();
        let count = from.params.len();
        let given = |i: usize| param_at(to, count, i).filter(|at| *at < to.params.len());
        // What a parameter such as `...: R...` stands for on one side is several parameters on
        // the other.
        let is_several = |vararg: &&Type| learns && vararg.is_variadic() && vararg.is_unsolved();
        let several = to.vararg.as_ref().filter(is_several);
        let fits = |i: usize| {
            let got = match (given(i), &to.vararg) {
                (Some(given), _) => self.param_type(&to.params[given]),
                (None, Some(_)) if several.is_some() => return true,
                (None, Some(vararg)) if vararg.is_unknown() || vararg.is_any() => self.any(),
                (None, Some(vararg)) => self.optional(vararg),
                (None, None) => self.nil(),
            };
            let want = self.taken_type(&from, i);
            // What the call says later about a type parameter in `got` has to fit too.
            let read = self.readonly(&want);
            if self.is_open(&got) && !self.has_vars(&want) && want != read && self.takes_table(callee, i, &read) {
                return self.relate(&got, &read, learns);
            }
            self.relate(&got, &want, learns)
                || is_lenient && self.is_sub(&want, &got)
                || self.reads_fit(&got, &want) && self.takes_table(callee, i, &got)
        };
        let mut all = self.every(learns, skipped..count, fits);
        if let Some(several) = several {
            let others = (0..count).filter(|i| given(*i).is_none()).map(|i| self.taken_type(&from, i)).collect();
            let others = Pack { items: others, rest: from.vararg.clone() };
            all &= self.relate(several, &pack_from(self, &others, 0), learns);
        } else if let Some(taken) = from.vararg.as_ref().filter(is_several) {
            let items = to.params.iter().skip(count).map(|param| self.param_type(param)).collect();
            all &= self.relate(&pack_from(self, &Pack { items, rest: to.vararg.clone() }, 0), taken, learns);
        }
        all
    }

    fn returns_fit(&self, a: &Type, to: &Function, learns: bool) -> bool {
        let Some(wants) = to.rets.as_ref().filter(|rets| !rets.is_empty()) else { return true };
        self.every(learns, self.returns(a).iter(), |pack| match &wants[..] {
            [only] => self.packs_fit(pack, only, learns),
            wants => self.some(wants, |wanted| self.packs_fit(pack, wanted, learns)),
        })
    }

    fn packs_fit(&self, got: &Pack, want: &Pack, learns: bool) -> bool {
        let is_several = |t: &Type| learns && t.is_variadic() && t.is_unsolved();
        if let [only] = &got.items[..]
            && is_several(only)
        {
            return self.relate(only, &pack_from(self, want, 0), learns);
        }
        let every = self.every(learns, want.items.iter().enumerate(), |(i, wanted)| {
            if is_several(wanted) {
                return self.relate(&pack_from(self, got, i), wanted, learns);
            }
            let given = match (got.items.get(i), &got.rest) {
                (Some(given), _) => given.clone(),
                (None, Some(rest)) if rest.is_any() => self.any(),
                (None, Some(rest)) => self.optional(rest),
                (None, None) => self.nil(),
            };
            self.relate(&given, wanted, learns)
        });
        let Some(others) = want.rest.as_ref().filter(|_| learns) else { return every };
        let start = want.items.len();
        if is_several(others) {
            return self.relate(&pack_from(self, got, start), others, learns) && every;
        }
        self.every(learns, got.items.iter().skip(start).chain(&got.rest), |given| self.relate(given, others, learns))
            && every
    }

    /// Whether a field of a child class can stand in the place of the one of its parent. Code
    /// that has the parent can call each method with all that the parent allows.
    pub(super) fn overrides(&self, child: &Type, parent: &Type) -> bool {
        let (method, replaced) = (self.non_nil(child), self.non_nil(parent));
        let both = method.function().map(|f| f.clone()).zip(replaced.function().map(|f| f.clone()));
        let Some((from, to)) = both.filter(|(from, to)| from.has_self() && to.has_self()) else {
            return self.is_sub(child, parent);
        };
        if !from.tparams.is_empty() || !to.tparams.is_empty() {
            return true;
        }
        let fits = |call: &Type, want: &Type| {
            let Some(to) = want.function().map(|f| f.clone()) else { return false };
            self.params_fit(call, &to, 1, false, false) && self.returns_fit(call, &to, false)
        };
        let calls = self.calls(&method);
        (self.has_nil(parent) || !self.has_nil(child))
            && self.required_calls(&replaced).iter().all(|want| calls.iter().any(|call| fits(call, want)))
    }

    /// What a parent of `class` gives the field `name`.
    pub(super) fn inherited(&self, class: &ClassDecl, name: &Key) -> Option<(Type, Type)> {
        let name = Lookup::Name(name.clone());
        self.class_parents(class).into_iter().find_map(|parent| {
            let found = self.member_type(&parent, &name)?;
            Some((parent, found))
        })
    }

    /// What is wrong with a field that a child class gives the type `t`, or None when it fits.
    pub(super) fn override_mismatch(&self, class: &Rc<ClassDecl>, name: &Key, t: &Type) -> Option<String> {
        let (parent, wanted) = self.inherited(class, name)?;
        // The parent has the type parameters of the class as arguments, so its own fields need them too.
        let t = &self.subst(t, &self.class_map(&self.class(class, class.params.clone())));
        (!self.overrides(t, &wanted)).then(|| {
            let (parent, name) = (self.show(&parent), super::types::key_text(name));
            let (wanted, t) = (self.show(&wanted), self.show(t));
            format!("`{name}` of the parent `{parent}` is `{wanted}`, which `{t}` does not fit")
        })
    }

    /// Each way to call `function`: its own signature, then its overloads.
    pub(super) fn calls(&self, function: &Type) -> Vec<Type> {
        let mut out = vec![function.clone()];
        out.extend(function.function().map(|f| f.overloads.clone()).unwrap_or_default());
        out
    }

    /// The calls that a function has to take to stand in the place of `function`. The
    /// overloads of a definition only say more about its own signature.
    pub(super) fn required_calls(&self, function: &Type) -> Vec<Type> {
        if function.body().is_some() { vec![function.clone()] } else { self.calls(function) }
    }

    /// Whether the fields that a table has and `chosen` does not name are what the other
    /// alternatives say. Code that finds such a field takes the table for one of those.
    fn agrees(&self, a: &Type, chosen: &Type, alternatives: &[Type]) -> bool {
        let has_names = |t: &Type| t.shape().is_some() || t.class().is_some();
        if a.shape().is_none() || !has_names(chosen) {
            return true;
        }
        let known = self.fields(chosen).unwrap_or_default();
        let others: Vec<Fields> = alternatives.iter().filter(|t| has_names(t)).filter_map(|t| self.fields(t)).collect();
        self.fields(a).unwrap_or_default().iter().filter(|(name, _)| !known.contains_key(name)).all(|(name, field)| {
            let mut named = others.iter().filter_map(|fields| fields.get(name)).peekable();
            let fits = |other: &Field| self.is_sub(&field.ty, &self.optional_if(other.ty.clone(), other.optional));
            named.peek().is_none() || named.any(fits)
        })
    }

    fn compute_relate(&self, a: &Type, b: &Type, learns: bool) -> bool {
        let basic = self.basic();
        if a.is_unsolved() || b.is_unsolved() {
            // This answer holds only until the call solves the type parameter.
            self.opened.set(self.opened.get() + 1);
            if learns {
                return self.learn_about(a, b);
            }
        }
        if learns && a.is_any() {
            self.learn_any(b);
        }
        if learns && b.is_any() {
            self.learn_any(a);
        }
        if b.is_any() || b.is_unknown() || a.is_any() || a.is_never() {
            return true;
        }
        if *b == self.optional(&basic.any) {
            return true;
        }
        if a.is_unknown() || b.is_never() {
            return false;
        }
        if let Kind::Union(members) = &a.kind {
            return self.every(learns, members, |member| self.relate(member, b, learns));
        }
        if let Kind::Union(members) = &b.kind {
            // A type parameter gets only what no other alternative takes, but a function says
            // something about each function that it can stand for.
            let (vars, others): (Vec<&Type>, Vec<&Type>) = members.iter().partition(|member| member.is_unsolved());
            let fits = |member: &Type| self.relate(a, member, learns) && self.agrees(a, member, members);
            let does_fit = if learns && a.is_fn() {
                others.into_iter().filter(|member| fits(member)).count() > 0
            } else {
                self.some(others, fits)
            };
            return does_fit
                || self.some(vars, fits)
                || a.is_var() && a.bound().is_some_and(|bound| self.relate(&bound, b, learns))
                || matches!(a.kind, Kind::Boolean) && self.is_sub(&basic.yes, b) && self.is_sub(&basic.no, b);
        }
        if let Kind::Intersection(members) = &b.kind {
            return self.every(learns, members, |member| self.relate(a, member, learns));
        }
        if let Kind::Intersection(members) = &a.kind {
            return self.some(members, |member| self.relate(member, b, learns))
                || b.shape().is_some() && self.fields_fit(a, b, learns);
        }
        if a.is_readonly_mark() {
            let bound = a.writable.as_ref().and_then(|inner| inner.bound());
            return bound.is_some_and(|bound| self.relate(&self.readonly(&bound), b, learns));
        }
        if let (Kind::Readonly, Some(writable)) = (&b.kind, &b.writable) {
            return self.relate(a, writable, learns);
        }
        if a.is_var() {
            return a.bound().is_some_and(|bound| self.relate(&bound, b, learns));
        }
        if b.is_var() {
            return false;
        }
        if let (Kind::Pack(got), Kind::Pack(want)) = (&a.kind, &b.kind) {
            return self.packs_fit(got, want, learns);
        }
        if learns && b.waits_for_solution() {
            self.learn_mapped(a, b);
            return true;
        }
        match (&a.kind, &b.kind) {
            (Kind::Literal(_), Kind::Literal(_)) => return false,
            (Kind::Literal(Key::Number(value)), kind) => {
                return matches!(kind, Kind::Number) || matches!(kind, Kind::Integer) && value % 1.0 == 0.0;
            }
            (Kind::Literal(Key::String(_)), kind) => return matches!(kind, Kind::String),
            (Kind::Literal(Key::Boolean(_)), kind) => return matches!(kind, Kind::Boolean),
            (Kind::Integer, kind) => return matches!(kind, Kind::Number),
            (Kind::Lightuserdata, kind) => return matches!(kind, Kind::Userdata),
            (Kind::Thread, _) => return *b == basic.thread,
            (Kind::Fn(_), Kind::Function) => return true,
            (_, Kind::Function) => return self.call_of(a).is_some(),
            (Kind::Function, kind) => return matches!(kind, Kind::Fn(_)),
            (_, Kind::Fn(_)) => return self.is_callable_as(a, b, learns),
            (Kind::Fn(_), Kind::Class(..)) => {
                // A class that lists only calls describes a function. One with fields is a
                // table.
                let has_fields = self.fields(b).is_some_and(|fields| !fields.is_empty());
                return !has_fields && self.call_of(b).is_some_and(|call| self.relate(a, &call, learns));
            }
            (Kind::Fn(_), _) => return false,
            _ => {}
        }
        if a.writable.is_some() && b.writable.is_none() && !learns {
            return false;
        }
        if b.is_plain_table() {
            return holds_tables(a);
        }
        if a.is_plain_table() {
            if learns {
                self.learn_any(b);
            }
            return holds_tables(b);
        }
        // A table without a declared type becomes wider, with all that it holds. That of a type
        // parameter is not known yet.
        let becomes_wider = self.is_widening.get() || a.open_shape().is_some();
        let is_settled = !learns && !becomes_wider && !self.has_vars(a) && !self.has_vars(b);
        holds_tables(a)
            && holds_tables(b)
            && self.widening(becomes_wider, || self.tables_fit(a, b, learns))
            && (!is_settled || a.writable.is_some() || self.holds_writes(a, b))
    }

    /// Compares what two tables hold. In a table without a declared type, nothing has to take
    /// what the other place writes.
    fn widening(&self, is_widening: bool, compare: impl FnOnce() -> bool) -> bool {
        let outer = self.is_widening.replace(is_widening);
        let result = compare();
        self.is_widening.set(outer);
        result
    }

    /// Whether a table of the type `a` can hold all that code may write to one of the type `b`.
    pub(super) fn holds_writes(&self, a: &Type, b: &Type) -> bool {
        self.writes_of(b).iter().all(|(step, given)| self.may_hold(a, step, &given.key, &given.val))
    }

    /// Whether what code reads from `a` is what it reads from `b`.
    pub(super) fn reads_fit(&self, a: &Type, b: &Type) -> bool {
        self.is_sub(&self.readonly(a), &self.readonly(b))
    }

    fn is_callable_as(&self, a: &Type, b: &Type, learns: bool) -> bool {
        let Some(mut callee) = self.call_of(a) else { return false };
        let tparams = callee.function().map(|f| f.tparams.clone()).unwrap_or_default();
        if !tparams.is_empty() {
            if !learns {
                return true;
            }
            // The copy has to get what the body returns, because it cannot run the body itself.
            self.returns(&callee);
            callee = self.subst(&callee, &self.unsolved_copies(&tparams));
        }
        let calls = self.calls(&callee);
        self.every(learns, self.required_calls(b), |want| {
            self.some(&calls, |call| self.functions_fit(call, &want, learns))
                || learns && self.functions_fit(&callee, &want, learns)
        })
    }

    /// The arguments of a class, which are read-only when the class is.
    fn arguments_of(&self, class: &Type, args: &[Type]) -> Vec<Type> {
        let mark = |arg: &Type| if class.writable.is_some() { self.readonly(arg) } else { arg.clone() };
        args.iter().map(mark).collect()
    }

    fn tables_fit(&self, a: &Type, b: &Type, learns: bool) -> bool {
        match &b.kind {
            Kind::Class(decl, args) => match &a.kind {
                Kind::Class(from, given) if from.id == decl.id => {
                    let wanted = self.arguments_of(b, args);
                    if wanted.last().is_some_and(Type::is_variadic) {
                        return self.packs_fit(&Pack::of(given.clone()), &Pack::of(wanted), learns);
                    }
                    self.every(learns, decl.params.iter().zip(given.iter().zip(&wanted)), |(var, (given, wanted))| {
                        self.relate(given, wanted, learns)
                            && (!self.is_taken(decl, var) || self.relate(wanted, given, learns))
                    })
                }
                Kind::Class(..) => self.some(self.parents(a), |parent| self.relate(&parent, b, learns)),
                Kind::Shape(_) => {
                    self.learn_entries(a, b, learns);
                    self.fields_fit(a, b, learns) && self.others_fit(a, b) && self.has_methods(a, b)
                }
                Kind::Tuple(_) | Kind::Map(..) | Kind::Array(_) => {
                    let map = self.class_map(b);
                    let fits = |entry: Entry| {
                        self.entries_fit(a, &self.subst(&entry.key, &map), &self.subst(&entry.val, &map), learns)
                    };
                    self.every(learns, self.index_of(b), fits) && self.fields_fit(a, b, learns)
                }
                _ => false,
            },
            Kind::Array(item) => match a.kind {
                Kind::Class(..) => self.item_type(a).is_some_and(|got| self.relate(&got, item, learns)),
                _ => self.entries_fit(a, &self.basic().number, item, learns),
            },
            Kind::Map(key, val) => self.entries_fit(a, key, val, learns),
            Kind::Tuple(pack) => self.every(learns, pack.items.iter().enumerate(), |(i, want)| {
                match self.member(a, &Lookup::Name(Key::Number(i as f64 + 1.0))) {
                    None => self.has_nil(want),
                    Some((got, is_indexed)) => self.relate(&self.optional_if(got, is_indexed), want, learns),
                }
            }),
            Kind::Shape(_) => {
                let is_plain = matches!(a.kind, Kind::Array(_) | Kind::Map(..));
                let fits = |entry: Entry| self.entries_fit(a, &entry.key, &entry.val, learns);
                if !is_plain {
                    self.learn_entries(a, b, learns);
                }
                self.fields_fit(a, b, learns)
                    && if is_plain { self.every(learns, self.index_of(b), fits) } else { self.others_fit(a, b) }
            }
            _ => false,
        }
    }

    /// Whether every value of `a` is a value of `b`.
    pub(super) fn is_sub(&self, a: &Type, b: &Type) -> bool {
        self.relate(a, b, false)
    }

    /// The same, and records what the answer says about the type parameters that a call has
    /// still to solve.
    pub(super) fn constrain(&self, a: &Type, b: &Type) -> bool {
        self.relate(a, b, self.is_open(a) || self.is_open(b))
    }

    /// A pair being compared counts as fitting, so types that name themselves come to an end.
    fn relate(&self, a: &Type, b: &Type, learns: bool) -> bool {
        /// How many pairs deep a comparison goes. The arguments of a generic type that names
        /// itself can grow at each step, so its pairs never repeat.
        const MOST_PAIRS: u32 = 60;
        if a == b {
            return true;
        }
        let (a, b) = (self.force(a), self.force(b));
        if a == b {
            return true;
        }
        let learns = learns && (self.has_vars(&a) || self.has_vars(&b));
        let pair = (a.id, b.id, self.is_widening.get());
        // Types that do not fit can still say something about a type parameter.
        if let Some(known) = self.subs.borrow().get(&pair).filter(|fits| **fits || !learns) {
            return *known;
        }
        if self.pairs_open.get() >= MOST_PAIRS {
            return true;
        }
        self.count_work();
        self.subs.borrow_mut().insert(pair, true);
        self.pairs_open.set(self.pairs_open.get() + 1);
        let opened = self.opened.get();
        let result = self.compute_relate(&a, &b, learns);
        self.pairs_open.set(self.pairs_open.get() - 1);
        // An open shape can still gain fields, so an answer about it may go stale. One that
        // teaches something has to do so each time.
        let may_change =
            learns || a.open_shape().is_some() || b.open_shape().is_some() || self.opened.get() != opened;
        if may_change {
            self.subs.borrow_mut().remove(&pair);
        } else {
            self.subs.borrow_mut().insert(pair, result);
        }
        result
    }

    /// Whether some value could be of both types.
    pub(super) fn overlap(&self, a: &Type, b: &Type) -> bool {
        let rights = self.members(b);
        let is_open = |t: &Type| matches!(t.kind, Kind::Unknown | Kind::Var { .. } | Kind::Readonly);
        self.members(a).iter().any(|left| {
            rights.iter().any(|right| {
                is_open(left)
                    || is_open(right)
                    || self.is_sub(left, right)
                    || self.is_sub(right, left)
                    || holds_tables(left)
                        && holds_tables(right)
                        && (left.class().is_none() || right.class().is_none())
            })
        })
    }

    /// What calling a value of `t` calls, or None when it cannot be called.
    pub(super) fn call_of(&self, t: &Type) -> Option<Type> {
        let t = self.force(t);
        match &t.kind {
            Kind::Fn(_) => Some(t.clone()),
            Kind::Shape(shape) => shape.call.borrow().clone(),
            Kind::Var { .. } => self.call_of(&t.bound()?),
            Kind::Intersection(members) => {
                let mut found: Vec<Type> = members.iter().filter_map(|member| self.call_of(member)).collect();
                if found.len() < 2 {
                    return found.pop();
                }
                let mut first = found.remove(0).function()?.clone();
                found.append(&mut first.overloads);
                first.overloads = found;
                Some(self.new_fn(first))
            }
            Kind::Class(decl, _) => {
                if let Some(call) = self.class_call(decl).or_else(|| self.class_called(decl)) {
                    return Some(self.subst(&call, &self.class_map(&t)));
                }
                self.parents(&t).iter().find_map(|parent| self.call_of(parent))
            }
            _ => None,
        }
    }
}

/// Type parameters that a call has still to solve
impl Checker {
    /// A new type parameter for each of `vars`, which the current call solves.
    pub(super) fn unsolved_copies(&self, vars: &[Type]) -> Subst {
        let copy = |var: &Type| {
            let Kind::Var { name, .. } = &var.kind else { unreachable!("a type parameter is a variable") };
            let copy = self.new_var(name, var.is_variadic());
            if let Kind::Var { limits, .. } = &copy.kind {
                *limits.borrow_mut() = Some(Limits::default());
            }
            (var.clone(), copy)
        };
        let copies: Subst = vars.iter().map(copy).collect();
        for (var, copy) in &copies {
            if let Kind::Var { bound, .. } = &copy.kind {
                *bound.borrow_mut() = var.bound().map(|bound| self.subst(&bound, &copies));
            }
        }
        self.unsolved.borrow_mut().extend(copies.values().cloned());
        copies
    }

    pub(super) fn unsolved_count(&self) -> usize {
        self.unsolved.borrow().len()
    }

    /// Gives what `run` answers, and forgets what it learned.
    pub(super) fn ask<T>(&self, run: impl FnOnce() -> T) -> T {
        let (unsolved, learned) = (self.unsolved_count(), self.learned.borrow().len());
        let answer = run();
        self.unlearn(learned);
        self.unsolved.borrow_mut().truncate(unsolved);
        answer
    }

    /// Whether `t` holds a type parameter that a call has still to solve.
    pub(super) fn is_open(&self, t: &Type) -> bool {
        let unsolved = self.unsolved.borrow().clone();
        self.has_vars(t) && unsolved.iter().any(|var| self.mentions(t, var))
    }

    /// Records that `a`, or a value of it, goes where `b` is. One of them is a type parameter.
    fn learn_about(&self, a: &Type, b: &Type) -> bool {
        let (var, other, is_lower) = if b.is_unsolved() { (b, a, true) } else { (a, b, false) };
        let Kind::Var { limits, .. } = &var.kind else { unreachable!("only a type parameter is unsolved") };
        if !is_lower && other.is_unknown() {
            return true;
        }
        let is_single = var.is_variadic() && !other.is_variadic() && !matches!(other.kind, Kind::Pack(_));
        let other = if is_single { self.pack(Pack::of(vec![other.clone()])) } else { other.clone() };
        let across = {
            let mut limits = limits.borrow_mut();
            let Limits { lower, upper } = limits.as_mut().expect("the type parameter is unsolved");
            let (own, across) = if is_lower { (lower, upper) } else { (upper, lower) };
            if !own.contains(&other) {
                own.push(other.clone());
                self.learned.borrow_mut().push(Learned { var: var.clone(), is_lower });
            }
            across.clone()
        };
        self.every(true, across, |across| {
            if is_lower { self.relate(&other, &across, true) } else { self.relate(&across, &other, true) }
        })
    }

    /// Forgets each fact after the first `start` ones.
    pub(super) fn unlearn(&self, start: usize) {
        for Learned { var, is_lower } in self.learned.borrow_mut().drain(start..).rev() {
            let Kind::Var { limits, .. } = &var.kind else { unreachable!("only a type parameter has facts") };
            if let Some(Limits { lower, upper }) = limits.borrow_mut().as_mut() {
                if is_lower { lower.pop() } else { upper.pop() };
            }
        }
    }

    /// `any` in the place of `t` says nothing about the type parameters in it, so they become
    /// `any` too, unless something else says more.
    fn learn_any(&self, t: &Type) {
        let unsolved = self.unsolved.borrow().clone();
        for var in unsolved.iter().filter(|var| self.fact_of(var).is_none() && self.mentions(t, var)) {
            self.learn_about(&self.any(), var);
        }
    }

    /// Records what the index of a table type says about the fields of `a`.
    /// Whether the fields of `a` that `b` does not name are what the `[K]: V` entries of `b` say.
    fn others_fit(&self, a: &Type, b: &Type) -> bool {
        let wanted = self.index_of(b);
        if wanted.is_empty() {
            return true;
        }
        let (map, named) = (self.class_map(b), self.fields(b).unwrap_or_default());
        let others = self.fields(a).unwrap_or_default().into_iter().filter(|(name, _)| !named.contains_key(name));
        let mut others: Vec<(Type, Type)> = others.map(|(name, field)| (self.literal(name), field.ty)).collect();
        others.extend(self.index_of(a).into_iter().map(|entry| (entry.key, entry.val)));
        wanted.iter().all(|entry| {
            let (key, val) = (self.subst(&entry.key, &map), self.optional(&self.subst(&entry.val, &map)));
            others.iter().all(|(name, given)| !self.overlap(name, &key) || self.is_sub(given, &val))
        })
    }

    fn learn_entries(&self, a: &Type, b: &Type, learns: bool) {
        for entry in self.index_of(b).iter().filter(|_| learns) {
            let map = self.class_map(b);
            self.entries_fit(a, &self.subst(&entry.key, &map), &self.subst(&entry.val, &map), learns);
        }
    }

    /// `{ [K in keyof S]: F<S[K]> }` is solved in reverse, one field at a time.
    fn learn_mapped(&self, got: &Type, want: &Type) {
        let Kind::Mapped { keys, val, .. } = &want.kind else { return };
        let (Kind::Keyof(source), Some(fields)) = (&keys.kind, self.fields(got)) else { return };
        if !source.is_unsolved() {
            return;
        }
        let mut solved = Fields::new();
        for (name, field) in fields {
            let start = self.unsolved.borrow().len();
            let part = self.unsolved_copies(std::slice::from_ref(source)).remove(source).expect("it was copied");
            self.relate(&field.ty, &self.replace_access(val, source, &part), true);
            let found = self.solve(start).remove(&part).unwrap_or_else(|| self.unknown());
            solved.insert(name, Field::new(self.non_nil(&found), self.has_nil(&found)));
        }
        self.learn_about(&self.new_shape(solved, Vec::new()), source);
    }

    /// The types of the values that `a` and `b` both take.
    fn meet(&self, a: &Type, b: &Type) -> Type {
        let both = self.either(&self.filter(a, |t| self.is_sub(t, b)), &self.filter(b, |t| self.is_sub(t, a)));
        if both.is_never() { a.clone() } else { both }
    }

    /// What the facts about one type parameter say that it is. The values that go into it say
    /// more than the types that take them, but the parameters of a function that a call gets
    /// say what its other arguments have to be.
    fn fact_of(&self, var: &Type) -> Option<Type> {
        let Kind::Var { limits, .. } = &var.kind else { return None };
        let limits = limits.borrow();
        let Limits { lower, upper } = limits.as_ref()?;
        if var.is_variadic() {
            let packs = if upper.is_empty() { lower } else { upper };
            let packs: Vec<Type> = packs.iter().filter(|pack| *pack != var).cloned().collect();
            return (!packs.is_empty()).then(|| self.joined(&packs));
        }
        let is_other = |t: &Type| self.members(t).iter().any(|part| part != var);
        let lower: Vec<Type> = lower.iter().filter(|t| t.is_never() || is_other(t)).cloned().collect();
        if !lower.is_empty() {
            return Some(self.filter(&self.union(lower), |part| part != var));
        }
        let mut upper = upper.iter().filter(|t| *t != var).cloned();
        let first = upper.next()?;
        Some(upper.fold(first, |a, b| if a.is_any() { b } else if b.is_any() { a } else { self.meet(&a, &b) }))
    }

    /// What the type parameters after the first `start` ones are, as far as anything says so.
    fn known(&self, start: usize) -> Subst {
        let unsolved = self.unsolved.borrow()[start..].to_vec();
        let facts: Subst = unsolved.into_iter().filter_map(|var| Some((var.clone(), self.fact_of(&var)?))).collect();
        facts.keys().map(|var| (var.clone(), self.known_type(var, &facts))).collect()
    }

    /// The type of `var`, with what `facts` says about the type parameters in it.
    fn known_type(&self, var: &Type, facts: &Subst) -> Type {
        let mut others = facts.clone();
        let t = others.remove(var).expect("something is known about it");
        if !self.has_vars(&t) {
            return t;
        }
        let inside: Vec<Type> = others.keys().filter(|other| self.mentions(&t, other)).cloned().collect();
        let map = inside.iter().map(|other| (other.clone(), self.known_type(other, &others))).collect();
        self.subst(&t, &map)
    }

    /// `t` as far as the calls around this point have solved it.
    pub(super) fn so_far(&self, t: &Type) -> Type {
        if self.unsolved.borrow().is_empty() || !self.has_vars(t) { t.clone() } else { self.subst(t, &self.known(0)) }
    }

    /// Ends the search for the type parameters after the first `start` ones, and gives what is
    /// known about them. What is not becomes the bound, or else `unknown`.
    pub(super) fn solve(&self, start: usize) -> Subst {
        let known = self.known(start);
        let vars = self.unsolved.borrow_mut().split_off(start);
        if start == 0 {
            self.learned.borrow_mut().clear();
        }
        let rest = |var: &Type| {
            let open = || if var.is_variadic() { self.pack(Pack::open(self.unknown())) } else { self.unknown() };
            var.bound().unwrap_or_else(open)
        };
        let missing: Subst =
            vars.iter().filter(|var| !known.contains_key(var)).map(|var| (var.clone(), rest(var))).collect();
        let mut solved: Subst = known.iter().map(|(var, t)| (var.clone(), self.subst(t, &missing))).collect();
        solved.extend(missing.iter().map(|(var, t)| (var.clone(), self.subst(t, &known))));
        for var in &vars {
            if let Kind::Var { bound, limits, .. } = &var.kind {
                *limits.borrow_mut() = None;
                *bound.borrow_mut() = Some(solved[var].clone());
            }
        }
        // The calls around this one may have learned something in terms of these.
        for var in self.unsolved.borrow().iter() {
            let Kind::Var { limits, .. } = &var.kind else { continue };
            if let Some(Limits { lower, upper }) = limits.borrow_mut().as_mut() {
                lower.iter_mut().chain(upper).for_each(|t| *t = self.subst(t, &solved));
            }
        }
        solved
    }

    pub(super) fn mentions(&self, t: &Type, var: &Type) -> bool {
        let marker = self.text_literal("nvelope: mentions");
        self.subst(t, &Subst::from([(var.clone(), marker)])) != *t
    }

    /// `t` with each `S[K]` replaced by `with`.
    fn replace_access(&self, t: &Type, object: &Type, with: &Type) -> Type {
        let each = |list: &[Type]| list.iter().map(|inner| self.replace_access(inner, object, with)).collect();
        if let Some(writable) = &t.writable {
            return self.readonly(&self.replace_access(writable, object, with));
        }
        match &t.kind {
            Kind::Access(inner, _) if inner == object => with.clone(),
            Kind::Class(decl, args) => self.class(decl, each(args)),
            Kind::Array(item) => self.array(self.replace_access(item, object, with)),
            Kind::Union(members) => self.union(each(members)),
            _ => t.clone(),
        }
    }

    /// One pack that holds the values of each of `packs`.
    fn joined(&self, packs: &[Type]) -> Type {
        if let [only] = packs {
            return only.clone();
        }
        let alternatives: Vec<Pack> = packs
            .iter()
            .map(|pack| match &pack.kind {
                Kind::Pack(items) => items.clone(),
                _ => Pack::of(vec![pack.clone()]),
            })
            .collect();
        let width = alternatives.iter().map(|pack| pack.items.len()).max().unwrap_or(0);
        let rests: Vec<Type> = alternatives.iter().filter_map(|pack| pack.rest.clone()).collect();
        let rest = (!rests.is_empty()).then(|| self.union(rests));
        self.pack(Pack { items: (0..width).map(|i| self.at(&alternatives, i)).collect(), rest })
    }
}
