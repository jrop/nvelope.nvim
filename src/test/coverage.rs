//! `nvl test --coverage`: which lines of the project's modules ran.
//!
//! The host says which lines hold code, because its LuaJIT decides that. Each process of the
//! run, i.e., a worker or a Neovim that a spec starts, writes the lines that it runs to a file
//! of its own (`lua/nvl/test/coverage.lua`).
use super::worker::Start;
use crate::{Error, Result, bail, files};
use colored::{Color, Colorize};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// What there is to run in a file, or why the host cannot load it.
type Code = std::result::Result<BTreeSet<usize>, String>;

pub struct Coverage {
    files: Vec<(String, Code)>,
}

/// Whether a file only declares types: it opens with `---@meta`.
fn is_meta(source: &[u8]) -> bool {
    source.strip_prefix(b"---").is_some_and(|rest| rest.trim_ascii_start().starts_with(b"@meta"))
}

/// The modules that a spec can run: those that a person writes, without the build scripts.
fn modules() -> Result<Vec<(String, Vec<u8>)>> {
    let mut found = Vec::new();
    for path in files::hand_written(Path::new("."))? {
        if !path.starts_with("lua/") || path.contains("/vendor/") || path.ends_with(".build.lua") {
            continue;
        }
        let source = files::read(Path::new(&path))?.unwrap_or_default();
        if !is_meta(&source) {
            found.push((path, source));
        }
    }
    Ok(found)
}

/// The lines from a `-- luacov: disable` to the next `-- luacov: enable`, or to the end. Each
/// marker has a line to itself, as in luacov.
fn disabled(source: &[u8]) -> BTreeSet<usize> {
    let mut is_disabled = false;
    let mut out = BTreeSet::new();
    for (line, number) in source.split(|byte| *byte == b'\n').zip(1..) {
        let marker = line.trim_ascii().strip_prefix(b"--").map(<[u8]>::trim_ascii_start);
        match marker.and_then(|text| text.strip_prefix(b"luacov:")).map(<[u8]>::trim_ascii) {
            Some(b"disable") => is_disabled = true,
            Some(b"enable") => is_disabled = false,
            _ if is_disabled => drop(out.insert(number)),
            _ => {}
        }
    }
    out
}

fn numbers(text: &str) -> BTreeSet<usize> {
    text.split_whitespace().map(|number| number.parse().expect("the host writes numbers")).collect()
}

/// The lines that ran, by the file that they are in. A process that was stopped can leave its
/// last line short.
fn lines_that_ran(folder: &Path) -> Result<HashMap<PathBuf, BTreeSet<usize>>> {
    let mut ran: HashMap<PathBuf, BTreeSet<usize>> = HashMap::new();
    for name in files::all_files(folder) {
        let text = files::read(&folder.join(name))?.unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        for line in text.split_inclusive('\n').filter_map(|line| line.strip_suffix('\n')) {
            let mut fields = line.splitn(3, '\t');
            let mut next = || fields.next().expect("a process writes three fields");
            let (number, cwd, path) = (next(), next(), next());
            let number = number.parse().expect("a process writes numbers");
            ran.entry(Path::new(cwd).join(path)).or_default().insert(number);
        }
    }
    // Processes can name one file in several ways, such as through a link.
    let mut out: HashMap<PathBuf, BTreeSet<usize>> = HashMap::new();
    for (path, lines) in ran {
        if let Ok(path) = path.canonicalize() {
            out.entry(path).or_default().extend(lines);
        }
    }
    Ok(out)
}

/// Line numbers in short, such as `3, 7-9`.
fn ranges(lines: impl Iterator<Item = usize>) -> String {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for line in lines {
        match ranges.last_mut() {
            Some((_, last)) if *last + 1 == line => *last = line,
            _ => ranges.push((line, line)),
        }
    }
    let text = |(first, last)| if first == last { format!("{first}") } else { format!("{first}-{last}") };
    ranges.into_iter().map(text).collect::<Vec<_>>().join(", ")
}

/// The share of the lines that ran, such as ` 87.5%  7/8`.
fn share(ran: usize, all: usize) -> String {
    let percent = if all == 0 { 100.0 } else { ran as f64 / all as f64 * 100.0 };
    let percent = format!("{percent:6.1}%").color(if ran == all { Color::Green } else { Color::Yellow });
    format!("{percent}  {ran}/{all}")
}

impl Coverage {
    /// Asks the host of `start` which lines there are to run.
    pub fn new(start: &Start) -> Result<Coverage> {
        let modules = modules()?;
        let paths: Vec<&str> = modules.iter().map(|(path, _)| &**path).collect();
        let listed = start.list_code(&paths)?;
        if listed.lines().count() != modules.len() {
            bail!("--coverage needs a host with LuaJIT, whose `jit.util` lists the lines of a file");
        }
        let code = |line: &str, source: &[u8]| match line.split_once('\t') {
            Some(("lines", lines)) => Ok(&numbers(lines) - &disabled(source)),
            _ => Err(line.trim_start_matches("error\t").to_string()),
        };
        let files = modules.iter().zip(listed.lines());
        Ok(Coverage { files: files.map(|((path, source), line)| (path.clone(), code(line, source))).collect() })
    }

    /// The report, after a run whose processes wrote their files to `folder`.
    pub fn report(&self, folder: &Path) -> Result<String> {
        let ran = lines_that_ran(folder)?;
        let none = BTreeSet::new();
        let width = self.files.iter().map(|(path, _)| path.len()).max().unwrap_or(0).max("total".len());
        let mut out = format!("\n{}\n", "Coverage".bold());
        let (mut all_ran, mut all) = (0, 0);
        for (path, code) in &self.files {
            let (share, note) = match code {
                Err(message) => (format!("{}  0/0", "      -".red()), format!("did not load: {message}")),
                Ok(code) => {
                    let full = Path::new(path).canonicalize();
                    let full = full.map_err(|error| Error(format!("cannot find {path}: {error}")))?;
                    let missed = code - ran.get(&full).unwrap_or(&none);
                    let hit = code.len() - missed.len();
                    (all_ran, all) = (all_ran + hit, all + code.len());
                    let note = if missed.is_empty() { String::new() } else { format!("missed: {}", ranges(missed.into_iter())) };
                    (share(hit, code.len()), note)
                }
            };
            let note = if note.is_empty() { note } else { format!("  {note}").dimmed().to_string() };
            out += &format!("  {path:width$} {share}{note}\n");
        }
        out += &format!("  {:width$} {}", "total", share(all_ran, all));
        Ok(out)
    }
}
