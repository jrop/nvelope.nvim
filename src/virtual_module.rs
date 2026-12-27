//! The modules `<name>.vendor.nvl.<kind>`, which a build implements, and which have
//! files in a project only for its development.
use crate::literal::{self, Key, Value};
use crate::{Result, files, git};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const KINDS: [&str; 3] = ["build", "embed", "types"];

const BUILD: &str = "return { commit = 'dev', mode = 'development', version = 'dev' }\n";

const EMBED: &str = r#"local M = {}

---@param path string
---@return string
function M.text(path)
  local info = debug.getinfo(1, 'S')
  local source = info and info.source or ''
  local cwd = vim.fn.getcwd()
  local dir = source:sub(1, 1) == '@' and vim.fs.dirname(source:sub(2)) or cwd
  local root
  while dir do
    if vim.fn.filereadable(dir .. '/nvelope.json') == 1 then
      root = dir
      break
    end
    local parent = vim.fs.dirname(dir)
    if parent == dir then break end
    dir = parent
  end
  local file, err = io.open((root or cwd) .. '/' .. path, 'rb')
  if not file then error(('@MODULE@: cannot read %s: %s'):format(path, err), 2) end
  local content = file:read '*a'
  file:close()
  return content
end

return M
"#;

const TYPES: &str = r#"local M = {}

--- The source of the types module that the calling build script writes: a
--- checker for each class that a check through that module names. Only
--- `nvl build` implements it, so a script returns its result:
---
--- ```lua
--- -- lua/<name>/types.build.lua
--- return require('@MODULE@').generate()
--- ```
--- @return string
function M.generate() error('@MODULE@.generate runs only inside nvl build', 2) end

return M
"#;

/// The kind of the virtual module `module`, or nothing for an ordinary module.
pub fn kind(module: &str) -> Option<&'static str> {
    let (package, name) = module.rsplit_once('.')?;
    let kind = KINDS.into_iter().find(|kind| *kind == name)?;
    package.ends_with(".vendor.nvl").then_some(kind)
}

/// Whether a path below the source root is a file of a virtual module.
pub fn is_dev_path(path: &str) -> bool {
    path.split_once('/').is_some_and(|(_, below)| below.starts_with("vendor/nvl/"))
}

/// The file of each virtual module, by path below the project, with its kind.
pub fn dev_files(project: &str) -> BTreeMap<String, (&'static str, String)> {
    let file = |(kind, source): (&'static str, &str)| {
        let source = source.replace("@MODULE@", &format!("{project}.vendor.nvl.{kind}"));
        (format!("lua/{project}/vendor/nvl/{kind}.lua"), (kind, source))
    };
    KINDS.into_iter().zip([BUILD, EMBED, TYPES]).map(file).collect()
}

/// The directory that embedded paths are relative to: the project holding the nearest
/// `nvelope.json` above `root`, else the parent of a root named `lua`, else `root`
/// itself.
pub fn asset_root(root: &Path) -> Result<PathBuf> {
    let path = PathBuf::from(files::absolute(root)?);
    if let Some(project) = path.ancestors().find(|dir| dir.join("nvelope.json").exists()) {
        return Ok(project.to_path_buf());
    }
    match path.parent() {
        Some(parent) if path.ends_with("lua") => Ok(parent.to_path_buf()),
        _ => Ok(path),
    }
}

/// The source of `<name>.vendor.nvl.build` in a production build: a constant module,
/// whose reads fold into its values.
pub fn build_source(root: &Path) -> Vec<u8> {
    let revision = git::revision(root)
        .unwrap_or(git::Revision { version: "0.0.0".to_string(), commit: "unknown".to_string() });
    let numbered = revision.version.strip_prefix('v');
    let numbered = numbered.filter(|version| version.starts_with(|char: char| char.is_ascii_digit()));
    let version = numbered.unwrap_or(&revision.version);
    let fields = [("commit", &*revision.commit), ("mode", "production"), ("version", version)];
    let fields = fields.map(|(key, value)| (Key::String(key.into()), Value::String(value.into())));
    [b"return ", &literal::write(&Value::Table(fields.into()))[..], b"\n"].concat()
}
