# TODO

## Deduplicate shared dependencies across bundles

A vendored dependency can itself be a bundle with its own dependencies already linked
in, so a module that two bundles share is emitted once per bundle. An example of
this is a command that vendors args.nvim and guard.nvim:

1. The command loads args.nvim as `mytool.vendor.args`.
2. A guard.nvim release that is a bundle links its own copy of args.nvim.
3. So the bundle of the command carries two copies of the same parser, and each
   copy keeps its own module cache.

The duplication is harmless today, because neither copy holds state that the
other must see. Deduplicating would require nvelope to recognize that two
inlined modules are the same source at the same version, and to link both
module ids to one function. Any design must keep each bundle loadable on its
own, because a vendored file is placed and required independently.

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
locations would help diagnostics, and the parser records them.

## Fold `vim.fn.has` calls in a bundle (to consider)

A plugin that declares its minimum Neovim version could have a bundle
replace `vim.fn.has('nvim-0.10')` with `true` when the minimum is 0.10 or
later. Dead-code removal would then drop the fallback branch. This is not
decided: the user wants to weigh it before nvelope commits to it.

## Infer types from schemas, as zod does (to consider)

A type checker of our own could infer a value's type from the schema that
parses it. An example of this is a guard.nvim object:

1. `g.object { name = g.string(), age = g.integer():optional() }` is a table of
   guards.
2. The checker solves one field at a time, so `name` is `string` and `age` is
   `integer?`.
3. So the parsed value is `{ name: string, age: integer? }`, with no class
   written by hand.

This needs ordinary generics plus one feature, which is to solve a mapped type
in reverse:

```lua
---@generic S
---@param spec { [K in keyof S]: guard.Guard<S[K]> }
---@return guard.Guard<S>
```

`emmylua_check` 0.25.1 parses this form but does not solve it, so an editor that
runs emmylua would report false errors on such calls.

For now, `types.check(value, 'myplugin.User')` stays the way to give an unknown
value a type. Schemas would add two things: 1. output that differs from the
input, such as a string parsed into a date, and 2. schemas built at runtime from
smaller ones.

## Compare what `nvl check` says about real plugins

A change to the checker could show which findings it adds and removes in plugins that nobody wrote
for `nvl`. The sibling plugins do not show this, because their code already pleases the checker. An
example is a check of three plugins on 2026-12-30:

1. `nvl` said that code in mini.surround never runs, although it runs each time.
2. So it checked nothing below that code, and hid real findings.
3. No sibling plugin had this problem. In mini.surround it was easy to see.

The plan is to pin a few plugins, such as oil.nvim, flash.nvim, and mini.surround, each at a commit,
and to record the findings of each one. A change to the checker then gives a difference to read.
The record is not a list of right answers: some findings in it can be wrong.

What is still open:

- **Where the plugins come from.** A download makes the tests need a network, and a copy in this
  repository brings the licenses of others with it.
- **Which Neovim.** The findings depend on its version, so the record needs one that is pinned.
- **Whether a difference fails CI**, or a script only prints it.

## Read `any` as `unknown` (to consider)

A project could ask `nvl check` for no unchecked `any` at all. This is not decided:
the user wants to think about it more before nvelope commits to it.

The current rules miss some values. `explicit-any` reports an `any` that somebody
wrote, and `implicit-any` reports a variable that ended up as `any`. An example of
what both miss is a function that returns `vim.fn.readdir(dir)` as a `string[]`.
No variable holds that `any`, so nothing reports it. The fields of a bare `table` were the
largest gap, and they are `unknown` since 2027-01-01.

What the discussion settled:

- The mode is opt-in and off by default. A project that does not ask for it sees no
  change.
- It is an option and not a diagnostic, because it changes types, and so also what
  hover shows. A level under `diagnostics` changes only what is reported.
- When it is on, the checker reads each `any` as `unknown`. Code then has to narrow
  or cast the value before it uses it, and `need-check-unknown` reports the rest.
- Casts stay allowed. `unchecked-cast` is the separate rule about them.

A trial on 2026-12-29 needed about 10 changed lines. `Pool::new` put `unknown` in the
place of `any`, and the fallback after a reported error stayed a real `any`, so that
one mistake does not give many findings. With the option off, all 392 checker tests
passed. With it on, 60 failed, and nobody has looked at each one. The 13 projects got
537 new findings, 317 of them under `lua/`.

What is still open:

- **The name.** The user suggested `"compiler_options": { "any-is-unknown": true }`.
  The other proposal is `"check": { "any_is_unknown": true }`, because `nvl check`
  reads it and the manifest writes its keys with underscores.
- **Callbacks.** `fun(...: any)` usually means any function, but `fun(...: unknown)`
  rejects a function that takes an `integer`. Keeping `any` in the parameters of a
  function type avoids that, and leaves a small hole.
- **Variables with a type.** `--- @type string[]` above a variable is today's fix for
  an `any`, also for a value from FFI. With the option it is an error, so such a value
  needs a test or a cast, and `unchecked-cast` can then report the cast.
- **Library types.** Better types for functions such as `vim.fn.mode()`, `select()`
  and `assert()` would remove findings that are not the project's fault. That helps
  every project, with or without the option.

## A typed `match` (to consider)

A project could pick code by the tag of a union, with `nvl check` proving that each case
is covered. This is not decided: the user wants to think about it more before nvelope
commits to it.

```lua
match(shape, { circle = c -> c.radius, square = q -> q.side })
match(shape, { circle = c -> c.radius, _ = other -> #other.kind })
match(event, { open = o -> #o.path, close = c -> c.code }, 'type')
```

The tag is the field `kind`, unless the last argument names another one. `_` takes every
kind without an arm. The call gives the union of what the arms return.

What `match` adds is an expression, not more safety. An `if` chain that misses a kind is
already found, by `missing-return` or by a last call that takes `never`. Each call of
`match` also makes a table and often closures, and a `return` in an arm leaves only that
arm.

What the discussion settled:

- It is a plain Lua function with a plain annotation. It needs no code generator and no
  intrinsic:

  ```lua
  --- @generic T, R
  --- @param value T
  --- @param arms { [K in T['kind']]: fun(v: T & { kind: K }): R }
  --- @return R
  ```

- Its body needs casts, because the checker cannot link the arm to the value. A built-in
  module, such as `nvl.match`, would keep them in one place.
- Several kinds share an arm through a shared function, as in
  `{ square = sided, tri = sided }`. This stays exhaustive, but `sided` needs a `@param`.
- `_` gets the whole union, as in Rust. To give it only the kinds that are left would need
  a new type feature.

A trial on 2026-12-29 changed about 90 lines of the checker, and all the calls above got
the right types and findings. These are the general rules that it needed:

1. `{ [K in Keys]: V }` has a field for each literal in `Keys`. Today only `keyof` works, and
   anything else becomes a table with string keys.
2. The keys of a mapped type can come from an earlier argument, such as `T['kind']`.
3. `Shape & { kind: 'circle' }` is only the members of `Shape` that have that tag.
4. Each function in a table adds to the result `R`. Today the first one fixes it.
5. `{ [F]: K }` has a named field once `F` is a literal. Only the tag name needs this.
6. An overload does not fit a table that lacks a field it requires. Only `_` needs this.

With rules 1 to 5, all checker tests passed and the findings in the 13 projects stayed the
same. Rule 6 also left the projects alone, but broke the test
`a_float_needs_its_size_and_its_position`.

What is still open:

- **Whether it is worth it.** The sibling plugins had few chains of `elseif` on a tag.
- **A false error.** In the trial, a call with a value and arms keyed by `keyof M` was
  reported although it was right.
- **Rule 6.** It needs a form that keeps the finding of that test.
- **A misspelled tag name.** It is an error, but the message does not name the mistake.
- **Editors.** Nobody has tested whether LuaLS or emmylua can solve the annotation.

## Remember which values belong together after a join (to consider)

`nvl check` could remember that a branch gave two variables their values together, so a test of one
would also say something about the other. An example of this is a function that takes
`k: string|integer`:

```lua
local index, key
if k == 'a' then
  key, index = 'a', 1
else
  key = k
end
if index then print(key:upper()) end
```

1. Only the first branch gives `index` a value, and there `key` is `'a'`.
2. After the `if`, the check joins each variable on its own, so `key` is `string|integer`.
3. So `if index then` says nothing about `key`, and `nvl check` reports that `key` may be an integer.

The code is correct, so the report is a false error. `range.nvim` has this pattern in
`lua/range.lua`. This is not decided: the pattern is rare, and the check must have limits to what it
tries to find out. For now, a test of `key` itself, such as `type(key) == 'string'`, is the way to
write it.
