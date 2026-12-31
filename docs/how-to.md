# How-to guides

These guides show how to do one task each, in the order that a plugin grows: start it,
write it, add dependencies, test it, and release it. They assume you know what you want to
do. If you are new to nvelope, start with the
[tutorial](../README.md#tutorial-from-an-empty-folder-to-a-release). For commands and
options, see the [reference](reference.md). For background, see the
[explanation](explanation.md).

The code here uses the [newest LuaJIT syntax](#use-the-newest-luajit-syntax), because nvelope
turns it into plain Lua for your users. Only the parts for your own Neovim config are in plain
Lua, because your Neovim runs those as they are.

| I want to...           | Guides |
| ---------------------- | ------ |
| Start                  | [Install nvelope](#install-nvelope) · [Start a new project](#start-a-new-project) · [Add nvelope to an existing plugin](#add-nvelope-to-an-existing-plugin) |
| Write code             | [Set up the editor](#show-findings-in-your-editor) · [Check and format](#check-and-format-a-project) · [Check your documentation](#check-the-examples-in-your-documentation) · [Use the newest LuaJIT syntax](#use-the-newest-luajit-syntax) |
| Use a library          | [Vendor it](#vendor-a-dependency) · [Update it](#update-dependencies) · [Try a change to it](#try-a-change-to-a-dependency-before-you-commit-it) |
| Test                   | [Test a project](#test-a-project) · [Run a specific Neovim](#run-a-specific-neovim-version) · [Run scripts](#run-the-commands-of-a-project) |
| Generate code          | [Write a build script](#generate-a-module-with-a-build-script) · [Check values at run time](#check-a-value-against-its-annotation) |
| Release                | [Publish a plugin](#publish-a-plugin-from-its-source-branch) · [Stamp a version](#stamp-build-metadata) |
| Ship one file          | [Bundle a plugin](#bundle-a-plugin) · [Build a command-line tool](#build-an-executable-bundle) · [Embed a file](#embed-a-file-in-the-bundle) |
| Do something else      | [Teach a coding agent](#teach-a-coding-agent-to-use-nvelope) · [Develop nvelope](#develop-nvelope) |

## Start

### Install nvelope

#### With one command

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

#### With mise

```sh
mise use -g github:jrop/nvelope.nvim
```

Or pin a version in `mise.toml`, as `nvl init` does. mise picks the file for your
platform, and verifies its checksum.

#### From a GitHub release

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

#### From a checkout

nvelope is a Rust program, so a checkout needs [Rust](https://rustup.rs) and a C
compiler:

```sh
git clone https://github.com/jrop/nvelope.nvim
cd nvelope.nvim
cargo build --release
./target/release/nvl --help
```

To work on nvelope itself, see [Develop nvelope](#develop-nvelope).

#### Move a project from nvl 0.7 or older

1. Add `"libs": ["neovim"]` to `nvelope.json`. Without it, `nvl check` knows only
   LuaJIT, and reports each `vim` as an unknown global. See
   [Libraries](reference.md#libraries).
2. Take `vim` out of the [build scripts](#generate-a-module-with-a-build-script), which
   now run without Neovim.

### Start a new project

Run `init` in an empty directory:

```sh
mkdir foo.nvim && cd foo.nvim
nvl init
mise install
nvl run ci
```

`init` names the project `foo`, and writes `lua/foo.lua` with a spec, a GitHub workflow, and
a `mise.toml` that pins the tools. The scripts in `nvelope.json` format, type-check,
and test the project, and `nvl run` lists them. To test against other Neovim
versions, edit the `test:all` script.

It also sets up [publishing](#publish-a-plugin-from-its-source-branch): you write on the branch
`src`, and releases go to `main`, or to the first branch that your repository or your git settings
name. On GitHub, push that branch before `src`, because the first one that you push becomes the
default, and plugin managers install the default.

In a repository that has commits, `init` changes no branch, and prints how to turn publishing on.
See [`init`](reference.md#init) for each case.

### Add nvelope to an existing plugin

A plugin needs only an `nvelope.json` in its root. An example is a plugin whose code is
under `lua/myplugin/`:

```json
{ "name": "myplugin", "libs": ["neovim"] }
```

`libs` says that the code runs in Neovim, so `nvl check` knows `vim`. Each command works
without the others, so add them one at a time:

1. Run `nvl check`. It is strict, so the first run on an old project can report a lot. See
   [Check and format a project](#check-and-format-a-project).
2. [Set up your editor](#show-findings-in-your-editor), to see the same findings while you
   write.
3. [Vendor a library](#vendor-a-dependency) that your users now have to install.
4. Write new specs for [`nvl test`](#test-a-project). It runs beside the test runner that
   you have.

## Write code

### Show findings in your editor

`nvl lsp` is a language server that shows what `nvl check` finds, the type of the
name under the cursor, and the parameters of a call. It also completes names, goes to
definitions, finds references, renames, and formats. It needs `nvl` on your `PATH`. With
Neovim 0.11 or newer, add this to your `init.lua`:

```lua check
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
definition. In insert mode, `<C-s>` shows the parameters of the call. `grr` lists each
use of the name under the cursor in the project, and `grn` renames it. `gra` offers the fixes
of the findings on the line, the same ones as `nvl check --fix`, and the type of a parameter that
has none. `gO` lists the
symbols of the file, and `:lua vim.lsp.buf.format()` formats it. `K` also
works on the types, the names, and the tags of an annotation.

The server also tells Neovim what each word is, and Neovim colors the code and the
annotations with it. You do not have to set this up. To change a color, set a highlight
group such as `@lsp.type.parameter.lua`.

To format each file when you save it:

```lua check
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

```lua check
vim.lsp.config('emmylua_ls', { filetypes = {} })
```

Neovim reads that file when `vim.o.exrc` is true and you allowed the file with
`:trust`.

See [`lsp`](reference.md#lsp).

### Check and format a project

```sh
nvl check          # report the findings
nvl check --fix    # first fix the ones that have only one right fix
nvl fmt            # format every Lua file
```

Each finding names its place, its severity, and its code:

```text
lua/myplugin/init.lua:10:33: error: need-check-nil: `names[1]` may be nil
```

The best fix proves to the check that the value is fine. For a value that may be nil, test it
or give a default, as in `names[1] ?? 'world'`. For a function, write its types with
`--- @param` and `--- @return`.

To turn off one finding, name its code above the line, and say why:

```lua
--- @diagnostic disable-next-line: need-check-nil the caller checks the list
const first = names[1]:upper()
```

The check reports such a comment when it no longer hides anything, so an old one cannot hide
a new mistake.

In CI, fail on every finding and on a file that is not formatted:

```sh
nvl fmt --check
nvl check --fail-on-warnings
```

Without `--fail-on-warnings`, only errors fail the check. See [`check`](reference.md#check)
for each rule, and [How the checker follows your code](explanation.md#how-the-checker-follows-your-code)
for the idea behind them.

### Change which findings fail the check

Give a code another level under `diagnostics` in `nvelope.json`:

```json
{
  "diagnostics": {
    "deprecated": "error",
    "missing-param-type": "off"
  }
}
```

A level is `"error"`, `"warning"`, or `"off"`. This helps when you start to check an existing
project:

1. Run `nvl check`, and look for the codes that report the most.
2. Turn those codes off, and fix what is left.
3. Remove one code from `diagnostics` at a time, and fix what it reports.

To let your editor complete the codes, add the [`$schema` line](reference.md#schema). `nvl init`
writes it for a new project. See [Levels](reference.md#levels).

### Check the examples in your documentation

`nvl check` reads the syntax of each `lua` block in your Markdown files. To check a block
against your code too, write `check` after `lua`:

````md
```lua check
const words = require 'myplugin.words'
print(words.split('a b')[1]:upper()) -- expect: need-check-nil
```
````

1. Write the block so that it stands alone. It can require the modules of your project, but it
   cannot use a name from another block.
2. When a line shows a mistake, name the finding in `-- expect: <code>`. The check then fails when
   that line has no such finding anymore, so your documentation cannot go out of date.
3. When a block is not whole Lua, such as `{ … }` alone, write `nocheck`.

GitHub shows the colors of Lua for all of them. See
[Lua in Markdown](reference.md#lua-in-markdown) for each rule.

### Use the newest LuaJIT syntax

The newest LuaJIT, which Neovim 0.13 has, reads more than Lua 5.1:

```lua
const width = opts?.window?.width ?? 80
for _, line in ipairs(lines) do
  if line == '' then continue end
  used += #line
end
return vim.tbl_map(line -> line:sub(1, width), lines)
```

An example of each part that you use most:

| In place of                                  | Write                |
| -------------------------------------------- | -------------------- |
| `local width = 80`, for a value that stays   | `const width = 80`   |
| `opts and opts.window and opts.window.width` | `opts?.window?.width` |
| `if width == nil then width = 80 end`        | `width ?? 80`        |
| `item and item.on_close and item.on_close()` | `item?.on_close?.()` |
| `function(line) return #line end`            | `line -> #line`      |
| `function() close() end`                     | `\|\| -> do close() end` |
| `used = used + #line`                        | `used += #line`      |
| `goto continue`, with a label                | `continue`           |

`??` is safer than `or`: a setting that is `false` stays `false`, and only nil gets the default.

`nvl check`, `nvl fmt`, and `nvl lsp` understand this syntax without a setting. Neovim 0.12 and older
do not, so your users need a version in plain Lua. One of these makes it:

- [`nvl publish`](#publish-a-plugin-from-its-source-branch) writes it to the branch that
  users install.
- [`nvl bundle`](#bundle-a-plugin) writes it to one file.
- [`nvl install`](#vendor-a-dependency) writes it to `vendor/`, when another project vendors
  yours.

Do not use the syntax when users install the branch that you write on, unless your plugin
needs Neovim 0.13.

To test on an older Neovim, run the specs on the plain version:

```sh
nvl test --neovim 0.10.4 --lower
```

See [LuaJIT syntax](reference.md#luajit-syntax) for the whole list, and for what each part
becomes.

## Use a library

### Vendor a dependency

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
const args = require 'myplugin.vendor.args'
```

Leave out the module to vendor a registry of every module in the dependency
instead; see [When to choose a registry](explanation.md#when-to-choose-a-registry).

`owner/repo` is shorthand for a GitHub repository. Any other host takes its git
URL, such as `https://codeberg.org/owner/dep.nvim@v1.0.0`. Pass `--as <alias>`
to choose a different file name, and `--force` to replace a file already in
`vendor/` that nvelope did not write. Commit `vendor/`, `nvelope.json`,
and `nvelope.lock.json` together. A project that uses `nvl publish` commits only the last
two; see [Publish a plugin from its source branch](#publish-a-plugin-from-its-source-branch).

### Vendor a tool that only development needs

Install it with `--dev`, so your own specs and scripts can use it, but nothing that you ship
holds it. An example is a library with helpers for specs:

```sh
nvl install --dev me/spec-helpers.nvim@v1.0.0 helpers
```

The file lands in `lua/<name>/vendor/helpers.lua` like any dependency, and the
manifest lists it under `dev_dependencies`. A test runner needs no dependency, because
[`nvl test`](#test-a-project) has one.

`nvl publish` and `nvl bundle` leave the file out of what you ship, and a project that
vendors yours leaves it out of its copy. git ignores it too, so after cloning
the project, run `nvl install` once to restore it. In CI, run
`nvl install --frozen`, which restores it and fails if any tracked file differs
from the lock. To make it a regular dependency, install it again without
`--dev`. See [Dev dependencies](reference.md#dev-dependencies).

### Vendor an untagged repository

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

### Vendor an unpublished plugin from the folder beside yours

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

### Try a change to a dependency before you commit it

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

### Update dependencies

List what has a newer stable tag or branch head, then move to it:

```sh
nvl outdated
nvl update          # every dependency
nvl update args     # one dependency
```

`update` rewrites the tags in `nvelope.json`, and branch commits in the
lock, so review the diff like any
other dependency bump. To drop a dependency, run `nvl remove args`.

## Test

### Test a project

Write the cases in files that end in `_spec.lua` under `spec/`:

```lua
-- spec/words_spec.lua
const Test = require 'nvl.test'
const describe, it, assert = Test.describe, Test.it, Test.assert

const words = require 'myplugin.words'

describe('words', || -> do
  it('splits a line', || -> assert.deep_equal(words.split 'a b', { 'a', 'b' }))
  it('finds no word in an empty line', || -> assert.deep_equal(words.split '', {}))
end)
```

Then run them:

```sh
nvl test                           # everything in spec/
nvl test spec/words_spec.lua       # one file
nvl test --filter 'splits'         # the cases with this text in their name
nvl test --neovim 0.13.0,nightly   # on other versions of Neovim
nvl test --neovim 0.10.4 --lower   # on one that is older than the syntax
```

`--lower` runs the specs on plain Lua, as [`nvl publish`](#publish-a-plugin-from-its-source-branch)
ships it. Neovim 0.12 and older need it, because they cannot load syntax such as `const` or `a ?? b`.

`nvl.test` needs no dependency: `nvl test` supplies it. A project with `neovim` in
`libs` runs its specs in Neovim, and any other project runs them in the LuaJIT inside
`nvl`. See [`test`](reference.md#test) for each assertion and option.

In Neovim, a spec can also drive a second editor, as a person would:

```lua
const Nvim = require('nvl.test.neovim').Nvim

it('types a word', || -> do
  const nv = Nvim.start { columns = 40, rows = 10 }
  nv:input 'ihello<Esc>'
  assert.contains(assert(nv:screen()[1]), 'hello')
  nv:stop()
end)
```

`nvl test` runs the [build scripts](#generate-a-module-with-a-build-script) first, so the specs
never see an old output.

To see which lines the specs never run, add `--coverage`:

```sh
nvl test --coverage
```

The report lists each file below `lua/` with the lines that it missed. Lines that run in a
Neovim that a spec starts count, too. To leave out code that the specs cannot run, put it
between two markers, and say why:

```lua check
-- Only Windows runs this.
-- luacov: disable
const drive_of = path -> path:match '^%a:'
-- luacov: enable
```

#### Move specs from test.nvim

`nvl init` 0.8.8 and older made projects whose specs run with test.nvim. To move one to `nvl test`:

1. In each spec, write `require 'nvl.test'` in place of `require 'foo.vendor.test'`.
2. In `nvelope.json`, make the `test` script `nvl test`.
3. Run `nvl remove test`.

### Run a specific Neovim version

Run it through nvl, which installs it first:

```sh
nvl nvim@0.10.4 --clean -c 'edit README.md'
```

To make it the `nvim` of the current shell, evaluate its exports:

```sh
eval "$(nvl nvim env 0.10.4)"
```

See [`nvim`](reference.md#nvim).

### Run the commands of a project

Put the commands that you type often under `scripts` in `nvelope.json`:

```json
{
  "name": "myplugin",
  "libs": ["neovim"],
  "scripts": {
    "lint": "nvl fmt --check && nvl check",
    "test": "nvl test",
    "test:all": "nvl run --neovim 0.10.4,0.11.7,nightly test",
    "ci": "nvl run lint && nvl run test:all"
  }
}
```

```sh
nvl run                              # list them
nvl run ci                           # run one
nvl run test -- --filter 'splits'    # pass more arguments to it
nvl run --neovim nightly test        # run it on another Neovim
nvl run tools/show.lua               # run a Lua file where your code runs
```

CI then needs only `nvl install --frozen` and `nvl run ci`. See
[`run`](reference.md#run).

## Generate code

### Generate a module with a build script

Write a script named after the module it makes, with `.build.lua` in place
of `.lua`. It returns the module's data as a table, or its source as a string:

```lua check
-- lua/myplugin/colors.build.lua
const colors = {}
for name, hex in pairs { red = 'ff0000', green = '00ff00', blue = '0000ff' } do
  colors[name] = tonumber(hex, 16)
end
return colors
```

1. Run `nvl build`. It writes `lua/myplugin/colors.lua`, which returns the
   table. Comments in the file make stylua leave it alone.
2. Require the module as usual: `require 'myplugin.colors'`.

`nvl publish` and `nvl bundle` also run the scripts first. In a bundle, each read such as
`colors.red` becomes a number.

The script runs in the LuaJIT inside `nvl`, in the project directory, so it
can require the project's modules and read its files. It can also use the newest
syntax, whatever Neovim you have. It has no `vim`.

Commit the output, so that a plain `git clone` has it. A project that uses
[`nvl publish`](#publish-a-plugin-from-its-source-branch) ignores it in git instead, because
each release holds it. In CI, run
`nvl build --check`, which fails when an output differs from what its script
returns. See [`build`](reference.md#build) for every rule.

### Check a value against its annotation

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

const types = require 'myplugin.types'

const M = {}

function M.setup(opts)
  const checked = types.check(opts, 'myplugin.Opts')
  return checked.mode ?? 'n'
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

Run `nvl build` again after you change an annotation or add a check.
`nvl test` runs it first, and [`nvl lsp`](#show-findings-in-your-editor) runs it on each save.
To have Neovim do that without the server, set `'exrc'`,
open the project, and `:trust` its `.nvim.lua`. That file also reloads the
rebuilt modules in the running session, and makes `:make` run `nvl check`.

A call with a bad value raises an error such as:

```text
lua/myplugin/init.lua:11: myplugin.Opts: .name: expected string, got 1
```

The name can be any type, such as `types.check(name, 'string')` or
`types.check(names, 'string[]?')`. `nvl build` fails when a check passes a name
that is not a literal string, or a type that it cannot check. See
[Types](reference.md#types) for the supported annotations.

### Replace casts with checks

A cast such as `raw --[[@as integer]]` hides a bug when it is wrong, because nothing
tests it. In a project with a types module, `nvl check` can turn casts into checks:

1. Add `"diagnostics": { "unchecked-cast": "warning" }` to `nvelope.json`.
2. Run `nvl check --fix`. It writes `types.check(raw, 'integer')` in place of that cast.
3. Run the tests, because a cast that was wrong now raises an error.
4. Read the findings that are left, such as casts to a class. Write a check where the
   value enters from outside, or a test that proves the type.

See [Unchecked casts](reference.md#unchecked-casts) for what the fix leaves alone.

### Check what a type cannot say

A type cannot say that a number is in a range or that a string is not empty.
Add that test with `types.refine`, in the module that defines the type:

```lua
--- @alias myplugin.Port integer

types.refine('myplugin.Port', n -> n >= 1 && n <= 65535, 'a port in 1..65535')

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

## Release

### Publish a plugin from its source branch

`nvl publish` keeps two kinds of branch apart. The branch `src` holds what you write, and
`main` holds what users install: plain Lua, with the dependencies and the generated files.

To move a plugin to this:

1. Start the source branch from the current one: `git switch -c src`.
2. Add `"publish": {}` to `nvelope.json`. Add `-- --lower` to the end of a `test:all`
   script from `nvl init`, so that it tests what users get. When users install from another branch than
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

### Stamp build metadata

Use the virtual module `<name>.vendor.nvl.build` to expose the build mode,
version, and commit. Add `"virtual": ["build"]` to `nvelope.json`, and run
`nvl install`, which writes the development implementation to
`lua/myplugin/vendor/nvl/build.lua`:

```lua
-- lua/myplugin/version.lua
const build = require 'myplugin.vendor.nvl.build'

return {
  mode = build.mode,
  version = build.version,
  commit = build.commit,
}
```

In the source tree, the module
reports `mode = 'development'`, `version = 'dev'`, and `commit = 'dev'`.

A release from `nvl publish` and a bundle report `mode = 'production'`. `nvl publish v0.3.0`
makes the version `0.3.0`, and the commit is that of the source. A bundle gets the version from
`git describe --tags --always --dirty` and the commit from the current HEAD.
The version drops a leading `v` before a digit, so tag `v0.2.0` reports
`0.2.0`. Outside a git checkout, it reports `version = '0.0.0'` and
`commit = 'unknown'`.

In a bundle, direct field reads become string literals before dead-code removal, so a
branch such as `if build.mode == 'production' then ... end` disappears from a
production bundle. See
[Virtual modules](reference.md#virtual-modules) for details.

## Ship one file

A plugin that people install from git needs [`nvl publish`](#publish-a-plugin-from-its-source-branch),
not a bundle. A bundle is for code that has to be one file, such as a command-line tool, or a
module that people copy.

### Bundle a plugin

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

### Bundle a library with several entry points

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

### Build an executable bundle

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

### Exclude tests and vendor files

Repeat `--exclude` for each path pattern you want to skip:

```sh
nvl bundle myplugin \
  --exclude '**/_test/**' \
  --exclude '**/vendor/**'
```

Patterns match both the path from the current directory and the path relative
to the source root, so `lua/vendor/**` and `vendor/**` select the same files.

### Set build-time values

Read a setting through a name that is safe when nothing defines it, and define
it when you build. `vim.g` suits this, because an unset key reads as `nil`:

```lua check
-- lua/myplugin/env.lua
return vim.g.myplugin_env ?? 'development'
```

```sh
nvl bundle myplugin --define 'vim.g.myplugin_env="production"'
```

The source keeps working unbundled, where the module returns `'development'`,
and in the bundle it returns `'production'`. A branch on a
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

### Embed a file in the bundle

Use the virtual module `<name>.vendor.nvl.embed` to read a file in development
and embed its contents in a production build. Add `"virtual": ["embed"]` to
`nvelope.json`, and run `nvl install`, which writes the development
implementation to `lua/myplugin/vendor/nvl/embed.lua`:

```lua
-- lua/myplugin/queries.lua
const embed = require 'myplugin.vendor.nvl.embed'

return {
  highlights = embed.text 'queries/highlights.scm',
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

A release from `nvl publish` needs no embedding. It holds the project's files, so
`embed.text` reads them from disk there, as it does in the source.

## Work with agents, and on nvelope

### Teach a coding agent to use nvelope

Save the skill that `nvl` carries in your agent's skill folder. For Claude
Code:

```sh
mkdir -p ~/.claude/skills/nvelope
nvl skill > ~/.claude/skills/nvelope/SKILL.md
```

Run the command again after `nvl self-update`, so the skill matches the new
release. See [`skill`](reference.md#skill).

### Develop nvelope

You need Rust, Neovim, PUC Lua 5.1, a C compiler, `make`, and `git`. `mise.toml` lists all of
these. `mise install` installs the first three. The others are system packages, which
`mise bootstrap packages apply` installs with apt or pacman. It also installs the packages that
your own mise config lists, so look at them first with `--dry-run`. On another system, use its
own package manager.

Without `lua5.1` on `PATH`, the tests that run compiled output in Lua 5.1 pass without a check.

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

### Release nvelope

Only a maintainer can publish a release, because it is public. Push a `v*` tag:

```sh
git tag v0.1.0
git push origin v0.1.0
```

CI then makes the release in three steps:

1. It creates the release as a draft, which only maintainers see, and adds `install.sh` and
   `nvelope.schema.json`.
2. It runs the `ci` script, and builds and tests `nvl` on each platform. Each platform adds
   its file and the checksum of it to the draft when its tests pass. Each file reports the
   version of the tag.
3. When all of that passed, it compares each file with its checksum, and publishes the draft.

A run that fails leaves the draft. When the cause was not the code, such as a job that
timed out, choose "Re-run failed jobs" on GitHub: only those platforms build again, and the
draft is then published. When the code is wrong, delete the draft, fix the problem, and push
a new tag.

You can publish the draft yourself before every platform has finished. The other platforms
still add their files. Until a platform has added its file, the install command and
`nvl self-update` do not work there.
