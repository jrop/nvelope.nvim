//! Finds what the code of a project can reach: from what its public modules return and what
//! its top-level code does, through each variable and field that the reached code reads. `nvl
//! check` reports the functions that it does not reach, and `shake` removes the statements that
//! it does not reach.
//!
//! A read of `M.name`, where `M` is always the same table, reaches that table's own field. Any
//! other read reaches the functions that its type names. When the type does not say which
//! function it gives, the read reaches every function with that name, so a gap in the types
//! hides an unused function instead of reporting a used one.
use super::definitions::{Definition, field_of};
use super::program::File;
use super::types::{BodyKey, ClassDecl, Fields, Intrinsic, Kind as TypeKind, Type};
use super::Checker;
use super::libraries::Libraries;
use crate::literal::Key;
use crate::parser::{BindingId, Kind, Lexer, Next, NodeId, Op, Tree, TokenKind, Visit};
use crate::transform::requires::Requires;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

/// What reading one field can give, as the flow recorded it.
#[derive(Clone, Default)]
pub struct FieldRead {
    /// The functions, by their bodies.
    bodies: BTreeSet<BodyKey>,
    /// Whether the type leaves open which function it is.
    is_loose: bool,
    /// Whether neither the table nor the field is known.
    is_blind: bool,
    /// For a computed key, the fields it can name whose type leaves open which function they
    /// hold.
    loose: BTreeSet<Vec<u8>>,
}

/// How the code uses a table.
#[derive(Clone, Copy, PartialEq)]
enum TableUse {
    /// Only as `M.name`.
    Exact,
    /// Also as a metatable or by its methods, which the types follow.
    Typed,
    /// A value of it goes where nothing follows it, such as to a function.
    Free,
}

/// A variable of the project, by the file that has it.
type Variable = (u32, BindingId);

/// Reads
impl Checker {
    fn add_read(&self, read: &mut FieldRead, t: &Type) {
        use TypeKind::*;
        for member in self.members(&self.force(t)) {
            let member = self.writable(&self.force(&member));
            match &member.kind {
                Intersection(parts) => parts.iter().for_each(|part| self.add_read(read, part)),
                Any | Function | Var { .. } => read.is_loose = true,
                Fn(_) => match member.body() {
                    Some(body) => {
                        read.bodies.insert(body.key());
                    }
                    None => read.is_loose = true,
                },
                _ => {}
            }
        }
    }

    fn change_read(&self, node: NodeId, change: impl FnOnce(&mut FieldRead)) {
        let file = self.current();
        let mut read = file.learned.reads.borrow_mut().remove(&node).unwrap_or_default();
        change(&mut read);
        file.learned.reads.borrow_mut().insert(node, read);
    }

    /// Records what the field that `node` reads can give.
    pub(super) fn record_read(&self, node: NodeId, t: &Type) {
        self.change_read(node, |read| self.add_read(read, t));
    }

    /// Records a read of the table `t` whose key only runs of the program know.
    pub(super) fn record_all(&self, node: NodeId, t: &Type) {
        self.change_read(node, |read| {
            for member in self.members(&self.force(t)) {
                let member = self.writable(&self.force(&member));
                read.is_blind |= match &member.kind {
                    TypeKind::Map(_, val) => val.is_any() || val.is_unknown(),
                    kind => matches!(kind, TypeKind::Any | TypeKind::Var { .. }),
                };
                for (name, field) in self.all_fields(&member) {
                    let mut one = FieldRead::default();
                    self.add_read(&mut one, &field.ty);
                    read.bodies.extend(one.bodies);
                    if let (true, Key::String(name)) = (one.is_loose, name) {
                        read.loose.insert(name);
                    }
                    read.is_loose |= one.is_loose;
                }
            }
        });
    }

    /// Every field that code gave a type or a comment declares.
    fn all_fields(&self, t: &Type) -> Fields {
        let mut out = self.fields(t).unwrap_or_default();
        let mut keep = |more: Fields| {
            for (name, field) in more {
                out.entry(name).or_insert(field);
            }
        };
        if let Some(meta) = t.shape().and_then(|shape| shape.meta.borrow().clone()) {
            keep(self.all_fields(&self.force(&meta)));
        }
        if let Some(class) = t.class() {
            keep(self.class_members(class));
            for parent in self.parents(t) {
                keep(self.all_fields(&parent));
            }
        }
        out
    }

    pub(super) fn extends(&self, class: &Type, ancestor: &ClassDecl) -> bool {
        self.parents(class).iter().any(|parent| {
            parent.class().is_some_and(|decl| decl.id == ancestor.id || self.extends(parent, ancestor))
        })
    }
}

/// A definition, with what the walk needs to know about it.
pub struct Reachable {
    pub definition: Definition,
    /// The class whose table holds the field.
    pub class: Option<Type>,
    /// Whether it is not meant for the project's users.
    is_hidden: bool,
}

impl Reachable {
    fn new(definition: Definition) -> Reachable {
        let file = &definition.file;
        let doc = file.doc_at(file.tree().span(definition.statement).line);
        let field = definition.field.as_ref();
        let class = field.and_then(|field| file.learned.info(field.table).class);
        let is_hidden =
            field.is_some_and(|field| field.name.starts_with(b"_")) || doc.is_some_and(|doc| doc.access.is_some());
        Reachable { class, is_hidden, definition }
    }

    fn table(&self) -> Option<Variable> {
        Some((self.definition.file.id, self.definition.field.as_ref()?.table))
    }

    pub fn body(&self) -> Option<BodyKey> {
        Some((self.definition.file.id, self.definition.field.as_ref()?.body?))
    }

    /// Whether Lua or a host uses the field without a read in the project.
    fn is_called_by_name(&self, libraries: &Libraries) -> bool {
        let Some(field) = &self.definition.field else { return false };
        field.name.starts_with(b"__") || libraries.calls(&self.definition.file.path, &field.name)
    }
}

/// Tables
#[derive(Default)]
struct Tables {
    /// The table that a variable always gives, by the variable that its own module declares.
    held_by: HashMap<Variable, Variable>,
    /// The same for a `require` call.
    loaded_by: HashMap<(u32, NodeId), Variable>,
    uses: HashMap<Variable, TableUse>,
}

impl Tables {
    fn note(&mut self, table: Variable, how: TableUse) {
        if how != TableUse::Exact && self.uses.get(&table) != Some(&TableUse::Free) {
            self.uses.insert(table, how);
        }
    }

    fn is_exact(&self, table: Option<Variable>) -> bool {
        table.is_some_and(|table| self.uses.get(&table) == Some(&TableUse::Exact))
    }
}

/// The nodes of a source that use a table without letting go of it, by how.
fn followed_uses(file: &File) -> HashMap<NodeId, TableUse> {
    let tree = file.tree();
    let mut out = HashMap::new();
    out.extend(returned_value(tree).map(|value| (value, TableUse::Exact)));
    for node in &tree.nodes {
        match &node.kind {
            Kind::Index { left, op: Op::Colon | Op::NavColon, .. } => {
                out.insert(*left, TableUse::Typed);
            }
            Kind::Index { left, op, right, .. } => {
                if op.names_field() || matches!(tree.kind(*right), Kind::String { .. }) {
                    out.insert(*left, TableUse::Exact);
                }
            }
            Kind::Call { left, arguments, .. } => {
                let sets_meta = file.learned.intrinsic(*left) == Some(Intrinsic::Setmetatable);
                if let (true, Some(meta)) = (sets_meta, arguments.items.get(1)) {
                    out.insert(*meta, TableUse::Typed);
                }
            }
            Kind::Assign { targets, values, .. } => {
                let ([target], Some(value)) = (&targets.items[..], values.items.first()) else { continue };
                if let Kind::Index { op: Op::Dot, right, .. } = tree.kind(*target)
                    && tree.node_text(*right) == b"__index"
                {
                    out.insert(*value, TableUse::Typed);
                }
            }
            Kind::NamedField { key, value, .. } if tree.node_text(*key) == b"__index" => {
                out.insert(*value, TableUse::Typed);
            }
            _ => {}
        }
    }
    out
}

/// The one value that a source returns at its end.
fn returned_value(tree: &Tree) -> Option<NodeId> {
    match tree.kind(*tree.statements(tree.body()).last()?) {
        Kind::Return { values, .. } if values.items.len() == 1 => Some(values.items[0]),
        _ => None,
    }
}

impl Checker {
    /// Whether users of the project can load the file, so that what it returns is for them.
    fn is_public(&self, file: &File, removes: bool) -> bool {
        let Some(module) = self.below_root(&file.path).strip_prefix("lua/") else { return false };
        let parts: Vec<&str> = module.split('/').collect();
        if removes {
            return matches!(parts[..], [_] | [_, "init.lua"]);
        }
        !parts.iter().any(|part| part.starts_with('_'))
    }

    /// `made` holds the variables that always hold a table made where they are declared.
    fn find_tables(&self, own: &[Rc<File>], made: &HashSet<Variable>, removes: bool) -> Tables {
        let mut out = Tables::default();
        for table in made {
            out.held_by.insert(*table, *table);
            out.uses.insert(*table, TableUse::Exact);
        }
        let mut returned: BTreeMap<&str, Variable> = BTreeMap::new();
        let mut imported: HashSet<Variable> = HashSet::new();
        for file in own {
            let binding = returned_value(file.tree()).and_then(|value| file.source.names.binding_of(value));
            let table = binding.map(|binding| (file.id, binding)).filter(|table| made.contains(table));
            returned.extend(table.map(|table| (&*file.path, table)));
            imported.extend(table.filter(|_| self.is_public(file, removes)));
        }
        let mut loads_any = false;
        for file in own {
            let tree = file.tree();
            let mut uses = followed_uses(file);
            let mut loads: HashMap<NodeId, Variable> = HashMap::new();
            for (node, load) in Requires::new(tree).calls {
                loads_any |= load.module.is_none();
                let path = load.module.and_then(|module| self.find_module(&module));
                let Some(table) = path.and_then(|path| returned.get(&*path).copied()) else { continue };
                imported.insert(table);
                if load.passed.is_some() {
                    out.note(table, TableUse::Free);
                }
                loads.insert(node, table);
                out.loaded_by.insert((file.id, node), table);
            }
            let names = &file.source.names;
            for node in &tree.nodes {
                let Kind::Local { names: declared, values, .. } = &node.kind else { continue };
                for (name, value) in declared.items.iter().zip(&values.items) {
                    let Some(table) = loads.get(value) else { continue };
                    let binding = names.binding_of(*name).expect("a declaration makes a variable");
                    if names.variable(binding).writes.is_empty() {
                        out.held_by.insert((file.id, binding), *table);
                        uses.insert(*value, TableUse::Exact);
                    }
                }
            }
            let how = |node: NodeId| uses.get(&node).copied().unwrap_or(TableUse::Free);
            for i in 0..tree.nodes.len() {
                let node = NodeId(i as u32);
                let Some(binding) = names.binding_of(node) else { continue };
                if names.variable(binding).declaration == Some(node) {
                    continue;
                }
                if let Some(table) = out.held_by.get(&(file.id, binding)).copied() {
                    out.note(table, how(node));
                }
            }
            for (node, table) in loads {
                out.note(table, how(node));
            }
        }
        for table in returned.into_values() {
            if loads_any || !imported.contains(&table) {
                out.uses.insert(table, TableUse::Free);
            }
        }
        out
    }
}

/// The definitions of a project, by each way that code can name one.
struct Index {
    list: Vec<Reachable>,
    by_statement: HashMap<(u32, NodeId), usize>,
    /// Those of functions in a field.
    by_body: HashMap<BodyKey, usize>,
    by_name: HashMap<Vec<u8>, Vec<usize>>,
    by_variable: HashMap<Variable, Vec<usize>>,
    tables: Tables,
}

impl Index {
    fn new(list: Vec<Reachable>, tables: Tables) -> Index {
        let mut out = Index {
            by_statement: HashMap::new(),
            by_body: HashMap::new(),
            by_name: HashMap::new(),
            by_variable: HashMap::new(),
            tables,
            list,
        };
        for (i, reachable) in out.list.iter().enumerate() {
            let definition = &reachable.definition;
            out.by_statement.insert((definition.file.id, definition.statement), i);
            out.by_body.extend(reachable.body().map(|body| (body, i)));
            if let Some(field) = &definition.field {
                out.by_name.entry(field.name.clone()).or_default().push(i);
            }
            for binding in &definition.bindings {
                out.by_variable.entry((definition.file.id, *binding)).or_default().push(i);
            }
        }
        out
    }

    fn named(&self, name: &[u8]) -> &[usize] {
        self.by_name.get(name).map(|list| &list[..]).unwrap_or_default()
    }
}

/// The fields that code in a string reads. Neovim runs such code later, as in
/// `<cmd>lua require('demo').run()<cr>`. A string holds code when it calls `require` with a
/// string.
fn names_in_code(text: &[u8]) -> Vec<Vec<u8>> {
    let mut lexer = Lexer::new(text);
    let mut tokens = Vec::new();
    while lexer.peek().kind != TokenKind::Eof {
        tokens.push(lexer.next());
    }
    let kind_at = |i: Option<usize>| tokens.get(i?).map(|token| token.kind);
    let (mut names, mut is_code) = (Vec::new(), false);
    for (i, token) in tokens.iter().enumerate().filter(|(_, token)| token.kind == TokenKind::Name) {
        let name = &text[token.span.range()];
        if name == b"require" {
            let next = kind_at(Some(i + 1));
            let argument = if next == Some(TokenKind::LParen) { kind_at(Some(i + 2)) } else { next };
            is_code |= matches!(argument, Some(TokenKind::String | TokenKind::LongString));
        }
        if matches!(kind_at(i.checked_sub(1)), Some(TokenKind::Dot | TokenKind::Colon)) {
            names.push(name.to_vec());
        }
    }
    if is_code { names } else { Vec::new() }
}

/// The walk
impl Checker {
    /// The definitions that a read can give through its type. `read` is None when the flow
    /// never reached the read, and `name` is the field's name, when the code writes it out.
    fn given_by(&self, read: Option<&FieldRead>, name: Option<&[u8]>, index: &Index, out: &mut Vec<usize>) {
        let gives = |body: Option<BodyKey>| {
            read.is_some_and(|read| body.is_some_and(|body| read.bodies.contains(&body)))
        };
        let bodies = read.into_iter().flat_map(|read| &read.bodies);
        out.extend(bodies.filter_map(|body| index.by_body.get(body)));
        let named = name.map(|name| index.named(name)).unwrap_or_default();
        for i in named {
            let definition = &index.list[*i];
            let inherits = definition.class.as_ref().is_some_and(|class| {
                named.iter().map(|other| &index.list[*other]).any(|other| {
                    let ancestor = other.class.as_ref().and_then(Type::class);
                    gives(other.body()) && ancestor.is_some_and(|ancestor| self.extends(class, ancestor))
                })
            });
            let is_loose = read.is_none_or(|read| read.is_loose) || definition.body().is_none();
            if inherits || is_loose && !index.tables.is_exact(definition.table()) {
                out.push(*i);
            }
        }
    }

    /// What one top-level statement can reach, and whether it reads any field of a table that
    /// it does not know.
    fn reached_by(&self, statement: NodeId, file: &File, index: &Index) -> (Vec<usize>, bool) {
        let (tree, names) = (file.tree(), &file.source.names);
        let reads = file.learned.reads.borrow();
        let (mut out, mut is_blind) = (Vec::new(), false);
        let mut assigned: HashSet<NodeId> = HashSet::new();
        tree.visit(statement, |visit, node, _| {
            if visit == Visit::Leave {
                return Next::Go;
            }
            match tree.kind(node) {
                Kind::FunctionStatement { target, .. } => {
                    assigned.insert(*target);
                }
                Kind::Assign { targets, .. } => assigned.extend(&targets.items),
                Kind::Name { .. } => {
                    let variable = names.binding_of(node).map(|binding| (file.id, binding));
                    out.extend(variable.and_then(|variable| index.by_variable.get(&variable)).into_iter().flatten());
                }
                Kind::String { .. } => {
                    for name in names_in_code(&tree.string_value(node).unwrap_or_default()) {
                        out.extend(index.named(&name));
                    }
                }
                Kind::Index { .. } | Kind::Call { .. } if !assigned.contains(&node) => {
                    let read = reads.get(&node);
                    let Some((base, name)) = field_of(tree, node) else {
                        let is_computed = matches!(tree.kind(node), Kind::Index { .. });
                        is_blind |= read.map_or(is_computed, |read| read.is_blind);
                        if read.is_some() {
                            self.given_by(read, None, index, &mut out);
                        }
                        for name in read.into_iter().flat_map(|read| &read.loose) {
                            self.given_by(read, Some(name), index, &mut out);
                        }
                        return Next::Go;
                    };
                    let variable = names.binding_of(base).map(|binding| (file.id, binding));
                    let tables = &index.tables;
                    let held = variable.and_then(|variable| tables.held_by.get(&variable));
                    let table = tables.loaded_by.get(&(file.id, base)).or(held).copied();
                    if table.is_some() {
                        let fields = index.named(&name).iter();
                        out.extend(fields.filter(|i| index.list[**i].table() == table));
                    }
                    if !tables.is_exact(table) {
                        self.given_by(read, Some(&name), index, &mut out);
                    }
                }
                _ => {}
            }
            Next::Go
        });
        (out, is_blind)
    }

    /// The functions that users of the project can reach from what its public modules return:
    /// fields, methods, and those of each type that these give or take.
    fn public(&self, files: &[&Rc<File>], index: &Index) -> Vec<usize> {
        let mut found = Vec::new();
        // The arguments of a generic type that names itself can grow without end, so a named
        // type counts once.
        let mut seen: HashSet<(bool, u32)> = HashSet::new();
        for file in files {
            let Some(exported) = file.learned.exports.borrow().clone() else { continue };
            self.work_on(file, || {
                let tree = file.tree();
                tree.statements(tree.body()).last().into_iter().for_each(|end| self.reach(file, tree.span(*end)));
                self.add_public(exported, index, &mut seen, &mut found);
            });
        }
        found
    }

    fn add_public(&self, exported: Type, index: &Index, seen: &mut HashSet<(bool, u32)>, found: &mut Vec<usize>) {
        let mut pending = vec![exported];
        while let Some(given) = pending.pop() {
            self.count_work();
            let given = self.writable(&given);
            let t = self.writable(&self.force(&given));
            let key = match (&given.kind, &t.kind) {
                (TypeKind::Ref(decl, _), _) => (true, decl.id),
                (_, TypeKind::Class(decl, _)) => (true, decl.id),
                _ => (false, t.id),
            };
            if !seen.insert(key) {
                continue;
            }
            if let TypeKind::Ref(_, args) = &given.kind {
                pending.extend(args.iter().cloned());
            }
            match &t.kind {
                TypeKind::Fn(_) => {
                    found.extend(t.body().and_then(|body| index.by_body.get(&body.key())));
                    let params = t.function().expect("the type is a function").params.clone();
                    pending.extend(params.into_iter().filter_map(|param| param.ty));
                    for pack in self.returns(&t).iter() {
                        pending.extend(pack.items.iter().chain(&pack.rest).cloned());
                    }
                }
                TypeKind::Shape(_) | TypeKind::Class(..) => {
                    self.add_public_fields(&t, index, &mut pending, found);
                    if let TypeKind::Class(_, args) = &t.kind {
                        pending.extend(args.iter().cloned());
                    }
                    pending.extend(t.shape().and_then(|shape| shape.call.borrow().clone()));
                }
                TypeKind::Tuple(pack) => pending.extend(pack.items.iter().chain(&pack.rest).cloned()),
                TypeKind::Union(members) | TypeKind::Intersection(members) => pending.extend(members.iter().cloned()),
                TypeKind::Array(item) => pending.push(item.clone()),
                TypeKind::Map(_, val) | TypeKind::Mapped { val, .. } => pending.push(val.clone()),
                _ => {}
            }
        }
    }

    fn add_public_fields(&self, t: &Type, index: &Index, pending: &mut Vec<Type>, found: &mut Vec<usize>) {
        for (name, field) in self.all_fields(t) {
            let body = field.ty.body();
            let definition = body.as_ref().and_then(|body| index.by_body.get(&body.key()));
            let is_hidden = definition.is_some_and(|i| index.list[*i].is_hidden)
                || matches!(&name, Key::String(name) if name.starts_with(b"_"));
            if is_hidden {
                continue;
            }
            pending.push(field.ty);
            // Neither a comment that declares the field nor a plain value names the statement
            // that sets it.
            if let (None, Key::String(name)) = (body, &name) {
                found.extend(index.named(name));
            }
        }
        pending.extend(self.index_of(t).into_iter().map(|entry| entry.val));
    }

    /// The definitions in `own` that nothing reaches, and those that users of the project can
    /// reach. `removes` says whether the caller removes what is not reached. Then a table that
    /// nothing follows keeps every field. Only the entry modules are public then, because a copy
    /// of the project is for the code that vendors it, and not for users who load any module.
    pub(super) fn unreached(&self, own: &[Rc<File>], removes: bool) -> (Vec<Rc<Reachable>>, Vec<Rc<Reachable>>) {
        let own: Vec<Rc<File>> = own.iter().filter(|file| file.is_own && file.tree().errors.is_empty()).cloned().collect();
        let (mut list, mut made) = (Vec::new(), HashSet::new());
        for file in &own {
            let (definitions, tables) = self.find_definitions(file);
            made.extend(tables.into_iter().map(|binding| (file.id, binding)));
            list.extend(definitions.into_iter().map(Reachable::new));
        }
        let index = Index::new(list, self.find_tables(&own, &made, removes));

        let (mut pending, mut is_blind) = (Vec::new(), false);
        let mut inside: HashMap<usize, Vec<usize>> = HashMap::new();
        for file in &own {
            for statement in file.tree().statements(file.tree().body()) {
                let (reached, reads_any) = self.reached_by(*statement, file, &index);
                is_blind |= reads_any;
                match index.by_statement.get(&(file.id, *statement)) {
                    Some(definition) => {
                        inside.insert(*definition, reached);
                    }
                    None => pending.extend(reached),
                }
            }
        }
        // Whether a walk that does not reach the definition proves that it is unused.
        let is_provable = |reachable: &Reachable| {
            let Some(field) = &reachable.definition.field else { return true };
            let how = reachable.table().and_then(|table| index.tables.uses.get(&table));
            if how == Some(&TableUse::Exact) {
                return true;
            }
            let is_followed = reachable.definition.file.learned.followed.borrow().contains(&field.target);
            field.body.is_some() && is_followed && (!removes || how == Some(&TableUse::Typed) && !is_blind)
        };
        let is_kept = |reachable: &Reachable| !is_provable(reachable) || reachable.is_called_by_name(&self.libraries);
        pending.extend((0..index.list.len()).filter(|i| is_kept(&index.list[*i])));

        let public: Vec<&Rc<File>> = own.iter().filter(|file| self.is_public(file, removes)).collect();
        let exported = self.public(&public, &index);
        pending.extend(&exported);

        let mut used = vec![false; index.list.len()];
        while let Some(definition) = pending.pop() {
            if !std::mem::replace(&mut used[definition], true) {
                pending.extend(inside.get(&definition).into_iter().flatten());
            }
        }
        let list: Vec<Rc<Reachable>> = index.list.into_iter().map(Rc::new).collect();
        let unreached = list.iter().zip(&used).filter(|(_, is_used)| !**is_used);
        (
            unreached.map(|(definition, _)| definition.clone()).collect(),
            exported.into_iter().map(|i| list[i].clone()).collect(),
        )
    }
}
