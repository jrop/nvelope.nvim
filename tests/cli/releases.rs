//! A folder of made-up Neovim releases, for `NVL_NEOVIM_RELEASES`.
use super::*;
use nvelope::bundle::sha256;
use std::os::unix::fs::PermissionsExt;

/// Where the sha256 of an archive comes from.
#[derive(Clone, Copy, PartialEq)]
pub enum Sums {
    Digest,
    WrongDigest,
    /// One `shasum.txt` for the release.
    Shasum,
    /// A `.sha256sum` file for each archive.
    Sha256sum,
}

pub struct Release<'a> {
    pub tag: &'a str,
    pub sums: Sums,
    pub updated_at: &'a str,
    /// More files in the archive.
    pub files: &'a [(&'a str, &'a str)],
}

pub fn release(tag: &str) -> Release<'_> {
    Release { tag, sums: Sums::Digest, updated_at: "2026-01-01T00:00:00Z", files: &[] }
}

pub struct Releases {
    pub project: Project,
}

const ASSETS: [&str; 4] = [
    "nvim-linux-x86_64.tar.gz",
    "nvim-linux-arm64.tar.gz",
    "nvim-macos-x86_64.tar.gz",
    "nvim-macos-arm64.tar.gz",
];

/// Prints its tag and its arguments, and exits with `$FAKE_NVIM_EXIT`.
fn fake_nvim(tag: &str) -> String {
    format!(
        "#!/bin/sh\n[ \"$1\" = --env ] && {{ command -v nvim; echo \"$VIMRUNTIME\"; exit; }}\n\
         echo \"nvim {tag} $*\"\nexit ${{FAKE_NVIM_EXIT:-0}}\n"
    )
}

impl Releases {
    pub fn new(releases: &[Release]) -> Releases {
        let project = Project::new(&[]);
        let listed: Json = releases.iter().map(|release| publish(&project, release)).collect();
        project.write("releases", &listed.to_string());
        Releases { project }
    }

    /// The folder of the releases that `nvl` installed.
    pub fn cache(&self) -> String {
        self.project.beside("nvelope/nvim")
    }

    /// Gives `command` these releases, and a cache of its own.
    pub fn serve<'a>(&self, command: &'a mut Command) -> &'a mut Command {
        command
            .env("XDG_CACHE_HOME", self.project.beside(""))
            .env("NVL_NEOVIM_RELEASES", format!("file://{}", self.project.path("releases")))
            .env("GITHUB_TOKEN", "")
    }

    pub fn nvl(&self, arguments: &[&str]) -> Output {
        finish(self.serve(&mut nvl_command(arguments)))
    }

    /// Makes the list of releases impossible to read, as without a network.
    pub fn go_offline(&self) {
        self.project.remove("releases");
    }
}

fn publish(project: &Project, release: &Release) -> Json {
    let tag = release.tag;
    let nvim = format!("build/{tag}/nvim-fake/bin/nvim");
    project.write(&nvim, &fake_nvim(tag));
    std::fs::set_permissions(project.path(&nvim), std::fs::Permissions::from_mode(0o755)).unwrap();
    for (path, text) in release.files {
        project.write(&format!("build/{tag}/nvim-fake/{path}"), text);
    }
    project.write(&format!("files/{tag}/about"), "");
    let archive = project.path(&format!("files/{tag}/nvim.tar.gz"));
    let build = project.path(&format!("build/{tag}"));
    finish(Command::new("tar").args(["-czf", &archive, "-C", &build, "nvim-fake"])).ok();
    let sum = sha256(&std::fs::read(&archive).unwrap());

    let asset = |name: &str, file: &str| {
        json!({
            "name": name,
            "browser_download_url": format!("file://{file}"),
            "updated_at": release.updated_at,
        })
    };
    let mut assets = Vec::new();
    for name in ASSETS {
        let mut listed = asset(name, &archive);
        match release.sums {
            Sums::Digest => listed["digest"] = json!(format!("sha256:{sum}")),
            Sums::WrongDigest => listed["digest"] = json!(format!("sha256:{}", "0".repeat(64))),
            Sums::Sha256sum => {
                let file = format!("files/{tag}/{name}.sha256sum");
                project.write(&file, &format!("{sum}  {name}\n"));
                assets.push(asset(&format!("{name}.sha256sum"), &project.path(&file)));
            }
            Sums::Shasum => {}
        }
        assets.push(listed);
    }
    if release.sums == Sums::Shasum {
        let file = format!("files/{tag}/shasum.txt");
        project.write(&file, &ASSETS.map(|name| format!("{sum}  {name}\n")).concat());
        assets.push(asset("shasum.txt", &project.path(&file)));
    }
    json!({ "tag_name": tag, "assets": assets })
}
