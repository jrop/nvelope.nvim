//! The `nvl` command line.
use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{Args, Parser, Subcommand};
use nvelope::bundle::{self, DEFAULT_ROOT, Settings};
use nvelope::manifest::Section;
use nvelope::scaffold::Releases;
use nvelope::{Error, RELEASE, Result, VERSION, bail, build, check, deps, fmt, interpreter, lsp, nvim, publish, scaffold, scripts, self_update, test};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::num::{NonZeroU64, NonZeroUsize};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

/// With the allocator of musl, which the static Linux build would use, a check takes about
/// half as long again.
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[derive(Parser)]
#[command(
    name = "nvl",
    override_usage = "nvl <command> [options]",
    after_help = "Run `nvl <command> --help` for a command's options.",
    subcommand_value_name = "command",
    disable_help_subcommand = true,
    args_override_self = true
)]
struct Cli {
    /// Run as if started in <dir>
    #[arg(short = 'C', value_name = "dir")]
    dir: Option<PathBuf>,

    /// Print the nvelope and Neovim versions
    #[arg(short = 'V', long)]
    version: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    Init(Init),
    Build(Build),
    Bundle(Bundle),
    Publish(Publish),
    Install(Install),
    Remove(Remove),
    Link(Link),
    Unlink(Unlink),
    Update(Update),
    Outdated(Outdated),
    Ls(Ls),
    Fmt(Fmt),
    Check(Check),
    #[cfg(debug_assertions)]
    Log(Log),
    Test(Test),
    Lsp(Lsp),
    Nvim(Nvim),
    Run(Run),
    Skill(Skill),
    SelfUpdate(SelfUpdate),
    #[command(name = build::COMMAND, hide = true)]
    RunBuildScript(RunBuildScript),
    #[command(name = interpreter::COMMAND, hide = true)]
    RunLua(RunLua),
}

/// What a command prints to stdout and stderr, and the exit status.
struct Output {
    text: Vec<u8>,
    stderr: Vec<u8>,
    status: u8,
}

impl Output {
    fn status(status: u8) -> Output {
        Output { text: Vec::new(), stderr: Vec::new(), status }
    }
}

impl From<String> for Output {
    fn from(line: String) -> Output {
        Output { text: (line + "\n").into_bytes(), stderr: Vec::new(), status: 0 }
    }
}

impl From<Vec<String>> for Output {
    fn from(lines: Vec<String>) -> Output {
        lines.join("\n").into()
    }
}

/// The changes to dependencies, one line each.
fn report(changes: Vec<String>) -> Output {
    if changes.is_empty() { "dependencies are up to date".to_string().into() } else { changes.into() }
}

/// The argument `name`, which clap leaves optional so that the error can show an example.
fn required<T>(value: Option<T>, name: &str, example: &str) -> Result<T> {
    value.ok_or_else(|| Error(format!("missing {name} (for example: nvl {example})")))
}

/// Scaffold a project in the current directory
///
/// Scaffolds a project named <name> in the current directory. In a repository without
/// commits, or without one, it puts you on the branch src, from which `nvl publish`
/// releases to the branch that people install.
#[derive(Args)]
#[command(override_usage = "nvl init [<name>]", verbatim_doc_comment)]
struct Init {
    #[arg(hide = true)]
    name: Option<String>,
}

impl Init {
    fn run(self) -> Result<Output> {
        let scaffold::Initialized { name, kept, releases } = scaffold::init(self.name)?;
        if RELEASE.is_none() {
            eprintln!("nvl: warning: pinned unreleased nvelope {VERSION} in mise.toml");
        }
        let mut lines = vec![format!("initialized {name}")];
        lines.extend(kept.iter().map(|path| format!("kept {path}")));
        lines.extend(releases.as_ref().map(about_releases));
        Ok(lines.into())
    }
}

/// What the author of a new project has to know before the first push.
fn about_releases(releases: &Releases) -> String {
    match releases {
        Releases::Ready { line } => format!(
            "
You write on the branch src. nvl publish writes plain Lua to {line},
the branch that people install.

To make the first release:
  git add . && git commit -m 'First version'
  nvl publish v0.1.0

Push {line} before src. On GitHub, the first branch that you push becomes the
default one, and plugin managers install that:
  git push origin {line} v0.1.0 src/v0.1.0
  git push -u origin src"
        ),
        Releases::Off { line } => format!(
            "
nvl publish is off, because this repository has commits, and people may install {line}.
Until you turn it on, commit the files that nvl writes to vendor/.

To write on a branch of your own, and give people plain Lua on {line}:
  1. git switch -c src
  2. Add \"publish\": {} to nvelope.json.
  3. nvl install
  4. Commit, and make a release: nvl publish v0.1.0",
            scaffold::publish_settings(line)
        ),
    }
}

/// Run the build scripts (*.build.lua)
///
/// Runs every build script, a file named <module>.build.lua, and writes its
/// result to <module>.lua beside it. A string result is Lua source, and a table
/// result is data, written as `return <table>`. Commit the outputs, so that a plain
/// `git clone` has them.
#[derive(Args)]
#[command(override_usage = "nvl build [options]", verbatim_doc_comment)]
struct Build {
    /// Fail when an output is stale, and write nothing
    #[arg(long)]
    check: bool,
}

impl Build {
    fn run(self) -> Result<Output> {
        let mut lines = Vec::new();
        if self.check {
            let stale = build::check(Path::new("."))?;
            if !stale.is_empty() {
                bail!("{}", stale.join("\nnvl: "));
            }
        } else {
            lines = build::run(Path::new("."), Path::new("."), false)?;
            lines.extend(deps::write_dev_files()?.iter().map(|kind| format!("wrote virtual module {kind}")));
        }
        if lines.is_empty() {
            lines.push("build outputs are up to date".to_string());
        }
        Ok(lines.into())
    }
}

/// Bundle a source tree into one Lua file
///
/// The bundle returns the module <entry>, like `require '<entry>'` would. With
/// no <entry>, it returns a registry of lazy loaders, one per module.
#[derive(Args)]
#[command(
    override_usage = "nvl bundle [<entry>] [options]",
    after_help = "Examples:
  nvl bundle myplugin
  nvl bundle myplugin --exclude '**/_test/**'
  nvl bundle myplugin --define 'vim.g.myplugin_env=\"production\"'",
    verbatim_doc_comment
)]
struct Bundle {
    #[arg(hide = true)]
    entry: Option<String>,

    /// Source root to scan (default: lua)
    #[arg(long, value_name = "dir")]
    root: Option<String>,

    /// Output bundle (default: dist/<entry>.lua, or dist/<package>.lua for a registry)
    #[arg(long, value_name = "file")]
    out: Option<String>,

    /// Skip paths matching <glob> (repeatable)
    #[arg(long, value_name = "glob")]
    exclude: Vec<String>,

    /// Make an executable (needs <entry>)
    #[arg(long)]
    bin: bool,

    /// Replace each read of the global name or dotted path <k> with the Lua expression <v>
    /// (repeatable)
    #[arg(long, value_name = "k>=<v")]
    define: Vec<String>,

    /// Bundle even with local overrides or stray files in vendor/
    #[arg(long)]
    force: bool,
}

/// Splits each `key=value` at its first `=`, because a value is Lua code and can contain `=`.
fn parse_defines(specs: &[String]) -> Result<BTreeMap<String, String>> {
    let mut define = BTreeMap::new();
    for spec in specs {
        let Some((key, value)) = spec.split_once('=') else {
            bail!("--define needs <key>=<value>, got \"{spec}\"");
        };
        if define.insert(key.to_string(), value.to_string()).is_some() {
            bail!("--define {key} is given twice");
        }
    }
    Ok(define)
}

/// Fails when `vendor/` does not match the lock, because the bundle would then ship code that
/// no dependency accounts for.
fn check_vendored() -> Result<()> {
    let overridden = deps::overridden()?;
    if !overridden.is_empty() {
        bail!(
            "nvelope.local.json overrides {}; run `nvl unlink <alias>` for each before you bundle, or pass --force",
            overridden.join(", ")
        );
    }
    let strays = deps::strays()?;
    if !strays.is_empty() {
        bail!(
            "vendor/ holds files the lock does not record; run `nvl install` to delete them, or pass --force: {}",
            strays.join(", ")
        );
    }
    Ok(())
}

impl Bundle {
    fn run(self) -> Result<Output> {
        if !self.force {
            check_vendored()?;
        }
        let root = self.root.unwrap_or_else(|| DEFAULT_ROOT.to_string());
        // The working directory is the project, so a release leaves out the same dev
        // dependencies that a consumer's vendored copy does.
        let mut exclude = deps::dev_excludes(&root)?;
        exclude.extend(self.exclude);
        let shape = self.entry.as_ref().map_or("registry".to_string(), |entry| format!("returns {entry}"));
        let package = deps::manifest_name(&root)?;
        let bundled = bundle::bundle(&bundle::Options {
            settings: Settings { entry: self.entry, root: Some(root), exclude: Some(exclude) },
            out: self.out,
            is_script: self.bin,
            define: parse_defines(&self.define)?,
            package,
        })?;
        Ok(format!("bundled {} modules into {} ({shape})", bundled.modules, bundled.out).into())
    }
}

/// Commit what users get, as plain Lua, on another branch
///
/// Builds what the users of the project get from the files that git tracks, as they are
/// now, and commits it to a line, i.e. a branch that holds only such commits:
///   - each Lua file as Lua 5.1, which every Neovim loads
///   - the outputs of the build scripts, and the files that `install` vendors
///   - no spec/, *.build.lua, hidden files, or dev dependencies, and nothing that
///     "publish": { "exclude": [<glob>] } in nvelope.json names
///
/// The newest <version> goes to the line main, or to the one that
/// "publish": { "line": "master" } names. An older one, such as v0.2.14 after v0.3.0,
/// goes to the line v0.2, which starts at the release before it. The commit gets the
/// tag <version>, and its source gets the tag src/<version>.
///
/// It shows the plan, asks, and opens your editor on the message. It changes no file
/// and does not switch branches. It does not push: it prints the command that does.
#[derive(Args)]
#[command(
    override_usage = "nvl publish [<version>] [options]",
    after_help = "Examples:
  nvl publish v0.3.0
  nvl publish v0.3.0 --dry-run
  nvl publish v1.0.0-beta.1 --line next
  nvl publish --line next",
    verbatim_doc_comment
)]
struct Publish {
    #[arg(hide = true)]
    version: Option<String>,

    /// Commit to this branch. A pre-release needs it, and so does a preview without a
    /// <version>, which gets no tag
    #[arg(long, value_name = "branch")]
    line: Option<String>,

    /// Show the plan, and publish nothing
    #[arg(long)]
    dry_run: bool,

    /// Skip the question and the editor
    #[arg(short, long)]
    yes: bool,
}

impl Publish {
    fn run(self) -> Result<Output> {
        let Publish { version, line, dry_run: is_dry_run, yes: is_confirmed } = self;
        publish::run(&publish::Options { version, line, is_dry_run, is_confirmed }).map(Output::from)
    }
}

/// Vendor a dependency, or sync lua/<name>/vendor/
///
/// With no <spec>, install makes lua/<name>/vendor/ match nvelope.json,
/// reusing nvelope.lock.json wherever it still applies.
///
/// A <spec> is a git repository with an optional ref, built from source:
///   owner/repo[@<ref>]              Shorthand for https://github.com/owner/repo
///   ../path[@<ref>], ./path[@<ref>] A folder relative to the project
///   <git url>[@<ref>]               Any URL or path that git can clone
/// A <ref> is a tag, a branch, or a full commit SHA; a tag wins over a branch of
/// the same name. Without one, the newest stable tag (vX.Y.Z or X.Y.Z) is used.
///
/// <entry>, --root, and --exclude mean what they mean for `nvl bundle`, and
/// nvelope.json records them.
///
/// A dependency is written as one file per module under
/// lua/<name>/vendor/<repository>/, shared by every dependency that holds it.
#[derive(Args)]
#[command(
    override_usage = "nvl install [<spec> [<entry>]] [options]",
    after_help = "Examples:
  nvl install jrop/args.nvim@v0.1.0 args
  nvl install https://codeberg.org/me/dep.nvim@main
  nvl install --frozen",
    verbatim_doc_comment
)]
struct Install {
    #[arg(hide = true)]
    spec: Option<String>,

    #[arg(hide = true)]
    entry: Option<String>,

    /// Source root in the repository (default: lua)
    #[arg(long, value_name = "dir")]
    root: Option<String>,

    /// Skip paths matching <glob> (repeatable)
    #[arg(long, value_name = "glob")]
    exclude: Option<Vec<String>>,

    /// Vendor as lua/<name>/vendor/<alias>.lua (default: the package of <entry>, or the
    /// repository's one package)
    #[arg(long = "as", value_name = "alias")]
    alias: Option<String>,

    /// Overwrite a vendored file that install did not create
    #[arg(long)]
    force: bool,

    /// With no <spec>, fail instead of changing a file git tracks; git-ignored dev
    /// dependencies are still restored
    #[arg(long)]
    frozen: bool,

    /// Record it under dev_dependencies: it is vendored the same way, but no build of this
    /// project includes it
    #[arg(long)]
    dev: bool,
}

impl Install {
    fn run(self) -> Result<Output> {
        let Some(spec) = self.spec else {
            return deps::sync(deps::SyncOptions { is_frozen: self.frozen, force: self.force }).map(report);
        };
        let options = deps::InstallOptions {
            settings: Settings { entry: self.entry, root: self.root, exclude: self.exclude },
            alias: self.alias,
            force: self.force,
            section: if self.dev { Section::Dev } else { Section::Runtime },
        };
        let (alias, path) = deps::install(&spec, options)?;
        Ok(format!("installed {alias} into {path}").into())
    }
}

/// Delete a vendored dependency
///
/// Deletes lua/<name>/vendor/<alias>.lua and its manifest and lock entries.
#[derive(Args)]
#[command(override_usage = "nvl remove <alias>", verbatim_doc_comment)]
struct Remove {
    #[arg(hide = true)]
    alias: Option<String>,
}

impl Remove {
    fn run(self) -> Result<Output> {
        let alias = required(self.alias, "alias", "remove args")?;
        deps::remove(&alias)?;
        Ok(format!("removed {alias}").into())
    }
}

/// Override a dependency in nvelope.local.json
///
/// Overrides <alias> with <spec> in nvelope.local.json, then syncs
/// lua/<name>/vendor/ as `install` does. A path without a ref, such as
/// ../guard.nvim, vendors the folder as it is, without a commit.
#[derive(Args)]
#[command(override_usage = "nvl link <alias> <spec>", verbatim_doc_comment)]
struct Link {
    #[arg(hide = true)]
    alias: Option<String>,

    #[arg(hide = true)]
    spec: Option<String>,
}

impl Link {
    fn run(self) -> Result<Output> {
        let given = self.alias.zip(self.spec);
        let (alias, spec) = required(given, "alias or spec", "link guard ../guard.nvim")?;
        deps::override_with(&alias, &spec).map(report)
    }
}

/// Remove an override from nvelope.local.json
///
/// Removes the override of <alias> from nvelope.local.json, and deletes the file
/// when it overrides nothing else. Then syncs lua/<name>/vendor/ as `install`
/// does, which restores the locked files.
#[derive(Args)]
#[command(override_usage = "nvl unlink <alias>", verbatim_doc_comment)]
struct Unlink {
    #[arg(hide = true)]
    alias: Option<String>,
}

impl Unlink {
    fn run(self) -> Result<Output> {
        deps::remove_override(&required(self.alias, "alias", "unlink guard")?).map(report)
    }
}

/// Move dependencies to newer tags or branch heads
///
/// Moves every tagged dependency, or only <alias>, to its newest stable tag, and
/// each branch to its head. Tags are rewritten in nvelope.json; a rev stays.
#[derive(Args)]
#[command(override_usage = "nvl update [<alias>]", verbatim_doc_comment)]
struct Update {
    #[arg(hide = true)]
    alias: Option<String>,
}

/// List dependencies that update would move
///
/// Lists each dependency that `update` would move, and each pinned rev. Nothing
/// is changed.
#[derive(Args)]
#[command(override_usage = "nvl outdated", verbatim_doc_comment)]
struct Outdated {}

/// Print the tree of vendored dependencies
///
/// Prints the tree of vendored dependencies, read from the lock, including the
/// dependencies each one vendors. A dependency stored as fs whose files another
/// fs dependency already holds is labeled deduped, and one whose vendored file
/// is missing, as a dev dependency is in a fresh clone, is labeled (not
/// installed). Nothing is changed.
#[derive(Args)]
#[command(override_usage = "nvl ls", verbatim_doc_comment)]
struct Ls {}

/// Format the project's own Lua
///
/// Formats every Lua file of the project, except lua/<name>/vendor/, dist/, hidden
/// folders, and the outputs of build scripts. The style has no settings: 100
/// columns, 2 spaces, single quotes, and no parentheses around a call's only
/// string or table. A table that starts on a line of its own stays open. A
/// `-- stylua: ignore` comment leaves the statement below it alone. Exits 1 when a
/// file has a syntax error, and leaves that file as it is.
///
/// With `-`, formats stdin to stdout, for an editor.
#[derive(Args)]
#[command(override_usage = "nvl fmt [options]\n       nvl fmt -", verbatim_doc_comment)]
struct Fmt {
    #[arg(hide = true)]
    target: Option<String>,

    /// List the files that would change, write nothing, and exit 1 when there are any
    #[arg(long)]
    check: bool,
}

impl Fmt {
    fn run(self) -> Result<Output> {
        let Some(target) = self.target else {
            let report = fmt::run(Path::new("."), self.check)?;
            return Ok(Output {
                text: report.text,
                stderr: Vec::new(),
                status: u8::from(!report.ok),
            });
        };
        if target != "-" {
            bail!("unexpected argument {target}");
        }
        if self.check {
            bail!("--check does not work with -");
        }
        let mut source = Vec::new();
        std::io::stdin()
            .read_to_end(&mut source)
            .map_err(|error| Error(format!("cannot read stdin: {error}")))?;
        Ok(Output { text: fmt::stdin(source)?, stderr: Vec::new(), status: 0 })
    }
}

/// Check the types and the style of the project's own Lua
///
/// Checks every Lua file of the project, except lua/<name>/vendor/, dist/, and
/// hidden folders.
///
/// It also reads the syntax of each `lua` block in the project's Markdown files. A
/// block that starts with "```lua check" is checked like a file of its own, where
/// `-- expect: <code>` names a finding that its line must have. A block that starts
/// with "```lua nocheck" is skipped.
///
/// It checks the types against the LuaCATS annotations, more strictly than
/// emmylua_check: a list item or a table value may be nil until the code tests it,
/// and each parameter needs a type.
///
/// It also reports syntax errors, goto statements and labels, an else after
/// branches that all return, an if that wraps a whole function body, blocks nested
/// more than 4 deep, locals that are never read, globals that are not LuaJIT's or
/// `vim`, and types in annotations that nothing declares. In a project without a
/// plugin/ folder, it also reports fixed names in lua/ that vendored copies would
/// share: globals written through `_G`, augroups, and namespaces.
///
/// It warns when the output of a build script is stale, and --fix writes it.
///
/// Each finding is a line `<file>:<line>:<column>: <severity>: <code>: <message>`,
/// and `--- @diagnostic` comments turn off findings by their code. A warning is
/// about code that works but needs a cleanup, and any other finding is an error.
/// "diagnostics" in nvelope.json gives a code another level: "error", "warning",
/// or "off". The output has color in a terminal. Exits 1 when it finds an error.
#[derive(Args)]
#[command(override_usage = "nvl check [options]", verbatim_doc_comment)]
struct Check {
    /// Fix what needs no judgment, format the changed files, and list what is left
    #[arg(long)]
    fix: bool,

    /// Exit 1 for a warning too
    #[arg(long)]
    fail_on_warnings: bool,
}

impl Check {
    fn run(self) -> Result<Output> {
        let warn = |problem| eprintln!("nvl: warning: {problem}");
        deps::install_problem(None)?.into_iter().for_each(warn);
        let outcome = check::run(Path::new("."), self.fix)?;
        outcome.stale.into_iter().for_each(warn);
        let fails = outcome.errors > 0 || self.fail_on_warnings && outcome.warnings > 0;
        Ok(Output {
            text: outcome.text.into_bytes(),
            stderr: (outcome.summary + "\n").into_bytes(),
            status: u8::from(fails),
        })
    }
}

/// Print how check reads one file (only in a debug build)
///
/// Prints each statement in the order in which the checker reaches it, and what the
/// checker finds out there: types, facts, and type parameters. The checker runs a file
/// twice, a loop once or twice, and a function also in trials with other types.
#[cfg(debug_assertions)]
#[derive(Args)]
#[command(override_usage = "nvl log <file>", verbatim_doc_comment)]
struct Log {
    #[arg(hide = true)]
    file: Option<PathBuf>,
}

#[cfg(debug_assertions)]
impl Log {
    fn run(self) -> Result<Output> {
        let file = required(self.file, "file", "log lua/myplugin/init.lua")?;
        check::log(Path::new("."), &file)?;
        Ok(Output::status(0))
    }
}

/// Show what check finds in an editor
///
/// Runs a language server on stdin and stdout. It shows what `nvl check` finds when
/// it starts and while you type. After each save, it runs the build scripts.
#[derive(Args)]
#[command(override_usage = "nvl lsp", verbatim_doc_comment)]
struct Lsp {}

/// Install and run Neovim releases
///
/// Installs Neovim releases for testing a plugin. A version is exact, such as
/// 0.11.7, or nightly. Each is downloaded from Neovim's GitHub releases, checked
/// against its published sha256, and kept in $XDG_CACHE_HOME/nvelope/nvim
/// (~/.cache/nvelope/nvim by default). nightly is compared with its release at
/// most once a day.
#[derive(Args)]
#[command(
    override_usage = "nvl nvim <command> [<version>...] [-- <args>]\n       nvl nvim@<version> [<args>]",
    after_help = "`nvl nvim@<version> <args>` is short for `nvl nvim exec <version> -- <args>`.",
    subcommand_value_name = "command",
    disable_help_subcommand = true,
    verbatim_doc_comment
)]
struct Nvim {
    #[command(subcommand)]
    command: Option<NvimCommand>,
}

#[derive(Subcommand)]
enum NvimCommand {
    /// Install versions
    Install { versions: Vec<String> },
    /// Run a version's nvim with <args>, installing it first
    Exec { version: Option<String>, args: Vec<String> },
    /// Print the path of a version's nvim, installing it first
    Path { version: Option<String> },
    /// Print shell exports that put a version first on PATH
    Env { version: Option<String> },
    /// List the installed versions
    Ls,
    /// List the versions Neovim released
    LsRemote,
    /// Compare nightly with its release now
    Upgrade { version: Option<String> },
    /// Delete installed versions
    Remove { versions: Vec<String> },
}

impl Nvim {
    fn run(self) -> Result<Output> {
        let one = |version, command| required(version, "version", &format!("nvim {command} 0.11.7"));
        let some = |versions: Vec<String>, command| {
            one((!versions.is_empty()).then(String::new), command).map(|_| versions)
        };
        Ok(match required(self.command, "command", "nvim install 0.11.7")? {
            NvimCommand::Install { versions } => nvim::install(&some(versions, "install")?)?.into(),
            NvimCommand::Exec { version, args } => Output::status(nvim::exec(&one(version, "exec")?, &args)?),
            NvimCommand::Path { version } => nvim::path(&one(version, "path")?)?.display().to_string().into(),
            NvimCommand::Env { version } => nvim::env(&one(version, "env")?)?.into(),
            NvimCommand::Ls => {
                let installed = nvim::installed()?;
                if installed.is_empty() {
                    return Ok("no Neovim version is installed".to_string().into());
                }
                installed.into()
            }
            NvimCommand::LsRemote => nvim::remote()?.into(),
            NvimCommand::Upgrade { version } => nvim::upgrade(&one(version, "upgrade")?)?.into(),
            NvimCommand::Remove { versions } => {
                let versions = some(versions, "remove")?;
                versions.iter().map(|version| nvim::remove(version)).collect::<Result<Vec<_>>>()?.into()
            }
        })
    }
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Unit {
    File,
    Case,
}

/// Run the project's specs
///
/// Runs the cases in each <path>: a spec file, a folder with *_spec.lua files, or a
/// glob. Without a <path>, runs spec/. Each file runs in a process of its own. The build
/// scripts run first.
#[derive(Args)]
#[command(
    override_usage = "nvl test [<path>...] [options]",
    after_help = "Examples:
  nvl test
  nvl test --neovim 0.10.4,nightly
  nvl test spec/ui --filter 'renders' --isolate case --timeout 5000",
    verbatim_doc_comment
)]
struct Test {
    #[arg(hide = true)]
    paths: Vec<String>,

    /// The command that runs a Lua file where the project's code runs (default:
    /// 'nvim --clean -l' with "neovim" in `libs`, and the LuaJIT inside nvl without `libs`)
    #[arg(long, value_name = "command")]
    host: Option<String>,

    /// Run the specs on this Neovim, installing it first. With several versions, such as
    /// 0.11.7,nightly, run them on each in turn, then exit 1 if they failed on any
    #[arg(long, value_name = "versions", value_delimiter = ',', conflicts_with = "host")]
    neovim: Vec<String>,

    /// Skip the paths that match <glob>; repeatable
    #[arg(long, value_name = "glob")]
    exclude: Vec<String>,

    /// Run only the cases whose full name contains <text>
    #[arg(long, value_name = "text", default_value = "", hide_default_value = true)]
    filter: String,

    /// Run each file, or each case, in a process of its own
    #[arg(long, value_name = "unit", value_enum, default_value = "file")]
    isolate: Unit,

    /// Run at most <n> processes at once (default: the number of CPUs)
    #[arg(short, long, value_name = "n")]
    jobs: Option<NonZeroUsize>,

    /// Stop a process that reports nothing for <ms>, and fail the case that it ran
    #[arg(long, value_name = "ms")]
    timeout: Option<NonZeroU64>,

    /// Run the specs in a temporary copy of the project whose Lua files are Lua 5.1, as
    /// `nvl publish` makes them, for a Neovim that cannot load the syntax of the source
    #[arg(long)]
    lower: bool,

    /// Report which lines of lua/ ran, also in each Neovim that a spec starts
    #[arg(long, conflicts_with = "lower")]
    coverage: bool,

    /// Color the output even when stdout is not a terminal
    #[arg(long)]
    color: bool,
}

impl Test {
    fn run(self) -> Result<Output> {
        if self.color {
            colored::control::set_override(true);
        }
        let cpus = || std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
        let options = test::Options {
            paths: self.paths,
            exclude: self.exclude,
            filter: self.filter,
            isolate: match self.isolate {
                Unit::File => test::Unit::File,
                Unit::Case => test::Unit::Case,
            },
            jobs: self.jobs.map_or_else(cpus, NonZeroUsize::get),
            timeout: self.timeout.map(|ms| Duration::from_millis(ms.get())),
            host: self.host,
            neovim: self.neovim,
            lowers: self.lower,
            has_coverage: self.coverage,
        };
        test::run(&options).map(Output::status)
    }
}

/// Run a script from nvelope.json or a Lua file, or list the scripts
///
/// Runs <script>, a shell command under "scripts" in nvelope.json, with <args> added
/// to its end, and exits with its status. Without <script>, lists the scripts. In a
/// script, `nvl` is this nvl, and VIMRUNTIME is the runtime of the script's Neovim.
///
/// Runs <file.lua> where the project's code runs: in Neovim with "neovim" in `libs`
/// or with --neovim, and in the LuaJIT inside nvl without `libs`. The file can
/// require the project's modules.
#[derive(Args)]
#[command(
    override_usage = "nvl run [--neovim <versions>] [<script>|<file.lua>] [-- <args>]",
    verbatim_doc_comment
)]
struct Run {
    /// Run the script on this Neovim, installing it first. With several versions, such as
    /// 0.11.7,nightly, run it on each in turn, then exit 1 if it failed on any
    #[arg(long, value_name = "versions", value_delimiter = ',')]
    neovim: Vec<String>,

    #[arg(hide = true)]
    script: Option<String>,

    #[arg(hide = true)]
    args: Vec<String>,
}

impl Run {
    fn run(self) -> Result<Output> {
        match self.script {
            None => Ok(scripts::list()?.into()),
            Some(name) => scripts::run(&name, &self.args, &self.neovim).map(Output::status),
        }
    }
}

/// Print a SKILL.md that teaches coding agents to use nvl
///
/// Prints SKILL.md, which teaches a coding agent how to use nvelope. Save it as
/// a skill, for example as ~/.claude/skills/nvelope/SKILL.md.
#[derive(Args)]
#[command(override_usage = "nvl skill", verbatim_doc_comment)]
struct Skill {}

/// Replace this nvl with the latest release
///
/// Downloads the latest release of nvl from GitHub, checks it against the
/// release's sha256, and replaces this file with it. A copy that mise
/// installed is left to mise.
#[derive(Args)]
#[command(override_usage = "nvl self-update", verbatim_doc_comment)]
struct SelfUpdate {}

impl SelfUpdate {
    fn run() -> Result<Output> {
        let program = std::env::current_exe().map_err(|error| Error(format!("cannot find this program: {error}")))?;
        let releases = std::env::var("NVL_RELEASES_URL").unwrap_or_else(|_| self_update::RELEASES.to_string());
        self_update::run(&program, RELEASE, &releases).map(Output::from)
    }
}

#[derive(Args)]
struct RunBuildScript {
    script: String,
    out: PathBuf,
    libs: Vec<String>,
}

#[derive(Args)]
struct RunLua {
    script: String,

    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    args: Vec<String>,
}

/// The versions of this program and of the Neovim on PATH, whose definitions `check` reads.
fn versions() -> String {
    let output = std::process::Command::new("nvim").arg("--version").output();
    let text = output.map(|output| String::from_utf8_lossy(&output.stdout).into_owned());
    let neovim = text.ok().and_then(|text| text.lines().next()?.strip_prefix("NVIM v").map(str::to_string));
    match neovim {
        Some(neovim) => format!("nvelope {VERSION} (Neovim {neovim})"),
        None => format!("nvelope {VERSION} (no Neovim on PATH)"),
    }
}

/// One line about a command line that clap refuses.
fn describe(error: &clap::Error) -> String {
    let context = |kind| match error.get(kind) {
        Some(ContextValue::String(text)) => text.as_str(),
        _ => "",
    };
    let argument = context(ContextKind::InvalidArg);
    match error.kind() {
        ErrorKind::UnknownArgument if argument.starts_with('-') => {
            format!("unknown or unexpected option: {argument}")
        }
        ErrorKind::UnknownArgument => format!("unexpected argument {argument}"),
        ErrorKind::InvalidSubcommand => {
            format!("unknown command: {}", context(ContextKind::InvalidSubcommand))
        }
        ErrorKind::InvalidValue if context(ContextKind::InvalidValue).is_empty() => {
            let option = argument.split(' ').next().unwrap_or(argument);
            format!("option requires argument: {option}")
        }
        _ => error.to_string().trim_start_matches("error: ").trim_end().to_string(),
    }
}

/// `nvl nvim@<version> <args>`, after any `-C <dir>`, as `nvl nvim exec <version> -- <args>`,
/// so the parser leaves `<args>` alone.
fn with_nvim_shorthand(mut arguments: Vec<String>) -> Vec<String> {
    let at = if arguments.get(1).is_some_and(|first| first == "-C") { 3 } else { 1 };
    let version = arguments.get(at).and_then(|argument| argument.strip_prefix("nvim@")).map(str::to_string);
    if let Some(version) = version.filter(|version| !version.is_empty()) {
        arguments.splice(at..=at, ["nvim".to_string(), "exec".to_string(), version, "--".to_string()]);
    }
    arguments
}

fn arguments() -> Result<Vec<String>> {
    let text = |argument: std::ffi::OsString| {
        argument.into_string().map_err(|argument| Error(format!("{} is not UTF-8", argument.display())))
    };
    std::env::args_os().map(text).collect::<Result<_>>().map(with_nvim_shorthand)
}

fn run() -> Result<Output> {
    let cli = match Cli::try_parse_from(arguments()?) {
        Ok(cli) => cli,
        Err(error) if error.kind() == ErrorKind::DisplayHelp => {
            return Ok(Output { text: error.to_string().into_bytes(), stderr: Vec::new(), status: 0 });
        }
        Err(error) => bail!("{}", describe(&error)),
    };
    if cli.version {
        return Ok(versions().into());
    }
    if let Some(dir) = cli.dir {
        std::env::set_current_dir(&dir)
            .map_err(|error| Error(format!("cannot change to {}: {error}", dir.display())))?;
    }
    match required(cli.command, "command", "bundle myplugin")? {
        Command::Init(command) => command.run(),
        Command::Build(command) => command.run(),
        Command::Bundle(command) => command.run(),
        Command::Publish(command) => command.run(),
        Command::Install(command) => command.run(),
        Command::Remove(command) => command.run(),
        Command::Link(command) => command.run(),
        Command::Unlink(command) => command.run(),
        Command::Update(Update { alias }) => deps::update(alias.as_deref()).map(report),
        Command::Outdated(_) => deps::outdated().map(report),
        Command::Ls(_) => deps::list().map(report),
        Command::Fmt(command) => command.run(),
        Command::Check(command) => command.run(),
        #[cfg(debug_assertions)]
        Command::Log(command) => command.run(),
        Command::Test(command) => command.run(),
        Command::Lsp(_) => Ok(Output::status(lsp::run()?)),
        Command::Nvim(command) => command.run(),
        Command::Run(command) => command.run(),
        Command::Skill(_) => Ok(Output {
            text: include_bytes!("../skills/nvelope/SKILL.md").to_vec(),
            stderr: Vec::new(),
            status: 0,
        }),
        Command::SelfUpdate(_) => SelfUpdate::run(),
        Command::RunBuildScript(RunBuildScript { script, out, libs }) => {
            // The nvl that runs this command reports the message as its own.
            let result = build::run_script(&script, &out, libs);
            Ok(Output::status(result.map_or_else(|Error(message)| { eprintln!("{message}"); 1 }, |()| 0)))
        }
        Command::RunLua(RunLua { script, args }) => {
            let result = interpreter::run_lua(&script, args);
            Ok(Output::status(result.map_or_else(|Error(message)| { eprintln!("{message}"); 1 }, |()| 0)))
        }
    }
}

fn main() -> ExitCode {
    let output = run().unwrap_or_else(|Error(message)| {
        eprintln!("nvl: {message}");
        Output::status(1)
    });
    // A reader such as `head` may stop early, which is not an error of this program.
    let _ = std::io::stdout().write_all(&output.text);
    let _ = std::io::stderr().write_all(&output.stderr);
    ExitCode::from(output.status)
}
