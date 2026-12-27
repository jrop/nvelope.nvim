# Explanation

Background on how nvelope works, why it is shaped this way, and what that
means for your plugin.

## Why a plugin vendors its dependencies

A plugin that depends on a library should carry its own copy, because Neovim
gives every plugin one shared namespace for modules. An example is two plugins
that both `require 'guard'`, where one was written against guard 0.1 and the
other against guard 0.2:

1. A user's package manager puts both plugins and one guard on `runtimepath`,
   because a module name can resolve to only one file.
2. So `require 'guard'` returns that one copy to both plugins, and whichever
   plugin expected the other version breaks.
3. The user has to find a guard that both accept, although neither plugin is
   theirs to change.

nvelope moves that work to the plugin's author. `nvl install` copies guard to
`lua/<plugin>/vendor/guard.lua`, under the plugin's own name, and the lock
pins its commit. Each plugin then loads `require '<plugin>.vendor.guard'`, so
the two copies never meet, and the user installs one plugin with nothing else
to resolve. The rest of nvelope serves the same author: `init` scaffolds the
project, `update` and `outdated` keep its dependencies current, `build` runs
its build scripts, and `bundle` links it into one file.

### How vendoring fits with vim.pack

Neovim's plugin manager and nvelope settle a dependency's version at different
times, and both choices are deliberate. vim.pack's planned dependency support
([#34778](https://github.com/neovim/neovim/issues/34778)) keeps Lua's model of
one copy per module name: a plugin declares what it depends on, the user
installs one version of each, and conflicts are reported instead of hidden.
That model keeps one way of loading modules for everyone, and it asks a
library's author to weigh each breaking change against every plugin that uses
the library.

nvelope serves the plugin author who would rather settle the version before
release. An example is [morph.nvim](https://github.com/jrop/morph.nvim), a TUI
framework that plugins use as a library, and that is still changing quickly:

1. Plugin A is written against morph 0.1, and plugin B against morph 0.2.
2. With one copy per name, a user who installs both gets one morph, so one
   plugin breaks until its author catches up.
3. With nvelope, each author vendors the morph they tested, as
   `a.vendor.morph` and `b.vendor.morph`, so both plugins work on the day they
   ship.

This needs no new way of loading modules. Each vendored copy is an ordinary
module under the plugin's own name, which Neovim's usual `require` finds. The
costs are the ones the one-copy model avoids:

- Each copy keeps its own state, so a library with session-wide state, such as
  highlight namespaces, autocommands, or a cache, runs once for each plugin
  that vendors it.
- The same code ships once for each plugin that vendors it.
- A fix in the library reaches users only after each plugin's author runs
  `nvl update` and releases.

So a library that is stable, or that owns shared state, is usually better
installed once through vim.pack. A library that changes quickly and keeps its
state to itself is a good candidate for vendoring.

## How static linking works

nvelope parses each module with its own Lua parser, `nvelope.parser`. When a
`require` argument is a string literal that names a bundled module, the bundler
rewrites the call at build time to call the module's function directly. An
example is an entry that requires a submodule:

```lua
-- source: lua/myplugin.lua
local util = require 'myplugin.util'
return { util = util }
```

The generated bundle contains:

```lua
local util = __mods._5f0c2a9e8b7d41c3a6e2f90d1b4c7a38("myplugin.util")
```

Because the rewritten call is a direct function call, the language server can
follow the submodule's return type. The bundle does not install a runtime
searcher or a private loader for its submodules.

`pcall(require, 'x')` and `xpcall(require, handler, 'x')` are resolved too. The
`require` argument becomes a forwarding function, which keeps the call
protected and gives the language server a function whose return type it can
infer.

Each module is evaluated at most once, by one generic `__load` function that
plays the part of `package.loaded`. The generic is what keeps types intact: a
cache the type checker sees assigned only after its first read looks empty, so
every `require` of the bundle would look like it might return `nil`. The
loader's `fun(...): T` parameter instead hands each module's own return type
back to the caller. A require cycle raises
`loop or previous error loading module '<name>'` instead of recursing forever.
The cache belongs to the code rather than to one execution of a file, so it
is shared across executions and across bundles; see
[Why a file executed again shares its modules](#why-a-file-executed-again-shares-its-modules)
and [Why bundles share identical modules](#why-bundles-share-identical-modules).

The file's last line decides what requiring it returns. Naming a module ends
the file with a call to that module's function, so the bundle behaves like
`require` on the source:

```lua
return __mods._myplugin('myplugin')
```

Naming none ends it with a registry, a table of lazy loaders, so requiring the
bundle evaluates no module:

```lua
return {
  ['myplugin'] = function() return __mods._b81e44d0c6a37f25e9a1c0d84f6b2e17('myplugin') end,
  ['myplugin.util'] = function() return __mods._5f0c2a9e8b7d41c3a6e2f90d1b4c7a38('myplugin.util') end,
}
```

Either way, the language server follows the returned call or the indexed
loader to the module's type, and the bundle itself is the only module the
host's `require` caches.

### Field names

Each module's function name is a hash of its code with a leading underscore,
such as `_5f0c2a9e8b7d41c3a6e2f90d1b4c7a38`. The underscore keeps the name valid when the
hash starts with a digit. The name holds no module id, so any id works,
keywords and leading digits included, and the id reaches the module as the
call's argument instead. See
[Why bundles share identical modules](#why-bundles-share-identical-modules)
for what the hash covers.

## Executable bundles

An executable bundle should behave like its entry source: requiring it returns
the entry's exports, and running it invokes the entry's main behavior. A named
module already gives the first half, so `--bin` only adds the shebang and the
executable bit, and it refuses to build a registry, which has no main behavior
to run.

An example is guard.nvim, which is a library and a command. Its source computes
`running_as_main` with `is_main`, which compares the chunk that defined it with `arg[0]`, and its
final block runs the CLI only when that value is true. In a `--bin` bundle the
entry's chunk is the bundle file, so executing the bundle makes the comparison
true and runs the CLI; a plugin that requires the same file makes `arg[0]` its
own script, so the comparison is false and `require` returns the module table.

The bundler deliberately does not generate its own `is_main` guard. A generated
guard would call the entry unconditionally, which evaluates the entry on
library require and duplicates the entry's own check. Keeping the check in the
entry means one implementation and one place to change.

### Why libraries see an empty `arg`

A bundle should give each module the answer that `require` would give it when
the module asks whether it is the main script. Under `require`, a library sees
the same global `arg` as the script, but its own source path differs from
`arg[0]`, so its check is false. In a bundle that difference is gone. An
example of this is a command, `mytool`, which vendors guard.nvim, and guard has a CLI too:

1. Every bundled module is defined in the bundle file, so
   `debug.getinfo(1, 'S').source` names the bundle for each of them.
2. Executing the bundle makes the bundle file `arg[0]`.
3. So guard's `is_main` compares two equal paths, and guard would run its CLI
   on the arguments of `mytool` before its own `main` ran.

The bundle cannot make the source paths differ again, so it changes the other
side of the comparison instead. Every module except the returned one begins
with `local arg = {}`. (In [vendored files](#why-each-module-gets-its-own-file), each
module has its own file, and its loader passes `arg` only to the module that
is the script; every other module receives an empty table.)

- The local shadows the global lexically, so it also covers a check made after
  the module loads, and it reaches every module of a nested bundle. The
  vendored guard is itself a bundle whose entry keeps the `arg` around it, so
  that entry sees the empty table of `mytool`.
- An empty table is what plain plugin code sees in Neovim without `-l`, so
  every Neovim library already handles it: `arg[0]` is nil, and a main guard
  that reads it is false. `nil` would instead crash a library that indexes
  `arg` without checking, because Neovim itself never leaves `arg` unset.
- Each module gets its own table, so one library that writes to `arg` cannot
  affect another.

This choice has costs, and one of them is not specific to `arg`:

- A library that reads the script's arguments from the global `arg[1..]` gets
  nothing in a bundle. Argument parsers such as args.nvim take `argv` as a
  parameter, so this affects only a library that already behaves like the
  script.
- `debug.getinfo` is not preserved. Every bundled frame reports the bundle file
  as its source, with line numbers in the bundle, and that also holds for
  tracebacks and error positions. A library that finds its own files relative
  to its source path, for example `vim.fs.dirname(info.source:sub(2))`, finds
  the bundle's directory instead.

The alternatives were rejected because they preserve less or cost more:

- Giving each module a replacement `debug` that reports the module's original
  path would only be correct for the module's own frame. Every other frame
  would still report the bundle, and checks that do not use `debug.getinfo`
  would still be wrong.
- Swapping the global `arg` while a library loads would miss a check made
  after loading. It would also need care to restore `arg` when loading fails,
  and other code could see the swapped global in the meantime.
- Loading each module as its own chunk with its original name would preserve
  `debug.getinfo` exactly. That needs sources stored as strings, which would
  hide their annotations from the language server.

### Why a file executed again shares its modules

Executing a bundle file a second time should cost what requiring the unbundled
source would: the entry is evaluated again, and every library is reused. An
example of a second execution is a busted-like CLI, `test`, whose specs
register their cases through `require 'test'`:

1. `nvim -l lua/test.lua spec/a_spec.lua` executes the bundle as a script.
   Running a script never writes `package.loaded`, so `test` has no entry
   there.
2. The entry's main guard passes, so the CLI starts inside the entry's body and
   runs the spec.
3. The spec's `require 'test'` finds no `package.loaded` entry, so it executes
   the bundle file a second time.

Each execution of a Lua file creates its locals again. So if the module cache
were a local of the file, the second execution would build a second copy of
every module, and the spec would register its cases in a `test.state` that the
running CLI never reads.

The cache therefore lives in `package.loaded`, where both executions find it.
Each module's key names the code it runs (see
[Why bundles share identical modules](#why-bundles-share-identical-modules)),
and both executions run the same code, so they look up the same keys:

```lua
package.loaded['nvelope/1:test.state@<hash>'] -- = <state>
package.loaded['nvelope/1:test@<hash>'] -- = <loading marker>
```

The loading marker is shared too, so the second execution can recognize the
entry that the first is still running.

The entry itself cannot be shared. The first execution only stores its value
when its body returns, and its body is still running the CLI. So when the
bundle finds its entry already in the cache, it evaluates the entry again,
outside the cache, and passes it an empty `arg`. The empty table is the answer
a library gets (see
[Why libraries see an empty `arg`](#why-libraries-see-an-empty-arg)), so the
second evaluation's main guard is false, and the CLI does not start again.
`require` then caches the second evaluation's value under the name the spec
used.

This matches unbundled source, and it has the same limits:

- State that the entry keeps in its own locals is a second copy, because the
  entry is evaluated twice. A spec that writes to such state is not seen by
  the running CLI. State kept in a library module is shared.
- Clearing a bundle's `package.loaded` entry and requiring it again evaluates
  only the entry again. Every library module is reused, as it would be from
  `package.loaded` for the source.
- The bundler cannot store the running entry's value early on its behalf,
  because only the module knows when that value is complete. A module that
  needs the spec to receive the exact table the CLI uses must store it in
  `package.loaded` itself before its main guard runs.

### Why bundles share identical modules

Two bundles that hold the same code should load it once, as two plugins that
`require` one installed library do. An example is two apps that each vendor
the same build of `canvas`: when the second app loads, it reuses the `canvas`
that the first one built, instead of running every `canvas` module again.

So each module is named after the code it runs, not after the file that holds
it or its id. Its function is `__mods._<hash>`, and it is cached in
`package.loaded` under `nvelope/1:<hash>`, so two bundles that give a
module the same hash find one cache entry. The hash covers more than the
module's own source, because the source alone does not decide what the module
does:

1. A linked require names the module it calls by that module's hash. So the
   hash of the module's linked text covers the modules it calls, and theirs
   in turn. A `canvas` that calls a different `canvas.color` therefore gets a
   different name, although its source is the same. The hashed text always
   writes a linked require in one form, `require '<placeholder>.<hash>'`, and
   never the bundle's `__mods._<hash>("<id>")`, so the id in the call is not
   part of it.
2. The entry receives the script's `arg`, while a library receives an empty
   one, so the hash covers each module's role.
3. The hash is taken after `--define` and dead-code removal, so two builds
   with different defines are different code.
4. The hash covers the module's package, so unrelated libraries never share
   code that happens to be identical. For example, `a/state.lua` and
   `b/state.lua` may both be `return {}`, and each plugin must keep its own
   table. The package is the manifest's `name` for the cwd's project, the
   canonical repo URL for a vendored dependency, and otherwise the first
   segment of the module id.

The hash leaves out the module id. So two identical modules of one package
are one module: `require 'pkg.x'` and `require 'pkg.y'` return the same value
when `pkg/x.lua` and `pkg/y.lua` are identical. This is a deliberate departure
from `require`, which keeps them apart. The id still reaches the module,
because each call passes it as an argument, e.g. `__mods._<hash>("pkg.x")`,
but a shared instance only sees the id it was first loaded under.

A module can only be named after the modules it calls, so the build names them
from the leaves up. A require cycle has no member to name first, e.g. `a`
calls `b` and `b` calls `a`, so its members are hashed together:

1. The members are sorted by id, and the calls between them use the
   placeholder names `__cycle_1`, `__cycle_2`, and so on.
2. The members' texts are hashed as one text, the cycle's hash.
3. Member i is named after the cycle's hash and `i`, so each member keeps its
   own name.
4. The members are linked again under their final names.

Sharing has the cost that sharing an installed library has. A module that
keeps state, such as the options from a `setup` call, keeps one copy for
every bundle that loads it, so the last `setup` wins. Each bundle still
carries and compiles its own copy of the code; sharing saves running the
module and the state that running it creates. [Vendored
files](#why-each-module-gets-its-own-file) save the disk as well, although a
vendored module and a bundled one never share an instance, because they are
cached under different keys.

Every bundle reads and writes these `package.loaded` entries and the loading
marker in `package.loaded['nvelope/1']`. Bundles from different
nvelope releases share modules only while they agree on that protocol, so
a change to it must change the `/1`.

## Why some requires stay dynamic

Some calls cannot be resolved safely at build time. Those calls keep using the
host's `require`, and their values are typed as `any`:

- A computed module name, such as `require(name)`.
- A call through a name that can hold another function. An example is a local
  that a later line assigns, or a table field.
- A module excluded with `--exclude`.
- A module outside the source root.

Those calls are external to the bundle. If the generated file is installed as
`lua/myplugin.lua`, a computed `require 'myplugin.util'` does not reach the
bundled copy.

The build follows the function, not its name. So `local load = require` links
`load 'myplugin.util'`, and a method that is only named `require` changes
nothing. A local named `require` with another value affects only its own scope.
A module that assigns the global `require` keeps all of its requires.

## Source transforms

Every bundled module passes through a short pipeline of transforms before it
is emitted. Each transform, called a pass, takes the module's syntax tree and
returns a new one. The passes are `--define`, virtual metadata, dead-code
removal, virtual evaluation, type name validation, and linking requires, in
that order.

### Why a pass edits text

A syntax tree is a read-only view of its source text, so a pass changes the
text and the tree is parsed again. An example of this is the require pass,
which turns one call into another:

1. The pass finds `require 'myplugin.util'` in the tree, i.e., as a node with
   a byte range.
2. It replaces the text in that range with
   `__mods._5f0c2a9e8b7d41c3a6e2f90d1b4c7a38("myplugin.util")`.
3. The pipeline parses the new text, so the next pass sees the call it will
   actually emit.

Editing text keeps everything outside the replaced ranges exactly as written:
comments, whitespace, and the `---@` annotations that the language server
reads. A transform that printed code back from a tree would have to work to
preserve them.

### Why every replacement keeps its line count

The bundle keeps each module's lines where the source has them, so an error's
line in the bundle, minus the line where the module begins, is the line in the
source. A pass may still shorten a construct that spans several lines. An
example of this is a `require` call that a formatter split:

1. `require(\n  'dep'\n)` spans three lines, and its replacement
   `__mods._dep("dep")` spans one.
2. So the pipeline puts the two missing line breaks before the replacement,
   i.e., `\n\n__mods._dep("dep")`.
3. The text after the call stays on the line where it was, so every later line
   keeps its number.

The breaks go before the replacement, because a break before an expression is
always valid Lua. A break after one is not: `("x")` followed by a line that
starts with `(1)` would read as a call. A pass that produces more lines than it
replaces has a bug, so the build fails rather than shift the lines.

Shortening a construct is safer than skipping it. A skipped `require` would
stay a host require, which a vendored bundle usually cannot resolve, and a
skipped define would keep the value the build meant to replace.

### Why some values start with `;`

A replacement that starts with `(` can join the line before it. An example of
this is a statement that starts with a defined key:

1. `vim.g.env:upper()` follows `local s = tostring` on the line before.
2. The replacement `("prod"):upper()` makes the two lines read as the call
   `tostring("prod")`, which LuaJIT rejects as ambiguous syntax.
3. So the pipeline writes `;("prod"):upper()`, and the `;` ends the previous
   statement first.

The `;` is added only when another statement precedes the one the
replacement starts, skipping comments, because LuaJIT rejects `;` as the
first statement of a block. Nothing precedes that first statement for the `(`
to join.

### Why the passes run in order

Each pass sees the text that the previous pass produced, so each one builds
on the passes before it. An example of this is a development-only branch:

1. `--define '__DEV__=false'` turns `if __DEV__ then` into `if false then`.
2. Dead-code removal sees the literal `false`, so it removes the branch.
3. The require pass runs last, so a `require` inside the removed branch is
   never linked.

The same order links a define value that contains `require 'dep'`. It is also
why a defined value is inserted without parentheses wherever the syntax allows
it: dead-code removal reads the literal itself. Constant folding runs before
dead-code removal, so a branch chosen by `build.mode` disappears. Virtual
evaluation runs after it, so a removed branch embeds no files. Require linking
runs last, so the rewritten virtual require is not linked as a host module.

### Why `--define` replaces expressions

A define replaces reads of a name, rather than a whole module, because that is
what dead-code removal builds on. The rules follow from what a read
is:

- Strings, comments, table keys, and field names contain the key's text, but
  they do not read the variable, so they are left alone.
- A module that declares the key's first name, for example
  `local __DEV__ = true`, reads its own variable there. Telling those reads
  apart from reads of the global needs scope analysis, so the module keeps
  all of them.
- A module that assigns a defined key contradicts the define, because the
  build fixes a value the code means to change. So the build fails rather
  than guess which one should win.
- A key that matches nothing is not an error, because one set of defines
  commonly serves modules that use only some of them.

Defines apply to vendored bundles too, because a vendored bundle is one more
module in the source tree. That matches how a global setting such as
`__DEV__` is usually meant.

### How dead-code removal stays safe

Dead-code removal deletes only a branch that can never run, and it never
changes what the kept code does. So it runs on every build, and no option
turns it off. A branch can never run only when its condition has a fixed
value, which means the condition is built from literals alone:

- `true`, `false`, `nil`, numbers, and strings qualify. `true`, `false`, and
  `nil` are keywords, so no module can shadow them.
- `not`, `==`, `~=`, and parentheses over fixed values qualify.
- `false and f()` and `true or f()` qualify, because the right side never
  runs.
- A variable, a call, or a table constructor does not qualify, because
  evaluating it could have side effects or depend on the program.

A kept branch becomes a `do ... end` block rather than bare statements. An
example of this is `if true then local x = 1; return x end`:

1. Unwrapped, `local x` would reach the code after the statement, and might
   shadow a name there.
2. Unwrapped, `return x` would be followed by more statements, which Lua
   rejects.
3. As `do local x = 1; return x end`, both behave as they did inside the
   branch, and so do labels.

A statement that is removed whole becomes `do end` rather than nothing. Its
neighbors would otherwise meet: a line that starts with `(` would continue the
expression on the line before the removed statement, as the `;` rule above
describes. `do end` is a statement that no expression can absorb. Every removed
part is padded with line breaks like any other replacement, so the lines after
it keep their numbers.

A removed `require` no longer runs, but its module is still bundled, because
nvelope does not drop unused modules. See [`TODO.md`](../TODO.md).

## Virtual modules have a development implementation

Some modules are supplied by nvelope rather than by a dependency. An example is
`<name>.vendor.nvl.embed`, which makes a file available to source code and
embeds its contents in a production build. `<name>.vendor.nvl.build` exposes
the build mode, version, and commit. What makes them virtual is that one
`require` gets different code in development and in a bundle. A types module
gets the same code in both, so it is an ordinary module that a build script
writes.

A project lists the virtual modules that it uses under `virtual` in
`nvelope.json`, because each one is a file that git tracks. A project that uses
none gets none.

The development files at `lua/<name>/vendor/nvl/build.lua` and
`lua/<name>/vendor/nvl/embed.lua` are real implementations, not no-ops. The
build module reports development values. The embed module reads the referenced
file from disk. Tests and a plugin running from its source tree therefore see
the same behavior they will ship. `nvl install` generates and restores the
development file of each listed module, and git tracks them. The source requires
these files at run time, so a clone straight from the repository runs without
`nvl install`.

At build and install time, the transform resolves the virtual modules ahead of
time. A bundle holds the `build` module as a module of constants, whose field
reads become literals before dead-code removal, so a production branch
selected by `build.mode` disappears. It replaces
`embed.text('...')` with a single-line Lua string literal after dead-code
removal. The generated development files are skipped during discovery, and an
installed dependency carries the production values rather than a reference to
the source files.

A build recognizes these modules by their reserved ids. The transform follows one
local binding. `nvelope.parser` has scope analysis, so a later version can
handle shadowing and reassignment with real lexical scope; see
[`TODO.md`](../TODO.md).

## Why types come from annotations

A plugin already describes its options in LuaCATS annotations, because the
editor reads them. A second description, such as a schema library, can drift
from the annotations. A types module is therefore written from the
annotations themselves, so the type the editor shows and the type the runtime
checks are one text.

The editor still needs to know what `check` returns. An example is
`types.check(opts, 'myplugin.Opts')`: the generated module declares `check`
with a generic parameter written in backticks, so the editor reads the string
`'myplugin.Opts'` as the type of the result. No generated type file is needed.

Development and a bundle run the same generated module, so the annotations are
read ahead of time in both. An example is `myplugin.Opts`:

1. The build script `lua/myplugin/types.build.lua` calls
   `require('nvl.types').generate()`.
2. That reads the annotations under `lua/` and the literal names that the
   checks through `myplugin.types` pass.
3. It writes each reached class as the calls that make its checker, such as
   `t.record('myplugin.Opts', { name = t.string })`, and `nvl build`
   writes the result to `lua/myplugin/types.lua`.
4. It leaves out the combinators and functions that nothing uses. It finds them
   as `nvl check` finds an `unused-function`: it starts from the functions that
   the project reads, and follows the code and its types. No list of
   dependencies can go stale.

A removal needs more proof than a report. An example is a module that the code
passes to `print`: nothing follows what `print` reads, so every function of that
module stays.

The annotation reader therefore stays in `nvl` and never reaches a user, and
an annotation that cannot be checked fails the build, not the first call.
The module follows the annotations whenever `nvl build` runs, i.e. in the
test scripts, `install`, `bundle`, and the `.nvim.lua` save hook, and
`install --frozen` fails in CI on a module that does not match them.

The build script reaches the generator through `nvl.types`, a built-in module. Such
a module exists only while `nvl` runs the code, i.e. in a build script or in a spec.
So it needs no file in the project and no entry in the manifest, and a virtual module
does, because it runs in the plugin of a user who has no `nvl`. `nvl check` knows the
types of the built-in modules, and reports a use of one anywhere else.

The checkers use the LuaCATS words, such as `t.optional` and `t.union`, so a
reader of the bundle recognizes each annotation in its checker.

## Why a release is a branch

A plugin manager for Neovim installs a git repository, and runs no build. So what git holds
has to work as it is: plain Lua that every Neovim loads, with the dependencies in it. What
an author writes can be different. It can use new syntax, and it needs no copy of a
library.

One branch cannot hold both without generated files beside the source, where a reader finds
each function twice and an edit can land in the wrong one. A package registry, such as npm,
keeps the two apart, but Neovim has none. `nvl publish` uses git as that registry: a line is
a branch where each commit is a whole release. Plugin managers need to know nothing new,
and `git diff v0.2.0 v0.3.0` shows exactly what changed for users.

### Why a release takes the working directory

A release ships the files as they are, also with uncommitted changes. The alternative is a
clean build of a commit in another folder. It is easier to repeat, but it ships something
that nobody ran. The commit of a release names its source and says when that had
uncommitted changes, so nobody has to guess.

### Why a release never merges

Each release holds every file, so it needs nothing from the one before it. A fix of an old
version therefore gets a line of its own from the old release, and no conflict is possible.
The version decides the line, because the two always go together: the newest version is what
new users should get, and a lower one is a fix.

### Why specs run on the source by default

The newest Neovim loads the new syntax itself. So while you write, nothing needs a build,
and an error names the line that you wrote. `nvl test --lower` runs what users get, which
is what the test on older versions is for. It makes a copy on disk, and does not change how
one process loads modules, because a spec can start another Neovim that loads them too.

## Why build scripts write files beside the source

A module that is computed, such as a table derived from a schema, is
otherwise written by hand or by a script that each project wires up itself.
`nvl build` gives every project one place for such scripts: `x.build.lua`
writes `x.lua`. The output is a plain module, so development, the editor, and
the bundler all read it as they read any other module.

Most plugin managers install a plugin with a plain `git clone`, and a clone without the
output would fail at the `require` that loads it. So the output is committed, unless
`nvl publish` makes the release, which then holds it. The cost of a committed output is
that it shows up in diffs, and `build --check` keeps it current.

A script that returns a table returns data, which the bundle can fold. An
example is `limits.max`, read from a data module: the bundle replaces the
read with its number, and dead-code removal can then drop a branch that
tests it. The `build` virtual module uses the same path, as a data module of
the mode, version, and commit.

A script runs in the LuaJIT inside `nvl`, so a project needs no Neovim to build its
files, and a library for another host can use build scripts too. Each script has a Lua
state of its own, so it cannot change what another script sees. It receives no
arguments yet. A later version can pass a context without breaking a script
that ignores it.

## Why type information survives

Module sources are emitted as Lua code, not as strings. Their annotations stay
visible to LuaLS and EmmyLua, and because resolvable requires become direct
calls, the language server can follow nested modules. A consumer of a returned
module, or of a registry indexed with a literal id, sees that module's type,
not `any`.

`pcall` and `xpcall` can propagate the type as well, but EmmyLua does not do
so reliably: `emmylua_check` 0.25.1 infers the module's type through `pcall` in
only about half its runs, and reports `unknown` in the rest.

## Modules with no return value

A module with no return value yields `true`, because that is what `require`
yields for it. The loader caches `true` in its place, the same way
`package.loaded` does, so a static call, a registry loader, and `require` on
the bundle all agree with `require` on the source.

## Static linking versus runtime loaders

A runtime bundler installs a loader that resolves modules while the plugin
runs. nvelope resolves modules at build time instead, in the same spirit
as a static linker or Rollup. The output has no runtime `require` searcher for
its own submodules, and resolved calls are direct function calls.

This design favors predictable output and type visibility. It also makes the
bundle's modules private: the host caches the bundle under its own name, and
the individual modules live only in the bundle's own cache. That is the
intended boundary, not a missing feature.

### When to choose a registry

Name a module when the bundle replaces one package's `require`: a plugin
shipped as one file, a vendored dependency, or an executable. Choose a
registry when consumers pick among several entry points, because the registry
is the only shape that exposes more than one module. A consumer reaches each
module by key:

```lua
local bundle = require 'img'
local entry = bundle['img']()
local placement = bundle['img.placement']()
```

The registry holds one lazy loader per bundled module, so it needs no extra
files and installs no host searcher. Calling a loader resolves that module
through the bundle's own map and caches it like a static call. Indexing with a
literal id lets the language server pick the loader and follow the module's
return type; a computed id cannot select one specific loader. The registry is
lazy because each entry is a function: creating it evaluates no modules, and
only the loader you call runs.

A callable bundle, such as `bundle('img.placement')`, would read more naturally.
EmmyLua can type that shape with `@overload`, but each overload has to name the
module's return type. The bundler does not know that name for an anonymous
module like `img.placement`, and the pinned EmmyLua does not support `typeof` to
refer to the inferred type. The registry instead leaves each thunk visible, so
the language server infers its return type from the loader body. That type
information is why the indexed form was chosen over the more ergonomic call
form.

A bundle with an entry holds only the modules that the entry can reach through
linked requires. Nothing else could load the others, because the bundle returns
the entry and keeps its loaders to itself. An example is a helper that only a
development branch requires:

1. `if __DEV__ then require('myplugin.devtools').start() end` is the only use of
   `myplugin.devtools`.
2. `--define '__DEV__=false'` makes dead-code removal delete the branch.
3. So the bundle leaves out `myplugin.devtools`, and every module that only it
   requires.

A registry has a loader for each module, so it holds every `.lua` file below the
source root, minus excludes. A computed `require(name)` never reaches a bundled
module (see [Why some requires stay dynamic](#why-some-requires-stay-dynamic)),
so it keeps none.

## Vendoring dependencies

A vendored dependency is linked, not only copied, because a plain copy breaks
the requires inside it. An example of this is `args.nvim`, whose modules
`require 'args.util'` internally:

1. Copied as a tree to `lua/myplugin/vendor/args/`, the module would now be
   `myplugin.vendor.args.util`.
2. So every internal `require 'args.util'` would miss.
3. `install` rewrites each of those requires to the vendored module's own
   name, so the dependency loads from its new place.

### Why each module gets its own file

A bundle shares memory but not disk: two plugins that vendor one library each
carry a full copy, and Neovim compiles both. So `install` writes one file per
module, named after where its source came from, so a project that vendors
the library twice holds and compiles its modules once. An example is two
dependencies that both vendor `canvas.nvim` at one commit: the registry holds
each `canvas` module once, and both shims reach the same files.

A registry file also reads like the source it came from. Its path names the repository, the commit, and the source file, e.g.
`github+com/jrop/canvas+nvim@3f2a91c0d4e5/canvas/color.lua`, and its code
keeps the source file's line numbers. So an error in a vendored module reads
`…/canvas+nvim@3f2a91c0d4e5/canvas/color.lua:12: …`, which names the
dependency, its version, and the line to open.

A repository and a commit name one source tree, so they make a unique name
without a hash of the content. Two things keep that name honest:

1. The lock records the sha256 of every file a dependency wrote, so an edited
   file fails the check and is rebuilt.
2. Two commits of one repository get two folders, so two dependencies that
   lock different versions of `canvas` keep both.

Files are shared, so `remove` cannot delete a dependency's files by name.
Instead, every command that changes `vendor/` deletes each file there that no
lock entry records. `vendor/` belongs to nvelope, so a file the lock does not
name is a leftover, whether an older lock wrote it or someone put it there by
hand. For the same reason, `bundle` refuses to bundle a tree that holds a
leftover: a commit can carry one past every command that would delete it, as a
merge can, and the bundle would otherwise ship it.

A registry file keeps the module's code on its source lines by fitting the
loader on line 1, before the module's first line: `return __load(<key>,
function(__arg, ...) local arg = __arg <first line of the module>`. The
module's code is the function the loader calls. The local is for Lua 5.1, which
gives a function with `...` a hidden `arg` that hides a parameter of that name. The loader carries the module's type to callers
through a generic, and the analyzer drops that type when the function is a
local variable but keeps it when the function is written inline. A one-line
loader has no room for `---@generic` lines, so it is cast inline to a generic
function type instead.

A shim changes nothing when it is required, because a program that finds the
shim also finds the registry beside it. A shim run as the script, with
`nvim --clean -l` or with `luajit`, has no such path, because nothing has
named the project yet. So, only when it is the script, the shim
sets `arg[0]` to the entry's registry file and runs that file, so the entry's
own `is_main` guard passes. That registry file is now the script, so it does
what a bundle's entry does:

1. It prepends `./lua` to `package.path`, so a run from the project's root
   finds the rest of the registry. In Neovim, it also prepends `.` to
   `runtimepath`, which finds the files of a plugin that are not modules, such
   as its queries. It does so whether the shim started it or a
   script started it again through `arg[0]`, as test.nvim's workers do.
2. A require of the entry while the script still runs it, e.g. a spec that
   requires its own test runner, runs the entry again with an empty `arg`,
   instead of failing as a require cycle. The shim runs the file with
   `dofile`, not `require`, so Lua itself never sees that require as a
   loop.

Nothing else in the written files knows about Neovim, so they also run in plain
LuaJIT. An example is how a file sees that it is the script: Lua names the chunk
of a script after `arg[0]`, so the loader compares the two, and resolves no path.

A type checker reads both of the shim's returns, and it types an untyped
`dofile` as `any`. An example of this is a project that calls `dep.new()`
when `dep` exports only `dep.buffer()`: the module's type is the union of
`any` and the entry's class, i.e., `any`, so emmylua checks no call to it.
So the shim passes the `dofile` result through a generic helper whose other
argument is a function that returns the `require` of the entry. The helper's
return type is then the entry's type, and the function never runs.

### Why a dependency's manifest decides what it vendors

A dependency that uses nvelope vendors its own dependencies, and its
manifest and lock say exactly which ones and at which commits. So `install`
builds each of them from source at the locked commit, and
leaves the dependency's vendored copies out of its build. An example is a
dependency that vendors `inner` as one bundle: `install` builds `inner` from
source, and the dependency's `require '<its name>.vendor.inner'` links to the
registry modules just built.

The alternative is to take a vendored bundle apart, which needs a bundle
format that records where each module begins and ends. The manifest makes
that unnecessary: the same commit gives the same registry folder, so two
dependencies that lock one library share its files without nvelope
reading either bundle.

### Why the manifest and the lock are validated on load

Every command trusts the manifest and lock values it reads, so both files are
checked against a schema before any command uses them. An example of this is
an object entry whose `exclude` is a string:

1. Without a check, `bundle` would receive the string where it expects a list.
2. The failure would then surface far from its cause, as an error about globs.
3. With the check, the command stops at load time and names the field, i.e.,
   `nvelope.json: .dependencies.dep.exclude: expected string[], got "x"`.

The error names a field with the words of the classes that the
[reference](reference.md#manifest-nvelopejson) documents, so a person can look the rule up.
A rule about two fields, such as an alias listed in only one section, is checked in the
same step.

### Why every dependency is built from source

A dependency is fetched with git and built by the consumer, because git is the
one source of truth that every plugin already has. An example is a plugin with
tags but no release assets: it can be vendored as soon as it has a `lua/`
directory, without its author adopting any publishing convention. So there is
one way to get a dependency, it works on any host git can reach, and it uses the
user's own git credentials rather than an API token. The vendored bytes also
come from a commit anyone can read, rather than from an uploaded file.

### Why vendored files silence their diagnostics

A diagnostic should be reported where someone can fix it, and a vendored file
is not that place. An example of this is a type warning inside guard's code in
`vendor/guard.lua`:

1. The file is generated, and `install` would overwrite a local fix.
2. So the only real fix is upstream, in guard's own repository.
3. In the consuming project, the warning can only fail its lint.

So every vendored file begins with `---@diagnostic disable`. The comment
silences only the file's own diagnostics: code that calls into it is still
checked against its types. An option to turn it off would change the vendored
bytes, so it would need a place in the manifest and the lock, and no consumer
has needed it.

Ignoring the directory instead would not work with emmylua_check. Its
`--ignore`, `ignoreDir`, and `ignoreGlobs` settings also drop the files from
analysis, so a module that uses a vendored dependency's types would no longer
find them.

### Why `install` takes `bundle`'s arguments

Vendoring a repository produces exactly what `nvl bundle` would produce
in a checkout of it, with the consumer's arguments. An example is
`install jrop/args.nvim@v0.1.0 args`, which bundles like `bundle args` and so
returns `args`, while `install jrop/args.nvim@v0.1.0` bundles like `bundle` and
so returns a registry. So there is one rule for what a bundle returns, and one
set of options, whichever command builds it.

The consumer decides how the dependency is built, not the dependency's author:
no build setting is read from the dependency's own `nvelope.json`. That is
because the consumer is the one who writes the `require`, so the consumer knows
which module it wants back. It also means a dependency needs no nvelope
configuration of its own to be vendored.

### Why the author decides which dependencies are dev

What a bundle returns is the consumer's question, but which files belong to the
package is the author's, because only the author knows what their tooling is.
An example is guard.nvim, which vendors a test runner to run its own specs:

1. guard's checkout can hold `lua/guard/vendor/test.lua`, inside the `lua/`
   tree that every build of guard scans.
2. A consumer who installs guard cannot tell that file from guard's library,
   so the consumer would have to find it and pass `--exclude` for it.
3. guard's manifest already lists the runner under `dev_dependencies`, so
   `install` reads that list and leaves the file out instead.

So `install` reads two fields of the dependency's manifest: `dev_dependencies`,
and `name`, which locates `lua/<name>/vendor/`. A plain `bundle` of the project
leaves out the same files, so an author's release and a consumer's vendored
copy of one commit contain the same modules.

Dev dependencies are still vendored to `lua/<name>/vendor/`, like every other
dependency, rather than to a directory outside the build root. That keeps one
place and one `require` form for every vendored file, and only the manifest
says which ones are dev.

The lock records no `dev` flag. Which section a dependency is in changes no
vendored byte, and nothing reads the flag: exclusion reads the dependency's
manifest, not its lock. So the manifest is the one place that says which
dependencies are dev.

### Why the manifest and the lock are separate

The manifest records what you asked for, and the lock records what that request
resolved to. An example is editing `@v0.1.0` to `@v0.2.0` in
`nvelope.json`: the lock then names a different tag, so `install` knows to
resolve that one entry again, while every other entry is left alone.

The lock records the commit that was built and each file's `sha256`. So a
missing file is restored by rebuilding that commit, not the tag or branch, and a
moved tag or an advanced branch cannot change the source that comes back. When every hash
already matches, `install` runs no git command at all, so it is fast and works
offline.

### Why local overrides live in their own file

A quick test of a dependency must not change what the project records. An
example is a test of an edit to `guard.nvim` that you did not commit:

1. If you edit `nvelope.json` to point at `../guard.nvim`, the manifest and the
   lock then name a folder that only your machine has.
2. A commit of either file then breaks every other clone of the project.
3. So the override goes in `nvelope.local.json`, which git ignores, and the
   commands never write the override to the manifest or the lock.

An override matches an alias, not a repo, so each override replaces something
that `nvelope.json` already lists. The alias also gives the repo to replace,
i.e. the `repo` of the entry in `nvelope.json`. So nvelope also replaces that
repo where another dependency vendors it, and the project gets one copy of the
code under test, not two.

The vendored files are the one thing an override changes in the tree, and git
tracks them. So `bundle` and `install --frozen` refuse to run while an override
is in place, and a release or CI run cannot ship code that the lock does not
record. `bundle --force` is the explicit exception for a local bundle.

### Why the lock pins the source, not the bytes

A lock entry records the commit that was built and the hashes of what that
build wrote. The commit decides what to build. The hashes only witness the
last build, and they catch a hand edit to a vendored file without a rebuild.

A restore rebuilds the locked commit and accepts the bytes it gets. An
example is a newer nvelope that writes its output differently:

1. The lock records the hash of a bundle that nvelope 0.6.6 built.
2. A fresh clone with nvelope 0.6.7 restores the git-ignored dev dependency.
3. The same commit gives other bytes, so the hash no longer matches.

If the hash had to match, every nvelope upgrade would break every lock. So the
restore writes the new bytes, and a plain `install` records their hashes and
`built_with`. `install --frozen` leaves the lock as it is. A committed
dependency is not rebuilt at all while its files match, so the bytes in git
are the bytes that ship.

The cost is that two machines can restore an ignored dev dependency to
different bytes from one commit, when they run different nvelope versions.
The source is the same, and only the build differs.

## Why nvl installs Neovim versions itself

A plugin supports a range of Neovim versions, so its specs must run under
each of them. An example is a plugin that supports 0.10 and also runs on
nightly: 1. a call that 0.11 added passes under nightly, and 2. the same call
fails for every user who still runs 0.10. Only a run under 0.10 shows it.

A general tool manager can install Neovim, but each manager has its own rules
for nightly and for partial versions. So a test grid built on one of them must
also handle those rules. nvl knows one thing: Neovim's GitHub releases. So it
takes only exact versions and `nightly`, and every project on a machine shares
one cache of them.

Nightly changes every day, so nvl compares an installed nightly with its
release at most once a day. A run of the specs a few times an hour then needs
no network, and still uses a nightly at most one day old.

## Why the specs run in other processes

`nvl test` starts a process for each spec file, and that process is the host of the
project's code, such as `nvim --clean -l`. A spec that crashes the host, never ends, or
leaves a global behind then cannot change the result of another file. The process writes
each event to a file as it happens, and `nvl` reads the file afterwards, so it knows which
cases a crash left out.

The host decides as little as possible. `nvl.test` is plain Lua without `vim`, so a library
that needs no Neovim can prove it: its specs run in the LuaJIT inside `nvl`. What only
Neovim has is in `nvl.test.neovim`, which exists for a project with that library. An
example is a second Neovim that a spec drives.

Coverage follows from that. A plugin's code runs in several processes, such as a second Neovim
that a spec drives, so each one writes down the lines that it runs. It writes a line the first
time that the line runs, and not all of them at its end, because a process that crashes has no
end where it could do so.

## Why scripts are plain shell commands

A project needs a few commands, such as one that runs its specs on every
Neovim version it supports. A general task runner can hold them, but it does
not know what nvl knows: 1. which files `nvl install` still has to write,
2. where each Neovim version is, and 3. which runtime the type checker must
read. So every project repeated that setup in its own configuration, and the
copies drifted apart. `nvl run` supplies those three, and the command itself
stays the project's own, i.e. nvl does not know what it runs.

A script is one string, with no list of dependencies, no environment table, and
no cache. The shell already joins steps with `&&`, and stops at the first one
that fails. A project that needs more can put the steps in a file, such as
`sh scripts/release.sh`, or use a task runner beside nvl. The key is named
`scripts`, as in npm's `package.json`.

nvl does not install the tools that a script runs, with Neovim as the exception
described above. mise does that.

## Why nvl is one program with LuaJIT inside

nvl reads Lua, but it is a Rust program. A check of a project of about 130 files then takes
about a second in place of ten, and it needs no Neovim to start. The program has LuaJIT
inside, because a build script is Lua code of the project, and it may load the project's
modules, which can use `ffi` and `bit`.

nvl does not carry the types of Neovim. It reads them from the `nvim` on `PATH`, because
the version that a project runs on decides what exists. The checker itself knows only
Lua. What it knows about Neovim comes from a [library](reference.md#libraries), as it
would for any other host.
