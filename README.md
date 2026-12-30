<div align="center">

<img src="assets/logo.svg" alt="" width="180">

# nvelope

**Type-check, lint, format, test, bundle, and publish Neovim plugins with one tool.**

**Neovim first. LuaJIT only.**

</div>

> [!NOTE]
>
> The following notice was 100% written by me (a human):
>
> **AI-disclosure**: This project has been one of the few recent projects where
> I haven't written a single line of code. Honestly, I'm not sure how to feel
> about that. I've hand written a LOT of code in my day, and loved every second
> of it. I'm not a bad programmer. I'm not the best, but I know what I'm doing,
> and being in this place feels eerie.
>
> I'm honestly of two minds about the times we are all finding ourselves living
> in. I'm mourning the loss of an era I came to love, and also more excited
> than I've been in a long while about the magnitude of projects that I'm able
> to work on _in my spare time_.
>
> All in the same breath I feel saddened that I am not in touch with the code
> of this repo, and simultaneously excited that, after over ten years of
> dreaming of working on a compiler-project (starting and fizzling out several
> times), that this is in reach for me.
>
> I'm gradually worrying myself less and less with the code that frontier
> models produce. That goes for the code here. However, I am as concerned as I
> ever have been about the overall architecture of a project, and great care
> has been put into the **system**-design of this code.

You write LuaJIT, and `nvl` does the rest. It serves Neovim plugins first and LuaJIT
programs in general. In one tool, you get:

- **A dependency manager.** Every library is locked, and lives under your plugin's own name.
- **A flow-based type checker and linter.** It follows each value through every branch,
  assignment, and call, and speaks up when a nil can slip through.
- **A language server.** It is the same checker, live in your editor.
- **A code formatter.** One style, no settings, no debates.
- **A test runner.** It has coverage built in, and runs on any Neovim from 0.10 to nightly.
- **A compiler for the newest LuaJIT syntax.** Write `?.`, `??`, `const`, `continue`, `+=`,
  ternaries, and short functions. Ship plain Lua that Neovim 0.10 loads.
- **A release tool.** One command makes a branch that every plugin manager can install.

There is also a Neovim version manager, a script runner, a code generator, and a bundler.

```sh
nvl install jrop/args.nvim args            # vendor a library, pinned in a lock file
nvl check                                  # catch the nil before your users do
nvl lsp                                    # get the same checker, live in your editor
nvl test --neovim 0.10.4,nightly --lower   # test what users get, on several Neovim versions
nvl publish v0.1.0                         # commit what users get to a branch of its own
```

`nvl` runs on Linux, macOS, and Windows. What you ship is plain Lua, so
your users install your plugin and nothing else. They never need to know that
`nvl` exists.

[Install](#install) · [Tutorial](#tutorial-from-an-empty-folder-to-a-release) ·
[How-to guides](docs/how-to.md) · [Reference](docs/reference.md) ·
[Explanation](docs/explanation.md)

## What it does

| Task                | Command                    | What you get                                                        |
| ------------------- | -------------------------- | ------------------------------------------------------------------- |
| Start a plugin      | `nvl init`                 | A module, a passing spec, scripts, and a GitHub workflow            |
| Manage dependencies | `nvl install`, `update`    | Libraries under your plugin's own name, pinned to a commit          |
| Check types         | `nvl check`                | A strict, flow-based check of your LuaCATS types                    |
| Write code          | `nvl lsp`                  | A language server with the same checker inside                      |
| Format              | `nvl fmt`                  | One fixed style, with no settings                                   |
| Test                | `nvl test`                 | A spec runner with coverage, and a second Neovim that specs can drive |
| Try Neovim versions | `nvl nvim`                 | Any exact release or nightly, with a verified checksum              |
| Run your scripts    | `nvl run`                  | The commands in `nvelope.json`, on one Neovim version or several    |
| Generate code       | `nvl build`                | Lua modules from scripts, such as run-time checks of your types     |
| Release             | `nvl publish`              | A branch of plain Lua, with the dependencies in it                  |
| Ship a single file  | `nvl bundle`               | A plugin or a command-line tool in one Lua file                     |

Each command works without the others. An example is a plugin that already has a
test runner: it can use only `nvl install` and `nvl check`.

### Dependencies without version conflicts

Your plugin carries its own copy of each library, under its own name. An example
is a plugin named `hello` that uses args.nvim:

1. `nvl install jrop/args.nvim args` copies the library into
   `lua/hello/vendor/`, and pins its commit in `nvelope.lock.json`.
2. Your code loads it with `require 'hello.vendor.args'`.
3. So another plugin can use another version of args.nvim, and both work.

Any git repository with Lua code can be a dependency. nvelope works beside
vim.pack, which installs one copy of each library for the user. See
[How vendoring fits with vim.pack](docs/explanation.md#how-vendoring-fits-with-vimpack).

### A checker that does not take your word for it

`nvl check` is flow-based: it follows your code in the order that it runs, and
knows what each value can be at each line. So a test for nil counts only as long
as it stays true. An example is a call that undoes the test:

```lua check
--- @class f.Node
--- @field name string
--- @field next? f.Node

const M = {}

--- @param node f.Node
const detach = node -> do node.next = nil end

--- @param node f.Node
--- @return string?
function M.follow(node)
  if !node.next then return nil end
  print(node.next.name) -- fine: the line above tested it
  detach(node)
  return node.next.name -- expect: need-check-nil (`detach` cleared it)
end
```

The checker reads `detach`, sees that it clears `node.next`, and reports the last
line. You add no annotation for this, and no cast. The fix is one character:
`node.next?.name` is nil when no node comes next.

It reads the types of Neovim from the `nvim` on your `PATH`, so it reports a
function that this version does not have.

A type can also check a value at run time, such as the options that a user gives
to `setup`. The annotation is the only definition that you write. See
[Check a value against its annotation](docs/how-to.md#check-a-value-against-its-annotation).

`nvl check` reads your documentation too. Start a block in Markdown with ` ```lua check `, and it
is checked against your code. The block above is one: `-- expect:` names the finding that has to
be there, so CI fails when this README is wrong. See
[Check the examples in your documentation](docs/how-to.md#check-the-examples-in-your-documentation).

### A language server that agrees with your CI

`nvl lsp` puts that checker in your editor. Both are one program, so the editor
and CI report the same findings in your Lua files. The server gives you:

- **Findings** for the whole project while you type, also in the files that you
  did not open.
- **Hover** that follows your code. An example is `box.name`, a `string?` that
  becomes a `string` inside `if box.name then`.
- **Completion** that knows what is missing. In a table of options, it first
  offers the fields that you have not set yet. In a `require`, it offers the
  modules that the file can load.
- **Rename** across every file, with the annotations that use the name. It
  refuses a new name that is already taken.
- **The rest of what you expect:** go to definition, signature help, formatting,
  document symbols, and highlights.
- **Correct colors** for `?.`, `??`, and `const`, also when your editor does not
  know that syntax yet.

In Neovim 0.11 or newer, this is the whole setup:

```lua check
vim.lsp.config('nvl', {
  cmd = { 'nvl', 'lsp' },
  filetypes = { 'lua' },
  root_markers = { 'nvelope.json' },
  workspace_required = true,
})
vim.lsp.enable 'nvl'
```

See [Show findings in your editor](docs/how-to.md#show-findings-in-your-editor)
for format on save, automatic completion, and use beside another Lua server.

### Tomorrow's syntax for you, plain Lua for your users

LuaJIT has new syntax, but Neovim 0.12 and older cannot load it. With `nvl`, you
can use it now:

```lua check
const M = {}

--- @param words string[]
--- @param opts? { window?: { width?: integer } }
--- @return string[]
function M.fit(words, opts)
  const width = opts?.window?.width ?? 80
  local used = 0
  return vim.tbl_filter(|word| -> do
    used += #word
    return used <= width
  end, words)
end
```

In that one function:

- `opts?.window?.width ?? 80` reads a setting that any level can leave out. In Lua 5.1,
  it is `opts and opts.window and opts.window.width or 80`.
- `const` promises that `width` never changes, and `local` now means that a value does.
- `|word| -> do … end` is a function without the word `function`. For one value,
  `word -> #word` is the whole function.
- `used += #word` names the variable once.

There is more, such as `continue`, `a ? b : c`, `&&`, and `!=`. See
[LuaJIT syntax](docs/reference.md#luajit-syntax) for all of it.

The checker, the formatter, and the language server all understand this syntax.
`nvl publish` then writes the same function in Lua 5.1, which every Neovim build
loads, to the branch that your users install. Your source branch also stays free
of vendored and generated files. `nvl test --lower` runs the specs on the code that
your users get. See
[Publish a plugin from its source branch](docs/how-to.md#publish-a-plugin-from-its-source-branch).

### At home outside Neovim, too

nvelope also works for a plain LuaJIT project. Neovim is a library that a project
names in `nvelope.json`, as `"libs": ["neovim"]`. Without it, the check knows
only LuaJIT, and the specs run in the LuaJIT inside `nvl`. See
[Libraries](docs/reference.md#libraries).

## Install

This line puts the latest release at `~/.local/bin/nvl`. On Windows, run it in the
shell that comes with Git.

```sh
curl -fsSL https://github.com/jrop/nvelope.nvim/releases/latest/download/install.sh | sh
```

`nvl self-update` later replaces it with the newest release.

To pin a version for each project instead, use [mise](https://mise.jdx.dev):

```sh
mise use github:jrop/nvelope.nvim
```

For the other ways, and for a project from nvl 0.7 or older, see
[Install nvelope](docs/how-to.md#install-nvelope).

`nvl` runs on x64 and arm64. Some commands need another tool:

- `git`, to vendor a dependency and to publish.
- `nvim` on `PATH`, to check or test a project that runs in Neovim.

What `nvl` writes loads in Neovim 0.10 or newer.

## Tutorial: from an empty folder to a release

In this tutorial, we make a small plugin with one dependency, find a bug in it,
and release it. Everything stays on your computer.

1. Start the project:

   ```sh
   mkdir hello.nvim && cd hello.nvim
   nvl init
   ```

   `nvl init` writes a module, a spec, and the settings of the tools. It also puts you
   on the branch `src`, where you write. Your releases go to `main`, or to the default
   branch that your git settings name.

2. Run the spec:

   ```sh
   nvl test
   ```

   ```text
   spec/hello_spec.lua
     ✓ hello says hello

   1 passed, 0 failed, 0 pending in 0.03s
   ```

3. Vendor a library that parses arguments:

   ```sh
   nvl install jrop/args.nvim args
   ```

   ```text
   installed args into lua/hello/vendor/args.lua
   ```

4. Replace `lua/hello.lua` with a greeting that uses it:

   ```lua
   const args = require 'hello.vendor.args'

   const M = {}

   --- @param argv string[]
   --- @return string
   function M.greet(argv)
     const parsed = args.parse({ ['--loud'] = 'boolean' }, argv)
     const names = parsed._ --[[@as string[] ]]
     const mark = parsed['--loud'] ? '!' : ''
     return 'hello, ' .. names[1] .. mark
   end

   return M
   ```

   This is the newest LuaJIT syntax. A `const` never changes, and `a ? b : c` picks one of
   two values.

5. Replace `spec/hello_spec.lua` with two cases for it:

   ```lua
   const Test = require 'nvl.test'
   const describe, it, assert = Test.describe, Test.it, Test.assert

   const hello = require 'hello'

   describe('greet', || -> do
     it('greets by name', || -> assert.equal(hello.greet { 'ada' }, 'hello, ada'))
     it('greets the world', || -> assert.equal(hello.greet { '--loud' }, 'hello, world!'))
   end)
   ```

6. Check the types:

   ```sh
   nvl check
   ```

   ```text
   lua/hello.lua:11:23: error: need-check-nil: `names[1]` may be nil
   1 error, 0 warnings in 2 files
   ```

   The check is right: `greet {}` has no name to greet, so it would crash.

7. Change line 11 to give a default with `??`:

   ```lua
     return 'hello, ' .. (names[1] ?? 'world') .. mark
   ```

   `nvl check` now reports 0 errors. Run the specs on the plain Lua that your users get:

   ```sh
   nvl test --lower
   ```

   Both cases pass, on any Neovim from 0.10. To see that for yourself, use
   `nvl test --lower --neovim 0.10.4`. `nvl` downloads that version first.

8. Commit the source, and make a release:

   ```sh
   git add .
   git commit -m 'First version'
   nvl publish v0.1.0 --yes
   ```

   ```text
     line     main (new)
     source   69ab352
     changes  6 files
   published v0.1.0 on main in this repository, as b5c65f9
   send it with: git push origin main v0.1.0 src/v0.1.0
   ```

9. Look at what your users get:

   ```sh
   git ls-tree -r --name-only main
   ```

   The branch has your module, and args.nvim under `lua/hello/vendor/`. It has no spec and
   no settings of your editor or your CI. A plugin manager installs this branch, and has
   nothing else to resolve.

That is a whole plugin: a dependency, a type check, a spec, and a release. You wrote `const`
and `??`, and Neovim 0.10 runs it. `git show main:lua/hello.lua` shows how.

When you put it on GitHub, push `main` before `src`. The first branch that you push becomes the
default one, and plugin managers install that. To add nvelope to a plugin that you already have,
see [Add nvelope to an existing plugin](docs/how-to.md#add-nvelope-to-an-existing-plugin).

## Documentation

| I want to...                                               | Read                                                                             |
| ---------------------------------------------------------- | -------------------------------------------------------------------------------- |
| Do a specific task                                         | [How-to guides](docs/how-to.md)                                                  |
| Look up a command, an option, or a setting                 | [Reference](docs/reference.md)                                                   |
| Understand how the checker follows code, and why nvelope vendors and publishes as it does | [Explanation](docs/explanation.md)                                          |
| Compare nvelope with lua_ls and EmmyLua                     | [Comparison](docs/comparison.md)                                                 |
| Ship a plugin or a command-line tool as one file           | [Bundle a plugin](docs/how-to.md#bundle-a-plugin)                                |
| Teach a coding agent to use `nvl`                          | [Teach a coding agent to use nvelope](docs/how-to.md#teach-a-coding-agent-to-use-nvelope) |
| Work on nvelope itself                                     | [Develop nvelope](docs/how-to.md#develop-nvelope)                                |

## License

MIT License

Copyright (c) 2026 Jonathan Apodaca

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
