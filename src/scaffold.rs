//! `init`: makes a project in the working directory.
use crate::manifest::write_json;
use crate::self_update::RELEASES;
use crate::{Result, VERSION, bail, deps, files, git};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// Each template by its path. `@NAME@` stands for the project name, and `@VERSION@` for the
/// nvelope that ran `init`. Neither token means anything to tera or to the shell, so a
/// template can contain any of their syntax.
const TEMPLATES: &[(&str, &str)] = &[
    ("mise.toml", r##"# The tools this project runs on. Its scripts are in nvelope.json: `nvl run` lists them.

[tools]
"aqua:neovim/neovim" = "0.12.6"
"github:jrop/nvelope.nvim" = "@VERSION@"
"##),
    // CI runs the same `ci` script a contributor runs locally, so the workflow
    // never drifts from nvelope.json. mise installs the `github:` tools through the
    // GitHub API, which rate-limits anonymous runners, so the job passes its
    // token.
    (".github/workflows/ci.yaml", r##"# yaml-language-server: $schema=https://json.schemastore.org/github-workflow.json
name: ci

on:
  workflow_dispatch:
  pull_request:
  push:
    branches: ["*"]
    tags: ["*"]

concurrency:
  group: ${{ github.workflow }}-${{ github.ref }}
  cancel-in-progress: true

env:
  GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}
  MISE_EXPERIMENTAL: true

jobs:
  ci:
    runs-on: ubuntu-latest
    timeout-minutes: 10
    steps:
      - uses: actions/checkout@v4
      - uses: jdx/mise-action@v2
      # git ignores the dependencies, so CI restores them.
      - run: nvl install --frozen
      - run: nvl run ci
"##),
    (".gitignore", r##"dist/
nvelope.local.json
"##),
    (".emmyrc.json", r##"{
  "$schema": "https://raw.githubusercontent.com/EmmyLuaLs/emmylua-analyzer-rust/refs/heads/main/crates/emmylua_code_analysis/resources/schema.json",
  "runtime": {
    "version": "LuaJIT"
  },
  "workspace": {
    "ignoreDir": [
      "dist"
    ],
    "library": [
      "$VIMRUNTIME"
    ]
  }
}
"##),
    // lua-language-server skips the files git ignores, which hides the outputs
    // `nvl build` writes and the vendored dependencies.
    (".luarc.json", r##"{
  "$schema": "https://raw.githubusercontent.com/LuaLS/vscode-lua/master/setting/schema.json",
  "workspace.useGitIgnore": false,
  "workspace.ignoreDir": ["dist", ".git"]
}
"##),
    (".nvim.lua", r##"-- Neovim runs this file when 'exrc' is set and you `:trust` it.

-- `:make` checks the types and lists the errors and warnings in the quickfix
-- window.
vim.o.makeprg = 'mise exec -- nvl check'
vim.o.errorformat = '%f:%l:%c: %trror: %m,%f:%l:%c: %tarning: %m'

-- Each time you save a Lua file of the project, this runs `nvl build` and
-- reloads each module that the build rewrote, so a types module follows the
-- annotations.
local root = vim.fn.getcwd()

vim.api.nvim_create_autocmd('BufWritePost', {
  group = vim.api.nvim_create_augroup('@NAME@.build', {}),
  pattern = root .. '/lua/*.lua',
  callback = function()
    local cmd = { 'mise', 'exec', '--', 'nvl', 'build' }
    vim.system(cmd, { cwd = root, text = true }, function(result)
      vim.schedule(function()
        if result.code ~= 0 then return vim.notify(result.stderr or '', vim.log.levels.ERROR) end
        for path in (result.stdout or ''):gmatch 'built lua/(%S+)%.lua' do
          local loaded = package.loaded[path:gsub('/init$', ''):gsub('/', '.')]
          if type(loaded) == 'table' then
            for key, value in pairs(dofile(root .. '/lua/' .. path .. '.lua')) do
              loaded[key] = value
            end
          end
        end
      end)
    end)
  end,
})
"##),
    ("lua/@NAME@.lua", r##"local M = {}

--- @return string
function M.hello() return 'hello from @NAME@' end

return M
"##),
    ("spec/@NAME@_spec.lua", r##"local Test = require 'nvl.test'
local describe, it, assert = Test.describe, Test.it, Test.assert

local M = require '@NAME@'

describe('@NAME@', function()
  it('says hello', function() assert.equal(M.hello(), 'hello from @NAME@') end)
end)
"##),
];

const TEST_ALL: &str = "nvl run --neovim 0.10.4,0.11.7,0.12.6,0.13.0,nightly test";

const SCRIPTS: &[(&str, &str)] = &[
    ("fmt", "nvl fmt"),
    ("fmt:check", "nvl fmt --check"),
    ("lint", "nvl check"),
    ("test", "nvl test"),
    ("test:all", TEST_ALL),
    ("test:coverage", "nvl run test -- --coverage"),
    ("ci", "nvl run fmt:check && nvl run lint && nvl run test:all"),
];

/// The name for a project in the working directory: `foo` for `foo.nvim` and `nvim-foo`.
fn default_name() -> Result<String> {
    let dir = files::absolute(Path::new("."))?;
    let name = dir.rsplit('/').next().unwrap_or(&dir);
    let name = name.strip_suffix(".nvim").unwrap_or(name);
    Ok(name.strip_prefix("nvim-").unwrap_or(name).to_string())
}

/// The branch that a new project is written on. Users install another one.
const SOURCE: &str = "src";

/// Where the releases of a new project go.
pub enum Releases {
    /// The project is on the branch `src`, and `nvl publish` releases to `line`.
    Ready { line: String },
    /// The repository has commits, so `line` may be what users install today. Without the
    /// files of `vendor/` in git, their next update would break.
    Off { line: String },
}

fn current_branch() -> Option<String> {
    git::ask(&["symbolic-ref", "--short", "--quiet", "HEAD"])
}

/// Puts a repository without commits on the branch `src`. Its first branch is then still only a
/// name, and that name says where users expect the releases.
fn start_source(first: Option<String>) -> Result<Releases> {
    let line = first.filter(|first| first != SOURCE).unwrap_or_else(|| "main".to_string());
    git::tell(&["symbolic-ref", "HEAD", &format!("refs/heads/{SOURCE}")])?;
    Ok(Releases::Ready { line })
}

/// The value of `publish` in the manifest for releases to `line`.
pub fn publish_settings(line: &str) -> Value {
    if line == "main" { json!({}) } else { json!({ "line": line }) }
}

/// Chooses the branches of the project, or nothing when git is missing or when the project is
/// in a folder of a bigger repository, whose branches are not the project's.
fn choose_branches() -> Result<Option<Releases>> {
    if git::ask(&["--version"]).is_none() {
        return Ok(None);
    }
    if git::ask(&["rev-parse", "--is-inside-work-tree"]).is_none() {
        git::tell(&["init", "-q"])?;
        return start_source(git::ask(&["config", "init.defaultBranch"])).map(Some);
    }
    if git::ask(&["rev-parse", "--show-prefix"]).is_some() {
        return Ok(None);
    }
    if git::ask(&["rev-list", "--all", "--max-count=1"]).is_none() {
        return start_source(current_branch()).map(Some);
    }
    let default = git::ask(&["symbolic-ref", "--short", "--quiet", "refs/remotes/origin/HEAD"]);
    let default = default.and_then(|branch| Some(branch.strip_prefix("origin/")?.to_string()));
    let line = default.or_else(current_branch).unwrap_or_else(|| "main".to_string());
    Ok(Some(Releases::Off { line }))
}

pub struct Initialized {
    pub name: String,
    /// The paths that already existed, sorted.
    pub kept: Vec<String>,
    pub releases: Option<Releases>,
}

pub fn init(name: Option<String>) -> Result<Initialized> {
    // A manifest means that the project already exists, so every other file is the project's
    // own, not a scaffold to fill in.
    if Path::new("nvelope.json").exists() {
        bail!("nvelope.json already exists");
    }
    let name = name.map_or_else(default_name, Ok)?;
    let releases = choose_branches()?;
    let fill = |text: &str| text.replace("@NAME@", &name).replace("@VERSION@", VERSION);
    let scripts = SCRIPTS.iter().copied().collect::<BTreeMap<_, _>>();
    let mut manifest = json!({
        "$schema": format!("{RELEASES}/nvelope.schema.json"),
        "name": name,
        "libs": ["neovim"],
        "scripts": scripts,
    });
    if let Some(Releases::Ready { line }) = &releases {
        manifest["publish"] = publish_settings(line);
        // Users install the plain Lua that `publish` writes, so each Neovim tests that.
        manifest["scripts"]["test:all"] = json!(format!("{TEST_ALL} -- --lower"));
    }
    write_json(Path::new("nvelope.json"), &manifest)?;

    let mut kept = Vec::new();
    for (path, template) in TEMPLATES {
        let path = fill(path);
        if Path::new(&path).exists() {
            kept.push(path);
        } else {
            files::write(Path::new(&path), fill(template).as_bytes())?;
        }
    }
    kept.sort();
    // Without it, `install --frozen` in CI finds files that nobody committed.
    deps::sync(deps::SyncOptions::default())?;
    Ok(Initialized { name, kept, releases })
}
