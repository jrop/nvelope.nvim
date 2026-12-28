//! Runs a source without its values: it follows the types of its variables and fields through
//! each branch, loop, and call, and reports what does not fit.
mod assign;
mod calls;
mod expressions;
mod functions;
mod narrow;
mod special;
mod statements;
mod tables;
mod trial;

use super::Checker;
use super::finding::Finding;
use super::layer::Layer;
use super::place::{Place, Step};
use super::program::{File, constant};
use super::reach::FieldRead;
use super::state::{Change, Dead, State};
use super::types::{BodyKey, Fields, Pack, Type, Vars};
use super::disable;
use crate::literal::Key;
use crate::parser::{BindingId, Edit, Kind, NodeId, Op, Span, Tree};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

/// What running a function may change.
#[derive(Clone, Default)]
pub struct Effects {
    /// By the step that leads to them.
    fields: BTreeMap<Step, Type>,
    /// What it writes with a computed key, which can be any field of the table.
    tables: BTreeMap<Place, Type>,
    /// The functions it calls.
    calls: BTreeSet<Type>,
    /// Whether it calls code that nothing describes.
    unknown: bool,
    /// Whether it removes items from a list.
    shrinks: bool,
}

/// One function that a body calls, or gives to the function that it calls.
#[derive(Clone)]
struct Call {
    callee: Type,
    /// The function that it gives, and which argument that is.
    callback: Option<(Type, usize)>,
}

/// What a body runs before it goes on.
#[derive(Default)]
pub struct Calls {
    list: RefCell<Vec<Call>>,
    /// The parameters that it calls itself.
    params: RefCell<BTreeSet<isize>>,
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

/// What a function puts in a table that a parameter holds.
#[derive(Clone)]
pub struct Given {
    key: Type,
    val: Type,
}

/// What a function puts in the tables of its parameters, by parameter, then by field.
type GivenTo = Rc<RefCell<BTreeMap<isize, BTreeMap<Step, Given>>>>;

/// Which parameter of which function each place is.
struct Params {
    own: RefCell<HashMap<Place, (GivenTo, isize)>>,
    outer: Option<Rc<Params>>,
}

impl Params {
    fn get(&self, place: Place) -> Option<(GivenTo, isize)> {
        let own = self.own.borrow().get(&place).cloned();
        own.or_else(|| self.outer.as_ref()?.get(place))
    }
}

/// The variables of a block, by name.
#[derive(Default)]
struct Block {
    own: RefCell<HashMap<Vec<u8>, BindingId>>,
    outer: Option<Rc<Block>>,
}

impl Block {
    fn inside(outer: &Rc<Block>) -> Rc<Block> {
        Rc::new(Block { own: RefCell::default(), outer: Some(outer.clone()) })
    }

    fn get(&self, name: &[u8]) -> Option<BindingId> {
        let own = self.own.borrow().get(name).copied();
        own.or_else(|| self.outer.as_ref()?.get(name))
    }
}

type Visible = Rc<RefCell<BTreeSet<BindingId>>>;

/// What a function sees of the code around it.
#[derive(Clone)]
pub struct Env {
    /// What still holds when the function runs later.
    state: State,
    names: Rc<Block>,
    params: Rc<Params>,
    visible: Visible,
}

/// One run of a function's body, or of the top level of a file.
struct Frame {
    id: u32,
    body: Option<NodeId>,
    state: RefCell<State>,
    /// What each expression gave when it ran.
    values: RefCell<HashMap<NodeId, Type>>,
    /// The type parameters in scope.
    vars: Vars,
    names: RefCell<Rc<Block>>,
    visible: Visible,
    want: Option<Rc<Vec<Pack>>>,
    found: RefCell<Vec<Pack>>,
    vararg: Option<Type>,
    effects: Rc<RefCell<Effects>>,
    calls: Rc<Calls>,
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
    params: Rc<Params>,
    given: GivenTo,
    /// The calls that make the object of a new variable, and the fields that code after them
    /// has to set.
    unset: RefCell<HashMap<NodeId, Vec<Key>>>,
}

/// One run of a body that shows whether it can take a read-only argument. It leaves nothing
/// behind that a normal run would read.
struct Trial {
    file: Rc<File>,
    body: NodeId,
    /// The variables that the body gets from around it.
    outside: Option<Visible>,
    quiet: u32,
    /// Every type made before the run has a lower `id`.
    first_id: u32,
    errors: RefCell<Errors>,
}

/// Each error of a trial, by where it starts.
type Errors = BTreeSet<(u32, &'static str)>;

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
    effects: Rc<Layer<NodeId, Rc<RefCell<Effects>>>>,
    calls: Rc<Layer<NodeId, Rc<Calls>>>,
    given: Rc<Layer<NodeId, GivenTo>>,
    /// What the last pass of each loop changed.
    passes: Rc<Layer<NodeId, Rc<[Change]>>>,
}

impl Runs {
    fn over(below: &Runs) -> Runs {
        Runs {
            effects: Rc::new(Layer::over(&below.effects)),
            calls: Rc::new(Layer::over(&below.calls)),
            given: Rc::new(Layer::over(&below.given)),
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
    seen: RefCell<HashSet<(u32, &'static str)>>,
    /// Where each finding starts, also those that a comment hides.
    reported: RefCell<Vec<u32>>,
    /// The type parameters of each comment, by its address.
    pub doc_vars: RefCell<HashMap<usize, (Vec<Type>, Vars)>>,
    /// The fields that its code gives a class.
    pub members: RefCell<HashMap<u32, Fields>>,
    /// The declared fields that its code assigns.
    pub provided: RefCell<HashMap<u32, BTreeSet<Key>>>,
    /// What calling a class calls, from the `__call` of its metatable.
    pub called: RefCell<HashMap<u32, Type>>,
    /// The fields that its code gives a table of another file.
    pub(super) added: RefCell<HashMap<u32, Fields>>,
    /// What calls give an untyped parameter.
    passed: RefCell<HashMap<NodeId, BTreeMap<usize, Type>>>,
    runs: RefCell<Rc<Runs>>,
    /// What each call does, when `@intrinsic` says it.
    pub operations: RefCell<HashMap<NodeId, String>>,
    /// By function body.
    coroutines: RefCell<HashMap<NodeId, Rc<Coroutine>>>,
    /// The functions in a call that uses a variable that is `any`.
    covered: RefCell<HashSet<NodeId>>,
    /// What each trial of a function's body gave.
    trials: RefCell<HashMap<(NodeId, usize, u32), bool>>,
    /// What each field that the code reads can give.
    pub reads: RefCell<HashMap<NodeId, FieldRead>>,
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

    pub fn info(&self, binding: BindingId) -> Info {
        self.info.borrow().get(&binding).unwrap_or_default()
    }
}

/// Where the analysis is.
#[derive(Default)]
pub struct Flow {
    /// Above 0 while nothing may be reported.
    quiet: Cell<u32>,
    /// How many function bodies are being run inside each other.
    nesting: Cell<u32>,
    /// Whether the bodies of new functions are to be checked.
    recording: Cell<bool>,
    /// Whether missing fields are not reported.
    pub(super) file: RefCell<Option<Rc<File>>>,
    frame: RefCell<Option<Rc<Frame>>>,
    /// The variables that the current statement assigns.
    assigning: RefCell<Rc<HashSet<BindingId>>>,
    trial: RefCell<Option<Rc<Trial>>>,
}

/// Files
impl Checker {
    fn run_file(&self, file: &Rc<File>, quiet: bool, bodies: bool) {
        let flow = &self.flow;
        if file.learned.stage.get() == Stage::New {
            file.learned.stage.set(Stage::Running);
        }
        let frame = Rc::new(Frame {
            id: self.new_id(),
            body: None,
            state: RefCell::default(),
            values: RefCell::default(),
            vars: Vars::default(),
            names: RefCell::default(),
            visible: Visible::default(),
            want: None,
            found: RefCell::default(),
            vararg: Some(self.any()),
            effects: Rc::default(),
            calls: Rc::default(),
            handoffs: RefCell::default(),
            pending: RefCell::default(),
            depth: Cell::new(0),
            breaks: RefCell::default(),
            continues: RefCell::default(),
            gotos: RefCell::default(),
            loops: RefCell::default(),
            unset: RefCell::default(),
            params: Rc::new(Params { own: RefCell::default(), outer: None }),
            given: GivenTo::default(),
        });
        let outer_file = flow.file.replace(Some(file.clone()));
        let outer_frame = flow.frame.replace(Some(frame.clone()));
        flow.quiet.set(flow.quiet.get() + u32::from(quiet));
        let recording = flow.recording.replace(bodies);
        self.block(file.tree().body());
        let found = frame.found.borrow().clone();
        if !found.is_empty() {
            *file.learned.exports.borrow_mut() = Some(self.at(&found, 0));
        }
        file.learned.stage.set(Stage::Ready);
        if bodies {
            self.drain(quiet);
        }
        flow.recording.set(recording);
        flow.quiet.set(flow.quiet.get() - u32::from(quiet));
        *flow.file.borrow_mut() = outer_file;
        *flow.frame.borrow_mut() = outer_frame;
    }

    /// Runs `run` as if nothing else were running, because what a file gives others may not
    /// depend on which of them asks first.
    fn alone<T>(&self, run: impl FnOnce() -> T) -> T {
        let flow = &self.flow;
        let (file, frame) = (flow.file.take(), flow.frame.take());
        let (trial, assigning) = (flow.trial.take(), flow.assigning.take());
        let recording = flow.recording.take();
        let (quiet, nesting) = (flow.quiet.take(), flow.nesting.take());
        let out = run();
        *flow.file.borrow_mut() = file;
        *flow.frame.borrow_mut() = frame;
        *flow.trial.borrow_mut() = trial;
        *flow.assigning.borrow_mut() = assigning;
        flow.recording.set(recording);
        flow.quiet.set(quiet);
        flow.nesting.set(nesting);
        out
    }

    /// Runs `run` as code of `file` that nothing else runs around.
    pub(super) fn seen_from<T>(&self, file: &Rc<File>, run: impl FnOnce() -> T) -> T {
        self.alone(|| {
            *self.flow.file.borrow_mut() = Some(file.clone());
            run()
        })
    }

    /// Finds out what a source gives others: what it returns, and the fields that it adds to
    /// classes.
    pub(super) fn learn(&self, file: &Rc<File>) {
        if file.learned.stage.get() == Stage::New {
            self.within(&file.signal, || self.alone(|| self.run_file(file, true, file.is_own)));
        }
    }

    /// Finds what to report in a file of the project.
    pub(super) fn check_file(&self, file: &Rc<File>) {
        self.learn(file);
        if file.learned.is_checked.replace(true) {
            return;
        }
        // What the first run read may have had less exact types.
        file.learned.reads.borrow_mut().clear();
        self.within(&file.signal, || self.alone(|| self.run_file(file, false, true)));
    }

    /// The field that the current file gives a table of another file.
    pub(super) fn added_field(&self, shape: &Type, name: &Key) -> Option<Type> {
        let file = self.flow.file.borrow().clone()?;
        let added = file.learned.added.borrow();
        added.get(&shape.id)?.get(name).map(|field| field.ty.clone())
    }
}

/// The current point
impl Checker {
    /// The file whose code runs now.
    pub(super) fn current(&self) -> Rc<File> {
        self.flow.file.borrow().clone().expect("a file runs")
    }

    fn frame(&self) -> Rc<Frame> {
        self.flow.frame.borrow().clone().expect("a frame runs")
    }

    fn trial(&self) -> Option<Rc<Trial>> {
        self.flow.trial.borrow().clone()
    }

    fn is_quiet(&self) -> bool {
        self.flow.quiet.get() > 0
    }

    fn quietly<T>(&self, run: impl FnOnce() -> T) -> T {
        let quiet = &self.flow.quiet;
        quiet.set(quiet.get() + 1);
        let result = run();
        quiet.set(quiet.get() - 1);
        result
    }

    fn copy_state(&self) -> State {
        self.frame().state.borrow().clone()
    }

    /// Puts another state in the place of the current one, which it returns.
    fn swap_state(&self, state: State) -> State {
        self.frame().state.replace(state)
    }

    fn add_change(&self, change: Change) {
        self.frame().state.borrow_mut().add(change);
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

    fn report(&self, node: NodeId, code: &'static str, message: impl FnOnce() -> String) {
        self.report_at(self.current().tree().span(node), code, message, || None);
    }

    fn report_at(
        &self,
        span: Span,
        code: &'static str,
        message: impl FnOnce() -> String,
        fix: impl FnOnce() -> Option<Vec<Edit>>,
    ) {
        let file = self.current();
        if !file.is_own || self.is_dead() {
            return;
        }
        if self.is_quiet() {
            if disable::find(&file.disables, span.line, code).is_none() {
                self.note(span, code);
            }
            return;
        }
        file.learned.reported.borrow_mut().push(span.start);
        if disable::hides(&file.disables, span.line, code, &mut file.uses.borrow_mut()) {
            return;
        }
        self.note(span, code);
        if file.learned.seen.borrow_mut().insert((span.start, code)) {
            let finding = Finding { path: file.path.clone(), span, code, message: message(), fix: fix() };
            file.findings.borrow_mut().push(finding);
        }
    }

    /// Notes an error in the body that a trial runs. The bodies that it calls count in trials
    /// of their own.
    fn note(&self, span: Span, code: &'static str) {
        let Some(trial) = self.trial() else { return };
        if self.flow.quiet.get() != trial.quiet || !Rc::ptr_eq(&self.current(), &trial.file) {
            return;
        }
        let body = trial.file.tree().span(trial.body);
        if span.start >= body.start && span.end <= body.end {
            trial.errors.borrow_mut().insert((span.start, code));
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

    fn root(&self, binding: BindingId) -> Place {
        self.places.borrow_mut().variable(binding.0)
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

    fn global_place(&self, name: &[u8]) -> Place {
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
                None => self.global_place(tree.node_text(node)),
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
