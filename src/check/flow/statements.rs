//! Statements, loops, and what comments say about them.
use super::calls::{Argument, is_function};
use super::expressions::Spread;
use super::functions::Owner;
use super::tables::position_key;
use super::{FieldName, Locals, field_parts};
use crate::check::{Checker, Code};
use crate::check::place::Place;
use crate::check::program::{File, constant};
use crate::check::state::{Branches, Change, Condition, Dead, State, Told, Values};
use crate::check::types::{Intrinsic, Kind as TypeKind, Pack, Type, Vars};
use crate::literal::Key;
use crate::parser::{BindingId, Kind, NodeId, Op};
use crate::types::docs::{Doc, DocCast, without_comment};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::rc::Rc;

/// The value at `i`, or the last one, which may give several.
fn value_for(values: &[NodeId], i: usize) -> Option<NodeId> {
    values.get(i).or(values.last()).copied()
}

/// Comments
impl Checker {
    fn report_cast(&self, cast: &DocCast, t: &Type) {
        let file = self.current();
        let fix = || Some(vec![without_comment(&file.docs.source, file.docs.comments[cast.comment].span)]);
        let message = || format!("`{}` already has the type `{}`", cast.name.name, self.show(t));
        self.report_at(file.position(cast.name.start), Code::RedundantCast, message, fix);
    }

    fn apply_casts(&self, statement: NodeId) {
        let (file, frame) = (self.current(), self.frame());
        let span = file.tree().span(statement);
        for cast in file.doc_above(span).map(|doc| &doc.casts[..]).unwrap_or_default() {
            let mut names = cast.name.name.split('.');
            let first = names.next().unwrap_or_default();
            let Some(binding) = frame.names.borrow().get(first.as_bytes()) else { continue };
            let mut place = self.root(binding);
            let mut is_field = false;
            for name in names {
                (place, is_field) = (self.field_place(place, &Key::String(name.into())), true);
            }
            let known = self.fact(place).or_else(|| (!is_field).then(|| self.binding_type(binding)));
            let current = known.unwrap_or_else(|| self.any());
            let mut result = current.clone();
            for step in &cast.steps {
                let t = step.value.as_ref().map_or_else(|| self.nil(), |value| self.resolve(value, &frame.vars));
                result = match step.sign {
                    Some(b'+') => self.either(&result, &t),
                    Some(b'-') => self.filter(&result, |member| !self.is_sub(member, &t)),
                    _ => t,
                };
            }
            if self.is_same(&result, &current) {
                self.report_cast(cast, &current);
            }
            let is_replaced = cast.steps.iter().all(|step| step.sign.is_none());
            // The code can know which alternative of its type a variable holds now, and the cast
            // can name another one.
            let declared = self.info(binding).declared.filter(|_| !is_field);
            let may_be = |from: &Type| self.may_cast(from, &result);
            if is_replaced && !may_be(&current) && !declared.as_ref().is_some_and(may_be) {
                let message = || self.cast_mismatch(&current, &result);
                self.report_at(file.position(cast.name.start), Code::CastTypeMismatch, message, || None);
            } else {
                let fix = || self.check_above(statement, &result, cast);
                self.check_claim(file.position(cast.name.start), &current, &result, fix);
            }
            self.know(place, result);
        }
    }

    /// The annotations about a statement, above it or after it on its last line.
    fn doc_for<'a>(&self, file: &'a File, statement: NodeId) -> Option<&'a Doc> {
        let span = file.tree().span(statement);
        let doc = file.doc_above(span);
        let says_type = |doc: &Doc| {
            !doc.types.is_empty() || !doc.classes.is_empty() || doc.has_signature || doc.enumeration.is_some()
        };
        if doc.is_some_and(says_type) {
            return doc;
        }
        file.trailing_doc(span).filter(|doc| !doc.types.is_empty()).or(doc)
    }

    /// The class whose table a statement makes.
    fn class_for(&self, doc: Option<&Doc>, values: &[NodeId]) -> Option<Type> {
        let class = doc?.classes.last()?;
        // A class comment above a `require` is about the file, not the variable.
        if values.first().is_some_and(|value| self.call_to(*value, Intrinsic::Require).is_some()) {
            return None;
        }
        let decl = self.declarations(&class.name).class.borrow().clone()?;
        Some(self.class(&decl, decl.params.clone()))
    }

    /// Notes the declared fields that the new table of a class does not have yet. `given` holds
    /// the ones in its constructor.
    fn lack_fields(&self, table: Place, class: &Type, given: &BTreeSet<Key>) {
        let decl = class.class().expect("only a class has a table");
        let file = self.current();
        let next = file.learned.classes.borrow().get(&decl.id).and_then(|code| code.next.clone()).unwrap_or_default();
        let is_missing = |name: &Key| !given.contains(name) && !next.iter().any(|next| self.finds(next, name));
        let names: Vec<Key> = decl.declared.borrow().keys().cloned().collect();
        for name in names.iter().filter(|name| is_missing(name)) {
            self.know(self.field_place(table, name), self.nil());
        }
    }

    /// Reads the statement that makes the table of a class, and gives the names of the fields in
    /// its constructor.
    fn define_class(&self, class: &Type, value: Option<NodeId>) -> BTreeSet<Key> {
        let decl = class.class().expect("a class comment declares a class");
        let mut given = BTreeSet::new();
        self.find_next_in(class, None);
        let Some(value) = value else {
            self.find_next_in(class, Some(self.any()));
            return given;
        };
        let file = self.current();
        let tree = file.tree();
        let mut table = tree.strip(value);
        if let Some(arguments) = self.call_to(table, Intrinsic::Setmetatable)
            && let Some(target) = arguments.first()
        {
            if let Some(at) = arguments.get(1) {
                let meta = self.expr(*at, None);
                self.set_class_meta(class, &meta, *at);
            }
            table = tree.strip(*target);
        }
        let Kind::Table { fields, .. } = tree.kind(table) else {
            let made = self.expr(table, None);
            self.find_next_in(class, Some(made));
            return given;
        };
        self.see(table, class);
        let declared_type = |name: &Key| {
            let is_declared = decl.declared.borrow().contains_key(name);
            is_declared.then(|| self.member_type(class, &self.literal(name.clone())))?
        };
        let mut position = 0;
        for field in &fields.items {
            let (written, value) = field_parts(tree, *field);
            if let FieldName::Positional = written {
                let wanted = declared_type(&position_key(position + 1));
                let Spread { items, .. } = self.field_items(table, *field, wanted.as_ref());
                for t in &items {
                    position += 1;
                    let name = position_key(position);
                    if let Some(wanted) = declared_type(&name) {
                        self.fit(value, t, &wanted, Code::AssignTypeMismatch, None);
                    }
                    self.provide(decl, &name);
                    given.insert(name);
                }
                continue;
            }
            let name = self.field_name(written);
            let wanted = name.as_ref().and_then(declared_type);
            let (t, is_stated) = self.field_value(table, *field, wanted.as_ref());
            if let FieldName::Named(key) = written {
                self.see(key, &t);
            }
            if let Some(name) = &name {
                self.provide(decl, name);
                given.insert(name.clone());
            }
            if let Some(wanted) = wanted {
                self.fit(value, &t, &wanted, Code::AssignTypeMismatch, None);
            } else if let (Some(name), FieldName::Named(key) | FieldName::Computed(key)) = (name, written) {
                self.add_member(decl, &name, &t, is_stated, key);
            }
        }
        given
    }
}

/// Statements
impl Checker {
    /// Reports a call that only makes sense for its result, in a statement that drops it.
    fn check_result_is_used(&self, call: NodeId) {
        let file = self.current();
        let Kind::Call { left, .. } = file.tree().kind(call) else {
            return;
        };
        let callee = file.learned.names.borrow().get(left).cloned().filter(|_| !self.is_quiet());
        if callee.is_some_and(|callee| callee.function().is_some_and(|function| function.is_nodiscard)) {
            self.report(call, Code::DiscardReturns, || "this call does nothing but return a value: use it".into());
        }
    }

    /// Reports the first of `rest`, unless a `goto` may lead into it.
    fn report_unreachable(&self, rest: &[NodeId]) {
        let file = self.current();
        let has_label = rest.iter().any(|statement| matches!(file.tree().kind(*statement), Kind::Label { .. }));
        if !has_label && !self.is_quiet() {
            self.report(rest[0], Code::UnreachableCode, || {
                "no run gets here: the code above never ends, or leaves".into()
            });
        }
    }

    pub(super) fn block(&self, block: NodeId) {
        let (file, frame) = (self.current(), self.frame());
        let tree = file.tree();
        let outer = frame.names.borrow().clone();
        *frame.names.borrow_mut() = Locals::inside(&outer);
        let mut end = None;
        for (i, statement) in tree.statements(block).iter().enumerate() {
            // Neovim's stubs start with an error(), so that nobody requires them.
            if self.is_dead() && !file.is_own && frame.found.borrow().is_empty() {
                self.set_dead(None);
            }
            let is_target = |statement: &NodeId| match tree.kind(*statement) {
                Kind::Label { name, .. } => frame.gotos.borrow().contains_key(&file.text(*name)),
                _ => false,
            };
            let dead = frame.state.borrow().dead;
            // A `goto` can lead past the end of a path, to a label below it.
            if dead.is_some() && tree.statements(block)[i..].iter().any(is_target) {
                if !is_target(statement) {
                    continue;
                }
            } else if dead.is_some() {
                self.set_dead(None);
                // Someone may still write the rest of a file that does not parse, such as a
                // line below a `return`.
                if tree.errors.is_empty() {
                    if dead == Some(Dead::Stopped) && i > 0 {
                        self.report_unreachable(&tree.statements(block)[i..]);
                    }
                    if dead == Some(Dead::NoValue) {
                        let statements = tree.statements(block);
                        self.note_unchecked(tree.span(*statement), tree.span(statements[statements.len() - 1]));
                        // The code that this skips may hold a `break`, so the loop can end.
                        frame.breaks.borrow_mut().push(State::dead(Dead::NoValue));
                    }
                    self.set_dead(dead);
                    break;
                }
                end = dead;
            }
            self.apply_casts(*statement);
            self.statement(*statement);
        }
        if end.is_some() {
            self.set_dead(end);
        }
        *frame.names.borrow_mut() = outer;
    }

    fn statement(&self, node: NodeId) {
        let file = self.current();
        self.reach(&file, file.tree().span(node));
        self.log_statement(node);
        match file.tree().kind(node) {
            Kind::Local { names, values, .. } => self.local(node, &names.items, &values.items),
            Kind::LocalFunction { name, body, .. } => self.local_function(node, *name, *body),
            Kind::FunctionStatement { target, is_method, body, .. } => {
                self.function_statement(node, *target, *is_method, *body);
            }
            Kind::Assign { targets, values, .. } => {
                self.where_target_exists(targets.items[0], || {
                    self.assign_statement(node, &targets.items, &values.items);
                });
            }
            Kind::CompoundAssign { target, op, value, .. } => {
                self.where_target_exists(*target, || {
                    let t = self.compound(*op, *target, *value);
                    let is_positive = *op == Op::Add && self.is_sum_positive(*target, *value, self.place(*target));
                    self.assign(*target, &t, Some(*value), false);
                    self.keep_sign(*target, is_positive);
                });
            }
            Kind::CallStatement { expression } => {
                self.call(*expression, None);
                self.check_result_is_used(*expression);
            }
            Kind::Do { body, .. } => self.block(*body),
            Kind::If { clauses, else_body, .. } => self.if_statement(clauses, *else_body),
            Kind::While { condition, body, .. } => {
                let enter = || {
                    let (_, branches) = self.test(*condition, None);
                    self.swap_state(branches.yes);
                    Some(branches.no)
                };
                self.run_loop(node, *body, None, enter);
            }
            Kind::Repeat { body, condition, .. } => {
                self.run_loop(node, *body, Some(*condition), || None);
            }
            Kind::NumericFor { name, from, to, step, body, .. } => {
                self.numeric_for(node, *name, (*from, *to, *step), *body);
            }
            Kind::GenericFor { names, values, body, .. } => {
                self.generic_for(node, &names.items, &values.items, *body);
            }
            Kind::Return { values, .. } => self.return_statement(node, &values.items),
            Kind::Break { .. } => {
                let state = self.copy_state();
                self.frame().breaks.borrow_mut().push(state);
                self.set_dead(Some(Dead::Stopped));
            }
            Kind::Continue { .. } => {
                let state = self.copy_state();
                self.frame().continues.borrow_mut().push(state);
                self.set_dead(Some(Dead::Stopped));
            }
            Kind::Goto { label, .. } => {
                let (label, state) = (file.text(*label), self.copy_state());
                self.frame().gotos.borrow_mut().entry(label).or_default().push(state);
                self.set_dead(Some(Dead::Stopped));
            }
            Kind::Label { name, .. } => {
                let states = self.frame().gotos.borrow_mut().remove(&file.text(*name));
                self.join_all(states.unwrap_or_default());
            }
            _ => {}
        }
    }

    /// The function that an assignment's only value writes out, when a comment describes it.
    fn described_function(&self, doc: Option<&Doc>, values: &[NodeId]) -> Option<NodeId> {
        let [only] = values else { return None };
        doc.filter(|doc| doc.has_signature)?;
        self.current().tree().function_body(*only)
    }

    /// Reports the first of `targets` that is always nil, because the call that ends `values`
    /// gives no result for it.
    fn check_count_of_results(&self, targets: &[NodeId], values: &[NodeId], packs: &[Pack]) {
        let file = self.current();
        let is_call = values.last().is_some_and(|last| matches!(file.tree().kind(*last), Kind::Call { .. }));
        let gives = |i: usize| packs.iter().any(|pack| pack.rest.is_some() || pack.items.len() > i);
        let missing = (values.len()..targets.len()).find(|i| !gives(*i)).filter(|_| is_call);
        if let Some(i) = missing {
            self.report(targets[i], Code::UnbalancedAssignments, || {
                format!("`{}` is always nil: the call has no result for it", file.text(targets[i]))
            });
        }
    }

    fn local(&self, node: NodeId, names: &[NodeId], values: &[NodeId]) {
        let (file, frame) = (self.current(), self.frame());
        let doc = self.doc_for(&file, node);
        if let Some(class) = self.class_for(doc, values).filter(|_| doc.is_some_and(|doc| doc.types.is_empty())) {
            let binding = self.declared_by(names[0]);
            self.change_info(binding, |info| {
                (info.class, info.declared) = (Some(class.clone()), Some(class.clone()));
            });
            let given = self.define_class(&class, values.first().copied());
            self.declare(binding, &class, true);
            return self.lack_fields(self.root(binding), &class, &given);
        }
        let types = doc.map(|doc| &doc.types[..]).unwrap_or_default();
        let declared: Vec<Type> = types.iter().map(|read| self.resolve(read, &frame.vars)).collect();
        frame.unset.borrow_mut().extend(values.iter().map(|value| (file.tree().strip(*value), Vec::new())));
        let Values { packs, told } = match self.described_function(doc, values) {
            Some(body) => Values::of(self.closure(values[0], body, doc, None)),
            None => self.assigned_values(values, |i| declared.get(i).cloned()),
        };
        self.check_count_of_results(names, values, &packs);
        let mut places = Vec::new();
        for (i, name) in names.iter().enumerate() {
            let Some(binding) = self.binding(*name) else { continue };
            let mut t = if values.is_empty() { self.nil() } else { self.at(&packs, i) };
            if let Some(wanted) = declared.get(i) {
                self.change_info(binding, |info| info.declared = Some(wanted.clone()));
                if let Some(value) = value_for(values, i) {
                    self.fit(value, &t, wanted, Code::AssignTypeMismatch, None);
                    t = self.assigned(&t, wanted);
                }
            }
            // After `ok` in `local ok, value = pcall(fn)` is tested, `value` has the type that
            // belongs to that result, so one known type is enough.
            if packs.iter().all(|pack| self.at(std::slice::from_ref(pack), i).is_any()) {
                self.check_implicit(binding, &t, *name, value_for(values, i));
            }
            let is_global =
                !self.has_writes(binding) && values.get(i).is_some_and(|value| self.is_global(*value));
            self.change_info(binding, |info| info.is_global = is_global);
            let is_positive = values.get(i).is_some_and(|value| self.is_positive(*value, Some(self.root(binding))));
            self.declare(binding, &t, true);
            self.keep_sign(*name, is_positive);
            if values.get(i).is_some_and(|value| is_function(file.tree(), *value)) {
                self.name_function(&t, binding);
            }
            places.push((i, self.root(binding)));
            let unset = values.get(i).and_then(|value| frame.unset.borrow_mut().remove(&file.tree().strip(*value)));
            let later = value_for(values, i).map(|value| self.set_later(value, &t)).unwrap_or_default();
            for field in unset.into_iter().flatten().chain(later) {
                self.know(self.field_place(self.root(binding), &field), self.nil());
            }
            if let ([only], 0) = (values, i) {
                self.follow_coroutine(binding, *only, &t);
            }
        }
        for ((i, place), told) in places.iter().filter_map(|given| Some((given, told.get(given.0)?))) {
            self.remember(*place, values[*i], told);
        }
        if names.len() > 1 && values.len() < 2 {
            self.link(places, &packs);
        }
    }

    /// The fields of the new table in `node` that only code after it sets.
    fn set_later(&self, node: NodeId, t: &Type) -> Vec<Key> {
        let file = self.current();
        let tree = file.tree();
        let Kind::Table { fields, .. } = tree.kind(tree.strip(node)) else { return Vec::new() };
        let Some(shape) = t.open_shape() else { return Vec::new() };
        let name_of = |field: &NodeId| self.field_name(field_parts(tree, *field).0);
        let given: Vec<Key> = fields.items.iter().filter_map(name_of).collect();
        let fields = shape.fields.borrow();
        fields.keys().filter(|name| matches!(name, Key::String(_)) && !given.contains(name)).cloned().collect()
    }

    /// Keeps what the value of a variable says about other places. `then` is the state in which
    /// the code computed it.
    fn remember(&self, place: Place, value: NodeId, (then, told): &(State, [Told; 2])) {
        let file = self.current();
        let tree = file.tree();
        let value = tree.strip(value);
        if let Kind::Unary { op: Op::Length, right, .. } = tree.kind(value)
            && let Some(list) = self.place(*right)
            && let Some(last) = self.fact(self.last_place(list))
        {
            self.know(self.place_of_item(list, place), last);
        }
        let mut uses = Vec::new();
        self.places_in(value, &mut uses);
        let now = self.copy_state();
        let told = told.each_ref().map(|told| self.still_told(&now, then, told));
        if self.are_unchanged(&now, then, &uses) {
            self.add_change(Change::Means(place, Rc::new(Condition { node: value, uses, told })));
        }
    }

    /// Notes that a new variable always holds this function.
    fn name_function(&self, made: &Type, binding: BindingId) {
        if !self.has_writes(binding)
            && let Some(mut function) = made.function_mut()
            && let Some(closure) = &mut function.closure
        {
            closure.name_of = Some(binding);
        }
    }

    fn local_function(&self, node: NodeId, name: NodeId, body: NodeId) {
        let file = self.current();
        let doc = file.doc_above(file.tree().span(node));
        let binding = self.declared_by(name);
        self.declare(binding, &self.any(), false);
        let made = self.closure(node, body, doc, None);
        let place = self.root(binding);
        self.name_function(&made, binding);
        {
            let mut function = made.function_mut().expect("a closure is a function");
            // The body can call the function itself.
            function.closure_mut().env.state.add(Change::Holds(place, made.clone()));
        }
        self.know(place, made.clone());
        self.see(name, &made);
        if !self.has_writes(binding) {
            self.change_info(binding, |info| info.recorded = Some(made));
        } else {
            self.record(binding, &made);
        }
    }

    /// The type that a comment, not an assignment, gives a field of `base`.
    fn declared_field(&self, base: &Type, name: Key) -> Option<Type> {
        let is_declared = match &base.kind {
            TypeKind::Map(..) => true,
            TypeKind::Class(decl, _) => decl.declared.borrow().contains_key(&name),
            _ => false,
        };
        if is_declared { self.member_type(base, &self.literal(name)) } else { None }
    }

    fn function_statement(&self, node: NodeId, target: NodeId, is_method: bool, body: NodeId) {
        let (file, frame) = (self.current(), self.frame());
        let doc = file.doc_above(file.tree().span(node));
        let mut owner = Owner::default();
        let want;
        if let Kind::Index { left, right, .. } = file.tree().kind(target) {
            let base = self.look(*left);
            want = if is_method {
                None
            } else {
                self.declared_field(&base, Key::String(file.tree().node_text(*right).to_vec()))
            };
            if let Some(class) = base.class() {
                let mut vars = (*class.vars).clone();
                for (name, var) in frame.vars.iter() {
                    vars.entry(name.clone()).or_insert_with(|| var.clone());
                }
                owner.vars = Some(Vars::new(vars));
                if !is_method {
                    owner.class_params.clone_from(&class.params);
                }
            }
            owner.this = is_method.then(|| self.receiver_of(base));
        } else {
            want = self.wanted(target);
        }
        let made = self.closure_of(node, body, doc, want.as_ref(), owner);
        self.assign(target, &made, Some(node), doc.is_some_and(|doc| doc.has_signature));
    }

    /// Runs the assignment to `target`. After a nil on the left of a `?.` in the target, Lua
    /// skips the whole statement, also the value.
    fn where_target_exists(&self, target: NodeId, assign: impl FnOnce()) {
        let file = self.current();
        let Kind::Index { left, op, .. } = file.tree().kind(target) else { return assign() };
        if !file.tree().is_guarded(target) {
            return assign();
        }
        let mut skipped = None;
        self.quietly(|| {
            let base = self.step(*left, &mut skipped);
            if op.is_guarded() {
                self.skip_nil(*left, &base, &mut skipped);
            }
        });
        assign();
        self.end_chain(skipped);
    }

    fn assign_statement(&self, node: NodeId, targets: &[NodeId], values: &[NodeId]) {
        let (file, frame) = (self.current(), self.frame());
        let tree = file.tree();
        let doc = self.doc_for(&file, node);
        let types = doc.map(|doc| &doc.types[..]).unwrap_or_default();
        let Values { packs, told } = if let Some(class) = self.class_for(doc, values) {
            let single = if let [only] = values { Some(*only) } else { None };
            self.define_class(&class, single);
            Values::of(class)
        } else if let Some(body) = self.described_function(doc, values) {
            let vars = match tree.kind(tree.strip(targets[0])) {
                Kind::Index { left, .. } => self.look(*left).class().map(|class| class.vars.clone()),
                _ => None,
            };
            let owner = Owner { vars, ..Owner::default() };
            Values::of(self.closure_of(values[0], body, doc, self.wanted(targets[0]).as_ref(), owner))
        } else {
            let Values { mut packs, told } = self.while_assigning(targets, || {
                self.assigned_values(values, |i| match types.get(i) {
                    Some(read) => Some(self.resolve(read, &frame.vars)),
                    None => self.wanted(*targets.get(i)?),
                })
            });
            self.check_count_of_results(targets, values, &packs);
            for (i, read) in types.iter().enumerate() {
                let t = self.resolve(read, &frame.vars);
                let value = values.get(i).copied().unwrap_or(node);
                self.fit(value, &self.at(&packs, i), &t, Code::AssignTypeMismatch, None);
                for pack in &mut packs {
                    while pack.items.len() <= i {
                        pack.items.push(self.value_at(pack, pack.items.len()));
                    }
                    pack.items[i] = t.clone();
                }
            }
            Values { packs, told }
        };
        let sign = |(target, value): (&NodeId, &NodeId)| self.is_positive(*value, self.place(*target));
        let signs: Vec<bool> = targets.iter().zip(values).map(sign).collect();
        for (i, target) in targets.iter().enumerate() {
            let is_stated = types.len() > i || doc.is_some_and(|doc| doc.has_signature);
            self.assign(*target, &self.at(&packs, i), value_for(values, i), is_stated);
            self.keep_sign(*target, signs.get(i) == Some(&true));
        }
        for ((target, value), told) in targets.iter().zip(values).zip(&told) {
            // Other code can change a field without this function.
            if let Some(binding) = self.binding(*target) {
                self.remember(self.root(binding), *value, told);
            }
        }
    }

    fn if_statement(&self, clauses: &[NodeId], else_body: Option<NodeId>) {
        let (file, frame) = (self.current(), self.frame());
        let mut done = State::dead(Dead::Stopped);
        frame.depth.set(frame.depth.get() + 1);
        for clause in clauses {
            let Kind::IfClause { condition, body, .. } = file.tree().kind(*clause) else {
                unreachable!("an `if` has clauses")
            };
            let (_, branches) = self.test(*condition, None);
            self.swap_state(branches.yes);
            self.block(*body);
            let after = self.swap_state(branches.no);
            done = self.join(done, after);
        }
        if let Some(body) = else_body {
            self.block(body);
        }
        frame.depth.set(frame.depth.get() - 1);
        let last = self.copy_state();
        self.swap_state(self.join(done, last));
    }

    pub(super) fn return_statement(&self, node: NodeId, values: &[NodeId]) {
        let frame = self.frame();
        let want = frame.want.clone();
        let want_at = |i| want.as_ref().map(|want| self.at(want, i));
        let Values { packs, told } = self.values(values, want_at);
        let end = self.copy_state();
        let told = told.first().map(|(then, told)| told.each_ref().map(|told| self.still_told(&end, then, told)));
        let exit = told.map_or_else(|| Branches { yes: end.clone(), no: end.clone() }, |told| self.branches_of(&told));
        if let Some(want) = want.filter(|want| !want.is_empty()) {
            self.check_return(node, values, &packs, &want);
        }
        values.iter().for_each(|value| self.check_is_complete(*value));
        self.note_exit(node, &self.at(&packs, 0), exit);
        frame.found.borrow_mut().extend(packs);
        self.set_dead(Some(Dead::Stopped));
    }

    /// The required fields of an object that do not have a value yet.
    pub(super) fn unset_fields(&self, place: Place, t: &Type) -> Vec<Key> {
        let fields = self.copy_state().fields_of(place, &self.places.borrow());
        let is_unset = |name: &Key| self.unset_field(t, name, self.field_place(place, name)).is_some();
        fields.into_iter().map(Key::String).filter(is_unset).collect()
    }

    /// Reports an object that leaves the function before each required field has a value. The
    /// table of a class is not an object, and it can lack what each object has.
    fn check_is_complete(&self, node: NodeId) {
        let Some(place) = self.place(node).filter(|_| self.class_table(node).is_none()) else { return };
        let t = self.look(node);
        self.report_missing(node, &t, &self.unset_fields(place, &t));
    }

    fn check_return(&self, node: NodeId, values: &[NodeId], packs: &[Pack], want: &[Pack]) {
        const CODE: Code = Code::ReturnTypeMismatch;
        let value_at = |i| value_for(values, i).unwrap_or(node);
        for pack in packs {
            let mut fits = None;
            let mut bad = 0;
            for option in want {
                let is_bad =
                    |(i, t): (usize, &Type)| !t.is_variadic() && !self.is_sub(&self.value_at(pack, i), t);
                match option.items.iter().enumerate().position(is_bad) {
                    Some(i) => bad = i,
                    None => fits = fits.or(Some(option)),
                }
            }
            let Some(fits) = fits else {
                let fits = self.fit(value_at(bad), &self.value_at(pack, bad), &self.at(want, bad), CODE, None);
                // Each value can be right by itself and wrong with the others.
                let may_be = |option: &Pack| {
                    option.items.iter().enumerate().all(|(i, t)| self.overlap(&self.value_at(pack, i), t))
                };
                if fits && !want.iter().any(may_be) {
                    let list = |packs: &[Pack]| {
                        let shown = packs.iter().map(|pack| format!("`{}`", self.show(&self.pack(pack.clone()))));
                        shown.collect::<Vec<_>>().join(" or ")
                    };
                    self.report(value_at(bad), CODE, || {
                        format!("expected {} but found {}", list(want), list(std::slice::from_ref(pack)))
                    });
                }
                return;
            };
            for (i, t) in fits.items.iter().enumerate().filter(|(_, t)| !t.is_variadic()) {
                self.fit(value_at(i), &self.value_at(pack, i), t, CODE, None);
            }
        }
    }
}

/// Loops
impl Checker {
    /// Runs a loop. A pass starts with what held before the loop, or with what the pass before
    /// it changed. `enter` makes what holds in the body. It gives what holds when the loop ends
    /// by itself, unless that is what held at the start of the pass. `until` is the condition of
    /// a `repeat`.
    fn run_loop(&self, node: NodeId, body: NodeId, until: Option<NodeId>, enter: impl Fn() -> Option<State>) {
        let runs = self.current().learned.runs.borrow().clone();
        let before = self.copy_state();
        if runs.passes.get(&node).is_none() {
            self.forget_assigned(node);
            // The next pass finds these again, and more exactly.
            let (found, gotos) = (self.frame().found.borrow().clone(), self.frame().gotos.borrow().clone());
            self.log_in(|| "first pass | ".into(), || self.quietly(|| self.run_pass(node, body, until, &enter)));
            *self.frame().found.borrow_mut() = found;
            *self.frame().gotos.borrow_mut() = gotos;
        }
        let mut after = before.clone();
        let changes = runs.passes.get(&node).expect("a pass ran");
        changes.iter().for_each(|change| after.add(change.clone()));
        self.swap_state(self.join(before, after));
        self.log_in(|| "last pass | ".into(), || self.run_pass(node, body, until, &enter));
    }

    /// The first pass does not know yet what the body gives the variables that it assigns.
    fn forget_assigned(&self, node: NodeId) {
        for binding in &self.current().source.usage.writes_in[&node] {
            let is_visible = self.frame().visible.borrow().contains(binding);
            if is_visible {
                let place = self.root(*binding);
                let now = self.fact(place).unwrap_or_else(|| self.binding_type(*binding));
                let positive = self.places.borrow_mut().positive(place);
                let is_positive = self.fact(positive).is_some();
                self.give_place(place, self.either(&now, &self.binding_type(*binding)));
                // The body starts with this, so the pass finds out whether it also keeps it.
                if is_positive {
                    self.know_positive(place);
                }
            }
        }
    }

    /// Runs a loop's body once, and keeps what it changed for the pass after it.
    fn run_pass(&self, node: NodeId, body: NodeId, until: Option<NodeId>, enter: &impl Fn() -> Option<State>) {
        let frame = self.frame();
        let start = self.copy_state();
        let (breaks, continues) = (frame.breaks.take(), frame.continues.take());
        frame.depth.set(frame.depth.get() + 1);
        frame.loops.borrow_mut().push(node);
        let end = enter().unwrap_or_else(|| start.clone());
        self.block(body);
        self.join_all(frame.continues.replace(continues));
        let (end, next) = match until {
            Some(until) if !self.is_dead() => {
                let Branches { yes, no } = self.test(until, None).1;
                (yes, no)
            }
            Some(_) => (self.copy_state(), self.copy_state()),
            None => (end, self.copy_state()),
        };
        frame.loops.borrow_mut().pop();
        frame.depth.set(frame.depth.get() - 1);
        let changes = if next.dead.is_some() { Vec::new() } else { next.changes_after(&start) };
        self.current().learned.runs.borrow().passes.set(node, changes.into());
        self.swap_state(end);
        self.join_all(frame.breaks.replace(breaks));
    }

    fn join_all(&self, states: Vec<State>) {
        for state in states {
            let now = self.copy_state();
            self.swap_state(self.join(now, state));
        }
    }

    fn numeric_for(&self, node: NodeId, name: NodeId, range: (NodeId, NodeId, Option<NodeId>), body: NodeId) {
        let basic = self.basic();
        let (from, to, step) = range;
        for part in [Some(from), Some(to), step].into_iter().flatten() {
            self.operand(part, &self.expr(part, None), &basic.number, "count with");
        }
        if let Some(step) = step
            && self.look(step).literal() == Some(&Key::Number(0.0))
        {
            self.report(step, Code::ZeroStep, || "a loop with step 0 never ends, or never starts".into());
        }
        // The loop reads its bounds once, so what the body does to the list does not change them.
        let then = self.copy_state();
        let lists: Vec<NodeId> = [self.indexed(from, to), self.indexed(to, from)].into_iter().flatten().collect();
        let enter = || {
            let binding = self.declared_by(name);
            let is_whole = |part: NodeId| self.is_sub(&self.look(part), &basic.integer);
            let counts_whole = is_whole(from) && step.is_none_or(is_whole);
            self.declare(binding, if counts_whole { &basic.integer } else { &basic.number }, true);
            if step.is_none_or(|step| self.is_positive(step, None)) && self.is_positive(from, None) {
                self.know_positive(self.root(binding));
            }
            lists.iter().for_each(|list| self.in_bounds(*list, &then, binding));
            None
        };
        self.run_loop(node, body, None, enter);
    }

    /// The list whose indexes a loop makes, as in `for i = 1, #list` and `for i = #list, 1, -1`.
    fn indexed(&self, low: NodeId, high: NodeId) -> Option<NodeId> {
        let file = self.current();
        let tree = file.tree();
        let is_index = match constant(tree, tree.strip(low)) {
            Some(Key::Number(low)) => low >= 1.0,
            _ => self.counted_from(low).is_some_and(|count| count.past >= 1.0),
        };
        let count = self.counted_from(high)?;
        (is_index && count.past <= 0.0).then_some(count.list)
    }

    /// Notes that `binding` is an index of `list`, unless the loop that began in `then` gave the
    /// variable another list.
    fn in_bounds(&self, list: NodeId, then: &State, binding: BindingId) {
        let item = self.item_type(&self.non_nil(&self.look(list)));
        if let (Some(list), Some(item)) = (self.place(list), item)
            && !self.is_assigned(&self.copy_state(), then, list)
        {
            self.know(self.place_of_item(list, self.root(binding)), self.non_nil(&item));
        }
    }

    fn generic_for(&self, node: NodeId, names: &[NodeId], values: &[NodeId], body: NodeId) {
        let packs = self.assigned_values(values, |_| None).packs;
        let iterated = values[0];
        let mut iterator = self.at(&packs, 0);
        // A call such as `pairs(map)` gives its argument as the state.
        let given_to = |maker| self.call_to(iterated, maker).and_then(|arguments| arguments.first().copied());
        let made = given_to(Intrinsic::Pairs).or_else(|| given_to(Intrinsic::Ipairs));
        let state = values.get(1).copied().or(made).unwrap_or(iterated);
        let state_type = self.at(&packs, 1);
        if !iterator.is_any() {
            iterator = self.need(iterated, &iterator, "iterate with");
        }
        let (mut rets, mut called) = (Vec::new(), Vec::new());
        for member in self.members(&iterator) {
            let Some(function) = self.called(iterated, &member, "iterate with") else {
                rets.push(Pack::repeating(self.any()));
                continue;
            };
            // Of a function that only a type describes, nothing says what else it does.
            if function.body().is_some() || self.suspends(&function, &mut HashSet::new()) {
                called.push(function.clone());
            }
            let is_generic = function.function().is_some_and(|function| !function.tparams.is_empty());
            let given = if is_generic && function.intrinsic() == Some(Intrinsic::Next) {
                let (key, val) = self.items_of(state, &state_type);
                Rc::new(vec![Pack::of(vec![key, val])])
            } else {
                let argument = Argument { node: state, ty: Some(state_type.clone()) };
                let mut arguments = if state_type.is_nil() { Vec::new() } else { vec![argument] };
                self.apply(iterated, &function, &mut arguments, None).0
            };
            // The loop calls it with its state and the last value.
            if let Some(body) = function.coroutine() {
                self.send(&body, &[state_type.clone(), self.at(&given, 0)]);
            }
            // A first value of nil ends the loop, so the body never sees those values.
            let goes_on: Vec<Pack> =
                given.iter().filter(|pack| !self.value_at(pack, 0).is_nil()).cloned().collect();
            rets.extend(if goes_on.is_empty() { given.to_vec() } else { goes_on });
        }
        let enter = || {
            for function in &called {
                self.after_call(Some(function), &[], false, &BTreeMap::new());
            }
            for (i, name) in names.iter().enumerate() {
                let t = self.at(&rets, i);
                let t = if i == 0 { self.non_nil(&t) } else { t };
                let binding = self.declared_by(*name);
                self.check_implicit(binding, &t, *name, Some(iterated));
                self.declare(binding, &t, true);
            }
            // `next` gives a key of its state, and what the state holds under that key.
            if iterator.intrinsic() == Some(Intrinsic::Next)
                && let Some(map) = self.place(state)
            {
                let key = self.root(self.declared_by(names[0]));
                self.know(self.place_of_item(map, key), self.at(&rets, 1));
            }
            None
        };
        self.run_loop(node, body, None, enter);
    }
}
