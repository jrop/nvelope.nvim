--- `init`: scaffold a project in the cwd.
local deps = require 'nvelope.deps'
local files = require 'nvelope.files'
local git = require 'nvelope.git'
local version = require 'nvelope.version'

local M = {}

--- Every scaffold gets the same runner, so a project's first `nvl run ci`
--- does not depend on the day it was created.
M.TEST_REF = 'v0.3.0'

--- Each template is keyed by its path. `@NAME@` stands for the project name,
--- and `@VERSION@` for the nvelope that ran `init`. Both tokens are plain
--- text to Lua patterns, tera, and the shell, so a template can contain any of
--- their syntax.
--- @type table<string, string>
local TEMPLATES = {
  ['mise.toml'] = [=[
# The tools this project runs on. Its scripts are in nvelope.json: `nvl run` lists them.

# Both emmylua tools ship in one GitHub release, and mise lists each repository
# once, so an alias gives each tool its own name and install directory.
[tool_alias]
emmylua_check = "github:EmmyLuaLs/emmylua-analyzer-rust"
emmylua_ls = "github:EmmyLuaLs/emmylua-analyzer-rust"

[tools]
"aqua:neovim/neovim" = "0.12.6"
"github:jrop/nvelope.nvim" = "@VERSION@"

[tools.emmylua_check]
version = "0.25.1"
bin = "emmylua_check"
platforms.linux-x64 = { asset_pattern = "emmylua_check-linux-x64.tar.gz" }
platforms.macos-arm64 = { asset_pattern = "emmylua_check-darwin-arm64.tar.gz" }
platforms.macos-x64 = { asset_pattern = "emmylua_check-darwin-x64.tar.gz" }

[tools.emmylua_ls]
version = "0.25.1"
bin = "emmylua_ls"
platforms.linux-x64 = { asset_pattern = "emmylua_ls-linux-x64.tar.gz" }
platforms.macos-arm64 = { asset_pattern = "emmylua_ls-darwin-arm64.tar.gz" }
platforms.macos-x64 = { asset_pattern = "emmylua_ls-darwin-x64.tar.gz" }
]=],

  -- CI runs the same `ci` script a contributor runs locally, so the workflow
  -- never drifts from nvelope.json. mise installs the `github:` tools through the
  -- GitHub API, which rate-limits anonymous runners, so the job passes its
  -- token.
  ['.github/workflows/ci.yaml'] = [=[
# yaml-language-server: $schema=https://json.schemastore.org/github-workflow.json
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
]=],

  ['.gitignore'] = [=[
dist/
nvelope.local.json
]=],

  ['.emmyrc.json'] = [=[
{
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
]=],

  -- lua-language-server skips the files git ignores, which hides the outputs
  -- `nvl build` writes and the vendored dependencies.
  ['.luarc.json'] = [=[
{
  "$schema": "https://raw.githubusercontent.com/LuaLS/vscode-lua/master/setting/schema.json",
  "workspace.useGitIgnore": false,
  "workspace.ignoreDir": ["dist", ".git"]
}
]=],

  ['.nvim.lua'] = [=[
-- Neovim runs this file when 'exrc' is set and you `:trust` it.

-- `:make` checks the types and lists the findings in the quickfix window.
vim.o.makeprg = 'mise exec -- nvl check'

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
]=],

  ['lua/@NAME@.lua'] = [=[
local M = {}

--- @return string
function M.hello() return 'hello from @NAME@' end

return M
]=],

  ['spec/@NAME@_spec.lua'] = [=[
local Test = require '@NAME@.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local M = require '@NAME@'

describe('@NAME@', function()
  it('says hello', function() assert.equal(M.hello(), 'hello from @NAME@') end)
end)
]=],
}

--- @type nvelope.scripts.Scripts
local SCRIPTS = {
  fmt = 'nvl fmt',
  ['fmt:check'] = 'nvl fmt --check',
  lint = 'emmylua_check --warnings-as-errors .',
  test = 'nvl build && nvim --clean -l lua/@NAME@/vendor/test.lua',
  ['test:all'] = 'nvl run --neovim 0.10.4,0.11.7,0.12.6,0.13.0,nightly test',
  ['test:coverage'] = 'nvl run test -- --coverage',
  ci = 'nvl run fmt:check && nvl run lint && nvl run test:all',
}

--- @param name string?
--- @return string name, string[] kept the paths that already existed, sorted
function M.init(name)
  -- A manifest means the project already exists, so every other file is
  -- the project's own, not a scaffold to fill in.
  if files.read 'nvelope.json' then error('nvl: nvelope.json already exists', 0) end
  git.init_repository()
  name = name or vim.fs.basename(vim.fn.getcwd()):gsub('%.nvim$', ''):gsub('^nvim%-', '')
  --- @param s string
  local function fill(s) return (s:gsub('@NAME@', name):gsub('@VERSION@', version)) end
  -- The manifest lists test.nvim before anything is cloned, so when the clone
  -- fails, a plain `install` finishes the scaffold.
  files.write_json('nvelope.json', {
    name = name,
    dev_dependencies = { test = { repo = 'jrop/test.nvim', ref = M.TEST_REF, entry = 'test' } },
    scripts = vim.tbl_map(fill, SCRIPTS),
  })
  local kept = {}
  for path, template in pairs(TEMPLATES) do
    path = fill(path)
    if files.read(path) then
      kept[#kept + 1] = path
    else
      files.write(path, fill(template))
    end
  end
  table.sort(kept)
  local ok, err = pcall(deps.sync)
  if not ok then error(('%s\nnvl: run `nvl install` to finish'):format(err), 0) end
  return name, kept
end

return M
