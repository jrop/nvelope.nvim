//! Calls of library functions that a signature cannot describe.
use super::calls::{Argument, Site};
use super::narrow::instance_of;
use super::tables::position_key;
use crate::check::{Checker, Code};
use crate::check::place::Step;
use crate::check::program::constant;
use crate::check::state::{Dead, Effects, Write};
use crate::check::types::{Behavior, Field, Fields, Function, Intrinsic, Kind as TypeKind, Pack, Param, Shape, Type};
use crate::literal::Key;
use crate::{builtin, virtual_module};
use crate::parser::{Kind, NodeId};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

fn meta_field(meta: &Type, name: &str) -> Option<Type> {
    let fields = meta.shape()?.fields.borrow();
    fields.get(&Key::String(name.into())).map(|field| field.ty.clone())
}

impl Checker {
    /// What a call gives when the checker computes it, or None when the signature says it.
    pub(super) fn special_call(
        &self,
        intrinsic: Intrinsic,
        node: NodeId,
        arguments: &[NodeId],
        want: Option<&Type>,
    ) -> Option<Vec<Pack>> {
        let first = *arguments.first()?;
        let one = |t: Type| vec![Pack::of(vec![t])];
        match intrinsic {
            Intrinsic::Assert => self.call_assert(first, &arguments[1..]),
            Intrinsic::Require => {
                let Key::String(name) = constant(self.current().tree(), first)? else { return None };
                let name = String::from_utf8_lossy(&name);
                let module = self.module(&name);
                if let Some(problem) = self.problem_of_require(&name, module.is_some()) {
                    self.report(first, Code::UnresolvedRequire, || problem);
                }
                Some(one(module.unwrap_or_else(|| self.any())))
            }
            // A path is relative to the root of the project, which is where a plugin's scripts
            // and specs run.
            Intrinsic::Dofile => match constant(self.current().tree(), first)? {
                Key::String(path) => self.script(&String::from_utf8_lossy(&path)).map(one),
                _ => None,
            },
            Intrinsic::Select => self.call_select(first, &arguments[1..]),
            Intrinsic::Pcall => Some(self.protected(node, first, &arguments[1..])),
            Intrinsic::Xpcall => {
                if let Some(handler) = arguments.get(1) {
                    let err = Param { name: "err".into(), ty: Some(self.any()), optional: false, contextual: false };
                    let rets = Some(Rc::new(vec![Pack::default()]));
                    let wanted = Function { params: vec![err], rets, ..Function::default() };
                    self.expr(*handler, Some(&self.new_fn(wanted)));
                }
                Some(self.protected(node, first, arguments.get(2..).unwrap_or_default()))
            }
            Intrinsic::Setmetatable => Some(one(self.call_setmetatable(node, first, *arguments.get(1)?, want))),
            Intrinsic::Pairs => Some(self.call_pairs(node, first)),
            Intrinsic::Ipairs => Some(self.call_ipairs(first)),
            _ => None,
        }
    }

    /// Why the running code cannot require the module `name`.
    pub(in crate::check) fn problem_of_require(&self, name: &str, is_found: bool) -> Option<String> {
        if let Some(builtin) = self.builtin_module(name) {
            let file = self.current();
            let is_script = file.path.ends_with(".build.lua");
            let is_there = if name == builtin::TYPES.name { is_script } else { !is_script && !file.is_shipped };
            return (!is_there).then(|| format!("`{name}` exists only in {}", builtin.place));
        }
        if is_found {
            let paths = self.plugin_modules(name);
            let is_ambiguous = paths.len() > 1;
            return is_ambiguous
                .then(|| format!("more than one installed plugin has the module `{name}`: {}", paths.join(", ")));
        }
        let virtual_kind = virtual_module::kind(name).map(virtual_module::advice);
        let lib = builtin::named(name).and_then(|builtin| builtin.lib);
        let advice = virtual_kind.or(lib.map(|lib| format!("add {lib:?} to `libs` in nvelope.json")));
        let advice = advice.map(|advice| format!(": {advice}"));
        Some(format!("cannot find the module `{name}`{}", advice.unwrap_or_default()))
    }

    fn call_assert(&self, first: NodeId, others: &[NodeId]) -> Option<Vec<Pack>> {
        let file = self.current();
        if others.first().is_some_and(|second| matches!(file.tree().kind(*second), Kind::Vararg { .. })) {
            return None;
        }
        let (packs, branches) = self.test_all(first, None, Self::multi);
        for other in others {
            self.swap_state(branches.no.clone());
            self.expr(*other, None);
        }
        self.swap_state(branches.yes);
        let mut out = Vec::new();
        for mut pack in packs {
            let value = self.truthy(&self.value_at(&pack, 0));
            if value.is_never() {
                continue;
            }
            match pack.items.first_mut() {
                Some(first) => *first = value,
                None => pack.items.push(value),
            }
            out.push(pack);
        }
        if out.is_empty() {
            self.set_dead(Some(Dead::NoValue));
            return Some(vec![Pack::of(vec![self.never()])]);
        }
        Some(out)
    }

    fn call_select(&self, first: NodeId, others: &[NodeId]) -> Option<Vec<Pack>> {
        let skipped = match constant(self.current().tree(), first)? {
            Key::String(text) if text == b"#" => return Some(vec![Pack::of(vec![self.integer()])]),
            Key::Number(index) if index >= 1.0 => index as usize - 1,
            _ => return None,
        };
        let mut packs = self.values(others, |_| None).packs;
        for pack in &mut packs {
            pack.items.drain(..skipped.min(pack.items.len()));
        }
        Some(packs)
    }

    /// What a protected call of `target` gives.
    fn protected(&self, node: NodeId, target: NodeId, arguments: &[NodeId]) -> Vec<Pack> {
        let callee = self.expr(target, None);
        let before = self.copy_state();
        let function = self.need(target, &self.non_nil(&callee), "call");
        let given = self.arguments(arguments);
        let site = Site { node, callee: target, is_method: false, is_only: false };
        let results = self.invoke(site, &function, given, None);
        self.set_dead(None);
        let after = self.copy_state();
        self.swap_state(self.join(before, after));
        let basic = self.basic();
        let mut out = vec![Pack::of(vec![basic.no.clone(), basic.failure.clone()])];
        let returns = |pack: &Pack| !pack.items.first().is_some_and(Type::is_never);
        out.extend(results.into_iter().filter(returns).map(|pack| self.after_success(pack)));
        out
    }

    /// What calling a table calls: its `__call` without the first parameter.
    pub(super) fn without_self(&self, function: &Type) -> Type {
        let mut out = function.function().expect("a `__call` is a function").clone();
        if out.params.is_empty() {
            out.vararg = Some(self.any());
        } else {
            let receiver = out.params.remove(0);
            if let Some(closure) = &mut out.closure {
                closure.receiver = Some(receiver);
            }
        }
        self.new_fn(out)
    }

    /// Notes that code makes the table of a class, and that Lua looks in `next` for what that
    /// table does not have itself.
    pub(super) fn find_next_in(&self, class: &Type, next: Option<Type>) {
        let class = class.class().expect("only a class has a table");
        let file = self.current();
        let mut classes = file.learned.classes.borrow_mut();
        classes.entry(class.id).or_default().next.get_or_insert_default().extend(next);
    }

    /// Where a table with this metatable sends a read of a field that it does not have.
    pub(super) fn index_of_meta(&self, meta: &Type) -> Option<Type> {
        let name = Key::String("__index".into());
        match meta.class() {
            Some(class) => self.class_member(class, &name).map(|field| field.ty),
            None if meta.shape().is_some() => self.member_type(meta, &self.literal(name)),
            None => Some(self.any()),
        }
    }

    /// Notes what the metatable of a class's table, or of an object, gives the class.
    pub(super) fn set_class_meta(&self, class: &Type, meta: &Type, at: NodeId) {
        if self.has_table(class.class().expect("only a class has a table")) {
            self.find_next_in(class, self.index_of_meta(meta));
        }
        if let Some(call) = meta_field(meta, "__call").filter(Type::is_fn) {
            let class = class.class().expect("only a class has a table");
            self.check_metamethod(class, b"__call", &call, at);
            let called = Some(self.without_self(&call));
            self.current().learned.classes.borrow_mut().entry(class.id).or_default().called = called;
        }
    }

    /// The class whose table a variable holds.
    pub(super) fn class_table(&self, node: NodeId) -> Option<Type> {
        self.info(self.binding(self.current().tree().strip(node))?).class
    }

    /// Reports what a class says about its objects, and what an object with the table of that
    /// class as its metatable does not have.
    fn check_class_table(&self, node: NodeId, t: &Type) {
        let class = t.class().expect("only a class has a table");
        if !self.has_table(class) {
            return;
        }
        let (mut missing, index) = (BTreeSet::new(), self.index_of_meta(t));
        for name in self.methods(t).into_keys() {
            match &index {
                Some(index) if self.finds(index, &name) => {}
                Some(_) => _ = missing.insert(name),
                None => _ = missing.insert(Key::String("__index".into())),
            }
        }
        let docs = class.docs.borrow().clone();
        for operator in docs.iter().flat_map(|doc| &doc.operators).filter(|operator| operator.name != "call") {
            let name = Key::String(format!("__{}", operator.name).into());
            if !self.finds(t, &name) {
                missing.insert(name);
            }
        }
        self.report_missing(node, t, &missing.into_iter().collect::<Vec<_>>());
    }

    fn call_setmetatable(&self, node: NodeId, target: NodeId, meta_node: NodeId, want: Option<&Type>) -> Type {
        const CODE: Code = Code::ParamTypeMismatch;
        let file = self.current();
        let table = &self.basic().table;
        let meta = self.expr(meta_node, None);
        self.fit(meta_node, &meta, &self.optional(table), CODE, None);
        if meta.class().is_some() {
            let literal = file.tree().strip(target);
            match file.tree().kind(literal) {
                Kind::Table { .. } if !self.has_cast(literal) => {
                    self.check_class_table(literal, &meta);
                    let (object, missing) = self.made_object(literal, &meta, want);
                    match self.frame().unset.borrow_mut().get_mut(&node) {
                        Some(unset) => *unset = missing,
                        None => self.report_missing(literal, &object, &missing),
                    }
                    return object;
                }
                _ => {
                    self.fit(target, &self.expr(target, None), table, CODE, None);
                    if let Some(class) = self.class_table(target) {
                        self.set_class_meta(&class, &meta, meta_node);
                    }
                }
            }
            return meta;
        }
        let value = self.expr(target, None);
        self.fit(target, &value, table, CODE, None);
        if value.class().is_some() {
            self.set_class_meta(&value, &meta, meta_node);
        }
        let field = |name| meta_field(&meta, name);
        let (Some(shape), Some(meta_shape)) = (value.open_shape(), meta.shape()) else { return value };
        if let Some(index) = field("__index") {
            let place = self.force(&index);
            if place != value {
                *shape.meta.borrow_mut() = Some(place);
            }
        }
        if let Some(call) = field("__call").filter(Type::is_fn) {
            *shape.call.borrow_mut() = Some(self.without_self(&call));
        }
        *meta_shape.instance.borrow_mut() = Some(Rc::downgrade(&value.0));
        value
    }

    fn call_pairs(&self, node: NodeId, target: NodeId) -> Vec<Pack> {
        let t = self.need(target, &self.expr(target, None), "iterate over");
        self.record_all(node, &t);
        let (key, val) = self.items_of(target, &t);
        self.iterate(t, self.nil(), key, val)
    }

    /// The keys and the values that `next` gives for the table `t` of `target`.
    pub(super) fn items_of(&self, target: NodeId, t: &Type) -> (Type, Type) {
        use TypeKind::*;
        let (mut keys, mut vals) = (Vec::new(), Vec::new());
        let mut add = |key: Type, val: Type| {
            keys.push(key);
            vals.push(val);
        };
        for member in self.members(t) {
            match &member.kind {
                Table => add(self.unknown(), self.unknown()),
                Map(key, val) => add(key.clone(), val.clone()),
                Array(item) => add(self.integer(), item.clone()),
                Tuple(_) => add(self.integer(), self.item_type(&member).unwrap_or_else(|| self.any())),
                Shape(_) | Class(..) | Intersection(_) => {
                    let string = &self.basic().string;
                    let index = self.index_of(&member);
                    // An object can have fields that its class does not declare, such as those of
                    // a child class. Only an index with string keys gives their type.
                    if member.class().is_some() && !index.iter().any(|entry| self.is_sub(string, &entry.key)) {
                        let names = self.fields(&member).unwrap_or_default().into_keys().map(|name| self.literal(name));
                        let keys = names.chain(index.into_iter().map(|entry| entry.key));
                        add(self.union(keys.chain([string.clone()]).collect()), self.unknown());
                        continue;
                    }
                    for (name, field) in self.fields(&member).unwrap_or_default() {
                        add(self.literal(name), field.ty);
                    }
                    for entry in index {
                        add(entry.key, entry.val);
                    }
                }
                kind => {
                    if !matches!(kind, Any | Never | Namespace(_) | Var { .. }) {
                        self.report(target, Code::ParamTypeMismatch, || {
                            format!("expected `table` but found `{}`", self.show(&member))
                        });
                    }
                    add(self.any(), self.any());
                }
            }
        }
        let all = |list: Vec<Type>| if list.is_empty() { self.any() } else { self.union(list) };
        (all(keys), self.non_nil(&all(vals)))
    }

    /// The three values that a `for` takes: a function that gives the items of its state, that
    /// state, and what stands before the first key.
    fn iterate(&self, state: Type, start: Type, key: Type, val: Type) -> Vec<Pack> {
        let next = Behavior { intrinsic: Some(Intrinsic::Next), ..Behavior::default() };
        let iterator = self.new_fn(Function {
            vararg: Some(self.any()),
            rets: Some(Rc::new(vec![Pack::of(vec![key, val])])),
            behavior: Some(Rc::new(next)),
            is_library: true,
            ..Function::default()
        });
        vec![Pack::of(vec![iterator, state, start])]
    }

    fn call_ipairs(&self, target: NodeId) -> Vec<Pack> {
        let given = self.list_in_place(target).unwrap_or_else(|| self.expr(target, None));
        let t = self.need(target, &given, "iterate over");
        let mut item = None;
        if !t.is_any() && !t.is_never() {
            // In `ipairs(names or EMPTY)`, the empty table adds no item.
            let filled = self.filter(&t, |member| {
                member.shape().is_none_or(|shape| {
                    !shape.fields.borrow().is_empty() || !shape.index.borrow().is_empty()
                })
            });
            item = self.item_type(if filled.is_never() { &t } else { &filled });
            if item.is_none() && t.open_shape().is_none() {
                self.report(target, Code::ParamTypeMismatch, || {
                    format!("expected a list but found `{}`", self.show(&t))
                });
            }
        }
        let item = item.map_or_else(|| self.any(), |item| self.non_nil(&item));
        self.iterate(t, self.literal(position_key(0)), self.integer(), item)
    }

    /// The table that `node` makes from several others, or None when a type does not say which
    /// fields one of them has. `first` says how to merge them, as `vim.tbl_extend` does.
    pub(super) fn merged(&self, node: NodeId, types: &[Type], is_deep: bool) -> Option<Type> {
        let (behavior, tables) = types.split_first()?;
        let first = tables.first()?;
        if tables.iter().all(|table| table == first) && first.open_shape().is_none() {
            return Some(first.clone());
        }
        let mut ordered: Vec<&Type> = tables.iter().collect();
        match behavior.string_literal()? {
            // With `error`, no key is in two of the tables.
            b"force" | b"error" => {}
            b"keep" => ordered.reverse(),
            _ => return None,
        }
        let mut fields = self.fields_to_merge(ordered.first()?)?;
        for table in &ordered[1..] {
            fields = self.override_fields(fields, self.fields_to_merge(table)?, is_deep);
        }
        let is_same = |class: &Type| {
            let known = self.fields(class).unwrap_or_default();
            fields.iter().all(|(name, field)| {
                let is_table = self.fields_to_merge(&field.ty).is_some();
                known.get(name).is_some_and(|known| {
                    self.is_sub(&field.ty, &known.ty) && (!is_table || self.is_sub(&known.ty, &field.ty))
                })
            })
        };
        if first.class().is_some() && is_same(first) {
            return Some(first.clone());
        }
        let file = self.current();
        let known = file.learned.shapes.borrow().get(&node).cloned();
        let made = known.unwrap_or_else(|| {
            let made = self.new_type(TypeKind::Shape(Rc::new(Shape { open: true, ..Shape::default() })));
            file.learned.shapes.borrow_mut().insert(node, made.clone());
            made
        });
        made.shape().expect("a merged table is a shape").fields.borrow_mut().extend(fields);
        Some(made)
    }

    /// The fields of one table, or of several alternatives, where each may lack those that
    /// another one does not have.
    fn fields_to_merge(&self, table: &Type) -> Option<Fields> {
        if let TypeKind::Union(members) = &table.kind {
            let all: Vec<Fields> = members.iter().map(|member| self.fields_to_merge(member)).collect::<Option<_>>()?;
            let mut out = Fields::new();
            for (name, field) in all.iter().flatten() {
                let ty = out.get(name).map_or_else(|| field.ty.clone(), |known: &Field| self.either(&known.ty, &field.ty));
                let optional = all.iter().any(|fields| fields.get(name).is_none_or(|field| field.optional));
                out.insert(name.clone(), Field { ty, optional, ..field.clone() });
            }
            return Some(out);
        }
        let is_known = matches!(table.kind, TypeKind::Shape(_) | TypeKind::Class(..));
        if !is_known || !self.index_of(table).is_empty() {
            return None;
        }
        let mut fields = self.fields(table)?;
        if let Some(class) = table.class() {
            self.class_members(class).into_iter().for_each(|(name, field)| _ = fields.entry(name).or_insert(field));
        }
        Some(fields)
    }

    /// The fields of a table after another one gives it `later`.
    fn override_fields(&self, mut fields: Fields, later: Fields, is_deep: bool) -> Fields {
        for (name, new) in later {
            let Some(old) = fields.get(&name).cloned() else {
                fields.insert(name, new);
                continue;
            };
            let given = self.non_nil(&new.ty);
            let inner = |t: &Type| self.fields_to_merge(t).filter(|_| is_deep);
            let ty = match (inner(&old.ty), inner(&given)) {
                (Some(old), Some(given)) => self.new_shape(self.override_fields(old, given, true), Vec::new()),
                _ => given,
            };
            let may_lack = new.optional || self.has_nil(&new.ty);
            let field = if may_lack { Field { ty: self.either(&old.ty, &ty), ..old } } else { Field { ty, ..new } };
            fields.insert(name, field);
        }
        fields
    }

    /// What some library functions do to their arguments, such as `table.insert`.
    pub(super) fn write_argument(&self, function: &Function, behavior: &Behavior, arguments: &[Argument]) {
        let written = behavior.writes.iter().find(|position| **position < arguments.len()).copied();
        let Some(position) = written else { return };
        let written = &arguments[position];
        let Some(given) = &written.ty else { return };
        let wants_list = |param: &Param| param.ty.as_ref().is_some_and(|t| matches!(t.kind, TypeKind::Array(_)));
        if matches!(given.kind, TypeKind::Tuple(_)) && function.params.get(position).is_some_and(wants_list) {
            self.report(written.node, Code::ParamTypeMismatch, || {
                format!("the function can move the items of this `{}`", self.show(given))
            });
        }
        let list = self.place(written.node);
        let intrinsic = behavior.intrinsic;
        let appends_one = intrinsic == Some(Intrinsic::Append);
        let only_adds = appends_one && arguments.len() < 3 || intrinsic == Some(Intrinsic::AppendAll);
        match self.item_type(given).filter(|_| intrinsic == Some(Intrinsic::Sort)) {
            // Each item is still there, but any of them can be in any place.
            Some(item) => {
                let write = Write { value: item.clone(), holds: item };
                let fields = BTreeMap::from([(Step::Item, write)]);
                self.note_effects(written.node, Effects { fields, ..Effects::default() });
            }
            None if !only_adds => self.note_effects(written.node, Effects { shrinks: true, ..Effects::default() }),
            None => {}
        }
        let last = arguments.len() - 1;
        let Some(added) = arguments[last].ty.clone().filter(|_| last != position) else { return };
        if intrinsic == Some(Intrinsic::Rawset)
            && let Some(key) = arguments.get(position + 1).and_then(|key| key.ty.as_ref())
        {
            // The signature checks the value, but it cannot say which fields may go away. A
            // metatable can still give the value of a key that only an index describes.
            if let Some(name) = key.literal().filter(|_| self.has_nil(&added))
                && self.members(given).iter().filter_map(|t| self.fields(t)).any(|fields| fields.contains_key(name))
                && let Key::String(text) = name
            {
                self.put(given, key, &self.nil());
                if self.members(given).iter().any(|t| !self.may_hold(t, key, &self.nil())) {
                    self.report(written.node, Code::ParamTypeMismatch, || {
                        format!("`{}` needs the field `{}`", self.show(given), String::from_utf8_lossy(text))
                    });
                }
            }
        } else if appends_one {
            self.put(given, &self.integer(), &added);
            if let Some(list) = list.filter(|_| arguments.len() == 2 && !added.is_any()) {
                self.know(self.last_place(list), added);
            }
        } else if intrinsic == Some(Intrinsic::AppendAll)
            && let Some(item) = self.item_type(&added)
        {
            self.put(given, &self.integer(), &self.non_nil(&item));
        }
    }

    /// What a table with this metatable is, for a class or a prototype.
    pub(super) fn receiver_of(&self, base: Type) -> Type {
        instance_of(&base).unwrap_or(base)
    }
}
