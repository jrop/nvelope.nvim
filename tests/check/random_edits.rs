//! Random edits of a real project. What a checker finds after many of them must be what a new
//! one finds.
use crate::project;
use nvelope::check::{Checker, Finding, with_deep_stack};
use nvelope::files::{own_lua, read, write};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

#[derive(Clone, Debug)]
enum Step {
    Edit { path: String, how: String, text: Vec<u8> },
    Undo(String),
    Hover(String, usize),
    Complete(String, usize),
    Define(String, usize),
    Check,
}

impl Step {
    fn name(&self) -> String {
        match self {
            Step::Edit { path, how, .. } => format!("{path}: {how}"),
            other => format!("{other:?}"),
        }
    }
}

type Texts = BTreeMap<String, Vec<u8>>;

fn take(checker: &Checker, texts: &mut Texts, step: &Step) {
    match step {
        Step::Edit { path, text, .. } => {
            texts.insert(path.clone(), text.clone());
            checker.hold(texts);
        }
        Step::Undo(path) => {
            texts.remove(path);
            checker.hold(texts);
        }
        Step::Hover(path, at) => drop(checker.hover(path, *at)),
        Step::Complete(path, at) => drop(checker.completions(path, *at)),
        Step::Define(path, at) => drop(checker.definition(path, *at)),
        Step::Check => drop(checker.check().unwrap()),
    }
}

/// Each finding, with the words of its message in alphabetical order. A union such as `A|B`
/// lists its types in the order in which the checker met them, which an edit can change.
fn show(checker: &Checker) -> Vec<String> {
    let show_finding = |finding: &Finding| {
        let mut words: Vec<&str> = finding.message.split(|c: char| !c.is_alphanumeric()).collect();
        words.sort_unstable();
        let (span, message) = (&finding.span, words.join(" "));
        format!("{}:{}:{} {} {}", finding.path, span.line, span.column, finding.code, message.trim_start())
    };
    checker.check().unwrap().findings.iter().map(show_finding).collect()
}

/// The findings that only one of the two checkers has.
fn difference(kept: &Checker, root: &Path, texts: &Texts) -> Option<Vec<String>> {
    let fresh = Checker::open(root).unwrap();
    fresh.hold(texts);
    let (found, wanted) = (show(kept), show(&fresh));
    let only = |who: &str, a: &[String], b: &[String]| {
        a.iter().filter(|line| !b.contains(line)).map(|line| format!("only {who}: {line}")).collect::<Vec<_>>()
    };
    (found != wanted).then(|| [only("kept", &found, &wanted), only("new", &wanted, &found)].concat())
}

fn replay(root: &Path, steps: &[Step]) -> Option<Vec<String>> {
    let (kept, mut texts) = (Checker::open(root).unwrap(), Texts::new());
    for step in steps {
        take(&kept, &mut texts, step);
    }
    difference(&kept, root, &texts)
}

/// The fewest of the steps after which the two still differ.
fn shrink(root: &Path, mut steps: Vec<Step>) -> Vec<Step> {
    let mut size = steps.len() / 2;
    while size > 0 {
        let mut end = steps.len();
        while end > 0 {
            let start = end.saturating_sub(size);
            let mut fewer = steps.clone();
            fewer.drain(start..end);
            if replay(root, &fewer).is_some() {
                steps = fewer;
            }
            end = start;
        }
        size /= 2;
    }
    steps
}

fn edit(path: String, text: &[u8], mut below: impl FnMut(usize) -> usize) -> Step {
    let mut lines: Vec<&[u8]> = text.split(|byte| *byte == b'\n').collect();
    let (at, other) = (below(lines.len()), below(lines.len()));
    let how = match below(4) {
        0 => {
            lines.remove(at);
            format!("remove line {}", at + 1)
        }
        1 => {
            lines.insert(at, lines[at]);
            format!("double line {}", at + 1)
        }
        2 => {
            lines.swap(at, other);
            format!("swap lines {} and {}", at + 1, other + 1)
        }
        _ => {
            lines.insert(at, b"local extra = 1");
            format!("add a local at line {}", at + 1)
        }
    };
    Step::Edit { path, how, text: lines.join(&b'\n') }
}

/// `EDITS` asks for longer series, and `SEED` picks other ones.
#[test]
fn find_what_a_new_check_finds() {
    let number = |name: &str| std::env::var(name).ok().map(|text| text.parse::<u64>().expect("a number"));
    let (edits, first) = (number("EDITS").unwrap_or(10), number("SEED").unwrap_or(1));
    std::thread::scope(|scope| {
        for seed in first..first + 4 {
            scope.spawn(move || compare_after(edits, seed));
        }
    });
}

/// Ends the test when an edit takes too long, because a test cannot stop a thread that hangs.
fn watch(seed: u64, steps: &Receiver<String>) {
    const LONGEST: Duration = Duration::from_secs(120);
    let mut last = String::new();
    loop {
        match steps.recv_timeout(LONGEST) {
            Ok(step) => last = step,
            Err(RecvTimeoutError::Disconnected) => return println!("seed {seed} ended after: {last}"),
            Err(RecvTimeoutError::Timeout) => {
                // The test runner shows nothing that `println!` wrote before the end of a process.
                writeln!(std::io::stderr(), "seed {seed} hangs after: {last}").unwrap();
                std::process::exit(1);
            }
        }
    }
}

fn compare_after(edits: u64, seed: u64) {
    let (sender, receiver) = channel();
    std::thread::spawn(move || watch(seed, &receiver));
    let mut state = seed * 0x9E37_79B9;
    let mut below = |end: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % end.max(1) as u64) as usize
    };
    let folder = project(&[]);
    let root = folder.0.as_path();
    let runtime = nvelope::nvim::variable("VIMRUNTIME").expect("nvim is on PATH");
    let sources = Path::new(&runtime).join("lua/vim/treesitter");
    for path in own_lua(&sources).unwrap() {
        let text = read(&sources.join(&path)).unwrap().unwrap();
        write(&root.join("lua/demo").join(path), &text).unwrap();
    }
    let paths = own_lua(root).unwrap();
    with_deep_stack(|| {
        let (kept, mut texts, mut steps) = (Checker::open(root).unwrap(), Texts::new(), Vec::new());
        let mut done = 0;
        while done < edits {
            let path = paths[below(paths.len())].clone();
            let text = texts.get(&path).cloned().unwrap_or_else(|| read(&root.join(&path)).unwrap().unwrap());
            let at = below(text.len());
            let step = match below(8) {
                0 => Step::Hover(path, at),
                1 => Step::Complete(path, at),
                2 => Step::Define(path, at),
                3 => Step::Undo(path),
                _ => edit(path, &text, &mut below),
            };
            let is_edit = matches!(step, Step::Edit { .. } | Step::Undo(_));
            sender.send(format!("edit {done}, {}", step.name())).unwrap();
            take(&kept, &mut texts, &step);
            steps.push(step);
            if !is_edit {
                continue;
            }
            done += 1;
            if below(2) == 0 {
                continue;
            }
            if difference(&kept, root, &texts).is_none() {
                steps.push(Step::Check);
                continue;
            }
            let steps = shrink(root, steps);
            steps.iter().for_each(|step| println!("{}", step.name()));
            panic!("{:#?}", replay(root, &steps));
        }
    });
}
