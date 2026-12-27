//! The program that runs a Lua file of the project, i.e., the host of its code. An example is
//! `nvim --clean -l` for a project with the library `neovim`. A project that names no library
//! gets the LuaJIT of this program.
use crate::check::host_of;
use crate::nvim::Neovim;
use crate::{Error, Result, bail, files, manifest};
use mlua::Lua;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

/// The hidden command that runs a Lua file in this program.
pub const COMMAND: &str = "run-lua";

/// Where `require` finds the project's modules.
pub const MODULES: &str = "lua/?.lua;lua/?/init.lua";

const MANIFEST: &str = "nvelope.json";

/// The libraries of the project in the working directory.
pub fn libs() -> Result<Vec<String>> {
    match files::read(Path::new(MANIFEST))? {
        Some(text) => manifest::libs(&manifest::decode(&text, MANIFEST)?, MANIFEST),
        None => Ok(Vec::new()),
    }
}

pub struct Interpreter {
    program: PathBuf,
    arguments: Vec<String>,
}

impl Interpreter {
    /// The interpreter that a command names, with spaces between its words.
    pub fn from_command(command: &str) -> Result<Interpreter> {
        let mut words = command.split_whitespace().map(str::to_string);
        let Some(program) = words.next() else { bail!("the command of the host is empty") };
        Ok(Interpreter { program: program.into(), arguments: words.collect() })
    }

    /// `neovim` when there is one, or else the interpreter of the libraries `libs`.
    pub fn new(libs: &[String], neovim: Option<&Neovim>) -> Result<Interpreter> {
        if let Some(neovim) = neovim {
            let arguments = ["--clean", "-l"].map(str::to_string).into();
            return Ok(Interpreter { program: neovim.program(), arguments });
        }
        if let Some(host) = host_of(libs) {
            return Interpreter::from_command(host.command);
        }
        if let Some(lib) = libs.first() {
            bail!("no interpreter is known for {lib:?}, which `libs` in {MANIFEST} names");
        }
        let program = std::env::current_exe();
        let program = program.map_err(|error| Error(format!("cannot find this program: {error}")))?;
        Ok(Interpreter { program, arguments: vec![COMMAND.to_string()] })
    }

    /// The command that runs the Lua file `script`.
    pub fn command(&self, script: &Path) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.arguments).arg(script);
        command
    }
}

/// The hidden command: runs a Lua file as `luajit` does, with `arguments` in `arg` and `...`.
pub fn run_lua(script: &str, arguments: Vec<String>) -> Result<()> {
    // The file is code of the project, so it gets every library of Lua.
    let lua = unsafe { Lua::unsafe_new() };
    let run = || -> mlua::Result<()> {
        let arg = lua.create_sequence_from(arguments.iter().map(|argument| &**argument))?;
        arg.set(0, script)?;
        lua.globals().set("arg", arg)?;
        // `nvl test` measures its cases with it: Lua has no clock of its own.
        let started = Instant::now();
        let clock = lua.create_function(move |_, ()| Ok(started.elapsed().as_secs_f64()))?;
        let host = lua.create_table_from([("clock", clock)])?;
        let load = lua.create_function(move |_, ()| Ok(host.clone()))?;
        let package: mlua::Table = lua.globals().get("package")?;
        package.get::<mlua::Table>("preload")?.set("nvl.host", load)?;
        lua.load(Path::new(script)).call(mlua::Variadic::from_iter(arguments.iter().map(|argument| &**argument)))
    };
    run().map_err(|error| Error(error.to_string()))
}
