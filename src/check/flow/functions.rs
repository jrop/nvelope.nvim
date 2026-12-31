//! Functions: what each one is, what running its body shows, and what it returns.
use super::expressions::has_function;
use super::{Env, Frame, Locals, Mode, Summary, Uses};
use crate::check::{Checker, Code};
use crate::check::place::Place;
use crate::check::state::{Branches, Change, Group, State};
use crate::check::types::{Closure, Function, Intrinsic, Pack, Param, Type, Vars};
use crate::check::program::File;
use crate::parser::{BindingId, Edit, Kind, NodeId, Tree};
use crate::types::docs::{Comment, Doc, NamePlace};
use crate::types::syntax::{TypeKind, parse_whole};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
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

/// The edit that describes the parameter `name` in the comment of a function: above the parameters
/// after it, and above what the function returns. None when a comment there describes another
/// function, because the line has one before this.
fn add_param(file: &File, body: NodeId, name: NodeId, t: &str) -> Option<Edit> {
    let tree = file.tree();
    let span = tree.span(body);
    let line_start = (span.start + 1 - span.column) as usize;
    let before = &tree.source[line_start..span.start as usize];
    let own_word = before.windows(8).rposition(|word| word == b"function");
    let is_arrow = matches!(tree.kind(body), Kind::Arrow { .. });
    if has_function(&before[..own_word.filter(|_| !is_arrow).unwrap_or(before.len())]) {
        return None;
    }
    let docs = &file.docs;
    let block = docs.before(span.line);
    let names = header(tree, body).0;
    let later: Vec<String> = names.iter().skip_while(|other| **other != name).map(|name| file.text(*name)).collect();
    let is_below = |comment: &Comment| {
        let range = comment.span.start as usize..comment.span.end as usize;
        let describes_later = |tag: &NamePlace| range.contains(&tag.start) && later.contains(&tag.name);
        comment.tag(&docs.source).starts_with("return")
            || block.is_some_and(|block| docs.doc(block).param_names.iter().any(describes_later))
    };
    let mut comments = block.into_iter().flat_map(|block| &docs.comments[docs.blocks[block].comments.clone()]);
    let blank = before.iter().take_while(|byte| byte.is_ascii_whitespace()).count();
    let start = comments.find(|comment| is_below(comment)).map_or((line_start + blank) as u32, |found| found.span.start);
    Some(Edit { start, end: start, text: format!("--- @param {} {t}\n", file.text(name)).into_bytes() })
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
        let assigning = self.flow().assigning.borrow().clone();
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
                self.report_at(file.position(tag.start), Code::UndefinedDocParam, message, || None);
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
            if let Some(tag) = doc.intrinsic.as_ref().filter(|tag| Intrinsic::named(&tag.name).is_none()) {
                let message = || format!("there is no intrinsic `{}`", tag.name);
                self.report_at(file.position(tag.start), Code::UnknownIntrinsic, message, || None);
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
        if let Some(wanted) = &wanted {
            self.take_context(&mut function.params, wanted);
        }
        let closure = function.closure_mut();
        closure.env = env;
        closure.contextual = wanted.or_else(|| want.filter(|want| want.is_any()).cloned());
        *made.function_mut().expect("a signature is a function") = function;
        frame.pending.borrow_mut().push(made.clone());
        made
    }

    /// Gives the parameters of a function what the place that it is passed to says about them.
    fn take_context(&self, params: &mut [Param], wanted: &Type) {
        let packs = self.given_packs(wanted, params.len());
        for (i, param) in params.iter_mut().enumerate().filter(|(_, param)| param.ty.is_none()) {
            (param.ty, param.contextual) = (Some(self.at(&packs, i)), true);
        }
    }

    /// What a function without a `@return` has to return in the place that it is passed to.
    fn wanted_rets(&self, closure: &Closure) -> Option<Rc<Vec<Pack>>> {
        let wanted = closure.contextual.as_ref()?.function()?;
        // What the body of another function happens to return is no rule for this one.
        if wanted.closure.as_ref().is_some_and(|closure| !closure.stated) {
            return None;
        }
        let rets = wanted.rets.clone()?;
        let [only] = &rets[..] else { return None };
        // A function in the place of `fun(name: string)` may return anything.
        if wanted.closure.is_none() && *only == Pack::default() {
            return None;
        }
        let is_known = only.rest.is_none() && !only.items.iter().any(|t| self.has_vars(t));
        is_known.then(|| rets.clone())
    }
}

/// Running a function
impl Checker {
    /// What a function returns. A function without a `@return` is read when something first
    /// asks.
    pub(in crate::check) fn returns(&self, t: &Type) -> Rc<Vec<Pack>> {
        let anything = || Rc::new(vec![Pack::repeating(self.any())]);
        let (known, coroutine, can_run) = {
            let Some(function) = t.function() else { return anything() };
            let closure = function.closure.as_ref();
            let known = function.rets.clone().or_else(|| self.wanted_rets(closure?));
            (known, function.coroutine.clone(), closure.is_some_and(|closure| !closure.is_running.get()))
        };
        if let Some(known) = known {
            return known;
        }
        if let Some(body) = coroutine {
            return Rc::new(self.resumed(&body));
        }
        if !can_run {
            return anything();
        }
        // A function that waits for its check gets it now, so it runs only once.
        self.run_body(t);
        let rets = t.function().and_then(|function| function.rets.clone());
        rets.expect("a run gives a function its returns")
    }

    /// Runs the body of a function. A library is not checked, so its body only says something
    /// about other code.
    pub(super) fn run_body(&self, t: &Type) {
        let is_own = t.body().expect("only a function with a body runs").file.is_own;
        if is_own { self.run_own_body(t) } else { self.quietly(|| self.run_own_body(t)) }
    }

    fn run_own_body(&self, t: &Type) {
        /// How many bodies can run inside each other.
        const DEEPEST: u32 = 60;
        let flow = self.flow();
        if flow.nesting.get() > DEEPEST {
            let mut function = t.function_mut().expect("only a function runs");
            function.rets.get_or_insert_with(|| Rc::new(vec![Pack::repeating(self.any())]));
            return;
        }
        let function = t.function().expect("only a function runs").clone();
        let closure = function.closure.as_ref().expect("only a function with a body runs");
        let body = &closure.body;
        let was_running = closure.is_running.replace(true);
        {
            let mut function = t.function_mut().expect("only a function runs");
            let running = function.closure_mut();
            running.ran = if self.is_quiet() { running.ran.or(Some(Mode::Learn)) } else { Some(Mode::Report) };
        }
        let summary = Rc::<Summary>::default();
        body.file.learned.runs.borrow().bodies.set(body.node, summary.clone());
        let env = &closure.env;
        let frame = Rc::new(Frame {
            id: self.new_id(),
            body: Some(body.node),
            state: RefCell::new(env.state.clone()),
            vars: closure.vars.clone(),
            names: RefCell::new(Locals::inside(&env.names)),
            visible: Rc::new(RefCell::new(env.visible.borrow().clone())),
            want: if closure.stated { function.rets.clone() } else { self.wanted_rets(closure) },
            rest: self.rest_of(function.vararg.as_ref(), closure),
            cast: self.cast_in(&function),
            summary,
            ..Frame::default()
        });
        flow.nesting.set(flow.nesting.get() + 1);
        let outer_file = flow.file.replace(Some(body.file.clone()));
        let outer_frame = flow.frame.replace(Some(frame.clone()));
        self.log("body", || self.show(t));
        self.within(&body.file.signal, || {
            self.log_in(|| "  ".into(), || self.run_frame(t, &function, closure, &frame));
        });
        *flow.file.borrow_mut() = outer_file;
        *flow.frame.borrow_mut() = outer_frame;
        closure.is_running.set(was_running);
        flow.nesting.set(flow.nesting.get() - 1);
    }

    fn run_frame(&self, t: &Type, function: &Function, closure: &Closure, frame: &Frame) {
        let node = closure.body.node;
        self.solve_params(t, function, closure);
        self.bind_params(&function.params, closure);
        closure.lacks.iter().for_each(|place| self.know(*place, self.nil()));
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
                self.report_at(at, Code::MissingReturn, message, || None);
            }
            frame.found.borrow_mut().push(Pack::default());
            let exit = Branches { yes: self.copy_state(), no: self.copy_state() };
            self.note_exit(node, &self.nil(), exit);
        }
        let has_returns = t.function().is_some_and(|function| function.rets.is_some());
        let lacks_returns = !has_returns && self.wanted_rets(closure).is_none();
        if lacks_returns {
            let mut found = frame.found.borrow().clone();
            if found.is_empty() {
                found.push(Pack::of(vec![self.never()]));
            }
            let rets = Rc::new(self.tidy(found));
            t.function_mut().expect("only a function runs").rets = Some(rets);
        }
        self.drain();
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

    fn bind_params(&self, params: &[Param], closure: &Closure) {
        let (file, frame) = (self.current(), self.frame());
        let node = closure.body.node;
        let params: Vec<_> = closure.receiver.iter().chain(params).collect();
        let shift = isize::from(closure.receiver.is_some());
        let mut offset = 0;
        let is_param = |binding: BindingId, index: isize| {
            frame.params.borrow_mut().insert(self.root(binding), index);
        };
        if let Some(this) = file.source.names.self_of.get(&node) {
            offset = 1;
            let given = params.first().and_then(|param| param.ty.clone());
            self.declare(*this, &given.unwrap_or_else(|| self.any()), false);
            is_param(*this, 0);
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
                let t = self.untyped(closure, i, *name, binding);
                self.declare(binding, &t, true);
            }
            is_param(binding, i as isize - shift);
        }
        if let Some(wanted) = closure.contextual.as_ref().filter(|wanted| wanted.is_fn()) {
            self.link(places, &self.given_packs(wanted, params.len()));
        }
    }

    /// The variable that holds argument `i` in the body of a function.
    pub(super) fn param_place(&self, callee: &Type, i: usize) -> Option<Place> {
        self.place_of_param(&*callee.function()?, i)
    }

    /// The variable that a `@return_cast` is about in the body, and the type that it names.
    fn cast_in(&self, function: &Function) -> Option<(Place, Type)> {
        let (name, to) = function.cast.as_ref()?;
        let i = function.params.iter().rposition(|param| param.name == *name)?;
        let is_written = self.is_param_written(function, i);
        (!is_written).then_some((self.place_of_param(function, i)?, to.clone()))
    }

    fn place_of_param(&self, function: &Function, i: usize) -> Option<Place> {
        Some(self.root_in(&function.body()?.file, self.param_binding(function, i)?))
    }

    /// Whether the body can give parameter `i` another value.
    pub(super) fn is_param_written(&self, function: &Function, i: usize) -> bool {
        self.param_binding(function, i).is_none_or(|binding| {
            let body = function.body().expect("a parameter has a variable in a body");
            !body.file.source.names.variable(binding).writes.is_empty()
        })
    }

    fn param_binding(&self, function: &Function, i: usize) -> Option<BindingId> {
        let body = function.body()?;
        let is_method = function.is_method();
        let names = &body.file.source.names;
        match i.checked_sub(usize::from(is_method)) {
            Some(i) => names.binding_of(*header(body.file.tree(), body.node).0.get(i)?),
            None => names.self_of.get(&body.node).copied(),
        }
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
    fn rest_of(&self, vararg: Option<&Type>, closure: &Closure) -> Vec<Pack> {
        let body = &closure.body;
        if closure.has_untyped_rest
            && closure.name_of.is_some_and(|name| !self.escapes(name))
            && let Some(passed) = body.file.learned.passed_rest.borrow().get(&body.node)
        {
            return passed.clone();
        }
        vec![Pack::repeating(vararg.cloned().unwrap_or_else(|| self.any()))]
    }

    /// Finds out what the untyped parameters are from the places that the body gives them to, when
    /// other code can call the function. If it cannot, the calls say it.
    fn solve_params(&self, t: &Type, function: &Function, closure: &Closure) {
        let (body, learned) = (&closure.body, &closure.body.file.learned);
        let open: Vec<usize> = (0..function.params.len()).filter(|i| function.params[*i].ty.is_none()).collect();
        let is_solved = learned.solved.borrow().contains_key(&body.node);
        let calls_say = closure.name_of.is_some_and(|name| !self.escapes(name));
        if open.is_empty() || calls_say || is_solved || self.is_quiet() || self.trial().is_some() {
            return;
        }
        let mut copy = function.clone();
        for i in &open {
            (copy.params[*i].ty, copy.params[*i].contextual) = (Some(self.any()), true);
        }
        let uses = self.try_body(copy).uses;
        let solve = |i: usize| {
            let place = self.place_of_param(function, i).filter(|_| !self.is_param_written(function, i))?;
            let Uses { places, tested } = uses.get(&place)?;
            let goes_to = places.iter().cloned().reduce(|a, b| self.meet(&a, &b))?;
            let found = self.union([vec![goes_to], tested.clone()].concat());
            let passes = self.passes_with(t, i, &self.any(), &found);
            passes.then(|| self.log("solved", || format!("`{}` is {}", function.params[i].name, self.show(&found))));
            passes.then_some((i, found))
        };
        let solved = open.into_iter().filter_map(solve).collect();
        learned.solved.borrow_mut().insert(body.node, solved);
    }

    /// The type of a parameter that no annotation or caller's signature gives. The calls of a
    /// local function that is only ever called say what it gets.
    fn untyped(&self, closure: &Closure, i: usize, name: NodeId, binding: BindingId) -> Type {
        let (file, node) = (self.current(), closure.body.node);
        let of = |known: &RefCell<HashMap<NodeId, BTreeMap<usize, Type>>>| {
            known.borrow().get(&node).and_then(|types| types.get(&i)).cloned().unwrap_or_else(|| self.any())
        };
        if closure.name_of.is_some_and(|name| !self.escapes(name)) {
            return of(&file.learned.passed);
        }
        let is_read = file.source.names.variable(binding).is_read;
        let is_loose = closure.contextual.as_ref().is_some_and(Type::is_any);
        let solved = of(&file.learned.solved);
        if is_read && closure.contextual.is_none() {
            let text = file.text(name);
            let written = self.as_comment(&solved);
            let message = || match &written {
                Some(t) => format!("`{text}` has no type: the body uses it as `{t}`"),
                None => format!("`{text}` has no type"),
            };
            let fix = || Some(vec![add_param(&file, node, name, written.as_ref()?)?]);
            self.report_at(file.tree().span(name), Code::MissingParamType, message, fix);
        } else if is_loose && !file.learned.covered.borrow().contains(&node) {
            self.check_implicit(binding, &self.any(), name, None);
        }
        solved
    }

    /// `t` as a comment can write it, or None when nothing is known about it, or when its short
    /// form leaves something out.
    fn as_comment(&self, t: &Type) -> Option<String> {
        let text = self.show(t);
        let mut is_whole = !t.is_any() && !text.contains('\n');
        parse_whole(text.as_bytes()).ok()?.each(&mut |part| {
            is_whole &= match &part.kind {
                TypeKind::Invalid(_) => false,
                TypeKind::Name { name, .. } => self.is_type(name),
                _ => true,
            }
        });
        is_whole.then_some(text)
    }

    /// Checks the bodies of the functions that the current body makes. They come last, because
    /// they see every variable that the body assigns. The body of a library's function runs only
    /// when something needs it.
    pub(super) fn drain(&self) {
        let frame = self.frame();
        if !self.current().is_own {
            return;
        }
        for pending in frame.pending.take() {
            let should_run = {
                let function = pending.function().expect("only functions wait");
                let closure = function.closure.as_ref().expect("only functions with a body wait");
                let is_checked = match closure.ran {
                    Some(Mode::Report) => true,
                    Some(_) => self.is_quiet(),
                    None => false,
                };
                !closure.is_running.get() && !is_checked
            };
            if should_run {
                self.run_body(&pending);
            }
        }
        // The end of the body is not reachable after a `return`, but the handoffs were.
        self.set_dead(None);
        for handoff in frame.handoffs.borrow().iter() {
            let runs_inside = handoff.callee.as_ref().is_some_and(|(callee, index)| {
                let summary = self.summary_of(callee);
                summary.is_some_and(|summary| summary.params.borrow().contains(&(*index as isize)))
            });
            if !runs_inside && self.suspends(&handoff.function, &mut HashSet::new()) {
                self.report(handoff.node, Code::NotYieldable, || {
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
