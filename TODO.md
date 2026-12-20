# TODO

## Deduplicate shared dependencies across bundles

A vendored dependency is a bundle with its own dependencies already linked in,
so a module that two bundles share is emitted once per bundle. An example of
this is args.nvim in nvelope's own release:

1. nvelope vendors args.nvim as `nvelope.vendor.args`.
2. nvelope also vendors guard, whose bundle links its own copy of
   args.nvim as `guard._vendor.args`.
3. So the release executable carries two copies of the same parser, and each
   copy keeps its own module cache.

The duplication is harmless today, because neither copy holds state that the
other must see. Deduplicating would require nvelope to recognize that two
inlined modules are the same source at the same version, and to link both
module ids to one function. Any design must keep each bundle loadable on its
own, because a vendored file is placed and required independently.

## Scope-aware virtual module pass

The transforms now run on nvelope.parser, which has scope analysis
(`parser.scope`). The virtual module pass still recognises only a local alias
in a simple declaration. A scope-aware walk could follow parameter shadowing
and reassignment instead.

## Hot reload virtual module

`hot.nvim` is a natural virtual module for nvelope, and its PoC should be folded
into nvelope rather than shipped as a separate runtime dependency. The module id
would be `<name>.vendor.nvl.hot`.

The development implementation would absorb hot.nvim's slots and loader. A
module would use `local hot = require '<name>.vendor.nvl.hot'`,
`hot.module(...)` would return its table, and `hot.class(tbl, name)` would
return the class table with live method slots. In development and dev bundles
this implementation would provide stable forwarders and reload behavior.

The build and install transforms would evaluate the calls ahead of time. In a
production bundle or installed dependency, `hot.module(...)` becomes a plain
table and `hot.class(tbl, name)` becomes a no-op, leaving ordinary functions
and dropping the hot implementation entirely. A development bundle could
instead generate slot wrappers for the modules it contains.

This needs a scope-aware pass, such as the one above.

## Trace virtual module

A future `<name>.vendor.nvl.trace` would instrument source execution. In
development, `trace.span(name, fn)` could run `fn` and record timing and logs.
In production bundles and installed dependencies, the transform would remove
trace calls or replace them with line-preserving `do end` blocks. Source
locations would help diagnostics, and nvelope.parser records them.

## Drop modules that nothing requires

Dead-code removal deletes a `require` that can never run, but the module it
named is still emitted. An example of this is a development-only helper:

1. `if __DEV__ then require('myplugin.devtools').start() end` is the only use
   of `myplugin.devtools`.
2. With `--define '__DEV__=false'`, the branch and its `require` are removed.
3. So `myplugin.devtools` is emitted but can never load.

Dropping such a module would require finding every module reachable from the
entry through linked requires. A registry bundle has no entry, and a computed
`require(name)` can reach any module, so either case would keep every module.

## Fold `vim.fn.has` calls in a bundle (to consider)

A plugin that declares its minimum Neovim version could have a bundle
replace `vim.fn.has('nvim-0.10')` with `true` when the minimum is 0.10 or
later. Dead-code removal would then drop the fallback branch. This is not
decided: the user wants to weigh it before nvelope commits to it.
