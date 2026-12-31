//! What `nvl log` prints: each statement of one file that the checker reaches, and below it what
//! the checker finds out there. A release build has neither the command nor this code, because the
//! compiler removes what `is_logging` never lets run.
use super::Variation;
use crate::check::Checker;
use crate::check::place::{Place, Step};
use crate::check::relate::Subst;
use crate::check::state::{Change, Dead, Effects, State};
use crate::check::types::{Function, Pack, Type};
use crate::parser::{BindingId, NodeId};
use colored::Colorize;
use std::cell::RefCell;
use std::io::Write;

#[derive(Default)]
pub struct Log {
    /// The file to log, or None when nothing is.
    path: RefCell<Option<String>>,
    /// What stands before each line now, the outermost first. An example is `trial | `.
    scopes: RefCell<Vec<String>>,
}

/// Lines
impl Checker {
    /// Checks one file of the project, and prints how.
    #[cfg(debug_assertions)]
    pub(in crate::check) fn check_and_log(&self, path: &str) -> crate::Result<()> {
        if !self.own().has(path) {
            crate::bail!("{} is not a Lua file of this project", self.below_root(path));
        }
        let file = self.file(path);
        if let Some(error) = file.tree().errors.first() {
            let message = String::from_utf8_lossy(&error.message);
            crate::bail!("{}:{}:{}: {message}", self.below_root(path), error.span.line, error.span.column);
        }
        *self.log.path.borrow_mut() = Some(path.to_string());
        self.check_file(&file);
        if let Some(finding) = self.given_up(&file) {
            crate::bail!("{}:{}: {}", self.below_root(path), finding.span.line, finding.message);
        }
        self.failed().map_or(Ok(()), Err)
    }

    fn is_logging(&self) -> bool {
        cfg!(debug_assertions)
            && self.log.path.borrow().as_ref().is_some_and(|path| {
                self.flow().file.borrow().as_ref().is_some_and(|file| file.path == *path)
            })
    }

    fn print_line(&self, line: &str, text: &str) {
        let scopes = self.log.scopes.borrow().concat();
        // A reader such as `head` may stop early.
        let _ = writeln!(std::io::stdout(), "{:>4}  {}{text}", line.dimmed(), scopes.magenta());
    }

    /// Prints one thing that the checker found out. `word` says what kind of thing it is.
    pub(in crate::check) fn log(&self, word: &str, text: impl FnOnce() -> String) {
        if self.is_logging() {
            self.print_line("", &format!("{} {:<7} {}", "->".dimmed(), word.cyan(), text()));
        }
    }

    /// Puts `scope` before each line that `run` prints.
    pub(super) fn log_in<T>(&self, scope: impl FnOnce() -> String, run: impl FnOnce() -> T) -> T {
        if !self.is_logging() {
            return run();
        }
        self.log.scopes.borrow_mut().push(scope());
        let result = run();
        self.log.scopes.borrow_mut().pop();
        result
    }

    /// Puts what a truthy value proves, or any other one, behind the words that say so.
    pub(super) fn log_branch<T>(&self, value: impl Fn() -> String, yes: bool, run: impl FnOnce() -> T) -> T {
        let truth = if yes { "truthy" } else { "falsy" };
        self.log_in(|| format!("if {} is {truth} | ", value()), run)
    }

    /// Prints the first line of a statement.
    pub(super) fn log_statement(&self, node: NodeId) {
        if self.is_logging() {
            let (file, span) = (self.current(), self.current().tree().span(node));
            let text = file.text(node);
            let code = text.lines().next().unwrap_or_default();
            let indent = " ".repeat(span.column as usize - 1);
            self.print_line(&span.line.to_string(), &format!("{indent}{}", code.bold()));
        }
    }
}

fn show_step(step: &Step) -> String {
    match step {
        Step::Field(name) => format!("each field `{}`", String::from_utf8_lossy(name)),
        Step::Global(name) => format!("the global `{}`", String::from_utf8_lossy(name)),
        Step::Item => "each item".into(),
        Step::Length => "each length".into(),
    }
}

/// Facts
impl Checker {
    fn show_place(&self, place: Place) -> String {
        let file = self.current();
        let name_of = |variable| {
            String::from_utf8_lossy(&file.source.names.variable(BindingId(variable)).name).into_owned()
        };
        self.places.borrow().show(place, &name_of)
    }

    fn show_packs(&self, packs: &[Pack]) -> String {
        let shown = packs.iter().map(|pack| format!("({})", self.show(&self.pack(pack.clone()))));
        shown.collect::<Vec<_>>().join(" or ")
    }

    pub(super) fn log_change(&self, change: &Change) {
        match change {
            Change::Holds(place, t) => {
                self.log("holds", || format!("{}: {}", self.show_place(*place), self.show(t)));
            }
            Change::Means(place, condition) => self.log("means", || {
                format!("a test of {} is a test of `{}`", self.show_place(*place), self.code(condition.node))
            }),
            Change::OneOf(place, group) => self.log("linked", || {
                let places: Vec<String> = group.places.iter().map(|(_, place)| self.show_place(*place)).collect();
                format!("{} to ({}), which is {}", self.show_place(*place), places.join(", "), self.show_packs(&group.packs))
            }),
            Change::Assigned(place) => {
                self.log("forget", || format!("{}, which gets a new value", self.show_place(*place)));
            }
            Change::Did(effects) => self.log("effect", || self.show_effects(effects)),
        }
    }

    fn show_effects(&self, effects: &Effects) -> String {
        let show = |step, value| format!("writes {} in {}", self.show(value), show_step(step));
        let fields = effects.fields.iter().map(|(step, write)| show(step, &write.value));
        // The table can be a variable of another file, so this file may not have a name for it.
        let tables = effects.tables.values().map(|t| format!("writes {} in any field of a table", self.show(t)));
        let mut out: Vec<String> = fields.chain(tables).collect();
        out.extend(effects.shrinks.then(|| "removes items from a list".to_string()));
        out.extend(effects.unknown.then(|| "runs unknown code, which may write any field".to_string()));
        if out.is_empty() { "none".into() } else { out.join(", ") }
    }

    /// Prints what a place holds after two paths, from what it holds after each.
    pub(in crate::check) fn log_joined(&self, place: Place, [a, b]: [&Type; 2], both: &Type) {
        self.log("join", || {
            format!("{}: {} on one path, {} on the other, so {}", self.show_place(place), self.show(a), self.show(b), self.show(both))
        });
    }

    pub(super) fn log_dead(&self, why: Dead) {
        self.log("dead", || match why {
            Dead::Stopped => "no run goes on from here".into(),
            Dead::NoValue => "the types leave no value that gets here".into(),
        });
    }

    /// Prints that only one of two paths goes on, unless the other one never ran.
    pub(in crate::check) fn log_dead_end(&self, a: &State, b: &State) {
        let has_run = |state: &State| state.changes().next().is_some();
        for (ended, other) in [(a, b), (b, a)] {
            if ended.dead.is_some() && has_run(ended) && other.dead.is_none() {
                self.log("join", || "one path ended, so what the other one knows is true from here".into());
            }
        }
    }
}

/// Calls
impl Checker {
    pub(super) fn log_question(&self, function: &Function, variation: &Variation) {
        let param = |i: &usize| function.params.get(*i).map_or("...", |param| &param.name).to_string();
        self.log("ask", || match variation {
            Variation::Readonly(i) => format!("does the function only read `{}`?", param(i)),
            Variation::Param(i, _) => format!("does the function also take this type for `{}`?", param(i)),
            Variation::Solved(_) => "does the function work with these type parameters?".into(),
            Variation::Lacks(_) => "does the function work before each variable has a value?".into(),
        });
    }

    /// Prints what the type parameters in `vars` became.
    pub(in crate::check) fn log_solved<'a>(&self, word: &str, vars: impl Iterator<Item = &'a Type>, solved: &Subst) {
        for var in vars {
            self.log(word, || format!("{} = {}", self.show(var), self.show(&solved[var])));
        }
    }
}
