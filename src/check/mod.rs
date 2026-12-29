//! Checks a project's Lua: its types against its LuaCATS annotations, and how the code is
//! written.
mod complete;
mod cycles;
mod definition;
mod definitions;
mod disable;
mod finding;
mod fix;
mod flow;
mod globals;
mod highlight;
mod highlighting;
mod hover;
mod keeper;
mod layer;
mod libraries;
mod lint;
mod lua_format;
mod lua_pattern;
mod marks;
mod names;
mod origins;
mod place;
mod program;
mod reach;
mod relate;
mod rename;
mod shake;
mod signals;
mod signature;
mod state;
mod symbols;
mod types;

use crate::parser::{Edit, NodeId};
use crate::{Error, Result, files};
use libraries::Libraries;
use disable::Uses;
pub use complete::{Completion, CompletionKind, Completions};
pub use finding::Finding;
pub use highlight::Highlight;
pub use highlighting::TypedToken;
pub use keeper::Keeper;
use program::File;
use reach::Reachable;
pub use libraries::{Host, host_of, json_decoder};
pub use shake::{SHAKEN_ROOT, shake};
pub use signature::{Signature, SignatureHelp};
use colored::Colorize;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
pub use symbols::{Symbol, SymbolKind};
pub use types::Origin;

/// Everything that a check knows, which a later check can start from.
pub struct Checker {
    /// The project's folder.
    root: String,
    libraries: Libraries,
    /// The texts that stand in for the files on disk, by path.
    buffers: RefCell<HashMap<String, Arc<[u8]>>>,
    /// Whether the project has no other sources than `buffers`.
    is_sealed: bool,
    /// What was read before anything asked for it, by path.
    ahead: RefCell<HashMap<String, program::ReadAhead>>,
    pool: types::Pool,
    places: RefCell<place::Places>,
    signals: signals::Signals,
    /// Whether each pair of types that was compared fits.
    subs: RefCell<HashMap<(u32, u32, bool), bool>>,
    /// Whether the tables being compared are in one without a declared type.
    is_widening: Cell<bool>,
    with_vars: RefCell<HashMap<u32, bool>>,
    /// The type parameters that the calls around this point have still to solve. Those of the
    /// innermost call come last.
    unsolved: RefCell<Vec<types::Type>>,
    /// Which fact was learned when, so that a failed attempt can take its own back.
    learned: RefCell<Vec<relate::Learned>>,
    /// How many pairs of types are being compared.
    pairs_open: Cell<u32>,
    /// How often an answer came from what another file returns.
    opened: Cell<u32>,
    last_id: Cell<u32>,
    failure: RefCell<Option<Error>>,
    flow: flow::Flow,
    work: keeper::Work,
    most_steps: u64,
    /// The files that an earlier checker gave up, by path.
    given_up: BTreeMap<String, keeper::GivenUp>,
}

/// The findings, sorted by place, and how many sources were checked.
pub struct Report {
    pub findings: Vec<Finding>,
    pub files: usize,
}

impl Checker {
    fn new(root: String, libraries: Libraries, buffers: Option<HashMap<String, Arc<[u8]>>>) -> Checker {
        Checker {
            root,
            libraries,
            is_sealed: buffers.is_some(),
            buffers: RefCell::new(buffers.unwrap_or_default()),
            ahead: RefCell::default(),
            pool: types::Pool::new(),
            places: RefCell::default(),
            signals: signals::Signals::default(),
            subs: RefCell::default(),
            is_widening: Cell::default(),
            with_vars: RefCell::default(),
            unsolved: RefCell::default(),
            learned: RefCell::default(),
            pairs_open: Cell::new(0),
            opened: Cell::new(0),
            last_id: Cell::new(0),
            failure: RefCell::default(),
            flow: flow::Flow::default(),
            work: keeper::Work::default(),
            most_steps: keeper::MOST_STEPS,
            given_up: BTreeMap::new(),
        }
    }

    pub fn open(root: &Path) -> Result<Checker> {
        let root = files::absolute(root)?;
        let libraries = Libraries::of(&root)?;
        let checker = Checker::new(root, libraries, None);
        checker.read_ahead()?;
        Ok(checker)
    }

    /// Whether the project now names other libraries, or one of them changed. Then only a new
    /// checker is right.
    pub fn is_outdated(&self) -> Result<bool> {
        self.libraries.are_outdated()
    }

    /// The text of a source that this program carries, such as `<std>`, which describes Lua.
    pub fn shipped_source(&self, path: &str) -> Option<&[u8]> {
        let source = self.libraries.standard.source(path).filter(|source| source.path.starts_with('<'));
        source.map(|source| &source.text[..])
    }

    fn new_id(&self) -> u32 {
        self.last_id.set(self.last_id.get() + 1);
        self.last_id.get()
    }

    /// Checks one source of the project that is not checked yet, and says whether there was
    /// one. A caller that also has other work can do it between two of these calls.
    pub fn check_next(&self) -> bool {
        for path in &self.own().paths {
            let file = self.file(path);
            if file.tree().errors.is_empty() && !file.is_checked() {
                self.check_file(&file);
                return true;
            }
        }
        false
    }

    /// Checks the project's own sources, or only what changed since the last time.
    fn check_own(&self) -> Vec<Rc<File>> {
        let own: Vec<Rc<File>> = self.own().paths.iter().map(|path| self.file(path)).collect();
        for file in own.iter().filter(|file| file.tree().errors.is_empty()) {
            self.check_file(file);
        }
        own
    }

    /// Everything that is wrong with the project.
    pub fn check(&self) -> Result<Report> {
        let own = self.check_own();
        let mut findings = Vec::new();
        // What the rules about the whole project hide can change without the file.
        let mut uses: HashMap<u32, Uses> = own.iter().map(|file| (file.id, file.uses.borrow().clone())).collect();
        for file in &own {
            let errors = &file.tree().errors;
            findings.extend(errors.iter().map(|error| Finding {
                path: file.path.clone(),
                span: error.span,
                code: "syntax",
                message: String::from_utf8_lossy(&error.message).into_owned(),
                fix: None,
            }));
            // A question about such a file finds more, but a parser that guesses is no proof.
            if !errors.is_empty() {
                continue;
            }
            if let Some(finding) = self.given_up(file) {
                findings.push(finding.clone());
                continue;
            }
            findings.extend(file.findings.borrow().iter().cloned());
            let used = uses.get_mut(&file.id).expect("each file has its uses");
            let found = self.check_annotations(file).into_iter().chain(file.source.lint.iter().cloned());
            findings.extend(found.filter(|finding| {
                !disable::hides(&file.disables, finding.span.line, finding.code, used)
            }));
        }
        let (unreached, exported) = self.unreached(&own, false);
        findings.extend(self.missing_async(&exported, &mut uses));
        findings.extend(self.require_cycles(&own, &mut uses));
        for reachable in unreached {
            let definition = &reachable.definition;
            let file = &definition.file;
            let Some(field) = definition.field.as_ref().filter(|field| field.body.is_some()) else { continue };
            let span = file.tree().span(field.target);
            let is_followed = file.learned.followed.borrow().contains(&field.target);
            let used = uses.get_mut(&file.id).expect("each file has its uses");
            if is_followed && !disable::hides(&file.disables, span.line, "unused-function", used) {
                findings.push(Finding {
                    path: file.path.clone(),
                    span,
                    code: "unused-function",
                    message: format!("nothing uses `{}`", file.text(field.target)),
                    fix: None,
                });
            }
        }
        let hand_written: BTreeSet<String> = files::hand_written(Path::new(&self.root))?.into_iter().collect();
        for file in own.iter().filter(|file| file.tree().errors.is_empty()) {
            if hand_written.contains(self.below_root(&file.path)) {
                let used = uses.get_mut(&file.id).expect("each file has its uses");
                findings.extend(disable::unused(&file.path, &file.docs.source, &file.disables, used));
            }
        }
        if let Some(error) = self.failed() {
            return Err(error);
        }
        for finding in &mut findings {
            finding.path = self.below_root(&finding.path).to_string();
        }
        let place = |finding: &Finding| (finding.path.clone(), finding.span.line, finding.span.column, finding.code);
        findings.sort_by_cached_key(place);
        Ok(Report { findings, files: own.len() })
    }

    fn below_root<'a>(&self, path: &'a str) -> &'a str {
        path.strip_prefix(&self.root).and_then(|path| path.strip_prefix('/')).unwrap_or(path)
    }

    /// The functions that may suspend, although nothing tells the project's users.
    fn missing_async(&self, exported: &[Rc<Reachable>], uses: &mut HashMap<u32, Uses>) -> Vec<Finding> {
        const CODE: &str = "missing-async";
        let mut out = Vec::new();
        let mut seen: HashSet<(u32, NodeId)> = HashSet::new();
        for reachable in exported {
            let definition = &reachable.definition;
            let file = &definition.file;
            let Some(field) = &definition.field else { continue };
            let Some(body) = field.body else { continue };
            let doc = file.doc_at(file.tree().span(definition.statement).line);
            let class = reachable.class.as_ref().and_then(types::Type::class);
            let name = crate::literal::Key::String(field.name.clone());
            let is_stated = doc.is_some_and(|doc| doc.is_async)
                || class.is_some_and(|class| class.declared.borrow().contains_key(&name));
            if is_stated || !self.may_suspend(file, body) || seen.contains(&(file.id, field.target)) {
                continue;
            }
            let span = file.tree().span(field.target);
            let used = uses.get_mut(&file.id).expect("each file has its uses");
            if disable::hides(&file.disables, span.line, CODE, used) {
                continue;
            }
            seen.insert((file.id, field.target));
            let name = file.text(field.target);
            out.push(Finding {
                path: file.path.clone(),
                span,
                code: CODE,
                message: format!("`{name}` may suspend its coroutine, so it needs `--- @async`"),
                fix: Some(vec![add_async(file, definition.statement)]),
            });
        }
        out
    }
}

/// The edit that puts `@async` above the first tag of a function's comment, or right above a
/// function without a tag.
fn add_async(file: &File, statement: NodeId) -> Edit {
    let span = file.tree().span(statement);
    let docs = &file.docs;
    let comments = docs.before(span.line).map(|block| &docs.comments[docs.blocks[block].comments.clone()]);
    let tagged = comments.unwrap_or_default().iter().find(|comment| !comment.tag(&docs.source).is_empty());
    let start = tagged.map_or(span.start, |comment| comment.span.start);
    Edit { start, end: start, text: b"--- @async\n".to_vec() }
}

/// How `nvl check` ended.
pub struct Outcome {
    /// One line per finding that is left, then a summary.
    pub text: String,
    pub errors: usize,
    pub warnings: usize,
}

fn counted(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

/// Runs something that calls itself deeply on a thread whose stack is large enough for it.
pub fn with_deep_stack<T: Send>(run: impl FnOnce() -> T + Send) -> T {
    const STACK_BYTES: usize = 1 << 30;
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().stack_size(STACK_BYTES).spawn_scoped(scope, run);
        thread.expect("the system can start a thread").join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

/// Checks a project, and first fixes the findings that carry a fix when `should_fix` says so.
pub fn run(root: &Path, should_fix: bool) -> Result<Outcome> {
    let (report, fixed) = with_deep_stack(|| find_and_fix(root, should_fix))?;
    let mut text = String::new();
    if fixed > 0 {
        text += &format!("fixed {fixed} findings\n");
    }
    let warnings = report.findings.iter().filter(|finding| finding.is_warning()).count();
    let errors = report.findings.len() - warnings;
    for finding in &report.findings {
        let severity = if finding.is_warning() {
            "warning".yellow()
        } else {
            "error".red()
        };
        let path = finding.path.bold();
        let at = format!(":{}:{}:", finding.span.line, finding.span.column).dimmed();
        let message = quote(&finding.message, |code| code.cyan().to_string());
        text += &format!("{path}{at} {severity}: {}: {message}\n", finding.code);
    }
    let summary =
        format!("{}, {} in {}", counted(errors, "error"), counted(warnings, "warning"), counted(report.files, "file"));
    text += &match (errors, warnings) {
        (0, 0) => summary.green(),
        (0, _) => summary.yellow(),
        _ => summary.red(),
    }
    .to_string();
    Ok(Outcome { text, errors, warnings })
}

/// `message` with `draw` applied to each piece of code in backquotes.
fn quote(message: &str, draw: impl Fn(&str) -> String) -> String {
    let mut out = String::new();
    let mut rest = message;
    while let Some((before, after)) = rest.split_once('`')
        && let Some((code, more)) = after.split_once('`')
    {
        out += before;
        out += &draw(&format!("`{code}`"));
        rest = more;
    }
    out + rest
}

fn find_and_fix(root: &Path, should_fix: bool) -> Result<(Report, usize)> {
    let mut keeper = Keeper::new(root)?;
    let mut report = keeper.ask(Checker::check)?;
    let mut fixed = 0;
    if !should_fix {
        return Ok((report, fixed));
    }
    loop {
        let now = fix::apply(root, &report.findings)?;
        if now == 0 {
            return Ok((report, fixed));
        }
        fixed += now;
        // A fix can uncover another, such as an `if` that now ends the function.
        keeper.is_stale = true;
        report = keeper.ask(Checker::check)?;
    }
}
