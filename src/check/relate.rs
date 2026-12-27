//! How types relate: which values fit where, what a class holds, and what a call's arguments
//! say about its type parameters.
use super::Checker;
use super::types::{ClassDecl, Entry, Field, Fields, Function, Kind, Pack, Param, Type};
use crate::literal::Key;
use std::collections::{BTreeMap, BTreeSet};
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

/// What the arguments of a call say about its type parameters.
#[derive(Default)]
pub struct Solver {
    pub vars: BTreeSet<Type>,
    pub found: BTreeMap<Type, Vec<Type>>,
}

impl Solver {
    fn candidate(&mut self, var: &Type, t: Type) {
        self.found.entry(var.clone()).or_default().push(t);
    }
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
                Kind::Array(item) => self.has_vars(item),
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
            Kind::Map(key, val) => self.map(self.subst(key, map), self.subst(val, map)),
            Kind::Tuple(pack) => self.tuple(self.subst_pack(pack, map)),
            Kind::Pack(pack) => self.pack(self.subst_pack(pack, map)),
            Kind::Class(decl, args) => self.class(decl, each(args)),
            Kind::Ref(decl, args) => self.reference(decl, each(args)),
            Kind::Fn(function) => {
                let function = function.borrow().clone();
                self.subst_function(function, map)
            }
            Kind::Shape(shape) => {
                let mut fields = shape.fields.borrow().clone();
                for field in fields.values_mut() {
                    field.ty = self.subst(&field.ty, map);
                    field.stated = false;
                }
                let index = shape.index.borrow().clone();
                self.new_shape(fields, index.iter().map(|entry| self.subst_entry(entry, map)).collect())
            }
            Kind::Keyof(inner) => {
                let Some(fields) = self.fields(&self.subst(inner, map)) else {
                    return self.basic().string.clone();
                };
                self.union(fields.into_keys().map(|name| self.literal(name)).collect())
            }
            Kind::Access(object, key) => {
                let (object, key) = (self.subst(object, map), self.subst(key, map));
                self.member_type(&object, &key.into()).unwrap_or_else(|| self.any())
            }
            Kind::Mapped { key, keys, val } => self.subst_mapped(key, keys, val, map),
            _ => t.clone(),
        }
    }

    fn subst_entry(&self, entry: &Entry, map: &Subst) -> Entry {
        Entry { key: self.subst(&entry.key, map), val: self.subst(&entry.val, map), optional: entry.optional }
    }

    fn subst_function(&self, mut function: Function, map: &Subst) -> Type {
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
        self.new_fn(function)
    }

    pub(super) fn subst_mapped(&self, key: &Type, keys: &Type, val: &Type, map: &Subst) -> Type {
        let source = match &keys.kind {
            Kind::Keyof(inner) => Some(self.subst(inner, map)),
            _ => None,
        };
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
            Kind::Shape(shape) => shape.index.borrow().clone(),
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
            Kind::Var { .. } => self.member(&t.bound()?, key),
            _ => None,
        }
    }

    fn map_member(&self, keys: &Type, val: &Type, key: &Type) -> Option<Found> {
        if key.is_any() {
            return Some((val.clone(), true));
        }
        if self.is_sub(key, keys) {
            // A map from a fixed set of names, such as `table<'a'|'b', T>`, has them all.
            let is_fixed = matches!(key.kind, Kind::Literal(_) | Kind::Union(_))
                && self.members(keys).iter().all(|part| part.string_literal().is_some());
            return Some((val.clone(), !is_fixed));
        }
        self.overlap(key, keys).then(|| (val.clone(), true))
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
                let meta = shape.meta.borrow().clone();
                self.member(&meta?, key)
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

    fn fields_fit(&self, a: &Type, b: &Type) -> bool {
        self.fields(b).unwrap_or_default().into_iter().all(|(name, want)| {
            match self.member_type(a, &Lookup::Name(name)) {
                None => want.optional || want.ty.is_any() || self.has_nil(&want.ty),
                Some(got) => self.is_sub(&got, &self.optional_if(want.ty, want.optional)),
            }
        })
    }

    fn entries_fit(&self, a: &Type, key: &Type, val: &Type) -> bool {
        let integer = &self.basic().integer;
        match &a.kind {
            Kind::Array(item) => self.is_sub(integer, key) && self.is_sub(item, val),
            Kind::Map(keys, vals) => self.is_sub(keys, key) && self.is_sub(vals, val),
            Kind::Tuple(pack) => {
                (pack.items.is_empty() || self.is_sub(integer, key))
                    && pack.items.iter().chain(&pack.rest).all(|item| self.is_sub(item, val))
            }
            Kind::Shape(_) | Kind::Class(..) => {
                self.fields(a).unwrap_or_default().into_iter().all(|(name, field)| {
                    self.is_sub(&self.literal(name), key) && self.is_sub(&self.non_nil(&field.ty), val)
                }) && self.index_of(a).iter().all(|entry| self.is_sub(&entry.key, key) && self.is_sub(&entry.val, val))
            }
            _ => false,
        }
    }

    fn functions_fit(&self, a: &Type, b: &Type) -> bool {
        let (Some(from), Some(to)) = (a.function().map(|f| f.clone()), b.function().map(|f| f.clone())) else {
            return false;
        };
        self.params_fit(&from, &to, 0, from.is_method || to.is_method) && self.returns_fit(a, &to)
    }

    /// Whether `from` takes each argument that `to` takes, after the first `skipped` ones. Other
    /// languages let a method take less, which `is_lenient` allows.
    fn params_fit(&self, from: &Function, to: &Function, skipped: usize, is_lenient: bool) -> bool {
        from.params.iter().enumerate().skip(skipped).all(|(i, param)| {
            let given = param_at(to, from.params.len(), i).and_then(|at| to.params.get(at));
            let got = match (given, &to.vararg) {
                (Some(given), _) => {
                    self.optional_if(given.ty.clone().unwrap_or_else(|| self.any()), given.optional)
                }
                (None, Some(vararg)) if vararg.is_unknown() || vararg.is_any() => self.any(),
                (None, Some(vararg)) => self.optional(vararg),
                (None, None) => self.nil(),
            };
            let want = self.optional_if(param.ty.clone().unwrap_or_else(|| self.any()), param.optional);
            self.is_sub(&got, &want) || is_lenient && self.is_sub(&want, &got)
        })
    }

    fn returns_fit(&self, a: &Type, to: &Function) -> bool {
        let Some(wants) = to.rets.as_ref().filter(|rets| !rets.is_empty()) else { return true };
        let fits = |pack: &Pack, wanted: &Pack| {
            wanted.items.iter().enumerate().all(|(i, want)| {
                let got = match (pack.items.get(i), &pack.rest) {
                    (Some(got), _) => got.clone(),
                    (None, Some(rest)) => self.optional(rest),
                    (None, None) => self.nil(),
                };
                self.is_sub(&got, want)
            })
        };
        self.returns(a).iter().all(|pack| wants.iter().any(|wanted| fits(pack, wanted)))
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
            let (Some(from), Some(to)) = (call.function().map(|f| f.clone()), want.function().map(|f| f.clone())) else {
                return false;
            };
            self.params_fit(&from, &to, 1, false) && self.returns_fit(call, &to)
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

    fn compute_is_sub(&self, a: &Type, b: &Type) -> bool {
        let basic = self.basic();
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
            return members.iter().all(|member| self.is_sub(member, b));
        }
        if let Kind::Union(members) = &b.kind {
            return members.iter().any(|member| self.is_sub(a, member))
                || a.is_var() && a.bound().is_some_and(|bound| self.is_sub(&bound, b))
                || matches!(a.kind, Kind::Boolean) && self.is_sub(&basic.yes, b) && self.is_sub(&basic.no, b);
        }
        if let Kind::Intersection(members) = &b.kind {
            return members.iter().all(|member| self.is_sub(a, member));
        }
        if let Kind::Intersection(members) = &a.kind {
            return members.iter().any(|member| self.is_sub(member, b)) || b.shape().is_some() && self.fields_fit(a, b);
        }
        if a.is_readonly_mark() {
            let bound = a.writable.as_ref().and_then(|inner| inner.bound());
            return bound.is_some_and(|bound| self.is_sub(&self.readonly(&bound), b));
        }
        if let (Kind::Readonly, Some(writable)) = (&b.kind, &b.writable) {
            return self.is_sub(a, writable);
        }
        if a.is_var() {
            return a.bound().is_some_and(|bound| self.is_sub(&bound, b));
        }
        if b.is_var() {
            return false;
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
            (_, Kind::Fn(_)) => return self.is_callable_as(a, b),
            (Kind::Fn(_), Kind::Class(..)) => {
                // A class that lists only calls describes a function. One with fields is a
                // table.
                let has_fields = self.fields(b).is_some_and(|fields| !fields.is_empty());
                return !has_fields && self.call_of(b).is_some_and(|call| self.is_sub(a, &call));
            }
            (Kind::Fn(_), _) => return false,
            _ => {}
        }
        if a.writable.is_some() && b.writable.is_none() {
            return false;
        }
        if b.is_plain_table() {
            return holds_tables(a);
        }
        if a.is_plain_table() {
            return holds_tables(b);
        }
        holds_tables(a) && holds_tables(b) && self.is_sub_table(a, b)
    }

    fn is_callable_as(&self, a: &Type, b: &Type) -> bool {
        let Some(callee) = self.call_of(a) else { return false };
        if callee.function().is_some_and(|f| !f.tparams.is_empty()) {
            return true;
        }
        let calls = self.calls(&callee);
        self.required_calls(b).iter().all(|want| calls.iter().any(|call| self.functions_fit(call, want)))
    }

    /// The arguments of a class, which are read-only when the class is.
    fn arguments_of(&self, class: &Type, args: &[Type]) -> Vec<Type> {
        let mark = |arg: &Type| if class.writable.is_some() { self.readonly(arg) } else { arg.clone() };
        args.iter().map(mark).collect()
    }

    fn is_sub_table(&self, a: &Type, b: &Type) -> bool {
        match &b.kind {
            Kind::Class(decl, args) => match &a.kind {
                Kind::Class(from, given) if from.id == decl.id => {
                    let wanted = self.arguments_of(b, args);
                    given.iter().zip(&wanted).all(|(given, wanted)| self.is_sub(given, wanted))
                }
                Kind::Class(..) => self.parents(a).iter().any(|parent| self.is_sub(parent, b)),
                Kind::Shape(_) => self.fields_fit(a, b),
                Kind::Tuple(_) | Kind::Map(..) | Kind::Array(_) => {
                    let map = self.class_map(b);
                    let fits = |entry: &Entry| {
                        self.entries_fit(a, &self.subst(&entry.key, &map), &self.subst(&entry.val, &map))
                    };
                    self.index_of(b).iter().all(fits) && self.fields_fit(a, b)
                }
                _ => false,
            },
            Kind::Array(item) => match a.kind {
                Kind::Class(..) => self.item_type(a).is_some_and(|got| self.is_sub(&got, item)),
                _ => self.entries_fit(a, &self.basic().number, item),
            },
            Kind::Map(key, val) => self.entries_fit(a, key, val),
            Kind::Tuple(pack) => pack.items.iter().enumerate().all(|(i, want)| {
                match self.member(a, &Lookup::Name(Key::Number(i as f64 + 1.0))) {
                    None => self.has_nil(want),
                    Some((got, is_indexed)) => self.is_sub(&self.optional_if(got, is_indexed), want),
                }
            }),
            Kind::Shape(_) => {
                let is_plain = matches!(a.kind, Kind::Array(_) | Kind::Map(..));
                self.fields_fit(a, b)
                    && (!is_plain || self.index_of(b).iter().all(|entry| self.entries_fit(a, &entry.key, &entry.val)))
            }
            _ => false,
        }
    }

    /// Whether every value of `a` is a value of `b`. A pair being compared counts as fitting,
    /// so types that name themselves come to an end.
    pub(super) fn is_sub(&self, a: &Type, b: &Type) -> bool {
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
        let pair = (a.id, b.id);
        if let Some(known) = self.subs.borrow().get(&pair) {
            return *known;
        }
        if self.pairs_open.get() >= MOST_PAIRS {
            return true;
        }
        self.subs.borrow_mut().insert(pair, true);
        self.pairs_open.set(self.pairs_open.get() + 1);
        let opened = self.opened.get();
        let result = self.compute_is_sub(&a, &b);
        self.pairs_open.set(self.pairs_open.get() - 1);
        // An open shape can still gain fields, so an answer about it may go stale.
        let may_change = a.open_shape().is_some() || b.open_shape().is_some() || self.opened.get() != opened;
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

/// Inference
impl Checker {
    pub(super) fn infer_pack(&self, solver: &mut Solver, want: &Pack, got: &Pack, depth: u32) {
        for (i, item) in want.items.iter().enumerate() {
            if item.is_variadic() && solver.vars.contains(item) {
                return solver.candidate(item, pack_from(self, got, i));
            }
            if let Some(given) = got.items.get(i).or(got.rest.as_ref()) {
                self.infer_at(solver, item, given, depth);
            }
        }
        let Some(others) = &want.rest else { return };
        if others.is_variadic() && solver.vars.contains(others) {
            return solver.candidate(others, pack_from(self, got, want.items.len()));
        }
        for given in got.items.iter().skip(want.items.len()).chain(&got.rest) {
            self.infer_at(solver, others, given, depth);
        }
    }

    /// The way to call `callee` that fits in the place of `want`, whatever the type
    /// parameters turn out to be.
    fn call_for(&self, callee: Type, want: &Type, solver: &Solver) -> Type {
        let calls = self.calls(&callee);
        if calls.len() == 1 {
            return callee;
        }
        let open = |var: &Type| if var.is_variadic() { self.pack(Pack::open(self.unknown())) } else { self.any() };
        let wanted = self.subst(want, &solver.vars.iter().map(|var| (var.clone(), open(var))).collect());
        calls.into_iter().find(|call| self.functions_fit(call, &wanted)).unwrap_or(callee)
    }

    /// Records what `got` says about the type parameters that `want` holds.
    pub(super) fn infer(&self, solver: &mut Solver, want: &Type, got: &Type) {
        self.infer_at(solver, want, got, 0);
    }

    fn infer_at(&self, solver: &mut Solver, want: &Type, got: &Type, depth: u32) {
        let depth = depth + 1;
        if depth > 12 || !self.has_vars(want) {
            return;
        }
        let (want, got) = (self.force(want), self.force(got));
        match &want.kind {
            Kind::Readonly => {
                let inner = want.writable.as_ref().expect("a mark is around a type");
                return self.infer_at(solver, inner, &got, depth);
            }
            Kind::Var { .. } => {
                if solver.vars.contains(&want) {
                    solver.candidate(&want, got);
                }
                return;
            }
            Kind::Union(members) => return self.infer_union(solver, &want, members, got, depth),
            Kind::Intersection(members) => {
                return members.iter().for_each(|member| self.infer_at(solver, member, &got, depth));
            }
            _ => {}
        }
        if let Kind::Union(members) = &got.kind {
            for member in members.iter().filter(|member| !member.is_nil()) {
                self.infer_at(solver, &want, member, depth);
            }
            return;
        }
        if got.is_any() || got.is_plain_table() {
            for var in solver.vars.clone() {
                if !solver.found.contains_key(&var) && self.mentions(&want, &var) {
                    solver.candidate(&var, self.any());
                }
            }
            return;
        }
        match &want.kind {
            Kind::Array(item) => {
                if let Some(given) = self.item_type(&got) {
                    self.infer_at(solver, item, &given, depth);
                }
            }
            Kind::Map(key, val) => self.infer_map(solver, key, val, &got, depth),
            Kind::Tuple(pack) => {
                if let Kind::Tuple(given) = &got.kind {
                    self.infer_pack(solver, pack, given, depth);
                }
            }
            Kind::Class(decl, args) if got.class().is_some() => {
                let Kind::Class(from, given) = &got.kind else { return };
                if from.id == decl.id {
                    let given = Pack::of(self.arguments_of(&got, given));
                    return self.infer_pack(solver, &Pack::of(args.clone()), &given, depth);
                }
                self.parents(&got).iter().for_each(|parent| self.infer_at(solver, &want, parent, depth));
            }
            Kind::Fn(_) => self.infer_function(solver, &want, &got, depth),
            Kind::Shape(_) => self.infer_fields(solver, &want, &got, depth),
            Kind::Class(..) if got.shape().is_some() => self.infer_fields(solver, &want, &got, depth),
            Kind::Mapped { keys, val, .. } => {
                if let Kind::Keyof(source) = &keys.kind
                    && source.is_var()
                {
                    self.infer_mapped(solver, source, val, &got, depth);
                }
            }
            _ => {}
        }
    }

    fn infer_union(&self, solver: &mut Solver, want: &Type, members: &[Type], got: Type, depth: u32) {
        let (vars, others): (Vec<&Type>, Vec<&Type>) = members.iter().partition(|member| member.is_var());
        let mut rest = got.clone();
        for member in &others {
            rest = self.filter(&rest, |part| !self.is_sub(part, member));
            self.infer_at(solver, member, &got, depth);
        }
        let is_structured = others.len() > usize::from(self.has_nil(want));
        for var in vars {
            if !rest.is_never() && !(is_structured && solver.found.contains_key(var)) {
                self.infer_at(solver, var, &rest, depth);
            }
        }
    }

    fn infer_map(&self, solver: &mut Solver, key: &Type, val: &Type, got: &Type, depth: u32) {
        let mut infer = |given_key: &Type, given_val: &Type| {
            self.infer_at(solver, key, given_key, depth);
            self.infer_at(solver, val, given_val, depth);
        };
        match &got.kind {
            Kind::Array(item) => infer(&self.integer(), item),
            Kind::Map(keys, vals) => infer(keys, vals),
            _ => {
                for (name, field) in self.fields(got).unwrap_or_default() {
                    infer(&self.widen(&self.literal(name)), &self.non_nil(&field.ty));
                }
                for entry in self.index_of(got) {
                    infer(&entry.key, &entry.val);
                }
            }
        }
    }

    fn infer_function(&self, solver: &mut Solver, want: &Type, got: &Type, depth: u32) {
        let Some(callee) = self.call_of(got) else { return };
        let callee = self.call_for(callee, want, solver);
        let type_of = |param: &Param| param.ty.clone().unwrap_or_else(|| self.any());
        let (params, vararg) = {
            let function = callee.function().expect("only a function is called");
            (function.params.iter().map(type_of).collect::<Vec<_>>(), function.vararg.clone())
        };
        for call in self.required_calls(want) {
            let call = call.function().expect("only a function is called").clone();
            let wanted: Vec<Type> = call.params.iter().map(type_of).collect();
            let mut given = Pack { items: Vec::new(), rest: vararg.clone() };
            for (i, param) in params.iter().enumerate() {
                let at = param_at(&call, params.len(), i).and_then(|at| wanted.get(at));
                match at.filter(|_| call.after_vararg.is_some()) {
                    Some(at) => self.infer_at(solver, at, param, depth),
                    None => given.items.push(param.clone()),
                }
            }
            let items = if call.after_vararg.is_some() { Vec::new() } else { wanted };
            self.infer_pack(solver, &Pack { items, rest: call.vararg }, &given, depth);
        }
        let wanted = want.function().and_then(|f| f.rets.clone()).filter(|rets| !rets.is_empty());
        if let Some(wanted) = wanted {
            for pack in self.returns(&callee).iter() {
                self.infer_pack(solver, &wanted[0], pack, depth);
            }
        }
    }

    fn infer_fields(&self, solver: &mut Solver, want: &Type, got: &Type, depth: u32) {
        for (name, field) in self.fields(want).unwrap_or_default() {
            if let Some(given) = self.member_type(got, &Lookup::Name(name)) {
                let given = if field.optional { self.non_nil(&given) } else { given };
                self.infer_at(solver, &field.ty, &given, depth);
            }
        }
        for entry in self.index_of(want) {
            self.infer_at(solver, &self.map(entry.key, entry.val), got, depth);
        }
    }

    /// `{ [K in keyof S]: F<S[K]> }` is solved in reverse, one field at a time.
    fn infer_mapped(&self, solver: &mut Solver, source: &Type, val: &Type, got: &Type, depth: u32) {
        let Some(fields) = self.fields(got) else { return };
        let Kind::Var { name: source_name, .. } = &source.kind else { return };
        let mut solved = Fields::new();
        for (name, field) in fields {
            let probe = self.new_var(source_name, false);
            let mut inner = Solver { vars: BTreeSet::from([probe.clone()]), ..Solver::default() };
            self.infer_at(&mut inner, &self.replace_access(val, source, &probe), &field.ty, depth);
            let part = inner.found.remove(&probe).map_or_else(|| self.unknown(), |found| self.union(found));
            solved.insert(name, Field::new(self.non_nil(&part), self.has_nil(&part)));
        }
        solver.candidate(source, self.new_shape(solved, Vec::new()));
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

    pub(super) fn solve(&self, solver: &Solver) -> Subst {
        let solved = |(var, found): (&Type, &Vec<Type>)| {
            let is_pack = var.is_variadic() && matches!(found[0].kind, Kind::Pack(_));
            (var.clone(), if is_pack { self.joined(found) } else { self.union(found.clone()) })
        };
        solver.found.iter().filter(|(var, _)| solver.vars.contains(var)).map(solved).collect()
    }
}
