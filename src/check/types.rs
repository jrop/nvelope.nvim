//! The checker's types. Equal types are the same value, apart from functions and shapes,
//! which are told apart by where they were written.
use super::Checker;
use super::flow::{Env, Mode};
use super::place::Place;
use crate::literal::Key;
use crate::parser::NodeId;
use crate::types::docs::{DocClass, DocField};
use std::cell::{Cell, Ref, RefCell, RefMut};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Deref;
use std::rc::{Rc, Weak};

/// A list of types, such as what a function returns.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pack {
    pub items: Vec<Type>,
    /// The type of each value after the listed ones.
    pub rest: Option<Type>,
}

impl Pack {
    pub fn of(items: Vec<Type>) -> Pack {
        Pack { items, rest: None }
    }

    pub fn repeating(rest: Type) -> Pack {
        Pack { items: Vec::new(), rest: Some(rest) }
    }
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    /// None when nothing gives the parameter a type.
    pub ty: Option<Type>,
    pub optional: bool,
    /// Whether the type comes from where the function is passed.
    pub contextual: bool,
}

/// Where something is defined. The column is in bytes, from 1.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Origin {
    pub path: String,
    pub line: u32,
    pub column: u32,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub ty: Type,
    pub optional: bool,
    /// Whether a comment gives the type.
    pub stated: bool,
    /// Where code first gives a value its field.
    pub from: Option<Origin>,
}

impl Field {
    pub fn new(ty: Type, optional: bool) -> Field {
        Field { ty, optional, stated: false, from: None }
    }
}

pub type Fields = BTreeMap<Key, Field>;

/// What an index field, such as `@field [string] T`, declares.
#[derive(Clone, Debug)]
pub struct Entry {
    pub key: Type,
    pub val: Type,
    pub optional: bool,
}

/// The type parameters in scope, by name.
pub type Vars = Rc<BTreeMap<String, Type>>;

/// What the comments declare under the name of a class.
pub struct ClassDecl {
    pub id: u32,
    pub name: String,
    pub params: Vec<Type>,
    pub vars: Vars,
    /// What `@field` declares.
    pub declared: RefCell<BTreeMap<Key, DocField>>,
    /// Every comment that declares a part of the class.
    pub docs: RefCell<Vec<DocClass>>,
    /// The sources whose code can add fields.
    pub sources: RefCell<Vec<String>>,
    /// Whether Lua or Neovim declares it.
    pub is_library: Cell<bool>,
    /// The declared fields that were read.
    pub(super) cache: RefCell<BTreeMap<Key, Field>>,
    pub(super) parents: RefCell<Option<Vec<Type>>>,
    pub(super) index: RefCell<Option<Vec<Entry>>>,
    pub(super) call: RefCell<Option<Option<Type>>>,
    /// What reads its comments, so that what they name counts as read by it.
    pub(super) signal: Rc<super::signals::Signal>,
}

/// How an alias gives its type.
pub enum Expansion {
    /// The alternatives that a comment writes, once they are read.
    Written { types: Vec<crate::types::syntax::Type>, vars: Vars, body: RefCell<Option<Type>> },
    Known(Type),
    /// What the file at this path returns.
    Exports(String),
}

pub struct AliasDecl {
    pub id: u32,
    pub name: String,
    pub params: Vec<Type>,
    /// Whether it is still being read, so it cannot be opened.
    pub pending: Cell<bool>,
    pub(super) expansion: Expansion,
    /// An alias that names itself has to come back to the same type, or a walk through its
    /// fields never ends.
    pub(super) expanded: RefCell<HashMap<Vec<u32>, Type>>,
    pub(super) signal: Option<Rc<super::signals::Signal>>,
}

/// What the checker computes for a call, which `@intrinsic` names. An example is `append`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Intrinsic {
    Append,
    AppendAll,
    Assert,
    CoroutineCreate,
    CoroutineResume,
    CoroutineRunning,
    CoroutineStatus,
    CoroutineWrap,
    CoroutineYield,
    DeepCopy,
    DeepMerge,
    Dofile,
    Getmetatable,
    Ipairs,
    IsEmpty,
    Merge,
    Next,
    Pairs,
    Pcall,
    Rawset,
    Require,
    Select,
    Setmetatable,
    ShallowCopy,
    Sort,
    StringDump,
    StringFind,
    StringFormat,
    StringGmatch,
    StringMatch,
    Type,
    Unpack,
    Validate,
    Xpcall,
}

impl Intrinsic {
    pub fn named(name: &str) -> Option<Intrinsic> {
        Some(match name {
            "append" => Intrinsic::Append,
            "append_all" => Intrinsic::AppendAll,
            "assert" => Intrinsic::Assert,
            "coroutine.create" => Intrinsic::CoroutineCreate,
            "coroutine.resume" => Intrinsic::CoroutineResume,
            "coroutine.running" => Intrinsic::CoroutineRunning,
            "coroutine.status" => Intrinsic::CoroutineStatus,
            "coroutine.wrap" => Intrinsic::CoroutineWrap,
            "coroutine.yield" => Intrinsic::CoroutineYield,
            "deep_copy" => Intrinsic::DeepCopy,
            "deep_merge" => Intrinsic::DeepMerge,
            "dofile" => Intrinsic::Dofile,
            "getmetatable" => Intrinsic::Getmetatable,
            "ipairs" => Intrinsic::Ipairs,
            "is_empty" => Intrinsic::IsEmpty,
            "merge" => Intrinsic::Merge,
            "next" => Intrinsic::Next,
            "pairs" => Intrinsic::Pairs,
            "pcall" => Intrinsic::Pcall,
            "rawset" => Intrinsic::Rawset,
            "require" => Intrinsic::Require,
            "select" => Intrinsic::Select,
            "setmetatable" => Intrinsic::Setmetatable,
            "shallow_copy" => Intrinsic::ShallowCopy,
            "sort" => Intrinsic::Sort,
            "string.dump" => Intrinsic::StringDump,
            "string.find" => Intrinsic::StringFind,
            "string.format" => Intrinsic::StringFormat,
            "string.gmatch" => Intrinsic::StringGmatch,
            "string.match" => Intrinsic::StringMatch,
            "type" => Intrinsic::Type,
            "unpack" => Intrinsic::Unpack,
            "validate" => Intrinsic::Validate,
            "xpcall" => Intrinsic::Xpcall,
            _ => return None,
        })
    }
}

/// What a function does, which its type does not say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Behavior {
    pub intrinsic: Option<Intrinsic>,
    /// The position of the argument that names something for the whole session.
    pub shares_name: Option<usize>,
    /// Whether it runs other code, which it does not name, before it returns.
    pub runs_code: bool,
    /// The positions of the arguments whose table it may change: it changes the first one
    /// that a call gives.
    pub writes: Vec<usize>,
}

/// The body of a function that a source defines.
#[derive(Clone)]
pub struct Body {
    pub file: Rc<super::program::File>,
    /// A function body or an arrow function.
    pub node: NodeId,
}

impl PartialEq for Body {
    fn eq(&self, other: &Body) -> bool {
        self.node == other.node && Rc::ptr_eq(&self.file, &other.file)
    }
}

impl Body {
    pub fn key(&self) -> BodyKey {
        (self.file.id, self.node)
    }
}

/// Tells one function body of the project from every other.
pub type BodyKey = (u32, NodeId);

#[derive(Clone, Default)]
pub struct Function {
    pub params: Vec<Param>,
    pub vararg: Option<Type>,
    /// How many of the last parameters come after `...`, as in `fun(...: T..., done: fun())`.
    /// It is None when the function has no `...`, or when its own source defines it.
    pub after_vararg: Option<usize>,
    /// The alternatives that it returns, or None until its body is read.
    pub rets: Option<Rc<Vec<Pack>>>,
    pub tparams: Vec<Type>,
    pub overloads: Vec<Type>,
    pub behavior: Option<Rc<Behavior>>,
    pub is_library: bool,
    /// Whether an annotation says that it may suspend the coroutine that calls it.
    pub is_async: bool,
    /// Whether calling it is only useful for what it returns.
    pub is_nodiscard: bool,
    /// What a true result says about an argument.
    pub cast: Option<(String, Type)>,
    /// The body that a function from `coroutine.wrap` runs.
    pub coroutine: Option<Type>,
    /// What runs its body, or None for a function that only a type describes.
    pub closure: Option<Closure>,
}

/// A body with what it needs to run, and what its runs found out.
#[derive(Clone)]
pub struct Closure {
    pub body: Body,
    pub env: Env,
    /// The type parameters that the body can use.
    pub vars: Vars,
    /// Whether no comment says what its `...` holds.
    pub has_untyped_rest: bool,
    /// Whether a comment gives what the function returns.
    pub stated: bool,
    /// What the place that the function is passed to takes: a function, or `any`.
    pub contextual: Option<Type>,
    /// The variable that always holds the function.
    pub name_of: Option<crate::parser::BindingId>,
    /// The `self` of a table's `__call`.
    pub receiver: Option<Param>,
    /// What has no value yet when a trial runs the body.
    pub lacks: Vec<Place>,
    /// Whether the body is being read now. A read of a method of a generic class makes a new
    /// copy of the method, so the copies share this, and a method that calls itself stops.
    pub is_running: Rc<Cell<bool>>,
    /// What the body ran for, if it did. It is `Report` when what is wrong is in the findings.
    pub ran: Option<Mode>,
}

impl Closure {
    /// Whether a source defines the function with a `:`, so that its body has a `self`.
    pub fn is_method(&self) -> bool {
        self.body.file.source.names.self_of.contains_key(&self.body.node)
    }
}

impl Function {
    pub fn has_self(&self) -> bool {
        self.params.first().is_some_and(|param| param.name == "self")
    }

    pub fn body(&self) -> Option<&Body> {
        self.closure.as_ref().map(|closure| &closure.body)
    }

    pub fn is_method(&self) -> bool {
        self.closure.as_ref().is_some_and(Closure::is_method)
    }

    /// The closure of a function whose body is about to run.
    pub fn closure_mut(&mut self) -> &mut Closure {
        self.closure.as_mut().expect("only a function with a body runs")
    }
}

/// A table whose fields a source or a comment lists.
#[derive(Default)]
pub struct Shape {
    pub fields: RefCell<Fields>,
    pub index: RefCell<Vec<Entry>>,
    /// Whether assignments may add fields.
    pub open: bool,
    /// Where missing fields are looked up.
    pub meta: RefCell<Option<Type>>,
    /// What calling the table calls.
    pub call: RefCell<Option<Type>>,
    /// What a prototype table makes. A table does not keep what it makes alive.
    pub instance: RefCell<Option<Weak<TypeData>>>,
    /// The file and the run of a function that made it, and how deep in branches.
    pub made: Cell<Option<Made>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Made {
    pub file: u32,
    pub frame: u32,
    pub depth: u32,
}

/// What a type says about its values.
#[derive(Clone)]
pub enum Kind {
    Any,
    Unknown,
    Never,
    Nil,
    Boolean,
    Number,
    Integer,
    String,
    Table,
    Function,
    /// With the body that it runs, when that is known.
    Thread(Option<Type>),
    Userdata,
    Lightuserdata,
    /// What `ffi` makes. Only `unknown` holds it, because the types of `ffi` say `any`.
    Cdata,
    Literal(Key),
    /// A type parameter.
    Var { name: String, bound: RefCell<Option<Type>>, variadic: Cell<bool>, limits: RefCell<Option<Limits>> },
    Array(Type),
    Map(Type, Type),
    Tuple(Pack),
    /// Several types in the place of one, for a variadic type parameter.
    Pack(Pack),
    Class(Rc<ClassDecl>, Vec<Type>),
    /// An alias that names itself.
    Ref(Rc<AliasDecl>, Vec<Type>),
    /// A global path that has members, such as `vim.api`.
    Namespace(String),
    Union(Vec<Type>),
    Intersection(Vec<Type>),
    Template(Type),
    Keyof(Type),
    /// `T[K]`, before both are known.
    Access(Type, Type),
    /// `{ [K in keyof T]: V }`
    Mapped { key: Type, keys: Type, val: Type },
    Shape(Rc<Shape>),
    Fn(Rc<RefCell<Function>>),
    /// `Readonly<T>`, before `T` is known.
    Readonly,
}

/// What a call has learned about one of its type parameters, until it solves it.
#[derive(Clone, Default)]
pub struct Limits {
    /// The types of the values that go into it.
    pub lower: Vec<Type>,
    /// The types that take its values.
    pub upper: Vec<Type>,
}

pub struct TypeData {
    /// Types are numbered in the order in which they are made.
    pub id: u32,
    pub kind: Kind,
    /// What `Readonly` is around, on a type with that mark.
    pub writable: Option<Type>,
}

#[derive(Clone)]
pub struct Type(pub(super) Rc<TypeData>);

impl Deref for Type {
    type Target = TypeData;
    fn deref(&self) -> &TypeData {
        &self.0
    }
}

impl PartialEq for Type {
    fn eq(&self, other: &Type) -> bool {
        self.id == other.id
    }
}

impl Eq for Type {}

impl std::hash::Hash for Type {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl PartialOrd for Type {
    fn partial_cmp(&self, other: &Type) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Type {
    fn cmp(&self, other: &Type) -> std::cmp::Ordering {
        self.id.cmp(&other.id)
    }
}

impl std::fmt::Debug for Type {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "type {}", self.id)
    }
}

macro_rules! is_kind {
    ($($name:ident => $kind:pat,)*) => {
        $(pub fn $name(&self) -> bool { matches!(self.kind, $kind) })*
    };
}

impl Type {
    is_kind! {
        is_any => Kind::Any,
        is_unknown => Kind::Unknown,
        is_never => Kind::Never,
        is_nil => Kind::Nil,
        is_string => Kind::String,
        is_number => Kind::Number,
        is_cdata => Kind::Cdata,
        is_plain_table => Kind::Table,
        is_plain_function => Kind::Function,
        is_union => Kind::Union(_),
        is_var => Kind::Var { .. },
        is_readonly_mark => Kind::Readonly,
        is_fn => Kind::Fn(_),
        is_array => Kind::Array(_),
        is_template => Kind::Template(_),
        is_namespace => Kind::Namespace(_),
    }

    /// Whether indexing a value of this type raises an error, whatever the key is.
    pub fn rejects_index(&self) -> bool {
        use Kind::*;
        match &self.kind {
            Nil | Boolean | Number | Integer | Function | Fn(_) | Thread(_) | Lightuserdata => true,
            Literal(value) => !matches!(value, Key::String(_)),
            _ => false,
        }
    }

    pub fn literal(&self) -> Option<&Key> {
        match &self.kind {
            Kind::Literal(value) => Some(value),
            _ => None,
        }
    }

    pub fn string_literal(&self) -> Option<&[u8]> {
        match self.literal()? {
            Key::String(text) => Some(text),
            _ => None,
        }
    }

    pub fn function(&self) -> Option<Ref<'_, Function>> {
        match &self.kind {
            Kind::Fn(function) => Some(function.borrow()),
            _ => None,
        }
    }

    pub fn function_mut(&self) -> Option<RefMut<'_, Function>> {
        match &self.kind {
            Kind::Fn(function) => Some(function.borrow_mut()),
            _ => None,
        }
    }

    pub fn shape(&self) -> Option<&Rc<Shape>> {
        match &self.kind {
            Kind::Shape(shape) => Some(shape),
            _ => None,
        }
    }

    /// The shape, when assignments may add fields to it.
    pub fn open_shape(&self) -> Option<&Rc<Shape>> {
        self.shape().filter(|shape| shape.open)
    }

    pub fn class(&self) -> Option<&Rc<ClassDecl>> {
        match &self.kind {
            Kind::Class(decl, _) => Some(decl),
            _ => None,
        }
    }

    /// Whether it is a type parameter such as `K: keyof T`.
    pub fn is_key(&self) -> bool {
        self.is_var() && self.bound().is_some_and(|bound| matches!(bound.kind, Kind::Keyof(_)))
    }

    pub fn is_variadic(&self) -> bool {
        matches!(&self.kind, Kind::Var { variadic, .. } if variadic.get())
    }

    /// Whether what it is depends on a type parameter that is not solved yet.
    pub fn waits_for_solution(&self) -> bool {
        matches!(self.kind, Kind::Keyof(_) | Kind::Access(..) | Kind::Mapped { .. })
    }

    /// Whether it is a type parameter that a call has still to solve.
    pub fn is_unsolved(&self) -> bool {
        matches!(&self.kind, Kind::Var { limits, .. } if limits.borrow().is_some())
    }

    pub fn bound(&self) -> Option<Type> {
        match &self.kind {
            Kind::Var { bound, .. } => bound.borrow().clone(),
            _ => None,
        }
    }

    /// The body of a function that a source defines.
    pub fn body(&self) -> Option<Body> {
        self.function()?.body().cloned()
    }

    pub fn behavior(&self) -> Option<Rc<Behavior>> {
        self.function()?.behavior.clone()
    }

    pub fn intrinsic(&self) -> Option<Intrinsic> {
        self.behavior()?.intrinsic
    }

    /// The body that a thread, or a function from `coroutine.wrap`, runs.
    pub fn coroutine(&self) -> Option<Type> {
        match &self.kind {
            Kind::Thread(body) => body.clone(),
            _ => self.function()?.coroutine.clone(),
        }
    }

    /// Whether `test` says yes to one of the types that this one is written with. A table without
    /// a declared type has none.
    pub(super) fn has_part(&self, test: &mut dyn FnMut(&Type) -> bool) -> bool {
        let in_pack =
            |pack: &Pack, test: &mut dyn FnMut(&Type) -> bool| pack.items.iter().chain(&pack.rest).any(test);
        if self.writable.as_ref().is_some_and(&mut *test) {
            return true;
        }
        match &self.kind {
            Kind::Union(list) | Kind::Intersection(list) | Kind::Class(_, list) | Kind::Ref(_, list) => {
                list.iter().any(test)
            }
            Kind::Array(item) | Kind::Template(item) | Kind::Keyof(item) => test(item),
            Kind::Map(key, val) | Kind::Access(key, val) => test(key) || test(val),
            Kind::Mapped { key, keys, val } => test(key) || test(keys) || test(val),
            Kind::Tuple(pack) | Kind::Pack(pack) => in_pack(pack, test),
            Kind::Fn(function) => {
                let function = function.borrow().clone();
                function.vararg.iter().any(&mut *test)
                    || function.params.iter().filter_map(|param| param.ty.as_ref()).any(&mut *test)
                    || function.rets.iter().flat_map(|rets| rets.iter()).any(|pack| in_pack(pack, test))
                    || function.overloads.iter().any(test)
            }
            Kind::Shape(shape) if !shape.open => {
                shape.fields.borrow().values().any(|field| test(&field.ty))
                    || shape.index.borrow().iter().any(|entry| test(&entry.key) || test(&entry.val))
            }
            _ => false,
        }
    }

    /// The alias that this stands for, also through `Readonly`.
    fn alias(&self) -> Option<&Rc<AliasDecl>> {
        let inner = match &self.writable {
            Some(writable) if self.is_readonly_mark() => writable,
            _ => self,
        };
        match &inner.kind {
            Kind::Ref(decl, _) => Some(decl),
            _ => None,
        }
    }

    /// Whether it is an alias that is still being read, so it cannot be opened.
    fn is_pending(&self) -> bool {
        self.alias().is_some_and(|alias| alias.pending.get())
    }

    /// Whether it is an alias that is not opened, or has one as an alternative. Such an alias can
    /// contain itself.
    fn names_alias(&self) -> bool {
        match &self.kind {
            Kind::Ref(..) => true,
            Kind::Union(members) => members.iter().any(|member| matches!(member.kind, Kind::Ref(..))),
            _ => false,
        }
    }

    /// Whether it has every kind of table under it.
    fn is_table_kind(&self) -> bool {
        use Kind::*;
        matches!(self.kind, Array(_) | Map(..) | Tuple(_) | Class(..) | Shape(_) | Table)
    }
}

/// What makes two types the same one.
#[derive(PartialEq, Eq, Hash)]
enum Identity {
    Array(u32),
    Map(u32, u32),
    Access(u32, u32),
    Tuple(Vec<u32>, Option<u32>),
    Pack(Vec<u32>, Option<u32>),
    Class(u32, Vec<u32>),
    Ref(u32, Vec<u32>),
    Namespace(String),
    Union(Vec<u32>),
    Intersection(Vec<u32>),
    Readonly(u32),
    /// Its type parameters stay as they are.
    ReadonlyWithVars(u32),
}

/// The types that are only a name, and a few more that every check uses.
pub struct Basic {
    pub any: Type,
    pub unknown: Type,
    pub never: Type,
    pub nil: Type,
    pub boolean: Type,
    pub number: Type,
    pub integer: Type,
    pub string: Type,
    /// A table that nothing else is known about, which code reads as a `table<unknown, unknown>`.
    pub table: Type,
    pub function: Type,
    pub thread: Type,
    pub userdata: Type,
    pub lightuserdata: Type,
    /// Every kind of value, which together are `unknown`. No part holds another one.
    pub parts: Vec<Type>,
    /// What an `any` is after a test for a table, which stays as unchecked as the `any`.
    pub any_table: Type,
    /// The same after a test for a function.
    pub any_function: Type,
    /// What a failed `pcall` gives in place of a result.
    pub failure: Type,
    pub yes: Type,
    pub no: Type,
    pub this: Type,
    /// What `{}` is when nothing says what it stands for.
    pub no_fields: Type,
    pub text: Type,
}

pub struct Pool {
    next_id: Cell<u32>,
    /// A type that nothing uses any more leaves the pool, or each edit would add to it.
    known: RefCell<HashMap<Identity, Weak<TypeData>>>,
    /// How large the pool may grow before those types leave it.
    limit: Cell<usize>,
    /// These stay, because their order in a message is the order in which code first names
    /// them.
    literals: RefCell<BTreeMap<Key, Type>>,
    pub basic: Basic,
}

fn make(next_id: &Cell<u32>, kind: Kind, writable: Option<Type>) -> Type {
    next_id.set(next_id.get() + 1);
    Type(Rc::new(TypeData { id: next_id.get(), kind, writable }))
}

impl Pool {
    pub fn new() -> Pool {
        let next_id = Cell::new(0);
        let new = |kind| make(&next_id, kind, None);
        let (any, unknown, never, nil) = (new(Kind::Any), new(Kind::Unknown), new(Kind::Never), new(Kind::Nil));
        let (boolean, number, integer) = (new(Kind::Boolean), new(Kind::Number), new(Kind::Integer));
        let (string, function) = (new(Kind::String), new(Kind::Function));
        let fields = new(Kind::Map(unknown.clone(), unknown.clone()));
        let table = make(&next_id, Kind::Table, Some(fields.clone()));
        let any_table = new(Kind::Map(any.clone(), any.clone()));
        let rets = Some(Rc::new(vec![Pack::repeating(any.clone())]));
        let function_of_any = Function { vararg: Some(any.clone()), rets, ..Function::default() };
        let any_function = new(Kind::Fn(Rc::new(RefCell::new(function_of_any))));
        let (thread, userdata) = (new(Kind::Thread(None)), new(Kind::Userdata));
        let (lightuserdata, failure) = (new(Kind::Lightuserdata), new(Kind::Any));
        let parts = [&nil, &boolean, &number, &string, &table, &function, &thread, &userdata, &new(Kind::Cdata)];
        let parts = parts.map(Type::clone).to_vec();
        let (yes, no) = (new(Kind::Literal(Key::Boolean(true))), new(Kind::Literal(Key::Boolean(false))));
        let this = new(Kind::Var {
            name: "self".into(),
            bound: RefCell::default(),
            variadic: Cell::new(false),
            limits: RefCell::default(),
        });
        let no_fields = new(Kind::Shape(Rc::default()));
        let text_members = vec![number.clone(), string.clone()];
        let text = new(Kind::Union(text_members));
        let known = [
            (Identity::Union(vec![number.id, string.id]), &text),
            (Identity::Map(unknown.id, unknown.id), &fields),
            (Identity::Map(any.id, any.id), &any_table),
        ];
        let literals = [(Key::Boolean(true), yes.clone()), (Key::Boolean(false), no.clone())];
        Pool {
            known: RefCell::new(HashMap::from(known.map(|(identity, t)| (identity, Rc::downgrade(&t.0))))),
            limit: Cell::new(1 << 16),
            literals: RefCell::new(BTreeMap::from(literals)),
            next_id,
            basic: Basic {
                any, unknown, never, nil, boolean, number, integer, string, table, function, thread, userdata,
                lightuserdata, parts, any_table, any_function, failure, yes, no, this, no_fields, text,
            },
        }
    }
}

impl Default for Pool {
    fn default() -> Pool {
        Pool::new()
    }
}

/// What tells one list of types from another.
pub fn ids(list: &[Type]) -> Vec<u32> {
    list.iter().map(|t| t.id).collect()
}

fn whole(value: f64) -> bool {
    value % 1.0 == 0.0
}

impl Checker {
    pub fn basic(&self) -> &Basic {
        &self.pool.basic
    }

    pub fn any(&self) -> Type {
        self.pool.basic.any.clone()
    }

    pub fn nil(&self) -> Type {
        self.pool.basic.nil.clone()
    }

    pub fn never(&self) -> Type {
        self.pool.basic.never.clone()
    }

    pub fn unknown(&self) -> Type {
        self.pool.basic.unknown.clone()
    }

    pub fn integer(&self) -> Type {
        self.pool.basic.integer.clone()
    }

    /// A type that no other one is the same as.
    pub fn new_type(&self, kind: Kind) -> Type {
        let can_hold_itself = matches!(kind, Kind::Fn(_) | Kind::Shape(_) | Kind::Var { .. });
        let made = make(&self.pool.next_id, kind, None);
        if can_hold_itself {
            self.signals.own(&made);
        }
        made
    }

    pub fn new_fn(&self, function: Function) -> Type {
        self.new_type(Kind::Fn(Rc::new(RefCell::new(function))))
    }

    pub fn new_shape(&self, fields: Fields, index: Vec<Entry>) -> Type {
        let shape = Shape { fields: RefCell::new(fields), index: RefCell::new(index), ..Shape::default() };
        self.new_type(Kind::Shape(Rc::new(shape)))
    }

    pub fn new_var(&self, name: &str, variadic: bool) -> Type {
        self.new_type(Kind::Var {
            name: name.to_string(),
            bound: RefCell::default(),
            variadic: Cell::new(variadic),
            limits: RefCell::default(),
        })
    }

    fn intern(&self, identity: Identity, kind: impl FnOnce() -> (Kind, Option<Type>)) -> Type {
        if let Some(known) = self.pool.known.borrow().get(&identity).and_then(Weak::upgrade) {
            return Type(known);
        }
        let (kind, writable) = kind();
        let made = make(&self.pool.next_id, kind, writable);
        let mut known = self.pool.known.borrow_mut();
        known.insert(identity, Rc::downgrade(&made.0));
        if known.len() > self.pool.limit.get() {
            known.retain(|_, t| t.strong_count() > 0);
            self.pool.limit.set((known.len() * 2).max(1 << 16));
        }
        made
    }

    pub fn literal(&self, value: Key) -> Type {
        if let Some(known) = self.pool.literals.borrow().get(&value) {
            return known.clone();
        }
        let made = self.new_type(Kind::Literal(value.clone()));
        self.pool.literals.borrow_mut().insert(value, made.clone());
        made
    }

    pub fn text_literal(&self, text: impl Into<Vec<u8>>) -> Type {
        self.literal(Key::String(text.into()))
    }

    pub fn array(&self, item: Type) -> Type {
        self.intern(Identity::Array(item.id), || (Kind::Array(item), None))
    }

    /// A table never holds nil, so reading a missing key is what gives nil.
    pub fn map(&self, key: Type, val: Type) -> Type {
        let val = if matches!(val.kind, Kind::Ref(..) | Kind::Unknown) { val } else { self.non_nil(&val) };
        self.intern(Identity::Map(key.id, val.id), || (Kind::Map(key, val), None))
    }

    pub fn tuple(&self, pack: Pack) -> Type {
        let identity = Identity::Tuple(ids(&pack.items), pack.rest.as_ref().map(|rest| rest.id));
        self.intern(identity, || (Kind::Tuple(pack), None))
    }

    /// Several types in the place of one, for a variadic type parameter.
    pub fn pack(&self, pack: Pack) -> Type {
        let identity = Identity::Pack(ids(&pack.items), pack.rest.as_ref().map(|rest| rest.id));
        self.intern(identity, || (Kind::Pack(pack), None))
    }

    pub fn class(&self, decl: &Rc<ClassDecl>, mut args: Vec<Type>) -> Type {
        if let Some(last) = args.last().cloned()
            && let Kind::Pack(Pack { items, rest: None }) = &last.kind
        {
            args.pop();
            args.extend(items.iter().cloned());
        }
        self.intern(Identity::Class(decl.id, ids(&args)), || (Kind::Class(decl.clone(), args), None))
    }

    /// `T[K]`, which stays as it is until a call solves both.
    pub fn access(&self, object: Type, key: Type) -> Type {
        self.intern(Identity::Access(object.id, key.id), || (Kind::Access(object, key), None))
    }

    /// An alias that names itself, read only when something looks inside it.
    pub fn reference(&self, decl: &Rc<AliasDecl>, args: Vec<Type>) -> Type {
        self.intern(Identity::Ref(decl.id, ids(&args)), || (Kind::Ref(decl.clone(), args), None))
    }

    pub fn namespace(&self, path: &str) -> Type {
        self.intern(Identity::Namespace(path.into()), || (Kind::Namespace(path.into()), None))
    }

    /// What an alias stands for.
    pub fn force(&self, t: &Type) -> Type {
        let mut t = t.clone();
        while let Kind::Ref(decl, args) = &t.kind {
            self.count_work();
            t = self.expand(decl, args);
        }
        match &t.writable {
            Some(writable) if t.is_readonly_mark() && writable.names_alias() => {
                self.readonly(&self.force(writable))
            }
            _ => t,
        }
    }

    /// The type `t` with every table in it marked as one that cannot be written through this
    /// name. The fields of a class or a shape get the mark when something reads them, because
    /// such a type can contain itself.
    pub fn readonly(&self, t: &Type) -> Type {
        self.mark_readonly(t, false)
    }

    /// The same, but a type parameter stays as it is.
    pub fn readonly_with_vars(&self, t: &Type) -> Type {
        self.mark_readonly(t, true)
    }

    fn mark_readonly(&self, t: &Type, keeps_vars: bool) -> Type {
        if t.writable.is_some() {
            return t.clone();
        }
        let t = if t.is_pending() { t.clone() } else { self.force(t) };
        let mark_all = |list: &[Type]| list.iter().map(|member| self.mark_readonly(member, keeps_vars)).collect();
        match &t.kind {
            Kind::Union(members) => return self.union(mark_all(members)),
            Kind::Intersection(members) => return self.intersection(mark_all(members)),
            Kind::Var { .. } if keeps_vars => return t,
            Kind::Var { .. } | Kind::Ref(..) | Kind::Access(..) | Kind::Mapped { .. } => {
                return self.readonly_mark(&t);
            }
            _ if !t.is_table_kind() => return t,
            _ => {}
        }
        let mark = |inner: &Type| {
            if inner.names_alias() { self.readonly_mark(inner) } else { self.mark_readonly(inner, keeps_vars) }
        };
        let kind = match &t.kind {
            Kind::Array(item) => Kind::Array(mark(item)),
            Kind::Map(key, val) => Kind::Map(key.clone(), mark(val)),
            Kind::Tuple(pack) => Kind::Tuple(Pack {
                rest: pack.rest.as_ref().map(mark),
                items: pack.items.iter().map(mark).collect(),
            }),
            kind => kind.clone(),
        };
        let identity = if keeps_vars { Identity::ReadonlyWithVars(t.id) } else { Identity::Readonly(t.id) };
        self.intern(identity, || (kind, Some(t.clone())))
    }

    fn readonly_mark(&self, t: &Type) -> Type {
        self.intern(Identity::Readonly(t.id), || (Kind::Readonly, Some(t.clone())))
    }

    /// `t` without the mark of `readonly`.
    pub fn writable(&self, t: &Type) -> Type {
        if let Some(writable) = &t.writable {
            return writable.clone();
        }
        let (Kind::Union(members) | Kind::Intersection(members)) = &t.kind else { return t.clone() };
        let without: Vec<Type> = members.iter().map(|member| self.writable(member)).collect();
        if without == *members {
            return t.clone();
        }
        if t.is_union() { self.union(without) } else { self.intersection(without) }
    }

    /// Whether a value of the type `t` may be a table that must not be written.
    pub fn is_readonly(&self, t: &Type) -> bool {
        self.writable(t) != *t
    }

    fn flatten(&self, t: &Type, out: &mut Vec<Type>, seen: &mut HashSet<u32>) {
        if !seen.insert(t.id) {
            return;
        }
        let opened = if t.is_pending() { t.clone() } else { self.force(t) };
        if let Kind::Union(members) = &opened.kind {
            members.iter().for_each(|member| self.flatten(member, out, seen));
            return;
        }
        if !opened.is_never() && (opened == *t || seen.insert(opened.id)) {
            out.push(opened);
        }
    }

    /// Literals disappear into their base type, and anything into `any`.
    pub fn union(&self, mut list: Vec<Type>) -> Type {
        if list.len() == 1 {
            return list.remove(0);
        }
        let basic = self.basic();
        let (mut flat, mut seen) = (Vec::new(), HashSet::new());
        for t in &list {
            self.flatten(t, &mut flat, &mut seen);
        }
        let both = seen.contains(&basic.yes.id) && seen.contains(&basic.no.id);
        let has = |is: fn(&Kind) -> bool| flat.iter().any(|t| is(&t.kind));
        if has(|kind| matches!(kind, Kind::Any)) {
            // `any` hides every other type, except that a value may be missing.
            if !has(|kind| matches!(kind, Kind::Nil)) {
                return basic.any.clone();
            }
            let members = vec![basic.any.clone(), basic.nil.clone()];
            return self.intern(Identity::Union(ids(&members)), || (Kind::Union(members), None));
        }
        let is_part = |part: &Type| seen.contains(&part.id) || part == &basic.boolean && both;
        if has(|kind| matches!(kind, Kind::Unknown)) || basic.parts.iter().all(is_part) {
            return basic.unknown.clone();
        }
        let has_number = has(|kind| matches!(kind, Kind::Number));
        let has_integer = has(|kind| matches!(kind, Kind::Integer));
        let has_string = has(|kind| matches!(kind, Kind::String));
        let has_boolean = has(|kind| matches!(kind, Kind::Boolean));
        flat.retain(|t| match &t.kind {
            Kind::Literal(Key::String(_)) => !has_string,
            Kind::Literal(Key::Number(value)) => !(has_number || has_integer && whole(*value)),
            Kind::Literal(Key::Boolean(_)) => !(has_boolean || both),
            Kind::Integer => !has_number,
            _ => true,
        });
        if both && !has_boolean {
            flat.push(basic.boolean.clone());
        }
        match flat.len() {
            0 => return basic.never.clone(),
            1 => return flat.remove(0),
            _ => flat.sort(),
        }
        self.intern(Identity::Union(ids(&flat)), || (Kind::Union(flat), None))
    }

    pub fn either(&self, a: &Type, b: &Type) -> Type {
        if a == b { a.clone() } else { self.union(vec![a.clone(), b.clone()]) }
    }

    pub fn intersection(&self, mut list: Vec<Type>) -> Type {
        if list.len() == 1 {
            return list.remove(0);
        }
        self.intern(Identity::Intersection(ids(&list)), || (Kind::Intersection(list), None))
    }

    pub fn optional(&self, t: &Type) -> Type {
        self.either(t, &self.basic().nil)
    }

    pub fn optional_if(&self, t: Type, is_optional: bool) -> Type {
        if is_optional { self.optional(&t) } else { t }
    }

    /// The alternatives of `t`, which is its own only one unless it is a union, as `unknown` is.
    pub fn members(&self, t: &Type) -> Vec<Type> {
        let t = self.force(t);
        match &t.kind {
            Kind::Never => Vec::new(),
            Kind::Unknown => self.basic().parts.clone(),
            Kind::Union(members) => {
                let can_open = |member: &Type| member.alias().is_some_and(|alias| !alias.pending.get());
                if members.iter().any(can_open) {
                    return self.members(&self.union(members.clone()));
                }
                members.clone()
            }
            _ => vec![t],
        }
    }

    /// The union of what `keep` gives for each alternative.
    pub fn filter_map(&self, t: &Type, keep: impl FnMut(&Type) -> Option<Type>) -> Type {
        self.union(self.members(t).iter().filter_map(keep).collect())
    }

    pub fn filter(&self, t: &Type, mut keep: impl FnMut(&Type) -> bool) -> Type {
        self.filter_map(t, |member| keep(member).then(|| member.clone()))
    }

    /// Whether `t` is `unknown`, or what tests have left of it, so that it still can be a `cdata`.
    pub fn is_untested(&self, t: &Type) -> bool {
        let members = self.members(t);
        members.len() > 1 && members.iter().any(Type::is_cdata)
    }

    pub fn has_nil(&self, t: &Type) -> bool {
        self.members(t).iter().any(Type::is_nil)
    }

    pub fn non_nil(&self, t: &Type) -> Type {
        if self.has_nil(t) { self.filter(t, |member| !member.is_nil()) } else { t.clone() }
    }

    pub fn truthy(&self, t: &Type) -> Type {
        let Basic { yes, no, .. } = self.basic();
        self.filter_map(t, |member| match member.kind {
            Kind::Nil => None,
            Kind::Boolean => Some(yes.clone()),
            _ => (member != no).then(|| member.clone()),
        })
    }

    pub fn falsy(&self, t: &Type) -> Type {
        let no = &self.basic().no;
        self.filter_map(t, |member| match member.kind {
            Kind::Nil | Kind::Any => Some(member.clone()),
            Kind::Var { .. } => {
                let may_be = member.bound().is_none_or(|bound| !self.falsy(&bound).is_never());
                may_be.then(|| member.clone())
            }
            Kind::Boolean => Some(no.clone()),
            _ => (member == no).then(|| member.clone()),
        })
    }

    /// The type of a place that may later hold another value of the same kind.
    pub fn widen(&self, t: &Type) -> Type {
        let basic = self.basic();
        self.filter_map(t, |member| {
            let base = match member.literal() {
                None => member,
                Some(Key::Number(value)) if whole(*value) => &basic.integer,
                Some(Key::Number(_)) => &basic.number,
                Some(Key::String(_)) => &basic.string,
                Some(Key::Boolean(_)) => &basic.boolean,
            };
            Some(base.clone())
        })
    }

    /// What the value at position `i`, from 0, of any of `packs` can be.
    pub fn at(&self, packs: &[Pack], i: usize) -> Type {
        let basic = self.basic();
        let alternatives = packs.iter().map(|pack| {
            let t = match (pack.items.get(i), &pack.rest) {
                (Some(t), _) => t.clone(),
                (None, Some(rest)) if rest.is_any() => basic.any.clone(),
                (None, Some(rest)) => self.optional(rest),
                (None, None) => basic.nil.clone(),
            };
            // An error can be any value, so until the code tests whether the call failed, it
            // knows nothing about the value.
            if t == basic.failure && packs.len() > 1 { basic.unknown.clone() } else { t }
        });
        self.union(alternatives.collect())
    }

    /// The value at position `i` of one pack, where a later one is not optional.
    pub fn value_at(&self, pack: &Pack, i: usize) -> Type {
        pack.items.get(i).or(pack.rest.as_ref()).cloned().unwrap_or_else(|| self.nil())
    }
}

/// How types look in a message.
impl Checker {
    pub fn show(&self, t: &Type) -> String {
        self.show_at(t, 0)
    }

    fn show_pack(&self, pack: &Pack, depth: u32) -> String {
        let mut out: Vec<String> = pack.items.iter().map(|t| self.show_at(t, depth)).collect();
        out.extend(pack.rest.iter().map(|rest| self.show_at(rest, depth) + "..."));
        out.join(", ")
    }

    /// Each parameter of a function as code, with `...` in its place.
    pub fn show_params(&self, function: &Function, depth: u32) -> Vec<String> {
        let show = |param: &Param| {
            let ty = param.ty.as_ref().map(|t| format!(": {}", self.show_at(t, depth)));
            format!("{}{}{}", param.name, if param.optional { "?" } else { "" }, ty.unwrap_or_default())
        };
        let mut params: Vec<String> = function.params.iter().map(show).collect();
        if function.vararg.is_some() {
            params.insert(params.len() - function.after_vararg.unwrap_or(0), "...".into());
        }
        params
    }

    fn show_named(&self, name: &str, args: &[Type], depth: u32) -> String {
        if args.is_empty() {
            return name.to_string();
        }
        format!("{name}<{}>", self.show_pack(&Pack::of(args.to_vec()), depth))
    }

    /// What is left of `unknown`, by what tests ruled out, which is shorter than what they left.
    fn show_untested(&self, t: &Type) -> Option<String> {
        if !self.is_untested(t) {
            return None;
        }
        let Basic { boolean, yes, no, parts, .. } = self.basic();
        let kinds = parts.iter().filter(|part| *part != boolean).chain([no, yes]);
        let (left, out): (Vec<&Type>, Vec<&Type>) = kinds.partition(|kind| self.is_sub(kind, t));
        if out.len() > left.len() || !self.is_sub(t, &self.union(left.into_iter().cloned().collect())) {
            return None;
        }
        let out = self.members(&self.union(out.into_iter().cloned().collect()));
        Some(format!("unknown except {}", out.iter().map(|kind| self.show(kind)).collect::<Vec<_>>().join("|")))
    }

    fn show_union(&self, members: &[Type], depth: u32) -> String {
        let (nils, others): (Vec<&Type>, Vec<&Type>) = members.iter().partition(|member| member.is_nil());
        let mut out: Vec<String> = Vec::new();
        for member in others {
            let text = self.show_at(member, depth);
            let text = if member.is_fn() { format!("({text})") } else { text };
            // Two comments that say the same make two types, which read as one.
            if !out.contains(&text) {
                out.push(text);
            }
        }
        if out.len() > 6 {
            out.truncate(6);
            out.push("...".into());
        }
        let text = out.join("|");
        match (nils.is_empty(), out.len()) {
            (true, _) => text,
            (false, 0 | 1) => text + "?",
            (false, _) => format!("({text})?"),
        }
    }

    /// Every way that a function returns: `string|integer`, or `(nil, string)|(integer)` for several values.
    fn show_returns(&self, packs: &[Pack], depth: u32) -> String {
        if let [only] = packs {
            return self.show_pack(only, depth);
        }
        if packs.iter().all(|pack| pack.items.len() < 2 && pack.rest.is_none()) {
            let values = packs.iter().map(|pack| pack.items.first().unwrap_or(&self.basic().nil).clone());
            return self.show_at(&self.union(values.collect()), depth);
        }
        packs.iter().map(|pack| format!("({})", self.show_pack(pack, depth))).collect::<Vec<_>>().join("|")
    }

    fn show_function(&self, function: &Function, depth: u32) -> String {
        let rets = function.rets.as_ref().map(|rets| self.show_returns(rets, depth)).unwrap_or_default();
        format!(
            "{}fun({}){}",
            if function.is_async { "async " } else { "" },
            self.show_params(function, depth).join(", "),
            if rets.is_empty() { rets } else { format!(": {rets}") },
        )
    }

    fn show_shape(&self, shape: &Shape, depth: u32) -> String {
        let mut out: Vec<String> = Vec::new();
        for (name, field) in shape.fields.borrow().iter() {
            let optional = if field.optional { "?" } else { "" };
            out.push(format!("{}{optional}: {}", key_text(name), self.show_at(&field.ty, depth)));
        }
        out.sort();
        if out.len() > 5 {
            out.truncate(4);
            out.push("...".into());
        }
        for entry in shape.index.borrow().iter() {
            out.push(format!("[{}]: {}", self.show_at(&entry.key, depth), self.show_at(&entry.val, depth)));
        }
        if out.is_empty() { "{}".into() } else { format!("{{ {} }}", out.join(", ")) }
    }

    fn show_at(&self, t: &Type, depth: u32) -> String {
        let depth = depth + 1;
        if depth > 4 {
            return "...".into();
        }
        if let Some(writable) = t.writable.as_ref().filter(|_| !t.is_plain_table()) {
            return format!("Readonly<{}>", self.show_at(writable, depth - 1));
        }
        let wrapped = |inner: &Type| {
            let text = self.show_at(inner, depth);
            let needs_parens = matches!(inner.kind, Kind::Union(_) | Kind::Intersection(_) | Kind::Fn(_));
            if needs_parens { format!("({text})") } else { text }
        };
        match &t.kind {
            Kind::Any => "any".into(),
            Kind::Unknown => "unknown".into(),
            Kind::Never => "never".into(),
            Kind::Nil => "nil".into(),
            Kind::Boolean => "boolean".into(),
            Kind::Number => "number".into(),
            Kind::Integer => "integer".into(),
            Kind::String => "string".into(),
            Kind::Table => "table".into(),
            Kind::Function => "function".into(),
            Kind::Thread(_) => "thread".into(),
            Kind::Userdata => "userdata".into(),
            Kind::Lightuserdata => "lightuserdata".into(),
            Kind::Cdata => "cdata".into(),
            Kind::Template(_) => "template".into(),
            Kind::Keyof(_) => "keyof".into(),
            Kind::Access(..) => "access".into(),
            Kind::Mapped { .. } => "mapped".into(),
            Kind::Readonly => "readonly".into(),
            Kind::Literal(Key::String(text)) => format!("'{}'", String::from_utf8_lossy(text)),
            Kind::Literal(value) => key_text(value),
            Kind::Array(item) => wrapped(item) + "[]",
            Kind::Map(key, val) => format!("table<{}, {}>", self.show_at(key, depth), self.show_at(val, depth)),
            Kind::Tuple(pack) => format!("[{}]", self.show_pack(pack, depth)),
            Kind::Pack(pack) => self.show_pack(pack, depth),
            Kind::Class(decl, args) => self.show_named(&decl.name, args, depth),
            Kind::Ref(decl, args) => self.show_named(&decl.name, args, depth),
            Kind::Var { name, variadic, .. } => format!("{name}{}", if variadic.get() { "..." } else { "" }),
            Kind::Namespace(path) => path.clone(),
            Kind::Union(members) => self.show_untested(t).unwrap_or_else(|| self.show_union(members, depth)),
            Kind::Intersection(members) => members.iter().map(wrapped).collect::<Vec<_>>().join(" & "),
            Kind::Shape(shape) => self.show_shape(shape, depth),
            Kind::Fn(function) => {
                let function = function.borrow();
                let mut calls = vec![self.show_function(&function, depth)];
                if function.closure.is_none() {
                    calls.extend(function.overloads.iter().map(|overload| self.show_at(overload, depth - 1)));
                }
                calls.join("|")
            }
        }
    }
}

impl TypeData {
    /// Empties a type that nothing uses any more. A type can hold itself, as a function does
    /// that calls itself, and such a circle would keep its memory.
    pub(super) fn release(&self) {
        match &self.kind {
            Kind::Fn(function) => *function.borrow_mut() = Function::default(),
            Kind::Shape(shape) => {
                shape.fields.borrow_mut().clear();
                shape.index.borrow_mut().clear();
                *shape.meta.borrow_mut() = None;
                *shape.call.borrow_mut() = None;
            }
            Kind::Var { bound, limits, .. } => {
                *bound.borrow_mut() = None;
                *limits.borrow_mut() = None;
            }
            _ => {}
        }
    }
}

impl ClassDecl {
    /// Empties a declaration that nothing uses any more, because a class can name itself.
    pub(super) fn release(&self) {
        self.cache.borrow_mut().clear();
        *self.parents.borrow_mut() = None;
        *self.index.borrow_mut() = None;
        *self.call.borrow_mut() = None;
    }
}

impl AliasDecl {
    /// Empties a declaration that nothing uses any more, because an alias can name itself.
    pub(super) fn release(&self) {
        self.expanded.borrow_mut().clear();
        if let Expansion::Written { body, .. } = &self.expansion {
            *body.borrow_mut() = None;
        }
    }
}

/// A key as Lua's `tostring` writes it.
pub fn key_text(key: &Key) -> String {
    match key {
        Key::String(text) => String::from_utf8_lossy(text).into_owned(),
        Key::Number(value) => crate::number::format_g(*value, 14),
        Key::Boolean(value) => value.to_string(),
    }
}
