---
name: nvelope
description: Use nvelope (the `nvl` command) in a Neovim plugin, library, or Lua app. It type-checks, lints, and formats Lua, runs specs on exact Neovim versions, vendors dependencies into lua/<name>/vendor/, runs build scripts, checks values against LuaCATS annotations at runtime, publishes releases to a branch of plain Lua, and bundles a source tree into one Lua file. Use this skill when a project has nvelope.json, nvelope.lock.json, or lua/<name>/vendor/, or when you must write, check, or format the Lua of a Neovim project, add a Lua dependency to it, test it on several Neovim versions, or release it.
---

# nvelope

nvelope is the toolchain for the authors of Neovim plugins: it type-checks, lints,
formats, tests, and publishes a plugin, and manages its dependencies. Its command
is `nvl`, one program that needs nothing else to start. Run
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
| `lua/<name>/vendor/nvl/` | `nvl` | Development versions of the virtual modules under `virtual` in `nvelope.json`. Never edit them. Commit them, unless there is a `publish` key. |
| `.nvim.lua` | you | Runs `nvl build` when you save a Lua file, and makes `:make` run `nvl check`, once you set `'exrc'` and `:trust` it. |
| `<module>.build.lua` | you | A build script. Its output is `<module>.lua`. Edit the script, never the output. |
| `dist/` | `nvl bundle` | Build output. git ignores it. |

## Rules for agents

- After a merge that conflicts in `nvelope.lock.json`, merge only
  `nvelope.json` by hand, then run `nvl install`. It writes a clean lock from
  the two sides.
- Run `nvl install` once after a clone, a pull, or a branch switch. git
  ignores the dev dependencies, so a fresh clone does not have them until then.
- In CI, run `nvl install --frozen`. It restores the git-ignored files, and it
  fails when a tracked file differs from the lock.
- Require a vendored dependency through the project's vendor path:
  `require 'myplugin.vendor.args'`. Never `require 'args'`.
- Before you write or change Lua, read "Write code" below. Use the newest LuaJIT syntax,
  and let the code prove its types instead of casting them.
- Write each `require` with a literal name, such as `require 'myplugin.util'`.
  The bundler links only literal requires. `require(name)` stays a runtime
  `require` that does not reach the bundled copy.
- Never edit, format, or delete files under `lua/<name>/vendor/` yourself.
  Use `nvl install`, `nvl remove`, `nvl update`, `nvl link`, or `nvl unlink`.
- Use `nvl -C <dir> <command>` to run in another project, in place of `cd`.
- Before you finish, run `nvl check`, and run the project's own checks, which
  are usually `nvl run ci`. `nvl run` lists the project's scripts.

## What kind of project is it?

Find the kind first, because the right commands differ.

- **A plugin** that people install. It consumes dependencies. Its vendored
  files are committed, so the repository works as a plugin without a build
  step. A single-file release comes from `nvl bundle myplugin`.
- **A plugin with a `publish` key in `nvelope.json`.** Its source branch, such as `src`,
  holds only what people write. git ignores `vendor/` and the generated files, so never
  commit them there. Users install the branch that `nvl publish` writes. See
  "Publishing" below.
- **A library** that other projects vendor. Keep its test runner and other
  tools as dev dependencies, with `nvl install --dev`. Library code must never
  require its own dev dependencies, because a consumer's copy leaves them out.
  A consumer builds the library from source, so the library ships no build.
- **A Lua app or CLI** that runs with `nvim -l`. Ship it with
  `nvl bundle <entry> --bin`, which writes an executable file. The entry
  decides whether it is the main script, so executing the file runs the app
  and requiring it returns the module. See "Executables" below.
- **A new project.** Run `nvl init` in an empty folder. It writes
  `nvelope.json`, `lua/<name>.lua`, a spec, `mise.toml`, the scripts
  `fmt`, `fmt:check`, `lint`, `test`, `test:all`, `test:coverage`, and `ci`,
  a GitHub workflow, and editor settings. In a repository without commits, or without
  one, it moves to the branch `src` and turns `publish` on. In one with commits, it changes no
  branch, and prints the steps.

## Write code

### Use the newest LuaJIT syntax

Write new code in the newest LuaJIT syntax. Neovim 0.13 and the LuaJIT inside `nvl` run it
as it is, and `nvl publish`, `nvl bundle`, and `nvl install` lower it, i.e. they write it as
Lua 5.1 for older versions. `check`, `fmt`, and `lsp` read it without a setting.

There is one exception: a plugin without a `publish` key, whose users install the branch
that you write on, and that supports Neovim 0.12 or older. Nothing lowers that code. There,
use only the syntax that the project already has, and tell the user that `publish` lifts this
limit.

| Write | In place of |
| --- | --- |
| `const width = 80` | `local`, for each name that is never assigned again |
| `opts?.window?.width`, `list?.[1]`, `item.on_close?.()`, `name?.:upper()` | `a and a.b and a.b.c` |
| `opts.wrap ?? true` | `or` for a default. `??` replaces only nil, so it keeps `false`. |
| `ok ? a : b` | `ok and a or b`, which gives `b` when `a` is nil or `false` |
| `line -> #line`, `\|a, b\| -> a + b`, `\|\| -> do close() end` | `function`, for one expression or one statement |
| `count += 1`, `text ..= line` | `count = count + 1` |
| `if line == '' then continue end` | `goto continue`, or a deeper block |
| `!done`, `a != b`, `a && b`, `a \|\| b` | the words. Follow what the project does. |
| `flags & 0x0f`, `1 << 3`, `1_000` | `bit.band`, `bit.lshift`, `1000` |

Keep `function` for a body of several statements. Know these traps:

- A `const` name cannot be declared again below it in its scope, not even as a parameter.
- `?.` skips only nil. When `node` can be `false`, `node?.name` raises an error. Write
  `node and node.name`.
- In a ternary, put a method call before the `:` in parentheses:
  `loud ? (name:upper()) : name`.
- Lowering turns some forms of `?.` and `??` into a function call, such as `t.x ?? 80`. In a
  loop that runs very often, name the value first: `const x = t.x`, then `x ?? 80`.
- `goto`, `1LL`, and `1i` have no form in Lua 5.1, so lowering stops at them.

Run `nvl test --lower` before you finish, because users get the lowered code.

### Write code that the checker can prove

`nvl check` follows the code in the order that it runs, and keeps what each variable and field
can be at each line. So a test is the proof of a type, and well-ordered code needs almost no
casts. The aim is that the check covers every line. Each `any`, cast, and
`@diagnostic` comment makes a hole in that.

**Annotate the edges, and let the check infer the rest.** Give each function that a module
exports a `@param` for each parameter, and a `@return`. Do not annotate a callback that goes
to a typed call, a local function that is only called, or a variable whose value says its
type. The check knows those.

**Test first, and return early.** The test then holds for all the code below it. This also
keeps the nesting low.

**Copy a field to a `const` before you test it.** A call to a callback, or a function that
suspends, can change a field, so the check forgets its test. Nothing can change a `const`, so
its test also holds after the call and inside a closure:

```lua check
--- @param box { name?: string }
--- @param done fun()
local function show(box, done)
  if box.name then
    done()
    print(#box.name) -- expect: need-check-nil
  end

  const name = box.name
  if !name then return end
  done()
  vim.schedule(|| -> print(#name))
end
```

**Keep the test where the value is used.** `if value then`, `type(value) == 'string'`, and a
`const is_text = type(value) == 'string'` all prove something. A helper of the project
proves the same to its caller, without a tag:

```lua check
--- @param value? string
const is_filled = value -> value != nil && value != ''

--- @param value? string
return function(value)
  if is_filled(value) then print(#value) end
end
```

A helper that raises an error, such as one that calls `assert(value)`, proves that to the code
after the call. A helper can also test a variable around it, when its caller sees the same one. A
method, a function that calls itself, and a vendored function prove nothing.
Write `--- @return_cast value string` only for a function that the check cannot read. A tag that
the body disproves is an error.

**Give an object all its fields at once.** Put them in the table constructor, as in
`setmetatable({ buf = buf, title = title }, Window)`. Declare each field where the table is
made, not in another file.

**Never write `any`.** Values from outside, such as JSON, `vim.g`, and user options, are
`unknown`. Turn one into a real type where it enters, with `types.check` or `types.check_json`
(see "Types"). A test with `type(data) == 'table'` is not enough, because the fields stay
unchecked. When a library function returns `any`, such as `vim.fn.readdir`, write its type
above the variable:

```lua check
--- @type string[]
const names = vim.fn.readdir '.'
```

**Tell the check what it cannot see.** Use these before a cast:

| Annotation | When |
| --- | --- |
| `@generic T` | The result has the type of an argument. Do not return `unknown` for that. |
| `Readonly<T>` | A callback or a class only reads a table. |
| `@writes <param>` | A function changes a table that it gets, and the check cannot read its body. |
| `@intrinsic append` | A function does the work of one that the check knows, such as `table.insert`. A wrapper of `assert` needs no tag. |
| `--- @async`, `async fun()` | A function suspends its coroutine, or a parameter may. |

**Fix the cause of a finding.** Try these in order:

1. Correct the code. The finding is often a real bug.
2. Correct an annotation that says too little, or more than the code gives.
3. Move the test, or copy the value to a `const`.
4. Use `assert` with a message, for what is always true but no type can say.
5. Write `types.check(value, 'T')` where a library's type is too wide. Any type works, such as
   `'integer'` or `'string[]?'`.
6. Write a cast, `--[[@as T]]`, only for what no check can test, such as a function type. Nothing
   tests a cast, so a wrong one hides a bug. Never cast a nil away.
7. Turn the finding off on that one line, and write the reason after the code.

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

nvl writes one file per module, and two dependencies that vendor the same
library at one commit share its files.

## Publishing

`nvl publish` commits what users get to a line, a branch that holds only such commits. The
files are plain Lua 5.1, with `vendor/` and the generated files, and without `spec/`,
`*.build.lua`, hidden files, and dev dependencies.

```sh
nvl publish v0.3.0 --dry-run              # show the plan, and change nothing
nvl publish v0.3.0 --yes                  # no question and no editor
nvl publish v1.0.0-beta.1 --line next     # a pre-release names its line
nvl publish --line next                   # a preview, without a tag
```

- Publish only when the user asks for that release. It makes a commit and two tags, and
  prints the `git push` command. Leave the push to the user, unless they ask for it.
- The newest version goes to `main`, or to `publish.line` in `nvelope.json`. An older one,
  such as `v0.2.14` after `v0.3.0`, goes to the line `v0.2`.
- To fix an old release, start from its source: `git switch -c src-0.2 src/v0.2.13`.
- Never commit to a line by hand, and never edit code there. Change the source, and publish.
- Untracked files do not ship, and uncommitted changes do. The plan names both.
- `publish.exclude` in `nvelope.json` is a list of globs to leave out.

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

nvl supplies two modules under `<name>.vendor.nvl.*`. A project turns them on with
`"virtual": ["build", "embed"]` in `nvelope.json`, and lists only the ones it uses.
Each has a development version, which `nvl install` writes, and a build-time version,
which `nvl bundle` puts in the bundle. Bind each to a local, and pass literal
arguments.

```lua
const build = require 'myplugin.vendor.nvl.build'
const embed = require 'myplugin.vendor.nvl.embed'
```

- **`build`** has `build.mode` (`'development'` or `'production'`),
  `build.version` (from `git describe`, `'dev'` in development), and
  `build.commit`. A bundle replaces each read with a literal, so
  `if build.mode == 'development' then ... end` disappears from a release.
- **`embed`**: `embed.text 'queries/highlights.scm'` returns a file's text.
  The path is relative to the project root. In development it reads the
  file. A bundle stores the text as a string literal, so a consumer needs no
  asset files.

## Types

A build script writes a types module through `nvl.types`, which exists only in a
build script and needs no entry in `nvelope.json`.
Commit the output with the script:

```lua
-- lua/myplugin/types.build.lua
return require('nvl.types').generate()
```

```lua
const types = require 'myplugin.types'
```

`types.check(value, 'myplugin.Opts', 'setup opts')` checks a
value against a LuaCATS type, such as a class, `'string'`, or `'string[]?'`, and returns the
value. After the call, the argument has that type for `nvl check` too. On a mismatch it raises one error that lists every problem, such as
`setup opts: .name: expected string, got 1`. The third argument is optional
and names the value in the error. Use `pcall(types.check, value, 'Name')`
to get the error in place of a raise. `(exact)` classes reject unknown keys.
`types.check_list(value, 'myplugin.Item')` checks each item of a list, and
the editor types its result as `myplugin.Item[]`.
`types.check_json(text, 'myplugin.Opts')` and
`types.check_json_list(text, 'myplugin.Item')` decode JSON, with `null` as
nil, then check the result the same way. They need `"libs": ["neovim"]` in
`nvelope.json`. Without it, decode the text and call `types.check`.

```lua
--- @class (exact) myplugin.Opts
--- @field name string
--- @field mode? 'n'|'v'

function M.setup(opts)
  const checked = types.check(opts ?? {}, 'myplugin.Opts', 'setup opts')
  M.mode = checked.mode ?? 'n'
end
```

`types.refine(name, predicate, expects)` adds a test that a type cannot
express, such as a range, a non-empty string, or an object's metatable. A
refined alias runs the check of its type, then the predicate. A refined class
runs only the predicate, so use it for objects that a module makes. The editor
infers the predicate's parameter from `name`:

```lua
--- @alias myplugin.Port integer
types.refine('myplugin.Port', n -> n >= 1 && n <= 65535, 'a port in 1..65535')

--- @class myplugin.Path
types.refine('myplugin.Path', Path.is, 'a path from myplugin.path()')
```

A field of type `myplugin.Port` then gives
`.port: expected a port in 1..65535, got 0`. Call `refine` at the top level of
the module that defines the type. A module that checks a refined type of
another module must require that module first, or the check raises
`<name> is refined, but types.refine('<name>', ...) has not run`.

Option defaults are not part of a type. Keep them in a table beside the class
and merge the checked options over it:

```lua
--- @class (exact) myplugin.Opts
--- @field port? myplugin.Port
const DEFAULTS = { port = 8080 }

function M.setup(opts)
  const checked = types.check(opts ?? {}, 'myplugin.Opts', 'setup opts')
  M.port = vim.tbl_extend('force', DEFAULTS, checked).port
end
```

The annotations are the only definition of each type, so write no separate
schema. The class name must be a literal string. After you change an
annotation or add a check, run `nvl build`, and commit
`lua/<name>/types.lua` with the change. The module holds only the functions
that the project calls, so the first `types.check_list` also needs a build.
`nvl build` fails on an unknown class, on a `refine` of an unknown name, or on
a type form that cannot be checked, such as a generic class.

## Build scripts

A file named `<module>.build.lua` is a build script. `nvl build` runs it in
the project folder and writes its result to `<module>.lua` beside it:

- A string result is Lua source.
- A table result is data, written as `return <table>`, i.e. a constant module.

```lua
-- lua/myplugin/colors.build.lua
const colors = {}
for name, hex in pairs { red = 'ff0000', green = '00ff00' } do
  colors[name] = tonumber(hex, 16)
end
return colors
```

A script runs in the LuaJIT inside `nvl`, so it has no `vim`. It can `require` the
project's own modules, and read files with `io`.

The output starts with a "Generated by nvl build" line, and stylua ignore
comments surround it. Commit the output, so that a plain `git clone` has it, unless
`nvelope.json` has a `publish` key.
`nvl build --check` fails when an output is stale. `nvl test`, `nvl publish`,
`nvl bundle`, and `nvl install` run the build scripts first. `nvl check` warns about a stale
output, and `nvl check --fix` and a save with `nvl lsp` write it.

## Format

`nvl fmt` formats the project's own Lua, but not `vendor/`, folders that tools fill
(`dist/`, `target/`, `node_modules/`, `lua_modules/`, `venv/`), hidden folders, git
submodules, or build outputs. `nvl fmt --check` lists the files
that would change, writes nothing, and exits 1 when there are any. `nvl fmt -`
formats stdin to stdout. It has no style settings. Its layout differs from
stylua's in places, so when a project's `fmt` script runs stylua, use
`nvl run fmt` instead.

## Check

`nvl check` checks the project's own Lua, but not `vendor/`, folders that tools fill (`dist/`, `target/`,
`node_modules/`, `lua_modules/`, `venv/`), hidden
folders, or git submodules. `nvl check --fix` first removes
redundant casts, `@diagnostic` comments that hide nothing, and needless `else`
branches, adds missing `--- @async` tags, and inverts an `if` that wraps a whole
function body. It formats the files that it changes.
With `"diagnostics": { "unchecked-cast": "warning" }` in `nvelope.json`, it also reports each cast
that the code does not prove, and `--fix` turns those to plain types, such as `integer`, into
`types.check` calls. Run the tests after that fix, because a wrong cast then raises an error.

It checks the types against the LuaCATS annotations, and it is stricter than
`emmylua_check`. List items and table values may be nil until the code tests
them, and each parameter needs a type. `vim.json.decode` returns `unknown`. A
cast must not name an unrelated type, or the type that the value already has. A
table with a declared type must not go where code can put other values in it: a
`string[]` is no `(string|integer)[]`, unless the function only reads it. A body
must pass for each `@overload`. Write `Readonly<T>` for a table that a callback or a
class only reads. The
editor needs `--- @alias Readonly<T> T` once in the project.

It also reports `goto` and labels, an `else` after branches that all return, an
`if` that wraps a whole function body, nesting deeper than 4 blocks, locals that
are never read (a name that starts with `_` is allowed), globals other than
LuaJIT's and `vim`, and types in annotations that nothing declares. In a library
(a project without a `plugin/` folder), it also reports fixed names in `lua/`
that vendored copies would share: globals written through `_G`, augroups, and
namespaces. Build such a name from the id of `nvim_create_namespace ''`.

It finds which functions suspend their coroutine, such as one that calls
`vim.async.sleep`. After such a call, test fields for nil again. A function that
suspends cannot go where a plain `fun()` is wanted, such as to `vim.schedule`
(`not-yieldable`): type the parameter as `async fun()`, or start a task. One that
the project's users can call needs `--- @async` (`missing-async`).

It reports a function in a table, such as `M.old`, that nothing in the project
uses (`unused-function`). Delete it. The rule says nothing about what users can
reach, because that is the API. It covers what is marked as internal: `M._name`,
`--- @private`, and each module with a folder or file in its path that starts
with `_`. So put a module that only the project uses in `lua/<name>/_internal/`.

Code below a test such as `vim.fn.has 'nvim-0.12' == 0` is checked only with a Neovim that runs
it. So also run the check with the oldest version that the project supports.

Each finding is `<file>:<line>:<column>: <severity>: <code>: <message>`, and
`--- @diagnostic disable-next-line: <code>` turns one off. It exits 1 when it
finds an error, and with `--fail-on-warnings` for a warning too. Clear the
warnings as well: many go away with `--fix`. For `explicit-any`
and `implicit-any`, write the real type, or write `unknown` and test the value
before you use it. For `bare-type`, write what the `table` holds or what the `function` takes,
such as `table<string, integer>` or `fun(name: string): integer`. A field of a bare `table` and
the result of a bare `function` are `unknown`, and only the limit in `@generic T: table` can be
bare. The `lint` script of a new project runs `nvl check`.

`diagnostics` in `nvelope.json` maps a code to `"error"`, `"warning"`, or `"off"` for the whole
project. It is the user's choice: do not add a code there to make the check pass. Correct the code,
or turn off one finding with a reason.

It also reads the `lua` blocks of Markdown files. A plain ` ```lua ` block needs the correct
syntax of a program or of one expression, such as `{ 'me/hello.nvim', opts = {} }`.
Write ` ```lua check ` for an example that stands alone, to check it against the project, and
` ```lua nocheck ` for a block that is not whole Lua. In a `check` block, `-- expect: <code>` at the
end of a line says that the line has this finding. When it does not, `unmet-expect` is reported:
correct the example or its text, and do not only delete the comment.

`nvl lsp` is a language server that shows these findings in an editor while
a person types, and that has hover, completion, signature help, go to definition, references, rename,
code actions, formatting, document symbols, semantic tokens, and highlights. Coding agents use `nvl check` instead.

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

## Specs

`nvl test` runs the `*_spec.lua` files under `spec/`. A project with `neovim` in `libs`
runs them in Neovim, and any other project in the LuaJIT inside `nvl`:

```sh
nvl test
nvl test spec/words_spec.lua --filter 'splits'
nvl test --neovim 0.10.4,nightly
nvl test --isolate case --timeout 5000   # each case in a process of its own
nvl test --neovim 0.10.4 --lower         # on the plain Lua that users get
nvl test --coverage                      # also list the lines of lua/ that no spec ran
```

```lua
const Test = require 'nvl.test'
const describe, it, assert = Test.describe, Test.it, Test.assert

const words = require 'myplugin.words'

describe('words', || -> do
  it('splits a line', || -> assert.deep_equal(words.split 'a b', { 'a', 'b' }))
  it('finds no word in an empty line', || -> assert.deep_equal(words.split '', {}))
end)
```

- `nvl.test` also has `pending`, `before_all`, `after_all`, `before_each`, `after_each`.
- `assert` has `ok`, `is_nil`, `equal`, `not_equal`, `deep_equal`, `not_deep_equal`,
  `contains`, `matches`, and `raises`. The value comes first, then the expected one.
- A spec requires everything it uses. `nvl test` sets no global.
- In Neovim, `require('nvl.test.neovim').Nvim.start()` starts a second Neovim that a
  spec drives with `run`, `input`, and `screen`. Call `stop()` at the end. `run` sends a
  function without its upvalues, so pass it what it needs: `nvl check` reports the others.

## Scripts

A script is a shell command under `scripts` in `nvelope.json`. `nvl run <script>`
runs it in the project folder and exits with its status:

```sh
nvl run                                       # list the scripts
nvl run test -- --filter 'setup'              # add arguments to the end of the command
nvl run test -- spec/config_spec.lua
nvl run tools/show.lua -- a b                 # a Lua file, where the project's code runs
nvl run --neovim 0.10.4 test                  # on another Neovim
nvl run --neovim 0.10.4,0.11.7,nightly test   # on each, then exit 1 if any failed
```

- In a script, `nvl` is the copy that runs the script, and `VIMRUNTIME` is the
  runtime of the script's Neovim.
- Join steps with `&&`. A script runs another script with `nvl run <script>`.
- Tools that a script calls must be on `PATH`. mise puts them there: use
  `mise exec -- nvl run <script>` when the shell does not activate mise.
- The Neovim versions that a project supports are in its `test:all` script.
- A project whose `nvelope.json` still has `tasks` needs that key renamed to
  `scripts`.

## Move a project from nvl 0.7 or older

1. Add `"libs": ["neovim"]` to `nvelope.json`. Without it, `nvl check` knows only
   LuaJIT, and reports `undefined-global` for `vim`.
2. Take `vim` out of the build scripts.
3. Install the new `nvl` as its README says. The old one cannot replace itself with it.

## When a command fails

| Message | Cause and fix |
| --- | --- |
| `not installed: <alias>; run \`nvl install\`` | A fresh clone. Run `nvl install`. |
| `older than the lock: <alias>; run \`nvl install\`` | A pull moved the dependency. Run `nvl install`. |
| `<path> has syntax that this host cannot load. ...` | The Neovim is older than the syntax. Add `--lower` to `nvl test`. |
| `<branch> is checked out in <folder>, and nvl publish writes that branch itself; ...` | Switch to the source branch first. |
| `there are releases, but no branch main; ...` | Add `"publish": { "line": "<branch that users install>" }` to `nvelope.json`. |
| `vendor/ does not match nvelope.json and its lock; ...` | Run `nvl install`, test, and publish again. |
| `... .vendor.nvl.types is now nvl.types` | A build script has the old name. Write `require('nvl.types')`. |
| `cannot find the module ...: add "embed" to \`virtual\` ...` | The project does not list this virtual module. Do what the message says. |
| `undefined-global: 'vim' ...` | `nvelope.json` does not say that the project runs in Neovim. Add `"libs": ["neovim"]`. |
| `undefined-global` for a global of another host | Describe it in a file of the project that opens with `---@meta`, or in a folder that `libs` names. |
| `unresolved-require` for an installed plugin | In a configuration of Neovim, add `"neovim-plugins"` to `libs`. In a plugin that others install, vendor the dependency, or use `pcall(require, 'name')`. |
| `more than one installed plugin has the module ...` | Remove the copy that Neovim does not load. |
| `<script> failed on Neovim <versions>` | Run one of them alone: `nvl run --neovim <version> <script>`. |
| `vendor/ holds files the lock does not record; ...` | Stray files, often from a merge. Run `nvl install` to delete them. |
| `nvelope.local.json overrides <alias>; ...` | A local override is in place. Run `nvl unlink <alias>` before you bundle. |
| `install --frozen: would rewrite ...` | A tracked file differs from the lock. Run `nvl install` locally and commit the result. |
| `<path> exists but is not in the lock; ...` | A hand-written file is in the way. Move it, or pass `--as <alias>`. |
| `<ref> is neither a tag nor a branch of <url>` | The ref does not exist on the remote. Check its name. |
| `nvelope.json: .<field>: expected ..., got ...` | A hand edit broke the manifest. Fix the field that the message names. |
| `the class name of a check must be a string literal` | Pass the class name as a string literal. |
| `unknown class or alias '<name>': run \`nvl build\` after adding a check` | Run `nvl build`, then commit the types module it rewrote. |
| `<name> is refined, but types.refine('<name>', ...) has not run` | Require the module that calls `refine` before the check runs. |
| `nvelope.json has merge conflicts; resolve them first` | Merge the manifest by hand. Then run `nvl install`, which also resolves a conflicted lock. |

## More

- `nvl --help`, and `nvl <command> --help`
- The reference, how-to guides, and explanations:
  https://github.com/jrop/nvelope.nvim/tree/main/docs
