# nvelope - Agent Development Guide

## Project

nvelope is the toolchain for Neovim plugin developers: a dependency manager, a flow-based
type checker and linter, a language server, a formatter, a test runner, and a release tool
in one program. It is not a plugin manager for end users. Its command, `nvl`, scaffolds a plugin (`init`),
vendors its dependencies under the plugin's own module name with a lock
(`install`, `update`, `remove`), runs its build scripts (`build`) and its specs
(`test`), bundles it
(`bundle`), commits what its users get to another branch (`publish`), formats it (`fmt`), and checks its types and style (`check`, and `lsp`
in an editor).

`nvl` is one Rust program with LuaJIT inside. It reads and writes Lua, but the only
Lua in this repository is what it carries: definitions for the checker, the runtime of
the types modules that it writes, and the library of the specs.

`FEATURES.md` lists what nvelope does and guarantees, and why. Before you add,
change, or remove a feature, read it, and update it in the same change. It never
names a file or a function.

nvelope supplies two kinds of modules:

- A **virtual module**, `<name>.vendor.nvl.build` or `.embed`, runs in the plugin itself.
  `build` exposes build mode, version, and commit, and `embed` inlines file contents. A
  project lists the ones it uses under `virtual` in `nvelope.json`, and `nvl install`
  writes real development implementations of those under `lua/<name>/vendor/nvl/`. Git
  tracks them, so a fresh clone runs, except in a project that `nvl publish` releases. Bundles and dependency installs evaluate them ahead
  of time.
- A **built-in module**, `nvl.*`, exists only while `nvl` runs the code, so it needs no
  file and no entry. `nvl.types` exists in a build script:
  `return require('nvl.types').generate()` writes a module with one checker per class that
  a literal `check` name reaches. `nvl.test` exists in a spec, and `nvl.test.neovim` too
  when `libs` names `neovim`. Do not add others without the user. No annotation reader
  ships.

A build script `x.build.lua` returns Lua source (a string) or data (a table),
and `nvl build` writes it to `x.lua`. Outputs are committed, so a
plain `git clone` works without `nvl`, unless the project has a `publish` key: then git
holds nothing that `nvl` makes, and a release does. `test`, `publish`, `bundle`, and `install` run `build` first.

## Commands

`mise.toml` pins the development tools, and an agent's shell does not activate mise. So start
every command with `mise exec --`. A bare `cargo` is the Rust of the system, which can be too
old to build this project, and a bare `nvl` can be an older release.

```sh
mise exec -- cargo build --release          # target/release/nvl
mise exec -- cargo test
mise exec -- cargo test --test cli deps::   # one module of the cases that run nvl
mise exec -- cargo run --release -- run ci  # what CI runs
```

The scripts are in `nvelope.json`, and `nvl run` runs them:

- `fmt`, `fmt:check` - format the Lua files, or check that
- `lint` - `nvl check` of this source for these Lua files, and clippy for the Rust code. A warning
  fails both
- `test` - `cargo test`
- `test:all` - the same on 0.10.4, 0.11.7, 0.12.6, 0.13.0, and nightly, one after
  another. `nvl` installs each version first
- `ci` - `fmt:check`, `lint`, then `test:all`

`mise.toml` pins Rust, Lua 5.1, and the Neovim whose definitions `lint` reads. It also lists the
system packages: a C compiler and `make` for the build, and `git`. `mise bootstrap packages
status` shows which are missing, and only the user installs them. The tests need `nvim`,
`git`, and PUC Lua 5.1 (`lua5.1`) on `PATH`. Without Lua 5.1, the tests that run
lowered code pass without a check. `cargo test` optimizes lightly, because the tests
start `nvl` hundreds of times.

Nothing here may rely on a released `nvl`, because it does not have your changes. So `fmt`,
`fmt:check`, and `lint` build and run the `nvl` of this source with `cargo run`, whichever `nvl`
starts the script.

Two tests make random input. Give them more work after a change to the parser or to the
checker's signals:

```sh
FUZZ_SEED=7 mise exec -- cargo test --test parser fuzz
SEED=7 EDITS=200 mise exec -- cargo test --test check random_edits
```

A push of a `v*` tag publishes a release, which only the user does. CI drafts the
release, and each of the six platforms tests its binary and adds it, with its checksum, to the draft. CI
publishes the draft when everything passed. `scripts/release.sh` holds these steps.

### Try an unreleased change in a consumer project

A consumer project runs the `nvl` release that its `mise.toml` pins. To try a
change before it is released, run the `nvl` of this checkout from the consumer's
root, for example `../nvelope.nvim/target/release/nvl build` in `tuis.nvim`. Then run
the consumer's lint and tests.

The virtual modules that a project lists are tracked, so the consumer's diff shows them: do not commit them
from an unreleased checkout. The pinned `nvl` writes them again on its next `nvl install`,
including `install --frozen`, and then the consumer loses the change. Do not change the
consumer's pin until the release exists.

To try an unreleased change in a dependency of a consumer, use `nvl link`
in the consumer, for example `nvl link test ../test.nvim`. Run `nvl unlink test` when
you are done, which deletes `nvelope.local.json` when it has no other link.

## Architecture

Each module says at its top what it is for. This list says what is not in one file.

- **`src/main.rs`** - the command line, with clap's derive macros. Each command
  is a struct with a `run`. `describe` words the errors.
- **`src/parser/`** - a lossless parser for LuaJIT and its nightly syntax, which
  recovers from errors. A source is bytes, not UTF-8 text. Nodes are numbers into
  one list, so threads can share a tree. `lexer.rs` reads on demand (`peek`, `next`).
  Each comment and line break belongs to one token: to the one before it on its line,
  or else to the one after it. `grammar.rs` reports a missing token and puts an empty
  one in its place, which completion relies on. `verify.rs` refuses what LuaJIT refuses
  after the grammar, and a random test compares it with LuaJIT. `pretty.rs` turns a tree
  into a `Doc`, and `doc.rs` picks the line breaks for 100 columns. Do not
  evaluate a literal or a dotted path anywhere but in `read.rs`.
- **`src/transform/`** - what a build does to a module, from tree to tree. A pass
  replaces text, and the tree is parsed again, so the text outside the edits stays
  as its author wrote it. Each module is lowered to Lua 5.1 first. `mod.rs` fixes the
  order: `define`, `fold`, `dead_code`, `embed` and the checks of virtual modules, then
  `link`. `requires.rs` finds what a variable holds by its binding, never by its name.
- **`src/bundle.rs`**, **`src/registry.rs`** - the two ways to write linked modules:
  one file, or one file per module of a dependency. `registry.rs` owns the format of the
  vendored files, which a released `nvl` has already written into other repositories.
- **`src/deps.rs`** - every vendor command. The lock says `storage: "fs"` in each
  entry, because nvl 0.7 and older read an entry without it as a bundle. `vendor/`
  belongs to nvelope: a command that changes it deletes each file that the lock does not
  record, and `bundle` refuses to run while one is there. `install --frozen` changes no
  tracked file. An override in `nvelope.local.json` never reaches the manifest or
  the lock.
- **`src/publish.rs`** - `nvl publish`. It makes the commit with git's own objects and a
  temporary index, so the working directory and its branch never change, and it moves every
  reference in one transaction. It never pushes. The code that lowers a file is the one
  that a build runs, and `nvl test --lower` (`src/test/lowered.rs`) uses it too: do not add
  a second one.
- **`lua/nvl/`** and **`src/builtin.rs`** - the built-in modules. They have the paths that
  `require` expects, so `nvl check` and the specs here read them as modules of this project.
  In any other project, the checker reads the copy inside `nvl`, unless the project has a
  module with the same name.
- **`src/interpreter.rs`** - which program runs a Lua file of the project: `--neovim`, then
  the host of `libs`, then the LuaJIT inside `nvl`. `nvl test` and `nvl run` both ask it.
- **`src/test/`** - `nvl test`. The Rust side never runs a spec: it starts workers, and
  reads the file of events that each one writes (`worker.rs`, `lua/nvl/test/worker.lua`).
  The first event with a case says that it exists, so a crash fails each case that did not
  run. The last event is `done`: a worker without it ended early, also with status 0.
  `libs/<host>/host.lua` says what a host adds around each case. With `--coverage`, each
  process writes the lines that it runs to a file of its own (`lua/nvl/test/coverage.lua`), and
  `coverage.rs` compares them with the lines that the host itself lists. Do not list them with
  the LuaJIT inside `nvl`: versions put instructions on different lines.
- **`src/build.rs`** - runs each `*.build.lua` in its own LuaJIT inside `nvl`, so a
  script has no `vim`. Outputs lie between `-- stylua: ignore start` and `end`.
- **`src/types/`** - `docs.rs` is the only reader of annotation comments, and
  `syntax.rs` the only reader of types. Do not search a source for `---`. `code.rs`
  writes a types module from `lib.lua`, whose text goes into every project that uses one:
  a change there makes each such project's committed output stale.
- **`src/check/`** - the type checker. It follows types through each function's body in
  order (`flow/`), keeps what is known at one point (`state.rs`) about numbered places
  (`place.rs`), and says which types fit where (`relate.rs`). What is known is a chain of
  changes, the newest first. A fact about a place, such as `Holds`, hides the older ones
  about that place, as an inner scope hides a name, and it undoes nothing. What code does
  can also end facts about other places without a new one to put there: after `t = other`,
  nothing is known about `t.x`. `undoes` says which facts such a change ends, and nothing
  else does. Code that runs only on some paths, such as the right side of `and` or the
  rest of `a?.b.c`, gets no rules of its own: keep the state of the other paths
  (`copy_state`), add what is known on this one (`narrow_place`), run the code, and `join`
  both. A loop does the same: a pass starts with the state before the loop, joined with
  that state plus the changes of the pass before it. A condition runs once, and `test`
  gives what holds when it is truthy and when it is not. `look` reads what an expression
  gave, so a condition does not run it again. A type parameter that a call has still to
  solve keeps two lists: the types that go into it, and the types that it goes into.
  `relate` in `relate.rs` is the only walk over two types. `is_sub` asks whether one fits
  the other, and `constrain` also adds to these lists what the answer says. Do not write a
  second walk that infers. `ask` tries something and removes what it added. `program.rs`
  reads a source only when something asks for it. Each own file runs twice: the first run
  learns what later code fills in, and the second one reports (`Mode`). A trial, which runs a
  body with other types, keeps its errors to itself. What such a body knows about its parameters,
  and about the variables around it, where it returns is what the call proves (`flow/proofs.rs`). What runs now is one value, `Flow`, and
  `alone` puts it aside whole while another file runs, so new state of a run belongs there.
  Findings are kept as they are found, and only `disable::apply` leaves out those that a
  comment turns off. `examples.rs` checks each
  Lua block of a Markdown file as a text that stands in for the whole file, one at a time, so
  that no block sees another.
- **`src/check/flow/log.rs`** - what `nvl log <file>` prints: how the checker goes through one
  file. Only a debug build has it: `cargo run -- log <file>`. The checker calls `log` where it
  finds something out, and gives the text as a closure, so other runs never make it. When you
  add a kind of fact, log it there too.
- **`src/check/std.lua`** and **`libs/`** - what the checker knows. `std.lua` holds the
  types of LuaJIT's library. A folder in `libs/` describes a host, such as Neovim, and the
  `libs` key of a project names the ones that it runs in. These files are plain Lua, which
  `nvl check` and `nvl fmt` read too. The `lib` key of the library's
  own `nvelope.json` says what no type can say. Tags such as `@writes list` and
  `@intrinsic append` say what a function does. Never test for the name of a library
  function or of a host in the checker: add a tag, and read it from the type of the
  value, so that every alias counts. `neovim-<version>.lua` adds what only that Neovim says,
  such as the answers of `vim.fn.has`. When a new Neovim comes out, add its file and its entry in
  `libraries.rs`, and give the file before it the overload for `vim.release` that answers `0`.
  The newest file does not have that one, because an old `nvl` also reads it for later versions.
- **`src/check/finding.rs`** - each code of the check, with its default level and what it
  reports. `assets/nvelope.schema.json`, a file of each release, repeats this for editors, and
  `docs/reference.md` lists the warnings. `tests/schema.rs` compares them, and prints what the
  schema has to say. A new key of `nvelope.json` goes into the schema by hand.
- **`src/check/keeper.rs`** - keeps the checker between questions, and ends the check of a
  file that takes too much work. A file that gets the finding `gave-up` shows a mistake in the
  checker: find what makes the work grow, and add the file to `tests/check/limit.rs`.
- **`src/check/signals.rs`** - everything that an edit can change. A signal records which
  signals it reads, and computes again only when something asks for it and one of them has
  another value. Only the text of a file, a list of files, and whether a path exists come
  from outside. Do not keep any of it anywhere else. A `File` is made anew
  after a change, and it never changes what another file made.
- **`src/lsp.rs`** - the server: one process, and one checker for every question. A check
  of the project goes file by file, and the server reads its messages in between. Only
  protocol messages may go to stdout. A field belongs to the places that define it
  (`check/origins.rs`), and go to definition, highlight, references, and rename all compare
  these. `check/references.rs` finds the places, and `check/rename.rs` only refuses: keep the
  search in one place.
- **`skills/nvelope/SKILL.md`** - what `nvl skill` prints. Keep it true when a command or a
  message changes.
- **`scripts/install.sh`** - the install command of the README, a file of each release.
  Its names of the binaries, those of `scripts/release.sh`, and `self_update::asset` must
  agree. mise finds the file of a platform by the same names.

The checker runs on one thread, because its types are not shared between
threads. A trial in which each thread learned the types for itself was slower
than one thread (1.34 s on four and 1.63 s on eight, against 1.29 s, for the 129 Lua
files of nvelope on 2026-12-26). Reading the sources, formatting, linking, and fetching
dependencies use every core.

### The checker is a few rules, not a list of cases

This is the purpose behind each change in `src/check/`: fewer ideas to keep in your head. The
checker once had a rule for each form of code that somebody had met, and each new form fell
between two of them. So do not patch it.

- **A wrong program that passes, or a right one that fails, says that a rule is wrong.** Find the
  one rule that should have decided it, and correct that rule. An `if` for the form in the bug
  report only moves the gap to the next form.
- **Ask which other code asks the same question.** A table in an argument, an assignment, a
  constructor field and a `return` all ask "does this value fit this place?", so they all ask
  `fit`. Two answers to one question are the bug, also while both are right.
- **Count the ideas before and after.** A change should remove more than it adds: fields,
  flags, passes, and special words. When a fix needs a new idea, look for the old ones that it
  makes needless, and remove them in the same change.
- **A rule has to fit in a sentence or two** that a person who writes Lua can agree with. If it
  needs an "except when", look for the rule under it.
- **Let real code judge it.** Run the check on the plugins that use it, before and after. A
  rule that reports right code is not strict, it is wrong.
- **Keep the program.** Put it in `tests/check/`, so that the next person can replace the rule
  and not lose what it caught.

The model of `src/check/flow/`:

- **A value carries its facts.** To evaluate an expression gives its type, what holds when it is
  true, and what holds when it is false. The syntax that made the value does not matter after that.
- **A leaf decides, and the rest passes on.** Only a value without parts asks its type what it can
  be. `and`, `or`, `not`, `?:`, a variable, and a `return` combine facts or keep them.
- **Whoever learns a value believes its facts.** A comparison and a call both find out that a value
  is true or false, and both ask `believe_value`. Two equal values are linked, as the results of
  one call are.
- **A state is a scope.** Each branch gets its own, and `join` is the only way back together.

Before you fix a wrong finding:

1. Write the same program in ten other forms: nested, negated, stored, compared, and returned by a
   function. Run them all. Those that fail together show the rule that is wrong.
2. Say the corrected rule in one sentence, without the form in the bug report.
3. Look for the other code that answers the same question, and make it use the rule.

Stop when you add a kind to a `matches!` list, write "except", or handle the same form in a second
function. Each one says that the decision is in the wrong place.

An example is a table that goes to a place of a wider type, such as a `string[]` to a place for
`(string|integer)[]`. There were separate rules for writes in a body, for lists that a function
fills, and for read-only arguments, and a constructor field fell between them. Two rules replace
these:

1. A table fits a place when its contents fit, and it can hold all that the place may write. A
   `Readonly` place writes nothing. A table without a declared type becomes wider instead.
2. A function takes a table when its body also passes with the type of that table for the
   parameter. A library function only reads, except what `@writes` names.

## Documentation

The documentation follows the four Diátaxis modes:

- **`README.md`** - the tutorial and front door. Keep it learning-oriented.
- **`docs/how-to.md`** - task-oriented recipes for users and maintainers.
- **`docs/reference.md`** - CLI, module ids, and the generated bundle.
- **`docs/explanation.md`** - why static linking and executable bundles work the way
  they do.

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
- `transform/requires.rs` finds these calls by the function that a name holds,
  so an alias such as `local load = require` is linked too. Computed names, names
  that can hold another function, excluded modules, and modules outside the
  bundle remain host requires.
- Every replacement keeps its module's line numbers: `Tree::replaced` pads a
  shortened replacement with leading line breaks, prefixes `;` to a value that
  starts with `(` after another statement, and fails on a replacement that adds
  lines.
- A module with a syntax error, one that LuaJIT would refuse to
  compile (such as a `break` outside a loop), or one that Lua 5.1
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

## Tests

- **`tests/cli/`** runs the built `nvl` on projects in temporary folders, as a user
  does. A case for a new behavior of a command goes there, and `main.rs` holds what the
  cases share. Dependency cases run offline: a remote is a local repository with a
  `file://` URL. A bundle runs in LuaJIT. Only a case about Neovim itself starts `nvim`.
- **`spec/`** holds the specs of `nvl.test` itself, which `nvl test` runs in Neovim. A case
  in `tests/cli/test.rs` runs them, and runs those outside `spec/neovim/` in plain LuaJIT too.
- **`tests/check/`** checks small projects in process. `-- expect: <code>` names what a
  line must report, and a case fails on any other finding. `misses.rs` holds wrong programs
  that the check still accepts, with `-- missed: <code>`. A case there fails when the check
  starts to report one.
- **`tests/parser/`**, **`tests/types/`** and the single files test modules of the crate.

**Never fix a defect without a test that reproduces it and that you saw fail.** This is so
for every defect: one that the user reports, one that you notice yourself, and one that your
own change made a minute ago. Write the smallest program that shows it, run the test, see it
fail for the right reason, and only then change the code. If you cannot reproduce it, say so
and do not guess at a fix.

A test cannot rely on the user's shell, their configuration, or a short temporary path.

A test must also pass on Windows, which only CI runs, so a mistake there shows up after the
push. Do not compare text that the host writes, only the part that `nvl` decides:

- **Paths.** Plain LuaJIT puts `\` where a `require` has a dot, and Neovim puts `/`. One path
  can hold both, as in `project@c9c07ea07ebe\dep/init.lua:3:`. Replace `\` with `/` before
  you compare a path or an error that starts with one.
- **Line breaks.** The Lua of Neovim prints `\r\n`. `neovim_output` handles that.
- **Errors of a failed `require`.** A temporary folder has a `:` in its path there, which a
  registry name holds as `%3A`. Neovim's own search fails on a `%` in the name of a module
  that it does not find, with `invalid capture index` instead of `module ... not found`.
  `require 'C%3A.dep'` in Neovim shows this on any system.

## Conventions

- Prefer a type that rules a mistake out over a test for it.
- The Lua files here follow what `nvl check` and `nvl fmt` say, and a type in them is never
  `any`, except in `std.lua` and `libs/`, which describe the functions of others. Do not run stylua on
  them: the two disagree on some lines.
- What `nvl` writes into a project is Lua 5.1 that every Neovim build loads, and
  `dist/` is where a bundle goes.
- Virtual modules use the reserved namespace `<name>.vendor.nvl.*`, and a project
  turns each one on. A development implementation has real behavior, never a stub.
- `TODO.md` records the planned `hot` and `trace` virtual modules. Do not
  add them yet.
- Module ids follow Neovim's lookup order: `lua/foo.lua` shadows
  `lua/foo/init.lua`, so the init file is addressable as `foo.init`.
- Only a build with `NVL_RELEASE` set has a release version, and only the release job sets
  it. Any other build reports the version in `Cargo.toml`, and refuses `self-update`.
- Do not reintroduce `--source-strings`: sources are always emitted as code so
  language-server annotations remain visible.
