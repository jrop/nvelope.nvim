//! The shell commands under `scripts` in the project's manifest. The scripts of a dependency
//! are never read, so installing one cannot run its commands.
use crate::nvim::{self, Neovim};
use crate::{Error, Result, bail, deps, files, manifest, process};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

const MANIFEST: &str = "nvelope.json";

/// Each script's shell command, by its name.
fn read_scripts() -> Result<BTreeMap<String, String>> {
    let Some(content) = files::read(Path::new(MANIFEST))? else { return Ok(BTreeMap::new()) };
    manifest::scripts(&manifest::decode(&content, MANIFEST)?, &format!("{MANIFEST}: scripts"))
}

/// One line for each script, with its command.
pub fn list() -> Result<Vec<String>> {
    let scripts = read_scripts()?;
    if scripts.is_empty() {
        return Ok(vec![format!("{MANIFEST} has no scripts")]);
    }
    let width = scripts.keys().map(|name| name.len()).max().unwrap_or(0) + 2;
    Ok(scripts.iter().map(|(name, command)| format!("{name:width$}{command}")).collect())
}

/// A folder whose `nvl` is this program, so a script that runs `nvl` never mixes two
/// versions.
fn nvl_folder() -> Result<files::TemporaryFolder> {
    let program = std::env::current_exe().map_err(|error| Error(format!("cannot find this program: {error}")))?;
    let folder = files::TemporaryFolder::new()?;
    let nvl = folder.0.join("nvl");
    let quoted = program.to_string_lossy().replace('\'', r"'\''");
    files::write(&nvl, format!("#!/bin/sh\nexec '{quoted}' \"$@\"\n").as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&nvl, std::fs::Permissions::from_mode(0o755))
            .map_err(|error| Error(format!("cannot make {} executable: {error}", nvl.display())))?;
    }
    Ok(folder)
}

/// The shell. On Windows it comes with Git, which by default puts only `git` on PATH.
fn shell() -> PathBuf {
    let is_on_path = |name: &str| {
        let path = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&path).any(|dir| dir.join(name).is_file())
    };
    if cfg!(windows) && !is_on_path("sh.exe") {
        let git = process::output(Command::new("git").arg("--exec-path")).unwrap_or_default();
        let git = PathBuf::from(String::from_utf8_lossy(&git).trim());
        let found = git.ancestors().map(|dir| dir.join("bin").join("sh.exe")).find(|sh| sh.is_file());
        return found.unwrap_or_else(|| "sh".into());
    }
    "sh".into()
}

/// Runs the script `name` with `arguments` at its end, on each of the Neovim `versions` in
/// turn, or on the default one when there are none. Returns the exit status.
pub fn run(name: &str, arguments: &[String], versions: &[String]) -> Result<u8> {
    let scripts = read_scripts()?;
    let Some(command) = scripts.get(name) else {
        let names: Vec<&str> = scripts.keys().map(|name| &**name).collect();
        bail!("{MANIFEST} has no script {name}; its scripts are {}", names.join(", "));
    };
    let missing = deps::missing()?;
    if !missing.is_empty() {
        bail!("not installed: {}; run `nvl install`", missing.join(", "));
    }

    let command = if arguments.is_empty() { command.clone() } else { format!("{command} \"$@\"") };
    let (folder, shell) = (nvl_folder()?, shell());
    let run = |neovim: Option<&Neovim>| {
        let mut process = Command::new(&shell);
        process.args(["-c", &command, name]).args(arguments);
        nvim::set_script_environment(&mut process, &folder.0, neovim)?;
        process::run(&mut process)
    };
    let neovims: Vec<Neovim> = versions.iter().map(|version| Neovim::ensure(version)).collect::<Result<_>>()?;
    match &neovims[..] {
        [] => return run(None),
        [neovim] => return run(Some(neovim)),
        _ => {}
    }

    let mut failed = Vec::new();
    for (version, neovim) in versions.iter().zip(&neovims) {
        println!("--- Neovim {version}");
        if run(Some(neovim))? != 0 {
            failed.push(&**version);
        }
    }
    if failed.is_empty() {
        return Ok(0);
    }
    eprintln!("nvl: {name} failed on Neovim {}", failed.join(", "));
    Ok(1)
}
