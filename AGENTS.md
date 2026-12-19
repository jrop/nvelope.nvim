# nvelope - Agent Development Guide

## Project

nvelope is a package manager and bundler for Neovim plugin developers, not a
plugin manager for end users. Its command, `nvl`, scaffolds a plugin (`init`),
vendors its dependencies under the plugin's own module name with a lock
(`install`, `update`, `remove`), builds it (`build`), and lints it (`lint`).

`lua/nvelope.lua` is the CLI, not a Neovim plugin. The bundler scans a source
root, maps each file to a module id, and emits one Lua file whose resolvable
`require` calls are linked directly to the bundled module functions. Calls that
cannot be resolved statically remain host `require` calls.

The CLI parses arguments with the vendored args.nvim copy at
`lua/nvelope/vendor/args.lua`. The release task bundles nvelope with
itself using `--bin`, so that require is also exercised during releases.

The file is also its own CLI entry point, so an example run is:

```sh
nvim --clean -l lua/nvelope.lua build morph --exclude '**/_test/**'
```

Nvelope also owns virtual modules under `<name>.vendor.nvl.*`. `build` exposes
build mode, version, and commit, and `embed` inlines file contents. `nvl
install` generates real development implementations under
`lua/<name>/vendor/nvl/`, ignores `/nvl/` in `vendor/.gitignore`, and restores
them like dev dependencies. Builds and dependency installs evaluate both
modules ahead of time.

## Commands

All tasks use `mise`:

- `mise run fmt` - format with stylua
- `mise run fmt:check` - check formatting
- `mise run generate` - generate `lua/nvelope/dto.types.lua` from the guard
  schemas; skipped while the output is newer than its sources
- `mise run generate:ast` - regenerate `lua/nvelope/parser/ast.lua` from the
  AST schema in `scripts/ast-schema.lua`; `generate:ast:check` fails when it
  is stale, and `ci` runs it
- `mise run lint` - `generate`, then type-check with `emmylua_check` (warnings
  are errors)
- `mise run test` - run the specs against Neovim 0.12.6
- `mise run test:version [--coverage] <version>` - run the specs against one
  Neovim version, which mise installs first (`nightly` is refreshed when its
  tag moves)
- `mise run test:all` - run the specs against every version in
  `vars.nvim_versions` (0.10.4, 0.11.7, 0.12.6, 0.13.0, and nightly)
- `mise run test:coverage` - run the 0.12.6 specs with line coverage of
  `lua/`, vendored files excluded
- `mise run ci` - `fmt:check` then `lint` then `test:all`
- `mise run release` - publish the current `v*` tag to GitHub (maintainers only)

The specs run on test.nvim's own runner, so the suite needs no Lua, luarocks,
or busted install. Run one spec file, or narrow by case name, by invoking the
vendored file directly:

```sh
nvim --clean -l lua/nvelope/vendor/test.lua spec/define_spec.lua
nvim --clean -l lua/nvelope/vendor/test.lua --filter 'dev dependencies'
```

## Architecture

- **`lua/nvelope.lua`** - the CLI: one `COMMANDS` entry per subcommand
  owns its options, usage text, and `run`. It also exposes the public `build`
  API.
- **`lua/nvelope/build.lua`** - module-id resolution, file discovery,
  and static bundle assembly. It is separate
  from the CLI so `install` can build dependencies without requiring the CLI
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
  turns a project's dev dependencies into excludes, which the `build` CLI
  applies to the cwd's project and `install` applies to a dependency's
  checkout. The lock records no dev flag: the manifest section is the one
  source. The manifest's top-level `storage` applies to every dependency:
  `fs` (the default) or `bundle`. An `fs` dependency is linked by
  `build.link` instead of bundled: one file per module at
  `lua/<name>/vendor/<host>/<owner>/<repo>@<commit:12>/<path>`
  (`.` encoded as `+`, other characters outside `[A-Za-z0-9_-]`
  percent-encoded), plus a shim at `vendor/<alias>.lua`, with each file's
  sha256 under `files` in the lock. Its own manifest is authoritative: its
  runtime dependencies are built from source at their locked commits, also
  as `fs`, and its vendored files are excluded. `vendor/` belongs to nvelope:
  every command that changes it deletes each file the lock does not record,
  and the folders that leaves empty, `install --frozen` reports them, and
  `build` refuses to run while any remain. The exceptions are
  `vendor/.gitignore`, which `save_project` rewrites from `dev_only` (the
  files only dev dependencies reach, also behind `dev_excludes`) and `/nvl/`,
  and the virtual module development files under `nvl/`, which `install`
  writes and `build` skips. `install --frozen` changes no tracked file: it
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
  manifest or the lock. `build` and `install --frozen` refuse while an override applies.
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
- **`lua/nvelope/dto.lua`** - guard schemas for every value that enters
  from outside: the manifest, the lock, and `build` options. `check` validates
  against one and raises a message naming each problem. The LuaCATS classes
  (`nvelope.dto.*`) are generated into the git-ignored `dto.types.lua`, so
  never hand-write a class for a DTO; edit the schema and run `generate`. The
  module requires only guard, because the generator loads it on its own.
- **`lua/nvelope/parser.lua`, `lua/nvelope/parser/`** - nvelope.parser: a
  lossless, error-recovering LuaJIT parser with
  text edits, patterns, scope analysis, lint rules, a compiler that lowers
  LuaJIT's extension syntax to Lua 5.1 (`compile`), and a formatter that keeps
  line breaks (`format`). `parser/ast.lua` is generated by
  `scripts/ast-schema.lua` (`mise run generate:ast`). Its specs live in
  `spec/parser/`, and they run compiled output in PUC Lua 5.1 (`lua = "5.1.5"`
  in mise.toml, or a system `lua5.1`).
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
  `virtual.before_dead_code`, `dead_code`, `virtual.after_dead_code`, then
  `require`. Dead-code removal reads the literals that define and build
  metadata insert, virtual calls read the paths that survive it, and a require
  in a removed branch is never linked.
- **`lua/nvelope/virtual.lua`** - virtual module names, generated development
  sources for every module, asset-root resolution, and build metadata.
- **`lua/nvelope/transform/virtual.lua`** - evaluates virtual modules at build
  time. It follows a simple local `require` binding.
  Before dead-code removal it replaces direct reads of `build.mode`,
  `build.version`, and `build.commit` with string literals. After dead-code
  removal it replaces `embed.text('literal')` with a single-line Lua string
  literal. Each virtual `require` becomes an inert table so the require pass
  does not link a host module. The asset root is the nearest manifest directory
  above the source root, else the parent of a root named `lua`, else the root.
- **`lua/nvelope/scaffold.lua`** - `init`: the scaffold's file templates,
  and the test.nvim tag every scaffold pins (`TEST_REF`). The manifest is
  written with the dev dependency before anything is cloned, so `install`
  alone recovers from a failed clone.
- **`lua/nvelope/lint.lua`** - `lint`: runs nvelope.parser's six lint rules on
  every own Lua file (not `lua/<name>/vendor/`, `dist/`, or hidden folders),
  and reports one line per finding. A command's `run` may return an exit
  status after its output, which `main` passes to `os.exit`.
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
- **`lua/nvelope/vendor/guard.lua`** - vendored guard v0.1.0, the schema
  library behind `dto.lua`. It is also the type generator `generate` runs.
  Treat it as third-party code, like args.
- **`spec/*_spec.lua`** - black-box tests, one file per area: `cli`,
  `build` (bundle shape, bin bundles, registries, excludes), `init`, one file per
  transform pass (`require`, `define`, `dead_code`), `virtual` (build metadata,
  embedding, and generated development modules), `types`,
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
- `build <entry>` ends the bundle with `return __mods.<field>(<id>)`, so
  requiring it behaves like requiring the module. `build` with no entry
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
