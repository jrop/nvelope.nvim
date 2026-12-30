//! Finds, reads, and writes the files of a project.
use crate::{Error, Result, bail};
use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// The content of a file, or nothing when there is no such file.
pub fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(content) => Ok(Some(content)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => bail!("cannot read {}: {error}", path.display()),
    }
}

/// Writes a file, and makes the folders around it.
pub fn write(path: &Path, content: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|error| Error(format!("cannot make {}: {error}", dir.display())))?;
    }
    std::fs::write(path, content)
        .map_err(|error| Error(format!("cannot write {}: {error}", path.display())))
}

/// The Lua files under `root`, as `files_ending_in` finds them.
pub fn lua_files(root: &Path, enters: impl Fn(&str) -> bool) -> Result<Vec<String>> {
    files_ending_in(".lua", root, enters)
}

/// The files under `root` whose names end in `suffix`, as sorted paths below it with `/`
/// between their parts. Hidden files and folders do not count, nor links. `enters` says
/// whether to look in a folder, by its path below `root`.
fn files_ending_in(suffix: &str, root: &Path, enters: impl Fn(&str) -> bool) -> Result<Vec<String>> {
    let mut found = Vec::new();
    let mut folders = vec![String::new()];
    while let Some(folder) = folders.pop() {
        let dir = root.join(&folder);
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => bail!("cannot read {}: {error}", dir.display()),
        };
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else { continue };
            let Ok(kind) = entry.file_type() else { continue };
            if name.starts_with('.') {
                continue;
            }
            let path = if folder.is_empty() { name } else { format!("{folder}/{name}") };
            if kind.is_dir() && enters(&path) {
                folders.push(path);
            } else if kind.is_file() && path.ends_with(suffix) {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// The folders that builds and package managers fill: those of `nvl`, LuaRocks, npm, Cargo,
/// and Python. Hidden folders, such as `.venv`, need no entry.
const FILLED_BY_TOOLS: [&str; 5] = ["dist", "lua_modules", "node_modules", "target", "venv"];

/// Whether a folder of a project, by its path below the root, holds what a tool put there.
/// Below `lua/`, each folder is part of a module's name, such as `my.target`.
pub fn is_filled_by_tool(folder: &str) -> bool {
    let name = folder.rsplit('/').next().unwrap_or(folder);
    FILLED_BY_TOOLS.contains(&name) && !folder.starts_with("lua/")
}

/// Whether a folder is `lua/<name>/vendor`.
pub fn is_vendor(folder: &str) -> bool {
    matches!(folder.split('/').collect::<Vec<_>>()[..], ["lua", _, "vendor"])
}

/// Whether a folder of the project at `root`, by its path below it, can hold sources of the
/// project or of its dependencies. Tools fill some of the others, and the rest are git
/// submodules, which stay behind when git switches to a branch without them.
pub fn can_hold_sources(root: &Path, folder: &str) -> bool {
    !is_filled_by_tool(folder) && !root.join(folder).join(".git").exists()
}

/// Whether a folder of the project can hold files that belong to the project itself.
fn can_hold_own(root: &Path, folder: &str) -> bool {
    can_hold_sources(root, folder) && !is_vendor(folder)
}

/// The project's own Lua files: every file except `lua/<name>/vendor/`, the folders that
/// tools fill, hidden folders, and git submodules.
pub fn own_lua(root: &Path) -> Result<Vec<String>> {
    lua_files(root, |folder| can_hold_own(root, folder))
}

/// Whether `own_lua` would list a file, by its path below the root, if it were on disk.
pub fn is_own_lua(root: &Path, path: &str) -> bool {
    path.ends_with(".lua")
        && !path.split('/').any(|name| name.starts_with('.'))
        && path.match_indices('/').all(|(end, _)| can_hold_own(root, &path[..end]))
}

/// The project's own Markdown files, which are in the same folders.
pub fn own_markdown(root: &Path) -> Result<Vec<String>> {
    files_ending_in(".md", root, |folder| can_hold_own(root, folder))
}

/// The project's own Lua files, except the outputs of its build scripts, which
/// `nvl build` lays out.
pub fn hand_written(root: &Path) -> Result<Vec<String>> {
    let mut own = own_lua(root)?;
    let scripts = own.iter().filter_map(|path| path.strip_suffix(".build.lua"));
    let generated: HashSet<String> = scripts.map(|module| format!("{module}.lua")).collect();
    own.retain(|path| !generated.contains(path));
    Ok(own)
}

/// The path from the root of the file system, without `.` and `..`, and with `/`
/// between its parts. The files on the way need not exist.
pub fn absolute(path: &Path) -> Result<String> {
    let full = std::path::absolute(path)
        .map_err(|error| Error(format!("cannot resolve {}: {error}", path.display())))?;
    let mut out = PathBuf::new();
    for part in full.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            _ => out.push(part),
        }
    }
    Ok(out.to_string_lossy().replace('\\', "/"))
}

/// Every file below `dir`, hidden ones and links included, as sorted paths below it.
/// A folder that does not exist has none.
pub fn all_files(dir: &Path) -> Vec<String> {
    let (mut found, mut folders) = (Vec::new(), vec![String::new()]);
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(dir.join(&folder)).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = if folder.is_empty() { name } else { format!("{folder}/{name}") };
            let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if is_folder { folders.push(path) } else { found.push(path) }
        }
    }
    found.sort();
    found
}

/// A new folder that goes away with this value.
pub struct TemporaryFolder(pub PathBuf);

impl TemporaryFolder {
    pub fn new() -> Result<TemporaryFolder> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        loop {
            let name = format!("nvl-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
            let path = std::env::temp_dir().join(name);
            match std::fs::create_dir(&path) {
                Ok(()) => return Ok(TemporaryFolder(path)),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => bail!("cannot make {}: {error}", path.display()),
            }
        }
    }
}

impl Drop for TemporaryFolder {
    fn drop(&mut self) {
        // The system cleans up what stays in its folder for temporary files.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
