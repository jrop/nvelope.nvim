//! Vendors dependencies: every one is a git repository, built from source into
//! `lua/<name>/vendor/` as one registry file per module. The manifest records what was
//! asked for, and the lock records what it resolved to.
use crate::bundle::{self, DEFAULT_ROOT, LinkOptions, Settings, sha256};
use crate::git::{self, Ref, RefKind};
use crate::manifest::{
    Dependency, Lock, LockEntry, LockedDependency, Manifest, SECTIONS, Section, decode, write_json,
};
use crate::transform::Part;
use crate::{Result, bail, build, files, in_parallel, manifest, registry, virtual_module};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

const MANIFEST: &str = "nvelope.json";
const LOCK: &str = "nvelope.lock.json";
const LOCAL_MANIFEST: &str = "nvelope.local.json";

// ----------------------------------------------------------------------------
// The files of a project
// ----------------------------------------------------------------------------

/// The path of `file` in the project at `dir`, or in the working directory when there is
/// no `dir`, so that messages name its files as the user sees them.
fn in_project(dir: Option<&Path>, file: &str) -> PathBuf {
    dir.map_or_else(|| file.into(), |dir| dir.join(file))
}

/// Where `file` is in a project. nvelope was named nvim-bundle, and so were these files.
/// A tag made before the rename keeps the old names forever, so the checkout of a
/// dependency is read under either.
fn project_file(dir: Option<&Path>, file: &str) -> PathBuf {
    let path = in_project(dir, file);
    let legacy = in_project(dir, &file.replacen("nvelope", "nvim-bundle", 1));
    if dir.is_some() && !path.exists() && legacy.exists() { legacy } else { path }
}

fn is_conflict_marker(line: &[u8]) -> bool {
    line.starts_with(b"<<<<<<<")
}

fn lines(content: &[u8]) -> impl Iterator<Item = &[u8]> {
    content.split(|byte| *byte == b'\n')
}

/// The two sides of an unresolved git merge, each whole outside the other's sections, or
/// the whole file when it has no conflicts. The base section of `diff3` style is on
/// neither side.
fn conflict_sides(content: Vec<u8>) -> (Vec<u8>, Option<Vec<u8>>) {
    #[derive(PartialEq)]
    enum At {
        Both,
        Ours,
        Base,
        Theirs,
    }
    if !lines(&content).any(is_conflict_marker) {
        return (content, None);
    }
    let (mut ours, mut theirs, mut at) = (Vec::new(), Vec::new(), At::Both);
    for line in lines(&content) {
        if is_conflict_marker(line) {
            at = At::Ours;
        } else if line.starts_with(b"|||||||") {
            at = At::Base;
        } else if line == b"=======" {
            at = At::Theirs;
        } else if line.starts_with(b">>>>>>>") {
            at = At::Both;
        } else {
            if matches!(at, At::Both | At::Ours) {
                ours.push(line);
            }
            if matches!(at, At::Both | At::Theirs) {
                theirs.push(line);
            }
        }
    }
    (ours.join(&b'\n'), Some(theirs.join(&b'\n')))
}

/// A project without a manifest is valid: `install` makes one.
fn read_manifest(dir: Option<&Path>) -> Result<Manifest> {
    let path = project_file(dir, MANIFEST);
    let what = path.display().to_string();
    let Some(content) = files::read(&path)? else { return Ok(Manifest::default()) };
    if lines(&content).any(is_conflict_marker) {
        bail!("{what} has merge conflicts; resolve them first");
    }
    Manifest::read(&decode(&content, &what)?, &what)
}

/// A project without a lock is valid, too.
fn read_lock(dir: Option<&Path>) -> Result<Lock> {
    let path = project_file(dir, LOCK);
    match files::read(&path)? {
        Some(content) => Lock::read(&content, &path.display().to_string()),
        None => Ok(Lock::default()),
    }
}

/// The project's module root is `lua/<name>/`: the manifest's `name`, else the one
/// package under `lua/`.
fn module_name(manifest: &Manifest, dir: Option<&Path>) -> Result<String> {
    if let Some(name) = &manifest.name {
        return Ok(name.clone());
    }
    let hint = format!("add \"name\" to {}", in_project(dir, MANIFEST).display());
    bundle::package_name(&in_project(dir, "lua"), &hint)
}

fn vendored_path(name: &str, alias: &str) -> String {
    format!("lua/{name}/vendor/{alias}.lua")
}

/// The folder that `install` writes into. It is `vendor/` itself, because every registry
/// file lives in a folder named after its repository, and a shim is a file named after its
/// alias, so neither can take the other's place.
fn vendor_dir(name: &str) -> String {
    format!("lua/{name}/vendor")
}

fn gitignore_path(name: &str) -> String {
    format!("{}/.gitignore", vendor_dir(name))
}

// ----------------------------------------------------------------------------
// What a build of the project leaves out
// ----------------------------------------------------------------------------

/// The excludes that leave `paths`, relative to `dir`, out of a build from `root`. An
/// exclude matches the path below the root, and a build never holds a file outside it.
fn excludes_below(root: &Path, dir: Option<&Path>, paths: &BTreeSet<String>) -> Result<Vec<String>> {
    let below = format!("{}/", files::absolute(root)?);
    let mut excludes = Vec::new();
    for path in paths {
        let file = files::absolute(&in_project(dir, path))?;
        excludes.extend(file.strip_prefix(&below).map(str::to_string));
    }
    Ok(excludes)
}

/// The files that only dev dependencies vendor, relative to the project: the file of each
/// one, and the registry files that no other dependency reaches.
fn dev_only(name: &str, manifest: &Manifest, lock: &Lock) -> BTreeSet<String> {
    let mut found: BTreeSet<String> = lock.files(manifest.dev_dependencies.keys()).cloned().collect();
    found.extend(manifest.dev_dependencies.keys().map(|alias| vendored_path(name, alias)));
    for path in lock.files(manifest.dependencies.keys()) {
        found.remove(path);
    }
    found
}

/// The files of the dev dependencies, as excludes for a build of the project in the
/// working directory from `root`. A project vendors them only for developing it.
pub fn dev_excludes(root: &str) -> Result<Vec<String>> {
    let manifest = read_manifest(None)?;
    // A project without dev dependencies stays buildable when its name is ambiguous.
    if manifest.dev_dependencies.is_empty() {
        return Ok(Vec::new());
    }
    let paths = dev_only(&module_name(&manifest, None)?, &manifest, &read_lock(None)?);
    excludes_below(Path::new(root), None, &paths)
}

/// Every file that the project in `dir` vendors, as excludes for a build from `root`.
/// Those dependencies are built on their own instead.
fn vendored_excludes(root: &Path, dir: &Path, manifest: &Manifest) -> Result<Vec<String>> {
    let all = manifest.all();
    if all.is_empty() {
        return Ok(Vec::new());
    }
    let (name, lock) = (module_name(manifest, Some(dir))?, read_lock(Some(dir))?);
    let mut paths: BTreeSet<String> = lock.files(all.keys()).cloned().collect();
    paths.extend(all.keys().map(|alias| vendored_path(&name, alias)));
    excludes_below(root, Some(dir), &paths)
}

/// The package name that the project in the working directory declares, which every module
/// of a build of it belongs to. A source root outside the project is another project's
/// code, so it gets none.
pub fn manifest_name(root: &str) -> Result<Option<String>> {
    let (project, root) = (files::absolute(Path::new("."))?, files::absolute(Path::new(root))?);
    if !Path::new(&root).starts_with(&project) {
        return Ok(None);
    }
    Ok(read_manifest(None)?.name)
}

// ----------------------------------------------------------------------------
// Overrides
// ----------------------------------------------------------------------------

/// One spelling of a repository's URL, so two consumers that write the same one
/// differently still share its modules. For example, `HTTPS://GitHub.com/me/dep.nvim.git/`
/// becomes `https://github.com/me/dep.nvim`. A `file://` path is kept as written, because
/// its case can matter.
fn canonical_url(url: &str) -> String {
    let url = match registry::split_scheme(url) {
        Some((scheme, rest)) if !scheme.eq_ignore_ascii_case("file") => {
            let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
            format!("{}://{}{path}", scheme.to_lowercase(), host.to_lowercase())
        }
        _ => url.to_string(),
    };
    let url = url.trim_end_matches('/');
    url.strip_suffix(".git").unwrap_or(url).to_string()
}

/// Each replacement, by the canonical URL of the repository that it replaces.
type Overrides = HashMap<String, Dependency>;

fn read_local_manifest(dir: Option<&Path>) -> Result<Manifest> {
    let content = files::read(&in_project(dir, LOCAL_MANIFEST))?;
    let value = content.map(|content| decode(&content, LOCAL_MANIFEST)).transpose()?;
    Manifest::read(&value.unwrap_or(json!({})), LOCAL_MANIFEST)
}

fn read_overrides(manifest: &Manifest, dir: Option<&Path>) -> Result<Overrides> {
    let local = read_local_manifest(dir)?;
    let name = local.name.iter().map(|_| "name");
    if let Some(key) = name.chain(local.other.keys().map(|key| &**key)).next() {
        bail!("{LOCAL_MANIFEST} sets {key}; it may set only dependencies and dev_dependencies");
    }
    let mut overrides = Overrides::new();
    for section in SECTIONS {
        for (alias, replacement) in local.section(section) {
            let Some(original) = manifest.section(section).get(alias) else {
                let section = section.key();
                bail!("{LOCAL_MANIFEST} overrides {alias}, which {MANIFEST} does not list in {section}");
            };
            let (own, inherited) = (replacement.settings.clone(), original.settings.clone());
            let settings = Settings {
                entry: own.entry.or(inherited.entry),
                root: own.root.or(inherited.root),
                exclude: own.exclude.or(inherited.exclude),
            };
            let replacement = Dependency { settings, ..replacement.clone() };
            overrides.insert(canonical_url(&original.url()), replacement);
        }
    }
    Ok(overrides)
}

fn write_local_manifest(local: &Manifest) -> Result<()> {
    let sections = local.sections_to_json(|_| false);
    if sections.is_empty() {
        return remove_file(LOCAL_MANIFEST);
    }
    write_json(Path::new(LOCAL_MANIFEST), &Value::Object(sections))
}

fn remove_file(path: &str) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => bail!("cannot delete {path}: {error}"),
        _ => Ok(()),
    }
}

// ----------------------------------------------------------------------------
// Building a dependency
// ----------------------------------------------------------------------------

/// Whether a lock entry still describes a dependency: it records the same source, ref,
/// and build settings, and the files that it wrote. A dependency with no ref pins nothing
/// yet, so it never matches.
fn is_locked(dependency: &Dependency, entry: &LockEntry) -> bool {
    dependency.reference.as_ref() == Some(&entry.reference)
        && entry.source == dependency.url()
        && entry.files.is_some()
        && entry.settings() == dependency.settings
}

/// What a dependency's ref names. A locked one takes its kind from the lock, so only a new
/// or changed ref asks the remote. A dependency with no ref gets the newest stable tag.
fn resolve(dependency: &Dependency, entry: Option<&LockEntry>) -> Result<Ref> {
    let url = dependency.url();
    let Some(name) = dependency.reference.clone() else {
        return Ok(Ref { kind: RefKind::Tag, name: git::latest_tag(&url)? });
    };
    let kind = match entry.filter(|entry| is_locked(dependency, entry)) {
        Some(entry) => entry.kind,
        None => git::ref_kind(&url, &name)?,
    };
    Ok(Ref { kind, name })
}

struct Built {
    /// By registry name.
    modules: BTreeMap<String, registry::Module>,
    /// The registry name that the shim returns: the entry, else a table of loaders.
    main: String,
    commit: String,
    alias: String,
    /// What it brings, by alias path.
    brings: BTreeMap<String, LockedDependency>,
    /// The path and the text of the file that says what it is as a library, if it is one.
    lib: Option<(String, Vec<u8>)>,
}

const WORKTREE_COMMIT: &str = "worktree";

fn build_ref(dependency: &Dependency, reference: &Ref, alias: Option<&str>, overrides: &Overrides) -> Result<Built> {
    let folder = files::TemporaryFolder::new()?;
    let checkout = folder.0.join("checkout");
    let commit = git::checkout(&dependency.url(), reference, &checkout)?;
    link(dependency, &checkout, commit, alias, overrides)
}

fn build_commit(dependency: &Dependency, commit: &str, alias: &str, overrides: &Overrides) -> Result<Built> {
    let reference = Ref { kind: RefKind::Rev, name: commit.to_string() };
    build_ref(dependency, &reference, Some(alias), overrides)
}

fn build_override(replacement: &Dependency, alias: &str, overrides: &Overrides) -> Result<Built> {
    if replacement.reference.is_some() {
        return build_ref(replacement, &resolve(replacement, None)?, Some(alias), overrides);
    }
    let dir = files::absolute(Path::new(&replacement.url()))?;
    if !Path::new(&dir).is_dir() {
        let repo = &replacement.repo;
        bail!("{LOCAL_MANIFEST} overrides {alias} with {repo}, which has no ref and is not a folder");
    }
    link(replacement, Path::new(&dir), WORKTREE_COMMIT.to_string(), Some(alias), overrides)
}

/// Builds `alias`, a dependency of a dependency, and says which ref it is at.
fn build_nested(
    dependency: &Dependency,
    entry: Option<&LockEntry>,
    alias: &str,
    overrides: &Overrides,
) -> Result<(Built, String)> {
    if let Some(replacement) = overrides.get(&canonical_url(&dependency.url())) {
        let reference = replacement.reference.as_deref().unwrap_or(WORKTREE_COMMIT);
        return Ok((build_override(replacement, alias, overrides)?, reference.to_string()));
    }
    if let Some(entry) = entry {
        return Ok((build_commit(dependency, &entry.commit, alias, overrides)?, entry.reference.clone()));
    }
    let reference = resolve(dependency, None)?;
    Ok((build_ref(dependency, &reference, Some(alias), overrides)?, reference.name))
}

/// Builds the files of a dependency in `dir`, at `commit`, which names its registry folder.
///
/// The `nvelope.json` of a dependency decides what it vendors: each of its runtime
/// dependencies is built from source at the commit that its lock records, and its vendored
/// copies are left out. Its `require '<name>.vendor.<alias>'` then links to the modules just
/// built, so a library that two dependencies vendor is one set of modules. A dependency
/// without a manifest is linked from its files as they are.
fn link(
    dependency: &Dependency,
    dir: &Path,
    commit: String,
    alias: Option<&str>,
    overrides: &Overrides,
) -> Result<Built> {
    let settings = &dependency.settings;
    let root = dir.join(settings.root.as_deref().unwrap_or(DEFAULT_ROOT));
    let mut exclude = settings.exclude.clone().unwrap_or_default();
    let (mut modules, mut vendored, mut brings) = (BTreeMap::new(), HashMap::new(), BTreeMap::new());
    let mut lib = None;
    if project_file(Some(dir), MANIFEST).exists() {
        let (manifest, lock) = (read_manifest(Some(dir))?, read_lock(Some(dir))?);
        exclude.extend(vendored_excludes(&root, dir, &manifest)?);
        lib = manifest.other.get("lib").map(|lib| serde_json::json!({ "lib": lib }));
        for (name, nested) in &manifest.dependencies {
            let (built, reference) = build_nested(nested, lock.0.get(name), name, overrides)?;
            let node = LockedDependency::new(nested.url(), reference, built.commit);
            brings.insert(name.clone(), node);
            brings.extend(built.brings.into_iter().map(|(path, node)| (format!("{name}/{path}"), node)));
            modules.extend(built.modules);
            vendored.insert(format!("{}.vendor.{name}", module_name(&manifest, Some(dir))?), built.main);
        }
    }

    let url = canonical_url(&dependency.url());
    let (folder, key) = (&registry::folder(&url, &commit), &format!("{url}@{commit}"));
    let entry = settings.entry.as_deref();
    let linked = bundle::link(LinkOptions {
        root: root.to_string_lossy().trim_end_matches('/').to_string(),
        exclude,
        entry,
        folder,
        key,
        vendored,
        project: Path::new("."),
    })?;
    modules.extend(linked.modules);
    let main = if let Some(entry) = entry {
        linked.names[entry].clone()
    } else {
        let path = registry::index_path(folder);
        let (name, text) = (registry::name(&path, "@index"), registry::index(&linked.names));
        modules.insert(name.clone(), registry::Module { path, name: name.clone(), key: key.clone(), text });
        name
    };
    let package = || entry.and_then(|entry| entry.split('.').next()).map(str::to_string);
    let alias = match alias.map(str::to_string).or_else(package) {
        Some(alias) => alias,
        None => bundle::package_name(&root, "pass an entry or --as")?,
    };
    let lib = lib.map(|lib| (format!("{folder}/{MANIFEST}"), format!("{lib:#}\n").into_bytes()));
    Ok(Built { modules, main, commit, alias, brings, lib })
}

/// Files by path below the project.
type Contents = BTreeMap<String, Vec<u8>>;

/// What `install` writes for `built` in the project `name`: the shim, and every registry
/// file that the shim reaches.
fn vendored_layout(name: &str, built: &Built) -> Contents {
    let (dir, prefix) = (vendor_dir(name), format!("{name}.vendor"));
    let shim = registry::shim(&prefix, &built.modules[&built.main]);
    let mut contents = Contents::from([(vendored_path(name, &built.alias), shim.into_bytes())]);
    contents.extend(built.lib.iter().map(|(path, text)| (format!("{dir}/{path}"), text.clone())));
    let mut pending = vec![&built.main];
    while let Some(module) = pending.pop().map(|name| &built.modules[name]) {
        let path = format!("{dir}/{}", module.path);
        if contents.contains_key(&path) {
            continue;
        }
        contents.insert(path, registry::render(module, &prefix));
        pending.extend(module.text.iter().filter_map(|part| match part {
            Part::Link { key, .. } => Some(key),
            Part::Text(_) => None,
        }));
    }
    contents
}

/// The folder below the project that holds the files of a dependency, once it is installed.
pub fn vendored_folder(root: &Path, alias: &str) -> Result<Option<String>> {
    let (manifest, lock) = (read_manifest(Some(root))?, read_lock(Some(root))?);
    let Some(locked) = lock.0.get(alias) else { return Ok(None) };
    let folder = registry::folder(&canonical_url(&locked.source), &locked.commit);
    let folder = format!("{}/{folder}", vendor_dir(&module_name(&manifest, Some(root))?));
    Ok(root.join(&folder).is_dir().then_some(folder))
}

fn hashes(contents: &Contents) -> BTreeMap<String, String> {
    contents.iter().map(|(path, content)| (path.clone(), sha256(content))).collect()
}

fn write_all(contents: &Contents) -> Result<()> {
    contents.iter().try_for_each(|(path, content)| files::write(Path::new(path), content))
}

// ----------------------------------------------------------------------------
// The project in the working directory
// ----------------------------------------------------------------------------

struct Project {
    manifest: Manifest,
    lock: Lock,
    /// Whether the lock file holds both sides of an unresolved merge.
    is_conflicted: bool,
    overrides: Overrides,
}

impl Project {
    /// A project with neither file is valid: `install` makes both.
    fn load() -> Result<Project> {
        Project::load_from(None)
    }

    /// The project in `dir`. Its methods are for the working directory.
    fn load_from(dir: Option<&Path>) -> Result<Project> {
        let manifest = read_manifest(dir)?;
        let (mut lock, mut is_conflicted) = (Lock::default(), false);
        if let Some(content) = files::read(&in_project(dir, LOCK))? {
            let (ours, theirs) = conflict_sides(content);
            lock = Lock::read(&ours, LOCK)?;
            is_conflicted = theirs.is_some();
            let theirs = theirs.map(|theirs| Lock::read(&theirs, LOCK)).transpose()?.unwrap_or_default();
            // The manifest was merged by hand, so it decides which side still describes each
            // dependency. One that neither side describes is resolved again.
            let all = manifest.all();
            for (alias, entry) in theirs.0 {
                let ours = lock.0.get(&alias).zip(all.get(&alias));
                if !ours.is_some_and(|(ours, dependency)| is_locked(dependency, ours)) {
                    lock.0.insert(alias, entry);
                }
            }
        }
        let overrides = read_overrides(&manifest, dir)?;
        Ok(Project { manifest, lock, is_conflicted, overrides })
    }

    /// Commands that fail early never need the name, so it is not part of loading.
    fn name(&self) -> Result<String> {
        module_name(&self.manifest, None)
    }

    /// Whether `nvl publish` makes what users get. Then git needs none of the files in
    /// `vendor/`, and ignores them all.
    fn is_published(&self) -> Result<bool> {
        Ok(manifest::publish(&self.manifest.other, MANIFEST)?.is_some())
    }

    /// The development files of the virtual modules that the manifest lists, by path.
    fn dev_files(&self) -> Result<BTreeMap<String, (&'static str, String)>> {
        let kinds = manifest::virtual_modules(&self.manifest.other, MANIFEST)?;
        Ok(virtual_module::dev_files(&self.name()?, &kinds))
    }

    /// The list of the files that git ignores: everything in a project that `nvl publish`
    /// publishes, and else the dev dependencies, which `install` restores in a fresh clone.
    /// There, the virtual modules stay out of the list: the source requires them at run time,
    /// and users run the source. The list is in `vendor/`, so it never touches the project's
    /// own ignores.
    fn gitignore(&self) -> Result<String> {
        if self.is_published()? {
            let about = "# Written by `nvl install`, which restores these files. `nvl publish` ships them.";
            return Ok(format!("{about}\n*\n"));
        }
        let name = self.name()?;
        let mut out = "# Written by `nvl install`: the files only development uses.\n".to_string();
        for path in dev_only(&name, &self.manifest, &self.lock) {
            out.push_str(path.strip_prefix(&vendor_dir(&name)).unwrap_or(&path));
            out.push('\n');
        }
        Ok(out)
    }

    fn save(&mut self) -> Result<()> {
        let name = self.name()?;
        self.manifest.name = Some(name.clone());
        let mut manifest = self.manifest.other.clone();
        manifest.insert("name".to_string(), json!(name));
        // Most projects have no dev dependencies, so they keep no empty section for them.
        manifest.extend(self.manifest.sections_to_json(|section| section == Section::Runtime));
        write_json(Path::new(MANIFEST), &Value::Object(manifest))?;
        write_json(Path::new(LOCK), &self.lock.to_json())?;
        files::write(Path::new(&gitignore_path(&name)), self.gitignore()?.as_bytes())
    }

    fn replacement(&self, url: &str) -> Option<&Dependency> {
        self.overrides.get(&canonical_url(url))
    }

    /// The aliases that `nvelope.local.json` overrides.
    fn overridden(&self) -> Vec<String> {
        let all = self.manifest.all().into_iter();
        all.filter(|(_, dependency)| self.replacement(&dependency.url()).is_some()).map(|(alias, _)| alias).collect()
    }

    fn is_affected_by_override(&self, dependency: &Dependency, entry: Option<&LockEntry>) -> bool {
        let nested = entry.into_iter().flat_map(|entry| entry.dependencies.values());
        self.replacement(&dependency.url()).is_some()
            || nested.into_iter().any(|node| self.replacement(&node.source).is_some())
    }

    /// The files in `vendor/` that the lock does not record. The folder belongs to nvelope,
    /// so they are leftovers of an older lock, or put there by hand. `override_files` holds
    /// what the overrides wrote.
    fn strays(&self, override_files: &BTreeSet<String>) -> Result<Vec<String>> {
        let name = self.name()?;
        let mut kept: BTreeSet<String> = self.lock.files(self.lock.0.keys()).cloned().collect();
        kept.extend(override_files.iter().cloned());
        kept.extend(self.dev_files()?.into_keys());
        kept.extend(self.lock.0.keys().map(|alias| vendored_path(&name, alias)));
        kept.insert(gitignore_path(&name));
        let dir = vendor_dir(&name);
        let found = files::all_files(Path::new(&dir)).into_iter().map(|path| format!("{dir}/{path}"));
        Ok(found.filter(|path| !kept.contains(path)).collect())
    }

    /// Deletes every stray file, then each folder that this leaves empty.
    fn collect_garbage(&self, override_files: &BTreeSet<String>) -> Result<()> {
        let vendor = vendor_dir(&self.name()?);
        for path in self.strays(override_files)? {
            remove_file(&path)?;
            for folder in Path::new(&path).ancestors().skip(1).take_while(|dir| *dir != Path::new(&vendor)) {
                // This fails on a folder that still holds something, which then stays.
                if std::fs::remove_dir(folder).is_err() {
                    break;
                }
            }
        }
        Ok(())
    }

    /// The development files of the virtual modules that differ from what `install` writes.
    fn stale_dev_files(&self) -> Result<Vec<(String, &'static str, String)>> {
        let mut stale = Vec::new();
        for (path, (kind, content)) in self.dev_files()? {
            if files::read(Path::new(&path))?.as_deref() != Some(content.as_bytes()) {
                stale.push((path, kind, content));
            }
        }
        Ok(stale)
    }

    /// Writes the stale development files, and returns their kinds.
    fn write_dev_files(&self) -> Result<Vec<&'static str>> {
        let mut kinds = Vec::new();
        for (path, kind, content) in self.stale_dev_files()? {
            files::write(Path::new(&path), content.as_bytes())?;
            kinds.push(kind);
        }
        Ok(kinds)
    }

    /// The files of a dependency that an override affects.
    fn overridden_contents(
        &self,
        alias: &str,
        dependency: &Dependency,
        entry: Option<&LockEntry>,
    ) -> Result<Option<Contents>> {
        let built = match (self.replacement(&dependency.url()), entry) {
            (Some(replacement), _) => build_override(replacement, alias, &self.overrides)?,
            (None, Some(entry)) => build_commit(dependency, &entry.commit, alias, &self.overrides)?,
            (None, None) => return Ok(None),
        };
        Ok(Some(vendored_layout(&self.name()?, &built)))
    }

    /// Makes the rest of the project fit the changed manifest and lock. Returns the aliases
    /// that overrides rebuilt, and the kinds of the restored virtual modules.
    fn finish_change(&mut self) -> Result<(Vec<String>, Vec<&'static str>)> {
        let (mut written, mut aliases) = (BTreeSet::new(), Vec::new());
        for (alias, dependency) in self.manifest.all() {
            let entry = self.lock.0.get(&alias);
            if !self.is_affected_by_override(dependency, entry) {
                continue;
            }
            let Some(contents) = self.overridden_contents(&alias, dependency, entry)? else { continue };
            write_all(&contents)?;
            written.extend(contents.into_keys());
            aliases.push(alias);
        }
        self.collect_garbage(&written)?;
        self.save()?;
        Ok((aliases, self.write_dev_files()?))
    }

    /// Writes `built`, which is `dependency` at `reference`, and records it in the manifest and
    /// the lock. A file that the lock does not know was not vendored by `install`, so only
    /// `force` replaces it.
    fn add(
        &mut self,
        dependency: &Dependency,
        reference: Ref,
        section: Section,
        built: Built,
        force: bool,
    ) -> Result<(String, String)> {
        let name = self.name()?;
        let contents = vendored_layout(&name, &built);
        let alias = built.alias;
        let path = vendored_path(&name, &alias);
        if !force && !self.lock.0.contains_key(&alias) && Path::new(&path).exists() {
            bail!("{path} exists but is not in the lock; move it, pass --as, or pass --force");
        }
        write_all(&contents)?;
        // An alias is in one section only.
        self.manifest.remove(&alias);
        let recorded = Dependency { reference: Some(reference.name.clone()), ..dependency.clone() };
        self.manifest.section_mut(section).insert(alias.clone(), recorded);
        let entry = LockEntry::new(dependency, reference, built.commit, hashes(&contents), built.brings);
        self.lock.0.insert(alias.clone(), entry);
        Ok((alias, path))
    }

    /// Writes the locked commit again. The lock pins the source, so the rebuilt bytes may differ from
    /// the recorded hashes, which only witness the last build: a newer nvelope can emit other
    /// bytes from the same commit. `is_recorded` says whether the lock witnesses this one.
    fn restore(&mut self, built: &Built, is_recorded: bool) -> Result<()> {
        let contents = vendored_layout(&self.name()?, built);
        write_all(&contents)?;
        if let Some(entry) = self.lock.0.get_mut(&built.alias).filter(|_| is_recorded) {
            entry.files = Some(hashes(&contents));
            entry.built_with = crate::VERSION.to_string();
        }
        Ok(())
    }

    /// A fresh clone lacks the git-ignored dev dependencies until `install`.
    fn is_vendored(&self, alias: &str) -> Result<bool> {
        Ok(Path::new(&vendored_path(&self.name()?, alias)).exists())
    }
}

// ----------------------------------------------------------------------------
// Commands
// ----------------------------------------------------------------------------

pub struct InstallOptions {
    pub settings: Settings,
    /// Replaces the package name as the name of the vendored file.
    pub alias: Option<String>,
    pub force: bool,
    pub section: Section,
}

/// Vendors `spec`, i.e. `repo[@ref]`, and returns its alias and its file.
pub fn install(spec: &str, options: InstallOptions) -> Result<(String, String)> {
    let mut project = Project::load()?;
    let dependency = Dependency { settings: options.settings, ..Dependency::parse(spec) };
    let entry = options.alias.as_ref().and_then(|alias| project.lock.0.get(alias));
    let reference = resolve(&dependency, entry)?;
    let built = build_ref(&dependency, &reference, options.alias.as_deref(), &Overrides::new())?;
    let added = project.add(&dependency, reference, options.section, built, options.force)?;
    project.finish_change()?;
    Ok(added)
}

pub fn remove(alias: &str) -> Result<()> {
    let mut project = Project::load()?;
    if project.manifest.section_of(alias).is_none() {
        bail!("{alias} is not a dependency");
    }
    remove_file(&vendored_path(&project.name()?, alias))?;
    project.manifest.remove(alias);
    project.lock.0.remove(alias);
    project.finish_change()?;
    Ok(())
}

/// Overrides `alias` with `spec`, i.e. `repo[@ref]`, in `nvelope.local.json`, then syncs.
pub fn override_with(alias: &str, spec: &str) -> Result<Vec<String>> {
    let Some(section) = read_manifest(None)?.section_of(alias) else { bail!("{alias} is not a dependency") };
    let mut local = read_local_manifest(None)?;
    local.section_mut(section).insert(alias.to_string(), Dependency::parse(spec));
    write_local_manifest(&local)?;
    sync(SyncOptions::default())
}

/// Removes the override of `alias` from `nvelope.local.json`, then syncs.
pub fn remove_override(alias: &str) -> Result<Vec<String>> {
    let mut local = read_local_manifest(None)?;
    if local.section_of(alias).is_none() {
        bail!("{LOCAL_MANIFEST} does not override {alias}");
    }
    local.remove(alias);
    write_local_manifest(&local)?;
    sync(SyncOptions::default())
}

/// The aliases that the project in the working directory overrides.
pub fn overridden() -> Result<Vec<String>> {
    Ok(Project::load()?.overridden())
}

/// The files in the project's `vendor/` that the next `install` would delete. A tree with
/// neither a manifest nor a lock does not use nvelope, so its `vendor/` is its own.
pub fn strays() -> Result<Vec<String>> {
    if !Path::new(MANIFEST).exists() && !Path::new(LOCK).exists() {
        return Ok(Vec::new());
    }
    Project::load()?.strays(&BTreeSet::new())
}

/// Writes the development files of the virtual modules, and returns the kinds written. A
/// tree without a manifest gets none.
pub fn write_dev_files() -> Result<Vec<&'static str>> {
    if !Path::new(MANIFEST).exists() {
        return Ok(Vec::new());
    }
    Project::load()?.write_dev_files()
}

/// What is wrong with `vendor/` in the project in `root`, or nothing when it holds each file
/// that the lock records. A file keeps its path only as long as the commit of its dependency,
/// so this finds a copy that is older than the lock without a look into it.
pub fn install_problem(root: Option<&Path>) -> Result<Option<String>> {
    let project = Project::load_from(root)?;
    let all = project.manifest.all();
    if all.is_empty() {
        return Ok(None);
    }
    let name = module_name(&project.manifest, root)?;
    let exists = |path: &str| in_project(root, path).exists();
    let (mut missing, mut stale) = (Vec::new(), Vec::new());
    for (alias, dependency) in all {
        let entry = project.lock.0.get(&alias);
        let mut files = entry.and_then(|entry| entry.files.as_ref()).into_iter().flat_map(|files| files.keys());
        if !exists(&vendored_path(&name, &alias)) {
            missing.push(alias);
        } else if !project.is_affected_by_override(dependency, entry) && !files.all(|path| exists(path)) {
            stale.push(alias);
        }
    }
    let problems: Vec<String> = [("not installed", missing), ("older than the lock", stale)]
        .into_iter()
        .filter(|(_, aliases)| !aliases.is_empty())
        .map(|(problem, aliases)| format!("{problem}: {}", aliases.join(", ")))
        .collect();
    Ok((!problems.is_empty()).then(|| format!("{}; run `nvl install`", problems.join("; "))))
}

/// Fails when `vendor/` lacks a file that the project's code needs.
pub fn check_installed() -> Result<()> {
    match install_problem(None)? {
        Some(problem) => bail!("{problem}"),
        None => Ok(()),
    }
}

/// What `nvl publish` ships of `vendor/`.
pub struct Shipped {
    pub files: BTreeMap<String, Vec<u8>>,
    /// The aliases whose files come from an override in `nvelope.local.json`.
    pub overridden: Vec<String>,
}

/// The files of the runtime dependencies and of the virtual modules, whose `build` tells
/// `revision`. Fails when `vendor/` holds other files than the project asks for, because the
/// project was then tested with those.
pub fn shipped(revision: &git::Revision) -> Result<Shipped> {
    const STALE: &str = "vendor/ does not match nvelope.json and its lock; run `nvl install`";
    let project = Project::load()?;
    if project.is_conflicted {
        bail!("{LOCK} has merge conflicts; run `nvl install`");
    }
    if !plan_sync(&project)?.is_empty() {
        bail!("{STALE}");
    }
    let (mut files, mut overridden) = (BTreeMap::new(), Vec::new());
    for (alias, dependency) in &project.manifest.dependencies {
        let entry = project.lock.0.get(alias);
        if project.is_affected_by_override(dependency, entry) {
            let contents = project.overridden_contents(alias, dependency, entry)?.unwrap_or_default();
            for (path, content) in &contents {
                if files::read(Path::new(path))?.as_ref() != Some(content) {
                    bail!("{STALE}");
                }
            }
            files.extend(contents);
            overridden.push(alias.clone());
            continue;
        }
        for path in project.lock.files(std::iter::once(alias)) {
            files.extend(files::read(Path::new(path))?.map(|content| (path.clone(), content)));
        }
    }
    for (path, (kind, source)) in project.dev_files()? {
        let is_build = kind == "build";
        files.insert(path, if is_build { virtual_module::build_source_at(revision) } else { source.into_bytes() });
    }
    Ok(Shipped { files, overridden })
}

/// The settings of `nvl publish`, and the folder that it fills with `shipped`.
pub fn publish_settings() -> Result<(manifest::Publish, String)> {
    let project = Project::load()?;
    Ok((manifest::publish(&project.manifest.other, MANIFEST)?.unwrap_or_default(), vendor_dir(&project.name()?)))
}

fn short(commit: &str) -> &str {
    &commit[..commit.len().min(7)]
}

struct Move {
    from: String,
    to: String,
    reference: String,
}

/// Where `update` would move a dependency, or nothing when it is current or a rev. A tag
/// moves to the newest stable tag. A branch moves to its remote head, compared with the
/// locked commit.
fn newer(dependency: &Dependency, reference: &Ref, entry: Option<&LockEntry>) -> Result<Option<Move>> {
    let url = dependency.url();
    let moved = match reference.kind {
        RefKind::Rev => return Ok(None),
        RefKind::Branch => {
            let head = git::branch_head(&url, &reference.name)?;
            let commit = entry.map(|entry| &entry.commit);
            let from = commit.map_or("(unlocked)", |commit| short(commit)).to_string();
            let to = short(&head).to_string();
            (commit != Some(&head)).then(|| Move { from, to, reference: reference.name.clone() })
        }
        RefKind::Tag => {
            let newest = git::latest_tag(&url)?;
            (newest != reference.name)
                .then(|| Move { from: reference.name.clone(), to: newest.clone(), reference: newest })
        }
    };
    Ok(moved)
}

/// Moves each dependency, or only `alias`, and returns one line per change.
pub fn update(alias: Option<&str>) -> Result<Vec<String>> {
    let mut project = Project::load()?;
    if let Some(alias) = alias.filter(|alias| project.manifest.section_of(alias).is_none()) {
        bail!("{alias} is not a dependency");
    }
    let listed = SECTIONS.iter().flat_map(|section| {
        project.manifest.section(*section).iter().map(move |(name, dependency)| (*section, name, dependency))
    });
    let chosen: Vec<_> = listed
        .filter(|(_, name, _)| alias.is_none_or(|alias| alias == *name))
        .map(|(section, name, dependency)| (section, name.clone(), dependency.clone(), project.lock.0.get(name)))
        .collect();
    let found = in_parallel(&chosen, |(section, name, dependency, entry)| {
        let reference = resolve(dependency, *entry)?;
        let Some(moved) = newer(dependency, &reference, *entry)? else { return Ok(None) };
        let reference = Ref { kind: reference.kind, name: moved.reference.clone() };
        let built = build_ref(dependency, &reference, Some(name), &Overrides::new())?;
        Ok(Some((*section, dependency.clone(), reference, built, moved)))
    })?;
    let mut changes = Vec::new();
    for (section, dependency, reference, built, moved) in found.into_iter().flatten() {
        let (name, _) = project.add(&dependency, reference, section, built, false)?;
        changes.push(format!("updated {name} {} -> {}", moved.from, moved.to));
    }
    changes.sort();
    project.finish_change()?;
    Ok(changes)
}

/// Each dependency that `update` would move, and each rev.
pub fn outdated() -> Result<Vec<String>> {
    let project = Project::load()?;
    let all: Vec<_> = project.manifest.all().into_iter().collect();
    let lines = in_parallel(&all, |(alias, dependency)| {
        let entry = project.lock.0.get(alias);
        let reference = resolve(dependency, entry)?;
        if reference.kind == RefKind::Rev {
            return Ok(Some(format!("{alias} is pinned to {}", short(&reference.name))));
        }
        let moved = newer(dependency, &reference, entry)?;
        Ok(moved.map(|moved| format!("{alias} {} -> {}", moved.from, moved.to)))
    })?;
    Ok(lines.into_iter().flatten().collect())
}

/// Prints the dependencies below one alias path.
struct TreePrinter<'a> {
    project: &'a Project,
    /// By alias path, such as `inner/leaf`.
    nodes: BTreeMap<String, LockedDependency>,
    seen: BTreeSet<String>,
    lines: Vec<String>,
}

impl TreePrinter<'_> {
    fn print(&mut self, path: &str, indent: &str) -> Result<()> {
        let below = self.nodes.iter().filter_map(|(key, node)| Some((key.strip_prefix(path)?, node)));
        let level: Vec<(String, LockedDependency)> = below
            .filter(|(alias, _)| !alias.contains('/'))
            .map(|(alias, node)| (alias.to_string(), node.clone()))
            .collect();
        for (i, (alias, node)) in level.iter().enumerate() {
            let is_last = i + 1 == level.len();
            let is_new = self.seen.insert(format!("{}@{}", canonical_url(&node.source), node.commit));
            let labels = [
                (!is_new, " deduped"),
                (path.is_empty() && !self.project.is_vendored(alias)?, " (not installed)"),
                (self.project.replacement(&node.source).is_some(), " (local)"),
            ];
            let labels: String = labels.iter().filter(|(applies, _)| *applies).map(|(_, label)| *label).collect();
            let branch = if is_last { "└──" } else { "├──" };
            self.lines.push(format!("{indent}{branch} {alias}@{}{labels}", node.reference));
            if is_new {
                let indent = format!("{indent}{}", if is_last { "    " } else { "│   " });
                self.print(&format!("{path}{alias}/"), &indent)?;
            }
        }
        Ok(())
    }
}

/// The tree of vendored dependencies, read from the lock alone, one line per dependency. A
/// dependency whose files another one already holds is labeled `deduped`, and its children
/// are not repeated.
pub fn list() -> Result<Vec<String>> {
    let project = Project::load()?;
    let mut nodes = BTreeMap::new();
    for (alias, entry) in &project.lock.0 {
        let LockEntry { source, reference, commit, .. } = entry.clone();
        nodes.insert(alias.clone(), LockedDependency::new(source, reference, commit));
        let below = entry.dependencies.iter();
        nodes.extend(below.map(|(path, node)| (format!("{alias}/{path}"), node.clone())));
    }
    let lines = vec![project.name()?];
    let mut printer = TreePrinter { project: &project, nodes, seen: BTreeSet::new(), lines };
    printer.print("", "")?;
    Ok(printer.lines)
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Resolve,
    Restore,
    Remove,
}

impl Action {
    fn verb(self) -> &'static str {
        match self {
            Action::Resolve => "resolve",
            Action::Restore => "restore",
            Action::Remove => "remove",
        }
    }
}

/// Whether every vendored file still has its locked hash.
fn is_intact(files: &BTreeMap<String, String>) -> Result<bool> {
    for (path, hash) in files {
        if files::read(Path::new(path))?.map(|content| sha256(&content)).as_ref() != Some(hash) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// What each dependency needs, decided before anything changes, so a frozen run can report
/// the whole plan and leave every file as it was.
fn plan_sync(project: &Project) -> Result<Vec<(Action, String)>> {
    let mut plan = Vec::new();
    let all = project.manifest.all();
    for (alias, dependency) in &all {
        let entry = project.lock.0.get(alias);
        let Some(files) = entry.filter(|entry| is_locked(dependency, entry)).and_then(|entry| entry.files.as_ref())
        else {
            plan.push((Action::Resolve, alias.clone()));
            continue;
        };
        if !project.is_affected_by_override(dependency, entry) && !is_intact(files)? {
            plan.push((Action::Restore, alias.clone()));
        }
    }
    let unlisted = project.lock.0.keys().filter(|alias| !all.contains_key(*alias));
    plan.extend(unlisted.map(|alias| (Action::Remove, alias.clone())));
    Ok(plan)
}

/// Fails when a sync would change a file that git tracks. The files of a dev dependency are
/// git-ignored, so a fresh clone restores them. A file that it shares is also another
/// dependency's, which then fails the check. In a published project, git ignores all of
/// `vendor/`.
fn check_frozen(project: &Project, plan: &[(Action, String)]) -> Result<()> {
    let overridden = project.overridden();
    if !overridden.is_empty() {
        bail!("install --frozen: {LOCAL_MANIFEST} overrides {}", overridden.join(", "));
    }
    let mut would = Vec::new();
    if project.is_conflicted {
        would.push(format!("would rewrite {LOCK}, which has merge conflicts"));
    }
    let is_published = project.is_published()?;
    for (action, alias) in plan {
        let is_ignored = is_published || project.manifest.dev_dependencies.contains_key(alias);
        if *action != Action::Restore || !is_ignored {
            would.push(format!("would {} {alias}", action.verb()));
        }
    }
    if !is_published {
        would.extend(project.strays(&BTreeSet::new())?.iter().map(|path| format!("would delete {path}")));
        would.extend(project.stale_dev_files()?.iter().map(|(path, ..)| format!("would rewrite {path}")));
        let ignores = gitignore_path(&project.name()?);
        if files::read(Path::new(&ignores))?.as_deref() != Some(project.gitignore()?.as_bytes()) {
            would.push(format!("would rewrite {ignores}"));
        }
    }
    if !would.is_empty() {
        bail!("install --frozen: {}", would.join(", "));
    }
    Ok(())
}

/// The outputs of build scripts that git tracks or would add.
fn unignored_outputs() -> Result<impl Iterator<Item = String>> {
    let outputs = build::output_paths(Path::new("."))?;
    let ignored = git::ignored(&outputs);
    Ok(outputs.into_iter().filter(move |path| ignored.as_ref().is_some_and(|ignored| !ignored.contains(path))))
}

#[derive(Clone, Copy, Default)]
pub struct SyncOptions {
    /// Fail instead of changing a file that git tracks.
    pub is_frozen: bool,
    /// Overwrite a file that `install` did not create.
    pub force: bool,
}

/// What fetching gave for one step of a plan.
enum Fetched {
    /// The manifest no longer lists the dependency.
    Unlisted,
    Restored(Built),
    Resolved(Section, Dependency, Ref, Built),
}

/// Fetches what a step of a plan needs, and writes nothing.
fn fetch(project: &Project, action: Action, alias: &str) -> Result<Fetched> {
    let (Some(section), entry) = (project.manifest.section_of(alias), project.lock.0.get(alias)) else {
        return Ok(Fetched::Unlisted);
    };
    let (dependency, none) = (project.manifest.section(section)[alias].clone(), Overrides::new());
    Ok(match (action, entry) {
        // The commit, not the ref: a tag can move, and a branch does.
        (Action::Restore, Some(entry)) => {
            Fetched::Restored(build_commit(&dependency, &entry.commit, alias, &none)?)
        }
        (Action::Resolve, entry) => {
            let reference = resolve(&dependency, entry)?;
            let built = build_ref(&dependency, &reference, Some(alias), &none)?;
            Fetched::Resolved(section, dependency, reference, built)
        }
        _ => Fetched::Unlisted,
    })
}

/// Makes `vendor/` match the manifest, and uses the lock wherever it still applies. Returns
/// one line per change.
pub fn sync(options: SyncOptions) -> Result<Vec<String>> {
    let mut project = Project::load()?;
    let plan = plan_sync(&project)?;
    if options.is_frozen {
        check_frozen(&project, &plan)?;
    }
    let fetched = in_parallel(&plan, |(action, alias)| fetch(&project, *action, alias))?;
    let mut changes = Vec::new();
    for ((action, alias), fetched) in std::iter::zip(&plan, fetched) {
        match fetched {
            Fetched::Restored(built) => project.restore(&built, !options.is_frozen)?,
            Fetched::Resolved(section, dependency, reference, built) => {
                project.add(&dependency, reference, section, built, options.force)?;
            }
            Fetched::Unlisted => {
                remove_file(&vendored_path(&project.name()?, alias))?;
                project.lock.0.remove(alias);
            }
        }
        changes.push(format!("{}d {alias}", action.verb()));
    }

    let (built, restored) = project.finish_change()?;
    changes.extend(built.iter().map(|alias| format!("built {alias} from {LOCAL_MANIFEST}")));
    changes.extend(restored.iter().map(|kind| format!("restored virtual module {kind}")));
    changes.extend(build::run(Path::new("."), Path::new("."), options.is_frozen)?);
    let name = project.name()?;
    let dir = vendor_dir(&name);
    let (tracked, is_published) = (git::tracked_ignored(&dir).len(), project.is_published()?);
    if tracked > 0 {
        let add = if is_published { String::new() } else { format!(" && git add {dir}") };
        changes.push(format!(
            "git tracks {tracked} files that {} ignores; untrack them with: \
             git rm -r --cached --quiet {dir}{add}",
            gitignore_path(&name)
        ));
    }
    if is_published {
        changes.extend(unignored_outputs()?.map(|path| {
            format!(
                "nvl publish builds {path}, so git does not need it: add it to .gitignore, \
                 and untrack it with: git rm --cached {path}"
            )
        }));
    }
    Ok(changes)
}
