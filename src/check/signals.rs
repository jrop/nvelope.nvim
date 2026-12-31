//! Values that know what they were computed from. While a signal computes its value, it
//! records each signal that it reads. After an input changes, nothing happens at first. When
//! something asks for a signal, it computes again only if one that it read has another value.
use super::Checker;
use super::program::{Catalog, Declaration, Declared, Declares, File, Global, GlobalWrites, Own, Source};
use super::types::{Type, TypeData};
use crate::types::docs::SourceDocs;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::sync::Arc;

/// What a signal holds. Its key is a path, or a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Query {
    Text,
    Exists,
    /// The sources in a folder.
    Listing,
    Own,
    IsVendorable,
    Docs,
    Index,
    Catalog,
    /// The sources that declare a type.
    Names,
    /// The sources that may define a global path.
    Paths,
    Children,
    Extended,
    /// Whether a file holds code of the project, which the check reports on.
    IsOwn,
    /// Whether a file of the project only describes code that is somewhere else.
    IsDefinition,
    Source,
    GlobalWrites,
    HasMembers,
    /// The key is a path and a name, with a line break between them.
    Declaration,
    /// The same.
    Enumeration,
    Declared,
    Global,
    Module,
    File,
}

impl Query {
    /// Whether the value comes from outside the signals.
    fn is_input(self) -> bool {
        use Query::*;
        matches!(self, Text | Exists | Listing | Own | IsVendorable)
    }

    /// Whether readers can keep what they made from an old value that is the same as the new
    /// one. Such signals may not read each other in a circle.
    fn is_compared(self) -> bool {
        use Query::*;
        matches!(
            self,
            Listing | Own | Index | Names | Paths | Children | Extended | IsOwn | IsDefinition | HasMembers
                | Declaration | Enumeration
        )
    }
}

#[derive(Clone)]
pub enum Value {
    Text(Option<Arc<[u8]>>),
    Truth(bool),
    List(Rc<Vec<String>>),
    Own(Rc<Own>),
    Docs(Arc<SourceDocs>),
    Index(Rc<Declares>),
    Catalog(Rc<Catalog>),
    Source(Rc<Source>),
    GlobalWrites(Rc<GlobalWrites>),
    Declaration(Rc<Declaration>),
    Type(Option<Type>),
    Declared(Rc<Declared>),
    Global(Rc<Global>),
    File(Rc<File>),
}

impl Value {
    /// Empties a value that nothing uses any more, as far as it can hold itself.
    fn release(&self) {
        if let Value::Declared(declared) = self {
            declared.class.borrow().iter().for_each(|class| class.release());
            declared.alias.borrow().iter().for_each(|alias| alias.release());
        }
    }

    fn is_same(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Text(a), Value::Text(b)) => a == b,
            (Value::Truth(a), Value::Truth(b)) => a == b,
            (Value::List(a), Value::List(b)) => a == b,
            (Value::Own(a), Value::Own(b)) => a == b,
            (Value::Index(a), Value::Index(b)) => a == b,
            // The code around a declaration may change, and its place may.
            (Value::Declaration(a), Value::Declaration(b)) => a.text == b.text,
            (Value::Type(a), Value::Type(b)) => a == b,
            _ => false,
        }
    }
}

/// Something cheap that changes when a text may have changed.
#[derive(Clone, PartialEq)]
pub enum Stamp {
    Held(Arc<[u8]>),
    Disk(std::time::SystemTime, u64),
    Missing,
}

pub struct Signal {
    pub query: Query,
    pub key: String,
    value: RefCell<Option<Value>>,
    /// The revision that gave the signal its value.
    changed: Cell<u32>,
    /// The last revision in which the value was known to be right.
    checked: Cell<u32>,
    running: Cell<bool>,
    /// Each signal that this one read, and the revision of the value that it read.
    reads: RefCell<Vec<(Rc<Signal>, u32)>>,
    known_reads: RefCell<HashSet<*const Signal>>,
    stamp: RefCell<Option<Stamp>>,
    made: RefCell<HeldTypes>,
}

/// The types that belong to the value of a signal, and that can hold themselves.
#[derive(Default)]
struct HeldTypes {
    types: Vec<Weak<TypeData>>,
    /// How long the list may grow before the types leave it that nothing uses any more.
    limit: usize,
}

impl HeldTypes {
    fn add(&mut self, t: &Type) {
        self.types.push(Rc::downgrade(&t.0));
        if self.types.len() > self.limit {
            self.types.retain(|t| t.strong_count() > 0);
            self.limit = (self.types.len() * 2).max(1 << 10);
        }
    }

    fn release(self) {
        self.types.iter().filter_map(Weak::upgrade).for_each(|t| t.release());
    }
}

impl Signal {
    /// Gives readers a value that is not complete yet, because a declaration can name itself.
    pub fn start_with(&self, value: Value) {
        *self.value.borrow_mut() = Some(value);
    }
}

pub struct Signals {
    signals: RefCell<HashMap<(Query, String), Rc<Signal>>>,
    inputs: RefCell<Vec<Rc<Signal>>>,
    revision: Cell<u32>,
    /// The signal that gets what is read now.
    reader: RefCell<Option<Rc<Signal>>>,
}

impl Default for Signals {
    fn default() -> Signals {
        Signals {
            signals: RefCell::default(),
            inputs: RefCell::default(),
            revision: Cell::new(1),
            reader: RefCell::default(),
        }
    }
}

/// Signals read each other in circles, which would keep their memory.
impl Drop for Signals {
    fn drop(&mut self) {
        for signal in std::mem::take(self.signals.get_mut()).into_values() {
            signal.reads.borrow_mut().clear();
            signal.made.take().release();
            if let Some(value) = signal.value.take() {
                value.release();
            }
        }
    }
}

impl Signals {
    fn signal(&self, query: Query, key: &str) -> Rc<Signal> {
        let id = (query, key.to_string());
        if let Some(known) = self.signals.borrow().get(&id) {
            return known.clone();
        }
        let signal = Rc::new(Signal {
            query,
            key: id.1.clone(),
            value: RefCell::default(),
            changed: Cell::new(0),
            checked: Cell::new(0),
            running: Cell::new(false),
            reads: RefCell::default(),
            known_reads: RefCell::default(),
            stamp: RefCell::default(),
            made: RefCell::default(),
        });
        self.signals.borrow_mut().insert(id, signal.clone());
        if query.is_input() {
            self.inputs.borrow_mut().push(signal.clone());
        }
        signal
    }

    /// Lets a new type live as long as the value that the reader computes. Whatever reads that
    /// value computes again when the reader does, so no other value can still hold the type.
    pub(super) fn own(&self, t: &Type) {
        if let Some(reader) = &*self.reader.borrow() {
            reader.made.borrow_mut().add(t);
        }
    }

    fn note_read(&self, signal: &Rc<Signal>) {
        let reader = self.reader.borrow();
        let Some(reader) = reader.as_ref().filter(|reader| !Rc::ptr_eq(reader, signal)) else { return };
        if reader.known_reads.borrow_mut().insert(Rc::as_ptr(signal)) {
            reader.reads.borrow_mut().push((signal.clone(), signal.changed.get()));
        }
    }
}

impl Checker {
    /// The value of a signal, which the signal that computes now then depends on. A signal
    /// that is asked for its value while it computes gives what it has so far.
    pub(super) fn get(&self, query: Query, key: &str) -> Value {
        let signal = self.signals.signal(query, key);
        if signal.checked.get() != self.signals.revision.get() && !signal.running.get() {
            self.update(&signal);
        }
        self.signals.note_read(&signal);
        let value = signal.value.borrow().clone();
        value.unwrap_or_else(|| panic!("{query:?} of {key} needs itself"))
    }

    /// Runs `run`, and counts what it reads as read by `signal`. This is for a part of a value
    /// that is computed after the rest, when something first needs it.
    pub(super) fn within<T>(&self, signal: &Rc<Signal>, run: impl FnOnce() -> T) -> T {
        let reader = self.signals.reader.replace(Some(signal.clone()));
        let out = run();
        *self.signals.reader.borrow_mut() = reader;
        out
    }

    fn update(&self, signal: &Rc<Signal>) {
        let had_value = signal.changed.get() > 0;
        let revision = self.signals.revision.get();
        // What the walk through its reads computes can also need this signal, which then has
        // its new value already.
        if had_value && (self.is_right(signal) || signal.checked.get() == revision) {
            return;
        }
        let (old, changed) = (signal.value.borrow().clone(), signal.changed.replace(revision));
        signal.running.set(true);
        signal.checked.set(revision);
        signal.reads.borrow_mut().clear();
        signal.known_reads.borrow_mut().clear();
        if signal.query == Query::Text {
            *signal.stamp.borrow_mut() = Some(self.stamp(&signal.key));
        }
        let made = signal.made.take();
        let value = self.within(signal, || self.compute(signal));
        signal.running.set(false);
        let Some(old) = old.filter(|_| had_value) else {
            *signal.value.borrow_mut() = Some(value);
            return;
        };
        if signal.query.is_compared() && old.is_same(&value) {
            *signal.value.borrow_mut() = Some(old);
            signal.changed.set(changed);
            signal.made.replace(made).release();
            return;
        }
        *signal.value.borrow_mut() = Some(value);
        old.release();
        made.release();
    }

    /// Whether every signal that `first` read still has the value that it read. Signals can
    /// read each other in a circle, so nothing counts as right before the walk ends.
    fn is_right(&self, first: &Rc<Signal>) -> bool {
        if first.query.is_input() {
            return true;
        }
        let mut seen = HashMap::new();
        if !self.reads_are_right(first, &mut seen) {
            return false;
        }
        seen.values().for_each(|signal| signal.checked.set(self.signals.revision.get()));
        true
    }

    fn reads_are_right(&self, signal: &Rc<Signal>, seen: &mut HashMap<*const Signal, Rc<Signal>>) -> bool {
        let revision = self.signals.revision.get();
        if signal.checked.get() == revision || signal.running.get() || seen.contains_key(&Rc::as_ptr(signal)) {
            return true;
        }
        seen.insert(Rc::as_ptr(signal), signal.clone());
        let reads = signal.reads.borrow().clone();
        reads.iter().all(|(read, version)| {
            let is_plain = !read.query.is_input() && !read.query.is_compared();
            if !is_plain && read.checked.get() != revision {
                self.update(read);
            }
            read.changed.get() == *version && (!is_plain || self.reads_are_right(read, seen))
        })
    }

    /// Reads the inputs again, and says whether one has another value. The other signals find
    /// out what that means for them when something asks for them.
    pub(super) fn refresh(&self) -> bool {
        *self.signals.reader.borrow_mut() = None;
        let revision = self.signals.revision.get() + 1;
        self.signals.revision.set(revision);
        let mut has_changed = false;
        let inputs = self.signals.inputs.borrow().clone();
        for signal in inputs {
            let stamp = (signal.query == Query::Text).then(|| self.stamp(&signal.key));
            if stamp.is_none() || stamp != *signal.stamp.borrow() {
                let value = self.compute(&signal);
                let is_same = signal.value.borrow().as_ref().is_some_and(|old| old.is_same(&value));
                if !is_same {
                    *signal.value.borrow_mut() = Some(value);
                    signal.changed.set(revision);
                    has_changed = true;
                }
                *signal.stamp.borrow_mut() = stamp;
            }
            signal.checked.set(revision);
        }
        has_changed
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Checker, with_deep_stack};
    use super::*;
    use std::collections::BTreeMap;

    const RECURSIVE: &str = "\
local M = {}
function M.count(n) if n == 0 then return M end return M.count(n - 1) end
return M
";

    /// The function in a file whose code refers to itself.
    fn function_in(checker: &Checker) -> Weak<TypeData> {
        let file = checker.read("lua/demo.lua");
        let names = file.learned.names.borrow();
        let function = names.values().find(|t| t.body().is_some()).expect("the file has a function");
        Rc::downgrade(&function.0)
    }

    #[test]
    fn frees_what_an_edit_replaces_and_what_a_checker_knew() {
        let root = std::env::temp_dir().join(format!("nvl-signals-{}", std::process::id()));
        crate::files::write(&root.join("lua/demo.lua"), RECURSIVE.as_bytes()).unwrap();
        with_deep_stack(|| {
            let checker = Checker::open(&root).unwrap();
            let first = function_in(&checker);
            assert!(first.upgrade().is_some());
            checker.hold(&BTreeMap::from([("lua/demo.lua".into(), format!("{RECURSIVE}\n").into_bytes())]));
            let second = function_in(&checker);
            assert!(first.upgrade().is_none(), "after an edit");
            drop(checker);
            assert!(second.upgrade().is_none(), "after the checker");
        });
        std::fs::remove_dir_all(&root).unwrap();
    }
}
