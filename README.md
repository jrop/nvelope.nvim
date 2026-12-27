# nvelope

A package manager and bundler for Neovim plugin developers.

Neovim's package managers serve the people who install plugins. nvelope serves
the people who write them: it manages a plugin's own dependencies and builds
the plugin, as Cargo does for a Rust crate. An example is a plugin that
validates its configuration with guard.nvim:

1. `nvl install jrop/guard.nvim guard` copies guard into
   `lua/<your-plugin>/vendor/`, and pins its commit in `nvelope.lock.json`.
2. Your code loads it as `require '<your-plugin>.vendor.guard'`, so your users
   install only your plugin, and another plugin's copy of guard cannot replace
   yours.
3. `nvl bundle` links your plugin's modules into one Lua file when you want to
   ship a single file, and the types stay visible to LuaLS and EmmyLua.

`nvl init` starts a plugin with this set up: a spec that runs under a vendored
test runner, a GitHub workflow, scripts in `nvelope.json`, and the tools pinned
in `mise.toml`.

nvelope works alongside vim.pack: vim.pack installs one copy of each library
for the user, and nvelope lets a plugin's author ship the exact version they
tested. See
[How vendoring fits with vim.pack](docs/explanation.md#how-vendoring-fits-with-vimpack).

The bundler resolves `require 'literal'` calls at build time, so the generated
file calls bundled module functions directly. Calls it cannot resolve stay
ordinary host `require` calls. The generated file returns the module you name,
as `require` would, or a registry of lazy loaders when you name none.

Nvelope also supplies virtual modules, which a project turns on in
`nvelope.json`. `embed` reads a file from disk during development and embeds its
contents in a production bundle. `build` reports development or production
metadata, version, and commit. A build script can write a module that checks a
value against a LuaCATS class at runtime. See [Stamp build metadata](docs/how-to.md#stamp-build-metadata),
[Embed a file in the bundle](docs/how-to.md#embed-a-file-in-the-bundle), and
[Check a value against its annotation](docs/how-to.md#check-a-value-against-its-annotation).

`nvl build` runs each build script, a `<module>.build.lua` file, and writes
the Lua source or data it returns to `<module>.lua`. A bundle folds each read
of such data into a literal. See
[Generate a module with a build script](docs/how-to.md#generate-a-module-with-a-build-script).

`nvl publish v0.3.0` commits what your users get to its own branch: plain Lua that every
Neovim loads, with the vendored and generated files in it. So your source branch holds only
what you write, and can use LuaJIT's newest syntax. See
[Publish a plugin from its source branch](docs/how-to.md#publish-a-plugin-from-its-source-branch).

`nvl nvim` installs exact Neovim releases and nightly, each checked against
its published sha256, and runs them. See
[Run a specific Neovim version](docs/how-to.md#run-a-specific-neovim-version).

`nvl test` runs the project's specs, each file in a process of its own. They run in
Neovim for a Neovim plugin, and in the LuaJIT inside `nvl` for a plain LuaJIT
project. `--coverage` reports the lines that no spec ran. See
[Test a project](docs/how-to.md#test-a-project).

`nvl run` runs the project's own commands, which are under `scripts` in
`nvelope.json`, or a Lua file. An example is `nvl run --neovim 0.10.4,nightly ci`,
which runs the `ci` script on two Neovim versions. See
[`run`](docs/reference.md#run).

`nvl skill` prints a SKILL.md that teaches a coding agent to use nvelope. See
[Teach a coding agent to use nvelope](docs/how-to.md#teach-a-coding-agent-to-use-nvelope).

## Requirements

`nvl` is one program for Linux, macOS, and Windows, on x64 and arm64. It needs
nothing else to run, and these tools for some commands:

- `git`, to vendor a dependency
- `nvim` on `PATH`, to check a project that runs in Neovim: `nvl check` reads the
  types of that version

The bundles, vendored files, and type checks that `nvl` writes are plain Lua 5.1.
They load in any build of Neovim 0.10 or newer, and need no Neovim. Only the checks
that decode JSON use the decoder of Neovim.

## Install

This line puts the latest release at `~/.local/bin/nvl`:

```sh
curl -fsSL https://github.com/jrop/nvelope.nvim/releases/latest/download/install.sh | sh
```

`nvl self-update` later replaces it with the newest release. A copy of nvl 0.7 or
older cannot replace itself with a newer one, so run the line above once.

To pin a version per project instead, use [mise](https://mise.jdx.dev), which
downloads the release, verifies its checksum, and puts `nvl` on `PATH`:

```sh
mise use github:jrop/nvelope.nvim
```

For the other ways, see [Install nvelope](docs/how-to.md#install-nvelope).

Once it is installed, start a plugin in an empty directory with `nvl init`
(see [Start a new project](docs/how-to.md#start-a-new-project)), or vendor a
library into an existing one (see
[Vendor a dependency](docs/how-to.md#vendor-a-dependency)).

## Tutorial: build your first bundle

In this tutorial, we will create a small plugin, bundle it, and load the
generated file. We will use the `nvl` command from `PATH`.

1. Create a scratch plugin:

   ```sh
   mkdir -p demo-plugin/lua/demo
   cd demo-plugin

   cat > lua/demo/init.lua <<'EOF'
   local util = require 'demo.util'
   return { greet = util.greet }
   EOF

   cat > lua/demo/util.lua <<'EOF'
   local M = {}

   function M.greet(name)
     return 'hello, ' .. name
   end

   return M
   EOF
   ```

2. Bundle the entry module:

   ```sh
   nvl bundle demo
   ```

   The output should look like:

   ```text
   bundled 2 modules into dist/demo.lua (returns demo)
   ```

3. Load the generated file in Neovim:

   ```sh
   nvim --clean --headless \
     +'lua print(dofile("dist/demo.lua").greet("world"))' \
     +'qa!'
   ```

   Neovim prints:

   ```text
   hello, world
   ```

4. Open `dist/demo.lua`. Notice that the `require` in `demo/init.lua` became a
   direct call to the bundled `demo.util` module, and that the file contains one
   function per module. For why that shape preserves types and what stays
   dynamic, see
   [How static linking works](docs/explanation.md#how-static-linking-works).

   The generated file returns `demo`'s value, just as `require 'demo'` would
   for the source tree, so it is a drop-in replacement for `lua/demo/`.

We have built a bundle from two modules and loaded it without installing the
plugin.

For a library with several entry points, run `nvl bundle` with no
module to get a registry of every module instead; see
[Bundle a library with several entry points](docs/how-to.md#bundle-a-library-with-several-entry-points).
For a command-line tool, pass `--bin` to make the file executable. See
[Build an executable bundle](docs/how-to.md#build-an-executable-bundle).

## Documentation

| I want to...                                                        | Read                               |
| ------------------------------------------------------------------- | ---------------------------------- |
| Start a plugin, vendor and update dependencies, or bundle a plugin  | [How-to guides](docs/how-to.md)    |
| Look up commands, options, the manifest and lock, or module ids     | [Reference](docs/reference.md)     |
| Embed files, stamp metadata, or learn about virtual modules         | [How-to guides](docs/how-to.md) and [Reference](docs/reference.md#virtual-modules) |
| Understand why plugins vendor, static linking, and type propagation | [Explanation](docs/explanation.md) |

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
