//! Everything that a check can look up. Sources are parsed when something in them is asked for,
//! because the sources of a host are far larger than what one project uses of them.
use super::disable::{self, Disable};
use super::finding::Finding;
use super::flow::{ClassCode, Env, Learned};
use super::globals::{self, GlobalWrite, Standard};
use super::names::{Names, Usage};
use super::relate::Subst;
use super::signals::{Query, Signal, Stamp, Value};
use super::types::{
    AliasDecl, Behavior, Body, ClassDecl, Closure, Entry, Expansion, Field, Fields, Function, Intrinsic,
    Kind as TypeKind, Pack, Param, Type, Vars, ids,
};
use super::{Checker, lint};
use crate::literal::Key;
use crate::parser::{Constant, Kind, Next, NodeId, Span, Tree, Visit, parse};
use crate::types::docs::{Access, Block, Doc, DocClass, DocReturn, SourceDocs, only_declares};
use crate::types::syntax::{self, FieldKey, Literal, TypeKind as Written, TypeParam};
use crate::builtin::{self, Builtin};
use crate::{Error, Result, files, in_parallel};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

pub use super::globals::GlobalWrites;

/// A source as the parser reads it. Nothing in it changes.
pub struct Source {
    pub tree: Tree,
    pub names: Names,
    pub usage: Usage,
    /// What the code rules report, for an own file.
    pub lint: Vec<Finding>,
}

impl Source {
    /// Reads the text of a file. The code rules, for an own file, need to know the globals.
    fn new(path: &str, text: &[u8], rules: Option<&Standard>) -> Source {
        let tree = parse(text);
        let names = Names::new(&tree);
        let usage = Usage::new(&tree, &names);
        let rules = rules.filter(|_| tree.errors.is_empty());
        let lint = rules.map(|standard| lint::code(path, &tree, &names, standard)).unwrap_or_default();
        Source { tree, names, usage, lint }
    }
}

/// What a text says on its own. Nothing else has a part in it, so any thread can read it.
pub(super) struct ReadAhead {
    text: Arc<[u8]>,
    docs: Arc<SourceDocs>,
    /// For an own file. Of the others, a check uses only a few.
    source: Option<Rc<Source>>,
}

/// A source and what the check learned about it. It is made anew when its text changes, or
/// something that it used.
pub struct File {
    pub id: u32,
    /// The number that the places in its variables have.
    pub place_number: u32,
    /// The signal that holds it.
    pub signal: Rc<Signal>,
    pub path: String,
    pub is_own: bool,
    pub is_definition: bool,
    pub source: Rc<Source>,
    pub docs: Arc<SourceDocs>,
    pub disables: Vec<Disable>,
    /// Whether the project ships the file. The other own files, such as specs, are about the
    /// project itself.
    pub is_shipped: bool,
    /// Whether other plugins can vendor the file.
    pub is_vendorable: bool,
    pub learned: Learned,
}

impl File {
    pub fn tree(&self) -> &Tree {
        &self.source.tree
    }

    pub fn text(&self, node: NodeId) -> String {
        String::from_utf8_lossy(self.tree().node_text(node)).into_owned()
    }

    /// The annotation block about the statement that starts on `line`.
    pub fn doc_at(&self, line: u32) -> Option<&Doc> {
        Some(self.docs.doc(self.docs.before(line)?))
    }

    /// The annotations above a statement. Those above `if done then return x end` are about the
    /// `if`, not about the `return` on its line.
    pub fn doc_above(&self, statement: Span) -> Option<&Doc> {
        let line_start = (statement.start + 1 - statement.column) as usize;
        self.is_blank(line_start..statement.start as usize).then(|| self.doc_at(statement.line))?
    }

    /// The annotations after a statement that ends its line.
    pub fn trailing_doc(&self, statement: Span) -> Option<&Doc> {
        let block = self.docs.trailing(statement.end_line)?;
        let comment = self.docs.comments[self.docs.blocks[block].comments.start].span.start as usize;
        let after = statement.end as usize;
        (comment >= after && self.is_blank(after..comment)).then(|| self.docs.doc(block))
    }

    fn is_blank(&self, place: Range<usize>) -> bool {
        self.tree().source[place].iter().all(|byte| byte.is_ascii_whitespace() || matches!(byte, b';' | b','))
    }
}

/// The project's own sources.
#[derive(PartialEq)]
pub struct Own {
    pub paths: Vec<String>,
    is_own: HashSet<String>,
}

impl Own {
    pub fn has(&self, path: &str) -> bool {
        self.is_own.contains(path)
    }
}

/// What a source declares, which decides who has to read it.
#[derive(PartialEq, Default)]
pub struct Declares {
    types: Vec<String>,
    /// The classes that another class extends, each with that class.
    extended: Vec<(String, String)>,
    /// The global paths that it may define.
    paths: Vec<String>,
}

/// What every source declares.
#[derive(Default)]
pub struct Catalog {
    /// The sources that declare a type.
    names: BTreeMap<String, Rc<Vec<String>>>,
    /// The sources that may define a global path.
    paths: BTreeMap<String, Rc<Vec<String>>>,
    /// The paths one level below a global path that a source may define.
    children: BTreeMap<String, Rc<Vec<String>>>,
    /// The classes that extend a class.
    extended: BTreeMap<String, Rc<Vec<String>>>,
}

fn add(map: &mut BTreeMap<String, Rc<Vec<String>>>, key: &str, path: &str) {
    let list = Rc::make_mut(map.entry(key.to_string()).or_default());
    if list.last().is_none_or(|last| last != path) {
        list.push(path.to_string());
    }
}

/// The blocks of a source that declare one type.
pub struct Declaration {
    /// The annotations of the source, as they were when this declaration last changed.
    pub docs: Arc<SourceDocs>,
    pub blocks: Vec<usize>,
    pub text: Vec<u8>,
}

/// What a name stands for: a class, an alias, or nothing.
#[derive(Default)]
pub struct Declared {
    pub class: RefCell<Option<Rc<ClassDecl>>>,
    pub alias: RefCell<Option<Rc<AliasDecl>>>,
}

#[derive(Default)]
pub struct Global {
    ty: RefCell<Option<Type>>,
    /// What the tags of a definition without a type say.
    behavior: RefCell<Option<Rc<Behavior>>>,
    /// The source whose definition gives the type, and who that definition says may use it.
    typed_by: RefCell<Option<(String, Option<Access>)>>,
}

pub fn key_of(literal: &Literal) -> Key {
    match literal {
        Literal::String(text) => Key::String(text.clone()),
        Literal::Number(value) => Key::Number(*value),
        Literal::Boolean(value) => Key::Boolean(*value),
    }
}

/// The value of a literal, when it can be a key of a table.
pub fn constant(tree: &Tree, node: NodeId) -> Option<Key> {
    match tree.constant(node)? {
        Constant::Nil => None,
        Constant::Boolean(value) => Some(Key::Boolean(value)),
        Constant::Number(value) => Some(Key::Number(value)),
        Constant::String(text) => Some(Key::String(text)),
    }
}

/// Values that signals compute from others.
impl Checker {
    /// Remembers why a source cannot be read, which ends the check.
    fn or_fail<T: Default>(&self, result: crate::Result<T>) -> T {
        result.unwrap_or_else(|error| {
            self.failure.borrow_mut().get_or_insert(error);
            T::default()
        })
    }

    pub(super) fn stamp(&self, path: &str) -> Stamp {
        if let Some(held) = self.held(path) {
            return Stamp::Held(held);
        }
        let Ok(data) = std::fs::metadata(path) else { return Stamp::Missing };
        data.modified().map_or(Stamp::Missing, |time| Stamp::Disk(time, data.len()))
    }

    fn held(&self, path: &str) -> Option<Arc<[u8]>> {
        let held = self.buffers.borrow().get(path).cloned();
        held.or_else(|| self.libraries.standard.source(path).map(|source| source.text.clone()))
    }

    pub(super) fn compute(&self, signal: &Rc<Signal>) -> Value {
        let key = &*signal.key;
        let entry = |of: fn(&Catalog) -> &BTreeMap<String, Rc<Vec<String>>>| {
            Value::List(of(&self.catalog()).get(key).cloned().unwrap_or_default())
        };
        let parts = || key.split_once('\n').expect("the key is a path and a name");
        match signal.query {
            Query::Text => Value::Text(self.held(key).or_else(|| {
                self.or_fail(files::read(Path::new(key))).map(Arc::from)
            })),
            Query::Exists => {
                Value::Truth(self.buffers.borrow().contains_key(key) || Path::new(key).exists())
            }
            Query::Listing => Value::List(Rc::new(self.list_sources(key))),
            Query::Own => {
                let paths = self.find_own();
                Value::Own(Rc::new(Own { is_own: paths.iter().cloned().collect(), paths }))
            }
            Query::IsVendorable => Value::Truth(self.libraries.is_vendorable(&self.root)),
            Query::Docs => Value::Docs(self.read_docs(key)),
            Query::Index => Value::Index(Rc::new(self.index(key))),
            Query::Catalog => Value::Catalog(Rc::new(self.make_catalog())),
            Query::Names => entry(|catalog| &catalog.names),
            Query::Paths => entry(|catalog| &catalog.paths),
            Query::Children => entry(|catalog| &catalog.children),
            Query::Extended => entry(|catalog| &catalog.extended),
            Query::IsOwn => Value::Truth(self.own().has(key) && !self.is_definition(key)),
            // Whoever loads a module of a bundle runs all of it, so there each file is code.
            Query::IsDefinition => {
                Value::Truth(!self.is_sealed && self.own().has(key) && only_declares(&self.text(key)))
            }
            Query::Source => Value::Source(self.read_source(key)),
            Query::GlobalWrites => {
                let source = self.source(key);
                Value::GlobalWrites(Rc::new(globals::global_writes(&source.tree, &source.names)))
            }
            Query::HasMembers => Value::Truth(self.find_members(key)),
            Query::Declaration => {
                let (path, name) = parts();
                Value::Declaration(Rc::new(self.find_declaration(path, name)))
            }
            Query::Enumeration => {
                let (path, name) = parts();
                Value::Type(Some(self.enumeration(path, name)))
            }
            Query::Declared => Value::Declared(self.read_declared(key, signal)),
            Query::Global => Value::Global(self.find_global(key, signal)),
            Query::Module => Value::Type(self.load_module(key)),
            Query::File => Value::File(Rc::new(self.make_file(key, signal))),
        }
    }

    fn get_truth(&self, query: Query, key: &str) -> bool {
        matches!(self.get(query, key), Value::Truth(true))
    }

    /// Whether a file of the project only describes code that is somewhere else.
    fn is_definition(&self, path: &str) -> bool {
        self.get_truth(Query::IsDefinition, path)
    }

    /// The entry of a list in the catalog.
    pub(super) fn listed(&self, query: Query, key: &str) -> Rc<Vec<String>> {
        match self.get(query, key) {
            Value::List(list) => list,
            _ => unreachable!("{query:?} is a list"),
        }
    }

    fn catalog(&self) -> Rc<Catalog> {
        match self.get(Query::Catalog, "") {
            Value::Catalog(catalog) => catalog,
            _ => unreachable!("the catalog is one"),
        }
    }

    pub(super) fn own(&self) -> Rc<Own> {
        match self.get(Query::Own, "") {
            Value::Own(own) => own,
            _ => unreachable!("own files are a list"),
        }
    }

    /// The text of a source, which is empty when it has just gone away.
    pub(super) fn text(&self, path: &str) -> Arc<[u8]> {
        match self.get(Query::Text, path) {
            Value::Text(text) => text.unwrap_or_default(),
            _ => unreachable!("a text is one"),
        }
    }

    pub(super) fn docs(&self, path: &str) -> Arc<SourceDocs> {
        match self.get(Query::Docs, path) {
            Value::Docs(docs) => docs,
            _ => unreachable!("docs are docs"),
        }
    }

    pub(super) fn source(&self, path: &str) -> Rc<Source> {
        match self.get(Query::Source, path) {
            Value::Source(source) => source,
            _ => unreachable!("a source is one"),
        }
    }

    pub(super) fn file(&self, path: &str) -> Rc<File> {
        match self.get(Query::File, path) {
            Value::File(file) => file,
            _ => unreachable!("a file is one"),
        }
    }

    pub(super) fn global_writes(&self, path: &str) -> Rc<GlobalWrites> {
        match self.get(Query::GlobalWrites, path) {
            Value::GlobalWrites(writes) => writes,
            _ => unreachable!("global writes are global writes"),
        }
    }

    /// What `name` stands for.
    pub(super) fn declarations(&self, name: &str) -> Rc<Declared> {
        match self.get(Query::Declared, name) {
            Value::Declared(declared) => declared,
            _ => unreachable!("a declared type is one"),
        }
    }

    /// The comments of a source that declare `name`.
    pub(super) fn declaration(&self, path: &str, name: &str) -> Rc<Declaration> {
        match self.get(Query::Declaration, &format!("{path}\n{name}")) {
            Value::Declaration(declaration) => declaration,
            _ => unreachable!("a declaration is one"),
        }
    }

    fn global_entry(&self, path: &str) -> Rc<Global> {
        match self.get(Query::Global, path) {
            Value::Global(global) => global,
            _ => unreachable!("a global is one"),
        }
    }

    fn list_sources(&self, dir: &str) -> Vec<String> {
        let below = format!("{dir}/");
        let mut found: BTreeSet<String> =
            self.buffers.borrow().keys().filter(|path| path.starts_with(&below)).cloned().collect();
        if dir != self.root || !self.is_sealed {
            let root = Path::new(dir);
            let paths = self.or_fail(files::lua_files(root, |folder| files::can_hold_sources(root, folder)));
            found.extend(paths.into_iter().map(|path| below.clone() + &path));
        }
        found.into_iter().collect()
    }

    fn find_own(&self) -> Vec<String> {
        if self.is_sealed {
            return self.buffers.borrow().keys().cloned().collect::<BTreeSet<_>>().into_iter().collect();
        }
        let root = Path::new(&self.root);
        let own = self.or_fail(files::own_lua(root));
        let buffers = self.buffers.borrow();
        let unsaved = buffers.keys().filter(|path| {
            files::is_own_lua(root, self.below_root(path)) && !Path::new(path).exists()
        });
        let own = own.into_iter().map(|path| format!("{}/{path}", self.root)).chain(unsaved.cloned());
        let own = own.filter(|path| !self.libraries.has_file(path));
        // The checker holds a Markdown file only as the block of it that it checks.
        let examples = buffers.keys().filter(|path| path.ends_with(".md")).cloned();
        own.chain(examples).collect()
    }

    fn index(&self, path: &str) -> Declares {
        let docs = self.docs(path);
        let mut out = Declares::default();
        for declared in docs.declarations() {
            for parent in &declared.parents {
                parent.each(&mut |node| {
                    if let Written::Name { name, .. } = &node.kind {
                        out.extended.push((name.clone(), declared.name.clone()));
                    }
                });
            }
            out.types.push(declared.name);
        }
        if let Some(source) = self.libraries.standard.source(path) {
            out.paths.clone_from(&source.globals);
        } else if self.libraries.has_source(path) {
            let names = docs.definable.iter().map(|name| String::from_utf8_lossy(name).into_owned());
            out.paths = names.filter(|name| self.libraries.standard.is_library(name)).collect();
        } else if self.is_definition(path) {
            out.paths = self.global_writes(path).keys().cloned().collect();
        }
        out.paths.sort();
        out
    }

    fn make_catalog(&self) -> Catalog {
        let mut out = Catalog::default();
        let mut paths: Vec<String> = self.libraries.standard.sources.iter().map(|source| source.path.clone()).collect();
        for dir in self.source_folders() {
            let listed = self.listed(Query::Listing, dir);
            paths.extend(listed.iter().filter(|path| self.libraries.standard.source(path).is_none()).cloned());
        }
        // The first source that gives something a type decides, and a library comes before the
        // definitions of the project.
        paths.sort_by_key(|path| self.is_definition(path));
        for path in &paths {
            let Value::Index(index) = self.get(Query::Index, path) else { unreachable!("an index is one") };
            index.types.iter().for_each(|name| add(&mut out.names, name, path));
            index.extended.iter().for_each(|(parent, child)| add(&mut out.extended, parent, child));
            for name in &index.paths {
                add(&mut out.paths, name, path);
                let mut name = &**name;
                while let Some((parent, _)) = name.rsplit_once('.') {
                    add(&mut out.children, parent, name);
                    name = parent;
                }
            }
        }
        out
    }

    /// The folders whose Lua files a check can look something up in.
    fn source_folders(&self) -> impl Iterator<Item = &String> {
        std::iter::once(&self.root).chain(&self.libraries.sources).chain(&self.libraries.plugins)
    }

    /// Reads every source that the check is going to need, on all cores.
    pub(super) fn read_ahead(&self) -> Result<()> {
        let own = self.own();
        let listed: Vec<_> = self.source_folders().map(|dir| self.listed(Query::Listing, dir)).collect();
        let standard = &self.libraries.standard;
        let paths: BTreeSet<&String> = listed.iter().flat_map(|paths| paths.iter()).chain(&own.paths).collect();
        let texts: Vec<_> = paths.iter().map(|path| (*path, self.text(path), self.get_truth(Query::IsOwn, path))).collect();
        let read = in_parallel(&texts, |(path, text, is_own)| {
            let source = is_own.then(|| Source::new(path, text, Some(standard)));
            Ok((SourceDocs::new(text.clone()), source))
        })?;
        *self.ahead.borrow_mut() = std::iter::zip(texts, read)
            .map(|((path, text, _), (docs, source))| {
                (path.clone(), ReadAhead { text, docs: Arc::new(docs), source: source.map(Rc::new) })
            })
            .collect();
        Ok(())
    }

    /// What was read ahead of a file, if it still has that text.
    fn ahead<T>(&self, path: &str, pick: impl FnOnce(&ReadAhead) -> Option<T>) -> Option<T> {
        let text = self.text(path);
        self.ahead.borrow().get(path).filter(|ahead| Arc::ptr_eq(&ahead.text, &text)).and_then(pick)
    }

    fn read_docs(&self, path: &str) -> Arc<SourceDocs> {
        let ahead = self.ahead(path, |ahead| Some(ahead.docs.clone()));
        ahead.unwrap_or_else(|| Arc::new(SourceDocs::new(self.text(path))))
    }

    fn read_source(&self, path: &str) -> Rc<Source> {
        let has_rules = self.get_truth(Query::IsOwn, path);
        let ahead = self.ahead(path, |ahead| ahead.source.clone()).filter(|_| has_rules);
        ahead.unwrap_or_else(|| {
            let rules = has_rules.then_some(&self.libraries.standard);
            Rc::new(Source::new(path, &self.text(path), rules))
        })
    }

    fn make_file(&self, path: &str, signal: &Rc<Signal>) -> File {
        let is_own = self.get_truth(Query::IsOwn, path);
        let is_definition = self.is_definition(path);
        let (docs, source) = (self.docs(path), self.source(path));
        let is_shipped = is_own && path.starts_with(&format!("{}/lua/", self.root));
        File {
            id: self.new_id(),
            place_number: self.places.borrow_mut().file_number(path),
            signal: signal.clone(),
            path: path.to_string(),
            is_own,
            is_definition,
            disables: if is_own || is_definition { disable::read(&docs.source, &docs.comments) } else { Vec::new() },
            is_shipped,
            is_vendorable: is_shipped && self.get_truth(Query::IsVendorable, ""),
            source,
            docs,
            learned: Learned::default(),
        }
    }
}

/// Declared types
impl Checker {
    /// The type parameters that a comment declares, and every type parameter in scope there.
    pub(super) fn type_vars(&self, params: &[TypeParam], outer: Option<&Vars>) -> (Vec<Type>, Vars) {
        let mut vars = outer.map(|outer| (**outer).clone()).unwrap_or_default();
        let list: Vec<Type> = params.iter().map(|param| self.new_var(&param.name, param.variadic)).collect();
        vars.extend(params.iter().map(|param| param.name.clone()).zip(list.iter().cloned()));
        let vars = Rc::new(vars);
        for (param, var) in params.iter().zip(&list) {
            if let (Some(written), TypeKind::Var { bound, .. }) = (&param.bound, &var.kind) {
                let read = self.resolve(written, &vars);
                *bound.borrow_mut() = Some(read);
            }
        }
        (list, vars)
    }

    /// `vars` for what the source of another project says about its values. Nobody can correct a
    /// bare `table` there, so the code that gets one trusts it as it trusts an `any`.
    fn trusting(&self, vars: &Vars) -> Vars {
        let mut vars = (**vars).clone();
        vars.entry("table".into()).or_insert_with(|| self.basic().any_table.clone());
        Rc::new(vars)
    }

    fn builtin(&self, name: &str) -> Option<Type> {
        let basic = self.basic();
        let found = match name {
            "any" => &basic.any,
            "unknown" => &basic.unknown,
            "never" => &basic.never,
            "void" | "nil" => &basic.nil,
            "boolean" | "bool" => &basic.boolean,
            "number" => &basic.number,
            "integer" | "int" => &basic.integer,
            "string" => &basic.string,
            "table" => &basic.table,
            "metatable" => &basic.any_table,
            "function" => &basic.function,
            "thread" => &basic.thread,
            "userdata" => &basic.userdata,
            "lightuserdata" => &basic.lightuserdata,
            "self" => &basic.this,
            _ => return None,
        };
        Some(found.clone())
    }

    /// Whether a comment in any source declares a type with this name.
    fn is_declared(&self, name: &str) -> bool {
        !self.listed(Query::Names, name).is_empty()
    }

    /// Whether a type name means something in any source.
    pub(super) fn is_type(&self, name: &str) -> bool {
        self.builtin(name).is_some() || name == "Readonly" || self.is_declared(name) || self.has_members(name)
    }

    /// The classes that extend the class, also through others.
    pub(super) fn child_classes(&self, name: &str) -> Vec<Type> {
        let (mut names, mut next) = (vec![name.to_string()], 0);
        while let Some(name) = names.get(next) {
            let found = self.listed(Query::Extended, name);
            let new: Vec<String> = found.iter().filter(|child| !names.contains(child)).cloned().collect();
            names.extend(new);
            next += 1;
        }
        names[1..].iter().filter_map(|child| self.declared(child, Vec::new())).collect()
    }

    fn named(&self, name: &str, args: &[syntax::Type], vars: &Vars) -> Type {
        if let Some(var) = vars.get(name).filter(|_| args.is_empty()) {
            return var.clone();
        }
        let args: Vec<Type> = args.iter().map(|arg| self.resolve(arg, vars)).collect();
        match (name, &args[..]) {
            ("table", [key]) => return self.map(key.clone(), self.any()),
            ("table", [key, val, ..]) => return self.map(key.clone(), val.clone()),
            ("Readonly", [inner, ..]) => return self.readonly(inner),
            _ => {}
        }
        if let Some(found) = self.builtin(name).or_else(|| self.declared(name, args)) {
            return found;
        }
        if self.has_members(name) { self.namespace(name) } else { self.any() }
    }

    /// The type that a string of the code names, such as `'string[]'`, or why it names none.
    pub(super) fn type_in_string(&self, text: &[u8]) -> std::result::Result<Type, String> {
        let written = syntax::parse_whole(text)?;
        let mut missing = None;
        written.each(&mut |node| {
            if let Written::Name { name, .. } = &node.kind
                && !self.is_type(name)
            {
                missing.get_or_insert_with(|| format!("nothing declares the type '{name}'"));
            }
        });
        match missing {
            Some(message) => Err(message),
            None => Ok(self.resolve(&written, &Vars::default())),
        }
    }

    /// The type that `name` declares, given its type arguments.
    pub(super) fn declared(&self, name: &str, mut args: Vec<Type>) -> Option<Type> {
        let found = self.declarations(name);
        let class = found.class.borrow().clone();
        if let Some(class) = class {
            let takes_more = class.params.last().is_some_and(Type::is_variadic);
            if !takes_more {
                args.resize(class.params.len(), self.any());
            }
            while args.len() + usize::from(takes_more) < class.params.len() {
                args.push(self.any());
            }
            return Some(self.class(&class, args));
        }
        let alias = found.alias.borrow().clone()?;
        while args.len() < alias.params.len() {
            args.push(self.any());
        }
        if alias.pending.get() {
            return Some(self.reference(&alias, args));
        }
        Some(self.expand(&alias, &args))
    }

    pub(super) fn find_declaration(&self, path: &str, name: &str) -> Declaration {
        let docs = self.docs(path);
        let mut out = Declaration { docs: docs.clone(), blocks: Vec::new(), text: Vec::new() };
        for (i, Block { comments, .. }) in docs.blocks.iter().enumerate() {
            if docs.declarations_in(comments.clone()).iter().any(|declared| declared.name == name) {
                out.blocks.push(i);
                for comment in &docs.comments[comments.clone()] {
                    out.text.extend_from_slice(&docs.source[comment.span.range()]);
                    out.text.push(b'\n');
                }
            }
        }
        out
    }

    /// Reads every declaration of `name`, so that each part of a class counts.
    fn read_declared(&self, name: &str, signal: &Rc<Signal>) -> Rc<Declared> {
        let found = Rc::new(Declared::default());
        signal.start_with(Value::Declared(found.clone()));
        for path in self.listed(Query::Names, name).iter() {
            let read = self.declaration(path, name);
            for block in &read.blocks {
                self.declare_name(path, read.docs.doc(*block), name, &found, signal);
            }
        }
        found
    }

    fn declare_name(&self, path: &str, doc: &Doc, name: &str, found: &Declared, signal: &Rc<Signal>) {
        for (i, class) in doc.classes.iter().enumerate().filter(|(_, class)| class.name == name) {
            self.declare_class(path, class, i + 1 == doc.classes.len(), found, signal);
        }
        for alias in doc.aliases.iter().filter(|alias| alias.name == name) {
            if found.alias.borrow().is_some() {
                continue;
            }
            let (params, vars) = self.type_vars(&alias.params, None);
            let decl = Rc::new(AliasDecl {
                id: self.new_id(),
                name: name.to_string(),
                params,
                pending: Cell::new(true),
                expansion: Expansion::Written { types: alias.types.clone(), vars, body: RefCell::default() },
                expanded: RefCell::default(),
                signal: Some(signal.clone()),
            });
            *found.alias.borrow_mut() = Some(decl.clone());
            self.expand(&decl, &[]);
        }
        if doc.enumeration.as_ref().is_some_and(|read| read.name == name) && found.alias.borrow().is_none() {
            let Value::Type(Some(body)) = self.get(Query::Enumeration, &format!("{path}\n{name}")) else {
                unreachable!("an enumeration is a type");
            };
            *found.alias.borrow_mut() = Some(self.new_alias(name, Expansion::Known(body)));
        }
    }

    fn new_alias(&self, name: &str, expansion: Expansion) -> Rc<AliasDecl> {
        Rc::new(AliasDecl {
            id: self.new_id(),
            name: name.to_string(),
            params: Vec::new(),
            pending: Cell::new(false),
            expansion,
            expanded: RefCell::default(),
            signal: None,
        })
    }

    pub(super) fn expand(&self, decl: &Rc<AliasDecl>, args: &[Type]) -> Type {
        let (types, vars, body) = match &decl.expansion {
            Expansion::Known(body) => return body.clone(),
            Expansion::Exports(path) => return self.exports(path),
            Expansion::Written { types, vars, body } => (types, vars, body),
        };
        let key = ids(args);
        if let Some(known) = decl.expanded.borrow().get(&key) {
            return known.clone();
        }
        let signal = decl.signal.as_ref().expect("a written alias has a signal");
        self.within(signal, || {
            let known = body.borrow().clone();
            let body = known.unwrap_or_else(|| {
                decl.pending.set(true);
                let members: Vec<Type> = types.iter().map(|read| self.resolve(read, vars)).collect();
                let read = if members.is_empty() { self.any() } else { self.stated_union(members) };
                decl.pending.set(false);
                *body.borrow_mut() = Some(read.clone());
                read
            });
            if decl.params.is_empty() {
                decl.expanded.borrow_mut().insert(key, body.clone());
                return body;
            }
            let given = |i: usize| args.get(i).cloned().unwrap_or_else(|| self.any());
            let map: Subst = decl.params.iter().enumerate().map(|(i, param)| (param.clone(), given(i))).collect();
            let known = decl.expanded.borrow().get(&key).cloned();
            known.unwrap_or_else(|| {
                // An alias that names itself stays closed inside the copy.
                let was_pending = decl.pending.replace(true);
                let made = self.subst(&body, &map);
                decl.pending.set(was_pending);
                decl.expanded.borrow_mut().insert(key.clone(), made.clone());
                made
            })
        })
    }

    /// The union that an annotation writes. Its functions with the same returns are one
    /// function that takes each of the calls, because code that has only the union could not
    /// call it otherwise.
    fn stated_union(&self, members: Vec<Type>) -> Type {
        let all = self.union(members);
        let (functions, mut rest): (Vec<Type>, Vec<Type>) = self.members(&all).into_iter().partition(Type::is_fn);
        let returned = |function: &Type| function.function().and_then(|f| f.rets.clone()).unwrap_or_default();
        let Some(first) = functions.first().map(returned) else { return all };
        if functions.iter().any(|function| returned(function) != first) {
            return all;
        }
        rest.extend(self.call_of(&self.intersection(functions)));
        self.union(rest)
    }

    /// The values, or the keys, of the table below an `@enum`.
    fn enumeration(&self, path: &str, name: &str) -> Type {
        let declaration = self.find_declaration(path, name);
        let docs = &declaration.docs;
        let block = *declaration.blocks.first().expect("the source declares the enumeration");
        let has_keys = docs.doc(block).enumeration.as_ref().is_some_and(|read| read.keys);
        let end = docs.comments[docs.blocks[block].comments.end - 1].span.end;
        let source = self.source(path);
        let tree = &source.tree;
        let mut members = Vec::new();
        tree.visit(tree.root, |visit, node, _| {
            let Kind::Table { fields, .. } = tree.kind(node) else { return Next::Go };
            if visit == Visit::Leave || tree.span(node).start < end {
                return Next::Go;
            }
            for field in &fields.items {
                let (key, value) = match tree.kind(*field) {
                    Kind::PositionalField { value } | Kind::IndexedField { value, .. } => (None, *value),
                    Kind::NamedField { key, value, .. } => (Some(*key), *value),
                    _ => continue,
                };
                if !has_keys {
                    members.push(constant(tree, value).map_or_else(|| self.any(), |value| self.literal(value)));
                } else if let Some(key) = key {
                    members.push(self.text_literal(tree.node_text(key)));
                }
            }
            Next::Stop
        });
        if members.is_empty() { self.any() } else { self.union(members) }
    }

    fn declare_class(&self, path: &str, doc: &DocClass, is_last: bool, found: &Declared, signal: &Rc<Signal>) {
        let known = found.class.borrow().clone();
        let is_own = self.get_truth(Query::IsOwn, path) || self.is_definition(path);
        let class = known.unwrap_or_else(|| {
            let (params, vars) = self.type_vars(&doc.params, None);
            let vars = if is_own { vars } else { self.trusting(&vars) };
            let class = Rc::new(ClassDecl {
                id: self.new_id(),
                name: doc.name.clone(),
                params,
                vars,
                declared: RefCell::default(),
                docs: RefCell::default(),
                sources: RefCell::default(),
                is_library: Cell::new(false),
                cache: RefCell::default(),
                parents: RefCell::default(),
                index: RefCell::default(),
                call: RefCell::default(),
                signal: signal.clone(),
            });
            *found.class.borrow_mut() = Some(class.clone());
            class
        });
        class.docs.borrow_mut().push(doc.clone());
        let is_host = self.libraries.standard.source(path).is_some() || self.libraries.has_source(path);
        if is_host || self.is_definition(path) {
            class.is_library.set(true);
        }
        if is_last {
            class.sources.borrow_mut().push(path.to_string());
        }
        for field in &doc.fields {
            if let FieldKey::Literal(key) = &field.field.key {
                class.declared.borrow_mut().entry(key_of(key)).or_insert_with(|| field.clone());
            }
        }
    }
}

/// Classes
impl Checker {
    /// Adds what the tags of a method such as `vim.SystemObj.wait` say.
    fn add_behavior(&self, class: &ClassDecl, field: &Field, name: &Key) {
        let lacks_behavior = field.ty.function().is_some_and(|function| function.behavior.is_none());
        if lacks_behavior {
            let behavior = self.behavior(&format!("{}.{}", class.name, super::types::key_text(name)));
            field.ty.function_mut().expect("the field is a function").behavior = behavior;
        }
    }

    pub(super) fn class_field(&self, class: &ClassDecl, name: &Key) -> Option<Field> {
        if let Some(known) = class.cache.borrow().get(name) {
            return Some(known.clone());
        }
        let Some(declared) = class.declared.borrow().get(name).cloned() else {
            return self.class_member(class, name);
        };
        Some(self.within(&class.signal, || {
            let field = Field::new(self.resolve(&declared.field.value, &class.vars), declared.field.optional);
            self.add_behavior(class, &field, name);
            class.cache.borrow_mut().insert(name.clone(), field.clone());
            field
        }))
    }

    /// The first value that `see` gives for the code of a source that does something for the
    /// class.
    fn first_code<T>(&self, class: &ClassDecl, mut see: impl FnMut(&ClassCode) -> Option<T>) -> Option<T> {
        let sources = class.sources.borrow().clone();
        sources.iter().find_map(|path| {
            let file = self.file(path);
            self.learn(&file);
            see(file.learned.classes.borrow().get(&class.id)?)
        })
    }

    /// The field that code, not a comment, gives the class.
    pub(super) fn class_member(&self, class: &ClassDecl, name: &Key) -> Option<Field> {
        let member = self.first_code(class, |code| code.members.get(name).cloned())?;
        self.add_behavior(class, &member, name);
        Some(member)
    }

    pub(super) fn class_members(&self, class: &ClassDecl) -> Fields {
        let mut out = Fields::new();
        self.first_code(class, |code| {
            for (name, field) in &code.members {
                out.entry(name.clone()).or_insert_with(|| field.clone());
            }
            None::<()>
        });
        out
    }

    /// Whether the code of the class assigns the field.
    pub(super) fn is_given(&self, class: &ClassDecl, name: &Key) -> bool {
        self.first_code(class, |code| code.given.contains(name).then_some(())).is_some()
    }

    /// The methods that code gives a class and its parents. Those that Lua calls itself, such as
    /// `__eq`, are not something that an object has.
    pub(super) fn methods(&self, t: &Type) -> Fields {
        let Some(class) = t.class() else { return Fields::new() };
        let is_method = |name: &Key, field: &Field| {
            let is_meta = matches!(name, Key::String(text) if text.starts_with(b"__"));
            !is_meta && field.ty.function().is_some_and(|function| function.has_self())
        };
        let mut out = self.class_members(class);
        out.retain(|name, field| is_method(name, field));
        for parent in self.parents(t) {
            self.methods(&parent).into_iter().for_each(|(name, field)| _ = out.entry(name).or_insert(field));
        }
        out
    }

    /// Whether the code of the project makes the table of a class.
    pub(super) fn has_table(&self, class: &ClassDecl) -> bool {
        self.first_code(class, |code| code.next.as_ref().map(|_| ())).is_some()
    }

    /// Whether Lua finds a field in the table of the type `t`, or where that table sends it.
    pub(super) fn finds(&self, t: &Type, name: &Key) -> bool {
        self.finds_after(t, name, &mut Vec::new())
    }

    fn finds_after(&self, t: &Type, name: &Key, seen: &mut Vec<u32>) -> bool {
        let Some(class) = t.class() else {
            return t.shape().is_none() || self.member(t, &self.literal(name.clone())).is_some();
        };
        if seen.contains(&class.id) {
            return false;
        }
        seen.push(class.id);
        if !self.has_table(class) || self.is_given(class, name) {
            return true;
        }
        let next = self.first_code(class, |code| code.next.clone());
        next.into_iter().flatten().any(|next| self.finds_after(&next, name, seen))
    }

    /// What calling the class calls, from the `__call` of its metatable.
    pub(super) fn class_called(&self, class: &ClassDecl) -> Option<Type> {
        self.first_code(class, |code| code.called.clone())
    }

    pub(super) fn class_parents(&self, class: &ClassDecl) -> Vec<Type> {
        if let Some(known) = &*class.parents.borrow() {
            return known.clone();
        }
        // A parent can name this class again, so there is a list before it is full.
        *class.parents.borrow_mut() = Some(Vec::new());
        let docs = class.docs.borrow().clone();
        self.within(&class.signal, || {
            for parent in docs.iter().flat_map(|doc| &doc.parents) {
                let parent = self.resolve(parent, &class.vars);
                class.parents.borrow_mut().get_or_insert_default().push(parent);
            }
        });
        class.parents.borrow().clone().unwrap_or_default()
    }

    pub(super) fn class_index(&self, class: &ClassDecl) -> Vec<Entry> {
        if let Some(known) = &*class.index.borrow() {
            return known.clone();
        }
        *class.index.borrow_mut() = Some(Vec::new());
        let docs = class.docs.borrow().clone();
        self.within(&class.signal, || {
            for field in docs.iter().flat_map(|doc| &doc.fields) {
                let FieldKey::Type(key) = &field.field.key else { continue };
                let entry = Entry {
                    key: self.resolve(key, &class.vars),
                    val: self.resolve(&field.field.value, &class.vars),
                    optional: field.field.optional,
                };
                // As for a field, the first comment that declares an index counts.
                let mut index = class.index.borrow_mut();
                let index = index.get_or_insert_default();
                if index.iter().all(|known| known.key != entry.key) {
                    index.push(entry);
                }
            }
        });
        class.index.borrow().clone().unwrap_or_default()
    }

    /// What a comment says that calling the class calls.
    pub(super) fn class_call(&self, class: &ClassDecl) -> Option<Type> {
        if let Some(known) = &*class.call.borrow() {
            return known.clone();
        }
        let call = self.within(&class.signal, || self.find_call(class));
        *class.call.borrow_mut() = Some(call.clone());
        call
    }

    fn find_call(&self, class: &ClassDecl) -> Option<Type> {
        let mut found = Vec::new();
        for doc in class.docs.borrow().clone() {
            found.extend(doc.overloads.iter().map(|overload| self.resolve(overload, &class.vars)));
            for operator in doc.operators.iter().filter(|operator| operator.name == "call") {
                let result = self.resolve(&operator.result, &class.vars);
                // `@operator call: fun(name: string): string` gives the function itself.
                let is_signature = result.is_fn() && operator.operand.is_none();
                found.push(if is_signature { result } else { self.callable(vec![result]) });
            }
        }
        if found.is_empty() {
            return None;
        }
        let call = self.call_of(&self.intersection(found))?;
        if class.is_library.get() {
            let behavior = self.behavior(&class.name);
            let mut function = call.function_mut().expect("a call is a function");
            (function.is_library, function.behavior) = (true, behavior);
        }
        Some(call)
    }

    /// A function that takes anything and returns `rets`.
    pub(super) fn callable(&self, rets: Vec<Type>) -> Type {
        self.new_fn(Function {
            vararg: Some(self.any()),
            rets: Some(Rc::new(vec![Pack::of(rets)])),
            ..Function::default()
        })
    }

    /// The result that a comment gives an operator of the class.
    pub(super) fn class_operator(&self, class: &ClassDecl, name: &str) -> Option<Type> {
        let docs = class.docs.borrow().clone();
        let operator = docs.iter().flat_map(|doc| &doc.operators).find(|operator| operator.name == name)?;
        Some(self.within(&class.signal, || self.resolve(&operator.result, &class.vars)))
    }
}

/// Written types
impl Checker {
    fn returned_pack(&self, list: &[DocReturn], vars: &Vars) -> Pack {
        self.pack_of(list.iter().map(|item| (item.name.as_deref(), &item.value)), vars)
    }

    fn pack_of<'a>(&self, list: impl Iterator<Item = (Option<&'a str>, &'a syntax::Type)>, vars: &Vars) -> Pack {
        let mut out = Pack::default();
        for (name, written) in list {
            let read = self.resolve(written, vars);
            if matches!(written.kind, Written::Variadic(_)) || name == Some("...") {
                out.rest = Some(read);
            } else {
                out.items.push(read);
            }
        }
        out
    }

    pub(super) fn resolve(&self, written: &syntax::Type, vars: &Vars) -> Type {
        let itself = || Subst::from([(self.basic().this.clone(), self.basic().this.clone())]);
        match &written.kind {
            Written::Name { name, args } => self.named(name, args.as_deref().unwrap_or_default(), vars),
            Written::Literal(value) => self.literal(key_of(value)),
            Written::Optional(inner) => self.optional(&self.resolve(inner, vars)),
            Written::Array(item) => self.array(self.resolve(item, vars)),
            Written::Variadic(inner) => {
                let inner = self.resolve(inner, vars);
                // `R...` stands for several types, also when `@generic R` does not say so.
                if let TypeKind::Var { variadic, .. } = &inner.kind {
                    variadic.set(true);
                }
                inner
            }
            Written::Template(name) => {
                let inner = vars.get(name).cloned().unwrap_or_else(|| self.any());
                self.new_type(TypeKind::Template(inner))
            }
            Written::Union(members) => {
                self.stated_union(members.iter().map(|member| self.resolve(member, vars)).collect())
            }
            Written::Intersection(members) => {
                self.intersection(members.iter().map(|member| self.resolve(member, vars)).collect())
            }
            Written::Tuple(items) => self.tuple(self.pack_of(items.iter().map(|item| (None, item)), vars)),
            Written::Table(written) => {
                let (mut fields, mut index) = (Fields::new(), Vec::new());
                for field in written {
                    let val = self.resolve(&field.value, vars);
                    match &field.key {
                        FieldKey::Literal(key) => {
                            fields.insert(key_of(key), Field::new(val, field.optional));
                        }
                        FieldKey::Type(key) => {
                            index.push(Entry { key: self.resolve(key, vars), val, optional: false });
                        }
                    }
                }
                if let ([only], true) = (&index[..], fields.is_empty()) {
                    return self.map(only.key.clone(), only.val.clone());
                }
                self.new_shape(fields, index)
            }
            Written::Keyof(inner) => {
                let keyof = self.new_type(TypeKind::Keyof(self.resolve(inner, vars)));
                self.subst(&keyof, &itself())
            }
            Written::Index { object, key } => {
                let (object, key) = (self.resolve(object, vars), self.resolve(key, vars));
                let waits = self.has_vars(&object) || self.has_vars(&key);
                let access = self.access(object, key);
                if waits { access } else { self.subst(&access, &itself()) }
            }
            Written::Mapped { name, keys, value } => {
                let key = self.new_var(name, false);
                let mut inner = (**vars).clone();
                inner.insert(name.clone(), key.clone());
                let keys = match &keys.kind {
                    Written::Keyof(source) => self.new_type(TypeKind::Keyof(self.resolve(source, vars))),
                    _ => self.resolve(keys, vars),
                };
                let val = self.resolve(value, &Rc::new(inner));
                if let TypeKind::Keyof(source) = &keys.kind
                    && !self.has_vars(source)
                {
                    return self.subst_mapped(&key, &keys, &val, &Subst::new());
                }
                self.new_type(TypeKind::Mapped { key, keys, val })
            }
            Written::Function(function) => self.function_type(function, vars),
            Written::Invalid(_) => self.any(),
        }
    }

    fn function_type(&self, written: &syntax::Function, vars: &Vars) -> Type {
        let (tparams, inner) = self.type_vars(&written.type_params, Some(vars));
        let mut out = Function { tparams, is_async: written.is_async, ..Function::default() };
        for param in &written.params {
            let read = param.value.as_ref().map_or_else(|| self.any(), |value| self.resolve(value, &inner));
            if param.name == "..." {
                (out.vararg, out.after_vararg) = (Some(read), Some(0));
                continue;
            }
            out.after_vararg = out.after_vararg.map(|count| count + 1);
            out.params.push(Param {
                name: param.name.clone(),
                ty: Some(read),
                optional: param.optional,
                contextual: false,
            });
        }
        let returns = written.returns.iter().map(|item| (item.name.as_deref(), &item.value));
        out.rets = Some(Rc::new(vec![self.pack_of(returns, &inner)]));
        self.new_fn(out)
    }

    /// The type of a function that a source writes out, from its annotations.
    pub(super) fn signature(
        &self,
        file: &Rc<File>,
        body: NodeId,
        doc: Option<&Doc>,
        vars: &Vars,
        this: Option<Type>,
    ) -> Type {
        let vars = if file.is_own { vars.clone() } else { self.trusting(vars) };
        let (tparams, inner) = match doc.filter(|doc| !doc.generics.is_empty()) {
            None => (Vec::new(), vars),
            Some(doc) => {
                // Each time a function is evaluated, its type parameters are the same ones.
                let key = std::ptr::from_ref(doc) as usize;
                let known = file.learned.doc_vars.borrow().get(&key).cloned();
                known.unwrap_or_else(|| {
                    let made = self.type_vars(&doc.generics, Some(&vars));
                    file.learned.doc_vars.borrow_mut().insert(key, made.clone());
                    made
                })
            }
        };
        let tree = file.tree();
        let written = match tree.kind(body) {
            Kind::FunctionBody { params, .. } | Kind::Arrow { params, .. } => params,
            _ => unreachable!("a function has a body"),
        };
        let mut params: Vec<Param> = Vec::new();
        params.extend(this.map(|this| Param { name: "self".into(), ty: Some(this), optional: false, contextual: false }));
        for name in &written.names.items {
            let name = file.text(*name);
            let given = doc.and_then(|doc| doc.params.get(&name));
            params.push(Param {
                ty: given.map(|given| self.resolve(&given.value, &inner)),
                optional: given.is_some_and(|given| given.optional),
                contextual: false,
                name,
            });
        }
        let vararg = written.vararg.map(|_| {
            let rest = doc.and_then(|doc| doc.params.get("..."));
            rest.map_or_else(|| self.any(), |rest| self.resolve(&rest.value, &inner))
        });
        let has_untyped_rest = vararg.is_some() && doc.is_none_or(|doc| !doc.params.contains_key("..."));
        let mut out = Function { tparams, vararg, ..Function::default() };
        if let Some(doc) = doc {
            self.add_doc(&mut out, doc, &inner);
            out.behavior = behavior_of(doc, &params);
        }
        out.closure = Some(Closure {
            body: Body { file: file.clone(), node: body },
            env: Env::default(),
            vars: inner,
            has_untyped_rest,
            stated: out.rets.is_some(),
            contextual: None,
            name_of: None,
            receiver: None,
            lacks: Vec::new(),
            is_running: Rc::default(),
            ran: None,
        });
        out.params = params;
        self.new_fn(out)
    }

    /// Adds what a comment says about a function, except about its parameters.
    fn add_doc(&self, out: &mut Function, doc: &Doc, vars: &Vars) {
        if !doc.return_overloads.is_empty() {
            let packs = doc.return_overloads.iter().map(|list| self.returned_pack(list, vars));
            out.rets = Some(Rc::new(packs.collect()));
        } else if !doc.returns.is_empty() {
            out.rets = Some(Rc::new(vec![self.returned_pack(&doc.returns, vars)]));
        }
        out.is_async = doc.is_async;
        out.is_nodiscard = doc.is_nodiscard;
        for overload in &doc.overloads {
            let read = self.resolve(overload, vars);
            let Some(mut function) = read.function_mut() else { continue };
            for param in &out.tparams {
                if !function.tparams.contains(param) {
                    function.tparams.push(param.clone());
                }
            }
            function.is_async |= doc.is_async;
            if !doc.return_overloads.is_empty() {
                function.rets.clone_from(&out.rets);
            }
            drop(function);
            out.overloads.push(read);
        }
        out.cast = doc.return_cast.as_ref().map(|(name, written)| (name.clone(), self.resolve(written, vars)));
    }
}

fn has_behavior(doc: &Doc) -> bool {
    doc.intrinsic.is_some() || doc.shares_name.is_some() || doc.runs_code || !doc.writes.is_empty()
}

fn behavior_of(doc: &Doc, params: &[Param]) -> Option<Rc<Behavior>> {
    let position = |name: &String| params.iter().position(|param| param.name == *name);
    has_behavior(doc).then(|| {
        Rc::new(Behavior {
            intrinsic: doc.intrinsic.as_ref().and_then(|tag| Intrinsic::named(&tag.name)),
            shares_name: doc.shares_name.as_ref().and_then(position),
            runs_code: doc.runs_code,
            writes: doc.writes.iter().filter_map(position).collect(),
        })
    })
}

/// Whether a definition only has tags about what the function does, such as `@runs_code`.
/// Another source then defines the function.
pub(super) fn only_adds_behavior(doc: Option<&Doc>) -> bool {
    doc.is_some_and(|doc| has_behavior(doc) && !doc.has_signature && doc.types.is_empty())
}

/// Globals and modules
impl Checker {
    /// Whether a source defines something below a global path.
    pub(super) fn has_members(&self, path: &str) -> bool {
        self.get_truth(Query::HasMembers, path)
    }

    fn find_members(&self, path: &str) -> bool {
        self.listed(Query::Children, path).iter().any(|child| {
            self.listed(Query::Paths, child).iter().any(|path| {
                let (writes, docs, source) = (self.global_writes(path), self.docs(path), self.source(path));
                writes.get(child).into_iter().flatten().any(|write| {
                    let block = docs.before(source.tree.span(write.statement).line);
                    !only_adds_behavior(block.map(|block| docs.doc(block)))
                })
            }) || self.has_members(child)
        })
    }

    /// The type that one write gives a global path.
    pub(super) fn defined(&self, file: &Rc<File>, path: &str, write: GlobalWrite) -> Option<Type> {
        let tree = file.tree();
        let doc = file.doc_at(tree.span(write.statement).line);
        let vars = Vars::default();
        if let Kind::FunctionStatement { body, .. } = tree.kind(write.statement) {
            return Some(self.signature(file, *body, doc, &vars, None));
        }
        if let Some(written) = doc.and_then(|doc| doc.types.first()) {
            return Some(self.resolve(written, &vars));
        }
        let mut value = write.value?;
        // The comment above `M.get = memoize(function(…) … end)` is about `M.get`.
        if doc.is_some_and(|doc| doc.has_signature)
            && let Kind::Call { arguments, .. } = tree.kind(value)
        {
            let is_function = |argument: &&NodeId| matches!(tree.kind(**argument), Kind::Function { .. });
            value = arguments.items.iter().rfind(is_function).copied().unwrap_or(value);
        }
        if let Kind::Function { body, .. } = tree.kind(value) {
            return Some(self.signature(file, *body, doc, &vars, None));
        }
        let dotted = |node: NodeId| {
            tree.dotted(node).map(|(path, _)| String::from_utf8_lossy(&path).into_owned()).unwrap_or_default()
        };
        let alias = dotted(value);
        if !alias.is_empty() && alias != path && self.libraries.standard.is_library(&alias) {
            return self.global(&alias);
        }
        let Kind::Call { left, arguments, .. } = tree.kind(value) else { return None };
        let module = tree.string_value(*arguments.items.first()?)?;
        let loads = self.global(&dotted(*left))?.intrinsic() == Some(Intrinsic::Require);
        if loads { self.module(&String::from_utf8_lossy(&module)) } else { None }
    }

    /// The type of a global path such as `vim.api.nvim_get_current_buf`, or None when nothing
    /// defines it. When several sources define it, the first definition with an annotation
    /// gives the type. A definition with only tags about what the function does, such as
    /// `@runs_code`, adds them, and does not define the path. A path that is also the name of
    /// a class is a table.
    pub(super) fn global(&self, path: &str) -> Option<Type> {
        self.global_entry(path).ty.borrow().clone()
    }

    fn find_global(&self, path: &str, signal: &Rc<Signal>) -> Rc<Global> {
        let out = Rc::new(Global { ty: RefCell::new(Some(self.any())), ..Global::default() });
        signal.start_with(Value::Global(out.clone()));
        let mut found: Option<Type> = None;
        let (mut is_defined, mut is_annotated) = (false, false);
        for source in self.listed(Query::Paths, path).iter() {
            let file = self.file(source);
            for write in self.global_writes(source).get(path).into_iter().flatten() {
                let doc = file.doc_at(file.tree().span(write.statement).line);
                let annotates = doc.is_some_and(|doc| !doc.types.is_empty() || doc.has_signature);
                if only_adds_behavior(doc) {
                    let behavior = self.defined(&file, path, *write).and_then(|t| t.behavior());
                    *out.behavior.borrow_mut() = behavior;
                    continue;
                }
                is_defined = true;
                let typed_by = || Some((source.clone(), doc.and_then(|doc| doc.access)));
                if out.typed_by.borrow().is_none() {
                    *out.typed_by.borrow_mut() = typed_by();
                }
                if (found.is_none() || annotates && !is_annotated)
                    && let Some(t) = self.defined(&file, path, *write)
                {
                    (found, is_annotated) = (Some(t), annotates);
                    *out.typed_by.borrow_mut() = typed_by();
                }
            }
            if is_annotated {
                break;
            }
        }
        if found.is_none() {
            // nvl describes more than one version of a host. A class that only nvl declares gives
            // a type to what the host defines, and does not say that the host has it.
            let says_so = |source: &String| is_defined || !source.starts_with('<');
            let is_table = self.listed(Query::Names, path).iter().any(says_so) || self.has_members(path);
            found = if is_table { Some(self.namespace(path)) } else { is_defined.then(|| self.any()) };
        }
        if let Some(found) = &found {
            if let Some(mut function) = found.function_mut() {
                function.is_library = true;
                function.behavior = function.behavior.take().or_else(|| out.behavior.borrow().clone());
            }
            *out.ty.borrow_mut() = Some(found.clone());
            self.add_member_behavior(path, found);
        } else {
            *out.ty.borrow_mut() = None;
        }
        out
    }

    /// Adds what the tags of `vim.uv.run` say to the field `run` of the module that `vim.uv`
    /// holds.
    fn add_member_behavior(&self, path: &str, t: &Type) {
        if t.is_namespace() {
            return;
        }
        for child in self.listed(Query::Children, path).iter() {
            if self.global(child).is_some() {
                continue;
            }
            let Some(behavior) = self.behavior(child) else { continue };
            let name = self.text_literal(&child[path.len() + 1..]);
            if let Some((member, _)) = self.member(t, &name)
                && let Some(mut function) = member.function_mut()
            {
                function.behavior.get_or_insert(behavior);
            }
        }
    }

    /// The source whose definition gives a global path its type, and who may use the path.
    pub(super) fn typed_by(&self, path: &str) -> Option<(String, Option<Access>)> {
        self.global_entry(path).typed_by.borrow().clone()
    }

    /// What the tags of a global path say that its function does.
    fn behavior(&self, path: &str) -> Option<Rc<Behavior>> {
        self.global_entry(path).behavior.borrow().clone()
    }

    /// The names one level below a global path, and what each one holds.
    pub(super) fn namespace_fields(&self, path: &str) -> Vec<(Key, Type)> {
        let children = self.listed(Query::Children, path);
        let name_of = |child: &str| Key::String(child.as_bytes()[path.len() + 1..].to_vec());
        children.iter().filter_map(|child| Some((name_of(child), self.global(child)?))).collect()
    }

    /// What a field of a global path holds.
    pub(super) fn namespace_member(&self, path: &str, key: &Type) -> Option<super::relate::Found> {
        if let Some(only @ Key::String(name)) = key.literal() {
            let name = String::from_utf8_lossy(name);
            // A field of `_G` is the global itself.
            let global = if path == "_G" { name.into_owned() } else { format!("{path}.{name}") };
            if let Some(found) = self.global(&global).or_else(|| self.added_field(&self.namespace(path), only)) {
                return Some((found, false));
            }
        }
        // A class with the same name says the rest, such as the index of `vim.bo[0]`.
        let class = self.declared(path, Vec::new())?;
        let (found, is_indexed) = self.member(&class, key)?;
        if found == class {
            return Some((self.namespace(path), false));
        }
        Some((found, is_indexed))
    }

    /// The module of nvl with this name, unless the project has its own.
    pub(super) fn builtin_module(&self, name: &str) -> Option<Builtin> {
        builtin::named(name).filter(|builtin| self.libraries.standard.source(builtin.path).is_some())
    }

    pub(super) fn find_module(&self, name: &str) -> Option<String> {
        if let Some(builtin) = self.builtin_module(name) {
            return Some(builtin.path.to_string());
        }
        let bases = [format!("{}/lua", self.root), self.root.clone()];
        let others = [&self.libraries.folders, &self.libraries.sources, &self.libraries.plugins];
        bases.iter().chain(others.into_iter().flatten()).find_map(|base| self.module_in(base, name))
    }

    /// The file of the module `name` in one folder that `require` searches.
    fn module_in(&self, base: &str, name: &str) -> Option<String> {
        let path = format!("{base}/{}", name.replace('.', "/"));
        [format!("{path}.lua"), format!("{path}/init.lua")].into_iter().find(|path| self.get_truth(Query::Exists, path))
    }

    /// The files of a module that comes from an installed plugin. With more than one, the
    /// plugins that the user loads decide which of them runs.
    pub(super) fn plugin_modules(&self, name: &str) -> Vec<String> {
        if !self.find_module(name).is_some_and(|path| self.libraries.has_plugin_file(&path)) {
            return Vec::new();
        }
        self.libraries.plugins.iter().filter_map(|base| self.module_in(base, name)).collect()
    }

    /// The names that `require` finds in the running code, each with the path of its file, as
    /// `find_module` does. A name has no path when nvl or the host brings the module without a
    /// file. The project's own modules come first.
    pub(super) fn modules(&self) -> Vec<(String, Option<String>)> {
        let file = self.current();
        let lua = format!("{}/lua", self.root);
        let mut found = Vec::new();
        let mut add_folder = |base: &str, listed: &[String], is_host: bool| {
            for path in listed {
                let Some(below) = path.strip_prefix(base).and_then(|path| path.strip_prefix('/')) else { continue };
                let name = below.strip_suffix(".lua").unwrap_or(below);
                let name = name.strip_suffix("/init").unwrap_or(name);
                // A host marks its internal modules with an underscore.
                let is_internal = is_host && name.split('/').any(|part| part.starts_with('_'));
                if !name.contains('.') && !is_internal && *path != file.path {
                    found.push((name.replace('/', "."), Some(path.clone())));
                }
            }
        };
        let own = self.listed(Query::Listing, &self.root);
        add_folder(&lua, &own, false);
        // The root is on the path of a spec or a script, but not where a user runs the project.
        if !file.is_shipped {
            let others: Vec<_> = own.iter().filter(|path| !path.starts_with(&format!("{lua}/"))).cloned().collect();
            add_folder(&self.root, &others, false);
        }
        for folder in &self.libraries.folders {
            add_folder(folder, &self.listed(Query::Listing, folder), false);
        }
        for folder in self.libraries.sources.iter().chain(&self.libraries.plugins) {
            add_folder(folder, &self.listed(Query::Listing, folder), true);
        }
        let catalog = self.catalog();
        let loaded = catalog.paths.keys().filter_map(|path| path.strip_prefix("package.loaded."));
        let builtins = builtin::all().map(|builtin| builtin.name);
        let known = loaded.chain(builtins).filter(|name| {
            *name != "_G" && self.problem_of_require(name, self.module(name).is_some()).is_none()
        });
        found.extend(known.map(|name| (name.to_string(), None)));
        let mut seen = BTreeSet::new();
        found.retain(|(name, _)| seen.insert(name.clone()));
        found
    }

    /// What the file at `path` returns, which is read only when something looks inside it.
    fn returned(&self, path: String, shown: &str) -> Type {
        self.reference(&self.new_alias(shown, Expansion::Exports(path)), Vec::new())
    }

    /// What `dofile(name)` returns, or None when the project has no such file.
    pub(super) fn script(&self, name: &str) -> Option<Type> {
        let path = self.or_fail(files::absolute(&Path::new(&self.root).join(name)));
        self.get_truth(Query::Exists, &path).then(|| self.returned(path, &format!("dofile '{name}'")))
    }

    /// What `require(name)` returns, or None when there is no such module.
    pub(super) fn module(&self, name: &str) -> Option<Type> {
        match self.get(Query::Module, name) {
            Value::Type(module) => module,
            _ => unreachable!("a module gives a type"),
        }
    }

    fn load_module(&self, name: &str) -> Option<Type> {
        let known = self.global(&format!("package.loaded.{name}"));
        known.or_else(|| Some(self.returned(self.find_module(name)?, &format!("require '{name}'"))))
    }

    /// What the file at `path` returns. When that is what another file returns, this follows it.
    fn exports(&self, path: &str) -> Type {
        let mut seen = vec![path.to_string()];
        loop {
            let found = self.own_exports(&seen[seen.len() - 1]);
            let TypeKind::Ref(decl, _) = &found.kind else { return found };
            let Expansion::Exports(next) = &decl.expansion else { return found };
            if seen.contains(next) {
                // Files that return only each other's value never load.
                return self.any();
            }
            seen.push(next.clone());
        }
    }

    fn own_exports(&self, path: &str) -> Type {
        let file = self.file(path);
        self.learn(&file);
        // What this says depends on another file, so no cache may keep an answer.
        self.unsettled.set(self.unsettled.get() + 1);
        let exports = file.learned.exports.borrow().clone();
        let is_unknown = || file.learned.is_running() || self.given_up(&file).is_some();
        exports.unwrap_or_else(|| if is_unknown() { self.any() } else { self.nil() })
    }

    /// Whether a library, or a definition file of the project, declares a global or something in it.
    pub(super) fn is_known_global(&self, name: &str) -> bool {
        let catalog = self.catalog();
        catalog.paths.contains_key(name) || catalog.children.contains_key(name)
    }

    /// The names of the globals that Lua and Neovim define.
    pub(super) fn global_names(&self) -> BTreeSet<String> {
        let root = |path: &String| path.split('.').next().unwrap_or(path).to_string();
        self.catalog().paths.keys().map(root).collect()
    }

    /// The text of a source, by its full path.
    pub fn text_of(&self, path: &str) -> Arc<[u8]> {
        self.text(path)
    }

    /// The full path of a file, from the one below the root.
    pub(super) fn full_path(&self, path: &str) -> String {
        format!("{}/{path}", self.root)
    }

    /// Sets the texts to read in place of the files on disk, by path below the root, and finds
    /// out what else changed there.
    pub fn hold(&self, texts: &BTreeMap<String, Vec<u8>>) {
        let held = texts.iter().map(|(path, text)| (self.full_path(path), Arc::from(&text[..])));
        self.hold_paths(held.collect());
    }

    /// Answers a question as if a source had another text.
    pub(super) fn with_text<T>(&self, path: &str, text: Vec<u8>, read: impl FnOnce() -> T) -> T {
        let before = self.buffers.borrow().clone();
        let mut held = before.clone();
        held.insert(path.to_string(), text.into());
        self.hold_paths(held);
        let out = read();
        self.hold_paths(before);
        out
    }

    fn hold_paths(&self, held: HashMap<String, Arc<[u8]>>) {
        *self.buffers.borrow_mut() = held;
        // A cached answer does not say which signals it came from.
        if self.refresh() {
            self.forget_relations();
        }
    }

    /// Why a source could not be read.
    pub(super) fn failed(&self) -> Option<Error> {
        self.failure.borrow_mut().take()
    }
}
