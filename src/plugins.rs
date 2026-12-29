//! The plugins that a Neovim has installed. Its `require` finds their modules.
use crate::{Error, Result, files, process};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// What `libs` calls them.
pub const LIBRARY: &str = "neovim-plugins";

/// Prints the folder of the data, and then each folder of `packpath`.
const PRINT: &str = "lua io.stdout:write(table.concat({ vim.fn.stdpath('data'), unpack(vim.opt.packpath:get()) }, '\\n'))";

/// Where one project looks for plugins.
pub struct Plugins {
    /// The real path of the project's own modules, because its author can have it installed.
    own: Option<PathBuf>,
    /// The folders that hold one folder for each package, such as `site/pack`.
    packs: Vec<PathBuf>,
    /// Where lazy.nvim puts each plugin.
    lazy: PathBuf,
}

/// The folders in `dir`, sorted. One that does not exist has none.
fn folders_in(dir: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut found: Vec<PathBuf> = entries.map(|entry| entry.path()).filter(|path| path.is_dir()).collect();
    found.sort();
    found
}

/// The NVIM_APPNAME of the configuration in `root`. A shell need not have it set, and an
/// editor that edits another configuration has its own.
fn app_name(root: &Path) -> Option<OsString> {
    let variable = |name| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let local = if cfg!(windows) { variable("LOCALAPPDATA") } else { None };
    let configs = variable("XDG_CONFIG_HOME").or(local).or_else(|| Some(std::env::home_dir()?.join(".config")))?;
    let root = root.canonicalize().ok()?;
    let config = folders_in(&configs).into_iter().find(|config| config.canonicalize().is_ok_and(|path| path == root))?;
    config.file_name().map(OsString::from)
}

impl Plugins {
    /// Asks the `nvim` on PATH, without the user's configuration.
    pub fn of(root: &Path) -> Result<Plugins> {
        let mut nvim = Command::new("nvim");
        nvim.args(["-u", "NONE", "-i", "NONE", "--headless", "--cmd", PRINT, "--cmd", "quit"]);
        nvim.envs(app_name(root).map(|name| ("NVIM_APPNAME", name)));
        let printed = process::output(&mut nvim)
            .map_err(|error| Error(format!("library {LIBRARY}: cannot ask `nvim` where its plugins are: {error}")))?;
        let printed = String::from_utf8_lossy(&printed);
        let mut folders = printed.lines().map(Path::new);
        let lazy = folders.next().unwrap_or(Path::new("")).join("lazy");
        let packs = folders.map(|folder| folder.join("pack")).collect();
        Ok(Plugins { own: root.join("lua").canonicalize().ok(), packs, lazy })
    }

    /// The `lua` folder of each other plugin that is installed now.
    pub fn folders(&self) -> Result<Vec<String>> {
        let packages = self.packs.iter().flat_map(|pack| folders_in(pack));
        let places = packages.flat_map(|package| [package.join("start"), package.join("opt")]);
        let plugins = places.chain([self.lazy.clone()]).flat_map(|place| folders_in(&place));
        let folders = plugins.map(|plugin| plugin.join("lua"));
        let is_other = |lua: &PathBuf| lua.canonicalize().is_ok_and(|path| Some(path) != self.own);
        folders.filter(is_other).map(|lua| files::absolute(&lua)).collect()
    }
}
