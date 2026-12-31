//! Keeps one checker for every question about a project, and ends a check that does not come to
//! an end by itself.
use super::finding::{Code, Finding};
use super::program::File;
use super::Checker;
use crate::parser::Span;
use crate::{Error, Result, files};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

/// How many steps the check of one file can take. The largest file of a real project takes
/// about 30,000.
pub(super) const MOST_STEPS: u64 = 1_000_000;

/// The work on one file.
#[derive(Default)]
pub(super) struct Work {
    file: RefCell<Option<Rc<File>>>,
    /// The last statement of the file that ran.
    at: Cell<Span>,
    steps: Cell<u64>,
}

/// A file whose check took too many steps, with the text that it had then.
#[derive(Clone)]
pub(super) struct GivenUp {
    text: Arc<[u8]>,
    pub finding: Finding,
}

impl Checker {
    /// Runs the check of a file, which has a limit of its own.
    pub(super) fn work_on(&self, file: &Rc<File>, run: impl FnOnce()) {
        let work = &self.work;
        let outer = (work.file.replace(Some(file.clone())), work.at.take(), work.steps.take());
        run();
        *work.file.borrow_mut() = outer.0;
        work.at.set(outer.1);
        work.steps.set(outer.2);
    }

    /// Notes that a statement of `file` runs.
    pub(super) fn reach(&self, file: &Rc<File>, statement: Span) {
        if self.work.file.borrow().as_ref().is_some_and(|own| Rc::ptr_eq(own, file)) {
            self.work.at.set(statement);
        }
        self.count_work();
    }

    /// Counts a piece of work, and gives up the file when it is one too many.
    pub(super) fn count_work(&self) {
        let steps = self.work.steps.get() + 1;
        self.work.steps.set(steps);
        if steps <= self.most_steps {
            return;
        }
        let Some(file) = self.work.file.borrow().clone() else { return };
        let message = "the checker gave up here, which is a bug in nvl; it did not check this file".to_string();
        let (path, span) = (file.path.clone(), self.work.at.get());
        let text = self.text(&path);
        resume_unwind(Box::new(GivenUp { text, finding: Finding { path, span, code: Code::GaveUp, message, fix: None } }));
    }

    /// What to report about a file that an earlier check gave up, while its text is the same.
    pub(super) fn given_up(&self, file: &File) -> Option<&Finding> {
        let given_up = self.given_up.get(&file.path)?;
        (given_up.text == self.text(&file.path)).then_some(&given_up.finding)
    }
}

/// The checker of a project, and what it reads. A check that fails leaves values that are half
/// computed, so a new checker answers the next question.
pub struct Keeper {
    /// The project's folder.
    pub root: String,
    /// The texts that stand in for the files on disk, by path below the root.
    pub buffers: BTreeMap<String, String>,
    /// Whether the project may have changed since `checker` last looked.
    pub is_stale: bool,
    checker: Option<Checker>,
    given_up: BTreeMap<String, GivenUp>,
    /// How many steps the check of one file can take.
    pub most_steps: u64,
}

impl Keeper {
    pub fn new(root: &Path) -> Result<Keeper> {
        Ok(Keeper {
            root: files::absolute(root)?,
            buffers: BTreeMap::new(),
            is_stale: true,
            checker: None,
            given_up: BTreeMap::new(),
            most_steps: MOST_STEPS,
        })
    }

    /// Asks the checker about the project as it is now. When the checker gives up a file, it
    /// starts again without that file.
    pub fn ask<T>(&mut self, question: impl Fn(&Checker) -> Result<T>) -> Result<T> {
        loop {
            let asked = catch_unwind(AssertUnwindSafe(|| {
                let checker = self.current()?;
                let answer = question(&checker)?;
                Ok((checker, answer))
            }));
            self.is_stale = true;
            let failure = match asked {
                Ok(asked) => {
                    let (checker, answer) = asked?;
                    (self.checker, self.is_stale) = (Some(checker), false);
                    return Ok(answer);
                }
                Err(failure) => failure,
            };
            let given_up = failure.downcast::<GivenUp>().map_err(|panic| message_of(&*panic))?;
            self.given_up.insert(given_up.finding.path.clone(), *given_up);
        }
    }

    fn current(&mut self) -> Result<Checker> {
        let checker = match self.checker.take() {
            Some(checker) if !self.is_stale || !checker.is_outdated()? => checker,
            _ => {
                let mut checker = Checker::open(Path::new(&self.root))?;
                (checker.most_steps, checker.given_up) = (self.most_steps, self.given_up.clone());
                checker
            }
        };
        if self.is_stale {
            let texts = self.buffers.iter().map(|(path, text)| (path.clone(), text.clone().into_bytes()));
            checker.hold(&texts.collect());
        }
        Ok(checker)
    }
}

/// How a question ends when the checker fails.
fn message_of(panic: &(dyn Any + Send)) -> Error {
    let text = panic.downcast_ref::<String>().cloned();
    let text = text.or_else(|| panic.downcast_ref::<&str>().map(|text| text.to_string()));
    Error(text.unwrap_or_else(|| "the check failed".into()))
}
