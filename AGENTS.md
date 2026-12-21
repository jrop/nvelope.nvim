# nvelope - Agent Development Guide

## Project

nvelope is a package manager and bundler for Neovim plugin developers, not a
plugin manager for end users. Its command, `nvl`, scaffolds a plugin (`init`),
vendors its dependencies under the plugin's own module name with a lock
(`install`, `update`, `remove`), runs its build scripts (`build`), bundles it
(`bundle`), and lints it (`lint`).

`lua/nvelope.lua` is the CLI, not a Neovim plugin. The bundler scans a source
root, maps each file to a module id, and emits one Lua file whose resolvable
`require` calls are linked directly to the bundled module functions. Calls that
cannot be resolved statically remain host `require` calls.

The CLI parses arguments with the vendored args.nvim copy at
`lua/nvelope/vendor/args.lua`. The release task bundles nvelope with
itself using `--bin`, so that require is also exercised during releases.

The file is also its own CLI entry point, so an example run is:

```sh
nvim --clean -l lua/nvelope.lua bundle morph --exclude '**/_test/**'
```

Nvelope also owns virtual modules under `<name>.vendor.nvl.*`. `build` exposes
build mode, version, and commit, and `embed` inlines file contents. `nvl
install` generates real development implementations under
`lua/<name>/vendor/nvl/`, ignores `/nvl/` in `vendor/.gitignore`, and restores
them like dev dependencies. Bundles and dependency installs evaluate both
modules ahead of time. `types` checks values against LuaCATS classes and
aliases: development generates checkers from the annotations on the first
call, and a bundle carries the same checker source as code.

A build script `x.build.lua` returns Lua source (a string) or data (a table),
and `nvl build` writes it to `x.lua`. Outputs git does not track are listed in
a managed block of the root `.gitignore`; committing one is the opt-in to keep
it. `bundle` and `install` run `build` first.

## Commands

All tasks use `mise`:

- `mise run fmt` - format with stylua
- `mise run fmt:check` - check formatting
- `nvim --clean -l lua/nvelope.lua build` - regenerate the committed
  output `lua/nvelope/parser/ast.lua` from `parser/ast.build.lua`;
  `build --check` fails when it is stale, and `ci` runs it
- `mise run lint` - type-check with `emmylua_check` (warnings are errors),
  with `VIMRUNTIME` from the checkout's `nvl nvim env` for `vars.nvim_default`,
  which `.emmyrc.json` reads. mise sets no global `VIMRUNTIME`.
- `mise run test` - run the specs against Neovim 0.12.6
- `mise run test:version [--coverage] <version>` - run the specs against one
  Neovim version through the checkout's `nvl nvim@<version>`, which installs
  it first (`nightly` is compared with its release once a day)
- `mise run test:all` - run the specs against every version in
  `vars.nvim_versions` (0.10.4, 0.11.7, 0.12.6, 0.13.0, and nightly)
- `mise run test:coverage` - run the 0.12.6 specs with line coverage of
  `lua/`, vendored files excluded
- `mise run ci` - `build --check`, `fmt:check`, `lint`, then `test:all`
- `mise run release` - publish the current `v*` tag to GitHub (maintainers only)

The specs run on test.nvim's own runner, so the suite needs no Lua, luarocks,
or busted install. Run one spec file, or narrow by case name, by invoking the
vendored file directly:

```sh
nvim --clean -l lua/nvelope/vendor/test.lua spec/define_spec.lua
nvim --clean -l lua/nvelope/vendor/test.lua --filter 'dev dependencies'
```

### Try an unreleased change in a consumer project

A consumer project runs the `nvl` release that its `mise.toml` pins. To try a
change before it is released, run this checkout's CLI from the consumer's
root. An example is a new function in the `types` virtual module, which
tuis.nvim needs before the next release:

1. Go to the consumer's root, for example `cd ../tuis.nvim`.
2. Run `nvim --clean -l ../nvelope.nvim/lua/nvelope.lua build`. It runs the
   consumer's `*.build.lua` scripts and rewrites its virtual modules, such as
   `lua/<name>/vendor/nvl/types.lua`, from this checkout.
3. Run the consumer's lint and tests.

Any other command works the same way, for example `install`. The virtual
modules are git-ignored, so the consumer's diff does not show them. The
pinned `nvl` writes them again on its next `nvl install`, including
`install --frozen`, and then the consumer loses the change. If that happens,
do step 2 again. Do not change the consumer's pin until the release exists.
After the release, set the pin to the new version and run `nvl install`.

To try an unreleased change in a dependency of a consumer, use `nvl link`
in the consumer, for example `nvl link test ../test.nvim`. It vendors the
dependency's working tree. Run `nvl unlink test` when you are done, which
deletes `nvelope.local.json` when it has no other link.

## Architecture

- **`lua/nvelope.lua`** - the CLI: one `COMMANDS` entry per subcommand
  owns its options, usage text, and `run`. It also exposes the public `bundle`
  API.
- **`lua/nvelope/build.lua`** - `build`: runs each `*.build.lua` (found by
  `files.own_lua`) in a child `nvim --clean -l` with cwd and rtp at the
  project, passes the result back as mpack, renders a string as formatted
  source with a generated-by line or a table as sorted data, between
  `-- stylua: ignore start` and `-- stylua: ignore end` (stylua documents only
  a range that closes in the scope it opens in), and keeps the `.gitignore`
  block of untracked outputs (`plan`, `run`, `check`). `run { frozen = true }` fails
  instead of rewriting a tracked file.
- **`lua/nvelope/bundle.lua`** - module-id resolution, file discovery,
  and static bundle assembly. `discover` runs `build` first, skips
  `*.build.lua`, adds the generated `build` and `types` virtual modules, and
  records the literal table of each constant module. It is separate
  from the CLI so `install` can bundle dependencies without requiring the CLI
  module while it is still loading.
- **`lua/nvelope/deps.lua`** - `install`, `remove`, `update`,
  `outdated`, `ls`, and `migrate`. `ls` reads only the lock: each lock entry records what
  the dependency vendors itself under `dependencies`, keyed by alias path
  (`inner/leaf`), because guard has no recursive schema. Every dependency is a git repository built from source: it parses
  each manifest entry once into a dependency value and owns the manifest and
  lock entries. Every bundle starts with `---@diagnostic disable`, and its
  locked `sha256` covers that line; every `fs` file silences its diagnostics
  too. A dev dependency
  (`dev_dependencies`) is vendored and managed like any other; `dev_excludes`
  turns a project's dev dependencies into excludes, which the `bundle` CLI
  applies to the cwd's project and `install` applies to a dependency's
  checkout. The lock records no dev flag: the manifest section is the one
  source. The manifest's top-level `storage` applies to every dependency:
  `fs` (the default) or `bundle`. An `fs` dependency is linked by
  `bundle.link` instead of bundled: one file per module at
  `lua/<name>/vendor/<host>/<owner>/<repo>@<commit:12>/<path>`
  (`.` encoded as `+`, other characters outside `[A-Za-z0-9_-]`
  percent-encoded), plus a shim at `vendor/<alias>.lua`, with each file's
  sha256 under `files` in the lock. Its own manifest is authoritative: its
  runtime dependencies are built from source at their locked commits, also
  as `fs`, and its vendored files are excluded. `vendor/` belongs to nvelope:
  every command that changes it deletes each file the lock does not record,
  and the folders that leaves empty, `install --frozen` reports them, and
  `bundle` refuses to run while any remain. The exceptions are
  `vendor/.gitignore`, which `save_project` rewrites from `dev_only` (the
  files only dev dependencies reach, also behind `dev_excludes`) and `/nvl/`,
  and the virtual module development files under `nvl/`, which `install`
  writes and `bundle` skips. `install --frozen` changes no tracked file: it
  still restores dev dependencies, fails on a stale `vendor/.gitignore`, and
  `sync` ends with an untrack hint when git tracks ignored files.
  `nvelope.local.json` (git-ignored, `fs` storage only) overrides manifest
  entries by alias with the `Manifest` DTO. `read_overrides` keys each
  replacement by the canonical URL of the repo it replaces, so `link_fs`
  also swaps that repo inside other dependencies. An override without a ref
  links the folder as it is (`link_fs` with commit `worktree`), and one with
  a ref goes through git. Every command ends in `finish_vendor_change`: it
  rebuilds the dependencies that an override reaches over the locked files,
  keeps those files from garbage collection, and never writes them to the
  manifest or the lock. `bundle` and `install --frozen` refuse while an override applies.
  `link` and `unlink` only edit `nvelope.local.json` and then `sync`.
- **`lua/nvelope/registry.lua`** - `fs` storage's file formats: a
  dependency's folder (`folder`), each module's path and require name
  (`module_path`, `name`, which follows the module id, so `dep/init.lua` is
  `…dep`), the registry file (`render`), a table of loaders for a
  dependency without an entry (`index`, at `<folder>/@index.lua`), and the
  shim. A registry file keeps the module's source line numbers: line 1 holds
  a one-line loader, cast inline to a generic `fun<T>` because emmylua loses
  the module's type when the body is a local, and opens
  `return __load(<key>, function(arg, ...) <source line 1>`; the file ends
  with `end, ...)` and `---@diagnostic disable`. It is cached under
  `nvelope/2:<url>@<commit>:<path>`, and only the script receives
  `arg`.
- **`lua/nvelope/git.lua`** - the git commands every dependency goes
  through: `latest_tag`, `branch_head`, `ref_kind`, and `checkout`, plus
  `init_repository`, which `init` runs.
- **Runtime validation** - every value that enters from outside is checked
  with `types.check` through nvelope's own `nvelope.vendor.nvl.types`, where
  it is used: the manifest and lock classes (`nvelope.deps.*`) and their
  rules in `deps.lua`, `bundle` options (`nvelope.bundle.Options`) and the
  `define` rules in `bundle.lua`. The call is
  `pcall(types.check, value, '<class>', what)`, so a bundle validates the name
  and the error, `nvl: <what>: ...`, has no location. A fresh checkout has no
  development files, so `lua/nvelope.lua` preloads the types module from
  `virtual.dev_source` when its file is missing.
- **`lua/nvelope/parser.lua`, `lua/nvelope/parser/`** - nvelope.parser: a
  lossless, error-recovering LuaJIT parser with
  text edits, patterns, scope analysis, lint rules, a compiler that lowers
  LuaJIT's extension syntax to Lua 5.1 (`compile`), and a formatter that keeps
  line breaks (`format`). `parser/ast.lua` is written by the build script
  `parser/ast.build.lua` and committed, so it bootstraps the parser that
  `build` itself uses. Its stylua ignore comments keep stylua from
  rewrapping it, because nvelope's formatter does not wrap long lines as
  stylua does. Its specs live in
  `spec/parser/`, and they run compiled output in PUC Lua 5.1, a system
  `lua5.1` or a `lua` that reports 5.1. mise does not install it. When no
  Lua 5.1 is found, `compile_spec` and `fuzz_spec` are pending.
- **`lua/nvelope/transform.lua`** - the pipeline every module source
  passes through, and the `Tree` class that passes use: `text` reads a node,
  `literal` evaluates a number or string literal, `parent` finds a node's
  parent, `is_assignment_target` tells a write from a read, and `replace`
  swaps node texts and returns the re-parsed tree. Trees are read-only, so a
  pass changes text and the tree is parsed again. `run` lowers each module to
  Lua 5.1 before the passes and formats it after them, so a build and an
  installed dependency both load in any Neovim build. `replace` keeps every
  pass's line numbers (see Static linking).
- **`lua/nvelope/transform/*.lua`** - passes from tree to tree. A pass reads
  what the build knows from `tree.build` and walks `tree.chunk` with
  `nvelope.parser`'s visitor; `syntax.lua` holds the node shapes that several
  passes look for. `PASSES` in `transform.lua` fixes their order: `define`,
  `fold`, `dead_code`, `virtual.after_dead_code`,
  `virtual.types`, then `require`. Dead-code removal reads the literals that define and
  constant folding insert, virtual calls read the paths that survive it, and a require
  in a removed branch is never linked.
- **`lua/nvelope/virtual.lua`** - virtual module names, generated development
  sources for every module, asset-root resolution, and build metadata
  (`build_source` writes the production `build` module as a literal table). It
  also writes the types module: both files inline `types/lib.lua` and end in
  `t.registry(module, function(ref) ... end)`. The dev file also inlines
  `types/annotations.lua` and `types/generate.lua` and generates the entries
  on the first check; the bundled one returns the entries' source. A checkout
  reads those files beside `virtual.lua`, and the self-bundle inlines them
  through `embed`.
- **`lua/nvelope/types/annotations.lua`** - reads `@class`, `@field`,
  `@alias`, and `@enum` lines from Lua sources into an index of classes and
  aliases. It requires nothing, because generated modules carry its text.
- **`lua/nvelope/types/generate.lua`** - writes an index as registry entries,
  one combinator call per type (`t.class`, `t.union`, `ref 'name'`, ...).
  `source(index, names?)` returns the entries the names reach and why each
  name cannot be checked; an entry that cannot be written is `t.invalid`.
  `entries(t, ref, index)` loads the source. It requires nothing.
- **`lua/nvelope/types/lib.lua`** - the combinators, named after LuaCATS
  forms, and `registry`, which loads its entries lazily (again for an
  unknown name) and raises one error listing each problem. It requires
  nothing.
- **`lua/nvelope/bundle.lua` types modules** - `discover` adds one generated
  types module for each `<name>.vendor.nvl.types` that a module requires, with
  the entries that literal `check` names reach. The require stays in the
  module and links to it normally, and `tree.build.types` maps each name to
  why it cannot be checked, which `virtual.types` reports.
- **`lua/nvelope/transform/fold.lua`** - `constant(src)` returns the table a
  module returns when its body is only `return <literal table>`; the pass
  replaces scalar field reads through a local `require` binding of such a
  module with literals, and fails on a missing field or an assignment.
- **`lua/nvelope/transform/virtual.lua`** - evaluates virtual modules at build
  time. It follows a simple local `require` binding.
  After dead-code removal it replaces `embed.text('literal')` with a
  single-line Lua string literal, and `types` validates `check` calls (a
  literal name is required). Each virtual `require` becomes an inert table so
  the require pass does not link a host module. The asset root is the nearest
  manifest directory above the source root, else the parent of a root named
  `lua`, else the root.
- **`lua/nvelope/scaffold.lua`** - `init`: the scaffold's file templates,
  and the test.nvim tag every scaffold pins (`TEST_REF`). The manifest is
  written with the dev dependency before anything is cloned, so `install`
  alone recovers from a failed clone.
- **`lua/nvelope/lint.lua`** - `lint`: runs nvelope.parser's six lint rules on
  every own Lua file (not `lua/<name>/vendor/`, `dist/`, or hidden folders),
  and reports one line per finding. A command's `run` may return an exit
  status after its output, which `main` passes to `os.exit`.
- **`lua/nvelope/nvim.lua`** - `nvl nvim`: installs exact
  Neovim releases and nightly from the GitHub release list into
  `$XDG_CACHE_HOME/nvelope/nvim/<version>/`, checked against the published
  sha256 (asset `digest`, else `shasum.txt`, else `<archive>.sha256sum`). Each
  version is extracted into a temporary folder and renamed into place.
  `install.json` records the install (`nvelope.nvim.Install`). Nightly is
  compared with its release when `checked_at` is a day old or more, and an
  unreadable release keeps the installed copy. `NVL_NEOVIM_RELEASES` points
  the specs at a `file://` release list whose archives hold a stub `bin/nvim`.
  `main` rewrites `nvl nvim@<v> <args>` to `nvl nvim exec <v> -- <args>`
  before parsing. `exec` puts the version's `bin` first on `PATH` and sets
  its `VIMRUNTIME`, so the specs' child `nvim` is the same version.
- **`skills/nvelope/SKILL.md`** - the agent skill that `nvl skill` prints,
  through nvelope's own `embed` virtual module, so the bundled `nvl` carries
  it. Keep it true to the CLI when a command or a message changes. A checkout
  without development files loads every virtual module from memory
  (`virtual.NAMES`), because `lua/nvelope.lua` requires `embed` at startup.
- **`lua/nvelope/self_update.lua`** - `self-update`: downloads the latest
  release with curl, checks it against `nvl.sha256`, and renames it over the
  running file. A copy under mise's installs is refused, because mise owns its
  version; `NVL_RELEASES_URL` points the specs at a `file://` release.
- **`lua/nvelope/files.lua`** - file and JSON I/O for building and
  vendoring. JSON is written with sorted keys so manifests diff cleanly.
- **`lua/nvelope/version.lua`** - `VERSION`, read from
  `vim.g.nvelope_version`, which the release task sets with `--define`.
- **`lua/nvelope/vendor/args.lua`** - vendored args.nvim v0.1.0 parser.
  Treat it as third-party code: update it from the upstream release rather than
  editing it in place.
- **`spec/*_spec.lua`** - black-box tests, one file per area: `cli`,
  `build` (build scripts, outputs, the `.gitignore` block, `--check`),
  `bundle` (bundle shape, bin bundles, registries, excludes), `init`, one file per
  transform pass (`require`, `define`, `dead_code`, `fold`), `virtual` (build metadata,
  embedding, and generated development modules), `virtual_types` (the types
  module in development, builds, and dependencies), `luacats` (annotation
  reading and checks, in process), `types`,
  `project_files` (manifest and lock validation), `deps`, and `fs` (`fs`
  storage). Each case
  writes a fixture tree to a temporary directory, runs the CLI in a child
  Neovim, and executes or inspects the emitted bundle. The `types` cases shell
  out to `emmylua_check`. Dependency cases run offline: the `remote` helper
  makes a local repository with a `file://` URL, and the `owner/repo`
  shorthand is tested through git's own `url.<base>.insteadOf` setting.
- **`spec/helpers.lua`** - what every spec file shares: fixtures, the CLI
  runner, and local remotes. Each spec file registers
  `after_each(h.remove_created)` to delete its temporary paths. Under
  `--coverage`, `cli` records the lines each CLI child runs and merges them
  into test.nvim's hit table, because test.nvim only reaches the children it
  starts itself.
- **`lua/nvelope/vendor/test.lua`** - test.nvim (spec API, assertions,
  runner, and coverage), vendored as a dev dependency, so no build of
  nvelope includes it. Specs import the spec API from it, i.e.,
  `describe`, `it`, and `assert` are locals, not busted globals. Its
  `assert.equal` and `assert.deep_equal` take `(got, want)`.

## Documentation

The documentation follows the four Diátaxis modes:

- **`README.md`** - the tutorial and front door. Keep it learning-oriented.
- **`docs/how-to.md`** - task-oriented recipes for users and maintainers.
- **`docs/reference.md`** - CLI, module ids, generated bundle, and Lua API.
- **`docs/explanation.md`** - why static linking, executable bundles, and
  self-hosting work the way they do.

Do not put implementation rationale in the README or how-to guide; link to the
explanation instead.

## Static linking

- Every module becomes a function in the generated `__mods` table, named
  after a hash of its code alone: `__mods._<hash>`. The hash (32 hex digits of
  a sha256) covers the package salt, the role (entry or library), and the
  linked text, which names the modules it calls by their own hashes. That
  text is canonical: a linked require is hashed as
  `require '__nvelope_registry__.<hash>'`, so the id passed in the call
  is not hashed. The
  module id is not part of it, so identical modules of one package share one
  function and one instance. The salt is the `salt` build option: the
  manifest's `name` for the cwd's project, the canonical repo URL for a
  dependency, and the first segment of the module id when neither applies.
- Modules are hashed after the modules they call. The members of a require
  cycle, sorted by id, are linked to each other as `__cycle_<i>`, and the
  cycle is hashed as one text; member i's hash covers that hash and `i`, and
  the cycle is then linked again under the final names.
- Direct `require 'literal'` and `require("literal")` calls are
  rewritten to `__mods._<hash>("literal")`, so the id still reaches the
  module's `...`.
- `pcall(require, 'literal')` and `xpcall(require, handler, 'literal')` are
  rewritten so the `require` argument becomes a forwarding function; this keeps
  type inference through `pcall`.
- Computed names, aliases, shadowed `require`/`pcall`/`xpcall`, excluded
  modules, and modules outside the bundle remain host requires.
- Every replacement keeps its module's line numbers: `Tree:replace` pads a
  shortened replacement with leading line breaks, prefixes `;` to a value that
  starts with `(` after another statement, and fails on a replacement that adds
  lines.
- A module with a syntax error, one that LuaJIT rejects when it compiles the
  lowered module (such as a `break` outside a loop), or one that Lua 5.1
  cannot express (`goto`, labels, `LL` or `i` literals) fails the build and
  names its file.
- Every module function is a thin wrapper around one generic `__load(key,
  name, fn, ...)`, which owns caching and cycle detection in a single `__loaded` table.
  The `fun(...): T` annotation carries each module's return type to the
  caller; a cache read before it is assigned would otherwise make every
  `require` of the bundle look nil-able. A module that returns nothing is
  cached as `true`, as `require` does. Wrappers are never reassigned, so
  `pcall` inference still has a stable function to look at.
- Each module is cached in `package.loaded` under `nvelope/1:<hash>`,
  with the hash from its name, and the loading
  marker is `package.loaded['nvelope/1']`. So two bundles that hold the
  same code load it once, a file executed twice (`nvim -l`, then a spec's
  `require` of the same file) builds each library module once, and a nested
  bundle's different `util` stays apart. The `/1` versions this protocol.
  The entry's body is the named `__entry(arg, ...)`: when the entry is already
  cached, the last line calls it directly with an empty `arg`, because the
  first execution may still be running it.
- `bundle <entry>` ends the bundle with `return __mods.<field>(<id>)`, so
  requiring it behaves like requiring the module. `bundle` with no entry
  returns a registry of lazy loaders instead, named after the root's one
  package. `--bin` needs an entry, prepends a shebang and modeline, and sets
  the executable bit; executing it lets the module's own `is_main` guard run.
- `--define <key>=<value>` replaces each read of a global name or dotted path
  with a Lua expression, in every module including vendored bundles. Field
  names, table keys, strings, comments, and names the module declares itself
  are left alone; an unmatched key is silent; an
  assignment to a defined key, or through it, is a build error.
- Dead-code removal runs on every build. It removes an `if`/`elseif`/`while`
  branch only when its condition is built from literals, `not`, `==`, `~=`,
  parentheses, or an `and`/`or` whose left side decides the result. A kept
  branch becomes `do ... end`, and a statement removed whole becomes `do end`,
  so scope, `return`, and neighboring lines behave as before.
- Every module except the entry (every module, in a registry bundle) begins
  with `local arg = {}`. All modules share the bundle's source path, so without it
  a library's own `is_main` guard would pass whenever the bundle is executed.
  `debug.getinfo` still reports the bundle file for every module; see
  `docs/explanation.md` ("Why libraries see an empty `arg`").
- The entry is looked up by module id, so its file rules are exactly the module
  id rules.

## Test environment

The host (test.nvim runner) is an isolated headless Neovim invoked as
`nvim --clean -l`. Specs invoke the CLI in a child Neovim, so they exercise the
same `main` boundary a user does. The generated bundle is then executed
in-process, where `vim.*` is available.

A fixture proves that bundling works by requiring a module that exists only in
the fixture directory. The host's `package.path` cannot see that module, so a
successful `require` must have been statically linked into the bundle.

## Conventions

- LuaJIT; do **not** use goto.
- Hand-written types are namespaced by module path, as the generated ones are:
  `nvelope.deps.Dependency` lives in `lua/nvelope/deps.lua`.
- Stylua: single quotes, no call parentheses for simple statements, 2-space
  indent, 100-column width, sorted requires.
- Generated bundles are build artifacts and live under `dist/`, which is
  git-ignored.
- nvelope.parser is part of nvelope, not a vendored dependency. Change it
  here, with its specs in `spec/parser/`.
- Virtual modules use the reserved namespace `<name>.vendor.nvl.*` and need no
  manifest entry. Their generated development files live under
  `lua/<name>/vendor/nvl/`, are ignored by `/nvl/` in `vendor/.gitignore`, are
  skipped by build discovery, and are rewritten on `install`. Builds and
  dependency installs evaluate them ahead of time. A development implementation
  must be real behavior, never a no-op.
- `TODO.md` also records the planned `hot` and `trace` virtual modules. Do not
  add them yet.
- The release task builds `lua/` with `--bin` into the extensionless
  `dist/nvl` asset, and packs it into `dist/nvl.tar.gz` for mise, with `--define` setting the version it reports. The
  self-bundle inlines the vendored parser, keeps the `require 'nvelope'`
  return shape, and carries its own shebang and modeline. The source keeps its
  `.lua` extension so `stylua`, `emmylua_check`, and `require 'nvelope'`
  keep working during development.
- Module ids follow Neovim's lookup order: `lua/foo.lua` shadows
  `lua/foo/init.lua`, so the init file is addressable as `foo.init`.
- `VERSION` in `lua/nvelope/version.lua` falls back to the version a
  checkout reports. The release task defines `vim.g.nvelope_version` as
  the tag, so the published `--version` always matches its release.
- Do not reintroduce `--source-strings`: sources are always emitted as code so
  language-server annotations remain visible.
