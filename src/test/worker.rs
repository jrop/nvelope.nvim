//! A worker process, and what it wrote.
use super::preload;
use crate::check::host_of;
use crate::interpreter::{Interpreter, MODULES};
use crate::literal::string;
use crate::nvim::Neovim;
use crate::{Error, Result, bail, builtin, files};
use std::collections::BTreeSet;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

/// Which cases of a file a worker runs.
#[derive(Clone)]
pub enum Which {
    All,
    /// The first one that the filter keeps. It also says which others there are.
    First,
    /// The one with this id and name.
    One(u32, String),
}

pub struct Job<'a> {
    pub path: &'a str,
    pub which: Which,
    pub filter: &'a str,
}

/// The place of a file, and of the job in it.
pub type Place = (usize, usize);

// ----------------------------------------------------------------------------
// Start
// ----------------------------------------------------------------------------

/// The variables that describe the terminal, the connection, and the editor of the person who
/// runs the specs. An example is SSH_CONNECTION, with which Neovim 0.13 shows the name of the
/// host in its status line. What a project sets for its specs is not here, so it reaches them.
const SESSION: [&str; 13] = [
    "COLORTERM",
    "NVIM",
    "NVIM_APPNAME",
    "NVIM_LISTEN_ADDRESS",
    "SSH_CLIENT",
    "SSH_CONNECTION",
    "SSH_TTY",
    "TERM",
    "TERM_PROGRAM",
    "TERM_PROGRAM_VERSION",
    "TMUX",
    "TMUX_PANE",
    "WEZTERM_EXECUTABLE",
];

/// How to start a worker.
pub struct Start<'a> {
    folder: &'a Path,
    interpreter: Interpreter,
    neovim: Option<&'a Neovim>,
    /// The file that gives a worker the built-in modules.
    modules: String,
    /// The folder for the lines that ran, when somebody asked for them.
    coverage: Option<PathBuf>,
}

fn quoted(text: &str) -> String {
    String::from_utf8_lossy(&string(text.as_bytes())).into_owned()
}

fn cannot_run(command: &Command, error: std::io::Error) -> Error {
    Error(format!("cannot run {}: {error}", command.get_program().to_string_lossy()))
}

impl<'a> Start<'a> {
    pub fn new(
        folder: &'a Path,
        libs: &[String],
        interpreter: Interpreter,
        neovim: Option<&'a Neovim>,
        coverage: Option<PathBuf>,
    ) -> Result<Start<'a>> {
        let modules = builtin::TEST.into_iter().filter(|builtin| builtin.is_for(libs));
        let mut modules = preload(modules.map(|builtin| (builtin.name, builtin.source)));
        if let Some(host) = host_of(libs) {
            modules.extend(preload(std::iter::once(("nvl.host", host.test))));
        }
        let path = folder.join("modules.lua");
        files::write(&path, &modules)?;
        let modules = files::absolute(&path)?;
        Ok(Start { folder, interpreter, neovim, modules, coverage })
    }

    /// The command that runs `code` in the host, from the file `script`. The code can require
    /// the built-in modules.
    fn command(&self, script: &Path, code: &str) -> Result<Command> {
        files::write(script, format!("dofile({})\n{code}", quoted(&self.modules)).as_bytes())?;
        let mut command = self.interpreter.command(script);
        if let Some(neovim) = self.neovim {
            neovim.set_environment(&mut command, None)?;
        }
        for name in SESSION {
            command.env_remove(name);
        }
        command.stdin(Stdio::null());
        Ok(command)
    }

    /// What `nvl.test.coverage` says about each file, in lines.
    pub fn list_code(&self, paths: &[&str]) -> Result<String> {
        let out = self.folder.join("code");
        let list: Vec<String> = paths.iter().map(|path| quoted(path)).collect();
        let code = format!("require('nvl.test.coverage').list({{ {} }}, {})\n", list.join(", "), quoted(&files::absolute(&out)?));
        let mut command = self.command(&self.folder.join("list.lua"), &code)?;
        let ended = command.output().map_err(|error| cannot_run(&command, error))?;
        if !ended.status.success() {
            bail!("cannot list the lines of the project: {}", String::from_utf8_lossy(&ended.stderr).trim());
        }
        Ok(String::from_utf8_lossy(&files::read(&out)?.unwrap_or_default()).into_owned())
    }

    /// Starts a worker, which sends its exit status when it ends.
    pub fn spawn(&self, job: Job, place: Place, sender: Sender<(Place, ExitStatus)>) -> Result<Running> {
        let at = |end: &str| self.folder.join(format!("{}-{}.{end}", place.0, place.1));
        let (events, output, script) = (at("events"), at("output"), at("lua"));
        let which = match &job.which {
            Which::All => String::new(),
            Which::First => ", first = true".to_string(),
            Which::One(id, _) => format!(", id = {id}"),
        };
        let coverage = match &self.coverage {
            Some(folder) => {
                let path = folder.join(format!("{}-{}", place.0, place.1));
                format!(", coverage = {}", quoted(&files::absolute(&path)?))
            }
            None => String::new(),
        };
        let code = format!(
            "local host = package.preload['nvl.host'] and require 'nvl.host'\n\
             package.path = '{MODULES};' .. package.path\n\
             require 'nvl.test.worker'({{ path = {}, events = {}, filter = {}{which}{coverage} }}, host)\n",
            quoted(job.path),
            quoted(&files::absolute(&events)?),
            quoted(job.filter),
        );
        let mut command = self.command(&script, &code)?;
        // Both streams share one place in the file, so the output keeps its order.
        let stdout = File::create(&output).map_err(|error| cannot_run(&command, error))?;
        let stderr = stdout.try_clone().map_err(|error| cannot_run(&command, error))?;
        command.stdout(stdout).stderr(stderr);
        // A group of its own, so that nothing that a spec starts outlives the worker.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child: Child = command.spawn().map_err(|error| cannot_run(&command, error))?;
        let pid = child.id();
        std::thread::spawn(move || {
            let status = child.wait().expect("the worker is a child of this program");
            // The run may have stopped already.
            let _ = sender.send((place, status));
        });
        Ok(Running { pid, events, output, size: 0, changed: Instant::now(), killed_for: None, which: job.which })
    }
}

// ----------------------------------------------------------------------------
// While it runs
// ----------------------------------------------------------------------------

pub struct Running {
    pid: u32,
    events: PathBuf,
    output: PathBuf,
    /// The size of the file with the events, and when it changed.
    size: u64,
    changed: Instant,
    /// The limit that the worker did not keep.
    killed_for: Option<Duration>,
    which: Which,
}

#[cfg(unix)]
unsafe extern "C" {
    fn kill(pid: i32, signal: i32) -> i32;
    fn signal(signal: i32, handler: usize) -> usize;
}

/// Ends the worker and all that it started.
#[cfg(unix)]
fn kill_group(pid: u32) {
    const SIGKILL: i32 = 9;
    // SAFETY: it only sends a signal. A negative number names the group of the worker.
    unsafe { kill(-(pid as i32), SIGKILL) };
}

#[cfg(windows)]
fn kill_group(pid: u32) {
    let mut command = Command::new("taskkill");
    // It fails when the worker has already ended.
    let _ = command.args(["/T", "/F", "/PID", &pid.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// What a worker started must not outlive it, also when this program stops early.
#[cfg(unix)]
impl Drop for Running {
    fn drop(&mut self) {
        kill_group(self.pid);
    }
}

impl Running {
    /// Ends the worker when it has written no event for `limit`.
    pub fn watch(&mut self, limit: Duration, now: Instant) {
        let size = std::fs::metadata(&self.events).map_or(0, |data| data.len());
        if size != self.size {
            (self.size, self.changed) = (size, now);
        }
        if self.killed_for.is_none() && now - self.changed > limit {
            self.killed_for = Some(limit);
            kill_group(self.pid);
        }
    }
}

/// Whether someone asked this program to stop. The workers have groups of their own, so a
/// Ctrl-C in the terminal does not reach them.
pub struct StopSignal(());

#[cfg(unix)]
static STOP: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

#[cfg(unix)]
extern "C" fn remember(signal: i32) {
    STOP.store(signal, std::sync::atomic::Ordering::Relaxed);
}

impl StopSignal {
    pub fn listen() -> StopSignal {
        #[cfg(unix)]
        for number in [1, 2, 15] {
            // SAFETY: the handler only stores a number.
            unsafe { signal(number, remember as extern "C" fn(i32) as usize) };
        }
        StopSignal(())
    }

    /// The number of the signal, such as 2 for a Ctrl-C.
    pub fn received(&self) -> Option<u8> {
        #[cfg(unix)]
        return u8::try_from(STOP.load(std::sync::atomic::Ordering::Relaxed)).ok().filter(|signal| *signal != 0);
        #[cfg(not(unix))]
        None
    }
}

// ----------------------------------------------------------------------------
// What it wrote
// ----------------------------------------------------------------------------

/// What the report prints.
pub enum Event {
    LoadError { message: String },
    Pass { name: String, ms: f64 },
    /// `ms` is nothing when the case never ran.
    Fail { name: String, message: String, ms: Option<f64>, output: String },
    Pending { name: String },
}

pub struct Results {
    /// The ids of the cases that the filter keeps, from a worker that was not given one.
    pub chosen: Vec<(u32, String)>,
    pub events: Vec<Event>,
}

/// One line of the file with the events. `nvl.test.worker` writes it.
struct Line {
    /// The size of the worker's output at that time.
    offset: usize,
    kind: String,
    id: Option<u32>,
    ms: Option<f64>,
    name: String,
    message: String,
}

fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(char) = chars.next() {
        out.push(match char {
            '\\' => match chars.next() {
                Some('n') => '\n',
                Some('t') => '\t',
                other => other.unwrap_or('\\'),
            },
            char => char,
        });
    }
    out
}

fn read_line(line: &str) -> Option<Line> {
    let mut fields = line.split('\t');
    Some(Line {
        offset: fields.next()?.parse().ok()?,
        kind: fields.next()?.to_string(),
        id: fields.next()?.parse().ok(),
        ms: fields.next()?.parse().ok(),
        name: unescape(fields.next()?),
        message: unescape(fields.next()?),
    })
}

fn describe(status: ExitStatus) -> String {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return format!("the worker was killed by signal {signal}");
    }
    format!("the worker exited with code {}", status.code().unwrap_or(1))
}

impl Running {
    /// What the worker did, after it ended with `status`. A worker that ended early fails the
    /// case that it was running, and each case that it did not reach.
    pub fn results(self, status: ExitStatus, path: &str) -> Result<Results> {
        let read = |path: &Path| Ok::<_, Error>(files::read(path)?.unwrap_or_default());
        let (events, output) = (read(&self.events)?, read(&self.output)?);
        let printed = |from: usize, to: usize| {
            let to = to.min(output.len());
            String::from_utf8_lossy(&output[from.min(to)..to]).into_owned()
        };
        // A worker that was killed can leave its last line short.
        let complete = events.iter().rposition(|byte| *byte == b'\n').map_or(0, |end| end + 1);
        let text = String::from_utf8_lossy(&events[..complete]);

        let mut out = Results { chosen: Vec::new(), events: Vec::new() };
        // The cases that it must report, with their names. It chooses the first one itself.
        let mut wanted = match &self.which {
            Which::One(id, name) => vec![(*id, name.clone())],
            _ => Vec::new(),
        };
        let mut reported = BTreeSet::new();
        let mut offset = 0;
        let mut running = None;
        let (mut has_loaded, mut is_done) = (true, false);
        for line in text.lines() {
            let line = read_line(line).expect("the worker writes whole lines");
            let Line { offset: end, kind, id, ms, name, message } = line;
            running = None;
            match &*kind {
                "chosen" => {
                    let id = id.expect("a case has an id");
                    if matches!(self.which, Which::All) || wanted.is_empty() {
                        wanted.push((id, name.clone()));
                    }
                    out.chosen.push((id, name));
                }
                "done" => is_done = true,
                "start" => running = Some((id, name)),
                "load_error" => {
                    has_loaded = false;
                    out.events.push(Event::LoadError { message });
                }
                kind => {
                    reported.extend(id);
                    out.events.push(match kind {
                        "pass" => Event::Pass { name, ms: ms.unwrap_or_default() },
                        "pending" => Event::Pending { name },
                        _ => Event::Fail { name, message, ms, output: printed(offset, end) },
                    });
                }
            }
            offset = end;
        }

        wanted.retain(|(id, _)| !reported.contains(id));
        if is_done && has_loaded && status.success() {
            return Ok(out);
        }
        // A worker can also end with 0, when a spec calls `os.exit(0)`.
        let reason = match self.killed_for {
            Some(limit) => format!("timed out: the worker wrote nothing for {} ms", limit.as_millis()),
            None if !has_loaded => "the file did not load".to_string(),
            None => describe(status),
        };
        let (id, name) = running.unwrap_or_else(|| (None, path.to_string()));
        if has_loaded {
            let output = printed(offset, output.len());
            out.events.push(Event::Fail { name, message: reason.clone(), ms: None, output });
        }
        for (_, name) in wanted.into_iter().filter(|(missing, _)| Some(*missing) != id) {
            let message = format!("did not run: {reason}");
            out.events.push(Event::Fail { name, message, ms: None, output: String::new() });
        }
        Ok(out)
    }
}
