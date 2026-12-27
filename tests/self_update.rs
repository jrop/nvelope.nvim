//! `nvl self-update`, on stand-ins for nvl: each is a shell script that prints a version.
#![cfg(unix)]
use nvelope::Error;
use nvelope::bundle::sha256;
use nvelope::files::{self, TemporaryFolder};
use nvelope::self_update::{asset, run};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Linux refuses to run a script that any process has open for writing. A child that one
/// test starts holds the files that another test writes, so these tests run one at a time.
fn alone() -> MutexGuard<'static, ()> {
    static RUNS: Mutex<()> = Mutex::new(());
    RUNS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn build_nvl(path: &Path, version: &str) {
    files::write(path, format!("#!/bin/sh\necho 'nvelope {version} (Neovim 0.0.0)'\n").as_bytes()).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// An installed nvl, and a folder that holds the latest release with its checksum.
struct Fixture {
    dir: TemporaryFolder,
    nvl: PathBuf,
}

impl Fixture {
    fn new(version: &str, latest: &str) -> Fixture {
        let dir = TemporaryFolder::new().unwrap();
        let nvl = dir.0.join("bin/nvl");
        build_nvl(&nvl, version);
        let release = dir.0.join("release").join(asset());
        build_nvl(&release, latest);
        let fixture = Fixture { dir, nvl };
        fixture.publish_sum(&sha256(&std::fs::read(&release).unwrap()));
        fixture
    }

    fn publish_sum(&self, sum: &str) {
        let path = self.dir.0.join("release").join(format!("{}.sha256", asset()));
        files::write(&path, format!("{sum}  {}\n", asset()).as_bytes()).unwrap();
    }

    fn update(&self, current: &str) -> Result<String, String> {
        let releases = format!("file://{}", self.dir.0.join("release").display());
        run(&self.nvl, Some(current), &releases).map_err(|Error(message)| message)
    }

    fn reported_version(&self) -> String {
        let output = Command::new(&self.nvl).arg("--version").output().unwrap();
        String::from_utf8(output.stdout).unwrap().split(' ').nth(1).unwrap().to_string()
    }

    fn leaves_no_part(&self) -> bool {
        std::fs::read_dir(self.nvl.parent().unwrap()).unwrap().count() == 1
    }
}

#[test]
fn replaces_an_older_nvl_with_the_latest_release() {
    let _alone = alone();
    let fixture = Fixture::new("0.1.0", "0.2.0");
    assert_eq!(fixture.update("0.1.0"), Ok("updated nvl from 0.1.0 to 0.2.0".to_string()));
    assert_eq!(fixture.reported_version(), "0.2.0");
    assert!(fixture.leaves_no_part());
}

#[test]
fn leaves_nvl_alone_when_it_is_the_latest_release() {
    let _alone = alone();
    let fixture = Fixture::new("0.2.0", "0.2.0");
    let before = std::fs::metadata(&fixture.nvl).unwrap().modified().unwrap();
    assert_eq!(fixture.update("0.2.0"), Ok("nvl 0.2.0 is up to date".to_string()));
    assert_eq!(std::fs::metadata(&fixture.nvl).unwrap().modified().unwrap(), before);
    assert!(fixture.leaves_no_part());
}

#[test]
fn refuses_a_download_that_does_not_match_its_checksum() {
    let _alone = alone();
    let fixture = Fixture::new("0.1.0", "0.2.0");
    fixture.publish_sum(&"0".repeat(64));
    let message = fixture.update("0.1.0").unwrap_err();
    assert!(message.contains(&format!("does not match {}.sha256", asset())), "{message}");
    assert_eq!(fixture.reported_version(), "0.1.0");
    assert!(fixture.leaves_no_part());
}

#[test]
fn defers_to_mise_for_a_copy_that_mise_installed() {
    let _alone = alone();
    let dir = TemporaryFolder::new().unwrap();
    let nvl = dir.0.join("mise/installs/github-jrop-nvelope-nvim/0.1.0/nvl");
    build_nvl(&nvl, "0.1.0");
    let Err(Error(message)) = run(&nvl, Some("0.1.0"), "file:///nowhere") else { panic!("it updated") };
    assert!(message.contains("mise installed this nvl"), "{message}");
}

#[test]
fn refuses_to_run_from_a_checkout() {
    let _alone = alone();
    let output = Command::new(env!("CARGO_BIN_EXE_nvl")).arg("self-update").output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let message = String::from_utf8(output.stderr).unwrap();
    assert!(message.contains("a checkout cannot self-update"), "{message}");
}
