//! Checks a project's Lua: its types against its LuaCATS annotations, and how the code is
//! written.
mod complete;
mod cycles;
mod definition;
mod definitions;
mod disable;
mod examples;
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
mod references;
mod relate;
mod rename;
mod shake;
mod signals;
mod signature;
mod state;
mod symbols;
mod types;

use crate::parser::{Edit, NodeId, Tree};
use crate::{Error, Result, build, files};
use libraries::Libraries;
pub use complete::{Completion, CompletionKind, Completions};
pub use fix::fixed;
pub use finding::{Code, Finding, Level, Levels};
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
    with_vars: RefCell<HashMap<u32, bool>>,
    /// How often an answer came from something that may still change.
    unsettled: Cell<u32>,
    last_id: Cell<u32>,
    failure: RefCell<Option<Error>>,
    flow: RefCell<Rc<flow::Flow>>,
    log: flow::Log,
    work: keeper::Work,
    most_steps: u64,
    /// The files that an earlier checker gave up, by path.
    given_up: BTreeMap<String, keeper::GivenUp>,
}

/// The findings, sorted by place, and how many sources were checked.
pub struct Report {
    pub findings: Vec<Finding>,
    pub files: usize,
    pub levels: Levels,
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
            with_vars: RefCell::default(),
            unsettled: Cell::new(0),
            last_id: Cell::new(0),
            failure: RefCell::default(),
            flow: RefCell::default(),
            log: flow::Log::default(),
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
        let (unreached, exported) = self.unreached(&own, false);
        let mut about_project = self.missing_async(&exported);
        about_project.extend(self.require_cycles(&own));
        for reachable in unreached {
            let definition = &reachable.definition;
            let file = &definition.file;
            let Some(field) = definition.field.as_ref().filter(|field| field.body.is_some()) else { continue };
            let span = file.tree().span(field.target);
            let is_followed = file.learned.followed.borrow().contains(&field.target);
            if is_followed {
                about_project.push(Finding {
                    path: file.path.clone(),
                    span,
                    code: Code::UnusedFunction,
                    message: format!("nothing uses `{}`", file.text(field.target)),
                    fix: None,
                });
            }
        }
        let mut by_path: HashMap<String, Vec<Finding>> = HashMap::new();
        for finding in about_project {
            by_path.entry(finding.path.clone()).or_default().push(finding);
        }
        let mut findings = Vec::new();
        for file in &own {
            let others = by_path.remove(&file.path).unwrap_or_default();
            findings.extend(self.findings_of(file, others, self.is_hand_written(self.below_root(&file.path))));
        }
        if let Some(error) = self.failed() {
            return Err(error);
        }
        self.finish(&mut findings);
        Ok(Report { findings, files: own.len(), levels: self.libraries.levels.clone() })
    }

    /// What is wrong with a file, without what its comments turn off. `others` are the findings
    /// that depend on the rest of the project.
    fn findings_of(&self, file: &Rc<File>, others: Vec<Finding>, reports_unused: bool) -> Vec<Finding> {
        // A question about a file with an error finds more, but a parser that guesses is no
        // proof.
        let mut unread = syntax_errors(&file.path, file.tree());
        if unread.is_empty() {
            unread.extend(self.given_up(file).cloned());
        }
        if !unread.is_empty() {
            unread.extend(disable::apply(file, others, false));
            return unread;
        }
        let mut findings: Vec<Finding> = file.learned.findings.borrow().values().cloned().collect();
        findings.extend(self.check_annotations(file));
        if file.is_definition {
            findings.extend(self.check_definitions(file));
        }
        let present = file.learned.present.borrow();
        let is_wrong = |finding: &&Finding| {
            let name = || String::from_utf8_lossy(&file.tree().source[finding.span.range()]);
            finding.code == Code::UndefinedGlobal
                && (present.contains(&finding.span.start) || self.is_known_global(&name()))
        };
        findings.extend(file.source.lint.iter().filter(|finding| !is_wrong(finding)).cloned());
        findings.extend(others);
        disable::apply(file, findings, reports_unused)
    }

    /// Leaves out the findings that the project turns off, gives the others their paths below the
    /// root, and sorts them by place. A comment for a code that is off is used, so this comes
    /// after the comments.
    fn finish(&self, findings: &mut Vec<Finding>) {
        findings.retain(|finding| self.libraries.levels.of(finding.code) != Level::Off);
        for finding in &mut *findings {
            finding.path = self.below_root(&finding.path).to_string();
        }
        let place = |finding: &Finding| (finding.path.clone(), finding.span.line, finding.span.column, finding.code);
        findings.sort_by_cached_key(place);
    }

    fn below_root<'a>(&self, path: &'a str) -> &'a str {
        path.strip_prefix(&self.root).and_then(|path| path.strip_prefix('/')).unwrap_or(path)
    }

    /// The functions that may suspend, although nothing tells the project's users.
    fn missing_async(&self, exported: &[Rc<Reachable>]) -> Vec<Finding> {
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
            seen.insert((file.id, field.target));
            let name = file.text(field.target);
            out.push(Finding {
                path: file.path.clone(),
                span,
                code: Code::MissingAsync,
                message: format!("`{name}` may suspend its coroutine, so it needs `--- @async`"),
                fix: Some(vec![add_async(file, definition.statement)]),
            });
        }
        out
    }
}

fn syntax_errors(path: &str, tree: &Tree) -> Vec<Finding> {
    let findings = tree.errors.iter().map(|error| Finding {
        path: path.to_string(),
        span: error.span,
        code: Code::Syntax,
        message: String::from_utf8_lossy(&error.message).into_owned(),
        fix: None,
    });
    findings.collect()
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
    /// One line per finding that is left, below what a fix changed.
    pub text: String,
    /// What keeps the outputs of the build scripts from being up to date.
    pub stale: Vec<String>,
    pub summary: String,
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

/// Checks a project. When `should_fix` says so, it first runs the build scripts and fixes the
/// findings that carry a fix.
pub fn run(root: &Path, should_fix: bool) -> Result<Outcome> {
    let Fixed { report, fixed, built, stale } = with_deep_stack(|| find_and_fix(root, should_fix))?;
    let mut text: String = built.iter().map(|line| format!("{line}\n")).collect();
    if fixed > 0 {
        text += &format!("fixed {fixed} findings\n");
    }
    let is_warning = |finding: &&Finding| report.levels.of(finding.code) == Level::Warning;
    let warnings = report.findings.iter().filter(is_warning).count();
    let errors = report.findings.len() - warnings;
    for finding in &report.findings {
        let severity = if is_warning(&finding) {
            "warning".yellow()
        } else {
            "error".red()
        };
        let path = finding.path.bold();
        let at = format!(":{}:{}:", finding.span.line, finding.span.column).dimmed();
        let message = quote(&finding.message, |code| code.cyan().to_string());
        text += &format!("{path}{at} {severity}: {}: {message}\n", finding.code);
    }
    let mut summary =
        format!("{}, {} in {}", counted(errors, "error"), counted(warnings, "warning"), counted(report.files, "file"));
    let off = report.levels.count_off();
    if off > 0 {
        summary += &format!(" ({} off)", counted(off, "code"));
    }
    let summary = match (errors, warnings) {
        (0, 0) => summary.green(),
        (0, _) => summary.yellow(),
        _ => summary.red(),
    }
    .to_string();
    Ok(Outcome { text, stale, summary, errors, warnings })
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

/// Prints how the check of one file of the project goes.
#[cfg(debug_assertions)]
pub fn log(root: &Path, path: &Path) -> Result<()> {
    let path = files::absolute(path)?;
    with_deep_stack(|| Keeper::new(root)?.ask(|checker| checker.check_and_log(&path)))
}

/// What a check found, and what it changed before.
struct Fixed {
    report: Report,
    fixed: usize,
    built: BTreeSet<String>,
    stale: Vec<String>,
}

fn find_and_fix(root: &Path, should_fix: bool) -> Result<Fixed> {
    let (mut fixed, mut built) = (0, BTreeSet::new());
    // A script that fails does not hide the findings, which are about the outputs on disk.
    let mut bring_up_to_date = || {
        if !should_fix {
            return build::check(root).unwrap_or_else(|Error(problem)| vec![problem]);
        }
        let lines = build::run(root, root, false).map(|lines| built.extend(lines));
        lines.err().map(|Error(problem)| problem).into_iter().collect()
    };
    let mut stale = bring_up_to_date();
    let mut keeper = Keeper::new(root)?;
    let mut report = keeper.ask(Checker::check)?;
    loop {
        let now = if should_fix { fix::apply(root, &report.findings)? } else { 0 };
        if now == 0 {
            break;
        }
        fixed += now;
        // A fix can add a check that the types module does not have yet.
        stale = bring_up_to_date();
        // A fix can uncover another, such as an `if` that now ends the function.
        keeper.is_stale = true;
        report = keeper.ask(Checker::check)?;
    }
    examples::check(root, &mut keeper, &mut report)?;
    Ok(Fixed { report, fixed, built, stale })
}
