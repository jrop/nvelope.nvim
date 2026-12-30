//! Reads and writes `nvelope.json` and the files beside it. They come from the user, so a
//! problem names the file and the place in it, in the words of the types that the
//! reference documents, e.g. `nvelope.json: .dependencies.dep.repo: expected string, got nil`.
use crate::bundle::Settings;
use crate::check::{Code, Level, Levels};
use crate::git::RefKind;
use crate::{Error, Result, bail, files, literal, virtual_module};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;

pub type Object = Map<String, Value>;

// ----------------------------------------------------------------------------
// JSON
// ----------------------------------------------------------------------------

/// Drops every null, which stands for a value that is not there.
fn without_nulls(value: &mut Value) {
    match value {
        Value::Array(items) => {
            items.retain(|item| !item.is_null());
            items.iter_mut().for_each(without_nulls);
        }
        Value::Object(fields) => {
            fields.retain(|_, item| !item.is_null());
            fields.values_mut().for_each(without_nulls);
        }
        _ => {}
    }
}

/// `path` names the source in an error.
pub fn decode(content: &[u8], path: &str) -> Result<Value> {
    let mut value = serde_json::from_slice(content)
        .map_err(|error| Error(format!("{path} is not valid JSON: {error}")))?;
    without_nulls(&mut value);
    Ok(value)
}

/// Writes JSON with sorted keys, so a rewrite after a change of one entry gives a diff of
/// one line.
pub fn write_json(path: &Path, value: &Value) -> Result<()> {
    let text = serde_json::to_string_pretty(value).expect("a JSON value has only text keys");
    files::write(path, format!("{text}\n").as_bytes())
}

/// Collects what is wrong with a decoded file.
pub struct Checker {
    /// The path of each problem, such as `.list[1]`, and what is wrong there.
    problems: Vec<(String, String)>,
}

fn describe(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "nil".to_string(),
        Some(Value::String(text)) => String::from_utf8_lossy(&literal::quote(text.as_bytes())).into_owned(),
        Some(Value::Array(_) | Value::Object(_)) => "table".to_string(),
        Some(value) => value.to_string(),
    }
}

fn field(path: &str, key: &str) -> String {
    let is_name = literal::is_name(key.as_bytes());
    if is_name { format!("{path}.{key}") } else { format!("{path}[{}]", describe(Some(&json!(key)))) }
}

impl Checker {
    fn mismatch(&mut self, path: &str, expected: &str, value: Option<&Value>) {
        self.problems.push((path.to_string(), format!("expected {expected}, got {}", describe(value))));
    }

    /// The object at `path`. An empty list is an empty object, because Lua writes them
    /// alike.
    pub fn object(&mut self, value: Option<&Value>, path: &str, expected: &str) -> Object {
        match value {
            Some(Value::Object(fields)) => fields.clone(),
            Some(Value::Array(items)) if items.is_empty() => Object::new(),
            value => {
                self.mismatch(path, expected, value);
                Object::new()
            }
        }
    }

    fn string(&mut self, object: &Object, path: &str, key: &str) -> String {
        match object.get(key) {
            Some(Value::String(text)) => text.clone(),
            value => {
                self.mismatch(&field(path, key), "string", value);
                String::new()
            }
        }
    }

    fn text(&mut self, value: &Value, path: &str) -> String {
        if !value.is_string() {
            self.mismatch(path, "string", Some(value));
        }
        value.as_str().unwrap_or_default().to_string()
    }

    fn optional_string(&mut self, object: &Object, path: &str, key: &str) -> Option<String> {
        object.contains_key(key).then(|| self.string(object, path, key))
    }

    fn strings(&mut self, object: &Object, path: &str, key: &str) -> Option<Vec<String>> {
        let (value, path) = (object.get(key)?, field(path, key));
        let Value::Array(items) = value else {
            if value.as_object().is_none_or(|fields| !fields.is_empty()) {
                self.mismatch(&path, "string[]", Some(value));
            }
            return Some(Vec::new());
        };
        for (item, i) in items.iter().zip(1..) {
            if !item.is_string() {
                self.mismatch(&format!("{path}[{i}]"), "string", Some(item));
            }
        }
        Some(items.iter().filter_map(Value::as_str).map(str::to_string).collect())
    }

    /// Each field of a table whose keys the user chooses.
    fn map<T>(
        &mut self,
        value: Option<&Value>,
        path: &str,
        expected: &str,
        mut read: impl FnMut(&mut Checker, &Value, &str) -> T,
    ) -> BTreeMap<String, T> {
        let fields = self.object(value, path, expected);
        fields.iter().map(|(key, value)| (key.clone(), read(self, value, &field(path, key)))).collect()
    }

    /// Reports each field that is not in `known`: a misspelled setting would otherwise do
    /// nothing.
    fn exact(&mut self, object: &Object, path: &str, known: &[&str]) {
        for key in object.keys().filter(|key| !known.contains(&&***key)) {
            self.problems.push((field(path, key), "unexpected key".to_string()));
        }
    }

    fn settings(&mut self, object: &Object, path: &str) -> Settings {
        Settings {
            entry: self.optional_string(object, path, "entry"),
            root: self.optional_string(object, path, "root"),
            exclude: self.strings(object, path, "exclude"),
        }
    }
}

/// What `read` makes of a decoded file, when it finds no problem there.
pub fn checked<T>(what: &str, read: impl FnOnce(&mut Checker) -> T) -> Result<T> {
    let mut checker = Checker { problems: Vec::new() };
    let value = read(&mut checker);
    let mut problems = checker.problems;
    problems.sort_by(|a, b| a.0.cmp(&b.0));
    let line = |(path, message): &(String, String)| match &**path {
        "" => message.clone(),
        path => format!("{path}: {message}"),
    };
    match &problems[..] {
        [] => Ok(value),
        [problem] => bail!("{what}: {}", line(problem)),
        _ => {
            let lines: Vec<String> = problems.iter().map(|problem| format!("\n  {}", line(problem))).collect();
            bail!("{what}: {} problems:{}", problems.len(), lines.concat())
        }
    }
}

// ----------------------------------------------------------------------------
// Manifest
// ----------------------------------------------------------------------------

/// One entry of a manifest: `repo[@ref]`, or an object when it has build settings.
#[derive(Clone, Debug, Default)]
pub struct Dependency {
    /// As written: a git URL or `owner/repo`.
    pub repo: String,
    /// A tag, a branch, or a commit. Without one, the newest tag is chosen.
    pub reference: Option<String>,
    pub settings: Settings,
}

impl Dependency {
    /// Reads `repo[@ref]`. The ref is an `@` in the last path segment only, because an
    /// earlier `@` belongs to the location, such as `git@host:me/dep.nvim`.
    pub fn parse(spec: &str) -> Dependency {
        let segment = spec.rfind('/').map_or(0, |slash| slash + 1);
        let split = spec[segment..].rfind('@').map(|at| (segment + at, &spec[segment + at + 1..]));
        let (repo, reference) = match split.filter(|(_, reference)| !reference.is_empty()) {
            Some((end, reference)) => (&spec[..end], Some(reference.to_string())),
            None => (spec, None),
        };
        Dependency { repo: repo.to_string(), reference, settings: Settings::default() }
    }

    fn read(checker: &mut Checker, value: &Value, path: &str) -> Dependency {
        let object = match value {
            Value::String(spec) => return Dependency::parse(spec),
            Value::Object(object) => object,
            value => {
                checker.mismatch(path, "string|nvelope.deps.DependencyObject", Some(value));
                return Dependency::default();
            }
        };
        checker.exact(object, path, &["entry", "exclude", "ref", "repo", "root"]);
        Dependency {
            repo: checker.string(object, path, "repo"),
            reference: checker.optional_string(object, path, "ref"),
            settings: checker.settings(object, path),
        }
    }

    fn to_json(&self) -> Value {
        if self.settings == Settings::default() {
            let reference = self.reference.iter().map(|reference| format!("@{reference}"));
            return json!(format!("{}{}", self.repo, reference.collect::<String>()));
        }
        let mut value = json!({
            "repo": self.repo,
            "ref": self.reference,
            "entry": self.settings.entry,
            "root": self.settings.root,
            "exclude": self.settings.exclude,
        });
        without_nulls(&mut value);
        value
    }

    /// What git clones. `owner/repo` is short for its GitHub URL, and anything else is a
    /// location that git understands. A GitHub owner never starts with `.`, so
    /// `../dep.nvim` stays a path.
    pub fn url(&self) -> String {
        let is_part = |part: &str| {
            !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
        };
        match self.repo.split_once('/') {
            Some((owner, name)) if is_part(owner) && is_part(name) && !owner.starts_with('.') => {
                format!("https://github.com/{}", self.repo)
            }
            _ => self.repo.clone(),
        }
    }
}

pub type Dependencies = BTreeMap<String, Dependency>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Runtime,
    Dev,
}

impl Section {
    pub fn key(self) -> &'static str {
        match self {
            Section::Runtime => "dependencies",
            Section::Dev => "dev_dependencies",
        }
    }
}

pub const SECTIONS: [Section; 2] = [Section::Runtime, Section::Dev];

#[derive(Clone, Debug, Default)]
pub struct Manifest {
    pub name: Option<String>,
    pub dependencies: Dependencies,
    pub dev_dependencies: Dependencies,
    /// The other keys, which a rewrite keeps.
    pub other: Object,
}

impl Manifest {
    /// `what` names the file in an error.
    pub fn read(value: &Value, what: &str) -> Result<Manifest> {
        let empty = json!({});
        let manifest = checked(what, |checker| {
            let mut object = checker.object(Some(value), "", "nvelope.deps.Manifest");
            let mut section = |section: Section| {
                let expected = "table<string, string|nvelope.deps.DependencyObject>";
                let value = object.get(section.key()).unwrap_or(&empty);
                checker.map(Some(value), &format!(".{}", section.key()), expected, Dependency::read)
            };
            let (dependencies, dev_dependencies) = (section(Section::Runtime), section(Section::Dev));
            let name = checker.optional_string(&object, "", "name");
            object.retain(|key, _| key != "name" && SECTIONS.iter().all(|section| section.key() != key));
            Manifest { name, dependencies, dev_dependencies, other: object }
        })?;
        if manifest.dependencies.keys().any(|alias| manifest.dev_dependencies.contains_key(alias)) {
            bail!("{what}: An alias is listed in dependencies or dev_dependencies, not both");
        }
        Ok(manifest)
    }

    pub fn section(&self, section: Section) -> &Dependencies {
        match section {
            Section::Runtime => &self.dependencies,
            Section::Dev => &self.dev_dependencies,
        }
    }

    pub fn section_mut(&mut self, section: Section) -> &mut Dependencies {
        match section {
            Section::Runtime => &mut self.dependencies,
            Section::Dev => &mut self.dev_dependencies,
        }
    }

    /// The section that lists `alias`.
    pub fn section_of(&self, alias: &str) -> Option<Section> {
        SECTIONS.into_iter().find(|section| self.section(*section).contains_key(alias))
    }

    /// Both sections, because every command treats a dev dependency like any other. Only
    /// a build of the project tells them apart.
    pub fn all(&self) -> BTreeMap<String, &Dependency> {
        let entries = self.dependencies.iter().chain(&self.dev_dependencies);
        entries.map(|(alias, dependency)| (alias.clone(), dependency)).collect()
    }

    /// Removes `alias` from the section that lists it.
    pub fn remove(&mut self, alias: &str) {
        self.dependencies.remove(alias);
        self.dev_dependencies.remove(alias);
    }

    /// The sections as JSON. A section with nothing in it goes only where `keeps` says.
    pub fn sections_to_json(&self, keeps: impl Fn(Section) -> bool) -> Object {
        let mut object = Object::new();
        for section in SECTIONS {
            let entries = self.section(section);
            if !entries.is_empty() || keeps(section) {
                let entries = entries.iter().map(|(alias, entry)| (alias.clone(), entry.to_json()));
                object.insert(section.key().to_string(), Value::Object(entries.collect()));
            }
        }
        object
    }
}

/// Each shell command under `scripts` in a decoded manifest, by name. `what` names the place
/// in an error.
pub fn scripts(manifest: &Value, what: &str) -> Result<BTreeMap<String, String>> {
    let empty = json!({});
    let scripts = manifest.get("scripts").unwrap_or(&empty);
    checked(what, |checker| {
        checker.map(Some(scripts), "", "nvelope.scripts.Scripts", Checker::text)
    })
}

/// The names under `libs`: the libraries of the hosts that a project runs in.
pub fn libs(manifest: &Value, what: &str) -> Result<Vec<String>> {
    checked(what, |checker| {
        let object = checker.object(Some(manifest), "", "nvelope.deps.Manifest");
        checker.strings(&object, "", "libs").unwrap_or_default()
    })
}

/// The levels under `diagnostics`, by code.
pub fn diagnostics(manifest: &Value, what: &str) -> Result<Levels> {
    let empty = json!({});
    let value = manifest.get("diagnostics").unwrap_or(&empty);
    checked(what, |checker| {
        const PATH: &str = ".diagnostics";
        let object = checker.object(Some(value), PATH, "table<string, string>");
        checker.exact(&object, PATH, &Code::ALL.iter().map(|code| code.name()).collect::<Vec<_>>());
        let mut levels = Levels::default();
        for code in Code::ALL {
            let Some(value) = object.get(code.name()) else { continue };
            let path = field(PATH, code.name());
            if code.is_fixed() {
                let message = "this level is fixed, because nothing else in the file was checked";
                checker.problems.push((path, message.to_string()));
                continue;
            }
            match Level::ALL.into_iter().find(|level| value == level.name()) {
                Some(level) => {
                    levels.0.insert(*code, level);
                }
                None => {
                    let expected = Level::ALL.map(|level| format!("{:?}", level.name())).join(" or ");
                    checker.mismatch(&path, &expected, Some(value));
                }
            }
        }
        levels
    })
}

/// The kinds of the virtual modules under `virtual`, which the project uses.
pub fn virtual_modules(manifest: &Object, what: &str) -> Result<Vec<&'static str>> {
    checked(what, |checker| {
        let listed = checker.strings(manifest, "", "virtual").unwrap_or_default();
        let mut kinds = Vec::new();
        for (name, i) in listed.iter().zip(1..) {
            match virtual_module::KINDS.into_iter().find(|kind| kind == name) {
                Some(kind) => kinds.push(kind),
                None => {
                    let expected = virtual_module::KINDS.map(|kind| format!("{kind:?}")).join(" or ");
                    checker.mismatch(&format!(".virtual[{i}]"), &expected, Some(&json!(name)));
                }
            }
        }
        kinds
    })
}

/// How `nvl publish` makes what the users of the project get.
pub struct Publish {
    /// The branch of the newest release, which plugin managers read.
    pub line: String,
    /// Globs of files that stay out of it.
    pub exclude: Vec<String>,
}

/// The settings under `publish`. A project with this key keeps out of git what `nvl` makes.
pub fn publish(manifest: &Object, what: &str) -> Result<Option<Publish>> {
    let Some(value) = manifest.get("publish") else { return Ok(None) };
    checked(what, |checker| {
        let object = checker.object(Some(value), ".publish", "nvelope.Publish");
        checker.exact(&object, ".publish", &["exclude", "line"]);
        Some(Publish {
            line: checker.optional_string(&object, ".publish", "line").unwrap_or(Publish::default().line),
            exclude: checker.strings(&object, ".publish", "exclude").unwrap_or_default(),
        })
    })
}

impl Default for Publish {
    fn default() -> Publish {
        Publish { line: "main".to_string(), exclude: Vec::new() }
    }
}

/// What a library says about its host that no type can say.
#[derive(Default)]
pub struct Lib {
    /// Folders with more Lua sources of the host. `${NAME}` stands for a variable of the
    /// environment.
    pub sources: Vec<String>,
    /// The fields that the host calls, by the end of the path of their file.
    pub called: BTreeMap<String, Vec<String>>,
    /// The folder that only an application has, and no library.
    pub application: Option<String>,
}

/// The settings under `lib` in the manifest of a library.
pub fn lib(manifest: &Value, what: &str) -> Result<Lib> {
    let Some(value) = manifest.get("lib") else { return Ok(Lib::default()) };
    checked(what, |checker| {
        let object = checker.object(Some(value), ".lib", "nvelope.Lib");
        checker.exact(&object, ".lib", &["application", "called", "sources"]);
        let empty = json!({});
        let called = object.get("called").unwrap_or(&empty);
        let called = checker.object(Some(called), ".lib.called", "table<string, string[]>");
        let read = |path: &String| (path.clone(), checker.strings(&called, ".lib.called", path).unwrap_or_default());
        Lib {
            called: called.keys().map(read).collect(),
            sources: checker.strings(&object, ".lib", "sources").unwrap_or_default(),
            application: checker.optional_string(&object, ".lib", "application"),
        }
    })
}

// ----------------------------------------------------------------------------
// Lock
// ----------------------------------------------------------------------------

/// How the files of a dependency are stored: one per module.
const FS: &str = "fs";

/// A dependency that a vendored dependency brings with it.
#[derive(Clone, Debug, Serialize)]
pub struct LockedDependency {
    pub source: String,
    #[serde(rename = "ref")]
    pub reference: String,
    pub commit: String,
    /// In the locks of some older releases, and kept, so an install changes no line that it
    /// has no reason to change.
    #[serde(skip_serializing_if = "Option::is_none")]
    storage: Option<&'static str>,
}

impl LockedDependency {
    pub fn new(source: String, reference: String, commit: String) -> LockedDependency {
        LockedDependency { source, reference, commit, storage: None }
    }

    fn read(checker: &mut Checker, value: &Value, path: &str) -> LockedDependency {
        let object = checker.object(Some(value), path, "nvelope.deps.LockedDependency");
        checker.exact(&object, path, &["commit", "ref", "source", "storage"]);
        LockedDependency {
            storage: checker.storage(&object, path),
            source: checker.string(&object, path, "source"),
            reference: checker.string(&object, path, "ref"),
            commit: checker.string(&object, path, "commit"),
        }
    }
}

/// What one dependency resolved to. The program writes the lock, so an unknown key means
/// that the file was edited or comes from another version.
#[derive(Clone, Debug, Serialize)]
pub struct LockEntry {
    pub source: String,
    #[serde(rename = "ref")]
    pub reference: String,
    pub kind: RefKind,
    pub commit: String,
    pub built_with: String,
    /// "fs" in a new entry, because nvl 0.7 and older read an entry without it as one bundle.
    #[serde(skip_serializing_if = "Option::is_none")]
    storage: Option<&'static str>,
    /// The hash of that one bundle.
    #[serde(skip_serializing_if = "Option::is_none")]
    sha256: Option<String>,
    /// Each vendored file, relative to the project, and its sha256. An entry of a release
    /// that vendored each dependency as one bundle has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<BTreeMap<String, String>>,
    /// What this one brings with it, by alias path below it, such as `inner/leaf`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub dependencies: BTreeMap<String, LockedDependency>,
    #[serde(skip_serializing_if = "Option::is_none")]
    entry: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    root: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exclude: Option<Vec<String>>,
}

const LOCK_ENTRY_KEYS: &[&str] = &[
    "built_with", "commit", "dependencies", "entry", "exclude", "files", "kind", "ref", "root", "sha256",
    "source", "storage",
];

impl LockEntry {
    pub fn new(
        dependency: &Dependency,
        reference: crate::git::Ref,
        commit: String,
        files: BTreeMap<String, String>,
        dependencies: BTreeMap<String, LockedDependency>,
    ) -> LockEntry {
        let Settings { entry, root, exclude } = dependency.settings.clone();
        LockEntry {
            source: dependency.url(),
            reference: reference.name,
            kind: reference.kind,
            commit,
            built_with: crate::VERSION.to_string(),
            storage: Some(FS),
            sha256: None,
            files: Some(files),
            dependencies,
            entry,
            root,
            exclude,
        }
    }

    pub fn settings(&self) -> Settings {
        Settings { entry: self.entry.clone(), root: self.root.clone(), exclude: self.exclude.clone() }
    }

    fn read(checker: &mut Checker, value: &Value, path: &str) -> LockEntry {
        let object = &checker.object(Some(value), path, "nvelope.deps.LockEntry");
        checker.exact(object, path, LOCK_ENTRY_KEYS);
        let files = object.contains_key("files").then(|| {
            checker.map(object.get("files"), &field(path, "files"), "table<string, string>", Checker::text)
        });
        let empty = json!({});
        let dependencies = checker.map(
            Some(object.get("dependencies").unwrap_or(&empty)),
            &field(path, "dependencies"),
            "table<string, nvelope.deps.LockedDependency>",
            LockedDependency::read,
        );
        let settings = checker.settings(object, path);
        LockEntry {
            source: checker.string(object, path, "source"),
            reference: checker.string(object, path, "ref"),
            kind: checker.kind(object, path),
            commit: checker.string(object, path, "commit"),
            built_with: checker.string(object, path, "built_with"),
            storage: checker.storage(object, path),
            sha256: checker.optional_string(object, path, "sha256"),
            files,
            dependencies,
            entry: settings.entry,
            root: settings.root,
            exclude: settings.exclude,
        }
    }
}

impl Checker {
    fn storage(&mut self, object: &Object, path: &str) -> Option<&'static str> {
        let value = object.get("storage")?;
        if value != FS {
            self.mismatch(&field(path, "storage"), "'fs'", Some(value));
        }
        Some(FS)
    }

    fn kind(&mut self, object: &Object, path: &str) -> RefKind {
        match object.get("kind").and_then(Value::as_str) {
            Some("tag") => RefKind::Tag,
            Some("branch") => RefKind::Branch,
            Some("rev") => RefKind::Rev,
            _ => {
                self.mismatch(&field(path, "kind"), "'tag'|'branch'|'rev'", object.get("kind"));
                RefKind::Rev
            }
        }
    }
}

const LOCK_VERSION: u32 = 1;

/// What every dependency resolved to, by alias.
#[derive(Clone, Debug, Default)]
pub struct Lock(pub BTreeMap<String, LockEntry>);

impl Lock {
    /// Reads a lock, whose version is checked, so a lock in a format that this release
    /// does not know is rejected rather than misread. `what` names the file in an error.
    pub fn read(content: &[u8], what: &str) -> Result<Lock> {
        let (value, empty) = (decode(content, what)?, json!({}));
        checked(what, |checker| {
            let object = checker.object(Some(&value), "", "nvelope.deps.Lock");
            let version = object.get("lock_version");
            if version.and_then(Value::as_f64) != Some(f64::from(LOCK_VERSION)) {
                checker.mismatch(".lock_version", &LOCK_VERSION.to_string(), version);
            }
            let entries = object.get("dependencies").unwrap_or(&empty);
            let expected = "table<string, nvelope.deps.LockEntry>";
            Lock(checker.map(Some(entries), ".dependencies", expected, LockEntry::read))
        })
    }

    pub fn to_json(&self) -> Value {
        json!({ "lock_version": LOCK_VERSION, "dependencies": self.0 })
    }

    /// The files that the dependencies `aliases` hold, relative to the project.
    pub fn files<'a>(&'a self, aliases: impl Iterator<Item = &'a String>) -> impl Iterator<Item = &'a String> {
        let entries = aliases.filter_map(|alias| self.0.get(alias));
        entries.filter_map(|entry| entry.files.as_ref()).flat_map(BTreeMap::keys)
    }
}
