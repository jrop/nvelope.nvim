//! Runs a source without its values: it follows the types of its variables and fields through
//! each branch, loop, and call, and reports what does not fit.
mod assign;
mod calls;
mod casts;
mod expressions;
mod functions;
mod log;
mod narrow;
mod proofs;
mod special;
mod statements;
mod tables;
mod trial;

use super::Checker;
pub use log::Log;
use super::finding::{Code, Finding};
use super::layer::Layer;
use super::place::Place;
use super::program::{File, constant};
use super::reach::FieldRead;
use super::relate::AddedLimit;
use super::state::{Branches, Change, Dead, Effects, State, Told};
use proofs::{Proof, Tried};
use super::types::{BodyKey, Fields, Intrinsic, Pack, Type, Vars};
use super::disable;
use crate::literal::Key;
use crate::parser::{BindingId, Edit, Kind, NodeId, Op, Span, Tree};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

/// One function that a body calls, or gives to the function that it calls.
#[derive(Clone)]
struct Call {
    callee: Type,
    /// The function that it gives, and which argument that is.
    callback: Option<(Type, usize)>,
}

impl Call {
    /// The function that runs.
    fn function(&self) -> &Type {
        self.callback.as_ref().map_or(&self.callee, |(callback, _)| callback)
    }
}

/// What running a body does.
#[derive(Default)]
pub struct Summary {
    /// What its own code does, without the functions that it calls.
    effects: RefCell<Effects>,
    calls: RefCell<Vec<Call>>,
    /// The parameters that it calls itself.
    params: RefCell<BTreeSet<isize>>,
    /// The parameters that hold a function which loses the variables around it, each with the
    /// file and the line of the `string.dump`.
    dumped: RefCell<BTreeMap<Place, (String, u32)>>,
    /// The positions of the parameters that it tests.
    tested: RefCell<BTreeSet<usize>>,
    /// The function that its only statement passes its `...` on to, as in `return make(...)`.
    passes_on_to: RefCell<Option<Type>>,
    /// What the variables around it hold wherever it returns, or None when it never does.
    left: RefCell<Option<BTreeMap<Place, Type>>>,
    /// The places that it tests in the variables around it.
    tested_around: RefCell<BTreeSet<Place>>,
    /// What it gives `coroutine.yield`.
    yields: RefCell<Vec<Pack>>,
}

/// A coroutine that only one variable holds, so every value that something sends it is known.
pub struct Coroutine {
    /// The frame that made it.
    maker: u32,
    is_started: Cell<bool>,
    /// What the first call sends, which the parameters of the body get instead of a `yield`.
    first: RefCell<Option<Pack>>,
    /// Whether another function than its maker resumes it, so the first call may not be the
    /// first one.
    is_shared: Cell<bool>,
    sent: Rc<RefCell<Vec<Pack>>>,
}

/// A function in a place whose type is a function that cannot suspend.
struct Handoff {
    node: NodeId,
    function: Type,
    want: Type,
    /// The function whose argument it is, and which one.
    callee: Option<(Type, usize)>,
}

/// The variables of a block, by name.
#[derive(Default)]
struct Locals {
    own: RefCell<HashMap<Vec<u8>, BindingId>>,
    outer: Option<Rc<Locals>>,
}

impl Locals {
    fn inside(outer: &Rc<Locals>) -> Rc<Locals> {
        Rc::new(Locals { own: RefCell::default(), outer: Some(outer.clone()) })
    }

    fn get(&self, name: &[u8]) -> Option<BindingId> {
        let own = self.own.borrow().get(name).copied();
        own.or_else(|| self.outer.as_ref()?.get(name))
    }
}

type Visible = Rc<RefCell<BTreeSet<BindingId>>>;

/// What a function sees of the code around it.
#[derive(Clone, Default)]
pub struct Env {
    /// What still holds when the function runs later.
    state: State,
    names: Rc<Locals>,
    visible: Visible,
}

/// One run of a function's body, or of the top level of a file.
#[derive(Default)]
struct Frame {
    id: u32,
    body: Option<NodeId>,
    state: RefCell<State>,
    /// What each expression gave when it ran.
    values: RefCell<HashMap<NodeId, Type>>,
    /// What a truthy value of each call and each operand that ran says about other places, and
    /// what any other value says, with the state after it.
    told: RefCell<HashMap<NodeId, (State, [Told; 2])>>,
    /// The type parameters in scope.
    vars: Vars,
    names: RefCell<Rc<Locals>>,
    visible: Visible,
    want: Option<Rc<Vec<Pack>>>,
    /// The parameter that `@return_cast` names, and the type that it gives it.
    cast: Option<(Place, Type)>,
    found: RefCell<Vec<Pack>>,
    /// The values that `...` can be.
    rest: Vec<Pack>,
    summary: Rc<Summary>,
    handoffs: RefCell<Vec<Handoff>>,
    /// The functions whose bodies are still to check.
    pending: RefCell<Vec<Type>>,
    /// How many branches and loops enclose this point.
    depth: Cell<u32>,
    breaks: RefCell<Vec<State>>,
    /// The states that go on with the next pass of the loop before the end of its body.
    continues: RefCell<Vec<State>>,
    /// The states that go on at a label, by its name.
    gotos: RefCell<HashMap<String, Vec<State>>>,
    loops: RefCell<Vec<NodeId>>,
    /// The position of each variable that holds a parameter.
    params: RefCell<HashMap<Place, isize>>,
    /// The calls that make the object of a new variable, and the fields that code after them
    /// has to set.
    unset: RefCell<HashMap<NodeId, Vec<Key>>>,
}

/// One run of a body with other types for its parameters, which shows whether it takes them. It
/// leaves nothing behind that a normal run would read.
struct Trial {
    file: Rc<File>,
    body: NodeId,
    /// The variables that the body gets from around it.
    outside: Visible,
    /// Every type made before the run has a lower `id`.
    first_id: u32,
    errors: RefCell<Errors>,
    /// Whether the body keeps a value in a place that outlives the call and has another type.
    keeps: Cell<bool>,
    /// What holds where the body returns something truthy, and where it returns anything else.
    exits: RefCell<Option<Branches>>,
    /// How the body uses each variable without a type.
    uses: RefCell<BTreeMap<Place, Uses>>,
}

/// What the code says about a value without a type.
#[derive(Default)]
struct Uses {
    /// The types of the places that it goes to.
    places: Vec<Type>,
    /// The types that the code tests it for, so it can be each of them.
    tested: Vec<Type>,
}

/// What a trial changes in a function. Types are named by their `id`.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Variation {
    /// The body may only read the table in a parameter.
    Readonly(usize),
    /// A parameter has another type.
    Param(usize, u32),
    /// What each type parameter stands for.
    Solved(Vec<u32>),
    /// What has no value yet when the body runs.
    Lacks(Vec<Place>),
}

impl Variation {
    fn param(&self) -> Option<usize> {
        match self {
            Variation::Readonly(i) | Variation::Param(i, _) => Some(*i),
            Variation::Solved(_) | Variation::Lacks(_) => None,
        }
    }
}

/// Each error of a trial, by where it starts and its code.
type Errors = BTreeMap<(u32, Code), (Span, String)>;

/// What the check knows about a variable.
#[derive(Clone, Default)]
pub struct Info {
    /// Whether the variable always holds a global, or a field in one.
    is_global: bool,
    declared: Option<Type>,
    /// Every type that an assignment gives the variable.
    recorded: Option<Type>,
    /// The class whose table the variable holds.
    pub class: Option<Type>,
}

/// What the last run of each function and each loop found. A trial has its own.
#[derive(Default)]
struct Runs {
    bodies: Rc<Layer<NodeId, Rc<Summary>>>,
    /// What the last pass of each loop changed.
    passes: Rc<Layer<NodeId, Rc<[Change]>>>,
}

impl Runs {
    fn over(below: &Runs) -> Runs {
        Runs {
            bodies: Rc::new(Layer::over(&below.bodies)),
            passes: Rc::new(Layer::over(&below.passes)),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Stage {
    #[default]
    New,
    Running,
    Ready,
}

/// What the code of one source does for a class.
#[derive(Default)]
pub struct ClassCode {
    /// The fields that it assigns.
    pub given: BTreeSet<Key>,
    /// Those that no comment declares.
    pub members: Fields,
    /// Where Lua looks for what the table of the class does not have itself, or None when the
    /// code does not make that table.
    pub next: Option<Vec<Type>>,
    /// What calling the class calls, from the `__call` of its metatable.
    pub called: Option<Type>,
}

/// What a check learned about one source. Classes and shapes are named by their `id`.
#[derive(Default)]
pub struct Learned {
    stage: Cell<Stage>,
    /// Whether the findings are complete.
    is_checked: Cell<bool>,
    pub exports: RefCell<Option<Type>>,
    /// What each name and each object before a `.` holds, for hover and completion.
    pub names: RefCell<HashMap<NodeId, Type>>,
    /// The type that the place of each table constructor wants, for completion.
    pub wanted: RefCell<HashMap<NodeId, Type>>,
    info: RefCell<Rc<Layer<BindingId, Info>>>,
    /// The table that each constructor makes.
    shapes: RefCell<HashMap<NodeId, Type>>,
    /// What is wrong in the code, also what a comment hides, by where it starts and its code.
    pub findings: RefCell<BTreeMap<(u32, Code), Finding>>,
    /// The type parameters of each comment, by its address.
    pub doc_vars: RefCell<HashMap<usize, (Vec<Type>, Vars)>>,
    pub classes: RefCell<HashMap<u32, ClassCode>>,
    /// The fields that its code gives a table of another file.
    pub(super) added: RefCell<HashMap<Type, Fields>>,
    /// What calls give an untyped parameter.
    passed: RefCell<HashMap<NodeId, BTreeMap<usize, Type>>>,
    /// What the body of a function says that its untyped parameters are, from how it uses them.
    solved: RefCell<HashMap<NodeId, BTreeMap<usize, Type>>>,
    /// What each call gives an untyped `...`.
    passed_rest: RefCell<HashMap<NodeId, Vec<Pack>>>,
    runs: RefCell<Rc<Runs>>,
    /// By function body.
    coroutines: RefCell<HashMap<NodeId, Rc<Coroutine>>>,
    /// The functions in a call that uses a variable that is `any`.
    covered: RefCell<HashSet<NodeId>>,
    /// Whether the body of a function passed with a variation.
    trials: RefCell<HashMap<(NodeId, Variation), bool>>,
    /// The bodies whose trial goes on, each with the parameter that has another type.
    trying: RefCell<HashSet<(NodeId, Option<usize>)>>,
    proofs: RefCell<HashMap<Tried, Rc<Proof>>>,
    /// What each field that the code reads can give.
    pub reads: RefCell<HashMap<NodeId, FieldRead>>,
    /// Where the names of globals start that have a value there, as the code before them shows.
    pub present: RefCell<HashSet<u32>>,
    /// The first and the last line of each part that no value reaches, which is not checked.
    pub unchecked: RefCell<Vec<(u32, u32)>>,
    /// What the function itself returns, for each call that one of its overloads answers.
    stated: RefCell<HashMap<NodeId, Type>>,
    /// The assignments to a field of a class or a shape.
    pub followed: RefCell<HashSet<NodeId>>,
}

impl File {
    pub fn is_checked(&self) -> bool {
        self.learned.is_checked.get()
    }
}

impl Learned {
    pub fn is_running(&self) -> bool {
        self.stage.get() == Stage::Running
    }

    /// What the function that a call names does, when `@intrinsic` says it.
    pub fn intrinsic(&self, callee: NodeId) -> Option<Intrinsic> {
        self.names.borrow().get(&callee)?.intrinsic()
    }

    pub fn info(&self, binding: BindingId) -> Info {
        self.info.borrow().get(&binding).unwrap_or_default()
    }
}

/// What a run is for.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum Mode {
    /// It finds out what a source gives others.
    #[default]
    Learn,
    /// It also says what is wrong. A trial keeps that to itself.
    Report,
}

/// Where the analysis is.
#[derive(Default)]
pub struct Flow {
    mode: Cell<Mode>,
    /// How many function bodies are being run inside each other.
    nesting: Cell<u32>,
    pub(super) file: RefCell<Option<Rc<File>>>,
    frame: RefCell<Option<Rc<Frame>>>,
    /// The variables that the current statement assigns.
    assigning: RefCell<Rc<HashSet<BindingId>>>,
    trial: RefCell<Option<Rc<Trial>>>,
    /// The tables in the arguments of the current calls whose places have an unsolved type. The
    /// solution can make a place wider than its table, but what a function takes limits it.
    unsolved_fits: RefCell<Vec<Fit>>,
    /// The type parameters that the calls around this point have still to solve. Those of the
    /// innermost call come last.
    pub(super) unsolved: RefCell<Vec<Type>>,
    /// What was added to `Limits`, in order, so that a failed attempt can take its own back.
    pub(super) added_limits: RefCell<Vec<AddedLimit>>,
    /// Whether the tables being compared are in one without a declared type.
    pub(super) is_widening: Cell<bool>,
    /// How many pairs of types are being compared.
    pub(super) pairs_open: Cell<u32>,
}

/// A value and the type that its place wants.
struct Fit {
    node: NodeId,
    got: Type,
    want: Type,
    code: Code,
}

/// Files
impl Checker {
    fn run_file(&self, file: &Rc<File>, mode: Mode) {
        let flow = self.flow();
        if file.learned.stage.get() == Stage::New {
            file.learned.stage.set(Stage::Running);
        }
        let frame = Rc::new(Frame {
            id: self.new_id(),
            rest: vec![Pack::repeating(self.any())],
            ..Frame::default()
        });
        let outer_file = flow.file.replace(Some(file.clone()));
        let outer_frame = flow.frame.replace(Some(frame.clone()));
        let outer_mode = flow.mode.replace(mode);
        self.log("run", || match mode {
            Mode::Learn => "first, to learn what the file gives others".into(),
            Mode::Report => "again, to find what to report".into(),
        });
        self.block(file.tree().body());
        let found = frame.found.borrow().clone();
        if !found.is_empty() {
            *file.learned.exports.borrow_mut() = Some(self.at(&found, 0));
        }
        file.learned.stage.set(Stage::Ready);
        self.drain();
        flow.mode.set(outer_mode);
        *flow.file.borrow_mut() = outer_file;
        *flow.frame.borrow_mut() = outer_frame;
    }

    /// Runs `run` as if nothing else were running, because what a file gives others may not
    /// depend on which of them asks first.
    fn alone<T>(&self, run: impl FnOnce() -> T) -> T {
        let outer = self.flow.take();
        let out = run();
        self.flow.replace(outer);
        out
    }

    /// Runs `run` as code of `file` that nothing else runs around.
    pub(super) fn seen_from<T>(&self, file: &Rc<File>, run: impl FnOnce() -> T) -> T {
        self.alone(|| {
            *self.flow().file.borrow_mut() = Some(file.clone());
            run()
        })
    }

    /// Finds out what a source gives others: what it returns, and the fields that it adds to
    /// classes.
    pub(super) fn learn(&self, file: &Rc<File>) {
        if file.learned.stage.get() == Stage::New && self.given_up(file).is_none() {
            self.within(&file.signal, || self.alone(|| self.work_on(file, || self.run_file(file, Mode::Learn))));
        }
    }

    /// Finds what to report in a file of the project.
    pub(super) fn check_file(&self, file: &Rc<File>) {
        self.learn(file);
        if file.learned.is_checked.replace(true) || file.is_definition || self.given_up(file).is_some() {
            return;
        }
        // What the first run read may have had less exact types.
        file.learned.reads.borrow_mut().clear();
        self.within(&file.signal, || self.alone(|| self.work_on(file, || self.run_file(file, Mode::Report))));
    }

    /// The field that the current file gives a table of another file.
    pub(super) fn added_field(&self, shape: &Type, name: &Key) -> Option<Type> {
        let file = self.flow().file.borrow().clone()?;
        let added = file.learned.added.borrow();
        added.get(shape)?.get(name).map(|field| field.ty.clone())
    }
}

/// The current point
impl Checker {
    pub(super) fn flow(&self) -> Rc<Flow> {
        self.flow.borrow().clone()
    }

    /// The file whose code runs now.
    pub(super) fn current(&self) -> Rc<File> {
        self.flow().file.borrow().clone().expect("a file runs")
    }

    fn frame(&self) -> Rc<Frame> {
        self.flow().frame.borrow().clone().expect("a frame runs")
    }

    fn trial(&self) -> Option<Rc<Trial>> {
        self.flow().trial.borrow().clone()
    }

    /// Whether nothing goes to the findings of the file.
    fn is_quiet(&self) -> bool {
        let flow = self.flow();
        flow.mode.get() != Mode::Report || flow.trial.borrow().is_some()
    }

    fn in_mode<T>(&self, mode: Mode, run: impl FnOnce() -> T) -> T {
        let flow = self.flow();
        let outer = flow.mode.replace(mode);
        let result = run();
        flow.mode.set(outer);
        result
    }

    fn quietly<T>(&self, run: impl FnOnce() -> T) -> T {
        self.in_mode(Mode::Learn, run)
    }

    fn copy_state(&self) -> State {
        self.frame().state.borrow().clone()
    }

    /// Puts another state in the place of the current one, which it returns.
    fn swap_state(&self, state: State) -> State {
        self.frame().state.replace(state)
    }

    fn add_change(&self, change: Change) {
        self.log_change(&change);
        self.frame().state.borrow_mut().add(change);
    }

    /// Notes what the code did to `table`, for the code after it and for each caller of this body.
    /// No caller knows anything about a table that the body made.
    fn note_effects(&self, table: NodeId, effects: Effects) {
        if !self.is_made_here(table) {
            let summary = self.frame().summary.clone();
            let mut all = summary.effects.take();
            self.add_effects(&mut all, &effects);
            *summary.effects.borrow_mut() = all;
        }
        self.add_change(Change::Did(Rc::new(effects)));
    }

    /// Whether `node` always gives a table that this run of the body made.
    fn is_made_here(&self, node: NodeId) -> bool {
        let file = self.current();
        let node = file.tree().strip(node);
        if let Some(binding) = self.binding(node) {
            let value = file.source.usage.values.get(&binding);
            return !self.has_writes(binding)
                && !self.is_around(self.root(binding))
                && value.is_some_and(|value| self.is_made_here(*value));
        }
        match self.call_to(node, Intrinsic::Setmetatable) {
            Some(arguments) => arguments.first().is_some_and(|table| self.is_made_here(*table)),
            None => matches!(file.tree().kind(node), Kind::Table { .. }),
        }
    }

    fn fact(&self, place: Place) -> Option<Type> {
        self.fact_in(&self.copy_state(), place)
    }

    fn know(&self, place: Place, t: Type) {
        self.add_change(Change::Holds(place, t));
    }

    /// Gives a place a new value.
    fn give_place(&self, place: Place, t: Type) {
        self.add_change(Change::Assigned(place));
        self.know(place, t);
    }

    fn is_dead(&self) -> bool {
        self.frame().state.borrow().dead.is_some()
    }

    fn set_dead(&self, dead: Option<Dead>) {
        dead.into_iter().for_each(|why| self.log_dead(why));
        self.frame().state.borrow_mut().dead = dead;
    }
}

/// Reporting
impl Checker {
    /// Keeps what a name holds, and what code looks into, for hover and completion.
    fn see(&self, node: NodeId, t: &Type) {
        if !self.is_quiet() {
            self.current().learned.names.borrow_mut().insert(node, t.clone());
        }
    }

    fn see_wanted(&self, table: NodeId, want: &Type) {
        if !self.is_quiet() {
            self.current().learned.wanted.borrow_mut().insert(table, want.clone());
        }
    }

    fn report(&self, node: NodeId, code: Code, message: impl FnOnce() -> String) {
        self.report_at(self.current().tree().span(node), code, message, || None);
    }

    fn report_at(
        &self,
        span: Span,
        code: Code,
        message: impl FnOnce() -> String,
        fix: impl FnOnce() -> Option<Vec<Edit>>,
    ) {
        let file = self.current();
        if !file.is_own {
            return;
        }
        if self.is_dead() {
            self.note_unchecked(span, span);
            return;
        }
        if self.is_quiet() {
            if disable::find(&file.disables, span.line, code.name()).is_none() {
                self.note(span, code, message);
            }
            return;
        }
        if !file.learned.findings.borrow().contains_key(&(span.start, code)) {
            let finding = Finding { path: file.path.clone(), span, code, message: message(), fix: fix() };
            self.log("report", || format!("{code}: {}", finding.message));
            file.learned.findings.borrow_mut().insert((span.start, code), finding);
        }
    }

    fn note_unchecked(&self, first: Span, last: Span) {
        if !self.is_quiet() {
            self.current().learned.unchecked.borrow_mut().push((first.line, last.end_line));
        }
    }

    /// Notes an error in the body that a trial runs. The bodies that it calls count in trials
    /// of their own.
    fn note(&self, span: Span, code: Code, message: impl FnOnce() -> String) {
        /// A test that says nothing about one argument can say something about another.
        const REDUNDANT: [Code; 4] = [Code::NeverEqual, Code::NeverTrue, Code::RedundantCast, Code::UnreachableCode];
        let Some(trial) = self.trial_here().filter(|_| !REDUNDANT.contains(&code)) else { return };
        if !Rc::ptr_eq(&self.current(), &trial.file) {
            return;
        }
        let body = trial.file.tree().span(trial.body);
        if span.start >= body.start && span.end <= body.end {
            trial.errors.borrow_mut().entry((span.start, code)).or_insert_with(|| {
                let message = message();
                self.log("error", || format!("{code}: {message}"));
                (span, message)
            });
        }
    }
}

/// Variables and places
impl Checker {
    fn binding(&self, name: NodeId) -> Option<BindingId> {
        self.current().source.names.binding_of(name)
    }

    /// The variable that `name` declares.
    fn declared_by(&self, name: NodeId) -> BindingId {
        self.binding(name).expect("a declaration makes a variable")
    }

    fn info(&self, binding: BindingId) -> Info {
        self.current().learned.info(binding)
    }

    fn change_info(&self, binding: BindingId, change: impl FnOnce(&mut Info)) {
        let infos = self.current().learned.info.borrow().clone();
        let mut info = infos.get(&binding).unwrap_or_default();
        change(&mut info);
        infos.set(binding, info);
    }

    /// Whether a nested function assigns the variable.
    fn has_closure_writes(&self, binding: BindingId) -> bool {
        self.current().source.usage.closure_writes.contains(&binding)
    }

    /// Whether something assigns the variable after its declaration.
    fn has_writes(&self, binding: BindingId) -> bool {
        !self.current().source.names.variable(binding).writes.is_empty()
    }

    /// The place of a variable of the file whose code runs now.
    fn root(&self, binding: BindingId) -> Place {
        self.root_in(&self.current(), binding)
    }

    fn root_in(&self, file: &File, binding: BindingId) -> Place {
        self.places.borrow_mut().variable(file.place_number, binding.0)
    }

    fn field_place(&self, base: Place, name: &Key) -> Place {
        self.places.borrow_mut().field(base, name)
    }

    fn last_place(&self, list: Place) -> Place {
        self.places.borrow_mut().last(list)
    }

    fn place_of_item(&self, list: Place, key: Place) -> Place {
        self.places.borrow_mut().item(list, key)
    }

    fn global_place(&self, name: &Key) -> Place {
        self.places.borrow_mut().global(name)
    }

    /// The place that `node` reads, or None when it is not one, such as a call.
    fn place(&self, node: NodeId) -> Option<Place> {
        let file = self.current();
        let tree = file.tree();
        let node = tree.strip(node);
        match tree.kind(node) {
            Kind::Name { .. } => Some(match self.binding(node) {
                Some(binding) => self.root(binding),
                None => self.global_place(&Key::String(tree.node_text(node).to_vec())),
            }),
            Kind::Index { left, op: Op::Dot | Op::Nav, right, .. } => {
                let base = self.place(*left)?;
                Some(self.field_place(base, &Key::String(tree.node_text(*right).to_vec())))
            }
            Kind::Index { left, op: Op::Bracket, right, .. } => {
                let base = self.place(*left)?;
                self.item_place(base, *right)
            }
            _ => None,
        }
    }

    /// The place `base[key]`.
    fn item_place(&self, base: Place, key: NodeId) -> Option<Place> {
        let file = self.current();
        let tree = file.tree();
        let key = tree.strip(key);
        if let Some(value) = constant(tree, key) {
            return Some(self.field_place(base, &value));
        }
        match tree.kind(key) {
            Kind::Unary { op: Op::Length, right, .. } if self.place(*right) == Some(base) => {
                Some(self.last_place(base))
            }
            Kind::Binary { left, op: op @ (Op::Add | Op::Subtract), right, .. } => {
                let Some(Key::Number(offset)) = constant(tree, *right) else { return None };
                let from = self.place(*left)?;
                let offset = if *op == Op::Add { offset } else { -offset };
                let key = self.places.borrow_mut().offset(from, offset);
                Some(self.place_of_item(base, key))
            }
            _ => {
                let key = self.place(key)?;
                Some(self.place_of_item(base, key))
            }
        }
    }

    /// What a variable may hold when nothing more is known.
    fn binding_type(&self, binding: BindingId) -> Type {
        let info = self.info(binding);
        info.declared.or(info.recorded).unwrap_or_else(|| self.any())
    }

    fn record(&self, binding: BindingId, t: &Type) {
        let info = self.info(binding);
        if info.declared.is_some() {
            return;
        }
        let t = if self.has_writes(binding) { self.widen(t) } else { t.clone() };
        let recorded = info.recorded.map_or_else(|| t.clone(), |known| self.either(&known, &t));
        self.change_info(binding, |info| info.recorded = Some(recorded));
    }
}

/// One field of a table constructor.
#[derive(Clone, Copy)]
enum FieldName {
    Positional,
    Named(NodeId),
    Computed(NodeId),
}

/// The name and the value of a field.
fn field_parts(tree: &Tree, field: NodeId) -> (FieldName, NodeId) {
    match tree.kind(field) {
        Kind::PositionalField { value } => (FieldName::Positional, *value),
        Kind::NamedField { key, value, .. } => (FieldName::Named(*key), *value),
        Kind::IndexedField { key, value, .. } => (FieldName::Computed(*key), *value),
        _ => unreachable!("a table holds fields"),
    }
}

/// Coroutines
impl Checker {
    /// Whether running the body may suspend its coroutine.
    pub(super) fn may_suspend(&self, file: &Rc<File>, body: NodeId) -> bool {
        self.body_suspends(file, body, &mut HashSet::<BodyKey>::new())
    }
}
