//! Runs `nvl` as a person does: as a program, in small projects.
mod arguments;
mod build;
mod bundle;
mod check;
mod checks;
mod dead_code;
mod define;
mod deps;
mod fix;
mod fmt;
mod fold;
mod init;
mod levels;
mod libs;
#[cfg(debug_assertions)]
mod log;
mod lsp;
mod lower;
mod markdown;
mod project_files;
mod publish;
mod require;
mod test;
mod types;
mod vendored;
mod virtual_module;
#[cfg(unix)]
mod nvim;
#[cfg(unix)]
mod releases;
#[cfg(unix)]
mod run;

use nvelope::files::{TemporaryFolder, write};
use serde_json::{Value as Json, json};
use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

// ----------------------------------------------------------------------------
// Programs
// ----------------------------------------------------------------------------

/// How long a program may take, which is much longer than any of them needs.
const LONGEST: Duration = Duration::from_secs(120);

#[derive(Debug)]
struct Output {
    /// Nothing when a signal ended the program.
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Output {
    /// What a program that must succeed printed.
    #[track_caller]
    fn ok(self) -> String {
        assert_eq!(self.code, Some(0), "{self:#?}");
        self.stdout
    }

    #[track_caller]
    fn fails(&self, message: &str) {
        assert_eq!(self.code, Some(1), "{self:#?}");
        contains(&self.stderr, message);
    }
}

#[track_caller]
fn contains(text: &str, part: &str) {
    assert!(text.contains(part), "no {part:?} in:\n{text}");
}

#[track_caller]
fn finish(command: &mut Command) -> Output {
    finish_with(command, "")
}

#[track_caller]
fn finish_with(command: &mut Command, stdin: &str) -> Output {
    finish_within(LONGEST, command, stdin)
}

/// Fails with the output so far when the program takes longer than `limit`.
#[track_caller]
fn finish_within(limit: Duration, command: &mut Command, stdin: &str) -> Output {
    let deadline = Instant::now() + limit;
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().unwrap_or_else(|error| panic!("cannot start {command:?}: {error}"));
    let (mut input, text) = (child.stdin.take().unwrap(), stdin.to_string());
    // A program that fails early does not read it.
    std::thread::spawn(move || input.write_all(text.as_bytes()));
    let (sender, parts) = channel();
    send_parts(child.stdout.take().unwrap(), 0, sender.clone());
    send_parts(child.stderr.take().unwrap(), 1, sender);
    let mut written = [Vec::new(), Vec::new()];
    loop {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            stop_tree(child.id());
            let [stdout, stderr] = written.map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
            panic!("{command:?} did not end in {limit:?}\nstdout:\n{stdout}\nstderr:\n{stderr}");
        };
        match parts.recv_timeout(left) {
            Ok((stream, bytes)) => written[stream].extend(bytes),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let code = child.wait().unwrap().code();
    let [stdout, stderr] = written.map(|bytes| String::from_utf8(bytes).unwrap());
    Output { code, stdout, stderr }
}

/// Sends what `pipe` gives, with the number of the stream, until each program that holds it ends.
fn send_parts(mut pipe: impl Read + Send + 'static, stream: usize, sender: Sender<(usize, Vec<u8>)>) {
    std::thread::spawn(move || {
        let mut buffer = [0; 8192];
        while let Ok(size @ 1..) = pipe.read(&mut buffer) {
            // The test may have failed already.
            let _ = sender.send((stream, buffer[..size].to_vec()));
        }
    });
}

/// Stops a program and what it started. On Unix, `nvl test` stops its workers when it gets the signal.
fn stop_tree(pid: u32) {
    let mut command = Command::new(if cfg!(windows) { "taskkill" } else { "kill" });
    if cfg!(windows) {
        command.args(["/T", "/F", "/PID"]);
    }
    // It fails when the program has just ended.
    let _ = command.arg(pid.to_string()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

#[test]
#[should_panic(expected = "spec/a_spec.lua")]
fn stops_a_program_that_does_not_end_and_shows_its_output() {
    let project = Project::new(&[
        ("spec/a_spec.lua", "require('nvl.test').it('ends', function() end)"),
        ("spec/b_spec.lua", "while true do end"),
    ]);
    finish_within(Duration::from_secs(3), &mut project.nvl_command(&["test"]), "");
}

/// It starts in an empty folder, so no file of this checkout has a part in a test.
fn nvl_command(arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_nvl"));
    command.current_dir(env!("CARGO_TARGET_TMPDIR"));
    command.args(arguments).env_remove("NO_COLOR").env_remove("CLICOLOR_FORCE");
    command
}

#[track_caller]
fn nvl(arguments: &[&str]) -> Output {
    finish(&mut nvl_command(arguments))
}

#[track_caller]
fn git(dir: &Path, arguments: &[&str]) -> String {
    let own = ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"];
    finish(Command::new("git").current_dir(dir).args(own).args(arguments)).ok().trim().to_string()
}

// ----------------------------------------------------------------------------
// Projects
// ----------------------------------------------------------------------------

/// A project in a temporary folder, with a place beside it for what `nvl` writes elsewhere.
struct Project {
    folder: TemporaryFolder,
    root: PathBuf,
}

/// The path beside the project where the Neovim with the name `app` keeps its data.
fn data_of(app: &str) -> String {
    format!("data/{app}{}", if cfg!(windows) { "-data" } else { "" })
}

/// The way `nvl` writes a path.
fn slashed(path: &Path) -> String {
    path.to_str().unwrap().replace('\\', "/")
}

impl Project {
    fn new(files: &[(&str, &str)]) -> Project {
        Project::named("project", files)
    }

    /// A project whose folder has the name `folder`.
    fn named(folder: &str, files: &[(&str, &str)]) -> Project {
        let temporary = TemporaryFolder::new().unwrap();
        let project = Project { root: temporary.0.join(folder), folder: temporary };
        std::fs::create_dir_all(&project.root).unwrap();
        for (path, text) in files {
            project.write(path, text);
        }
        project
    }

    /// A project whose code runs in Neovim.
    fn neovim(files: &[(&str, &str)]) -> Project {
        let project = Project::new(files);
        project.write("nvelope.json", r#"{ "name": "myplug", "libs": ["neovim"] }"#);
        project
    }

    fn root(&self) -> String {
        slashed(&self.root)
    }

    /// A path beside the project.
    fn beside(&self, name: &str) -> String {
        slashed(&self.folder.0.join("out").join(name))
    }

    /// Writes a file beside the project, and returns its path.
    fn write_beside(&self, name: &str, text: &str) -> String {
        let path = self.beside(name);
        write(Path::new(&path), text.as_bytes()).unwrap();
        path
    }

    /// Runs `command` for a user whose configuration and data are beside the project.
    fn set_user(&self, command: &mut Command) {
        command.env("XDG_DATA_HOME", self.beside("data")).env("XDG_CONFIG_HOME", self.beside("config"));
        command.env_remove("NVIM_APPNAME");
    }

    fn path(&self, path: &str) -> String {
        slashed(&self.root.join(path))
    }

    fn read(&self, path: &str) -> String {
        read(&self.path(path))
    }

    fn json(&self, path: &str) -> Json {
        serde_json::from_str(&self.read(path)).unwrap()
    }

    fn write(&self, path: &str, text: &str) {
        write(&self.root.join(path), text.as_bytes()).unwrap();
    }

    fn remove(&self, path: &str) {
        std::fs::remove_file(self.root.join(path)).unwrap();
    }

    fn has(&self, path: &str) -> bool {
        self.root.join(path).exists()
    }

    fn nvl_command(&self, arguments: &[&str]) -> Command {
        let mut command = nvl_command(&["-C", &self.root()]);
        command.args(arguments);
        command
    }

    /// Runs `nvl` in the project.
    #[track_caller]
    fn nvl(&self, arguments: &[&str]) -> Output {
        finish(&mut self.nvl_command(arguments))
    }

    #[track_caller]
    fn install(&self, arguments: &[&str]) {
        self.nvl(&[&["install"], arguments].concat()).ok();
    }

    /// Bundles the project's folder, which is the source root, with `entry` or as a registry.
    #[track_caller]
    fn bundle(&self, entry: Option<&str>, options: &[&str]) -> Bundle {
        self.bundle_root("", entry, options)
    }

    /// Bundles the folder `root` of the project.
    #[track_caller]
    fn bundle_root(&self, root: &str, entry: Option<&str>, options: &[&str]) -> Bundle {
        let out = self.beside(&format!("{}.lua", entry.unwrap_or("registry")));
        let root = self.path(root);
        let mut arguments = vec!["bundle", "--root", root.trim_end_matches('/'), "--out", &out];
        arguments.extend(options);
        arguments.extend(entry);
        Bundle::from_report(&nvl(&arguments).ok())
    }

    /// Bundles the project's folder with the entry `entry`, which must fail.
    #[track_caller]
    fn bundle_fails(&self, options: &[&str], message: &str) {
        let (root, out) = (self.root(), self.beside("entry.lua"));
        let arguments = [&["bundle", "--root", &root, "--out", &out], options, &["entry"]].concat();
        nvl(&arguments).fails(message);
    }
}

fn read(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|error| panic!("cannot read {path}: {error}"))
}

/// A repository that a dependency comes from.
struct Remote(Project);

impl Remote {
    fn new() -> Remote {
        Remote::of(Project::new(&[]))
    }

    fn of(project: Project) -> Remote {
        git(&project.root, &["init", "-q", "-b", "main"]);
        Remote(project)
    }

    /// Commits `files` on top of the files that are there, and returns the commit.
    fn commit(&self, files: &[(&str, &str)], tag: Option<&str>) -> String {
        for (path, text) in files {
            self.0.write(path, text);
        }
        let git = |arguments: &[&str]| git(&self.0.root, arguments);
        git(&["add", "-A"]);
        git(&["commit", "-q", "--allow-empty", "-m", tag.unwrap_or("commit")]);
        if let Some(tag) = tag {
            git(&["tag", "-f", "-a", tag, "-m", tag]);
        }
        git(&["rev-parse", "HEAD"])
    }

    fn url(&self) -> String {
        let root = self.0.root();
        format!("file://{}{root}", if root.starts_with('/') { "" } else { "/" })
    }

    /// The path of the repository from the root of another project.
    fn relative(&self) -> String {
        let folder = self.0.folder.0.file_name().unwrap().to_str().unwrap();
        format!("../../{folder}/{}", self.0.root.file_name().unwrap().to_str().unwrap())
    }

    fn at(&self, reference: &str) -> String {
        format!("{}@{reference}", self.url())
    }
}

/// Makes git read each repository of GitHub that `command` names from the folder `dir`.
fn github_at<'a>(command: &'a mut Command, dir: &Path) -> &'a mut Command {
    command
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", format!("url.file://{}/.insteadOf", slashed(dir)))
        .env("GIT_CONFIG_VALUE_0", "https://github.com/")
}

// ----------------------------------------------------------------------------
// What the written Lua does
// ----------------------------------------------------------------------------

/// A Lua state like the one that loads a bundle. A host also has globals of its own, so there
/// is a table `vim.g`.
fn lua() -> mlua::Lua {
    // SAFETY: the tests write all the code that runs in it. Some of it reads `debug.getinfo`.
    let lua = unsafe { mlua::Lua::unsafe_new() };
    lua.load("vim = { g = {} }").exec().unwrap();
    lua
}

/// The Lua value as JSON. An empty table is an object.
fn to_json(value: &mlua::Value) -> Json {
    let mlua::Value::Table(table) = value else {
        return match value {
            mlua::Value::Nil => Json::Null,
            mlua::Value::Boolean(value) => json!(value),
            mlua::Value::Integer(value) => json!(value),
            mlua::Value::Number(value) => json!(value),
            mlua::Value::String(value) => json!(value.to_str().unwrap().to_string()),
            other => panic!("a {} is no data", other.type_name()),
        };
    };
    if table.raw_len() > 0 {
        return table.sequence_values().map(|value| to_json(&value.unwrap())).collect();
    }
    let pairs = table.pairs::<String, mlua::Value>().map(|pair| pair.unwrap());
    Json::Object(pairs.map(|(key, value)| (key, to_json(&value))).collect())
}

/// Runs `code`, in which `...` is the function that the Lua file `path` holds.
#[track_caller]
fn ask(lua: &mlua::Lua, path: &str, code: &str) -> Json {
    let chunk = lua.load(read(path)).set_name(format!("@{path}")).into_function().unwrap();
    to_json(&lua.load(code).call(chunk).unwrap_or_else(|error| panic!("{error}")))
}

/// A script that starts `main` only when it is the script, as tools do.
fn main_guarded(body: &str) -> String {
    format!(
        "\
{body}
local info = debug.getinfo(1, 'S')
local argv0 = arg and arg[0]
if info and argv0 and info.source:sub(1, 1) == '@' then
  local this = vim.fs.normalize(vim.fn.fnamemodify(info.source:sub(2), ':p'))
  local invoked = vim.fs.normalize(vim.fn.fnamemodify(argv0, ':p'))
  if this == invoked then M.main() end
end
return M
"
    )
}

/// What Neovim must print with success. On Windows, its Lua writes a line break as `\r\n`.
#[track_caller]
fn neovim_output(nvim: &mut Command) -> String {
    finish(nvim).ok().replace("\r\n", "\n")
}

/// Runs a script in Neovim, in the folder `dir`.
#[track_caller]
fn run_script(dir: &Path, script: &str, arguments: &[&str]) -> String {
    let mut nvim = Command::new("nvim");
    neovim_output(nvim.current_dir(dir).args(["--clean", "-l", script]).args(arguments))
}

/// Runs a script in Lua 5.1 itself, in the folder `dir`. Nothing when this machine has no
/// Lua 5.1.
#[track_caller]
fn run_in_lua51(dir: &Path, script: &str, arguments: &[&str]) -> Option<String> {
    if Command::new("lua5.1").arg("-v").output().is_err() {
        eprintln!("skipped a check, because lua5.1 is not installed");
        return None;
    }
    let mut lua = Command::new("lua5.1");
    Some(finish(lua.current_dir(dir).arg(script).args(arguments)).ok())
}

impl Project {
    /// Runs `code` in Neovim, as a plugin that is installed there.
    #[track_caller]
    fn in_neovim(&self, code: &str) -> String {
        let script = self.write_beside("run.lua", code);
        let runtime = format!("set rtp^={}", self.root());
        neovim_output(Command::new("nvim").args(["--clean", "--cmd", &runtime, "-l", &script]))
    }

    /// Runs `code` in Neovim, and returns what it returns.
    #[track_caller]
    fn lua_in_neovim(&self, code: &str) -> Json {
        let run = format!("io.stdout:write(vim.json.encode((function() {code}\nend)()))");
        serde_json::from_str(&self.in_neovim(&run)).unwrap()
    }

    /// Runs `code` where `require` finds the project's modules, and returns what it returns. This
    /// is LuaJIT without a host, so what `nvl` writes must not use `vim`.
    #[track_caller]
    fn lua(&self, code: &str) -> Json {
        // SAFETY: the tests write all the code that runs in it. Some of it reads `debug.getinfo`.
        let lua = unsafe { mlua::Lua::unsafe_new() };
        let modules = format!("{0}/lua/?.lua;{0}/lua/?/init.lua", self.root());
        lua.globals().get::<mlua::Table>("package").unwrap().set("path", modules).unwrap();
        to_json(&lua.load(code).set_name("@run.lua").eval().unwrap_or_else(|error| panic!("{error}")))
    }
}

/// What `nvl bundle` wrote.
struct Bundle {
    path: String,
    modules: usize,
    /// The id of the entry, or `registry`.
    returns: String,
}

impl Bundle {
    #[track_caller]
    fn from_report(stdout: &str) -> Bundle {
        let read = || {
            let (modules, rest) = stdout.strip_prefix("bundled ")?.split_once(" modules into ")?;
            let (path, shape) = rest.trim_end().strip_suffix(')')?.rsplit_once('(')?;
            let returns = shape.strip_prefix("returns ").unwrap_or(shape).to_string();
            Some(Bundle { path: path.trim_end().to_string(), modules: modules.parse().ok()?, returns })
        };
        read().unwrap_or_else(|| panic!("unexpected output: {stdout:?}"))
    }

    fn text(&self) -> String {
        read(&self.path)
    }

    /// What the bundle returns.
    #[track_caller]
    fn value(&self) -> Json {
        self.ask("return (...)()")
    }

    /// Runs `code`, in which `...` is the function that the bundle holds.
    #[track_caller]
    fn ask(&self, code: &str) -> Json {
        ask(&lua(), &self.path, code)
    }

    /// Runs the bundle as a script in Neovim.
    #[track_caller]
    fn run(&self, arguments: &[&str]) -> String {
        run_script(Path::new("."), &self.path, arguments)
    }
}

/// What a bundled module does and holds.
struct Entry {
    /// What the module returns, or the message of its error.
    result: Result<Json, String>,
    /// The module's source in the bundle.
    module: String,
    /// The line of an error in the module.
    line: Option<usize>,
}

impl Entry {
    #[track_caller]
    fn value(&self) -> &Json {
        self.result.as_ref().unwrap()
    }
}

/// Bundles `source` as the entry `entry`, with `files` beside it, and runs it.
#[track_caller]
fn run_entry(source: &str, defines: &[(&str, &str)], files: &[(&str, &str)]) -> Entry {
    let project = Project::new(&[&[("entry.lua", source)], files].concat());
    let defines: Vec<String> = defines.iter().map(|(key, value)| format!("--define={key}={value}")).collect();
    let options: Vec<&str> = defines.iter().map(String::as_str).collect();
    let bundle = project.bundle(Some("entry"), &options);

    let text = bundle.text();
    let lines: Vec<&str> = text.split('\n').collect();
    let header = lines.iter().position(|line| *line == "local arg = __arg").unwrap();
    let is_wrapper = |line: &&str| line.starts_with("__mods._") && line.ends_with("__entry, __arg, ...) end");
    let length = lines[header..].iter().position(is_wrapper).unwrap();
    // The line before the wrapper is the `end` of the module.
    let module = lines[header + 1..header + length - 1].join("\n");

    let lua = lua();
    let run = "local ok, value = pcall(...); return ok, ok and value or not ok and tostring(value)";
    // A short name, because Lua cuts the start of a long one in its messages.
    let chunk = lua.load(&text).set_name("@bundle.lua").into_function().unwrap();
    let (is_ok, value): (bool, mlua::Value) = lua.load(run).call(chunk).unwrap();
    if is_ok {
        return Entry { result: Ok(to_json(&value)), module, line: None };
    }
    let message = value.to_string().unwrap();
    let after_path = message.strip_prefix("bundle.lua:").unwrap_or(&message);
    let line = after_path.split(':').next().and_then(|line| line.parse::<usize>().ok());
    // An error in the loader, before the entry, has no line in the entry.
    let line = line.and_then(|line| line.checked_sub(header + 1));
    Entry { result: Err(message), module, line }
}
