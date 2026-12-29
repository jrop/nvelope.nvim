# nvelope

**Everything between an empty folder and a released Neovim plugin, in one program.**

You write the plugin, and `nvl` does the rest. In one file, you get:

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
nvl install jrop/args.nvim args    # vendor a library, pinned in a lock file
nvl check                          # catch the nil before your users do
nvl lsp                            # get the same checker, live in your editor
nvl test --neovim 0.10.4,nightly   # run the specs on several Neovim versions
nvl publish v0.1.0                 # commit what users get to a branch of its own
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

```lua
--- @param node f.Node
local function detach(node) node.next = nil end

--- @param node f.Node
--- @return string?
function M.follow(node)
  if not node.next then return nil end
  print(node.next.name) -- fine: the line above tested it
  detach(node)
  return node.next.name -- error: `node.next` may be nil
end
```

The checker reads `detach`, sees that it clears `node.next`, and reports the last
line. You add no annotation for this, and no cast.

It reads the types of Neovim from the `nvim` on your `PATH`, so it reports a
function that this version does not have.

A type can also check a value at run time, such as the options that a user gives
to `setup`. The annotation is the only definition that you write. See
[Check a value against its annotation](docs/how-to.md#check-a-value-against-its-annotation).

### A language server that agrees with your CI

`nvl lsp` puts that checker in your editor. Both are one program, so the editor
and CI report the same findings. The server gives you:

- **Findings** for the whole project after each save, also in the files that you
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

```lua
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

```lua
function M.fit(words, opts)
  const width = opts?.window?.width ?? 80
  local used = 0
  return vim.tbl_filter(|word| -> do
    used += #word
    return used <= width
  end, words)
end
```

The checker, the formatter, and the language server all understand this syntax.
`nvl publish` then writes the same function in Lua 5.1, which every Neovim build
loads, to the branch that your users install. Your source branch also stays free
of vendored and generated files. `nvl test --lower` runs the specs on the code that your users get. See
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

1. Create a project on a branch named `src`:

   ```sh
   mkdir hello.nvim && cd hello.nvim
   git init -b src
   mkdir lua spec
   echo '{ "name": "hello", "libs": ["neovim"], "publish": {} }' > nvelope.json
   ```

2. Vendor a library that parses arguments:

   ```sh
   nvl install jrop/args.nvim args
   ```

   ```text
   installed args into lua/hello/vendor/args.lua
   ```

3. Write the plugin in `lua/hello.lua`:

   ```lua
   local args = require 'hello.vendor.args'

   local M = {}

   --- @param argv string[]
   --- @return string
   function M.greet(argv)
     local parsed = args.parse({ ['--loud'] = 'boolean' }, argv)
     local names = parsed._ --[[@as string[] ]]
     local greeting = 'hello, ' .. names[1]
     return parsed['--loud'] and greeting:upper() or greeting
   end

   return M
   ```

4. Check it:

   ```sh
   nvl check
   ```

   ```text
   lua/hello.lua:10:33: error: need-check-nil: `names[1]` may be nil
   1 error, 0 warnings in 1 file
   ```

   The check is right: `greet {}` has no name to greet, so it would crash.

5. Change line 10 to give a default. `nvl check` then reports 0 errors.

   ```lua
     local greeting = 'hello, ' .. (names[1] or 'world')
   ```

6. Write a spec in `spec/hello_spec.lua`:

   ```lua
   local Test = require 'nvl.test'
   local describe, it, assert = Test.describe, Test.it, Test.assert

   local hello = require 'hello'

   describe('greet', function()
     it('greets by name', function() assert.equal(hello.greet { 'ada' }, 'hello, ada') end)
     it('greets the world', function() assert.equal(hello.greet { '--loud' }, 'HELLO, WORLD') end)
   end)
   ```

7. Run it:

   ```sh
   nvl test
   ```

   ```text
   spec/hello_spec.lua
     ✓ greet greets by name
     ✓ greet greets the world

   2 passed, 0 failed, 0 pending in 0.03s
   ```

   To run it on an older Neovim too, use `nvl test --neovim 0.10.4`. `nvl`
   downloads that version first.

8. Commit the source, and publish a release:

   ```sh
   git add .
   git commit -m 'First version'
   nvl publish v0.1.0 --yes
   ```

   ```text
     line     main (new)
     source   69ab352
     changes  5 files
   published v0.1.0 on main in this repository, as b5c65f9
   send it with: git push origin main v0.1.0 src/v0.1.0
   ```

9. Compare the two branches:

   ```sh
   git ls-tree -r --name-only src
   git ls-tree -r --name-only main
   ```

   `src` has your four files. `main` has no spec, and it has args.nvim under
   `lua/hello/vendor/`. A plugin manager installs `main`, and has nothing else to
   resolve.

That is a whole plugin: a dependency, a type check, a spec, and a release.

For your next plugin, `nvl init` writes the project for you, with a GitHub
workflow. See [Start a new project](docs/how-to.md#start-a-new-project).

## Documentation

| I want to...                                               | Read                                                                             |
| ---------------------------------------------------------- | -------------------------------------------------------------------------------- |
| Do a specific task                                         | [How-to guides](docs/how-to.md)                                                  |
| Look up a command, an option, or a setting                 | [Reference](docs/reference.md)                                                   |
| Understand why nvelope vendors, links, and publishes as it does | [Explanation](docs/explanation.md)                                          |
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
