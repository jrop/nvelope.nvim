//! `init`: makes a project in the working directory.
use crate::manifest::{Dependency, Manifest, write_json};
use crate::bundle::Settings;
use crate::{Error, Result, VERSION, bail, deps, files, git};
use serde_json::json;
use std::path::Path;

/// Every scaffold gets the same runner, so a project's first `nvl run ci` does not depend on
/// the day it was created.
pub const TEST_REF: &str = "v0.3.0";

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
      # git ignores the dev dependencies, so CI restores them, and fails if a
      # tracked file no longer matches the lock.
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
    ("spec/@NAME@_spec.lua", r##"local Test = require '@NAME@.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local M = require '@NAME@'

describe('@NAME@', function()
  it('says hello', function() assert.equal(M.hello(), 'hello from @NAME@') end)
end)
"##),
];

const SCRIPTS: &[(&str, &str)] = &[
    ("fmt", "nvl fmt"),
    ("fmt:check", "nvl fmt --check"),
    ("lint", "nvl check"),
    ("test", "nvl build && nvim --clean -l lua/@NAME@/vendor/test.lua"),
    ("test:all", "nvl run --neovim 0.10.4,0.11.7,0.12.6,0.13.0,nightly test"),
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

/// Returns the project's name, and the paths that already existed, sorted.
pub fn init(name: Option<String>) -> Result<(String, Vec<String>)> {
    // A manifest means that the project already exists, so every other file is the project's
    // own, not a scaffold to fill in.
    if Path::new("nvelope.json").exists() {
        bail!("nvelope.json already exists");
    }
    git::init_repository()?;
    let name = name.map_or_else(default_name, Ok)?;
    let fill = |text: &str| text.replace("@NAME@", &name).replace("@VERSION@", VERSION);
    // The manifest lists test.nvim before anything is cloned, so when the clone fails, a plain
    // `install` finishes the scaffold.
    let mut manifest = Manifest::default();
    let test = Dependency {
        repo: "jrop/test.nvim".to_string(),
        reference: Some(TEST_REF.to_string()),
        settings: Settings { entry: Some("test".to_string()), ..Settings::default() },
    };
    manifest.dev_dependencies.insert("test".to_string(), test);
    let mut manifest = manifest.sections_to_json(|_| false);
    let scripts = SCRIPTS.iter().map(|(script, command)| (script.to_string(), json!(fill(command))));
    manifest.insert("name".to_string(), json!(name));
    manifest.insert("libs".to_string(), json!(["neovim"]));
    manifest.insert("scripts".to_string(), scripts.collect());
    write_json(Path::new("nvelope.json"), &manifest.into())?;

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
    deps::sync(deps::SyncOptions::default())
        .map_err(|Error(message)| Error(format!("{message}\nnvl: run `nvl install` to finish")))?;
    Ok((name, kept))
}
