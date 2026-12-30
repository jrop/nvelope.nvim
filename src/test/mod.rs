//! `nvl test`: finds the spec files, runs them in worker processes, and reports.
//!
//! This program never runs a spec itself. A worker is the host that the project's code runs
//! in, such as `nvim --clean -l`, or this program again. It loads one spec file, runs cases of
//! it, and writes what happens to a file.
mod coverage;
mod lowered;
mod report;
mod worker;

use crate::glob::Glob;
use crate::interpreter::{self, Interpreter};
use crate::nvim::{self, Neovim};
use crate::{Error, Result, bail, build, deps, files, literal};
use coverage::Coverage;
use lowered::Lowered;
use report::Report;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use worker::{Event, Job, Running, Which};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    File,
    Case,
}

pub struct Options {
    /// Files, folders, and globs. `spec` without one.
    pub paths: Vec<String>,
    pub exclude: Vec<String>,
    /// A text that the full name of a case must contain.
    pub filter: String,
    pub isolate: Unit,
    pub jobs: usize,
    pub timeout: Option<Duration>,
    /// The command that runs a Lua file, with spaces between its words.
    pub host: Option<String>,
    /// The versions of Neovim to run on, in turn.
    pub neovim: Vec<String>,
    /// Whether to run the specs in a copy of the project in Lua 5.1.
    pub lowers: bool,
    /// Whether to report which lines of `lua/` ran.
    pub has_coverage: bool,
}

/// How often to look for a worker that hangs, and for a signal to stop.
const TICK: Duration = Duration::from_millis(50);

// ----------------------------------------------------------------------------
// Spec files
// ----------------------------------------------------------------------------

/// A path of the command line as this program writes paths, such as `spec/a_spec.lua`.
fn normal(path: &str) -> String {
    let path = path.replace('\\', "/");
    let path = path.trim_start_matches("./").trim_end_matches('/');
    if path.is_empty() || path == "." { String::new() } else { path.to_string() }
}

/// The folder that holds everything that a glob can match.
fn folder_of(glob: &str) -> String {
    let segments = glob.split('/').take_while(|segment| !segment.contains(['*', '?', '[', '{']));
    segments.collect::<Vec<_>>().join("/")
}

fn below(folder: &str) -> Result<Vec<String>> {
    let root = if folder.is_empty() { "." } else { folder };
    let paths = files::lua_files(Path::new(root), |_| true)?;
    Ok(paths.into_iter().map(|path| if folder.is_empty() { path } else { format!("{folder}/{path}") }).collect())
}

/// The spec files that the paths of the command line stand for, sorted.
fn find(paths: &[String], exclude: &[String]) -> Result<Vec<String>> {
    let glob = |text: &str| Glob::new(text).map_err(|Error(message)| Error(format!("invalid glob {text:?}: {message}")));
    let exclude = exclude.iter().map(|text| glob(text)).collect::<Result<Vec<_>>>()?;
    let mut found = BTreeSet::new();
    for path in paths {
        let path = normal(path);
        if Path::new(&path).is_file() {
            found.insert(path);
        } else if path.is_empty() || Path::new(&path).is_dir() {
            found.extend(below(&path)?.into_iter().filter(|path| path.ends_with("_spec.lua")));
        } else {
            let glob = glob(&path)?;
            found.extend(below(&folder_of(&path))?.into_iter().filter(|path| glob.matches(path)));
        }
    }
    found.retain(|path| !exclude.iter().any(|glob| glob.matches(path)));
    if found.is_empty() {
        bail!("no spec files matched {}", paths.join(" "));
    }
    Ok(found.into_iter().collect())
}

// ----------------------------------------------------------------------------
// The run
// ----------------------------------------------------------------------------

/// What is known about a spec file so far. Its report waits for the files before it.
#[derive(Default)]
struct SpecFile {
    /// The events of its jobs, by the place of the job.
    done: BTreeMap<usize, Vec<Event>>,
    /// How many jobs it has. Its first job finds out.
    jobs: Option<usize>,
}

impl SpecFile {
    fn is_done(&self) -> bool {
        self.jobs == Some(self.done.len())
    }
}

/// Runs the specs on each Neovim that the options name, prints the reports, and returns the
/// exit status.
pub fn run(options: &Options) -> Result<u8> {
    let default = ["spec".to_string()];
    let paths = find(if options.paths.is_empty() { &default } else { &options.paths }, &options.exclude)?;
    deps::check_installed()?;
    for built in build::run(Path::new("."), Path::new("."), false)? {
        println!("{built}");
    }
    let _lowered = if options.lowers { Some(Lowered::enter()?) } else { None };
    let mut libs = interpreter::libs()?;
    if !options.neovim.is_empty() && !libs.iter().any(|lib| lib == "neovim") {
        libs.push("neovim".to_string());
    }
    nvim::on_each(&options.neovim, "test", |neovim| run_on(options, &paths, &libs, neovim))
}

fn run_on(options: &Options, paths: &[String], libs: &[String], neovim: Option<&Neovim>) -> Result<u8> {
    let interpreter = match &options.host {
        Some(command) => Interpreter::from_command(command)?,
        None => Interpreter::new(libs, neovim)
            .map_err(|Error(message)| Error(format!("{message}: add --host '<command that runs a Lua file>'")))?,
    };
    let folder = files::TemporaryFolder::new()?;
    let ran = folder.0.join("ran");
    std::fs::create_dir(&ran).map_err(|error| Error(format!("cannot make {}: {error}", ran.display())))?;
    let start = worker::Start::new(&folder.0, libs, interpreter, neovim, options.has_coverage.then(|| ran.clone()))?;
    let coverage = if options.has_coverage { Some(Coverage::new(&start)?) } else { None };

    let first = if options.isolate == Unit::Case { Which::First } else { Which::All };
    let mut queue: BTreeMap<(usize, usize), Which> = (0..paths.len()).map(|file| ((file, 0), first.clone())).collect();
    let mut found: Vec<SpecFile> = paths.iter().map(|_| SpecFile::default()).collect();
    let mut running: BTreeMap<(usize, usize), Running> = BTreeMap::new();
    let (sender, finished) = mpsc::channel();
    let mut report = Report::new();
    let mut printed = 0;
    let stop = worker::StopSignal::listen();
    while printed < paths.len() {
        while running.len() < options.jobs
            && let Some((place, which)) = queue.pop_first()
        {
            let job = Job { path: &paths[place.0], which, filter: &options.filter };
            running.insert(place, start.spawn(job, place, sender.clone())?);
        }
        match finished.recv_timeout(TICK) {
            Ok((place, ended)) => {
                let worker = running.remove(&place).expect("a worker ends once");
                let results = worker.results(ended, &paths[place.0])?;
                let file = &mut found[place.0];
                if place.1 == 0 {
                    let others = if options.isolate == Unit::Case { results.chosen.get(1..) } else { None };
                    let others = others.unwrap_or_default();
                    file.jobs = Some(1 + others.len());
                    queue.extend(others.iter().zip(1..).map(|((id, name), at)| ((place.0, at), Which::One(*id, name.clone()))));
                }
                file.done.insert(place.1, results.events);
            }
            Err(_) => {
                if let Some(signal) = stop.received() {
                    bail!("stopped by signal {signal}");
                }
            }
        }
        if let Some(limit) = options.timeout {
            let now = Instant::now();
            running.values_mut().for_each(|worker| worker.watch(limit, now));
        }
        while found.get(printed).is_some_and(SpecFile::is_done) {
            report.file(&paths[printed]);
            let done = std::mem::take(&mut found[printed].done);
            done.into_values().flatten().for_each(|event| report.event(&paths[printed], event));
            printed += 1;
        }
    }
    report.summary();
    if let Some(coverage) = coverage {
        println!("{}", coverage.report(&ran)?);
    }
    if !options.lowers
        && let Some(path) = lowered::refused(&report.messages())?
    {
        println!("{path} has syntax that this host cannot load. Run it as Lua 5.1 with: nvl test --lower");
    }
    Ok(u8::from(report.has_failed()))
}

/// Lua code that gives each built-in module of a spec to `require`.
fn preload(modules: impl Iterator<Item = (&'static str, &'static str)>) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, source) in modules {
        // The name of the chunk is how a traceback leaves the frames of the runner out.
        let chunk = literal::string(format!("={name}").as_bytes());
        let name = literal::string(name.as_bytes());
        let source = literal::quote(source.as_bytes());
        out.extend([b"package.preload[", &name[..], b"] = assert(loadstring(", &source, b", ", &chunk, b"))\n"].concat());
    }
    out
}
