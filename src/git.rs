//! Every dependency operation is a git command, so any host that git can reach works
//! the same way, with the user's own credentials and no API token.
use crate::{Result, bail, files};
use serde::Serialize;
use std::ffi::OsStr;
use std::collections::HashSet;
use std::fs::File;
use std::path::Path;
use std::process::{Command, Output};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RefKind {
    Tag,
    Branch,
    Rev,
}

/// What names one version of a repository.
#[derive(Clone, Debug)]
pub struct Ref {
    pub kind: RefKind,
    pub name: String,
}

/// The location that git is given for `url`. The manifest and the lock keep a path
/// relative to the project, such as `../dep.nvim`, as written, so it holds on any
/// machine with the same folder layout. A checkout runs git in a temporary folder, so
/// git gets the absolute path.
fn location(url: &str) -> Result<String> {
    if !url.starts_with("./") && !url.starts_with("../") {
        return Ok(url.to_string());
    }
    files::absolute(Path::new(url))
}

fn git(arguments: &[impl AsRef<OsStr>]) -> std::io::Result<Output> {
    Command::new("git").args(arguments).stdin(std::process::Stdio::null()).output()
}

fn trimmed(text: &[u8]) -> String {
    String::from_utf8_lossy(text).trim().to_string()
}

/// The output of a git command that must succeed. `what` names the operation in an
/// error.
fn run(arguments: &[&str], what: &str) -> Result<String> {
    match git(arguments) {
        Ok(output) if output.status.success() => Ok(trimmed(&output.stdout)),
        Ok(output) => bail!("{what}: {}", trimmed(&output.stderr)),
        Err(error) => bail!("{what}: cannot run git: {error}"),
    }
}

/// The output of a git command, or nothing when it fails.
fn read(dir: &Path, arguments: &[&str]) -> Option<String> {
    let command = [OsStr::new("-C"), dir.as_os_str()].into_iter().chain(arguments.iter().map(OsStr::new));
    let output = git(&command.collect::<Vec<_>>()).ok()?;
    output.status.success().then(|| trimmed(&output.stdout))
}

/// One part of the name of a pre-release. A number comes before a text.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Identifier {
    Number(u64),
    Text(String),
}

/// The version that a tag names. The fields are in the order that decides which one is newer.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub numbers: [u64; 3],
    /// A pre-release comes before the release with its numbers.
    pub is_stable: bool,
    pre_release: Vec<Identifier>,
}

impl Version {
    /// Reads a tag named exactly `vX.Y.Z` or `X.Y.Z`, or a pre-release such as `v1.0.0-beta.1`.
    pub fn parse(tag: &str) -> Option<Version> {
        let tag = tag.strip_prefix('v').unwrap_or(tag);
        let tag = tag.split_once('+').map_or(tag, |(version, _)| version);
        let (numbers, pre_release) = tag.split_once('-').map_or((tag, None), |(numbers, pre)| (numbers, Some(pre)));
        let numbers: Vec<u64> = numbers.split('.').map(|part| part.parse().ok()).collect::<Option<_>>()?;
        let text = |text: &str| Identifier::Text(text.to_string());
        let identifier = |part: &str| part.parse().map_or_else(|_| text(part), Identifier::Number);
        Some(Version {
            numbers: numbers.try_into().ok()?,
            is_stable: pre_release.is_none(),
            pre_release: pre_release.into_iter().flat_map(|pre| pre.split('.')).map(identifier).collect(),
        })
    }

    fn stable(tag: &str) -> Option<Version> {
        Version::parse(tag).filter(|version| version.is_stable)
    }
}

/// The newest tag that names a version. Tags compare as versions, so `v0.10.0` beats
/// `v0.2.0`. A pre-release is skipped, and so is any other name that holds a version,
/// such as `artifact-v1.0.0`.
pub fn latest_tag(url: &str) -> Result<String> {
    let arguments = ["ls-remote", "--tags", "--refs", &location(url)?];
    let output = run(&arguments, &format!("cannot list tags of {url}"))?;
    let tags = output.lines().filter_map(|line| line.split_once("refs/tags/").map(|(_, tag)| tag));
    let newest = tags.filter_map(|tag| Version::stable(tag).map(|version| (version, tag))).reduce(|best, tag| {
        if tag.0 > best.0 { tag } else { best }
    });
    match newest {
        Some((_, tag)) => Ok(tag.to_string()),
        None => bail!("no stable version tag in {url}"),
    }
}

/// The commit that a branch is at.
pub fn branch_head(url: &str, branch: &str) -> Result<String> {
    let arguments = ["ls-remote", &location(url)?, &format!("refs/heads/{branch}")];
    let output = run(&arguments, &format!("cannot read branch {branch} of {url}"))?;
    match output.split_whitespace().next() {
        Some(commit) => Ok(commit.to_string()),
        None => bail!("branch {branch} not found in {url}"),
    }
}

/// What `name` is. A full commit SHA (40 or 64 hex digits) is a rev without asking the
/// remote. Otherwise a tag wins over a branch of the same name, as it does in git.
pub fn ref_kind(url: &str, name: &str) -> Result<RefKind> {
    if matches!(name.len(), 40 | 64) && name.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Ok(RefKind::Rev);
    }
    let (tag, branch) = (format!("refs/tags/{name}"), format!("refs/heads/{name}"));
    let arguments = ["ls-remote", &location(url)?, &tag, &branch];
    let output = run(&arguments, &format!("cannot list refs of {url}"))?;
    let has = |name: &str| output.lines().any(|line| line.split('\t').nth(1) == Some(name));
    if has(&tag) {
        return Ok(RefKind::Tag);
    }
    if !has(&branch) {
        bail!("{name} is neither a tag nor a branch of {url}");
    }
    Ok(RefKind::Branch)
}

/// Makes the working directory a git repository, unless git is missing or the
/// directory already belongs to a work tree. A project inside another repository (a
/// monorepo, or a dotfiles checkout) is that repository's to track.
pub fn init_repository() -> Result<()> {
    let Ok(output) = git(&["rev-parse", "--is-inside-work-tree"]) else { return Ok(()) };
    if !output.status.success() {
        run(&["init", "-q"], "cannot create a git repository")?;
    }
    Ok(())
}

/// Checks out `reference` of `url` into `dir`, and returns the commit. A tag or branch
/// is fetched by its full name at depth 1, because `clone --branch` picks the branch
/// when a tag shares its name. A rev may be any commit, so it needs the full history.
pub fn checkout(url: &str, reference: &Ref, dir: &Path) -> Result<String> {
    let (dir, name) = (&*dir.to_string_lossy(), &*reference.name);
    let from = &location(url)?;
    if reference.kind == RefKind::Rev {
        run(&["clone", "-q", "--no-checkout", from, dir], &format!("cannot clone {url}"))?;
        run(&["-C", dir, "checkout", "-q", name], &format!("cannot check out {name} in {url}"))?;
    } else {
        let folder = if reference.kind == RefKind::Tag { "tags" } else { "heads" };
        let full = &format!("refs/{folder}/{name}");
        run(&["init", "-q", dir], &format!("cannot create {dir}"))?;
        let fetch = ["-C", dir, "fetch", "-q", "--depth", "1", from, full];
        run(&fetch, &format!("cannot fetch {full} from {url}"))?;
        let checkout = ["-C", dir, "checkout", "-q", "FETCH_HEAD"];
        run(&checkout, &format!("cannot check out {full} from {url}"))?;
    }
    let commit = run(&["-C", dir, "rev-parse", "HEAD"], "cannot read the checked-out commit")?;
    if reference.kind == RefKind::Tag {
        // A shallow fetch leaves no local tag for `git describe` to find.
        run(&["-C", dir, "tag", name], &format!("cannot tag {name} in {dir}"))?;
    }
    Ok(commit)
}

pub struct Revision {
    pub version: String,
    pub commit: String,
}

/// The version and commit of the checkout that contains `dir`, or nothing when `dir`
/// is outside a git repository.
pub fn revision(dir: &Path) -> Option<Revision> {
    let commit = read(dir, &["rev-parse", "HEAD"])?;
    let version = read(dir, &["describe", "--tags", "--always", "--dirty"]);
    // `nvl publish` puts the version on what it makes, and `src/<version>` on its source.
    let version = version.map(|version| version.strip_prefix("src/").unwrap_or(&version).to_string());
    Some(Revision { version: version.unwrap_or_else(|| commit[..7].to_string()), commit })
}

/// The files under `dir` that git tracks although a `.gitignore` ignores them. Outside
/// a repository there are none.
pub fn tracked_ignored(dir: &str) -> Vec<String> {
    let arguments = ["ls-files", "--cached", "--ignored", "--exclude-standard", "--", dir];
    let output = read(Path::new("."), &arguments).unwrap_or_default();
    output.lines().map(str::to_string).collect()
}

/// Those of `paths` that git ignores and does not track, or nothing outside a repository.
pub fn ignored(paths: &[String]) -> Option<HashSet<String>> {
    read(Path::new("."), &["rev-parse", "--is-inside-work-tree"])?;
    if paths.is_empty() {
        return Some(HashSet::new());
    }
    let arguments: Vec<&str> = ["-c", "core.quotePath=false", "check-ignore", "--"]
        .into_iter()
        .chain(paths.iter().map(|path| &**path))
        .collect();
    // It fails when git ignores none of them.
    let output = read(Path::new("."), &arguments).unwrap_or_default();
    Some(output.lines().map(str::to_string).collect())
}

// ----------------------------------------------------------------------------
// The repository of the working directory
// ----------------------------------------------------------------------------

/// The output of a git command, or nothing when it fails or prints nothing.
pub fn ask(arguments: &[&str]) -> Option<String> {
    read(Path::new("."), arguments).filter(|output| !output.is_empty())
}

/// The output of a git command that must succeed.
pub fn tell(arguments: &[&str]) -> Result<String> {
    run(arguments, &format!("git {} failed", arguments[0]))
}

/// The same, with the text of the file `input` as its stdin. `index` replaces the index of the
/// repository.
pub fn feed(arguments: &[&str], input: &Path, index: &Path) -> Result<String> {
    let what = format!("git {} failed", arguments[0]);
    let output = File::open(input)
        .and_then(|input| Command::new("git").args(arguments).stdin(input).env("GIT_INDEX_FILE", index).output());
    match output {
        Ok(output) if output.status.success() => Ok(trimmed(&output.stdout)),
        Ok(output) => bail!("{what}: {}", trimmed(&output.stderr)),
        Err(error) => bail!("{what}: {error}"),
    }
}
