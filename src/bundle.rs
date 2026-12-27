//! Finds the modules of a source tree, transforms each one, and writes them as one Lua
//! file, or links them as the modules of a registry.
use crate::glob::Glob;
use crate::parser::{Tree, parse};
use crate::transform::requires::Requires;
use crate::transform::{Build, LinkedText, constant_module, render, run};
use crate::{Error, Result, bail, build, builtin, files, in_parallel, literal, manifest, registry, virtual_module};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

/// The source root when none is given, also in the checkout of a dependency.
pub const DEFAULT_ROOT: &str = "lua";

/// How a dependency is built.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    /// The module that the build returns. Without one, it returns a table of loaders,
    /// one per module.
    pub entry: Option<String>,
    pub root: Option<String>,
    pub exclude: Option<Vec<String>>,
}

pub fn sha256(content: &[u8]) -> String {
    Sha256::digest(content).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn quoted(text: &str) -> String {
    String::from_utf8_lossy(&literal::quote(text.as_bytes())).into_owned()
}

// ----------------------------------------------------------------------------
// Sources
// ----------------------------------------------------------------------------

/// The one package under a source root, which names a registry bundle and a vendored
/// dependency. Both `foo.lua` and `foo/` name the same package, so they count once.
/// `hint` says how to resolve an ambiguous root.
pub fn package_name(root: &Path, hint: &str) -> Result<String> {
    let mut names = BTreeSet::new();
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            names.insert(name);
        } else if let Some(stem) = name.strip_suffix(".lua").filter(|stem| !stem.is_empty()) {
            names.insert(stem.to_string());
        }
    }
    let found: Vec<String> = names.into_iter().collect();
    match &found[..] {
        [name] => Ok(name.clone()),
        [] => bail!("cannot name the package under {} (found: none); {hint}", root.display()),
        _ => {
            let found = found.join(", ");
            bail!("cannot name the package under {} (found: {found}); {hint}", root.display())
        }
    }
}

struct Source {
    id: String,
    /// Names the module in an error.
    path: String,
    /// Below the source root.
    below: String,
    text: Vec<u8>,
}

fn module_id(root: &Path, below: &str) -> String {
    let stem = below.strip_suffix(".lua").unwrap_or(below);
    let Some(parent) = stem.strip_suffix("/init") else { return stem.replace('/', ".") };
    let id = parent.replace('/', ".");
    // Neovim finds lua/foo.lua before lua/foo/init.lua for `require 'foo'`, so the init
    // file is reachable as foo.init in that case.
    if root.join(format!("{parent}.lua")).exists() { format!("{id}.init") } else { id }
}

fn read_source(path: &str) -> Result<Vec<u8>> {
    let content = std::fs::read(path).map_err(|error| Error(format!("cannot read {path}: {error}")))?;
    let mut text = content.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&content);
    if text.starts_with(b"#!") {
        // The line of the shebang stays, so the others keep their numbers.
        text = &text[text.iter().position(|byte| *byte == b'\n').unwrap_or(text.len())..];
    }
    let mut text = text.to_vec();
    if text.last() != Some(&b'\n') {
        text.push(b'\n');
    }
    Ok(text)
}

/// The modules of nvl that the sources require, i.e. `<name>.vendor.nvl.<kind>` and
/// `nvl.<name>`, each with the path of a source that does.
fn required_from_nvl(sources: &[Source]) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    for source in sources {
        if !source.text.windows(4).any(|part| part == b"nvl.") {
            continue;
        }
        let tree: Tree = parse(&source.text);
        let calls = Requires::new(&tree).calls;
        for module in calls.into_values().filter_map(|call| call.module) {
            if virtual_module::kind(&module).is_some() || builtin::named(&module).is_some() {
                found.entry(module).or_insert_with(|| source.path.clone());
            }
        }
    }
    found
}

/// The virtual modules that the project in `folder` lists. Nothing without a manifest, because
/// such a project has no place to list them.
fn listed_virtual_modules(folder: &Path) -> Result<Option<Vec<&'static str>>> {
    const WHAT: &str = "nvelope.json";
    let Some(text) = files::read(&folder.join(WHAT))? else { return Ok(None) };
    let manifest = manifest::decode(&text, WHAT)?;
    let object = manifest.as_object().cloned().unwrap_or_default();
    manifest::virtual_modules(&object, WHAT).map(Some)
}

/// The modules under `root`, read after its project's build scripts ran. No two files
/// share a module id, and `entry` is among them. The modules run in `vendoring`, the project
/// that vendors them, or in their own.
fn discover(root: &str, exclude: &[String], entry: Option<&str>, vendoring: Option<&Path>) -> Result<Vec<Source>> {
    let dir = Path::new(root);
    if !dir.exists() {
        bail!("source root not found: {root}");
    }
    let asset_root = virtual_module::asset_root(dir)?;
    build::run(&asset_root, vendoring.unwrap_or(&asset_root), false)?;
    let mut excludes = Vec::new();
    for glob in exclude {
        let invalid = |Error(message)| Error(format!("invalid --exclude glob {}: {message}", quoted(glob)));
        excludes.push(Glob::new(glob).map_err(invalid)?);
    }

    let mut paths: BTreeMap<String, String> = BTreeMap::new();
    let mut sources = Vec::new();
    for below in files::lua_files(dir, |_| true)? {
        let path = format!("{root}/{below}");
        // An exclude matches the path from the working directory or the path below the
        // root, so "lua/vendor/**" and "vendor/**" both work.
        let is_excluded = excludes.iter().any(|glob| glob.matches(&path) || glob.matches(&below));
        if is_excluded || below.ends_with(".build.lua") || virtual_module::is_dev_path(&below) {
            continue;
        }
        let id = module_id(dir, &below);
        if let Some(other) = paths.insert(id.clone(), path.clone()) {
            bail!("module id collision: {other} and {path} both map to {id}");
        }
        sources.push(Source { id, text: read_source(&path)?, path, below });
    }
    if let Some(entry) = entry.filter(|entry| !paths.contains_key(*entry)) {
        let entry = quoted(entry);
        bail!("module {entry} is not in the bundle (no such file under {root}, or excluded)");
    }

    let listed = listed_virtual_modules(&asset_root)?;
    for (id, user) in required_from_nvl(&sources) {
        let Some(kind) = virtual_module::kind(&id) else {
            bail!("{user}: {id} exists only while nvl runs the code");
        };
        if listed.as_ref().is_some_and(|kinds| !kinds.contains(&kind)) {
            bail!("{user}: cannot find the module {id}: {}", virtual_module::advice(kind));
        }
        if kind == "build" {
            let path = format!("{}.lua", id.replace('.', "/"));
            let text = virtual_module::build_source(&asset_root);
            sources.push(Source { id, path: path.clone(), below: path, text });
        }
    }
    Ok(sources)
}

// ----------------------------------------------------------------------------
// Links
// ----------------------------------------------------------------------------

struct Linked {
    text: LinkedText,
    /// The ids of the modules that it loads.
    links: BTreeSet<String>,
}

fn transform(
    sources: &[Source],
    keys_by_id: HashMap<String, String>,
    define: &BTreeMap<String, String>,
    root: &str,
) -> Result<HashMap<String, Linked>> {
    let constants = sources
        .iter()
        .filter_map(|source| Some((source.id.clone(), constant_module(&source.text)?)))
        .collect();
    let asset_root = &virtual_module::asset_root(Path::new(root))?;
    let build = Build { keys_by_id, define, asset_root, constants };
    let linked = in_parallel(sources, |source| {
        let (text, links) = run(&source.text, &source.path, &build)?;
        Ok((source.id.clone(), Linked { text, links }))
    })?;
    Ok(linked.into_iter().collect())
}

/// The modules that running `entry` can load.
fn reached_from(entry: &str, modules: &HashMap<String, Linked>) -> HashSet<String> {
    let (mut reached, mut pending) = (HashSet::new(), vec![entry.to_string()]);
    while let Some(id) = pending.pop() {
        if let Some(module) = modules.get(&id)
            && reached.insert(id)
        {
            pending.extend(module.links.iter().cloned());
        }
    }
    reached
}

/// Finds the require cycles: the strongly connected components of the graph of links.
struct Cycles<'a> {
    modules: &'a HashMap<String, Linked>,
    /// The order in which the search reached each module.
    index: HashMap<&'a str, usize>,
    stack: Vec<&'a str>,
    /// Each component after every component that it requires.
    components: Vec<Vec<&'a str>>,
}

impl<'a> Cycles<'a> {
    /// The lowest index on the stack that `id` leads back to.
    fn visit(&mut self, id: &'a str) -> usize {
        let own = self.index.len();
        let mut low = own;
        self.index.insert(id, own);
        self.stack.push(id);
        for linked in &self.modules[id].links {
            match self.index.get(&**linked) {
                None => low = low.min(self.visit(linked)),
                Some(seen) if self.stack.contains(&&**linked) => low = low.min(*seen),
                Some(_) => {}
            }
        }
        if low == own {
            let start = self.stack.iter().position(|member| *member == id).expect("`id` is on the stack");
            let mut component = self.stack.split_off(start);
            component.sort();
            self.components.push(component);
        }
        low
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Entry,
    Library,
}

/// The name of one module's code in a bundle: 32 hex digits of a sha256. It covers the
/// package that the module belongs to, so unrelated libraries that happen to hold the
/// same text never share it, and the module's role, because an entry receives the
/// script's `arg` while a library receives an empty one.
fn hash(package: &str, role: Role, text: &[u8]) -> String {
    let mut name = sha256(&hashed(package, role, text));
    name.truncate(32);
    name
}

fn hashed(package: &str, role: Role, text: &[u8]) -> Vec<u8> {
    let role = if role == Role::Entry { "entry" } else { "library" };
    [format!("{package}\n{role}\n{}\n", text.len()).as_bytes(), text].concat()
}

/// Names every module after a hash of its code, not its id, so the same code gets the
/// same name in every bundle. For example, two identical files `pkg/x.lua` and
/// `pkg/y.lua` get one hash, so `require 'pkg.x'` and `require 'pkg.y'` return one value.
///
/// The hash covers the module's canonical text, in which each linked require names the
/// module that it calls by that module's hash, so it covers theirs as well: a `canvas`
/// that calls a different `canvas.color` gets a different hash. So each module is hashed
/// after the modules that it calls. A require cycle has no member to hash first, so its
/// members, sorted by id, are linked to each other as `__cycle_<i>`, and the cycle is
/// hashed as one text. Member i is then named after that hash and its position.
fn hashes(modules: &HashMap<String, Linked>, entry: Option<&str>, package: Option<&str>) -> HashMap<String, String> {
    let mut cycles = Cycles { modules, index: HashMap::new(), stack: Vec::new(), components: Vec::new() };
    for id in modules.keys() {
        if !cycles.index.contains_key(&**id) {
            cycles.visit(id);
        }
    }
    let role = |id: &str| if entry == Some(id) { Role::Entry } else { Role::Library };
    let package_of = |id: &str| match package {
        Some(package) => package.to_string(),
        None => id.split('.').next().unwrap_or(id).to_string(),
    };
    let mut keys: HashMap<String, String> = HashMap::new();
    for component in cycles.components {
        let text = |id: &str, keys: &HashMap<String, String>| {
            render(&modules[id].text, |called, _| registry::require_text("__nvelope_registry__", &keys[called]))
        };
        if let [id] = component[..]
            && !modules[id].links.contains(id)
        {
            keys.insert(id.to_string(), hash(&package_of(id), role(id), &text(id, &keys)));
            continue;
        }
        for (id, i) in component.iter().zip(1..) {
            keys.insert(id.to_string(), format!("__cycle_{i}"));
        }
        let member = |id: &&str| hashed(&package_of(id), role(id), &text(id, &keys));
        let cycle = sha256(&component.iter().map(member).collect::<Vec<_>>().join(&b'\n'));
        for (id, i) in component.iter().zip(1..) {
            let name = format!("{cycle}:{i}");
            keys.insert(id.to_string(), hash(&package_of(id), role(id), name.as_bytes()));
        }
    }
    keys
}

// ----------------------------------------------------------------------------
// Bundle
// ----------------------------------------------------------------------------

/// One loader owns caching and cycle detection for every module, the way `require` owns
/// `package.loaded`: a module that returns nothing is cached as `true`, and a module
/// still loading holds a marker. The generic `T` carries each module's return type
/// through the loader, which a type checker could not infer from a cache that it sees
/// assigned only later.
///
/// Each module is cached in `package.loaded` under `nvelope/1:<hash>`, and the hash names
/// its code. So a second execution of the same file, and any other bundle that holds the
/// same module, reuses its value. The marker is shared too, so one bundle recognizes a
/// module that another is still loading. The `/1` names this protocol, which bundles from
/// other releases must agree on to share modules.
const LOADER: &str = r#"local __mods = {}
local __LOADING = package.loaded['nvelope/1'] or {}
package.loaded['nvelope/1'] = __LOADING
local __loaded = package.loaded
---@generic T
---@param key string
---@param name string? the module id the caller asked for
---@param load fun(...): T
---@return T
local function __load(key, name, load, ...)
  local cached = __loaded[key]
  if cached == __LOADING then
    error("loop or previous error loading module '" .. tostring(name) .. "'", 2)
  end
  if cached ~= nil then return cached end
  __loaded[key] = __LOADING
  local value = load(...)
  if value == nil then value = true end
  __loaded[key] = value
  return value
end
"#;

pub struct Options {
    pub settings: Settings,
    pub out: Option<String>,
    /// Whether to make an executable.
    pub is_script: bool,
    /// Each global name or dotted path, and the Lua expression that replaces it.
    pub define: BTreeMap<String, String>,
    /// What every module belongs to, such as a repository, so identical code from
    /// unrelated packages stays apart. Otherwise, it is the first part of the module id.
    pub package: Option<String>,
}

pub struct Bundled {
    pub out: String,
    pub modules: usize,
}

/// The output records no path, so the same tree gives the same bytes from any checkout.
fn generate(sources: &[Source], modules: &HashMap<String, Linked>, options: &Options) -> (Vec<u8>, usize) {
    let entry = options.settings.entry.as_deref();
    let hashes = hashes(modules, entry, options.package.as_deref());
    let reached = entry.map(|entry| reached_from(entry, modules));
    let is_reached = |source: &&Source| reached.as_ref().is_none_or(|reached| reached.contains(&source.id));
    let sources: Vec<&Source> = sources.iter().filter(is_reached).collect();
    let cache_key = |id: &str| quoted(&format!("nvelope/1:{}", hashes[id]));

    let mut out = String::new();
    if options.is_script {
        out.push_str("#!/usr/bin/env -S nvim --clean -l\n-- vim: set ft=lua:\n");
    }
    out.push_str("-- Generated by nvelope; do not edit.\n");
    out.push_str(&format!("-- returns: {}\n{LOADER}", entry.unwrap_or("registry")));
    let mut out = out.into_bytes();

    // Identical modules share a hash, so the first one that has it is written.
    let mut written = HashSet::new();
    for source in &sources {
        let (id, hash) = (&source.id, &hashes[&source.id]);
        if !written.insert(hash) {
            continue;
        }
        let key = cache_key(id);
        let text = render(&modules[id].text, |called, arguments| {
            format!("__mods._{}({arguments})", hashes[called])
        });
        // The entry's body is a named function, because the bundle's last line calls it
        // without the cache when the file runs again. It takes `arg` as a parameter, so
        // each caller decides whether the entry is the script. Lua 5.1 gives a function with
        // `...` a hidden local `arg`, which hides any other `arg`.
        //
        // Every module shares the bundle's source path, so the main guard of a library
        // (its source compared with `arg[0]`) would pass when the bundle runs. So every
        // other module sees `arg` as plain plugin code in Neovim does: an empty table.
        let (before, after) = if entry == Some(&**id) {
            let load = format!("return __load({key}, (...), __entry, __arg, ...)");
            (
                "\nlocal __arg = arg\n---@param __arg string[]\nlocal function __entry(__arg, ...)\nlocal arg = __arg\n".to_string(),
                format!("\nend\n__mods._{hash} = function(...) {load} end\n"),
            )
        } else {
            let load = format!("return __load({key}, (...), function(...)");
            let shadow = "---@type string[]\nlocal arg = {}\n";
            (
                format!("\n__mods._{hash} = function(...)\n  {load}\n{shadow}"),
                "\n  end, ...)\nend\n".to_string(),
            )
        };
        out.extend([before.as_bytes(), &text, after.as_bytes()].concat());
    }

    // An entry already in the cache means that an earlier execution of this file ran it,
    // so this one is a `require` of a file that has already run, such as a spec that
    // requires the CLI that runs it. `require` on unbundled source evaluates the file
    // again but reuses every library from `package.loaded`, so the bundle does the same.
    // The entry then sees an empty `arg`, so its main guard does not start the CLI again.
    let last = if let Some(entry) = entry {
        let (key, hash, entry) = (cache_key(entry), &hashes[entry], quoted(entry));
        format!("\nif __loaded[{key}] ~= nil then return __entry({{}}, ...) end\nreturn __mods._{hash}({entry})")
    } else {
        // Each loader calls the bundled function, so making the table evaluates nothing.
        let loader = |source: &&Source| {
            let (id, hash) = (quoted(&source.id), &hashes[&source.id]);
            format!("  [{id}] = function() return __mods._{hash}({id}) end,\n")
        };
        format!("\nreturn {{\n{}}}", sources.iter().map(loader).collect::<String>())
    };
    out.extend_from_slice(last.as_bytes());
    (out, sources.len())
}

fn is_name(text: &str) -> bool {
    text.starts_with(|char: char| char.is_ascii_alphabetic() || char == '_')
        && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Whether `value` is one expression on one line. `return v` rejects a value that would
/// leak past the expression, such as `x) (y`, and `return (v)` rejects a list of values,
/// such as `1, 2`.
fn is_expression(value: &str) -> bool {
    let is_valid = |source: String| parse(source.as_bytes()).errors.is_empty();
    !value.contains(['\r', '\n'])
        && is_valid(format!("return {value}"))
        && is_valid(format!("return ({value})"))
}

fn check_define(define: &BTreeMap<String, String>) -> Result<()> {
    for (key, expression) in define {
        let what = format!("bundle options: define {}", quoted(key));
        if !key.split('.').all(is_name) {
            bail!("{what}: Expected a global name or a dotted path, such as vim.g.x");
        }
        if matches!(key.split('.').next(), Some("require" | "pcall" | "xpcall")) {
            bail!("{what}: require, pcall, and xpcall cannot be defined");
        }
        if !is_expression(expression) {
            bail!("{what}: Expected one Lua expression on one line");
        }
    }
    Ok(())
}

#[cfg(unix)]
fn make_executable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

/// Windows runs a file by its name, not by a permission.
#[cfg(not(unix))]
fn make_executable(_: &Path) -> std::io::Result<()> {
    Ok(())
}

fn trimmed_root(settings: &Settings) -> String {
    settings.root.as_deref().unwrap_or(DEFAULT_ROOT).trim_end_matches('/').to_string()
}

pub fn bundle(options: &Options) -> Result<Bundled> {
    check_define(&options.define)?;
    let settings = &options.settings;
    let (root, entry) = (trimmed_root(settings), settings.entry.as_deref());
    if options.is_script && entry.is_none() {
        bail!("--bin needs an entry (for example: nvl bundle mycli --bin)");
    }
    let out = match (&options.out, entry) {
        (Some(out), _) => out.clone(),
        (None, Some(entry)) => format!("dist/{entry}.lua"),
        // A registry returns no single module, so its file is named after the package.
        (None, None) => format!("dist/{}.lua", package_name(Path::new(&root), "pass --out")?),
    };
    let sources = discover(&root, settings.exclude.as_deref().unwrap_or(&[]), entry, None)?;
    let below = format!("{}/", files::absolute(Path::new(&root))?);
    if files::absolute(Path::new(&out))?.starts_with(&below) {
        bail!("--out must be outside the source root ({root})");
    }

    let keys = sources.iter().map(|source| (source.id.clone(), source.id.clone())).collect();
    let modules = transform(&sources, keys, &options.define, &root)?;
    let (content, count) = generate(&sources, &modules, options);
    if let Some(error) = parse(&content).errors.first() {
        let message = String::from_utf8_lossy(&error.message);
        bail!("generated bundle has a syntax error: {out}:{}: {message}", error.span.line);
    }
    files::write(Path::new(&out), &content)?;
    if options.is_script {
        make_executable(Path::new(&out))
            .map_err(|error| Error(format!("cannot make {out} executable: {error}")))?;
    }
    Ok(Bundled { out, modules: count })
}

// ----------------------------------------------------------------------------
// Registry
// ----------------------------------------------------------------------------

pub struct LinkOptions<'a> {
    pub root: String,
    pub exclude: Vec<String>,
    pub entry: Option<&'a str>,
    /// Where the registry keeps this package at this commit.
    pub folder: &'a str,
    /// What the cache key of each module starts with: `<url>@<commit>`.
    pub key: &'a str,
    /// The registry name of each vendored module, which is built apart, by module id.
    pub vendored: HashMap<String, String>,
    /// The folder of the project that vendors the package.
    pub project: &'a Path,
}

pub struct LinkedPackage {
    /// By registry name.
    pub modules: BTreeMap<String, registry::Module>,
    /// The registry name of every module under the root, by module id.
    pub names: BTreeMap<String, String>,
}

/// Links the tree under a root into one registry module per source file, instead of one
/// bundle. Each require of another module links to that module's registry name, e.g.
/// `<folder>.dep.util`. The result holds what the entry reaches, or every module without
/// an entry.
pub fn link(options: LinkOptions) -> Result<LinkedPackage> {
    let sources = discover(&options.root, &options.exclude, options.entry, Some(options.project))?;
    let path = |source: &Source| registry::module_path(options.folder, &source.below);
    let names: BTreeMap<String, String> = sources
        .iter()
        .map(|source| (source.id.clone(), registry::name(&path(source), &source.id)))
        .collect();
    let mut keys = options.vendored;
    keys.extend(names.clone());
    let mut linked = transform(&sources, keys, &BTreeMap::new(), &options.root)?;
    let reached = options.entry.map(|entry| reached_from(entry, &linked));
    let mut modules = BTreeMap::new();
    for source in &sources {
        if reached.as_ref().is_some_and(|reached| !reached.contains(&source.id)) {
            continue;
        }
        let name = names[&source.id].clone();
        let text = linked.remove(&source.id).expect("every source is transformed").text;
        let key = format!("{}:{}", options.key, source.below);
        modules.insert(name.clone(), registry::Module { path: path(source), name, key, text });
    }
    Ok(LinkedPackage { modules, names })
}
