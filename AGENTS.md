# nvelope - Agent Development Guide

## Project

nvelope is a package manager and bundler for Neovim plugin developers, not a
plugin manager for end users. Its command, `nvl`, scaffolds a plugin (`init`),
vendors its dependencies under the plugin's own module name with a lock
(`install`, `update`, `remove`), runs its build scripts (`build`), bundles it
(`bundle`), formats it (`fmt`), and checks its types and style (`check`).

`FEATURES.md` lists what nvelope does and guarantees, and why. Before you add,
change, or remove a feature, read it, and update it in the same change. It never
names a file or a function.

`lua/nvelope.lua` is the CLI, not a Neovim plugin. The bundler scans a source
root, maps each file to a module id, and emits one Lua file whose resolvable
`require` calls are linked directly to the bundled module functions. Calls that
cannot be resolved statically remain host `require` calls.

The CLI parses arguments with the vendored args.nvim copy at
`lua/nvelope/vendor/args.lua`. The release script bundles nvelope with
itself using `--bin`, so that require is also exercised during releases.

The file is also its own CLI entry point, so an example run is:

```sh
nvim --clean -l lua/nvelope.lua bundle morph --exclude '**/_test/**'
```

Nvelope also owns virtual modules under `<name>.vendor.nvl.*`. `build` exposes
build mode, version, and commit, and `embed` inlines file contents. `nvl
install` generates real development implementations under
`lua/<name>/vendor/nvl/`, which git tracks so a fresh clone runs, and
restores them when they are missing. Bundles and dependency installs evaluate
both modules ahead of time. A types module, which checks values against
LuaCATS classes and aliases, is an ordinary build output: a build script
(`return require('myplugin.vendor.nvl.types').generate()`) writes it as
generated combinator calls, one entry per class a literal `check` name
reaches, so development and a bundle run the same file. The virtual module
`types` is build-time only: install writes a stub whose `generate()` raises,
and the build runner's loader answers `*.vendor.nvl.types` with nvl's real
generator (`_types` on the CLI module) for the script's own output module. It
is the only build-time API; do not add others without the user. No
annotation reader ships.

A build script `x.build.lua` returns Lua source (a string) or data (a table),
and `nvl build` writes it to `x.lua`. Outputs are committed, so a
plain `git clone` works without `nvl`. `bundle` and `install` run `build` first.

## Commands

The scripts are in `nvelope.json`, and `mise` installs the tools they use. Run
them with the checkout's `nvl`, i.e. `nvim --clean -l lua/nvelope.lua run <script>`:

- `fmt` - format with this checkout's `nvl fmt`
- `fmt:check` - check formatting
- `lint` - type-check with this checkout's `nvl check`, where a warning fails
  too. Do not use
  `emmylua_check` here: it cannot narrow a union by a tag
- `lint:all` - the same with the types of each Neovim version in `test:all`, in
  parallel. The types of an older Neovim can give other findings
- `test` - run the specs against Neovim 0.13.0. `run --neovim <version> test`
  runs them against another version, which it installs first (`nightly` is
  compared with its release once a day)
- `test:all` - run the specs against 0.10.4, 0.11.7, 0.12.6, 0.13.0, and
  nightly, in parallel, with 2 workers each so that they do not overload the
  CPU
- `test:coverage` - run the specs with line coverage of `lua/`, vendored files
  excluded
- `ci` - `build --check`, `fmt:check`, `lint:all`, then `test:all`. The GitHub
  workflow runs this script
- `release` - publish the current `v*` tag to GitHub with `scripts/release.sh`
  (maintainers only)

One command is not a script:

- `nvim --clean -l lua/nvelope.lua build` - regenerate the committed
  output `lua/nvelope/parser/ast.lua` from `parser/ast.build.lua`;
  `build --check` fails when it is stale, and `ci` runs it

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
   consumer's `*.build.lua` scripts, such as its `types.build.lua`, with this
   checkout's generator, and rewrites its virtual modules.
3. Run the consumer's lint and tests.

Any other command works the same way, for example `install`. The virtual
modules are tracked, so the consumer's diff shows them: do not commit them
from an unreleased checkout. The pinned `nvl` writes them again on its next `nvl install`, including
`install --frozen`, and then the consumer loses the change. If that happens,
do step 2 again. Do not change the consumer's pin until the release exists.
After the release, set the pin to the new version and run `nvl install`.

To try an unreleased change in a dependency of a consumer, use `nvl link`
in the consumer, for example `nvl link test ../test.nvim`. It vendors the
dependency's working tree. Run `nvl unlink test` when you are done, which
deletes `nvelope.local.json` when it has no other link.

## Architecture

- **`lua/nvelope.lua`** - the CLI: one `COMMANDS` entry per subcommand
  owns its options, usage text, and `run`.
- **`lua/nvelope/build.lua`** - `build`: runs each `*.build.lua` (found by
  `files.own_lua`) in a child `nvim --clean -l` with cwd and rtp at the
  project, passes the result back as mpack, renders a string as formatted
  source with a generated-by line or a table as sorted data, between
  `-- stylua: ignore start` and `-- stylua: ignore end` (stylua documents only
  a range that closes in the scope it opens in). `run { frozen = true }` fails
  instead of writing an output. The child puts a loader before the path search
  that answers `*.vendor.nvl.types` with `{ generate }`: it `dofile`s nvl
  (`lua/nvelope.lua` with `lua/` on `package.path` in a checkout, else the
  bundle itself, found from `build.lua`'s own source) and calls its `_types`
  with the module that the script writes.
- **`lua/nvelope/bundle.lua`** - module-id resolution, file discovery,
  and static bundle assembly. `discover` runs `build` first, skips
  `*.build.lua`, adds the generated `build` virtual module, fails on a
  `types` one (it exists only in a build script), and records the literal table of each constant module. It is separate
  from the CLI so `install` can bundle dependencies without requiring the CLI
  module while it is still loading.
- **`lua/nvelope/deps.lua`** - `install`, `remove`, `update`,
  `outdated`, and `ls`. `ls` reads only the lock: each lock entry records what
  the dependency vendors itself under `dependencies`, keyed by alias path
  (`inner/leaf`), because guard has no recursive schema. Every dependency is a git repository built from source: it parses
  each manifest entry once into a dependency value and owns the manifest and
  lock entries. Every vendored file silences its diagnostics. A dev dependency
  (`dev_dependencies`) is vendored and managed like any other; `dev_excludes`
  turns the project's dev dependencies into excludes for the `bundle` CLI. The lock records no dev flag: the manifest section is the one
  source. `bundle.link` links a dependency into one file per module at
  `lua/<name>/vendor/<host>/<owner>/<repo>@<commit:12>/<path>`
  (`.` encoded as `+`, other characters outside `[A-Za-z0-9_-]`
  percent-encoded), plus a shim at `vendor/<alias>.lua`, with each file's
  sha256 under `files` in the lock. A lock entry also says `storage: "fs"`,
  because nvl 0.7 and older read an entry without it as a bundle; an entry with
  `sha256` comes from such a release and is rebuilt. Its own manifest is authoritative: its
  runtime dependencies are built from source at their locked commits, and its vendored files are excluded. `vendor/` belongs to nvelope:
  every command that changes it deletes each file the lock does not record,
  and the folders that leaves empty, `install --frozen` reports them, and
  `bundle` refuses to run while any remain. The exceptions are
  `vendor/.gitignore`, which `save_project` rewrites from `dev_only` (the
  files only dev dependencies reach, also behind `dev_excludes`), and the
  virtual module development files under `nvl/`, which `install`
  writes and `bundle` skips. `install --frozen` changes no tracked file: it
  still restores dev dependencies, fails on a stale `vendor/.gitignore`, and
  `sync` ends with an untrack hint when git tracks ignored files.
  `nvelope.local.json` (git-ignored) overrides manifest
  entries by alias with the `Manifest` DTO. `read_overrides` keys each
  replacement by the canonical URL of the repo it replaces, so `link`
  also swaps that repo inside other dependencies. An override without a ref
  links the folder as it is (`link` with commit `worktree`), and one with
  a ref goes through git. Every command ends in `finish_vendor_change`: it
  rebuilds the dependencies that an override reaches over the locked files,
  keeps those files from garbage collection, and never writes them to the
  manifest or the lock. `bundle` and `install --frozen` refuse while an override applies.
  `link` and `unlink` only edit `nvelope.local.json` and then `sync`.
- **`lua/nvelope/registry.lua`** - the vendored files' formats: a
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
- **`lua/nvelope/linked_text.lua`** - a source whose links to other modules are
  objects between its pieces of text, so no text in a source can look like a
  link. `render` writes each link, and `keys` lists the modules it names.
- **`lua/nvelope/git.lua`** - the git commands every dependency goes
  through: `latest_tag`, `branch_head`, `ref_kind`, and `checkout`, plus
  `init_repository`, which `init` runs.
- **Runtime validation** - every value that enters from outside is checked
  with `types.check` through nvelope's own `nvelope.checks`, where
  it is used: the manifest and lock classes (`nvelope.deps.*`) and their
  rules in `deps.lua`, and the `define` rules in `bundle.lua`. The call is
  `pcall(types.check, value, '<class>', what)`, so a bundle validates the name
  and the error, `nvl: <what>: ...`, has no location. `lua/nvelope/checks.lua`
  is written by `checks.build.lua` and committed, and the CLI needs it to
  start: after a change to `types/` or to a checked class, run
  `nvim --clean -l lua/nvelope.lua build`, and restore a broken file with git.
- **`lua/nvelope/parser.lua`, `lua/nvelope/parser/`** - nvelope.parser: a
  lossless, error-recovering LuaJIT parser with
  text edits, scope analysis, lint rules, a compiler that lowers
  LuaJIT's extension syntax to Lua 5.1 (`compile`), and one printer (`pretty`,
  for `fmt`, `check --fix`, and build outputs). The lexer gives each comment and
  line break to one token: as `trailing` trivia of the token before it on its
  line, else as `leading` trivia of the token after it. `pretty` lays out a
  source anew: `parser/pretty.lua` turns the tree into a `Doc`, and
  `parser/doc.lua` chooses the line breaks that fit 100 columns. It follows
  stylua's style where that needs no special cases. `parser/ast.lua` is written by the build script
  `parser/ast.build.lua` and committed, so it bootstraps the parser that
  `build` itself uses. Its specs live in
  `spec/parser/`, and they run compiled output in PUC Lua 5.1, a system
  `lua5.1` or a `lua` that reports 5.1. mise does not install it. When no
  Lua 5.1 is found, `compile_spec` and `fuzz_spec` are pending.
- **`lua/nvelope/transform.lua`** - the pipeline every module source
  passes through, and the `Tree` class that passes use: `text` reads a node,
  `literal` evaluates a number or string literal, `parent` finds a node's
  parent, `is_assignment_target` tells a write from a read, and `replace`
  swaps node texts and returns the re-parsed tree. Trees are read-only, so a
  pass changes text and the tree is parsed again. `run` lowers each module to
  Lua 5.1 before the passes, so a build and an installed dependency both load
  in any Neovim build. It prints nothing anew: the text outside the edits stays
  as its author wrote it. `replace` keeps every
  pass's line numbers (see Static linking).
- **`lua/nvelope/parser/nodes.lua`** - reads single nodes: the value of a
  literal (`constant`, `string_value`), a dotted path, a node without its
  parentheses, and the opposite of a comparison. Every pass and the checker use
  these, so do not evaluate a literal anywhere else.
- **`lua/nvelope/transform/requires.lua`** - what a module loads and which
  variables hold it, by binding and never by name. `module_of(node)` gives the
  id of the module that an expression always holds: a parameter that has the
  name of that variable is another variable, and so is one that is assigned
  again. `holds_global(node)` does the same for a global, such as `pcall`.
- **`lua/nvelope/transform/*.lua`** - passes from tree to tree. A pass reads
  what the build knows from `tree.build`, asks `tree:requires()` which variable
  holds a module, and walks `tree.chunk` with `nvelope.parser`'s visitor. `PASSES` in `transform.lua` fixes their order: `define`,
  `fold`, `dead_code`, `virtual.after_dead_code`, then `require`. Dead-code removal reads the literals that define and
  constant folding insert, virtual calls read the paths that survive it, and a require
  in a removed branch is never linked.
- **`lua/nvelope/virtual.lua`** - virtual module names, the development
  sources of `build` and `embed`, asset-root resolution, and build metadata
  (`build_source` writes the production `build` module as a literal table).
- **`lua/nvelope/types/syntax.lua`** - reads one LuaCATS type into a tree
  whose nodes hold their text and their position in the source (`parse`). A
  text that is not a type gives an `invalid` node, not an error, because only a
  type that something uses may fail a build.
- **`lua/nvelope/types/docs.lua`** - the only reader of annotation comments. The
  lexer finds the comments (`Lexer:outline`), so text in a string is never an
  annotation. `read` gives the comments, the blocks, and the line of code that
  each block is about, and `parse` reads the tags of a block. The checker, the
  runtime validators, and `@diagnostic` comments all use it. Add
  a tag to its `TAGS` table, and do not search a source for `---`.
- **`lua/nvelope/check/globals.lua`** - which global paths a source defines,
  read from its tree and scope (`definitions`). To parse all of Neovim's
  runtime takes over a second, so `Lexer:outline` first notes each dotted name
  that stands where code can define it. The program parses a source only when a
  project uses such a name, and the tree decides.
- **`lua/nvelope/types/annotations.lua`** - gathers the classes and aliases of
  several sources into the index that the runtime validators are built from
  (`scan`).
- **`lua/nvelope/types/build.lua`** - `new(t, index)` returns `resolve`,
  which builds a class or alias the first time it is named (memoized), and
  the table of built entries. It builds with `code.combinators`, which write
  the calls of `lib`'s combinators. A name in
  a type becomes `t.ref(name)`, so a class can name itself. A type
  that cannot be checked raises `{ invalid = '<path>:<line>: why' }`.
- **`lua/nvelope/types/code.lua`** - `nvelope.types.Combinators`, and
  `source(index, names)`, which returns the whole types module
  (`lib.lua` inlined, read beside it in a checkout or through `embed` in the
  self-bundle, then `entries[...] = <calls>`, then
  `t.registry()` and the documented wrappers) and why each name
  cannot be checked. `module(name)`, which `generate()` calls, finds the literal names
  of the checks bound to that module in the cwd's `lua/`, and fails with
  `lua/<file>:<line>` of each bad check.
- **`lua/nvelope/types/lib.lua`** - the runtime that every generated module
  inlines: a checker per built-in type (`t.string`, `t['nil']`), and the
  combinators `literal`, `record` (class, table literal, tuple, and
  `table<K, V>`, named in errors by the text it gets), `array`, `optional`,
  `union`, and `ref`, which reads `t.entries`; and `registry`, which raises
  one error listing each problem. An alias is its type. A union drops an alternative when the value
  has another type, or a literal field of the value holds another value. It
  requires nothing.
- **`lua/nvelope/transform/fold.lua`** - `constant(src)` returns the table a
  module returns when its body is only `return <literal table>`; the pass
  replaces scalar field reads of such a module with literals, and fails on a missing field or an assignment.
- **`lua/nvelope/transform/virtual.lua`** - evaluates virtual modules at build
  time, wherever `module_of` finds one.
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
- **`lua/nvelope/fmt.lua`** - `fmt`: runs `parser.pretty` on every own Lua file
  except the outputs of build scripts. nvelope's own `fmt` script runs it. Do not
  run stylua on this repository: the two disagree on some lines.
- **`lua/nvelope/check.lua`** - `check`: the strict type checker, and the
  code rules (`check/lint.lua`: nvelope.parser's lint rules, and the types that
  nothing declares; `shared-name` runs only on the `lua/` files of a
  project without a `plugin/` folder). The type checker runs each
  function's body in order with types in place of values. `check/flow.lua` does
  the run, `check/state.lua` holds what is known at one point of it,
  `check/place.lua` numbers the variables and fields that this is known about,
  `check/relate.lua` says which types fit where, `check/program.lua` finds
  declarations and loads sources only when something asks for them, and
  `check/std.lua` holds the types of Lua's standard library, and
  `check/std_nvim.lua` holds what Neovim's own sources leave out. Tags in both say
  what a function does that a type cannot say: `@writes list` for `table.sort`,
  `@runs_code` for `vim.wait`, and `@intrinsic append` for `table.insert`, whose
  effect `check/flow.lua` computes. Never test for a library function's name, or
  for how the code spells it, in the checker: add a tag, and read it from the
  type of the value, so that every alias counts. `package.loaded['ffi'] = nil` there declares a module
  without a source, and a class with the name of a global table, such as
  `vim.fn`, says what else the table holds. `check/conventions.lua` holds how
  Neovim finds and calls a plugin's files. `check/pull-signal.lua` holds every fact that
  an edit can change. A signal records which signals it reads. After an edit it
  computes again only when something asks for it, and only if one that it read has
  another value. The rules of the signals are in `check/program.lua`, and only the
  text of a file, a list of files, and whether a path exists come from
  outside. So read such a fact with `signals:get`, or a method that does, and do not
  keep it in a field of `Program` or `Flow`. What a check learns about a file goes
  in its `File`, also what it learns about each node. A `File` is made anew after a
  change, so nothing has to be cleared. A file never changes what another file made. Each own
  file runs twice: the first run (`Flow:learn`) reports nothing, and learns the
  variables and tables that later code fills in. The second one
  (`Flow:check_file`) reports. The run also records what each body calls, which
  says whether the function suspends its coroutine. In the `check` specs, a
  `-- expect: <code>` comment names what its line must report.
- **`lua/nvelope/lsp.lua`** - `lsp`: the language server. It speaks the protocol,
  and it is one process: the text of the open files and one `Program` answer every
  question. Hover answers at once. A check of the whole project goes one file at a
  time (`check.check_next`), and the server reads its messages in between.
  `check/complete.lua` finds the names that fit at the cursor. It relies on the
  parser, which reports a missing token and puts an empty one in its place
  (`Parser:expect`), so the tree keeps what is written so far.
  `check/hover.lua` turns what `Flow:see` recorded about each name into Markdown,
  and `check/signature.lua` does the same for the call around the cursor.
  `check/definition.lua` finds where a name is defined: a field that code adds
  records its place (`ShapeField.from`), and the others are looked up in the sources.
  `check/highlight.lua` compares those places to find the uses of one field.
  Only protocol messages may go to stdout. `.nvim.lua` starts this server in the
  checkout.
- **`lua/nvelope/scripts.lua`** - `nvl run`: runs the shell commands under
  `scripts` in the project's manifest, on one or several Neovim versions. It puts
  a script named `nvl` first on `PATH` that runs this same copy.
- **`lua/nvelope/process.lua`** - runs a child on nvl's own stdin, stdout, and
  stderr, and reports a signal as a failing status.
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
  vendoring, and the one walk that finds Lua files (`lua_files`). JSON is
  written with sorted keys so manifests diff cleanly.
- **`lua/nvelope/literal.lua`**, **`sorted_keys.lua`**, **`finding.lua`** - the
  one place that writes a value as Lua code, that orders the keys of a map, and
  that makes a finding of `nvl check`. `types/lib.lua` keeps its own key order,
  because every project inlines it and it requires nothing.
- **`lua/nvelope/version.lua`** - `VERSION`, read from
  `vim.g.nvelope_version`, which the release script sets with `--define`.
- **`lua/nvelope/vendor/args.lua`** - vendored args.nvim v0.1.0 parser.
  Treat it as third-party code: update it from the upstream release rather than
  editing it in place.
- **`spec/*_spec.lua`** - black-box tests, one file per area: `cli`,
  `build` (build scripts, outputs, the `.gitignore` block, `--check`),
  `bundle` (bundle shape, bin bundles, registries, excludes), `init`, one file per
  transform pass (`require`, `define`, `dead_code`, `fold`), `virtual` (build metadata,
  embedding, and generated development modules), `virtual_types` (the types
  module in development, builds, and dependencies), `luacats` (annotation
  reading and checks, in process), `lsp` (Neovim's own client on a child `nvl
  lsp`), `type_syntax`, `annotations`, `types`,
  `project_files` (manifest and lock validation), `deps`, and `vendored`
  (the vendored files). Each case
  writes a fixture tree to a temporary directory, runs the CLI in a child
  Neovim, and executes or inspects the emitted bundle. The `types` cases
  run `nvl check` on generated modules. Dependency cases run offline: the `remote` helper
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
- `transform/requires.lua` finds these calls by the function that a name holds,
  so an alias such as `local load = require` is linked too. Computed names, names
  that can hold another function, excluded modules, and modules outside the
  bundle remain host requires.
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
- A type is as exact as the code knows it, and it is never `any`, because `any`
  turns the checks off. `nvl check` warns about it (`explicit-any`). For example, a value that `vim.json.decode` returns is
  `unknown`, so code must test or cast it first. `check/std.lua` is the
  exception: it describes Lua's own functions, such as `print`.
- A table of handlers by node kind has a class with one field per kind, such as
  `StatementPrinters` in `parser/pretty.lua`, so each handler gets its own node
  type.
- `nvl fmt`: single quotes, no call parentheses for simple statements, 2-space
  indent, 100-column width, sorted requires.
- Generated bundles are build artifacts and live under `dist/`, which is
  git-ignored.
- nvelope.parser is part of nvelope, not a vendored dependency. Change it
  here, with its specs in `spec/parser/`.
- Virtual modules use the reserved namespace `<name>.vendor.nvl.*` and need no
  manifest entry. Their generated development files live under
  `lua/<name>/vendor/nvl/`, are tracked by git, are skipped by build discovery, and are rewritten on `install`. Builds and
  dependency installs evaluate them ahead of time. A development implementation
  is either real behavior, or, for a build-time module such as `types`, a
  stub that raises and that `nvl build` resolves to nvl's own code.
- `TODO.md` also records the planned `hot` and `trace` virtual modules. Do not
  add them yet.
- The release script builds `lua/` with `--bin` into the extensionless
  `dist/nvl` asset, and packs it into `dist/nvl.tar.gz` for mise, with `--define` setting the version it reports. The
  self-bundle inlines the vendored parser, keeps the `require 'nvelope'`
  return shape, and carries its own shebang and modeline. The source keeps its
  `.lua` extension so `nvl fmt`, `nvl check`, and `require 'nvelope'`
  keep working during development.
- Module ids follow Neovim's lookup order: `lua/foo.lua` shadows
  `lua/foo/init.lua`, so the init file is addressable as `foo.init`.
- `VERSION` in `lua/nvelope/version.lua` falls back to the version a
  checkout reports. The release script defines `vim.g.nvelope_version` as
  the tag, so the published `--version` always matches its release.
- Do not reintroduce `--source-strings`: sources are always emitted as code so
  language-server annotations remain visible.
