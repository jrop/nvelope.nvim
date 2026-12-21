# Reference

Descriptions of the commands, their options, the module-id rules, the
dependency files, and the programmatic API.

## CLI

```text
Usage: nvl <command> [options]

Commands:
  init [<name>]      Scaffold a project in the current directory
  build              Run the build scripts (*.build.lua)
  bundle [<entry>]   Bundle a source tree into one Lua file
  install [<spec>]   Vendor a dependency, or sync lua/<name>/vendor/
  remove <alias>     Delete a vendored dependency
  update [<alias>]   Move dependencies to newer tags or branch heads
  outdated           List dependencies that update would move
  ls                 Print the tree of vendored dependencies
  lint               Check the project's own Lua for mistakes
  migrate            Move a project from nvim-bundle to nvelope
  nvim <command>     Install and run Neovim releases
  skill              Print a SKILL.md that teaches coding agents to use nvl
  self-update        Replace this nvl with the latest release

Options:
  -C <dir>           Run as if started in <dir>
  -h, --help         Show this help
  -V, --version      Print the nvelope and Neovim versions
```

Every action is a subcommand, so the first word after `nvl` must name
one. An example is `nvl myplugin`: `myplugin` is not a command, so the
CLI exits with `unknown command: myplugin`.

`nvl --version` and `nvl -V` print the nvelope version and
the Neovim version that is running it, for example:

```text
nvelope 0.1.0 (Neovim 0.12.6)
```

The command exits with status 0 on success and status 1 on failure. Errors are
written to stderr. `--help` prints usage and exits successfully.

### `init`

```text
Usage: nvl init [<name>]
```

`init` scaffolds a project in the current directory. The project name is
`<name>` when given, and otherwise the directory's basename without a trailing
`.nvim` or a leading `nvim-`: `foo.nvim/` and `nvim-foo/` both become `foo`.

It writes these files:

| File                           | Contents                                                     |
| ------------------------------ | ------------------------------------------------------------ |
| `nvelope.json`             | The name, and `jrop/test.nvim` as the dev dependency `test`. |
| `lua/<name>.lua`               | A module with one function.                                  |
| `spec/<name>_spec.lua`         | One case for that function, run by the vendored test.nvim.   |
| `mise.toml`                    | The tools and tasks described below.                         |
| `.emmyrc.json`, `.stylua.toml` | The type checker's and the formatter's settings.             |
| `.luarc.json`                  | lua-language-server settings: read the files git ignores, except `dist/`. |
| `.styluaignore`, `.gitignore`  | Ignores for `dist/`, and for `lua/<name>/vendor/` in stylua. |
| `.github/workflows/ci.yaml`    | A GitHub Actions job that installs the tools, runs `nvl install --frozen`, and runs `ci`. |

When `git` is installed, `init` also runs `git init`, unless the directory is
already inside a git work tree: a project in a monorepo stays tracked by that
repository rather than by a nested one.

`init` then installs the dev dependency, as `nvl install` would, into
`lua/<name>/vendor/test.lua`, which [git ignores](#git-ignored-dev-dependencies).
The test.nvim tag is fixed per nvelope release, so every scaffold made by one
release runs the same test runner.

`mise.toml` pins Neovim, stylua, emmylua, and the `nvelope` that ran `init`
(`"github:jrop/nvelope.nvim" = "<version>"`). It defines these tasks:

| Task                                    | Runs                                                         |
| --------------------------------------- | ------------------------------------------------------------ |
| `fmt`, `fmt:check`                      | stylua                                                       |
| `lint`                                  | `emmylua_check --warnings-as-errors .`, with the runtime of `vars.nvim_default` |
| `test`                                  | the specs against `vars.nvim_default`                        |
| `test:all`                              | the specs against every version in `vars.nvim_versions`, one after another |
| `test:coverage`                         | `test` with line coverage                                    |
| `ci`                                    | `fmt:check`, `lint`, `test:all`                              |

Each `test` task runs the specs with `nvl nvim@<version>`, which installs a
missing version first; see [`nvim`](#nvim). The versions the specs run against
are set once, in `[vars]`. `lint` and the
`test` tasks need the vendored test runner, which a fresh clone lacks, so they
stop first with
`lua/<name>/vendor/test.lua is missing: run \`nvl install\``.

`.emmyrc.json` loads Neovim's runtime as a type library through
`$VIMRUNTIME`. Neovim sets that variable for the language server it starts,
so the types work in Neovim without any setup. A shell does not set it, so
`lint` evaluates `nvl nvim env {{vars.nvim_default}}` first, and checks
against that version's runtime. Another editor gets the types only when
`VIMRUNTIME` is set before it starts, for example with
`eval "$(nvl nvim env 0.12.6)"`.

`init` fails, and writes nothing, when `nvelope.json` already exists. Any
other file that already exists is kept as it is, and the output names it, for
example `kept .gitignore`. When the install fails, the scaffold stays, and
`nvl install` finishes it, because the manifest already lists the dev
dependency.

A checkout has no release version of its own, so `init` from a checkout pins the
checkout's version and warns that mise may not be able to install it.

### `build`

```text
Usage: nvl build [options]

Options:
  --check            Fail when an output is stale, and write nothing
  -h, --help         Show this help
```

A build script is a file named `<module>.build.lua` under the project. `build`
runs each one and writes its result to `<module>.lua` beside it. An example
is `lua/my/colors.build.lua`, which writes `lua/my/colors.lua`.

A script is a plain Lua chunk. It runs in a separate `nvim --clean -l`, with
the project directory as its working directory and first on `runtimepath`, so
it can `require` the project's own modules. It receives no arguments. It
returns one of these:

| Result   | Output                                                                     |
| -------- | -------------------------------------------------------------------------- |
| a string | The string as Lua source, formatted, between the comment lines below.        |
| a table  | `return <table>`: a [constant module](#constant-modules), with sorted keys. |

Every output starts with a `-- Generated by nvl build from <script>. Do not
edit.` line. A `-- stylua: ignore start` line follows it, and the output ends
with `-- stylua: ignore end`. So stylua leaves the output as `build` formatted
it, and `stylua --check` and `build --check` agree. This also holds when an
editor passes the file's path to stylua, which formats a file it is given even
when `.styluaignore` lists it.

A table may hold strings, numbers, booleans, and other tables, under string
or number keys, and no table twice on one path. `build` fails, and names the
script, when a script raises an error, returns another type, or returns Lua
that does not parse.

`build` lists each output that git does not track in a block of the
project's `.gitignore`:

```gitignore
# Written by `nvl build`.
/lua/my/colors.lua
# End of `nvl build` outputs.
```

It writes the block only when the list changes, and leaves the rest of the
file as it is. An output that git tracks is not listed, so the repository
keeps it. To keep an output, run `git add -f` on it, as the block ignores it
until then. When a script is gone, `build` deletes the output that the block
lists for it. It does not delete a tracked output.

`build` also writes the development files of the
[virtual modules](#virtual-modules). It prints each file it writes or
deletes, or `build outputs are up to date`.

`--check` writes nothing. It fails, with one `<file> is stale: run nvl build`
line per file, when an output differs from what its script returns, or the
`.gitignore` block differs from the outputs.
CI runs it to make sure the committed outputs are current.

[`bundle`](#bundle) and [`install`](#install) run `build` first.
`install --frozen` fails instead of rewriting a tracked output or
`.gitignore`.

### `bundle`

```text
Usage: nvl bundle [<entry>] [options]

Options:
  --root <dir>       Source root to scan (default: lua)
  --out <file>       Output bundle (default: dist/<entry>.lua, or
                     dist/<package>.lua for a registry)
  --exclude <glob>   Skip paths matching <glob> (repeatable)
  --bin              Make an executable (needs <entry>)
  --define <k>=<v>   Replace each read of the global name or dotted path <k>
                     with the Lua expression <v> (repeatable)
  --force            Bundle even with local overrides or stray files in vendor/
  -h, --help         Show this help
```

`<entry>` names the module that requiring the bundle returns:

| Command                      | The bundle returns                                  |
| ---------------------------- | --------------------------------------------------- |
| `nvl bundle demo`    | `demo`'s value, as `require 'demo'` would.          |
| `nvl bundle`         | A [registry](#generated-bundle) of every module.    |
| `nvl bundle cli --bin`| `cli`'s value, in an executable file.               |

`<entry>` is a [module id](#module-ids), not a file path, so `myplugin.core`
means `lua/myplugin/core.lua`, or `lua/myplugin/core/init.lua` when the first
file does not exist. With no `<entry>`, the default output is named after the
one package under `--root`, such as `dist/demo.lua` for `lua/demo/`. A root with
several packages needs `--out`. The command scans `--root`, writes one file,
and prints a summary such as `bundled 2 modules into dist/demo.lua (returns
demo)` or `(registry)`.

| Option             | Behavior                                                          |
| ------------------ | ----------------------------------------------------------------- |
| `--root <dir>`     | Changes the directory that is scanned. The default is `lua`.      |
| `--out <file>`     | Changes the generated file.                                       |
| `--exclude <glob>` | Skips matching files. Repeat the option to add more globs.        |
| `--bin`            | Adds a shebang and a modeline, and makes the file executable.     |
| `--define <k>=<v>` | Replaces reads of `<k>` with `<v>`; see [Defines](#defines).      |
| `--force`          | Bundles even with local overrides or stray files in `vendor/`.    |
| `-h`, `--help`     | Prints the `bundle` usage without bundling anything.              |

`bundle` runs [`build`](#build) first, so the bundle holds fresh build
outputs, and it leaves the build scripts themselves out.

`bundle` also leaves out the [dev dependencies](#dev-dependencies) listed in the
current directory's `nvelope.json`, so a release contains what a
consumer's vendored copy contains. `-C <dir>` bundles the project in `<dir>`.
The Lua [`bundle`](#nvelopebundleopts) API reads no manifest.

`bundle` refuses to run while `vendor/` holds a file the lock does not record,
i.e. a file the next `install` would delete, and it names each one. An example
is a vendor folder that a merge brought back: the tree no longer matches its
lock, so a bundle of it would ship code that no dependency accounts for. Run
`nvl install` to delete the files, then bundle again. A tree with neither
`nvelope.json` nor `nvelope.lock.json` does not use nvelope, so its `vendor/`
is its own and `bundle` does not check it. Pass `--force` to bundle anyway.

`bundle` also refuses to run while
[`nvelope.local.json`](#local-overrides-nvelopelocaljson) overrides a
dependency, because the vendored files then hold code that the lock does not
record. Pass `--force` to bundle the overridden tree.

#### Defines

`--define <key>=<value>` replaces every read of `<key>` in every bundled
module, vendored bundles included, with `<value>`:

```sh
nvl bundle myplugin --define '__DEV__=false' --define 'vim.g.myplugin_env="production"'
```

- `<key>` is a global name or a dotted path of plain names, such as `__DEV__`
  or `vim.g.myplugin_env`. It cannot start with `require`, `pcall`, or
  `xpcall`.
- `<value>` is one Lua expression on one line, written as it should appear,
  so a string needs its own quotes. The option splits on the first `=`, so a
  value may contain `=`.
- A read means the key as an expression. Strings, comments, table keys such as
  `{ k = 1 }`, and field names such as `t.k` are left alone.
- When two keys match, the longer one wins: with `vim.g` and `vim.g.x` both
  defined, `vim.g.x` is replaced whole.
- A value that is indexed or called is wrapped in parentheses, so
  `vim.g.env:upper()` becomes `("production"):upper()`.
- A module that declares the key's first name itself, as a local, a parameter,
  a loop variable, or a local function, keeps all of its reads of that key.
- A key written across several lines is replaced too. Every replacement keeps
  the module's line numbers: the missing line breaks go before it, and a value
  that starts a statement after another statement is preceded by `;`.
- A module that cannot be parsed keeps all of its reads.
- A key that matches nothing is ignored.

The bundle fails when a key or value is malformed, when a key is given twice,
or when a module assigns to a defined key or to a field reached through it,
such as `vim.g.env = 'x'`, `vim.g.env.y = 1`, or `function vim.g.env() end`.

#### Dead-code removal

Every bundle removes the branches of `if` and `while` statements whose
conditions have a fixed value, such as the literals that `--define` inserts.
A condition has a fixed value when it is built from `true`, `false`, `nil`,
numbers, strings, parentheses, `not`, `==`, and `~=`, or when the left side of
`and` or `or` decides the result, as in `false and f()`. Any other condition
is kept as written.

| Source                                          | Bundle                        |
| ----------------------------------------------- | ----------------------------- |
| `if false then A end`, `while false do A end`   | `do end`                      |
| `if true then A else B end`                     | `do A end`                    |
| `if false then A elseif x then B end`           | `if x then B end`             |
| `if x then A elseif true then B else C end`     | `if x then A else B end`      |

A kept branch stays a block, so its locals, `return`, and labels behave as
before. Removed text is replaced with line breaks, so later lines keep their
numbers. A `require` in a removed branch is not linked, but its module is
still bundled.

#### Constant modules

A module whose whole body is `return` and a literal table is a constant
module. Each read of one of its scalar fields, through a local bound to its
`require`, is replaced with the value:

```lua
-- lua/my/limits.lua
return { max = 10, name = 'my' }

-- lua/my/init.lua
local limits = require 'my.limits'
print(limits.max) -- the bundle has print(10)
```

A literal table holds strings, numbers, booleans, `nil`, negative numbers,
and other literal tables, under literal keys. A read of a table field stays a
read. The bundle fails on a read of a field the table does not have, such as
`my.limits has no field min`, and on an assignment through the local, such as
`cannot assign to my.limits, a module of constants`. The replacements happen
before [dead-code removal](#dead-code-removal), so `if limits.debug then`
can drop a branch. Data that a [build script](#build) returns is a constant
module.

### `install`

```text
Usage: nvl install [<spec> [<entry>]] [options]

Options:
  --root <dir>       Source root in the repository (default: lua)
  --exclude <glob>   Skip paths matching <glob> (repeatable)
  --as <alias>       Vendor as lua/<name>/vendor/<alias>.lua (default: the
                     package of <entry>, or the repository's one package)
  --force            Overwrite a vendored file that install did not create
  --frozen           With no <spec>, fail instead of changing any file
  --dev              Record it under dev_dependencies: it is vendored the
                     same way, but no build of this project includes it
  -h, --help         Show this help
```

`install <spec> [<entry>]` clones one [dependency](#dependencies), builds it
from source, writes it to `lua/<name>/vendor/<alias>.lua` as the project's
[storage](#storage) says, and records
it in both [`nvelope.json`](#manifest-nvelopejson) and
[`nvelope.lock.json`](#lock-file-nvelopelockjson). A missing manifest is
created. A spec without a ref resolves to the newest stable tag, and the
manifest records that tag.

`<entry>`, `--root`, and `--exclude` mean exactly what they mean for
[`bundle`](#bundle), because the checkout is bundled the same way; see
[How a dependency is built](#how-a-dependency-is-built). An example is
`install jrop/args.nvim@v0.1.0 args`: the vendored file returns `args`, so
`require 'myplugin.vendor.args'` behaves like `require 'args'`. Without
`<entry>`, it returns a table of loaders keyed by module id, as a registry
bundle does.

`--dev` records the dependency under `dev_dependencies` instead; see
[Dev dependencies](#dev-dependencies). Installing an alias again moves it to
the section the new command names, i.e., to `dependencies` without `--dev`.

`install` refuses to overwrite a file in `vendor/` that the lock does not list,
so a hand-written module is never replaced by accident. `--force` replaces it
anyway.

`install` with no spec makes `vendor/` match the manifest. Each dependency
gets one of these outcomes:

| Situation                                                      | Outcome                                                        |
| -------------------------------------------------------------- | -------------------------------------------------------------- |
| The lock matches the entry, and the files match their hashes   | Nothing happens, and git is not run.                           |
| The lock matches, but a file is missing or edited              | **restore**: rebuild the locked commit and record its hashes.  |
| The lock is missing, or records another repo, ref, or setting  | **resolve**: build the entry again.                            |
| The lock has an entry the manifest no longer has               | **remove**: delete the vendored file.                          |

`vendor/` belongs to nvelope, so after those outcomes `install` deletes every
file there that the lock does not record, besides `vendor/.gitignore` and the
generated [virtual module](#virtual-modules) files under `nvl/`, and each
folder this leaves empty. An example is a folder left behind by an older lock,
or a module put there by hand: both are deleted. `install` then rewrites
[`vendor/.gitignore`](#git-ignored-dev-dependencies) and reports each missing
or edited virtual module file as `restored virtual module <kind>`.

`--frozen` changes no file that git tracks. It reports the planned outcomes,
the files it would delete, and an out-of-date `vendor/.gitignore` as an error,
and changes nothing, so CI fails on a stale `vendor/` directory. The one
outcome it carries out is restoring a dev dependency, whose files git ignores,
so a fresh clone in CI gets its test runner from the same command that checks
everything else. A frozen restore leaves the lock as it is, even when the
rebuilt bytes differ from its hashes. `--frozen` also fails while
[`nvelope.local.json`](#local-overrides-nvelopelocaljson) overrides a
dependency.

When git still tracks files that `vendor/.gitignore` ignores, `install` ends
with the command that untracks them, for example:

```text
git tracks 3 files that lua/myplug/vendor/.gitignore ignores; untrack them with: git rm -r --cached --quiet lua/myplug/vendor && git add lua/myplug/vendor
```

It only asks git which files those are; running the command is up to you.

### `remove`

`remove <alias>` deletes `lua/<name>/vendor/<alias>.lua` and its manifest and
lock entries. Every command that changes `vendor/` then deletes the registry
files that no `fs` dependency reaches any more.

### `link`

`link <alias> <spec>` sets the override of `<alias>` in
[`nvelope.local.json`](#local-overrides-nvelopelocaljson) to `<spec>`, in the
section of `nvelope.json` that lists `<alias>`. It then syncs `vendor/` as
`install` with no spec does. An alias that `nvelope.json` does not list is an
error.

### `unlink`

`unlink <alias>` removes the override of `<alias>` from
[`nvelope.local.json`](#local-overrides-nvelopelocaljson), and deletes the file
when it overrides nothing else. It then syncs `vendor/` as `install` does,
which puts back the locked files. An alias that the file does not override is
an error.

### `update`

`update [<alias>]` moves every tagged dependency, or only `<alias>`, to its
newest stable tag, and rewrites the tag in the manifest. A branch moves to its
remote head, and the new commit is recorded in the lock. A rev never moves.

### `outdated`

`outdated` prints one line per dependency that `update` would move, such as
`args v0.1.0 -> v0.2.0` or `dep 1a2b3c4 -> 5d6e7f8` for a branch, and one line
per rev, such as `dep is pinned to 1a2b3c4`. It changes no file.

### `ls`

`ls` prints the tree of vendored dependencies, including the dependencies each
one vendors itself, as `npm ls` does. It reads only the lock, so it needs no
network and changes no file. An example is a project that vendors `outer` and
`shared` as `fs`, where `outer` vendors `shared` as well:

```text
myplug
├── outer@v1.0.0
│   └── shared@v1.0.0
└── shared@v1.0.0 deduped
```

A dependency is labeled `deduped`, and its children are not repeated, when
the project's registry already holds its files, i.e. when one with the same
source and commit was printed above it. Only [`fs` storage](#fs-storage)
shares files, and only when every dependency above it is `fs` too, so a
dependency that a bundle carries is never labeled `deduped`.

A dependency whose vendored file is missing is labeled `(not installed)`. An
example is a dev dependency in a fresh clone, before `nvl install` restores it.
A dependency that [`nvelope.local.json`](#local-overrides-nvelopelocaljson)
replaces is labeled `(local)`, wherever it appears in the tree.

### `lint`

`lint` checks every Lua file of the project in the current directory, except
the files under `lua/<name>/vendor/`, `dist/`, and hidden folders. Those
belong to dependencies, builds, and tools. It has no options yet. It reports:

- syntax errors (`syntax`), and then skips the other rules for that file
- `goto` statements and labels (`no_goto`)
- an `else` after branches that all return (`else_after_return`)
- an `if` that wraps a whole function body (`if_wraps_function_body`)
- blocks nested more than 4 deep (`nesting_depth`)
- locals that are never read, except names that start with `_` (`unused_local`)
- globals that are not LuaJIT's or `vim` (`undefined_global`)

Each finding is one line on stdout, and a summary line follows. An example is a
project with one unused local:

```text
lua/myplugin/init.lua:1:7: unused_local: 'unused' is never read
1 findings in 3 files
```

`lint` exits with status 1 when it finds anything, and with status 0 when it
finds nothing.

### `migrate`

nvelope was named nvim-bundle, and a project made under that name keeps
`nvim-bundle.json` and `nvim-bundle.lock.json` until it is migrated. Every
other command refuses such a project with
`found nvim-bundle.json; run 'nvl migrate' to rename it`. `migrate` then:

1. Renames both files to `nvelope.json` and `nvelope.lock.json`, through
   `git mv` when git tracks them.
2. Rebuilds each locked dependency at its locked commit, because files that
   nvim-bundle generated name a loader and registry that nvelope does not
   link. A moved tag or an advanced branch does not change what is rebuilt.
3. Replaces a `"github:jrop/nvim-bundle" = "<version>"` pin in `mise.toml`
   with `"github:jrop/nvelope.nvim" = "<this version>"`.
4. Prints each line of a tracked file that still names nvim-bundle, such as a
   task that runs it, for you to rewrite. The old `build` command is now
   [`bundle`](#bundle), so `nvim-bundle build <args>` becomes
   `nvl bundle <args>`. Files in `vendor/` are skipped,
   because nvelope generates them and a mention there comes from a
   dependency's own source.

A dependency's checkout is read under either name, because a tag made before
the rename keeps the old names forever.

### `nvim`

```text
Usage: nvl nvim <command> [<version>...] [-- <args>]
       nvl nvim@<version> [<args>]
```

`nvim` installs Neovim releases for testing a plugin. A version is exact, such
as `0.11.7` (or `v0.11.7`), or `nightly`. A partial version, such as `0.11`,
fails.

| Command                      | Does                                                          |
| ---------------------------- | ------------------------------------------------------------- |
| `install <version>...`       | Installs each version.                                        |
| `exec <version> [-- <args>]` | Runs the version's `nvim` with `<args>`, and exits with its status. |
| `path <version>`             | Prints the path of the version's `nvim`.                      |
| `env <version>`              | Prints shell exports that put the version first on `PATH`.    |
| `ls`                         | Lists the installed versions, oldest first, nightly last.     |
| `ls-remote`                  | Lists the versions Neovim released, nightly first, then newest first. |
| `upgrade nightly`            | Compares nightly with its release now.                        |
| `remove <version>...`        | Deletes each installed version.                               |

`nvl nvim@<version> <args>` is short for `nvl nvim exec <version> -- <args>`.
`exec`, `path`, and `env` install a missing version first. `exec` runs the
version with the variables that `env` prints: its `bin` first on `PATH`, so a
`nvim` that the version starts, such as one a spec starts, is the same version,
and its own `VIMRUNTIME`, in place of one that another version set. `env` exists because
nvl cannot change the environment of the shell that runs it. To use a version
in the current shell, run `eval "$(nvl nvim env 0.11.7)"`.

nvl downloads a version from the Neovim releases on GitHub. It picks the
archive for the platform: Linux on x86_64 or arm64, or macOS on x86_64 or
arm64. Windows is not supported. Before it extracts the archive, nvl checks
its sha256 against the published one. The published sha256 is GitHub's asset
digest, or else a line of the release's `shasum.txt` or `<archive>.sha256sum`,
which older releases have. An archive whose sha256 differs fails, and nothing
of it is kept:

```text
nvl: nvim-linux-x86_64.tar.gz does not match its sha256: expected <hex>, got <hex>
```

Versions are kept in `$XDG_CACHE_HOME/nvelope/nvim/<version>/`, or
`~/.cache/nvelope/nvim/<version>/` when `XDG_CACHE_HOME` is not set. Every
project shares them. An exact version never changes, so once installed, it is
used without the network. Neovim rebuilds nightly every day, so nvl compares an
installed nightly with its release when it was last compared a day ago or
more. nvl downloads it again only when the release changed. When the release
cannot be read, for example offline, nvl warns and uses the installed nightly.

`NVL_NEOVIM_RELEASES` replaces the URL of the release list, which is
`https://api.github.com/repos/neovim/neovim/releases` by default. When
`GITHUB_TOKEN` is set, nvl sends it to the GitHub API, which allows more
requests than an anonymous client gets.

### `skill`

```text
Usage: nvl skill
```

`skill` prints the agent skill `skills/nvelope/SKILL.md` to stdout. The file
teaches a coding agent how to use nvelope in a plugin, a library, or a Lua
app. It starts with the `name` and `description` frontmatter that agent skill
folders use. The text is embedded in `nvl`, so the command needs no
checkout and no network.

### `self-update`

`self-update` replaces the running `nvl` file with the latest GitHub release.
It downloads `nvl` and `nvl.sha256` with `curl`, and checks the download
against the checksum before it touches the installed file. Then it asks the
download for its version, and:

- prints `nvl 0.6.0 is up to date` and changes nothing when the versions match;
- otherwise moves the download over the installed file, keeping its
  permissions, and prints `updated nvl from 0.5.0 to 0.6.0`.

A symlinked `nvl` updates the file the link points to.

Two kinds of copy refuse to update themselves, because something else owns
their version:

- A copy that mise installed fails with
  `mise installed this nvl; change its version in mise.toml, or run 'mise upgrade'`,
  since mise keeps one directory per version and overwriting one would make it
  lie about what is installed.
- A checkout fails with `a checkout cannot self-update; run 'git pull' instead`.

`NVL_RELEASES_URL` replaces the release address,
`https://github.com/jrop/nvelope.nvim/releases/latest/download`, with any URL
that `curl` can read, such as a mirror or a `file://` directory.

## Dependencies

Every dependency is a git repository, built from source by the installed
nvelope. A manifest entry is a string or an object.

**A string** is a repository with an optional ref:

| String                    | Clones                                         |
| ------------------------- | ---------------------------------------------- |
| `owner/repo[@<ref>]`      | `https://github.com/owner/repo`                |
| `../path[@<ref>]`         | The folder at that path from the project       |
| `<git url>[@<ref>]`       | Any URL or path git can clone, as written      |

A path that starts with `./` or `../` is relative to the project. The manifest
and lock keep it as written, so it works on any machine that has the same
folders side by side. An example is `../dep.nvim@main` in a project whose
checkout sits beside `dep.nvim`. Like any dependency, it is built from a
commit, so uncommitted changes in that folder are not vendored.

The ref is an `@` in the **last path segment** only. An example is
`git@host:me/dep.nvim@v1.0.0`: the first `@` belongs to the location, and the
ref is `v1.0.0`.

The first `install` decides what kind of ref it is, and the lock records the
answer, so later syncs need no remote:

| The ref is                         | It is treated as | `update` moves it to       |
| ---------------------------------- | ---------------- | -------------------------- |
| A full commit SHA (40 or 64 hex)   | a rev            | nowhere; it stays pinned   |
| A tag on the remote                | a tag            | the newest stable tag      |
| Otherwise, a branch on the remote  | a branch         | the branch's current head  |

A tag wins over a branch of the same name, as it does in git. A ref that is
neither fails with `<ref> is neither a tag nor a branch of <url>`. The
manifest keeps the string as written, except that `update` replaces a tag
with the newer one.

**An object** is the same dependency with build settings. `install` writes
one whenever `<entry>`, `--root`, or `--exclude` was given:

```json
{ "repo": "owner/dep.nvim", "ref": "main", "entry": "dep.core", "root": "src", "exclude": ["**/_test/**"] }
```

| Field      | Meaning                                                                       |
| ---------- | ----------------------------------------------------------------------------- |
| `repo`     | Required. The same forms as a string, without the ref.                        |
| `ref`      | A tag, branch, or SHA, resolved as above. With none, the newest stable tag is used and recorded. |
| `entry`    | The module the bundle returns, as `bundle <entry>`. Without it, a registry.    |
| `root`     | The source root in the repository, as `bundle --root`. The default is `lua`.   |
| `exclude`  | Globs to skip, as `bundle --exclude`.                                         |

"Newest stable tag" means the highest tag named exactly `vX.Y.Z` or `X.Y.Z`,
so `v0.10.0` is newer than `v0.2.0`. A pre-release such as `v0.11.0-rc1` is
skipped, and so is any other name that holds a version, such as
`artifact-v1.0.0`.

### How a dependency is built

A dependency is built exactly as `nvl bundle` would bundle it in a
checkout, build scripts included, with the entry's `entry`, `root`, and `exclude` as the arguments. So
the same rule applies: no `entry` means a registry. For a bundle, of the
dependency's own `nvelope.json`, only `name` and `dev_dependencies` are
read ([`fs` storage](#fs-storage) also reads its dependencies), to leave its
dev dependencies out of the bundle; every build setting comes from the
consumer's entry. A repository without the file is built as it is, so any Lua
repository can be vendored, whether or not it uses nvelope.

A bundle's vendored file is that bundle with `---@diagnostic disable` as its
first line, and the lock's `sha256` covers both. Every `fs` file silences its
diagnostics too. See
[Why vendored files silence their diagnostics](explanation.md#why-vendored-files-silence-their-diagnostics).

The default alias is the first segment of `entry`, else the one package under
the root. An example is `entry = "plenary.async"`, which vendors as
`vendor/plenary.lua`; `--as` picks another name.

### Storage

A project stores every dependency one way, which the manifest's top-level
`storage` names: `fs`, under normal circumstances, or `bundle`.

- **`bundle`** writes each dependency as one self-contained file,
  `lua/<name>/vendor/<alias>.lua`.
- **`fs`** writes one registry file per module, so two dependencies that
  vendor the same library at one commit share its files on disk and one
  instance in memory. An example is two plugins that both vendor
  `canvas.nvim` at one commit: the project's registry holds canvas's modules
  once.

Changing `storage` and running `install` with no spec rebuilds every
dependency in the new form.

#### `fs` storage

The layout has two parts:

1. **`lua/<name>/vendor/<folder>/<path>`** holds one module, at
   its path below the dependency's source root. `<folder>` names where the
   source came from: the repository URL without its scheme, one folder per
   segment, with `@` and the commit's first 12 hex digits after the last
   one. A URL without a host, such as `file:///src/dep`, starts with its
   scheme instead (`file/src/dep@…`). In every folder and file name, `.`
   becomes `+`, because `require` reads `.` as `/`, and any other character
   outside `[A-Za-z0-9_-]` is percent-encoded. An example is
   `https://github.com/jrop/img.nvim` at `701d339208b7…`, whose `lua/img.lua`
   is `vendor/github+com/jrop/img+nvim@701d339208b7/img.lua`.
2. **`lua/<name>/vendor/<alias>.lua`** is a shim. With an entry, it returns
   the entry's registry module. Without one, it returns
   `<folder>/@index.lua`, a table of loaders, as a registry bundle does. A
   shim executed as the script, e.g. with
   `nvim -l lua/<name>/vendor/<alias>.lua`, runs the entry's registry file as
   the script, and that file prepends `.` to `runtimepath`, so a run from the
   project's root can find the rest of the registry.

A registry module's requires of other modules name their registry files,
e.g. `require '<name>.vendor.github+com.jrop.img+nvim@701d339208b7.img.util'`.
The name follows the module id, so `dep/init.lua` is required as `….dep`,
unless a `dep.lua` shadows it.

A registry file keeps the module's code on the source file's own lines, so an
error names the line of `lua/img.lua` that raised it. Its loader sits on the
first line, before the module's first line. It caches the module in
`package.loaded` under `nvelope/2:<url>@<commit>:<path>`, so two
registries that hold the same module share its instance. Only the script
receives `arg`; every other module receives an empty table.

The dependency's own `nvelope.json` decides what it vendors. Each of its
runtime dependencies is built from source at the commit its lock records,
also as `fs`, and its own vendored copies are left out of its build. An
example is a dependency that vendors `inner` as a bundle: `install` builds
`inner` from source, so the registry holds `inner`'s modules, and the
dependency's `require '<its name>.vendor.inner'` links to them.

The lock records the sha256 of every file that each `fs` dependency writes,
its shim included. `install` with no spec checks those hashes, and restores a
dependency whose files were edited or deleted. A restore rebuilds the locked
commit and accepts the output, so a newer nvelope can restore a dependency
that an older one built. Every command that changes
`vendor/` deletes each file there that the lock does not record, besides
`vendor/.gitignore`, and the folders that this leaves empty.

A shim is a file named after its alias, and every registry file lives in a
folder named after its repository, so the two share `vendor/` without
colliding.

### Dev dependencies

A dev dependency is a dependency that a project needs only while it is
developed, such as a test runner. It is vendored like any other, to
`lua/<name>/vendor/<alias>.lua`, and `remove`, `update`, `outdated`, and
`install` with no spec treat it the same way. Builds tell the two apart: no
build of the project includes its dev dependencies.

An example is guard.nvim, which lists `test` under `dev_dependencies`:

1. guard's checkout holds `lua/guard/vendor/test.lua` once it is installed, so
   its own specs can require it.
2. `nvl bundle` in guard's checkout leaves that file out.
3. `nvl install jrop/guard.nvim` in another project reads guard's
   manifest and leaves the file out too, so that project's `vendor/guard.lua`
   contains no test runner.

Only the dev dependencies under the build's root are left out, because a file
outside the root is never bundled. A library module that requires its own dev
dependency keeps a host `require`, which fails in a consumer as any missing
module does; listing a dependency as dev is a promise that the library does
not use it.

#### Git-ignored dev dependencies

A dev dependency is only for developing the project, so git ignores its files,
and each developer and CI job restores them with `nvl install`. Every command
that changes `vendor/` writes `lua/<name>/vendor/.gitignore`, which lists each
dev dependency's shim and the registry files that only dev dependencies reach,
one path per line, anchored to `vendor/`. The list also always holds `/nvl/`,
which ignores every generated [virtual module](#virtual-modules) development
implementation:

```text
# Written by `nvl install`: the files only development uses.
/nvl/
/github+com/jrop/test+nvim@ad7f531c963a/test/assert.lua
/github+com/jrop/test+nvim@ad7f531c963a/test/cli.lua
…
/test.lua
```

A file that a runtime dependency also reaches stays tracked. An example is a
library that both `test` and a runtime dependency vendor at one commit: its
registry files are not listed, because the plugin needs them at run time.

The list lives in `vendor/`, which nvelope owns, so it never touches the
project's own `.gitignore`. Folder names hold commits, so the list changes with
every update, and nvelope rewrites it rather than relying on a pattern.

## Manifest: `nvelope.json`

```json
{
  "dependencies": {
    "args": { "entry": "args", "ref": "v0.1.0", "repo": "jrop/args.nvim" },
    "dep": "https://example.com/dep.nvim@main"
  },
  "dev_dependencies": {
    "test": "https://example.com/test.nvim@v1.0.0"
  },
  "name": "myplugin",
  "storage": "fs"
}
```

| Field              | Meaning                                                                    |
| ------------------ | -------------------------------------------------------------------------- |
| `name`             | The module root, i.e., `lua/<name>/`. Inferred from `lua/` when missing.   |
| `storage`          | `fs` (the default) or `bundle`, for every dependency; see [Storage](#storage). |
| `dependencies`     | Alias → [dependency](#dependencies). The alias names `vendor/<alias>.lua`. |
| `dev_dependencies` | The same, for [dev dependencies](#dev-dependencies). Omitted when empty.   |

An alias may appear in only one of the two sections, because both name the
same `vendor/<alias>.lua`. An object entry accepts only `repo`, `ref`, `entry`,
`root`, and `exclude`.
Other top-level keys are kept as they are. A JSON `null` counts as a missing
field.

The commands rewrite the file with sorted keys and two-space indentation, so a
one-dependency change is a one-line diff.

## Lock file: `nvelope.lock.json`

Each entry records what its dependency resolved to:

| Field                     | Meaning                                                        |
| ------------------------- | -------------------------------------------------------------- |
| `source`                  | The URL git cloned, such as `https://github.com/jrop/args.nvim`. |
| `ref`                     | The tag, branch, or SHA, as the manifest names it.             |
| `kind`                    | What `ref` turned out to be: `tag`, `branch`, or `rev`.        |
| `entry`, `root`, `exclude` | The build settings, copied from the manifest entry when it has them. |
| `commit`                  | The commit that was built, which `install` rebuilds to restore. |
| `built_with`              | The nvelope version that last built the files.             |
| `storage`                 | `fs` for [`fs` storage](#fs-storage); absent for a bundle.     |
| `sha256`                  | A bundle's: the hash of the vendored file's exact bytes, as last built. |
| `files`                   | `fs` storage's: each file it wrote, relative to the project, → its sha256. |
| `dependencies`            | What the dependency vendors itself, for [`ls`](#ls): alias path (`inner`, `inner/leaf`) → `source`, `ref`, `commit`, and `storage`. Absent when it vendors nothing. |

`lock_version` is `1`, and a lock with any other version is rejected. An entry
accepts only the fields above, and records exactly one of `sha256` and
`files`. Commit both files alongside `vendor/`.

### Merge conflicts

A lock with unresolved git conflict markers can be fixed by running `install`
with no spec. The manifest settles the lock, so only the manifest has to be
merged by hand. For example, suppose one branch moved `args` to `v0.1.2` and
another added `guard`, and the merged manifest asks for both:

1. Each side of the lock is read as a whole lock, and the base section of
   `diff3` style is dropped.
2. Each dependency keeps our entry while it still matches the manifest, and
   takes theirs otherwise, so `args` comes from one side and `guard` from the
   other. A dependency that neither side matches is resolved again.
3. The files either side vendored count as written by `install`, so the files
   only the losing side vendored are deleted.
4. A clean lock is written, ready to `git add`.

`install --frozen` fails on a conflicted lock, because a clean lock is always
a change. A manifest with conflict markers is rejected, because it records what
you asked for, and only you can merge that.

## Local overrides: `nvelope.local.json`

`nvelope.local.json` replaces dependencies for one machine, and changes neither
`nvelope.json` nor the lock. An example is a test of an edit to `guard.nvim`
that you did not commit:

```json
{ "dependencies": { "guard": "../guard.nvim" } }
```

The file has the same format as [`nvelope.json`](#manifest-nvelopejson), with
these rules:

- It may set only `dependencies` and `dev_dependencies`. Any other field is an
  error.
- Each alias must be in the same section of `nvelope.json`. Any other alias is
  an error.
- An entry replaces the `repo` and `ref` of the entry it overrides. It keeps
  that entry's `entry`, `root`, and `exclude`, unless it sets them itself.
- An entry without a ref names a folder, and nvelope links the files in it as
  they are now, without git. Its registry folder ends in `@worktree` instead
  of a commit.
- An entry with a ref is checked out with git, like any dependency.
- The override also replaces the repo where another dependency vendors it. An
  example is an override of `args`, which `guard` also vendors: both copies
  then come from the override.
- The project must use [`fs` storage](#fs-storage).

Every command that changes `vendor/` first makes it match the lock, then
rebuilds each dependency that an override changes. `install` prints one
`built <alias> from nvelope.local.json` line for each of them.
[`unlink`](#unlink) puts back the locked files.
[`link`](#link) and `unlink` edit the file for you, and you can also edit it
by hand and run `nvl install`. `bundle` and `install --frozen` refuse to run
while an override is in place. Pass `--force` to `nvl bundle` to bundle the
overridden tree. `nvl init` adds the file to `.gitignore`.

## Module ids

Every `.lua` file below the source root becomes a module. The id is derived by
removing the `.lua` suffix and replacing directory separators with dots:

| File                                                        | Module id       |
| ----------------------------------------------------------- | --------------- |
| `lua/myplugin.lua`                                          | `myplugin`      |
| `lua/myplugin/core.lua`                                     | `myplugin.core` |
| `lua/myplugin/init.lua`                                     | `myplugin`      |
| `lua/myplugin/init.lua` when `lua/myplugin.lua` also exists | `myplugin.init` |
| `lua/init.lua`                                              | `init`          |

`lua/foo.lua` shadows `lua/foo/init.lua` for `require 'foo'`, so the directory's
init file remains addressable as `foo.init`. A root `lua/init.lua` becomes
`init` because there is no parent module name to attach it to.

Two files can map to the same id when dots are used in filenames. For example,
`lua/a/b.lua` and `lua/a.b.lua` both become `a.b`. The bundler rejects that
layout with `module id collision`.

## Virtual modules

A module id of the form `<name>.vendor.nvl.<kind>` is reserved for nvelope.
Nvelope supplies both its development implementation and its build-time
evaluation. The current virtual modules are `build`, `embed`, and `types`.

Development behavior for every module:

- `nvl install` writes `lua/<name>/vendor/nvl/<kind>.lua` for every current
  virtual module, even when the source does not use it yet.
- Each file is a real development implementation, not a no-op.
- `vendor/.gitignore` lists `/nvl/`, so the files are never committed.
- `nvl install` restores a missing or edited file, including under `--frozen`,
  and reports it as `restored virtual module <kind>`.
- `nvl bundle` skips the generated development files.

No `nvelope.json` entry is needed.

### `build`

`<name>.vendor.nvl.build` exposes build metadata:

```lua
local build = require 'myplugin.vendor.nvl.build'

return {
  mode = build.mode,
  version = build.version,
  commit = build.commit,
}
```

The development implementation reports `mode = 'development'`,
`version = 'dev'`, and `commit = 'dev'`.

A production build reports `mode = 'production'`. It runs
`git describe --tags --always --dirty` from the project root for `version`,
and removes a leading `v` before a digit, so tag `v0.2.0` reports `0.2.0`.
It reads the full current commit SHA for `commit`. Outside a git repository,
it reports `version = '0.0.0'` and `commit = 'unknown'`.

A bundle holds the production module as a
[constant module](#constant-modules), so each read of `mode`, `version`, and
`commit` becomes a string literal before dead-code removal. A branch such as
`if build.mode == 'production' then ... end` therefore disappears from a
production bundle. The bundle fails when the binding reads an unknown field,
as in `myplugin.vendor.nvl.build has no field arch`, or assigns to a field.

### `embed`

`<name>.vendor.nvl.embed` makes a file available to source code:

```lua
local embed = require 'myplugin.vendor.nvl.embed'
local query = embed.text('queries/highlights.scm')
```

`embed.text(path)` takes one literal string path, relative to the project
root. The project root is the folder holding the nearest `nvelope.json` above
the source root, or the parent of a source root named `lua` when there is no
manifest, or the source root itself otherwise.

The development implementation returns the file contents from disk.

Build and install behavior:

- The build transform follows a local binding such as
  `local embed = require 'myplugin.vendor.nvl.embed'`.
- `embed.text('literal')` becomes a Lua string literal with the file contents,
  encoded on one line so line numbers stay intact.
- The build fails when the file is missing, the path is not a literal string,
  or the local binding calls a method other than `text`.
- Calls inside a branch removed by dead-code elimination do not read assets.
- Dependencies installed as bundles or `fs` files are evaluated the same way,
  so a consumer never needs their asset files at runtime.

### `types`

`<name>.vendor.nvl.types` checks a value against a LuaCATS class or alias at
runtime. The annotations are the only definition of each type:

```lua
--- @class (exact) myplugin.Opts
--- @field name string
--- @field mode? 'n'|'v'
--- @field keys table<string, fun()>

local types = require 'myplugin.vendor.nvl.types'

function M.setup(opts)
  opts = types.check(opts, 'myplugin.Opts')
end
```

`types.check(value, name, what)` returns `value` itself when it matches.
Otherwise it raises an error that lists each mismatch. It also raises when
`name` is not a class or alias, or when the type cannot be checked (see
below). For the editor, `check` returns the type that `name` names.

To get a result in place of an error, call it through `pcall`:
`local ok, err = pcall(types.check, value, 'myplugin.Opts')`. A bundle
validates the name in this form too. The message then has no location,
because `pcall` is the caller.

`what` is optional. It names the value in the error, in place of the type
name. An example is `types.check(opts, 'myplugin.Opts', 'setup opts')`, whose
error reads `setup opts: .name: expected string, got 1`.

`types.check_list(value, name, what)` checks that `value` is a list whose
items each match `name`, and returns `value`. For the editor, it returns a
list of the type that `name` names, so a list needs no alias of its own. An
error names the value `name[]` when `what` is not given, as in
`myplugin.Item[]: [2].id: expected integer, got "x"`. Like `check`, it can be
called through `pcall`.

`types.check_json(text, name, what)` decodes the JSON `text` and checks the
result as `check` does. JSON `null` becomes nil, so an optional field accepts
it. Text that is not JSON raises an error of the same form, as in
`gh output: invalid JSON: Expected value but found T_END at character 1`.
When `text` is nil, such as the output of a command that wrote nothing, the
error reads `gh output: expected JSON text, got nil`.
`types.check_json_list(text, name, what)` does the same and checks the result
as `check_list` does, so a `null` item is reported as a hole.

A mismatch error starts with the location of the call, then the type name. One
problem fits on one line. Several problems are sorted by path, one per line:

```text
lua/myplugin/init.lua:11: myplugin.Opts: 2 problems:
  .color: unexpected key
  .name: expected string, got 1
```

When a value matches no alternative of a union, the error reports the
problems of one alternative when it can choose one:

- It chooses the only alternative whose problems are inside the value, such
  as the one table alternative of a table. For `my.Circle|string` and the
  value `{ r = 'x' }`, the error is `.r: expected number, got "x"`.
- When each class of the union declares one field as a different literal,
  it chooses the class whose literal the value has. For
  `my.Circle|my.Square`, where `kind` is `'circle'` or `'square'`, the value
  `{ kind = 'square', r = 2 }` gives `.r: unexpected key` and
  `.side: expected number, got nil`.
- Otherwise it names the whole union. For `integer|'auto'` and the value
  `1.5`, the error is `expected integer|'auto', got 1.5`. An alias also lists
  its alternatives, as in `expected my.Mode ('n'|'v'), got "x"`.

A path is `.name`, `["other key"]`, or `[1]`. A tail call such as
`return types.check(...)` has no location, because Lua drops the caller's
frame.

Supported annotations:

- `@class` with fields, parents (`: Base`), and the `(exact)` modifier. A class
  accepts keys it does not declare, and `(exact)` rejects them.
- `@field` with a name, a quoted key (`["key"]`), a number key (`[1]`), or an
  index type (`[string]`). A trailing `?` makes the field optional. Access
  modifiers such as `private` are ignored.
- `@alias`, on one line or with `---|` alternatives.
- `@enum` before the assignment of a table, such as
  `local Mode = { NORMAL = 'n', VISUAL = 'v' }`. The enum accepts the values
  of the table, which must be string, number, or boolean literals, so a
  mismatch reads `expected my.Mode ('n'|'v'), got "x"`. `@enum (key)` accepts
  the keys instead.
- In a type: `any`, `unknown`, `nil`, `boolean`, `number`, `integer`, `string`,
  `table`, `function`, `thread`, `userdata`, `lightuserdata`, unions (`A|B`),
  optional types (`T?`), arrays (`T[]`), `table<K, V>`, shapes
  (`{ k: T, k?: T, [K]: V }`), tuples (`[A, B]`), string, number, and boolean
  literals, parentheses, and `fun(...)`. A function type checks only that the
  value is a function.
- An array checks each index from 1 to the largest, as `table.maxn` gives
  it, so a hole such as `{ [1] = 'a', [3] = 'c' }` reports
  `[2]: expected string, got nil`.

These forms cannot be checked, so `check` raises when it reaches one:
a generic class or alias, an `@enum` whose table holds a value that is not a
literal, any class modifier other than `(exact)`,
and a generic type other than `table<K, V>`. A table whose fields come from its
constructor, with no `@field` lines, has no fields to check.

The development implementation reads the annotations of every `.lua` file
under the project's `lua/` folder on the first call. It reads them again when
a name is unknown, so a class added during a session is found without a
restart.

Each class or alias becomes one checker, made from combinators named after
the LuaCATS forms. An example is `myplugin.Opts` above:

```lua
['myplugin.Opts'] = t.class('myplugin.Opts', {
  keys = t.table(t.string(), t.fun('fun()')),
  mode = t.optional(t.union(t.literal 'n', t.literal 'v')),
  name = t.string(),
}, { exact = true }),
```

A checker names another class or alias with `ref '<name>'`. A class or alias
that cannot be checked becomes `t.invalid '<why>'`, which raises when a check
reaches it. Literal strings are written with single quotes in these checkers
and in their errors.

Bundle and install behavior:

- A module that requires `<name>.vendor.nvl.types` adds a generated types
  module to the bundle. It holds the checkers of the classes that its calls
  name, and of the classes and aliases those reach, and no other. The bundle
  does not read source files at runtime.
- The bundle fails when a call names a class that is unknown or cannot be
  checked, when the name is not a literal string, or when the local binding
  calls a function other than `check`. The error names the file and line of
  the call.
- Calls inside a branch removed by dead-code elimination are not validated.
- Dependencies installed as bundles or `fs` files carry their own types module.

## Generated bundle

The generated file defines a module table named `__mods` and returns either the
named module's value or, with no module, a registry table keyed by module id.

- Every module is written as Lua 5.1, the language every Neovim build loads,
  in a build and in a vendored dependency alike. LuaJIT's extension syntax is
  lowered: `continue`, compound assignment (`x += 1`), arrow functions,
  ternaries, `??`, `?.`, `&&`, `||`, `!=`, `!`, bitwise operators (to the
  `bit` module, which every Neovim build has), `const`, binary literals,
  number underscores, and the `\x`, `\z`, and `\u{}` escapes. The module is
  then re-indented with normalized spaces. Both steps keep each line break, so
  an error's line still names the source line.
- Each module is stored as a function named after a hash of its code,
  `__mods._<hash>`, where `<hash>` is 32 hex digits. Identical modules of one
  package share one function; see
  [Why bundles share identical modules](explanation.md#why-bundles-share-identical-modules).
- A resolved `require 'myplugin.util'` becomes a direct call to that function,
  `__mods._<hash>("myplugin.util")`, which passes the id to the module's `...`.
- A call the linker cannot resolve remains a host `require` call.
- A bundled module is evaluated at most once per Lua state and caches its
  value in `package.loaded` under `nvelope/1:<hash>`, with the hash
  from its name, so every bundle shares it. So executing the same file again, for example
  with `nvim -l` and then `require`, reuses every library module, and two
  bundles that vendor the same build of a library load it once; see
  [Why bundles share identical modules](explanation.md#why-bundles-share-identical-modules).
- A file executed again evaluates its entry again, outside the cache and with
  an empty `arg`, because the entry's value from the earlier execution may not
  exist yet. State local to the entry is therefore not shared, as with
  `require` on the source; see
  [Why a file executed again shares its modules](explanation.md#why-a-file-executed-again-shares-its-modules).
- A require cycle raises `loop or previous error loading module '<name>'`.
- A bundle that returns a module evaluates that module, and only what it
  statically requires, when it is required. Installing `build myplugin`'s
  output as `lua/myplugin.lua` makes `require 'myplugin'` behave as it did for
  the source tree.
- A registry contains one loader per bundled module:

  ```lua
  local bundle = require 'myplugin'
  local myplugin = bundle['myplugin']()
  local core = bundle['myplugin.core']()
  ```

- The registry is lazy: creating it evaluates no modules, and calling a loader
  evaluates that module at most once. A loader returns the module's value as a
  static call would.
- A module with no return value yields `true`, exactly as `require` yields for
  the source, whether it is reached by a static call, a loader, or `require`
  on the bundle.
- Indexing the registry with a literal id lets the language server use the
  module's type. This is less ergonomic than a callable `bundle('id')`, but the
  call form would need a written return type for every module; see
  [When to choose a registry](explanation.md#when-to-choose-a-registry).
- In both shapes the bundle's modules are private: the host caches only the
  bundle itself under the bundle's name, and the module cache under a key that
  is not a module name.
- The header records the shape as `-- returns: <entry>` or
  `-- returns: registry`.
- Every module except the returned one sees `arg` as an empty table, so a
  library's own main guard never runs. In a registry, every module sees it.
  `debug.getinfo` reports the bundle file for every module; see
  [Why libraries see an empty `arg`](explanation.md#why-libraries-see-an-empty-arg).

With `--bin`, the file also starts with the shebang
`#!/usr/bin/env -S nvim --clean -l` and a modeline, and carries the executable
bit. The returned module decides whether it is the main script, so executing
the file runs its own `main` guard and requiring it returns its exports.

See [How static linking works](explanation.md#how-static-linking-works) for the
reason behind these rules.

## Programmatic API

### `Nvelope.bundle(opts)`

```lua
local Nvelope = require 'nvelope'
local result = Nvelope.bundle { entry = 'myplugin' }
```

`entry` names the returned module; leave it out for a registry. `root` defaults
to `lua`, `out` defaults as in [`bundle`](#bundle), and `exclude` defaults to an
empty list. Set `bin = true` to make the output executable, which needs
`entry`. `define` maps each key to its value, as [`--define`](#defines) does.
An unknown option, or an option of the wrong type, raises an error that names
it.

```lua
{
  out = 'dist/myplugin.lua',
  entry = 'myplugin',
  modules = 12,
}
```

`out` is the output path, `entry` is the returned module id (nil for a
registry), and `modules`
is the number of emitted modules. `bundle` raises on failure. The process
boundary around it is private; running the script or a `--bin` bundle is the
supported way to get the summary, error, and exit-status behavior.

## Validation

The bundler stops before writing a bundle when:

- The named module is not in the bundle, because no file maps to it or because
  it is excluded.
- `--bin` is given without a module.
- No module is named, no `--out` is given, and the root does not hold exactly
  one package.
- A module has a syntax error. The error names the source file.
- A module uses syntax that Lua 5.1 cannot express: `goto`, labels, or
  64-bit integer (`1LL`) or imaginary (`1i`) literals. The error names the
  source file.
- The output path is inside the source root.
- Two files map to the same module id.
- An `--exclude` glob is invalid.
- A virtual module call has a missing asset, a non-literal path, an unknown
  method or field, or assigns to a field.
- A `types` call names a class or alias that is unknown or cannot be checked,
  or names it with something other than a literal string.
- A module reads a field that a constant module does not have, or assigns to
  a constant module.

Every command that reads `nvelope.json` or `nvelope.lock.json` stops
before changing anything when either file is not valid JSON or does not match
its class. The error names the file and lists each problem with its path, for
example `nvelope.json: .dependencies.dep.repo: expected string, got nil`.

Byte-order marks and shebangs are removed from module sources, and a missing
final newline is added.

## Project layout

- `README.md` — tutorial and documentation entry point.
- `lua/nvelope.lua` — the CLI entry point and the public `bundle` API.
- `lua/nvelope/build.lua` — the `build` command, which runs build scripts.
- `lua/nvelope/bundle.lua` — the bundler core.
- `lua/nvelope/deps.lua` — the `install`, `remove`, `update`, and
  `outdated` commands.
- `lua/nvelope/git.lua` — the git commands for dependencies and build
  metadata.
- `lua/nvelope/files.lua` — file and JSON I/O.
- `lua/nvelope/scaffold.lua` — the `init` command and its file templates.
- `lua/nvelope/transform.lua` — the pipeline of source transforms that
  every bundled module passes through.
- `lua/nvelope/transform/define.lua` — the `--define` pass.
- `lua/nvelope/transform/fold.lua` — the pass that replaces reads of a
  constant module's fields.
- `lua/nvelope/transform/dead_code.lua` — the pass that removes branches
  that can never run.
- `lua/nvelope/transform/require.lua` — the pass that links static
  requires.
- `lua/nvelope/transform/virtual.lua` — the passes that evaluate virtual
  modules.
- `lua/nvelope/virtual.lua` — virtual module names, development sources,
  asset root resolution, and build metadata.
- `lua/nvelope/types/annotations.lua` — reads LuaCATS annotations.
- `lua/nvelope/types/generate.lua` — writes annotations as `types` checkers.
- `lua/nvelope/types/lib.lua` — the combinators that the checkers use.
- `lua/nvelope/parser/ast.build.lua` — the build script that writes the AST
  classes, `lua/nvelope/parser/ast.lua`.
- `lua/nvelope/version.lua` — the version a checkout reports.
- `lua/nvelope/vendor/args.lua` — vendored args.nvim argument parser.
- `lua/nvelope/vendor/test.lua` — vendored test.nvim runner, a dev
  dependency.
- `TODO.md` — known gaps that are out of scope for now.
- `docs/how-to.md` — task-oriented guides.
- `docs/reference.md` — this reference.
- `docs/explanation.md` — design rationale and limitations.
- `spec/*_spec.lua` — black-box tests using temporary fixture trees, one file per area.
- `spec/virtual_spec.lua` — tests for virtual modules, embedding, and build
  metadata.
- `spec/helpers.lua` — the fixture, CLI, and git helpers the spec files share.
- `dist/` — generated bundles; git-ignored.
