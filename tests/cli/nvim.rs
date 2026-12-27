use super::releases::{Release, Releases, Sums, release};
use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn installs_an_exact_version_verified_by_its_digest_and_finds_it_offline_after() {
    let releases = Releases::new(&[release("v0.11.7")]);
    assert_eq!(releases.nvl(&["nvim", "install", "0.11.7"]).ok(), "installed nvim 0.11.7\n");
    let path = releases.nvl(&["nvim", "path", "0.11.7"]).ok();
    assert_eq!(path, format!("{}/0.11.7/nvim-fake/bin/nvim\n", releases.cache()));
    assert_eq!(finish(Command::new(path.trim()).arg("--version")).ok(), "nvim v0.11.7 --version\n");

    releases.go_offline();
    assert_eq!(releases.nvl(&["nvim", "install", "v0.11.7"]).ok(), "nvim 0.11.7 is already installed\n");
    assert_eq!(releases.nvl(&["nvim", "ls"]).ok(), "0.11.7\n");
}

#[test]
fn verifies_a_version_by_its_shasum_txt_or_its_sha256sum_file() {
    let releases = Releases::new(&[
        Release { sums: Sums::Shasum, ..release("v0.11.0") },
        Release { sums: Sums::Sha256sum, ..release("v0.10.4") },
    ]);
    releases.nvl(&["nvim", "install", "0.11.0", "0.10.4"]).ok();
    assert_eq!(releases.nvl(&["nvim", "ls"]).ok(), "0.10.4\n0.11.0\n");
}

#[test]
fn refuses_a_download_whose_sha256_differs_and_keeps_nothing_of_it() {
    let releases = Releases::new(&[Release { sums: Sums::WrongDigest, ..release("v0.11.7") }]);
    releases.nvl(&["nvim", "install", "0.11.7"]).fails("does not match its sha256");
    assert_eq!(releases.nvl(&["nvim", "ls"]).ok(), "no Neovim version is installed\n");
    assert_eq!(std::fs::read_dir(releases.cache()).unwrap().count(), 0);
}

#[test]
fn takes_an_exact_version_that_neovim_released_or_nightly() {
    let releases = Releases::new(&[release("v0.11.7")]);
    releases
        .nvl(&["nvim", "install", "0.11"])
        .fails("nvl: expected an exact version, such as 0.11.7, or nightly; got '0.11'");
    releases
        .nvl(&["nvim", "install", "0.99.0"])
        .fails("nvl: Neovim has no release 0.99.0; see nvl nvim ls-remote");
}

#[test]
fn runs_a_version_with_the_arguments_after_the_dashes_and_exits_with_its_status() {
    let releases = Releases::new(&[release("v0.11.7")]);
    assert_eq!(
        releases.nvl(&["nvim", "exec", "0.11.7", "--", "--clean", "-l", "x.lua"]).ok(),
        "nvim v0.11.7 --clean -l x.lua\n"
    );
    assert_eq!(
        releases.nvl(&["nvim@0.11.7", "--headless", "-c", "q"]).ok(),
        "nvim v0.11.7 --headless -c q\n"
    );
    let mut command = nvl_command(&["nvim@0.11.7", "-V"]);
    let output = finish(releases.serve(&mut command).env("FAKE_NVIM_EXIT", "3"));
    assert_eq!((output.code, output.stdout.as_str()), (Some(3), "nvim v0.11.7 -V\n"));
}

#[test]
fn runs_a_version_with_its_own_nvim_first_on_path_and_its_own_runtime() {
    let releases = Releases::new(&[release("v0.11.7")]);
    let mut command = nvl_command(&["nvim@0.11.7", "--env"]);
    let stdout = finish(releases.serve(&mut command).env("VIMRUNTIME", "/another/runtime")).ok();
    let root = format!("{}/0.11.7/nvim-fake", releases.cache());
    assert_eq!(stdout, format!("{root}/bin/nvim\n{root}/share/nvim/runtime\n"));
}

#[test]
fn prints_the_shell_exports_that_put_a_version_first_on_path() {
    let releases = Releases::new(&[release("v0.11.7")]);
    let root = format!("{}/0.11.7/nvim-fake", releases.cache());
    assert_eq!(
        releases.nvl(&["nvim", "env", "0.11.7"]).ok(),
        format!("export PATH=\"{root}/bin:$PATH\"\nexport VIMRUNTIME=\"{root}/share/nvim/runtime\"\n")
    );
}

#[test]
fn removes_an_installed_version() {
    let releases = Releases::new(&[release("v0.11.7")]);
    releases.nvl(&["nvim", "install", "0.11.7"]).ok();
    assert_eq!(releases.nvl(&["nvim", "remove", "0.11.7"]).ok(), "removed nvim 0.11.7\n");
    assert_eq!(releases.nvl(&["nvim", "ls"]).ok(), "no Neovim version is installed\n");
    releases.nvl(&["nvim", "remove", "0.11.7"]).fails("nvl: nvim 0.11.7 is not installed");
}

#[test]
fn lists_the_exact_versions_neovim_released_and_nightly() {
    let releases =
        Releases::new(&[release("nightly"), release("stable"), release("v0.11.7"), release("v0.9.5")]);
    assert_eq!(releases.nvl(&["nvim", "ls-remote"]).ok(), "nightly\n0.11.7\n0.9.5\n");
}

fn nightly(updated_at: &str) -> Releases {
    Releases::new(&[Release { updated_at, ..release("nightly") }])
}

/// Makes `nvl` see that it last compared nightly with its release `hours` ago.
fn checked_hours_ago(releases: &Releases, hours: u64) {
    let path = format!("{}/nightly/install.json", releases.cache());
    let mut install: Json = serde_json::from_str(&read(&path)).unwrap();
    let now_s = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    install["checked_at"] = json!(now_s - hours * 3600);
    std::fs::write(&path, install.to_string()).unwrap();
}

/// Runs `nvl` with the releases of `new`, and what `old` installed.
fn nvl_later(old: &Releases, new: &Releases, arguments: &[&str]) -> Output {
    let mut command = nvl_command(arguments);
    finish(new.serve(&mut command).env("XDG_CACHE_HOME", old.project.beside("")))
}

#[test]
fn uses_nightly_as_it_is_for_a_day_after_it_was_checked() {
    let releases = nightly("2026-01-01T00:00:00Z");
    releases.nvl(&["nvim", "install", "nightly"]).ok();
    releases.go_offline();
    checked_hours_ago(&releases, 23);
    assert_eq!(releases.nvl(&["nvim", "install", "nightly"]).ok(), "nvim nightly is already installed\n");
}

#[test]
fn downloads_nightly_again_after_a_day_when_its_release_changed() {
    let old = nightly("2026-01-01T00:00:00Z");
    old.nvl(&["nvim", "install", "nightly"]).ok();
    checked_hours_ago(&old, 25);
    assert_eq!(old.nvl(&["nvim", "install", "nightly"]).ok(), "nvim nightly is already installed\n");

    checked_hours_ago(&old, 25);
    let new = nightly("2026-01-02T00:00:00Z");
    assert_eq!(nvl_later(&old, &new, &["nvim", "install", "nightly"]).ok(), "installed nvim nightly\n");
}

#[test]
fn uses_nightly_as_it_is_when_its_release_cannot_be_read() {
    let releases = nightly("2026-01-01T00:00:00Z");
    releases.nvl(&["nvim", "install", "nightly"]).ok();
    checked_hours_ago(&releases, 25);
    releases.go_offline();
    let output = releases.nvl(&["nvim@nightly", "x"]);
    contains(&output.stderr, "using nvim nightly from 2026-01-01T00:00:00Z");
    assert_eq!(output.ok(), "nvim nightly x\n");
}

#[test]
fn compares_nightly_with_its_release_at_once_by_upgrade() {
    let old = nightly("2026-01-01T00:00:00Z");
    old.nvl(&["nvim", "install", "nightly"]).ok();
    let new = nightly("2026-01-02T00:00:00Z");
    assert_eq!(nvl_later(&old, &new, &["nvim", "upgrade", "nightly"]).ok(), "installed nvim nightly\n");
    old.nvl(&["nvim", "upgrade", "0.11.7"])
        .fails("nvl: 0.11.7 is an exact version, so it never changes; only nightly upgrades");
}
