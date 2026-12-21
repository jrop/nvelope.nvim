---
name: nvelope
description: Use nvelope (the `nvl` command) in a Neovim plugin, library, or Lua app. It vendors Lua dependencies into lua/<name>/vendor/, bundles a source tree into one Lua file, runs build scripts, checks values against LuaCATS annotations at runtime, lints, and installs exact Neovim versions for tests. Use this skill when a project has nvelope.json, nvelope.lock.json, or lua/<name>/vendor/, or when you must add a Lua dependency to a Neovim project, ship a plugin as one file, or run specs on several Neovim versions.
---

# nvelope

nvelope is a package manager and bundler for the authors of Neovim plugins.
Its command is `nvl`, one Lua file that needs only Neovim. Run
`nvl <command> --help` for the exact options of a command. This skill tells
you how the parts fit and which mistakes to avoid.

## The model

A project vendors each dependency, i.e. it keeps its own copy, inside its own
module tree. An example is a plugin named `myplugin` that depends on args.nvim:

1. `nvl install jrop/args.nvim@v0.1.0 args` clones the repository, builds it
   from source, and writes it under `lua/myplugin/vendor/`.
2. The plugin loads it as `require 'myplugin.vendor.args'`. So users install
   only `myplugin`, and another plugin's copy of args cannot replace it.
3. `nvelope.json` records what the project asked for, and
   `nvelope.lock.json` records the exact commit and file hashes.

The project name, `<name>` below, is the `name` field of `nvelope.json`. It is
also the folder under `lua/`.

| Path | Owner | What to do with it |
| --- | --- | --- |
| `nvelope.json` | you, through `nvl` | Change it with `nvl install`, `remove`, `update`. Hand edits are allowed. Run `nvl install` after one. |
| `nvelope.lock.json` | `nvl` | Never edit it. Commit it. |
| `nvelope.local.json` | one machine | Overrides for local work. Never commit it. |
| `lua/<name>/vendor/` | `nvl` | Never edit a file in it. `nvl install` deletes files the lock does not record. |
| `lua/<name>/vendor/nvl/` | `nvl` | Development versions of the virtual modules. git ignores them. |
| `<module>.build.lua` | you | A build script. Its output is `<module>.lua`. Edit the script, never the output. |
| `dist/` | `nvl bundle` | Build output. git ignores it. |

## Rules for agents

- After a merge that conflicts in `nvelope.lock.json`, merge only
  `nvelope.json` by hand, then run `nvl install`. It writes a clean lock from
  the two sides.
- Run `nvl install` once after a clone, a pull, or a branch switch. git
  ignores the dev dependencies and the virtual modules, so a fresh clone has
  no test runner until then.
- In CI, run `nvl install --frozen`. It restores the git-ignored files, and it
  fails when a tracked file differs from the lock.
- Require a vendored dependency through the project's vendor path:
  `require 'myplugin.vendor.args'`. Never `require 'args'`.
- Write each `require` with a literal name, such as `require 'myplugin.util'`.
  The bundler links only literal requires. `require(name)` stays a runtime
  `require` that does not reach the bundled copy.
- Never edit, format, or delete files under `lua/<name>/vendor/` yourself.
  Use `nvl install`, `nvl remove`, `nvl update`, `nvl link`, or `nvl unlink`.
- Use `nvl -C <dir> <command>` to run in another project, in place of `cd`.
- Before you finish, run `nvl lint`, and run the project's own checks, which
  are usually `mise run ci` in a project that `nvl init` made.

## What kind of project is it?

Find the kind first, because the right commands differ.

- **A plugin** that people install. It consumes dependencies. Its vendored
  files are committed, so the repository works as a plugin without a build
  step. A single-file release comes from `nvl bundle myplugin`.
- **A library** that other projects vendor. Keep its test runner and other
  tools as dev dependencies, with `nvl install --dev`. Library code must never
  require its own dev dependencies, because a consumer's copy leaves them out.
  A consumer builds the library from source, so the library ships no build.
- **A Lua app or CLI** that runs with `nvim -l`. Ship it with
  `nvl bundle <entry> --bin`, which writes an executable file. The entry
  decides whether it is the main script, so executing the file runs the app
  and requiring it returns the module. See "Executables" below.
- **A new project.** Run `nvl init` in an empty folder. It writes
  `nvelope.json`, `lua/<name>.lua`, a spec, `mise.toml` with the tasks
  `fmt`, `fmt:check`, `lint`, `test`, `test:all`, `test:coverage`, and `ci`,
  a GitHub workflow, and editor settings. It vendors jrop/test.nvim as the dev
  dependency `test`.

## Dependencies

A dependency spec is a git repository with an optional ref:

```sh
nvl install owner/repo@v1.2.0             # GitHub shorthand, a tag
nvl install https://codeberg.org/me/dep.nvim@main   # any git URL, a branch
nvl install ../dep.nvim@<full commit sha>  # a folder beside the project, a pinned rev
nvl install owner/repo dep.core --as dep   # bundle the entry dep.core, as vendor/dep.lua
nvl install --dev jrop/test.nvim test      # a dev dependency
```

- Without a ref, nvl uses the newest stable tag, `vX.Y.Z` or `X.Y.Z`.
- A tag wins over a branch with the same name. A full SHA is a pinned rev,
  which `update` never moves.
- The second argument is the entry: the module that the vendored file returns.
  Without an entry, the vendored file returns a registry, a table of lazy
  loaders keyed by module id.
- `--as <alias>` names the vendored file `vendor/<alias>.lua`.
- nvl builds a local folder from a commit, so uncommitted changes are not
  vendored. Use `nvl link` for those.

Other commands:

| Command | Effect |
| --- | --- |
| `nvl install` | Makes `vendor/` match the manifest and the lock. |
| `nvl remove <alias>` | Deletes the dependency, its manifest entry, and its lock entry. |
| `nvl update [<alias>]` | Moves tags to the newest stable tag, and branches to their heads. |
| `nvl outdated` | Lists what `update` would move. Changes nothing. |
| `nvl ls` | Prints the tree of vendored dependencies. |
| `nvl link <alias> ../dep.nvim` | Uses a local folder, as it is now, through `nvelope.local.json`. |
| `nvl unlink <alias>` | Removes the override and restores the locked files. |

`storage` in `nvelope.json` is `fs` (the default) or `bundle`. With `fs`, nvl
writes one file per module, and two dependencies that vendor the same library
at one commit share its files. With `bundle`, nvl writes one self-contained
file per dependency. Change `storage`, then run `nvl install`.

## Bundling

`nvl bundle` links a source tree into one Lua file. It runs the build scripts
first, and it leaves out dev dependencies and build scripts.

```sh
nvl bundle myplugin                       # dist/myplugin.lua returns require 'myplugin'
nvl bundle                                # dist/<package>.lua returns a registry
nvl bundle myapp.cli --bin --out dist/myapp
nvl bundle myplugin --define 'vim.g.myplugin_debug=false'
```

- The entry is a module id, not a path: `myplugin.core` means
  `lua/myplugin/core.lua` or `lua/myplugin/core/init.lua`.
- A registry bundle is lazy. Use it as
  `require 'myplugin'['myplugin.core']()`.
- `--define <key>=<value>` replaces each read of a global name or dotted path
  with a Lua expression. A string value needs its own quotes, as in
  `'vim.g.env="production"'`. Assignment to a defined key fails the bundle.
- Every bundle removes branches whose conditions are fixed, so
  `if false then ... end` and a defined `if vim.g.myplugin_debug then` branch
  disappear.
- A module whose whole body is `return { ... }` with literal values is a
  constant module. A bundle replaces each read of its scalar fields with the
  value.
- nvl writes every module as Lua 5.1, and lowers LuaJIT extension syntax.
  Line numbers stay the same, so an error names the source line.
- `bundle` refuses to run while `nvelope.local.json` overrides a dependency,
  or while `vendor/` holds files the lock does not record. Fix the cause. Use
  `--force` only when the user asks for it.

### Executables

An executable bundle starts with `#!/usr/bin/env -S nvim --clean -l`. Write
the entry so that it runs its main function only when it is the script:

```lua
local function is_main()
  local info = debug.getinfo(1, 'S')
  local argv0 = arg and arg[0]
  if not info or not argv0 or info.source:sub(1, 1) ~= '@' then return false end
  local this = vim.fs.normalize(vim.fn.fnamemodify(info.source:sub(2), ':p'))
  return this == vim.fs.normalize(vim.fn.fnamemodify(argv0, ':p'))
end

local M = {}
-- ...
if is_main() then main(arg) end
return M
```

In a bundle, every module except the entry sees `arg` as an empty table, so
a library's own main guard never runs.

## Virtual modules

nvl supplies three modules under `<name>.vendor.nvl.*`. Each has a
development version, which `nvl install` writes, and a build-time version,
which `nvl bundle` puts in the bundle. Bind each to a local, and pass literal
arguments.

```lua
local build = require 'myplugin.vendor.nvl.build'
local embed = require 'myplugin.vendor.nvl.embed'
local types = require 'myplugin.vendor.nvl.types'
```

- **`build`** has `build.mode` (`'development'` or `'production'`),
  `build.version` (from `git describe`, `'dev'` in development), and
  `build.commit`. A bundle replaces each read with a literal, so
  `if build.mode == 'development' then ... end` disappears from a release.
- **`embed`**: `embed.text 'queries/highlights.scm'` returns a file's text.
  The path is relative to the project root. In development it reads the
  file. A bundle stores the text as a string literal, so a consumer needs no
  asset files.
- **`types`**: `types.check(value, 'myplugin.Opts', 'setup opts')` checks a
  value against a LuaCATS `@class`, `@alias`, or `@enum`, and returns the
  value. On a mismatch it raises one error that lists every problem, such as
  `setup opts: .name: expected string, got 1`. The third argument is optional
  and names the value in the error. Use `pcall(types.check, value, 'Name')`
  to get the error in place of a raise. `(exact)` classes reject unknown keys.
  `types.check_list(value, 'myplugin.Item')` checks each item of a list, and
  the editor types its result as `myplugin.Item[]`.
  `types.check_json(text, 'myplugin.Opts')` and
  `types.check_json_list(text, 'myplugin.Item')` decode JSON, with `null` as
  nil, then check the result the same way.

```lua
--- @class (exact) myplugin.Opts
--- @field name string
--- @field mode? 'n'|'v'

function M.setup(opts)
  opts = types.check(opts or {}, 'myplugin.Opts', 'setup opts')
end
```

The annotations are the only definition of each type, so write no separate
schema. In a bundle, the class name must be a literal string. The bundle
fails on an unknown class, or on a type form that cannot be checked, such as
a generic class.

## Build scripts

A file named `<module>.build.lua` is a build script. `nvl build` runs it in
the project folder and writes its result to `<module>.lua` beside it:

- A string result is Lua source.
- A table result is data, written as `return <table>`, i.e. a constant module.

```lua
-- lua/myplugin/colors.build.lua
local colors = {}
for _, name in ipairs { 'red', 'green' } do
  colors[name] = vim.api.nvim_get_color_by_name(name)
end
return colors
```

The output starts with a "Generated by nvl build" line, and stylua ignore
comments surround it. `nvl build` lists an output that git does not track in
the project's `.gitignore`. To commit an output, run `git add -f` on it.
`nvl build --check` fails when an output is stale. `nvl bundle` and
`nvl install` run the build scripts first.

## Lint

`nvl lint` checks the project's own Lua, but not `vendor/`, `dist/`, or
hidden folders. It reports syntax errors, `goto` and labels, an `else` after
branches that all return, an `if` that wraps a whole function body, nesting
deeper than 4 blocks, locals that are never read (a name that starts with `_`
is allowed), and globals other than LuaJIT's and `vim`. Each finding is
`<file>:<line>:<column>: <rule>: <message>`. It exits 1 when it finds
anything.

## Neovim versions for tests

`nvl nvim` installs exact Neovim releases, and nightly, from GitHub. It checks
each download against its published sha256, and keeps it in
`~/.cache/nvelope/nvim/<version>/`.

```sh
nvl nvim@0.10.4 --clean -l lua/myplugin/vendor/test.lua   # run the specs on 0.10.4
nvl nvim install 0.11.7 nightly
nvl nvim ls
eval "$(nvl nvim env 0.11.7)"                             # this version, in this shell
```

- A version is exact, such as `0.11.7`, or `nightly`. A partial version,
  such as `0.11`, fails. `nvl nvim ls-remote` lists the released versions.
- `nvl nvim@<version>` installs a missing version, runs it with that
  version's `bin` first on `PATH` and its own `VIMRUNTIME`, and exits with its
  status. So a spec that starts a child `nvim` gets the same version.
- nvl compares an installed nightly with its release at most once a day.
  `nvl nvim upgrade nightly` compares it now.

A project that `nvl init` made runs its specs on each version in
`vars.nvim_versions` of `mise.toml` with `mise run test:all`. Run one spec
file, or the cases whose name contains some text, with the vendored runner:

```sh
nvim --clean -l lua/myplugin/vendor/test.lua spec/config_spec.lua
nvim --clean -l lua/myplugin/vendor/test.lua --filter 'setup'
```

## When a command fails

| Message | Cause and fix |
| --- | --- |
| `lua/<name>/vendor/test.lua is missing: run \`nvl install\`` | A fresh clone. Run `nvl install`. |
| `vendor/ holds files the lock does not record; ...` | Stray files, often from a merge. Run `nvl install` to delete them. |
| `nvelope.local.json overrides <alias>; ...` | A local override is in place. Run `nvl unlink <alias>` before you bundle. |
| `install --frozen: would rewrite ...` | A tracked file differs from the lock. Run `nvl install` locally and commit the result. |
| `<path> exists but is not in the lock; ...` | A hand-written file is in the way. Move it, or pass `--as <alias>`. |
| `<ref> is neither a tag nor a branch of <url>` | The ref does not exist on the remote. Check its name. |
| `nvelope.json: .<field>: expected ..., got ...` | A hand edit broke the manifest. Fix the field that the message names. |
| `types.check takes a literal class name in a bundle` | Pass the class name as a string literal. |
| `nvelope.json has merge conflicts; resolve them first` | Merge the manifest by hand. Then run `nvl install`, which also resolves a conflicted lock. |

## More

- `nvl --help`, and `nvl <command> --help`
- The reference, how-to guides, and explanations:
  https://github.com/jrop/nvelope.nvim/tree/main/docs
