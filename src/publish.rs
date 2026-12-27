//! `nvl publish`: commits what the users of the project get, on a line.
//!
//! The source of a project is on one branch, such as `src`. What its users get is on others:
//! plain Lua 5.1, with the dependencies and the outputs of the build scripts. Each of those
//! branches is a line, such as `main` for the newest release and `v0.2` for fixes of an old
//! one. A commit of a line holds everything, so a line never needs a merge. Nothing here
//! changes a file or the branch of the working directory, and nothing is pushed.
use crate::git::{self, Revision, Version, ask, feed, tell};
use crate::glob::Glob;
use crate::manifest::Publish;
use crate::{Error, Result, bail, build, deps, files, in_parallel, process, scripts, transform};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::process::Command;

/// The part of a commit's message that names the commit it was made from.
const SOURCE: &str = "Source";

pub struct Options {
    /// The tag of the release. Without one, the commit gets no tag.
    pub version: Option<String>,
    pub line: Option<String>,
    pub is_dry_run: bool,
    /// Skip the question and the editor.
    pub is_confirmed: bool,
}

fn say(text: &str) {
    // A reader such as `head` may stop early, which is not an error of this program.
    let _ = write!(std::io::stdout(), "{text}").and_then(|()| std::io::stdout().flush());
}

fn short(commit: &str) -> &str {
    &commit[..commit.len().min(7)]
}

// ----------------------------------------------------------------------------
// Where the release goes
// ----------------------------------------------------------------------------

struct Line {
    name: String,
    /// The commit of the local branch.
    local: Option<String>,
    /// The commit that the release follows, and its name for a person.
    parent: Option<(String, String)>,
    is_new: bool,
}

fn commit_of(reference: &str) -> Option<String> {
    ask(&["rev-parse", "--verify", "--quiet", &format!("{reference}^{{commit}}")])
}

/// The remote that the line belongs to: its own, or else that of the current branch.
fn remote_of(line: &str) -> String {
    let configured = |branch: &str| ask(&["config", &format!("branch.{branch}.remote")]);
    let current = || configured(&ask(&["symbolic-ref", "--short", "--quiet", "HEAD"])?);
    // `.` stands for this repository.
    configured(line).or_else(current).filter(|remote| remote != ".").unwrap_or_else(|| "origin".to_string())
}

fn is_ancestor(older: &str, newer: &str) -> bool {
    ask(&["merge-base", older, newer]).as_deref() == Some(older)
}

/// The newest known commit of a line. A clone has a branch of its remote until someone needs
/// a local one.
fn tip(line: &str) -> Result<Option<String>> {
    let remote = format!("{}/{line}", remote_of(line));
    let local = commit_of(&format!("refs/heads/{line}"));
    let Some((ours, theirs)) = local.clone().zip(commit_of(&format!("refs/remotes/{remote}"))) else {
        return Ok(local.or_else(|| commit_of(&format!("refs/remotes/{remote}"))));
    };
    if is_ancestor(&ours, &theirs) {
        return Ok(Some(theirs));
    }
    if !is_ancestor(&theirs, &ours) {
        bail!("{line} and {remote} each have commits that the other lacks; make them agree first");
    }
    Ok(Some(ours))
}

/// Each tag that names a version, the oldest first.
fn versions(arguments: &[&str]) -> Vec<(Version, String)> {
    let tags = ask(&[&["tag", "--list"], arguments].concat()).unwrap_or_default();
    let mut versions: Vec<_> = tags.lines().filter_map(|tag| Some((Version::parse(tag)?, tag.to_string()))).collect();
    versions.sort();
    versions
}

impl Line {
    /// The newest version goes to the line `main`. An older one, i.e. a fix, goes to the line of
    /// its first two numbers, which starts at the release before it.
    fn choose(options: &Options, main: &str) -> Result<Line> {
        let tags = versions(&[]);
        let version = options.version.as_deref().map(|text| match Version::parse(text) {
            Some(version) => Ok((version, text)),
            None => Err(Error(format!("{text} is not a version, such as v0.1.0 or v1.0.0-beta.1"))),
        });
        let version = version.transpose()?;
        if let Some((version, text)) = &version {
            if let Some((_, tag)) = tags.iter().find(|(other, _)| other == version) {
                bail!("{tag} exists already");
            }
            if commit_of(&format!("refs/tags/src/{text}")).is_some() {
                bail!("the tag src/{text} exists already");
            }
        }
        // A pre-release is no release that a line can start at.
        let stable: Vec<_> = tags.into_iter().filter(|(version, _)| version.is_stable).collect();
        let is_newest = version.as_ref().is_none_or(|(version, _)| stable.iter().all(|(other, _)| other < version));
        let name = match (&options.line, &version) {
            (Some(line), _) => line.clone(),
            (None, None) => bail!("missing version (for example: nvl publish v0.1.0), or --line for a preview"),
            (None, Some((version, text))) if !version.is_stable => {
                bail!("{text} is a pre-release, so name its line (for example: nvl publish {text} --line next)")
            }
            (None, Some(_)) if is_newest => main.to_string(),
            (None, Some((version, _))) => format!("v{}.{}", version.numbers[0], version.numbers[1]),
        };

        let branch = format!("refs/heads/{name}");
        if let Some(folder) = ask(&["for-each-ref", "--format=%(worktreepath)", &branch]) {
            bail!(
                "{name} is checked out in {folder}, and nvl publish writes that branch itself; \
                 keep your source on another one (for example: git switch -c src)"
            );
        }
        let local = commit_of(&branch);
        if let Some(tip) = tip(&name)? {
            if let Some(((version, text), (newest, tag))) = version.as_ref().zip(versions(&["--merged", &tip]).pop())
                && newest > *version
            {
                bail!("{text} is older than {tag}, which {name} already has; name another line with --line");
            }
            let tag = ask(&["describe", "--tags", "--exact-match", &tip]).unwrap_or_else(|| short(&tip).to_string());
            return Ok(Line { name, local, parent: Some((tip, tag)), is_new: false });
        }
        let older = stable.into_iter().rfind(|(other, _)| version.as_ref().is_none_or(|(version, _)| other < version));
        let release = older.and_then(|(_, tag)| Some((commit_of(&format!("refs/tags/{tag}"))?, tag)));
        let newest = if is_newest { tip(main)?.map(|commit| (commit, main.to_string())) } else { None };
        if name == main && release.is_some() {
            bail!(
                "there are releases, but no branch {main}; name the branch that users install in nvelope.json, \
                 for example: \"publish\": {{ \"line\": \"master\" }}"
            );
        }
        Ok(Line { name, local, parent: newest.or(release), is_new: true })
    }

    fn describe(&self) -> String {
        match (&self.parent, self.is_new) {
            (Some((_, from)), true) => format!("{} (new, from {from})", self.name),
            (Some((_, before)), false) => format!("{} (after {before})", self.name),
            (None, _) => format!("{} (new)", self.name),
        }
    }
}

// ----------------------------------------------------------------------------
// What the release holds
// ----------------------------------------------------------------------------

struct File {
    /// The mode that git gives the file, such as `100755` for an executable one.
    mode: String,
    content: Vec<u8>,
}

const PLAIN: &str = "100644";
const LINK: &str = "120000";
const SUBMODULE: &str = "160000";

/// The files that git tracks, as they are in the working directory.
fn tracked() -> Result<BTreeMap<String, File>> {
    let mut found = BTreeMap::new();
    for entry in tell(&["ls-files", "--stage", "-z"])?.split('\0').filter(|entry| !entry.is_empty()) {
        let (about, path) = entry.split_once('\t').expect("git puts a tab before the path");
        let (mode, stage) = (about.split(' ').next().unwrap_or(PLAIN), about.rsplit(' ').next());
        if stage != Some("0") {
            bail!("{path} has merge conflicts; resolve them first");
        }
        if mode == SUBMODULE {
            continue;
        }
        let link = std::fs::read_link(path).ok().filter(|_| mode == LINK);
        let content = match link {
            Some(target) => Some(target.to_string_lossy().replace('\\', "/").into_bytes()),
            None => files::read(Path::new(path))?,
        };
        if let Some(content) = content {
            found.insert(path.to_string(), File { mode: mode.to_string(), content });
        }
    }
    Ok(found)
}

/// What only the project's own development uses.
fn is_for_development(path: &str) -> bool {
    path.starts_with("spec/") || path.ends_with(".build.lua") || path.split('/').any(|part| part.starts_with('.'))
}

struct Release {
    files: BTreeMap<String, File>,
    overridden: Vec<String>,
    /// Files that git does not know yet, which may be missing in the release.
    untracked: Vec<String>,
}

impl Release {
    fn collect(revision: &Revision, settings: &Publish, vendor: &str) -> Result<Release> {
        let invalid = |text: &String, message| Error(format!("invalid glob {text:?}: {message}"));
        let glob = |text: &String| Glob::new(text).map_err(|Error(message)| invalid(text, message));
        let exclude = settings.exclude.iter().map(glob).collect::<Result<Vec<_>>>()?;
        let ships = |path: &str| !is_for_development(path) && !exclude.iter().any(|glob| glob.matches(path));

        let mut files = tracked()?;
        for (path, content) in build::outputs(Path::new("."), Path::new("."))? {
            let script = path.strip_suffix(".lua").map(|module| format!("{module}.build.lua"));
            if script.is_some_and(|script| files.contains_key(&script)) {
                files.insert(path, File { mode: PLAIN.to_string(), content });
            }
        }
        files.retain(|path, _| !path.starts_with(&format!("{vendor}/")) && ships(path));
        let shipped = deps::shipped(revision)?;
        let plain = |(path, content)| (path, File { mode: PLAIN.to_string(), content });
        files.extend(shipped.files.into_iter().map(plain));

        let others = ["-c", "core.quotePath=false", "ls-files", "--others", "--exclude-standard"];
        let untracked = ask(&others).unwrap_or_default();
        let untracked = untracked.lines().filter(|path| ships(path) && !files.contains_key(*path));
        let untracked = untracked.filter(|path| !path.starts_with(vendor)).map(str::to_string).collect();

        let paths: Vec<String> = files.keys().filter(|path| path.ends_with(".lua")).cloned().collect();
        let lowered = in_parallel(&paths, |path| match &files[path] {
            File { mode, .. } if mode == LINK => Ok(None),
            File { content, .. } => transform::lowered(content, path).map(|tree| Some(tree.source)),
        })?;
        for (path, content) in paths.iter().zip(lowered) {
            if let Some((file, content)) = files.get_mut(path).zip(content) {
                file.content = content;
            }
        }
        Ok(Release { files, overridden: shipped.overridden, untracked })
    }

    /// Stores the files in the repository, and returns the name of the tree that holds them.
    /// `folder` is for temporary files.
    fn tree(&self, folder: &Path) -> Result<String> {
        let (index, input) = (folder.join("index"), folder.join("input"));
        let mut paths = Vec::new();
        for (file, i) in self.files.values().zip(1..) {
            let path = folder.join(format!("file-{i}"));
            files::write(&path, &file.content)?;
            paths.push(format!("{}\n", files::absolute(&path)?));
        }
        files::write(&input, paths.concat().as_bytes())?;
        let hashes = feed(&["hash-object", "-w", "--stdin-paths"], &input, &index)?;
        let entry = |((path, file), hash): ((&String, &File), &str)| format!("{} {hash}\t{path}\0", file.mode);
        let entries: String = self.files.iter().zip(hashes.lines()).map(entry).collect();
        files::write(&input, entries.as_bytes())?;
        feed(&["update-index", "--add", "-z", "--index-info"], &input, &index)?;
        feed(&["write-tree"], &input, &index)
    }
}

// ----------------------------------------------------------------------------
// The message
// ----------------------------------------------------------------------------

/// The subject of each commit of the source since the one that `parent` was made from.
fn changes_since(parent: &str) -> Vec<String> {
    let format = format!("--format=%(trailers:key={SOURCE},valueonly)");
    let source = ask(&["log", "-1", &format, parent]);
    // The first release after a branch of source has no source but itself.
    let source = source.as_deref().and_then(|source| source.split(' ').next()).unwrap_or(parent);
    let log = ask(&["log", "--no-merges", "--format=- %s", &format!("{source}..HEAD")]).unwrap_or_default();
    log.lines().map(str::to_string).collect()
}

/// The message as the user leaves it in their editor, without the lines that start with `#`.
fn edited(draft: &str, folder: &Path) -> Result<String> {
    // Editors know a message by the name of its file.
    let path = folder.join("COMMIT_EDITMSG");
    files::write(&path, draft.as_bytes())?;
    let editor = tell(&["var", "GIT_EDITOR"])?;
    let mut shell = Command::new(scripts::shell());
    let status = process::run(shell.args(["-c", &format!("{editor} \"$@\""), &editor]).arg(&path))?;
    if status != 0 {
        bail!("the editor failed, so nothing is published");
    }
    let text = files::read(&path)?.unwrap_or_default();
    let text = String::from_utf8_lossy(&text).into_owned();
    Ok(text.lines().filter(|line| !line.starts_with('#')).collect::<Vec<_>>().join("\n").trim().to_string())
}

fn is_yes(question: &str) -> Result<bool> {
    say(question);
    let mut answer = String::new();
    let size = std::io::stdin().read_line(&mut answer).map_err(|error| Error(format!("cannot read stdin: {error}")))?;
    if size == 0 {
        say("\n");
        bail!("nobody answered; pass --yes to publish without the question");
    }
    Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
}

// ----------------------------------------------------------------------------
// The command
// ----------------------------------------------------------------------------

fn counted(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

/// What a commit of a line is made of.
struct Commit<'a> {
    line: &'a Line,
    version: Option<&'a str>,
    tree: &'a str,
    message: &'a str,
    /// The commit of the source.
    head: &'a str,
}

impl Commit<'_> {
    /// Makes the commit, moves the line to it, and tags it and its source. `folder` is for
    /// temporary files.
    fn make(&self, folder: &Path) -> Result<String> {
        let input = files::absolute(&folder.join("message"))?;
        files::write(Path::new(&input), self.message.as_bytes())?;
        let mut arguments = vec!["commit-tree", self.tree, "-F", &input];
        arguments.extend(self.line.parent.iter().flat_map(|(parent, _)| ["-p", parent]));
        if ask(&["config", "--type=bool", "commit.gpgSign"]).as_deref() == Some("true") {
            arguments.push("-S");
        }
        let commit = tell(&arguments)?;

        let branch = format!("refs/heads/{}", self.line.name);
        let mut references = match &self.line.local {
            Some(local) => format!("update {branch} {commit} {local}\n"),
            None => format!("create {branch} {commit}\n"),
        };
        if let Some(version) = self.version {
            let head = self.head;
            references += &format!("create refs/tags/{version} {commit}\ncreate refs/tags/src/{version} {head}\n");
        }
        files::write(Path::new(&input), references.as_bytes())?;
        // Git changes all of them, or none.
        feed(&["update-ref", "-m", "nvl publish", "--stdin"], Path::new(&input), &folder.join("index"))?;
        Ok(commit)
    }
}

/// Commits the release, and returns what to tell the user.
pub fn run(options: &Options) -> Result<Vec<String>> {
    if !Path::new("nvelope.json").exists() {
        bail!("nvl publish needs an nvelope.json, which `nvl init` writes");
    }
    let Some(head) = commit_of("HEAD") else { bail!("commit the source first: there is no commit to publish from") };
    let (settings, vendor) = deps::publish_settings()?;
    let line = Line::choose(options, &settings.line)?;
    let here = git::revision(Path::new(".")).map(|revision| revision.version);
    let version = options.version.clone().or(here).unwrap_or_else(|| short(&head).to_string());
    let release = Release::collect(&Revision { version, commit: head.clone() }, &settings, &vendor)?;
    let folder = files::TemporaryFolder::new()?;
    let tree = release.tree(&folder.0)?;

    let parent = line.parent.as_ref().map(|(commit, _)| &**commit);
    let difference = match parent {
        Some(parent) => ask(&["diff", "--shortstat", parent, &tree]),
        None => Some(counted(release.files.len(), "file")),
    };
    if difference.is_none() && options.version.is_none() {
        bail!("{} already holds this, so there is nothing to publish", line.name);
    }
    let uncommitted = match ask(&["diff", "--name-only", "HEAD"]) {
        Some(paths) => format!(" with uncommitted changes in {}", counted(paths.lines().count(), "file")),
        None => String::new(),
    };
    let overridden = release.overridden.join(", ");
    let mut plan = vec![
        ("line", line.describe()),
        ("source", format!("{}{uncommitted}", short(&head))),
        ("changes", difference.unwrap_or_else(|| "none".to_string())),
    ];
    if !overridden.is_empty() {
        plan.push(("warning", format!("nvelope.local.json overrides {overridden}, and those files ship")));
    }
    if !release.untracked.is_empty() {
        let untracked = release.untracked.join(", ");
        plan.push(("warning", format!("git does not track these, so they do not ship: {untracked}")));
    }
    let plan: String = plan.iter().map(|(label, text)| format!("  {label:<9}{text}\n")).collect();
    say(&plan);
    if options.is_dry_run {
        return Ok(vec!["nothing is published, because this is a dry run".to_string()]);
    }
    if !options.is_confirmed && !is_yes("Publish? [y/N] ")? {
        return Ok(vec!["nothing is published".to_string()]);
    }

    let title = options.version.as_ref().unwrap_or(&line.name);
    let changes = parent.map(changes_since).unwrap_or_default().join("\n");
    let mut message = format!("{title}\n\n{changes}").trim().to_string();
    if !options.is_confirmed {
        let notes: String = plan.lines().map(|line| format!("# {line}\n")).collect();
        message = edited(&format!("{message}\n\n# An empty message stops the release.\n#\n{notes}"), &folder.0)?;
    }
    if message.is_empty() {
        return Ok(vec!["nothing is published, because the message is empty".to_string()]);
    }
    message += &format!("\n\n{SOURCE}: {head}{uncommitted}\n");
    if !overridden.is_empty() {
        message += &format!("Overridden: {overridden}\n");
    }

    let version = options.version.as_deref();
    let commit = Commit { line: &line, version, tree: &tree, message: &message, head: &head }.make(&folder.0)?;
    let (made, tags) = match version {
        Some(version) => (format!("{version} on {}", line.name), format!(" {version} src/{version}")),
        None => (line.name.clone(), String::new()),
    };
    Ok(vec![
        format!("published {made} in this repository, as {}", short(&commit)),
        format!("send it with: git push {} {}{tags}", remote_of(&line.name), line.name),
    ])
}
