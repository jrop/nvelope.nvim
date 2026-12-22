# How-to guides

These guides show how to accomplish a specific task. They assume you know what
you want to do. If you are new to nvelope, start with the
[tutorial](../README.md#tutorial-build-your-first-bundle). For commands and
options, see the [reference](reference.md). For background, see the
[explanation](explanation.md).

## Install nvelope

### With one command

This line puts the latest release at `~/.local/bin/nvl`:

```sh
mkdir -p ~/.local/bin && curl -fsSL https://github.com/jrop/nvelope.nvim/releases/latest/download/nvl -o ~/.local/bin/nvl && chmod +x ~/.local/bin/nvl
```

To move it to a newer release later, run:

```sh
nvl self-update
```

### With mise

```sh
mise use -g 'github:jrop/nvelope.nvim@0.6.1'
```

Or pin it in `mise.toml`, as `nvl init` does:

```toml
[tools]
"github:jrop/nvelope.nvim" = "0.6.1"
```

mise downloads the release's `nvl.tar.gz`, verifies it against
`nvl.tar.gz.sha256`, and puts `nvl` on `PATH`. Releases before 0.6.1 lack
the tarball, so mise cannot install them.

### From a GitHub release, with its checksum

Download the executable and its checksum, verify the checksum, and install it:

```sh
version=v0.6.1
base="https://github.com/jrop/nvelope.nvim/releases/download/$version"
curl -fsSLo nvl "$base/nvl"
curl -fsSLo nvl.sha256 "$base/nvl.sha256"
sha256sum -c nvl.sha256   # or: shasum -a 256 -c nvl.sha256
install -m 755 nvl ~/.local/bin/nvl
```

The asset has no `.lua` extension. It carries a modeline, so it still uses Lua
syntax highlighting when you open it in Neovim.

### From a checkout

A checkout runs directly through Neovim:

```sh
git clone https://github.com/jrop/nvelope.nvim
cd nvelope.nvim
nvim --clean -l lua/nvelope.lua --help
```

For development, install the pinned tools as described in
[Develop nvelope](#develop-nvelope).

To bundle another project from a checkout, point Neovim at the script:

```sh
nvim --clean -l /path/to/nvelope/lua/nvelope.lua bundle myplugin
```

The script is executable, so the direct form also works:

```sh
./lua/nvelope.lua bundle myplugin
```

### As a vendored file

Copy `lua/nvelope.lua` and the `lua/nvelope/` directory into the
project that needs them, preserving their relative layout. The directory holds
the vendored argument parser that the entry requires. Run the entry with
`nvim --clean -l`, or build a self-contained executable as described in
[Build an executable bundle](#build-an-executable-bundle). Keep the files
outside the source root, because every `.lua` file below the source root is
bundled.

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
for _, name in ipairs { 'red', 'green', 'blue' } do
  colors[name] = vim.api.nvim_get_color_by_name(name)
end
return colors
```

1. Run `nvl build`. It writes `lua/myplugin/colors.lua`, which returns the
   table, and lists the file in the project's `.gitignore`. Comments in the
   file make stylua leave it alone.
2. Require the module as usual: `require 'myplugin.colors'`.
3. Run `nvl bundle myplugin`. It runs the scripts first, and each read such
   as `colors.red` becomes a number in the bundle.

The script runs in its own `nvim --clean -l`, in the project directory, so it
can require the project's modules and read its files.

To commit the output, so that a plain `git clone` has it, add it with
`git add -f lua/myplugin/colors.lua`. `nvl build` then leaves it out of
`.gitignore`. In CI, run `nvl build --check`, which fails when a committed
output differs from what its script returns. See [`build`](reference.md#build)
for every rule.

## Stamp build metadata

Use the virtual module `<name>.vendor.nvl.build` to expose the build mode,
version, and commit:

```lua
-- lua/myplugin/version.lua
local build = require 'myplugin.vendor.nvl.build'

return {
  mode = build.mode,
  version = build.version,
  commit = build.commit,
}
```

Run `nvl install` once so nvelope generates the development implementations
under `lua/myplugin/vendor/nvl/`, including `build.lua`. In the source tree it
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
and embed its contents in a production build:

```lua
-- lua/myplugin/queries.lua
local embed = require 'myplugin.vendor.nvl.embed'

return {
  highlights = embed.text('queries/highlights.scm'),
}
```

Run `nvl install` once so nvelope generates the development implementations
under `lua/myplugin/vendor/nvl/`, including `embed.lua`. Source tests and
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
--- @nvl no-ignore
return require('myplugin.vendor.nvl.types').generate()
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
3. Commit that file with the change. The `--- @nvl no-ignore` line keeps it
   out of `.gitignore`.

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

## Use the bundler from Lua

When the repository's `lua/` directory is on `package.path`, require the module
and call `bundle`:

```lua
local Nvelope = require 'nvelope'

local result = Nvelope.bundle {
  entry = 'myplugin',
  root = 'lua',
  out = 'dist/myplugin.lua',
}

-- result = {
--   out = 'dist/myplugin.lua',
--   entry = 'myplugin',
--   modules = 12,
-- }
```

`bundle` raises on failure. The process boundary around it is private; the
script and `--bin` bundles are the supported ways to get the printed summary,
stderr errors, and exit status 1 on failure. See the
[Programmatic API](reference.md#programmatic-api).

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
and `nvelope.lock.json` together.

## Vendor every dependency as one file

Set `storage` to `bundle` in `nvelope.json`, then run `install` with no
spec, which rebuilds every dependency as one self-contained file in
`lua/<name>/vendor/`:

```json
{ "name": "myplugin", "storage": "bundle", "dependencies": {} }
```

```sh
nvl install
```

Set it back to `fs`, or remove it, to return to one file per module; see
[Storage](reference.md#storage).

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

## Migrate a project from nvim-bundle

Run the new release's `migrate` in the project, through mise so nothing else
needs installing. Install it first, because `mise exec` skips installing a
missing version when mise's `exec_auto_install` setting is off:

```sh
mise install 'github:jrop/nvelope.nvim@0.6.1'
mise exec 'github:jrop/nvelope.nvim@0.6.1' -- nvl migrate
```

It renames the manifest and lock, rebuilds the vendored files, and repins
`mise.toml`. Rewrite each line it lists as still naming nvim-bundle:

| Old line                     | New line                           |
| ---------------------------- | ---------------------------------- |
| `nvim-bundle build <args>`   | `nvl bundle <args>`                |
| `nvim-bundle <other> <args>` | `nvl <other> <args>`               |

`nvl build` is not the old `build`: it runs build scripts, and `nvl bundle`
makes the bundle, with the same arguments. Then review the diff and commit
it.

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

Install the pinned tools:

```sh
mise install
```

The parser specs that run compiled output need PUC Lua 5.1 as `lua5.1`, or as
a `lua` that reports 5.1. mise does not install it. Install it from your
system's packages, such as `lua5.1` on Debian and Ubuntu or `lua51` on Arch.
Without it, those specs are pending.

The checks are scripts in `nvelope.json`. Run them through the checkout, so they
use the `nvl` you are changing. An example is
`nvim --clean -l lua/nvelope.lua run lint`:

| Script          | Purpose                                                            |
| --------------- | ------------------------------------------------------------------ |
| `fmt`           | Format Lua sources with this checkout's `nvl fmt`.                 |
| `fmt:check`     | Check formatting without changing files.                           |
| `lint`          | Type-check with this checkout's `nvl check`.                       |
| `lint:all`      | Type-check with the types of each version in `test:all`, in parallel. |
| `test`          | Run the specs against Neovim 0.13.0, or the one `--neovim` names.  |
| `test:all`      | Run the specs against 0.10.4, 0.11.7, 0.12.6, 0.13.0, and nightly, in parallel, with 2 workers each. |
| `test:coverage` | Run the specs with line coverage of `lua/`.                        |
| `ci`            | Check that the build outputs are current, then run `fmt:check`, `lint:all`, and `test:all`. |
| `release`       | Publish the current tag. See [Publish a release](#publish-a-release). |

Run a single spec file, or only the cases whose name contains some text, with
the vendored test runner:

```sh
nvim --clean -l lua/nvelope/vendor/test.lua spec/define_spec.lua
nvim --clean -l lua/nvelope/vendor/test.lua --filter 'dev dependencies'
```

## Publish a release

Publishing requires a clean working tree, a `v*` tag at `HEAD` that has already
been pushed, and an authenticated `gh` CLI. Create the tag and run the release
script:

```sh
git tag v0.1.0
git push origin v0.1.0
nvim --clean -l lua/nvelope.lua run release
```

The script runs the `ci` script and bundles `lua/` into `dist/nvl` with
`--bin`. It passes `--define "vim.g.nvelope_version='<tag>'"`, so the
asset's `--version` names the release, while a checkout reports the fallback in
`lua/nvelope/version.lua`. The self-bundle inlines the vendored argument
parser, so the extensionless `nvl` asset stays a single file while also
being executable.
The script packs `nvl` into `nvl.tar.gz` as well, because mise installs a
release file only when its name carries a platform, an archive format, or the
repository's name, and `nvl` carries none of them. It writes a checksum for
each file and creates the GitHub release. It refuses
to publish when `HEAD` is not tagged, the tree is dirty, or the remote tag does
not exist.

This publishes a public release, so only a maintainer should run it.

## Troubleshoot a missing Lua parser

If the build stops with:

```text
nvl: Neovim Lua parser is required for static require resolution
```

use an official Neovim build, which includes the Lua parser, or install an
ABI-compatible Lua parser on the runtime path. The CLI runs with `--clean`, so
it does not load parsers from your user site directory.
