# How-to guides

These guides show how to accomplish a specific task. They assume you know what
you want to do. If you are new to nvelope, start with the
[tutorial](../README.md#tutorial-from-an-empty-folder-to-a-release). For commands and
options, see the [reference](reference.md). For background, see the
[explanation](explanation.md).

## Install nvelope

### With one command

This line puts the latest release at `~/.local/bin/nvl`, after it checks the
download against its checksum:

```sh
curl -fsSL https://github.com/jrop/nvelope.nvim/releases/latest/download/install.sh | sh
```

On Windows, run it in the shell that comes with Git.

To move it to a newer release later, run:

```sh
nvl self-update
```

A copy of nvl 0.7 or older is a Lua file, and it cannot replace itself with a
newer release. Run the first line once instead.

### With mise

```sh
mise use -g github:jrop/nvelope.nvim
```

Or pin a version in `mise.toml`, as `nvl init` does. mise picks the file for your
platform, and verifies its checksum.

### From a GitHub release

A release has one file per platform: `nvl-linux-x64`, `nvl-linux-arm64`,
`nvl-macos-x64`, `nvl-macos-arm64`, `nvl-windows-x64.exe`, and
`nvl-windows-arm64.exe`. Download the file and its checksum, verify the checksum, and
install it:

```sh
base="https://github.com/jrop/nvelope.nvim/releases/latest/download"
curl -fsSLO "$base/nvl-linux-x64"
curl -fsSLO "$base/nvl-linux-x64.sha256"
sha256sum -c nvl-linux-x64.sha256   # or: shasum -a 256 -c nvl-linux-x64.sha256
install -m 755 nvl-linux-x64 ~/.local/bin/nvl
```

### From a checkout

nvelope is a Rust program, so a checkout needs [Rust](https://rustup.rs) and a C
compiler:

```sh
git clone https://github.com/jrop/nvelope.nvim
cd nvelope.nvim
cargo build --release
./target/release/nvl --help
```

To work on nvelope itself, see [Develop nvelope](#develop-nvelope).

### Move a project from nvl 0.7 or older

1. Add `"libs": ["neovim"]` to `nvelope.json`. Without it, `nvl check` knows only
   LuaJIT, and reports each `vim` as an unknown global. See
   [Libraries](reference.md#libraries).
2. Take `vim` out of the [build scripts](#generate-a-module-with-a-build-script), which
   now run without Neovim.

## Start a new project

Run `init` in an empty directory:

```sh
mkdir foo.nvim && cd foo.nvim
nvl init
mise install
nvl run ci
```

`init` names the project `foo`, runs `git init` when git is installed, writes
`lua/foo.lua` with a spec, installs test.nvim as a dev dependency, and writes a
`mise.toml` that pins the tools. The scripts in `nvelope.json` format, type-check,
and test the project, and `nvl run` lists them. To test against other Neovim
versions, edit the `test:all` script. See [`init`](reference.md#init) and
[`run`](reference.md#run).

## Test a project

Write the cases in files that end in `_spec.lua` under `spec/`:

```lua
-- spec/words_spec.lua
local Test = require 'nvl.test'
local describe, it, assert = Test.describe, Test.it, Test.assert

describe('words', function()
  it('splits a line', function()
    assert.deep_equal(require('myplugin.words').split 'a b', { 'a', 'b' })
  end)
end)
```

Then run them:

```sh
nvl test                           # everything in spec/
nvl test spec/words_spec.lua       # one file
nvl test --filter 'splits'         # the cases with this text in their name
nvl test --neovim 0.10.4,nightly   # on other versions of Neovim
```

`nvl.test` needs no dependency: `nvl test` supplies it. A project with `neovim` in
`libs` runs its specs in Neovim, and any other project runs them in the LuaJIT inside
`nvl`. See [`test`](reference.md#test) for each assertion and option.

In Neovim, a spec can also drive a second editor, as a person would:

```lua
local Nvim = require('nvl.test.neovim').Nvim

it('types a word', function()
  local nv = Nvim.start { columns = 40, rows = 10 }
  nv:input 'ihello<Esc>'
  assert.contains(assert(nv:screen()[1]), 'hello')
  nv:stop()
end)
```

To test a source with syntax that an older Neovim cannot load, such as `a?.b ?? c`, add
`--lower`. The specs then run on plain Lua, as [`nvl publish`](#publish-a-plugin-from-its-source-branch)
ships it:

```sh
nvl test --neovim 0.10.4 --lower
```

To see which lines the specs never run, add `--coverage`:

```sh
nvl test --coverage
```

The report lists each file below `lua/` with the lines that it missed. Lines that run in a
Neovim that a spec starts count, too. To leave out code that the specs cannot run, put it
between two markers, and say why:

```lua
-- Only Windows runs this.
-- luacov: disable
local function drive_of(path) return path:match '^%a:' end
-- luacov: enable
```

## Publish a plugin from its source branch

`nvl publish` keeps two kinds of branch apart. The branch `src` holds what you write, and
`main` holds what users install: plain Lua, with the dependencies and the generated files.

To move a plugin to this:

1. Start the source branch from the current one: `git switch -c src`.
2. Add `"publish": {}` to `nvelope.json`. When users install from another branch than
   `main`, name it: `"publish": { "line": "master" }`.
3. Run `nvl install`. It prints the commands that untrack `vendor/` and the generated
   files. Run them, and add the generated files, such as `/lua/myplugin/types.lua`, to
   `.gitignore`.
4. Commit. In CI, run `nvl install --frozen` before the checks.

After a clone or a pull, run `nvl install`, as you run `npm install` in a Node.js project.

To release:

```sh
nvl publish v0.3.0 --dry-run    # show what would happen
nvl publish v0.3.0
git push origin main v0.3.0 src/v0.3.0
```

`publish` prints the last command for you, because it never pushes. Until you push, you can
look at the result with `git show main`, and undo it with git. Fetch first when others
publish too, because `publish` follows what git fetched last.

To fix an old release, start from its source:

```sh
git switch -c src-0.2 src/v0.2.13
# fix it, and commit
nvl publish v0.2.14             # goes to the line v0.2, and main stays as it is
```

To let people try something before its release, name a line for it. Without a version it
gets no tag:

```sh
nvl publish --line next
```

Keep `main` as the default branch on GitHub, because plugin managers install that one. Open
pull requests against `src`. See [`publish`](reference.md#publish) for each rule.

## Bundle a plugin

From the root of the plugin you want to bundle:

```sh
nvl bundle myplugin
```

With the default options, this scans `lua/` and writes `dist/myplugin.lua`,
which returns `myplugin`'s value. Load the generated file directly:

```lua
local myplugin = dofile('dist/myplugin.lua')
```

Or copy it into a `lua/` directory and load it with `require`:

```sh
mkdir -p ~/.local/share/nvim/site/lua
cp dist/myplugin.lua ~/.local/share/nvim/site/lua/myplugin.lua
```

To use a different module, source root, or output path:

```sh
nvl bundle entry --root src --out build/entry.lua
```

## Bundle a library with several entry points

Leave out the module name:

```sh
nvl bundle
```

The output is named after the one package under `lua/`, such as
`dist/myplugin.lua`, and returns a registry with one lazy loader per module.
Index it with a literal module id, so the language server keeps that module's
type:

```lua
local bundle = require 'myplugin'
local core = bundle['myplugin.core']()
```

Pass `--out` when `lua/` holds more than one package.

## Build an executable bundle

Pass `--bin` when the bundle is a program rather than a library. An example is
a command-line tool whose entry exports `main`:

```sh
nvl bundle mycli --bin --out dist/mycli
./dist/mycli --help
```

The output starts with a shebang and a modeline, carries the executable bit,
and returns the entry module's value. The entry module must detect when it is
the main script, typically by comparing `debug.getinfo(1, 'S').source` with
`arg[0]`; the generated file does not add a second guard. Requiring the same
file returns the entry's exports without running its main path.

## Exclude tests and vendor files

Repeat `--exclude` for each path pattern you want to skip:

```sh
nvl bundle myplugin \
  --exclude '**/_test/**' \
  --exclude '**/vendor/**'
```

Patterns match both the path from the current directory and the path relative
to the source root, so `lua/vendor/**` and `vendor/**` select the same files.

## Set build-time values

Read a setting through a name that is safe when nothing defines it, and define
it when you build. `vim.g` suits this, because an unset key reads as `nil`:

```lua
-- lua/myplugin/env.lua
return vim.g.myplugin_env or 'development'
```

```sh
nvl bundle myplugin --define 'vim.g.myplugin_env="production"'
```

The source keeps working unbundled, where the module returns `'development'`,
and the bundle contains `return "production" or 'development'`. A branch on a
defined value is removed from the bundle when it can never run:

```lua
if vim.g.myplugin_env == 'production' then
  -- kept, as a `do ... end` block
else
  -- removed from the bundle
end
```
 The value is
Lua code, so a string needs its own quotes. See
[Defines](reference.md#defines) for every rule.

## Generate a module with a build script

Write a script named after the module it makes, with `.build.lua` in place
of `.lua`. It returns the module's data as a table, or its source as a string:

```lua
-- lua/myplugin/colors.build.lua
local colors = {}
for name, hex in pairs { red = 'ff0000', green = '00ff00', blue = '0000ff' } do
  colors[name] = tonumber(hex, 16)
end
return colors
```

1. Run `nvl build`. It writes `lua/myplugin/colors.lua`, which returns the
   table. Comments in the file make stylua leave it alone.
2. Require the module as usual: `require 'myplugin.colors'`.
3. Run `nvl bundle myplugin`. It runs the scripts first, and each read such
   as `colors.red` becomes a number in the bundle.

The script runs in the LuaJIT inside `nvl`, in the project directory, so it
can require the project's modules and read its files. It has no `vim`.

Commit the output, so that a plain `git clone` has it. In CI, run
`nvl build --check`, which fails when an output differs from what its script
returns. See [`build`](reference.md#build) for every rule.

## Stamp build metadata

Use the virtual module `<name>.vendor.nvl.build` to expose the build mode,
version, and commit. Add `"virtual": ["build"]` to `nvelope.json`, and run
`nvl install`, which writes the development implementation to
`lua/myplugin/vendor/nvl/build.lua`:

```lua
-- lua/myplugin/version.lua
local build = require 'myplugin.vendor.nvl.build'

return {
  mode = build.mode,
  version = build.version,
  commit = build.commit,
}
```

In the source tree, the module
reports `mode = 'development'`, `version = 'dev'`, and `commit = 'dev'`.

A production build reports `mode = 'production'`. It gets the version from
`git describe --tags --always --dirty` and the commit from the current HEAD.
The version drops a leading `v` before a digit, so tag `v0.2.0` reports
`0.2.0`. Outside a git checkout, it reports `version = '0.0.0'` and
`commit = 'unknown'`.

Direct field reads become string literals before dead-code removal, so a
branch such as `if build.mode == 'production' then ... end` disappears from a
production bundle. See
[Virtual modules](reference.md#virtual-modules) for details.

## Embed a file in the bundle

Use the virtual module `<name>.vendor.nvl.embed` to read a file in development
and embed its contents in a production build. Add `"virtual": ["embed"]` to
`nvelope.json`, and run `nvl install`, which writes the development
implementation to `lua/myplugin/vendor/nvl/embed.lua`:

```lua
-- lua/myplugin/queries.lua
local embed = require 'myplugin.vendor.nvl.embed'

return {
  highlights = embed.text('queries/highlights.scm'),
}
```

Source tests and
Neovim sessions that load the project from `lua/` read
`queries/highlights.scm` from disk.

`nvl bundle myplugin` reads the file at build time and replaces the call with a
string literal. The resulting bundle needs no query file at runtime. The same
happens when another project runs `nvl install` on a dependency that uses the
module.

The path must be a literal string and resolves from the project root. Commit
the generated development files under `vendor/nvl/`: the source requires them,
so a fresh clone runs only when they are there. See
[Virtual modules](reference.md#virtual-modules) for details.

## Check a value against its annotation

Use a types module to check a value against a LuaCATS class at runtime. The
annotation is the only definition of the type. A build script writes the
module:

```lua
-- lua/myplugin/types.build.lua
return require('nvl.types').generate()
```

```lua
-- lua/myplugin/init.lua
--- @class (exact) myplugin.Opts
--- @field name string
--- @field mode? 'n'|'v'

local types = require 'myplugin.types'

local M = {}

function M.setup(opts)
  opts = types.check(opts, 'myplugin.Opts')
  return opts.name
end

return M
```

1. Call `types.check(value, name)` where a value enters from outside. It
   returns the value, and the editor types the result as `myplugin.Opts`.
   Pass a third argument, such as `'setup opts'`, to name the value in the
   error in place of the class.
2. Run `nvl build`. It writes `lua/myplugin/types.lua` with a checker for
   each class that a check names.
3. Commit that file with the change.

Run `nvl build` again after you change an annotation or add a check. The
test scripts run it first. To have Neovim run it on each save, set `'exrc'`,
open the project, and `:trust` its `.nvim.lua`. That file also reloads the
rebuilt modules in the running session, and makes `:make` run `nvl check`.

A call with a bad value raises an error such as:

```text
lua/myplugin/init.lua:11: myplugin.Opts: .name: expected string, got 1
```

`nvl build` fails when a check passes a name that is not a literal string, or
names a class or alias it cannot check. See [Types](reference.md#types) for
the supported annotations.

## Check what a type cannot say

A type cannot say that a number is in a range or that a string is not empty.
Add that test with `types.refine`, in the module that defines the type:

```lua
--- @alias myplugin.Port integer

types.refine('myplugin.Port', function(n) return n >= 1 and n <= 65535 end, 'a port in 1..65535')

--- @class (exact) myplugin.Opts
--- @field port? myplugin.Port
```

1. Give the alias its type, here `integer`. The check of the type runs first,
   so the predicate gets only an integer.
2. Call `types.refine` at the top level of the module, so it runs when the
   module loads.
3. Run `nvl build`.

`types.check({ port = 0 }, 'myplugin.Opts', 'setup opts')` now raises
`setup opts: .port: expected a port in 1..65535, got 0`.

To accept only objects that a module makes, refine a class with the
module's own test: `types.refine('myplugin.Path', Path.is, 'a path from
myplugin.path()')`. A refined class runs only that test. A module that checks
`myplugin.Path` must require the path module first, so that the refinement
has run. See [Refinements](reference.md#refinements) for the details.

## Vendor a dependency

Install a dependency from a tag of its repository, naming the module you want
it to return:

```sh
nvl install jrop/args.nvim@v0.1.0 args
```

nvelope clones the tag, writes one file per module of it under
a folder of `lua/<name>/vendor/` named after its repository, and writes
`lua/<name>/vendor/args.lua`,
which returns the `args` module, so your code loads it with:

```lua
local args = require 'myplugin.vendor.args'
```

Leave out the module to vendor a registry of every module in the dependency
instead; see [When to choose a registry](explanation.md#when-to-choose-a-registry).

`owner/repo` is shorthand for a GitHub repository. Any other host takes its git
URL, such as `https://codeberg.org/owner/dep.nvim@v1.0.0`. Pass `--as <alias>`
to choose a different file name, and `--force` to replace a file already in
`vendor/` that nvelope did not write. Commit `vendor/`, `nvelope.json`,
and `nvelope.lock.json` together. A project that uses `nvl publish` commits only the last
two; see [Publish a plugin from its source branch](#publish-a-plugin-from-its-source-branch).

## Vendor a test runner as a dev dependency

Install it with `--dev`, so your own specs can use it but nothing built from
your project ships it:

```sh
nvl install --dev me/test.nvim@v1.0.0 test
```

The file lands in `lua/<name>/vendor/test.lua` like any dependency, and the
manifest lists it under `dev_dependencies`. Run it on your specs:

```sh
nvim --clean -l lua/myplugin/vendor/test.lua spec/a_spec.lua
```

`nvl bundle` leaves the file out of your bundle, and a project that
vendors yours leaves it out of its copy. git ignores it too, so after cloning
the project, run `nvl install` once to restore it; in CI, run
`nvl install --frozen`, which restores it and fails if any tracked file differs
from the lock. To make it a regular dependency, install it again without
`--dev`. See [Dev dependencies](reference.md#dev-dependencies).

## Run a specific Neovim version

Run it through nvl, which installs it first:

```sh
nvl nvim@0.10.4 --clean -c 'edit README.md'
```

To make it the `nvim` of the current shell, evaluate its exports:

```sh
eval "$(nvl nvim env 0.10.4)"
```

See [`nvim`](reference.md#nvim).

## Vendor an untagged repository

Name a branch after the `@` to follow it, or a full commit SHA to pin it:

```sh
nvl install owner/dep.nvim@main
nvl install owner/dep.nvim@3f9c2e1d4b6a8c0e2f4a6b8d0c2e4f6a8b0d2c4e
```

`update` moves a branch to its current head, and leaves a SHA where it is.

When the repository keeps its modules outside `lua/`, or ships files you don't
want, pass the same options `bundle` takes:

```sh
nvl install owner/dep.nvim@main dep --root src --exclude '**/_test/**'
```

`nvelope.json` records them, so a later `nvl install` builds the
dependency the same way.

## Vendor an unpublished plugin from the folder beside yours

Give the path from your project, starting with `../`, and a branch:

```sh
nvl install ../dep.nvim@main dep
```

The manifest and lock keep `../dep.nvim` as written, so the project installs on
any machine that has both checkouts side by side, including CI that checks out
`dep.nvim` one level up. nvelope builds the branch's newest commit, so commit
your changes in `dep.nvim` and run `nvl update dep` to vendor them. To try a
change before you commit it, see
[Try a change to a dependency before you commit it](#try-a-change-to-a-dependency-before-you-commit-it).
Once the plugin is published, install it as `owner/dep.nvim` instead.

## Try a change to a dependency before you commit it

Point the dependency at your checkout in `nvelope.local.json`, a file that only
your machine has. An example is a change to `guard.nvim` in the folder beside
your project:

1. Link the alias that `nvelope.json` already lists to the folder:

   ```sh
   nvl link guard ../guard.nvim
   ```

   This writes `{ "dependencies": { "guard": "../guard.nvim" } }` to
   `nvelope.local.json`, and vendors the files in `../guard.nvim` as they are
   now, including changes that you did not commit.
2. Edit `../guard.nvim`, then run `nvl install` to vendor the edit.
3. When you are done, run `nvl unlink guard`. This puts back the version that
   the lock records.

You can also edit `nvelope.local.json` by hand and run `nvl install`.

`nvelope.json` and the lock do not change, but the vendored files do, so do not
commit them while the override is in place. `nvl bundle` and
`nvl install --frozen` refuse to run until you remove it. Run
`nvl bundle --force` to bundle the overridden tree while you test it.

To try a branch instead of the working tree, give a ref:
`"guard": "../guard.nvim@my-branch"`. For the rules, see
[Local overrides](reference.md#local-overrides-nvelopelocaljson).

## Update dependencies

List what has a newer stable tag or branch head, then move to it:

```sh
nvl outdated
nvl update          # every dependency
nvl update args     # one dependency
```

`update` rewrites the tags in `nvelope.json`, and branch commits in the
lock, so review the diff like any
other dependency bump. To drop a dependency, run `nvl remove args`.

## Show findings in your editor

`nvl lsp` is a language server that shows what `nvl check` finds, the type of the
name under the cursor, and the parameters of a call. It also completes names, goes to
definitions, renames, and formats. It needs `nvl` on your `PATH`. With Neovim 0.11 or
newer, add this to your `init.lua`:

```lua
vim.lsp.config('nvl', {
  cmd = { 'nvl', 'lsp' },
  filetypes = { 'lua' },
  root_markers = { 'nvelope.json' },
  workspace_required = true,
})
vim.lsp.enable 'nvl'
```

The server then starts only in projects that have an `nvelope.json`. Save a file
to see its findings, press `K` for the type of a name, and press `<C-]>` to go to its
definition. In insert mode, `<C-s>` shows the parameters of the call. `grn` renames the
name under the cursor, `gO` lists the symbols of the file, and `:lua vim.lsp.buf.format()`
formats it. `K` also works on the types, the names, and the tags of an annotation.

The server also tells Neovim what each word is, and Neovim colors the code and the
annotations with it. You do not have to set this up. To change a color, set a highlight
group such as `@lsp.type.parameter.lua`.

To format each file when you save it:

```lua
vim.api.nvim_create_autocmd('BufWritePre', {
  pattern = '*.lua',
  callback = function(event) vim.lsp.buf.format({ bufnr = event.buf, name = 'nvl' }) end,
})
```

A completion plugin that reads language servers, such as blink.cmp, shows the
completions without more setup. Without a plugin, press `<C-x><C-o>`, or let Neovim
open the menu after a `.` or a `:`:

```lua
vim.api.nvim_create_autocmd('LspAttach', {
  callback = function(event)
    vim.lsp.completion.enable(true, event.data.client_id, event.buf, { autotrigger = true })
  end,
})
```

To highlight each use of the name under the cursor when the cursor rests:

```lua
vim.api.nvim_create_autocmd('LspAttach', {
  callback = function(event)
    local buf = event.buf
    vim.api.nvim_create_autocmd('CursorHold', {
      buffer = buf,
      callback = function() vim.lsp.buf.document_highlight() end,
    })
    vim.api.nvim_create_autocmd({ 'CursorMoved', 'CursorMovedI' }, {
      buffer = buf,
      callback = function() vim.lsp.buf.clear_references() end,
    })
  end,
})
```

Another Lua language server reports many of the same mistakes. To use only `nvl`
in one project, turn the other one off in the project's `.nvim.lua`:

```lua
vim.lsp.config('emmylua_ls', { filetypes = {} })
```

Neovim reads that file when `vim.o.exrc` is true and you allowed the file with
`:trust`.

See [`lsp`](reference.md#lsp).

## Teach a coding agent to use nvelope

Save the skill that `nvl` carries in your agent's skill folder. For Claude
Code:

```sh
mkdir -p ~/.claude/skills/nvelope
nvl skill > ~/.claude/skills/nvelope/SKILL.md
```

Run the command again after `nvl self-update`, so the skill matches the new
release. See [`skill`](reference.md#skill).

## Develop nvelope

You need [Rust](https://rustup.rs), a C compiler, `git`, and Neovim. `mise install`
installs the pinned Neovim and the last release of `nvl`. The tests that run compiled output also need PUC Lua 5.1 as
`lua5.1`, or as a `lua` that reports 5.1. Install it from your system's packages, such
as `lua5.1` on Debian and Ubuntu or `lua51` on Arch.

```sh
cargo build --release
cargo test
```

The checks are scripts in `nvelope.json`. Run them with the `nvl` of the checkout, for
example `cargo run --release -- run lint`:

| Script      | Purpose                                                                  |
| ----------- | ------------------------------------------------------------------------ |
| `fmt`       | Format the Lua sources that `nvl` carries.                               |
| `fmt:check` | Check their formatting without changing files.                           |
| `lint`      | Run `nvl check` on them, and clippy on the Rust code.                    |
| `test`      | Run `cargo test`.                                                        |
| `test:all`  | The same on Neovim 0.10.4, 0.11.7, 0.12.6, 0.13.0, and nightly in turn.  |
| `ci`        | `fmt:check`, `lint`, and `test:all`.                                     |

To run some of the tests, name a part of their path, such as
`cargo test --test cli deps::`.

When you open Neovim in the checkout, `.nvim.lua` starts the checkout's `nvl lsp`
in place of `emmylua_ls` and `lua_ls`. Run `cargo build --release` first, and run
`:trust` on the file. The server keeps the code that it started with, so after you
change the server or the checker, build again and restart Neovim.

## Publish a release

Only a maintainer can publish a release, because it is public. Push a `v*` tag:

```sh
git tag v0.1.0
git push origin v0.1.0
```

CI then makes the release in three steps:

1. It creates the release as a draft, which only maintainers see.
2. It runs the `ci` script, and builds and tests `nvl` on each platform. Each platform adds
   its file to the draft when its tests pass. Each file reports the version of the tag.
3. When all of that passed, it adds the checksums and `install.sh`, and publishes the draft.

A run that fails leaves the draft. When the cause was not the code, such as a job that
timed out, choose "Re-run failed jobs" on GitHub: only those platforms build again, and the
draft is then published. When the code is wrong, delete the draft, fix the problem, and push
a new tag.

You can publish the draft yourself before every platform has finished. The other platforms
still add their files. The checksums and `install.sh` come last, so the install command and
`nvl self-update` do not work with that release until all of it passed.
