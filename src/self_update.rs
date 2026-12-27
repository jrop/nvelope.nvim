//! Replaces the running nvl with the latest GitHub release.
use crate::bundle::sha256;
use crate::download::fetch;
use crate::{Error, Result, bail, files, process};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const RELEASES: &str = "https://github.com/jrop/nvelope.nvim/releases/latest/download";

/// The file of a release for this platform, such as `nvl-linux-x64`.
pub fn asset() -> String {
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        arch => arch,
    };
    format!("nvl-{}-{arch}{}", std::env::consts::OS, std::env::consts::EXE_SUFFIX)
}

fn version_of(program: &Path) -> Result<String> {
    let fail = |reason: String| Error(format!("the downloaded nvl does not run: {reason}"));
    let output = process::output(Command::new(program).arg("--version")).map_err(fail)?;
    let output = String::from_utf8_lossy(&output);
    let version = output.strip_prefix("nvelope ").and_then(|rest| rest.split_whitespace().next());
    version.map(str::to_string).ok_or_else(|| fail(format!("it printed {}", output.trim())))
}

/// Puts `part` in the place of `target`, with the same permissions. Windows refuses to replace
/// a program that runs, but lets it move away.
fn replace(part: &Path, target: &Path) -> std::io::Result<()> {
    if cfg!(windows) {
        std::fs::rename(target, target.with_extension("old"))?;
    }
    std::fs::rename(part, target)
}

fn make_like(part: &Path, target: &Path) -> std::io::Result<()> {
    std::fs::set_permissions(part, std::fs::metadata(target)?.permissions())
}

fn update(target: &Path, part: &Path, current: &str, releases: &str) -> Result<String> {
    let asset = asset();
    let sum = fetch(&format!("{releases}/{asset}.sha256"), None)?;
    let sum = String::from_utf8_lossy(&sum).into_owned();
    let content = fetch(&format!("{releases}/{asset}"), None)?;
    if sum.split_whitespace().next() != Some(&*sha256(&content)) {
        bail!("the downloaded nvl does not match {asset}.sha256");
    }
    files::write(part, &content)?;
    let fail = |error| Error(format!("cannot replace {}: {error}", target.display()));
    make_like(part, target).map_err(fail)?;
    let latest = version_of(part)?;
    if latest == current {
        return Ok(format!("nvl {current} is up to date"));
    }
    replace(part, target).map_err(fail)?;
    Ok(format!("updated nvl from {current} to {latest}"))
}

/// `program` is the running nvl, and `current` its release version. A build that is not a
/// release has none.
pub fn run(program: &Path, current: Option<&str>, releases: &str) -> Result<String> {
    let Some(current) = current else {
        bail!("a checkout cannot self-update; run `git pull` and build it again");
    };
    let target = std::fs::canonicalize(program)
        .map_err(|error| Error(format!("cannot find {}: {error}", program.display())))?;
    if target.to_string_lossy().replace('\\', "/").contains("/mise/installs/") {
        bail!("mise installed this nvl; change its version in mise.toml, or run `mise upgrade`");
    }
    let mut part = target.clone().into_os_string();
    part.push(".part");
    // Windows runs only a file with the extension of a program.
    part.push(std::env::consts::EXE_SUFFIX);
    let part = PathBuf::from(part);
    let result = update(&target, &part, current, releases);
    // After an update, the file is in its new place.
    let _ = std::fs::remove_file(&part);
    result
}
