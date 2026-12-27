//! `nvl test --lower`: a copy of the project in plain Lua 5.1, where the specs run.
//!
//! The copy is on disk, because more than `require` loads the code: a spec can start another
//! Neovim, which sources `plugin/` and searches its runtime path. Each path in the copy is the
//! one in the project, and so are those in the errors.
use crate::{Error, Result, files, in_parallel, transform};
use std::path::{Path, PathBuf};

/// Every file to copy: none of git, and none in a folder that a tool fills.
fn sources(folder: &str, found: &mut Vec<String>) -> Result<()> {
    let dir = Path::new(".").join(folder);
    let cannot = |error: std::io::Error| Error(format!("cannot read {}: {error}", dir.display()));
    for entry in std::fs::read_dir(&dir).map_err(cannot)? {
        let entry = entry.map_err(cannot)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = if folder.is_empty() { name.clone() } else { format!("{folder}/{name}") };
        if name == ".git" {
            continue;
        }
        if !entry.file_type().map_err(cannot)?.is_dir() {
            found.push(path);
        } else if !files::is_filled_by_tool(&path) {
            sources(&path, found)?;
        }
    }
    Ok(())
}

fn copy(path: &str, to: &Path) -> Result<()> {
    let (from, to) = (Path::new(path), to.join(path));
    if path.ends_with(".lua")
        && let Some(source) = files::read(from)?
    {
        match transform::lowered(&source, path) {
            Ok(tree) => return files::write(&to, &tree.source),
            // A spec can have a file that is wrong on purpose.
            Err(_) if path.starts_with("spec/") => return files::write(&to, &source),
            Err(error) => return Err(error),
        }
    }
    let cannot = |error: std::io::Error| Error(format!("cannot copy {path}: {error}"));
    std::fs::create_dir_all(to.parent().expect("it is in the copy")).map_err(cannot)?;
    #[cfg(unix)]
    if from.is_symlink() && !from.is_file() {
        let target = std::fs::read_link(from).map_err(cannot)?;
        // A link can lead out of the project, so it leads there from the copy, too.
        let target = files::absolute(&from.parent().expect("it has a name").join(target))?;
        return std::os::unix::fs::symlink(target, to).map_err(cannot);
    }
    std::fs::copy(from, to).map(|_| ()).map_err(cannot)
}

/// While it exists, the working directory is a lowered copy of the project.
pub struct Lowered {
    project: PathBuf,
    /// The copy goes away after the working directory is the project again.
    _copy: files::TemporaryFolder,
}

fn enter(folder: &Path) -> Result<()> {
    std::env::set_current_dir(folder)
        .map_err(|error| Error(format!("cannot change to {}: {error}", folder.display())))
}

impl Lowered {
    pub fn enter() -> Result<Lowered> {
        let folder = files::TemporaryFolder::new()?;
        let mut paths = Vec::new();
        sources("", &mut paths)?;
        in_parallel(&paths, |path| copy(path, &folder.0))?;
        let project = files::absolute(Path::new("."))?.into();
        enter(&folder.0)?;
        Ok(Lowered { project, _copy: folder })
    }
}

impl Drop for Lowered {
    fn drop(&mut self) {
        // The program ends after the specs, so a project that is gone by now changes nothing.
        let _ = enter(&self.project);
    }
}

/// An own file whose syntax a host may refuse, and that one of the `messages` names in a syntax
/// error.
pub fn refused(messages: &[&str]) -> Result<Option<String>> {
    // Each syntax error of Lua says what it is near.
    let errors = messages.iter().filter(|text| text.contains(" near '"));
    let errors: Vec<String> = errors.map(|text| text.replace('\\', "/")).collect();
    if errors.is_empty() {
        return Ok(None);
    }
    for path in files::own_lua(Path::new("."))? {
        if !errors.iter().any(|text| text.contains(&format!("{path}:"))) {
            continue;
        }
        let source = files::read(Path::new(&path))?.unwrap_or_default();
        if transform::lowered(&source, &path).is_ok_and(|tree| tree.source != source) {
            return Ok(Some(path));
        }
    }
    Ok(None)
}
