//! Runs the build scripts of a project. A build script `x.build.lua` is a Lua chunk, and
//! its result becomes the module `x.lua` beside it: a string is Lua source, and a table is
//! data.
use crate::literal::{self, Fields, Key, Value};
use crate::parser::pretty;
use crate::types::code;
use crate::{Error, Result, bail, builtin, files, git, in_parallel, manifest};
use mlua::Lua;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};

/// The hidden command that runs one build script.
pub const COMMAND: &str = "run-build-script";

fn describe(value: &mlua::Value) -> &'static str {
    match value {
        mlua::Value::Integer(_) => "number",
        mlua::Value::LightUserData(_) => "userdata",
        value => value.type_name(),
    }
}

/// `value` as data that a file can hold. `path` names it in an error, and `open` holds
/// the tables around it.
fn data(value: &mlua::Value, path: &str, open: &mut Vec<mlua::Table>) -> std::result::Result<Value, String> {
    let table = match value {
        mlua::Value::String(text) => return Ok(Value::String(text.as_bytes().to_vec())),
        mlua::Value::Integer(number) => return Ok(Value::Number(*number as f64)),
        mlua::Value::Number(number) => return Ok(Value::Number(*number)),
        mlua::Value::Boolean(value) => return Ok(Value::Boolean(*value)),
        mlua::Value::Table(table) => table,
        value => return Err(format!("{path} is a {}", describe(value))),
    };
    if open.contains(table) {
        return Err(format!("{path} contains itself"));
    }
    open.push(table.clone());
    let mut fields = Fields::new();
    for pair in table.pairs::<mlua::Value, mlua::Value>() {
        let (key, item) = pair.map_err(|error| error.to_string())?;
        let key = match key {
            mlua::Value::String(key) => Key::String(key.as_bytes().to_vec()),
            mlua::Value::Integer(key) => Key::Number(key as f64),
            mlua::Value::Number(key) => Key::Number(key),
            key => return Err(format!("{path} has a {} key", describe(&key))),
        };
        let shown = match &key {
            Key::String(key) => String::from_utf8_lossy(&literal::string(key)).into_owned(),
            Key::Number(key) => literal::number(*key),
            Key::Boolean(key) => key.to_string(),
        };
        let item = data(&item, &format!("{path}[{shown}]"), open)?;
        fields.insert(key, item);
    }
    open.pop();
    Ok(Value::Table(fields))
}

/// The message of a Lua error, without the traceback that the library adds.
fn message(error: &mlua::Error) -> String {
    match error {
        mlua::Error::CallbackError { cause, .. } => message(cause),
        mlua::Error::RuntimeError(text) | mlua::Error::SyntaxError { message: text, .. } => {
            text.split("\nstack traceback:").next().unwrap_or(text).to_string()
        }
        error => error.to_string(),
    }
}

/// Gives the script `nvl.types`, whose `generate` returns the source of the types module that
/// the script stands for.
fn add_types_module(lua: &Lua, script: &str, libs: Vec<String>) -> mlua::Result<()> {
    let output = script.strip_prefix("lua/").and_then(|path| path.strip_suffix(".build.lua"));
    let output = output.map(|path| path.strip_suffix("/init").unwrap_or(path).replace('/', "."));
    let generate = lua.create_function(move |lua, ()| {
        let Some(output) = &output else {
            return Err(mlua::Error::runtime("a types module is written by a build script under lua/"));
        };
        let source = code::module(Path::new("."), output, &libs);
        lua.create_string(source.map_err(|Error(message)| mlua::Error::runtime(message))?)
    })?;
    let types = lua.create_table_from([("generate", generate)])?;
    let load = lua.create_function(move |_, ()| Ok(types.clone()))?;
    let package: mlua::Table = lua.globals().get("package")?;
    package.get::<mlua::Table>("preload")?.set(builtin::TYPES.name, load)?;
    // A dependency of an older nvl still has a file with this name, whose error would mislead.
    let refuse = lua.create_function(|_, module: String| match module.ends_with(".vendor.nvl.types") {
        true => Err::<(), _>(mlua::Error::runtime(format!("{module} is now {}", builtin::TYPES.name))),
        false => Ok(()),
    })?;
    package.get::<mlua::Table>("loaders")?.raw_insert(2, refuse)
}

/// Runs a build script of the project in the working directory, and returns the Lua
/// source that it stands for. The script can require the project's modules.
fn source_of(script: &str, libs: Vec<String>) -> Result<Vec<u8>> {
    // A build script is code of the project, so it gets every library of Lua.
    let lua = unsafe { Lua::unsafe_new() };
    let result = || -> mlua::Result<mlua::Value> {
        let package: mlua::Table = lua.globals().get("package")?;
        let path: String = package.get("path")?;
        package.set("path", format!("./lua/?.lua;./lua/?/init.lua;{path}"))?;
        add_types_module(&lua, script, libs)?;
        lua.load(Path::new(script)).eval()
    };
    let result = result().map_err(|error| Error(message(&error)))?;
    match &result {
        mlua::Value::String(source) => return Ok(source.as_bytes().to_vec()),
        mlua::Value::Table(_) => {}
        value => bail!("returns a {}, not a string or a table", describe(value)),
    }
    let value = data(&result, "the result", &mut Vec::new()).map_err(Error)?;
    Ok([b"return ", &literal::write(&value)[..]].concat())
}

/// The hidden command: what the script prints is apart from its result, which goes to
/// the file `out`. `libs` are the libraries where the project's code runs.
pub fn run_script(script: &str, out: &Path, libs: Vec<String>) -> Result<()> {
    files::write(out, &source_of(script, libs)?)
}

/// The file that a script stands for. The script runs in a process of its own, in the
/// folder of its project, so it can neither end this program nor change its state.
fn output_of(dir: &Path, script: &str, libs: &[String]) -> Result<Vec<u8>> {
    let folder = files::TemporaryFolder::new()?;
    let result = folder.0.join("result.lua");
    let run = || {
        Command::new(std::env::current_exe()?)
            .args([COMMAND, script])
            .arg(&result)
            .args(libs)
            .current_dir(dir)
            .stdin(Stdio::null())
            .output()
    };
    let output = run().map_err(|error| Error(format!("cannot run {script}: {error}")))?;
    if !output.status.success() {
        bail!("{script} failed: {}", String::from_utf8_lossy(&output.stderr).trim());
    }
    let source = files::read(&result)?.unwrap_or_default();
    let formatted = pretty(&source).map_err(|error| {
        let error = String::from_utf8_lossy(&error).into_owned();
        Error(format!("{script} returned Lua that does not parse: {error}"))
    })?;
    let name = script.rsplit('/').next().unwrap_or(script);
    let header =
        format!("-- Generated by nvl build from {name}. Do not edit.\n-- stylua: ignore start\n");
    // stylua documents only a range that ends at the same scope it starts in, so the range
    // closes at the end of the file.
    Ok([header.as_bytes(), &formatted, b"-- stylua: ignore end\n"].concat())
}

fn libs_of(project: &Path) -> Result<Vec<String>> {
    const WHAT: &str = "nvelope.json";
    match files::read(&project.join(WHAT))? {
        Some(text) => manifest::libs(&manifest::decode(&text, WHAT)?, WHAT),
        None => Ok(Vec::new()),
    }
}

fn scripts(dir: &Path) -> Result<Vec<String>> {
    let mut scripts = files::own_lua(dir)?;
    scripts.retain(|path| path.ends_with(".build.lua"));
    Ok(scripts)
}

fn output_path(script: &str) -> String {
    script.replace(".build.lua", ".lua")
}

/// The path of each output below `dir`.
pub fn output_paths(dir: &Path) -> Result<Vec<String>> {
    Ok(scripts(dir)?.iter().map(|script| output_path(script)).collect())
}

/// What each build script under `dir` gives now, by the path of its output below `dir`. The
/// code runs where the libraries of `project` are.
pub fn outputs(dir: &Path, project: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let (libs, scripts) = (libs_of(project)?, scripts(dir)?);
    let outputs = in_parallel(&scripts, |script| output_of(dir, script, &libs))?;
    Ok(scripts.iter().map(|script| output_path(script)).zip(outputs).collect())
}

/// Each output that differs from its file.
fn plan(dir: &Path, project: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut changed = BTreeMap::new();
    for (output, content) in outputs(dir, project)? {
        if files::read(&dir.join(&output))?.as_ref() != Some(&content) {
            changed.insert(output, content);
        }
    }
    Ok(changed)
}

/// Runs every build script under `dir`, writes what changed, and returns one line per
/// file. When `frozen`, a change of a file that git does not ignore is an error. The code runs where the libraries of
/// `project` are, which is `dir` or the project that vendors it.
pub fn run(dir: &Path, project: &Path, frozen: bool) -> Result<Vec<String>> {
    let changed = plan(dir, project)?;
    if frozen {
        let mut outputs: Vec<String> = changed.keys().cloned().collect();
        let ignored = git::ignored(&outputs).unwrap_or_default();
        outputs.retain(|output| !ignored.contains(output));
        if !outputs.is_empty() {
            bail!("install --frozen: would write {}", outputs.join(", would write "));
        }
    }
    let mut lines = Vec::new();
    for (output, content) in changed {
        files::write(&dir.join(&output), &content)?;
        lines.push(format!("built {output}"));
    }
    Ok(lines)
}

/// One line per file under `dir` that `run` would write.
pub fn check(dir: &Path) -> Result<Vec<String>> {
    Ok(plan(dir, dir)?.into_keys().map(|path| format!("{path} is stale: run nvl build")).collect())
}
