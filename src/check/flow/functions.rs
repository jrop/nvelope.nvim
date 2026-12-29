//! Functions: what each one is, what running its body shows, and what it returns.
use super::{Block, Calls, Effects, Env, Frame};
use crate::check::Checker;
use crate::check::globals::is_intrinsic;
use crate::check::place::Place;
use crate::check::state::{Change, Group, State};
use crate::check::types::{Body, Function, Pack, Ran, Type, Vars};
use crate::parser::{BindingId, Kind, NodeId, Tree};
use crate::types::docs::Doc;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

/// The parameters that a body names, and whether it has `...`.
fn header(tree: &Tree, body: NodeId) -> (&[NodeId], bool) {
    match tree.kind(body) {
        Kind::FunctionBody { params, .. } | Kind::Arrow { params, .. } => {
            (&params.names.items, params.vararg.is_some())
        }
        _ => unreachable!("a function has a body"),
    }
}

/// What a method's function gets from the class or the place around it.
#[derive(Default)]
pub(super) struct Owner {
    /// The type of `self`.
    pub this: Option<Type>,
    pub vars: Option<Vars>,
    /// The type parameters of the class that a static function belongs to.
    pub class_params: Vec<Type>,
}

/// Making a function
impl Checker {
    /// The facts that still hold when a function made here runs later: those about variables
    /// that nothing assigns from now on.
    fn captured(&self, node: NodeId) -> State {
        let (file, frame) = (self.current(), self.frame());
        let start = |node: NodeId| file.tree().span(node).start;
        let loop_start = frame.loops.borrow().first().map(|node| start(*node));
        let assigning = self.flow.assigning.borrow().clone();
        let is_constant = |binding: &&BindingId| {
            let is_later = |write: &NodeId| {
                start(*write) > start(node) || loop_start.is_some_and(|loop_start| start(*write) > loop_start)
            };
            let writes = &file.source.names.variable(**binding).writes;
            !self.has_closure_writes(**binding) && !assigning.contains(binding) && !writes.iter().any(is_later)
        };
        let visible = frame.visible.borrow();
        let variables = visible.iter().filter(is_constant).map(|binding| self.root(*binding)).collect();
        self.only_about(&self.copy_state(), &variables)
    }

    /// Reports each `@param` whose name the function does not have.
    fn check_param_names(&self, body: NodeId, doc: &Doc, is_method: bool) {
        let file = self.current();
        let (names, has_vararg) = header(file.tree(), body);
        let mut known: HashSet<String> = names.iter().map(|name| file.text(*name)).collect();
        known.extend(is_method.then(|| "self".to_string()));
        known.extend(has_vararg.then(|| "...".to_string()));
        for tag in &doc.param_names {
            // `opts.wide` describes a field of the parameter `opts`.
            let name = if tag.name == "..." { "..." } else { tag.name.split('.').next().unwrap_or_default() };
            if known.insert(name.to_string()) {
                let message = || format!("the function has no parameter `{name}`");
                self.report_at(file.position(tag.start), "undefined-doc-param", message, || None);
            }
        }
    }

    /// The arguments that a function with `count` parameters gets in the place of `function`,
    /// for each call.
    fn given_packs(&self, function: &Type, count: usize) -> Vec<Pack> {
        let calls = self.required_calls(function);
        let given = |call: &Type| {
            let call = call.function().expect("only a function is called").clone();
            let items = (0..count).map(|i| match (call.params.get(i), &call.vararg) {
                (Some(param), _) => self.param_type(param),
                (None, Some(vararg)) => self.optional(vararg),
                (None, None) => self.nil(),
            });
            Pack::of(items.collect())
        };
        calls.iter().map(given).collect()
    }

    pub(super) fn closure(&self, node: NodeId, body: NodeId, doc: Option<&Doc>, want: Option<&Type>) -> Type {
        self.closure_of(node, body, doc, want, Owner::default())
    }

    pub(super) fn closure_of(
        &self,
        node: NodeId,
        body: NodeId,
        doc: Option<&Doc>,
        want: Option<&Type>,
        owner: Owner,
    ) -> Type {
        let (file, frame) = (self.current(), self.frame());
        let is_method = owner.this.is_some();
        let made = self.signature(&file, body, doc, owner.vars.as_ref().unwrap_or(&frame.vars), owner.this);
        if let Some(doc) = doc {
            self.check_param_names(body, doc, is_method);
            if let Some(tag) = doc.intrinsic.as_ref().filter(|tag| !is_intrinsic(&tag.name)) {
                let message = || format!("there is no intrinsic `{}`", tag.name);
                self.report_at(file.position(tag.start), "unknown-intrinsic", message, || None);
            }
        }
        let env = Env {
            state: self.captured(node),
            names: frame.names.borrow().clone(),
            visible: frame.visible.clone(),
        };
        let wanted = want.and_then(|want| self.members(want).iter().find_map(|member| self.call_of(member)));
        let mut function = made.function().expect("a signature is a function").clone();
        // A static function of a generic class, such as `Ctx.new`, solves the class's type
        // parameters at each call.
        function.tparams.splice(0..0, owner.class_params);
        function.env = Some(env);
        function.loose = want.is_some_and(Type::is_any);
        function.waits = self.flow.recording.get();
        if let Some(wanted) = wanted {
            self.take_context(&mut function, wanted);
        }
        *made.function_mut().expect("a signature is a function") = function;
        frame.pending.borrow_mut().push(made.clone());
        made
    }

    /// Gives a function what the place that it is passed to says about it.
    fn take_context(&self, function: &mut Function, wanted: Type) {
        let packs = self.given_packs(&wanted, function.params.len());
        for (i, param) in function.params.iter_mut().enumerate().filter(|(_, param)| param.ty.is_none()) {
            (param.ty, param.contextual) = (Some(self.at(&packs, i)), true);
        }
        function.given_packs = packs;
        let (rets, is_unstated) = {
            let wanted = wanted.function().expect("only a function is called");
            (wanted.rets.clone(), wanted.unstated)
        };
        if let Some(rets) = rets.filter(|_| function.rets.is_none() && !is_unstated)
            && let [only] = &rets[..]
            && only.rest.is_none()
            && !only.items.iter().any(|t| self.has_vars(t))
        {
            function.wanted_rets = Some(rets.clone());
        }
        function.contextual = Some(wanted);
    }
}

/// Running a function
impl Checker {
    /// What a function returns. A function without a `@return` is read when something first
    /// asks.
    pub(in crate::check) fn returns(&self, t: &Type) -> Rc<Vec<Pack>> {
        let open = || Rc::new(vec![Pack::open(self.any())]);
        let (known, coroutine, can_run, waits) = {
            let Some(function) = t.function() else { return open() };
            let known = function.rets.clone().or_else(|| function.wanted_rets.clone());
            (known, function.coroutine.clone(), function.body.is_some() && !function.is_running.get(), function.waits)
        };
        if let Some(known) = known {
            return known;
        }
        if let Some(body) = coroutine {
            return Rc::new(self.resumed(&body));
        }
        if !can_run {
            return open();
        }
        // A function that waits for its check gets it now, so it runs only once.
        self.run_body(t, !waits);
        let rets = t.function().and_then(|function| function.rets.clone());
        rets.expect("a run gives a function its returns")
    }

    pub(super) fn run_body(&self, t: &Type, is_quiet: bool) {
        /// How many bodies can run inside each other.
        const DEEPEST: u32 = 60;
        let flow = &self.flow;
        if flow.nesting.get() > DEEPEST {
            let mut function = t.function_mut().expect("only a function runs");
            function.rets.get_or_insert_with(|| Rc::new(vec![Pack::open(self.any())]));
            return;
        }
        let function = t.function().expect("only a function runs").clone();
        let body = function.body.clone().expect("only a function with a body runs");
        let was_running = function.is_running.replace(true);
        {
            let mut running = t.function_mut().expect("only a function runs");
            let is_aloud = !is_quiet && !self.is_quiet();
            running.ran = if is_aloud { Some(Ran::Aloud) } else { running.ran.or(Some(Ran::Quietly)) };
        }
        let (effects, calls) = (Rc::<RefCell<Effects>>::default(), Rc::<Calls>::default());
        let runs = body.file.learned.runs.borrow().clone();
        runs.effects.set(body.node, effects.clone());
        runs.calls.set(body.node, calls.clone());
        let env = function.env.as_ref();
        let frame = Rc::new(Frame {
            id: self.new_id(),
            body: Some(body.node),
            state: RefCell::new(env.map(|env| env.state.clone()).unwrap_or_default()),
            values: RefCell::default(),
            vars: function.vars.clone(),
            names: RefCell::new(env.map(|env| Block::inside(&env.names)).unwrap_or_default()),
            visible: Rc::new(RefCell::new(env.map(|env| env.visible.borrow().clone()).unwrap_or_default())),
            want: if function.stated { function.rets.clone() } else { function.wanted_rets.clone() },
            found: RefCell::default(),
            rest: self.rest_of(&function, &body),
            effects,
            calls,
            handoffs: RefCell::default(),
            pending: RefCell::default(),
            depth: Cell::new(0),
            breaks: RefCell::default(),
            continues: RefCell::default(),
            gotos: RefCell::default(),
            loops: RefCell::default(),
            unset: RefCell::default(),
            params: RefCell::default(),
        });
        flow.nesting.set(flow.nesting.get() + 1);
        flow.quiet.set(flow.quiet.get() + u32::from(is_quiet));
        let outer_file = flow.file.replace(Some(body.file.clone()));
        let outer_frame = flow.frame.replace(Some(frame.clone()));
        self.within(&body.file.signal, || self.run_frame(t, &function, body.node, &frame, is_quiet));
        *flow.file.borrow_mut() = outer_file;
        *flow.frame.borrow_mut() = outer_frame;
        function.is_running.set(was_running);
        flow.quiet.set(flow.quiet.get() - u32::from(is_quiet));
        flow.nesting.set(flow.nesting.get() - 1);
    }

    fn run_frame(&self, t: &Type, function: &Function, node: NodeId, frame: &Frame, is_quiet: bool) {
        self.bind_params(function, node);
        function.lacks.iter().for_each(|place| self.know(*place, self.nil()));
        let file = self.current();
        let tree = file.tree();
        let (code, end) = match tree.kind(node) {
            Kind::FunctionBody { body, end_token, .. } => (*body, Some(*end_token)),
            Kind::Arrow { body, end_token, .. } => (*body, *end_token),
            _ => unreachable!("a function has a body"),
        };
        if matches!(tree.kind(code), Kind::Block { .. }) {
            self.block(code);
        } else {
            self.return_statement(node, &[code]);
        }
        if !self.is_dead() {
            let wants_value = |pack: &Pack| {
                pack.items.first().is_some_and(|t| !self.has_nil(t) && !t.is_any() && !t.is_unknown())
            };
            if frame.want.as_ref().is_some_and(|want| !want.is_empty() && want.iter().all(wants_value)) {
                let at = end.map_or(tree.span(node), |end| tree[end].span);
                let message = || "the function can end without a return value".to_string();
                self.report_at(at, "missing-return", message, || None);
            }
            frame.found.borrow_mut().push(Pack::default());
        }
        let lacks_returns = {
            let function = t.function().expect("only a function runs");
            function.rets.is_none() && function.wanted_rets.is_none()
        };
        if lacks_returns {
            let mut found = frame.found.borrow().clone();
            if found.is_empty() {
                found.push(Pack::of(vec![self.never()]));
            }
            let rets = Rc::new(self.tidy(found));
            t.function_mut().expect("only a function runs").rets = Some(rets);
        }
        self.drain(is_quiet);
        if !self.is_quiet() {
            self.check_overloads(function);
        }
    }

    /// Each different alternative, or one that stands for all when there are many.
    pub(super) fn tidy(&self, packs: Vec<Pack>) -> Vec<Pack> {
        let mut out: Vec<Pack> = Vec::new();
        for pack in packs {
            if !out.contains(&pack) {
                out.push(pack);
            }
        }
        if out.len() <= 8 {
            return out;
        }
        let width = out.iter().map(|pack| pack.items.len()).max().unwrap_or(0);
        vec![Pack::of((0..width).map(|i| self.at(&out, i)).collect())]
    }

    fn bind_params(&self, function: &Function, node: NodeId) {
        let (file, frame) = (self.current(), self.frame());
        let params: Vec<_> = function.receiver.iter().chain(&function.params).collect();
        let shift = isize::from(function.receiver.is_some());
        let mut offset = 0;
        let is_param = |binding: BindingId, index: isize| {
            frame.params.borrow_mut().insert(self.root(binding), index);
        };
        if let Some(this) = file.source.names.self_of.get(&node) {
            offset = usize::from(function.is_method);
            let given = params.first().filter(|_| function.is_method).and_then(|param| param.ty.clone());
            self.declare(*this, &given.unwrap_or_else(|| self.any()), false);
            if function.is_method {
                is_param(*this, 0);
            }
        }
        let mut places: Vec<(usize, Place)> = Vec::new();
        for (i, name) in header(file.tree(), node).0.iter().enumerate() {
            let (i, binding) = (i + offset, self.declared_by(*name));
            let param = params.get(i);
            let is_contextual = param.is_some_and(|param| param.contextual);
            if is_contextual {
                places.push((i, self.root(binding)));
            }
            if let Some(t) = param.and_then(|param| param.ty.as_ref()) {
                let t = self.optional_if(t.clone(), param.is_some_and(|param| param.optional));
                self.change_info(binding, |info| info.declared = (!is_contextual).then(|| t.clone()));
                self.declare(binding, &t, is_contextual);
            } else {
                let t = self.untyped(function, node, i, *name, binding);
                self.declare(binding, &t, true);
            }
            is_param(binding, i as isize - shift);
        }
        self.link(places, &function.given_packs);
    }

    /// The variable that holds argument `i` in the body of a function.
    pub(super) fn param_place(&self, callee: &Type, i: usize) -> Option<Place> {
        let body = callee.body()?;
        let is_method = callee.function()?.is_method;
        let names = &body.file.source.names;
        let binding = match i.checked_sub(usize::from(is_method)) {
            Some(i) => names.binding_of(*header(body.file.tree(), body.node).0.get(i)?)?,
            None => *names.self_of.get(&body.node)?,
        };
        Some(self.root(binding))
    }

    /// Lets a test of one place say something about the others. `packs` holds the values that
    /// the places can hold together.
    pub(super) fn link(&self, places: Vec<(usize, Place)>, packs: &[Pack]) {
        if packs.len() < 2 {
            return;
        }
        let group = Rc::new(Group { places: Rc::new(places), packs: packs.to_vec() });
        for (_, place) in group.places.iter() {
            self.add_change(Change::OneOf(*place, group.clone()));
        }
    }

    /// What `...` holds in the body of a function.
    fn rest_of(&self, function: &Function, body: &Body) -> Vec<Pack> {
        if function.has_untyped_rest
            && function.name_of.is_some_and(|name| !self.escapes(name))
            && let Some(passed) = body.file.learned.passed_rest.borrow().get(&body.node)
        {
            return passed.clone();
        }
        vec![Pack::open(function.vararg.clone().unwrap_or_else(|| self.any()))]
    }

    /// The type of a parameter that no annotation or caller's signature gives. A local function
    /// that is only ever called has the types that its calls pass.
    fn untyped(&self, function: &Function, node: NodeId, i: usize, name: NodeId, binding: BindingId) -> Type {
        let file = self.current();
        if function.name_of.is_some_and(|name| !self.escapes(name)) {
            let passed = file.learned.passed.borrow();
            return passed.get(&node).and_then(|passed| passed.get(&i)).cloned().unwrap_or_else(|| self.any());
        }
        let is_read = file.source.names.variable(binding).is_read;
        if is_read && function.contextual.is_none() && !function.loose {
            self.report(name, "missing-param-type", || format!("`{}` has no type", file.text(name)));
        } else if function.loose && !file.learned.covered.borrow().contains(&node) {
            self.check_implicit(binding, &self.any(), name, None);
        }
        self.any()
    }

    /// Checks the bodies of the functions that the current body makes. They come last, because
    /// they see every variable that the body assigns.
    pub(super) fn drain(&self, is_quiet: bool) {
        let frame = self.frame();
        // A call that is not solved yet learns from these bodies.
        if is_quiet && !self.flow.recording.get() && !self.flow.is_learning.get() {
            return;
        }
        for pending in frame.pending.take() {
            let should_run = {
                let function = pending.function().expect("only functions wait");
                let is_checked = match function.ran {
                    Some(Ran::Aloud) => true,
                    Some(Ran::Quietly) => self.is_quiet(),
                    None => false,
                };
                !function.is_running.get() && !is_checked
            };
            if should_run {
                self.run_body(&pending, false);
            }
        }
        // The end of the body is not reachable after a `return`, but the handoffs were.
        self.set_dead(None);
        for handoff in frame.handoffs.borrow().iter() {
            let runs_inside = handoff.callee.as_ref().is_some_and(|(callee, index)| {
                let calls = self.calls_of(callee);
                calls.is_some_and(|calls| calls.params.borrow().contains(&(*index as isize)))
            });
            if !runs_inside && self.suspends(&handoff.function, &mut HashSet::new()) {
                self.report(handoff.node, "not-yieldable", || {
                    let want = self.show(&handoff.want);
                    format!("this function may suspend its coroutine, but `{want}` may not")
                });
            }
        }
    }

    /// Makes a variable known, with the type it starts with.
    pub(super) fn declare(&self, binding: BindingId, t: &Type, records: bool) {
        let (file, frame) = (self.current(), self.frame());
        let variable = file.source.names.variable(binding);
        frame.names.borrow().own.borrow_mut().insert(variable.name.clone(), binding);
        frame.visible.borrow_mut().insert(binding);
        let place = self.root(binding);
        self.give_place(place, t.clone());
        if let Some(declaration) = variable.declaration {
            self.see(declaration, self.info(binding).declared.as_ref().unwrap_or(t));
        }
        if records {
            self.record(binding, t);
        }
    }
}
