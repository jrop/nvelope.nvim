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

## Fold lua-parser.nvim into nvelope

The source transforms run on Neovim's Lua tree-sitter parser. lua-parser.nvim
is a pure Lua parser with exact token preservation, line spans, and an AST that
supports scope-aware analysis. Moving the passes to lua-parser would remove the
tree-sitter Lua parser requirement and let passes track local declarations and
shadowing precisely instead of through coarse queries.

The current virtual module pass is one example of the difference: it recognises
a local alias in a simple declaration, while a scope-aware walk could follow
parameter shadowing and reassignment. New passes should stay isolated under
`lua/nvelope/transform/` and avoid depending on tree-sitter node details so the
migration is mechanical.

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

This needs a scope-aware pass, so it is a good follow-up after the lua-parser
migration above.

## Trace virtual module

A future `<name>.vendor.nvl.trace` would instrument source execution. In
development, `trace.span(name, fn)` could run `fn` and record timing and logs.
In production bundles and installed dependencies, the transform would remove
trace calls or replace them with line-preserving `do end` blocks. Source
locations would help diagnostics, so the pass should wait for the lua-parser
migration.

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
