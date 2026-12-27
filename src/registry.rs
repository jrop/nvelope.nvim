//! The files that `install` writes: one registry file per module of each dependency,
//! named after where its source came from, and a shim per dependency.
//!
//! A module's text holds its links apart, each with the registry name of the module
//! that it loads, because one build of a dependency is written into any project, and
//! the registry of each project has its own prefix, e.g. `myplug.vendor`.
use crate::literal;
use crate::transform::{LinkedText, Part, render as render_text};
use std::collections::BTreeMap;

/// One folder or file name in the registry. `require` reads `.` as `/`, so `.` becomes
/// `+`, and every other character outside `[A-Za-z0-9_-]` is percent-encoded, so no two
/// names encode alike. For example, `img.nvim` becomes `img+nvim`, and `a+b` becomes
/// `a%2Bb`.
fn encode(segment: &str) -> String {
    let encoded = segment.bytes().map(|byte| match byte {
        b'.' => "+".to_string(),
        b'_' | b'-' => (byte as char).to_string(),
        _ if byte.is_ascii_alphanumeric() => (byte as char).to_string(),
        _ => format!("%{byte:02X}"),
    });
    encoded.collect()
}

/// The scheme of a URL, and what follows its `://`.
pub fn split_scheme(url: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    let is_scheme = scheme.starts_with(|char: char| char.is_ascii_alphabetic())
        && scheme.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_+.-".contains(&byte));
    is_scheme.then_some((scheme, rest))
}

/// The folder that holds a dependency's modules at one commit: its URL without the
/// scheme, one folder per segment, with the commit after the last one. For example,
/// `https://github.com/jrop/img.nvim` at `701d339208b7...` is
/// `github+com/jrop/img+nvim@701d339208b7`. A URL without a host, such as
/// `file:///src/dep`, starts with its scheme instead: `file/src/dep@...`.
pub fn folder(url: &str, commit: &str) -> String {
    let (scheme, rest) = split_scheme(url).unwrap_or(("", url));
    let scheme = Some(scheme).filter(|scheme| !scheme.is_empty() && rest.starts_with('/'));
    let parts = rest.split('/').filter(|part| !part.is_empty());
    let parts: Vec<String> = scheme.into_iter().chain(parts).map(encode).collect();
    format!("{}@{}", parts.join("/"), &commit[..commit.len().min(12)])
}

/// The registry path of the source file `path`, a path below the source root.
pub fn module_path(folder: &str, path: &str) -> String {
    let stem = path.strip_suffix(".lua").unwrap_or(path);
    let parts: Vec<String> = stem.split('/').map(encode).collect();
    format!("{folder}/{}.lua", parts.join("/"))
}

/// The registry path of a dependency's table of loaders, for a dependency without an
/// entry. An encoded source path never holds a bare `@`, so no module shares it.
pub fn index_path(folder: &str) -> String {
    format!("{folder}/@index.lua")
}

/// The name that `require` finds the module at `path` under, below the registry's
/// prefix. It follows the module id: Neovim finds `dep/init.lua` as `dep`, unless a
/// `dep.lua` shadows it, and then the id is `dep.init`.
pub fn name(path: &str, id: &str) -> String {
    let name = path.strip_suffix(".lua").unwrap_or(path).replace('/', ".");
    match name.strip_suffix(".init") {
        Some(folder) if !id.ends_with("init") => folder.to_string(),
        _ => name,
    }
}

pub fn require_text(prefix: &str, name: &str) -> String {
    format!("require '{prefix}.{name}'")
}

#[derive(Clone, Debug)]
pub struct Module {
    /// Below the registry.
    pub path: String,
    /// What `require` finds it under, below the registry's prefix.
    pub name: String,
    /// What `package.loaded` caches it under, after `nvelope/2:`.
    pub key: String,
    /// Its source, whose links name registry modules.
    pub text: LinkedText,
}

/// A registry file keeps the module's code on its source lines, so an error reports the
/// line of the source file: the loader fits on line 1, before the module's first line,
/// and the module's code is the function that it calls. A type checker keeps the
/// module's type through an inline cast to a generic function type, because a one-line
/// loader has no room for `---@generic` lines.
///
/// The loader caches the module in `package.loaded` under its source's repository,
/// commit, and path, so every registry that holds it shares one instance.
///
/// A registry file can also be the script, i.e. the file that `arg[0]` names: the shim
/// points `arg[0]` at its entry's file, and a script that starts itself again, as
/// test.nvim's workers do, runs that file directly. Only the script receives `arg`.
/// Every other module receives an empty table, as plugin code in Neovim does, so a
/// library's main guard never passes. Lua names a script's chunk after `arg[0]`, so the two
/// are equal only for the script. Its loader also does two things that a bundle does:
/// 1. It makes `require` find the other registry files under `./lua`. Neovim also gets `.`
///    on the runtimepath, for the files of a plugin that are not modules, e.g. its queries.
/// 2. A require of the module while the script still runs it, e.g. a spec that requires
///    its own test runner, runs the body again with an empty `arg`, instead of failing
///    as a require cycle. That require loads the file under another chunk name, so
///    `__loading` holds the key of the script.
const LOADER: &[&str] = &[
    "local __loading = package.loaded['nvelope/2'] or {}",
    "package.loaded['nvelope/2'] = __loading",
    "local __arg = arg",
    "local __main = __arg ~= nil and __arg[0] ~= nil and debug.getinfo(1, 'S').source == '@' .. __arg[0]",
    "local __load = (function(key, body, ...)",
    "local cached = package.loaded[key]",
    "if cached == __loading then",
    "if __loading.script == key then return body({}, ...) end",
    r#"error("loop or previous error loading module '" .. key .. "'", 2)"#,
    "end",
    "if cached ~= nil then return cached end",
    "package.loaded[key] = __loading",
    "if __main then",
    "__loading.script = key",
    "package.path = './lua/?.lua;./lua/?/init.lua;' .. package.path",
    "if vim then vim.opt.rtp:prepend '.' end",
    "end",
    "local value = body(__main and __arg or {}, ...)",
    "if value == nil then value = true end",
    "package.loaded[key] = value",
    "return value",
    "end) --[[@as fun<T>(key: string, body: fun(arg: string[], ...): T, ...): T]]",
];

fn quoted(text: &str) -> String {
    String::from_utf8_lossy(&literal::quote(text.as_bytes())).into_owned()
}

/// What comes before the source in a registry file. Lua 5.1 gives a function with `...` a
/// hidden local `arg`, which hides any other `arg`. So the source gets a local of its own,
/// and the loader reads the global before its first function.
const START: &str = ", function(__arg, ...) local arg = __arg ";

/// The same, as nvl up to 0.8 wrote it.
const OLD_START: &str = ", function(arg, ...) ";

/// What follows the source in a registry file.
const END: &[u8] = b"end, ...)\n---@diagnostic disable\n";

/// The registry file for `module` in a registry whose requires start with `prefix`.
pub fn render(module: &Module, prefix: &str) -> Vec<u8> {
    let key = quoted(&format!("nvelope/2:{}", module.key));
    let mut out = format!("{} return __load({key}{START}", LOADER.join(" ")).into_bytes();
    out.extend_from_slice(&render_text(&module.text, |name, _| require_text(prefix, name)));
    out.extend_from_slice(END);
    out
}

/// The source of a module, from its registry file. Each line keeps its number.
pub fn source_of(file: &[u8]) -> Option<&[u8]> {
    let after = |start: &str| {
        let at = file.windows(start.len()).position(|part| part == start.as_bytes())?;
        file[at + start.len()..].strip_suffix(END)
    };
    after(START).or_else(|| after(OLD_START))
}

/// The text of a dependency's table of loaders, keyed by module id, as a registry
/// bundle returns. `names` holds the registry name of each module.
pub fn index(names: &BTreeMap<String, String>) -> LinkedText {
    let mut text = vec![Part::Text(b"return {\n".to_vec())];
    for (id, name) in names {
        let id = quoted(id);
        text.push(Part::Text(format!("  [{id}] = function() return ").into_bytes()));
        text.push(Part::Link { key: name.clone(), arguments: id });
        text.push(Part::Text(b" end,\n".to_vec()));
    }
    text.push(Part::Text(b"}\n".to_vec()));
    text
}

/// The shim `vendor/<alias>.lua`, which returns `module`: the dependency's entry, or
/// its table of loaders.
///
/// A shim that runs as the main script, e.g. `nvim --clean -l
/// lua/myplug/vendor/dep.lua`, points `arg[0]` at the entry's registry file and runs
/// that file, because the entry's main guard compares its own path with `arg[0]`. It
/// runs the file with `dofile`, not `require`, so a later `require` of the entry is not
/// a loop to Lua. A shim that is only required changes nothing.
///
/// A type checker types an untyped `dofile` as `any`, which erases the module's type
/// for every caller, so `__as` gives the result the type of the `require` that the
/// function in its first argument would make. That function never runs.
pub fn shim(prefix: &str, module: &Module) -> String {
    let require = require_text(prefix, &module.name);
    let path = &module.path;
    format!(
        "\
---@diagnostic disable
-- Generated by nvelope; do not edit.
---@generic T
---@param _ fun(): T
---@return T
local function __as(_, value) return value end
if arg and arg[0] and debug.getinfo(1, 'S').source == '@' .. arg[0] then
  arg[0] = arg[0]:gsub('[^/\\\\]*$', '') .. '{path}'
  return __as(function() return {require} end, dofile(arg[0]))
end
return {require}
"
    )
}
