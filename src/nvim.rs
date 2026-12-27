//! Neovim versions for testing a plugin: exact releases, and nightly, which Neovim rebuilds
//! every day. Each is downloaded from Neovim's GitHub releases, checked against its sha256,
//! and kept in a cache that every project shares.
use crate::bundle::sha256;
use crate::manifest::write_json;
use crate::{Error, Result, bail, download, files, process};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::cmp::Reverse;
use std::env::consts::{ARCH, OS};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const NIGHTLY: &str = "nightly";
const DAY_S: u64 = 24 * 60 * 60;
const RELEASES: &str = "https://api.github.com/repos/neovim/neovim/releases";

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    /// When GitHub last changed the file, which tells one nightly from the next.
    updated_at: String,
    /// `sha256:<hex>`, which GitHub records for the files that it hashed.
    digest: Option<String>,
}

#[derive(Deserialize)]
struct Release {
    /// Such as `v0.11.7` or `nightly`.
    tag_name: String,
    assets: Vec<Asset>,
}

/// What the cache holds for one version, in `<version>/install.json`.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Install {
    tag: String,
    /// The name of the downloaded archive.
    asset: String,
    sha256: String,
    /// The `updated_at` of the asset when it was downloaded.
    updated_at: String,
    /// When nvl last compared the install with its release, in seconds since the epoch.
    checked_at: u64,
    /// The folder that the archive holds, which holds `bin/nvim`.
    root: String,
}

/// The archive names that Neovim has used for this platform, newest first.
const ARCHIVES: &[&str] = if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    &["nvim-linux-x86_64.tar.gz", "nvim-linux64.tar.gz"]
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    &["nvim-linux-arm64.tar.gz"]
} else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
    &["nvim-macos-x86_64.tar.gz", "nvim-macos.tar.gz"]
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    &["nvim-macos-arm64.tar.gz", "nvim-macos.tar.gz"]
} else if cfg!(all(windows, target_arch = "x86_64")) {
    &["nvim-win64.zip"]
} else if cfg!(all(windows, target_arch = "aarch64")) {
    &["nvim-win-arm64.zip"]
} else {
    &[]
};

fn now_s() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
}

/// Where the releases are.
pub fn cache_dir() -> Result<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME").filter(|base| !base.is_empty()).map(PathBuf::from);
    let base = base.or_else(|| Some(std::env::home_dir()?.join(".cache")));
    let base = base.ok_or_else(|| Error("cannot find the home folder; set XDG_CACHE_HOME".to_string()))?;
    Ok(base.join("nvelope").join("nvim"))
}

/// The three numbers of an exact version.
fn numbers(version: &str) -> Option<[u64; 3]> {
    let parts: Vec<&str> = version.split('.').collect();
    let is_number = |part: &&str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let [major, minor, patch] = parts.iter().filter(|part| is_number(part)).collect::<Vec<_>>()[..] else {
        return None;
    };
    (parts.len() == 3).then_some([major.parse().ok()?, minor.parse().ok()?, patch.parse().ok()?])
}

/// `given` without its `v`, e.g. `0.11.7` for `v0.11.7`, or `nightly`.
fn exact(given: &str) -> Result<String> {
    let version = given.strip_prefix('v').unwrap_or(given);
    if given != NIGHTLY && numbers(version).is_none() {
        bail!("expected an exact version, such as 0.11.7, or nightly; got '{given}'");
    }
    Ok(version.to_string())
}

fn dir_of(version: &str) -> Result<PathBuf> {
    Ok(cache_dir()?.join(version))
}

// ----------------------------------------------------------------------------
// Releases
// ----------------------------------------------------------------------------

fn fetch(url: &str) -> Result<Vec<u8>> {
    let token = std::env::var("GITHUB_TOKEN").ok().filter(|token| !token.is_empty());
    download::fetch(url, token.as_deref().filter(|_| url.starts_with("https://api.github.com/")))
}

fn parse<T: DeserializeOwned>(content: &[u8], source: &str) -> Result<T> {
    serde_json::from_slice(content).map_err(|error| Error(format!("cannot read {source}: {error}")))
}

/// The body of every release in one request, because Neovim has fewer than 100.
fn fetch_releases() -> Result<Vec<u8>> {
    let base = std::env::var("NVL_NEOVIM_RELEASES").unwrap_or_else(|_| RELEASES.to_string());
    fetch(&format!("{base}?per_page=100"))
}

fn find_release(releases: &[u8], version: &str) -> Result<Release> {
    let tag = if version == NIGHTLY { NIGHTLY.to_string() } else { format!("v{version}") };
    let releases: Vec<Release> = parse(releases, "the releases of Neovim")?;
    let found = releases.into_iter().find(|release| release.tag_name == tag);
    found.ok_or_else(|| Error(format!("Neovim has no release {version}; see nvl nvim ls-remote")))
}

impl Release {
    fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.name == name)
    }

    fn archive(&self) -> Result<&Asset> {
        if ARCHIVES.is_empty() {
            bail!("Neovim builds no release for {OS} {ARCH}");
        }
        let found = ARCHIVES.iter().find_map(|name| self.asset(name));
        found.ok_or_else(|| Error(format!("Neovim {} has no build for {OS} {ARCH}", self.tag_name)))
    }

    /// The sha256 that the release publishes for `archive`: GitHub's digest, or a line of the
    /// release's `shasum.txt` or `<archive>.sha256sum`, as older releases have.
    fn published_sha256(&self, archive: &Asset) -> Result<String> {
        if let Some(hex) = archive.digest.as_ref().and_then(|digest| digest.strip_prefix("sha256:")) {
            return Ok(hex.to_lowercase());
        }
        let sums = self.asset(&format!("{}.sha256sum", archive.name)).or_else(|| self.asset("shasum.txt"));
        let Some(sums) = sums else {
            bail!("{} has no published sha256, so it cannot be checked", archive.name);
        };
        let body = fetch(&sums.browser_download_url)?;
        let body = String::from_utf8_lossy(&body);
        let found = body.lines().find_map(|line| {
            let (hex, name) = line.split_once(char::is_whitespace)?;
            let name = name.trim().trim_start_matches('*').rsplit('/').next()?;
            (name == archive.name).then(|| hex.to_lowercase())
        });
        found.ok_or_else(|| Error(format!("{} lists no sha256 for {}", sums.name, archive.name)))
    }
}

// ----------------------------------------------------------------------------
// Installs
// ----------------------------------------------------------------------------

fn read_install(version: &str) -> Result<Option<Install>> {
    let path = dir_of(version)?.join("install.json");
    files::read(&path)?.map(|content| parse(&content, &path.display().to_string())).transpose()
}

fn write_install(dir: &Path, install: &Install) -> Result<()> {
    let value = serde_json::to_value(install).expect("an install is plain data");
    write_json(&dir.join("install.json"), &value)
}

/// Downloads, checks, and unpacks `release` into the empty folder `dir`.
fn download_into(dir: &Path, release: &Release) -> Result<Install> {
    let archive = release.archive()?;
    let want = release.published_sha256(archive)?;
    let content = fetch(&archive.browser_download_url)?;
    let got = sha256(&content);
    if got != want {
        bail!("{} does not match its sha256: expected {want}, got {got}", archive.name);
    }
    download::unpack(&archive.name, &content, dir)?;
    let first = std::fs::read_dir(dir).into_iter().flatten().flatten().next();
    let Some(root) = first.map(|entry| entry.file_name().to_string_lossy().into_owned()) else {
        bail!("{} is empty", archive.name);
    };
    let install = Install {
        tag: release.tag_name.clone(),
        asset: archive.name.clone(),
        sha256: got,
        updated_at: archive.updated_at.clone(),
        checked_at: now_s(),
        root,
    };
    write_install(dir, &install)?;
    Ok(install)
}

/// Prepares `release` in a folder of its own, then moves it into place, so neither a failure
/// nor a second nvl ever leaves or sees half of it.
fn install_release(version: &str, release: &Release) -> Result<Install> {
    let (dir, cache) = (dir_of(version)?, cache_dir()?);
    let part = cache.join(format!(".{version}-{}", std::process::id()));
    let unpacked = part.join("unpacked");
    std::fs::create_dir_all(&unpacked)
        .map_err(|error| Error(format!("cannot make {}: {error}", unpacked.display())))?;
    let part = files::TemporaryFolder(part);
    let install = download_into(&unpacked, release)?;
    let place = || {
        if dir.exists() {
            std::fs::rename(&dir, part.0.join("old"))?;
        }
        std::fs::rename(&unpacked, &dir)
    };
    place().map_err(|error| Error(format!("cannot replace {}: {error}", dir.display())))?;
    Ok(install)
}

/// A usable install, and whether it was just downloaded.
struct Found {
    version: String,
    install: Install,
    is_new: bool,
}

/// Compares an install with its release, and downloads the release when it changed. Without
/// a network, an install is used as it is.
fn refresh(version: String, install: Option<Install>) -> Result<Found> {
    let releases = match (fetch_releases(), install.as_ref()) {
        (Err(Error(message)), Some(install)) => {
            eprintln!("nvl: {message}; using nvim {version} from {}", install.updated_at);
            None
        }
        (releases, _) => Some(releases?),
    };
    let release = releases.map(|releases| find_release(&releases, &version)).transpose()?;
    match (release, install) {
        (None, Some(install)) => Ok(Found { version, install, is_new: false }),
        (Some(release), Some(mut install)) if install.is_current(release.archive()?) => {
            install.checked_at = now_s();
            write_install(&dir_of(&version)?, &install)?;
            Ok(Found { version, install, is_new: false })
        }
        (Some(release), _) => {
            let install = install_release(&version, &release)?;
            Ok(Found { version, install, is_new: true })
        }
        (None, None) => unreachable!("without an install, a failed download is an error"),
    }
}

impl Install {
    fn is_current(&self, archive: &Asset) -> bool {
        self.asset == archive.name && self.updated_at == archive.updated_at
    }
}

/// The install of `given`, downloaded when it is missing. Nightly is compared with its
/// release when it was last compared a day ago or more.
fn ensure(given: &str) -> Result<Found> {
    let version = exact(given)?;
    match read_install(&version)? {
        Some(install) if version != NIGHTLY || now_s().saturating_sub(install.checked_at) < DAY_S => {
            Ok(Found { version, install, is_new: false })
        }
        install => refresh(version, install),
    }
}

/// An installed Neovim.
pub struct Neovim {
    /// The folder that holds `bin/nvim`.
    root: PathBuf,
}

impl Neovim {
    /// The Neovim of `version`, installed first when it is missing.
    pub fn ensure(version: &str) -> Result<Neovim> {
        let found = ensure(version)?;
        Ok(Neovim { root: dir_of(&found.version)?.join(found.install.root) })
    }

    fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }

    pub fn program(&self) -> PathBuf {
        self.bin().join(format!("nvim{}", std::env::consts::EXE_SUFFIX))
    }

    fn runtime(&self) -> PathBuf {
        self.root.join("share").join("nvim").join("runtime")
    }

    /// Makes `command` find this Neovim first. A child `nvim`, such as one that a spec
    /// starts, must be the same version, and a VIMRUNTIME that another version set would load
    /// the wrong runtime.
    pub fn set_environment(&self, command: &mut Command, before: Option<&Path>) -> Result<()> {
        command.env("VIMRUNTIME", self.runtime());
        command.env("PATH", path_with(before.into_iter().map(Path::to_path_buf).chain([self.bin()]))?);
        Ok(())
    }
}

/// PATH with `dirs` before everything else.
fn path_with(dirs: impl Iterator<Item = PathBuf>) -> Result<OsString> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let all = dirs.chain(std::env::split_paths(&path).filter(|dir| !dir.as_os_str().is_empty()));
    std::env::join_paths(all).map_err(|error| Error(format!("cannot extend PATH: {error}")))
}

/// The runtime folder of the Neovim that a script gets by default: VIMRUNTIME when it is set,
/// as it is inside Neovim, or else what the `nvim` on PATH uses.
pub fn default_runtime() -> Option<PathBuf> {
    if let Some(runtime) = std::env::var_os("VIMRUNTIME").filter(|runtime| !runtime.is_empty()) {
        return Some(runtime.into());
    }
    let print = "lua io.stdout:write(vim.env.VIMRUNTIME)";
    let mut nvim = Command::new("nvim");
    let runtime = process::output(nvim.args(["--clean", "--headless", "--cmd", print, "--cmd", "quit"])).ok()?;
    Some(String::from_utf8(runtime).ok()?.into()).filter(|runtime: &PathBuf| runtime.is_dir())
}

/// A variable of the environment. Neovim says VIMRUNTIME when the environment does not.
pub fn variable(name: &str) -> Option<String> {
    if name == "VIMRUNTIME" {
        return default_runtime()?.into_os_string().into_string().ok();
    }
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// Calls `run` with each of `versions` in turn, which it installs first, or once without a
/// Neovim when there are none. Returns the exit status. `what` is the name of what runs.
pub fn on_each(versions: &[String], what: &str, run: impl Fn(Option<&Neovim>) -> Result<u8>) -> Result<u8> {
    let neovims: Vec<Neovim> = versions.iter().map(|version| Neovim::ensure(version)).collect::<Result<_>>()?;
    match &neovims[..] {
        [] => return run(None),
        [neovim] => return run(Some(neovim)),
        _ => {}
    }

    let mut failed = Vec::new();
    for (version, neovim) in versions.iter().zip(&neovims) {
        println!("--- Neovim {version}");
        if run(Some(neovim))? != 0 {
            failed.push(&**version);
        }
    }
    if failed.is_empty() {
        return Ok(0);
    }
    eprintln!("nvl: {what} failed on Neovim {}", failed.join(", "));
    Ok(1)
}

/// Sets the environment of a script: `dir` comes first on PATH, then `neovim`, when there is
/// one.
pub fn set_script_environment(command: &mut Command, dir: &Path, neovim: Option<&Neovim>) -> Result<()> {
    if let Some(neovim) = neovim {
        return neovim.set_environment(command, Some(dir));
    }
    command.env("PATH", path_with([dir.to_path_buf()].into_iter())?);
    if let Some(runtime) = default_runtime() {
        command.env("VIMRUNTIME", runtime);
    }
    Ok(())
}

// ----------------------------------------------------------------------------
// Commands
// ----------------------------------------------------------------------------

/// Returns one line for each version.
pub fn install(versions: &[String]) -> Result<Vec<String>> {
    let line = |given: &String| {
        let found = ensure(given)?;
        let version = found.version;
        Ok(if found.is_new {
            format!("installed nvim {version}")
        } else {
            format!("nvim {version} is already installed")
        })
    };
    versions.iter().map(line).collect()
}

/// The place of a version in a sorted list: nightly is the newest.
fn order(version: &str) -> (bool, [u64; 3]) {
    (version == NIGHTLY, numbers(version).unwrap_or_default())
}

pub fn installed() -> Result<Vec<String>> {
    let entries = std::fs::read_dir(cache_dir()?).into_iter().flatten().flatten();
    let folders = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
    let names = folders.map(|entry| entry.file_name().to_string_lossy().into_owned());
    let mut found: Vec<String> = names.filter(|name| !name.starts_with('.')).collect();
    found.sort_by_key(|version| order(version));
    Ok(found)
}

/// The `nvim` of `version`, installed first when it is missing.
pub fn path(version: &str) -> Result<PathBuf> {
    Ok(Neovim::ensure(version)?.program())
}

/// Shell exports that put `version` first on PATH, for an interactive session: a program
/// cannot change the environment of the shell that started it.
pub fn env(version: &str) -> Result<Vec<String>> {
    let neovim = Neovim::ensure(version)?;
    Ok(vec![
        format!("export PATH=\"{}:$PATH\"", neovim.bin().display()),
        format!("export VIMRUNTIME=\"{}\"", neovim.runtime().display()),
    ])
}

/// Runs `version` on this program's own stdin, stdout, and stderr, and returns its status.
pub fn exec(version: &str, arguments: &[String]) -> Result<u8> {
    let neovim = Neovim::ensure(version)?;
    let mut command = Command::new(neovim.program());
    neovim.set_environment(command.args(arguments), None)?;
    process::run(&mut command)
}

pub fn remove(version: &str) -> Result<String> {
    let version = exact(version)?;
    let dir = dir_of(&version)?;
    if !dir.exists() {
        bail!("nvim {version} is not installed");
    }
    std::fs::remove_dir_all(&dir).map_err(|error| Error(format!("cannot delete {}: {error}", dir.display())))?;
    Ok(format!("removed nvim {version}"))
}

/// Compares nightly with its release now, rather than once a day.
pub fn upgrade(version: &str) -> Result<String> {
    let version = exact(version)?;
    if version != NIGHTLY {
        bail!("{version} is an exact version, so it never changes; only nightly upgrades");
    }
    let install = read_install(&version)?;
    let is_new = refresh(version, install)?.is_new;
    Ok(if is_new { "installed nvim nightly" } else { "nvim nightly is up to date" }.to_string())
}

/// Nightly, then the exact versions, newest first.
pub fn remote() -> Result<Vec<String>> {
    let releases: Vec<Release> = parse(&fetch_releases()?, "the releases of Neovim")?;
    let tags = releases.into_iter().map(|release| release.tag_name);
    let is_version = |tag: &String| tag == NIGHTLY || tag.starts_with('v');
    let mut found: Vec<String> = tags.filter(is_version).filter_map(|tag| exact(&tag).ok()).collect();
    found.sort_by_key(|version| Reverse(order(version)));
    Ok(found)
}
