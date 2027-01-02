# Reference

Each command and its options, the files of a project, the syntax and the types that nvelope
reads, and the exact form of what it writes. To do a task, see the [how-to guides](how-to.md).

| Look up             | Sections |
| ------------------- | -------- |
| Start a project     | [`init`](#init) |
| Check and write     | [`check`](#check) · [`lsp`](#lsp) · [`fmt`](#fmt) |
| Dependencies        | [`install`](#install) · [`remove`](#remove) · [`link`](#link) · [`unlink`](#unlink) · [`update`](#update) · [`outdated`](#outdated) · [`ls`](#ls) |
| Test and run        | [`test`](#test) · [`run`](#run) · [`nvim`](#nvim) |
| Build and release   | [`build`](#build) · [`publish`](#publish) · [`bundle`](#bundle) |
| `nvl` itself        | [`skill`](#skill) · [`self-update`](#self-update) |
| Files of a project  | [`nvelope.json`](#manifest-nvelopejson) · [`nvelope.lock.json`](#lock-file-nvelopelockjson) · [`nvelope.local.json`](#local-overrides-nvelopelocaljson) · [Vendored files](#vendored-files) |
| Language and types  | [LuaJIT syntax](#luajit-syntax) · [Libraries](#libraries) · [Types that a check at run time supports](#types) |
| Modules             | [Built-in modules](#built-in-modules) · [Virtual modules](#virtual-modules) · [Module ids](#module-ids) |
| Bundles             | [Generated bundle](#generated-bundle) · [What stops a bundle](#validation) |

## CLI

```text
Usage: nvl <command> [options]

Commands:
  init         Scaffold a project in the current directory
  build        Run the build scripts (*.build.lua)
  bundle       Bundle a source tree into one Lua file
  publish      Commit what users get, as plain Lua, on another branch
  install      Vendor a dependency, or sync lua/<name>/vendor/
  remove       Delete a vendored dependency
  link         Override a dependency in nvelope.local.json
  unlink       Remove an override from nvelope.local.json
  update       Move dependencies to newer tags or branch heads
  outdated     List dependencies that update would move
  ls           Print the tree of vendored dependencies
  fmt          Format the project's own Lua
  check        Check the types and the style of the project's own Lua
  test         Run the project's specs
  lsp          Show what check finds in an editor
  nvim         Install and run Neovim releases
  run          Run a script from nvelope.json or a Lua file, or list the scripts
  skill        Print a SKILL.md that teaches coding agents to use nvl
  self-update  Replace this nvl with the latest release

Options:
  -C <dir>       Run as if started in <dir>
  -V, --version  Print the nvelope and Neovim versions
  -h, --help     Print help

Run `nvl <command> --help` for a command's options.
```

Every action is a subcommand, so the first word after `nvl` must name
one. An example is `nvl myplugin`: `myplugin` is not a command, so the
CLI exits with `unknown command: myplugin`.

`nvl --version` and `nvl -V` print the nvelope version and
the version of the `nvim` on `PATH`, whose types [`check`](#check) reads, for example:

```text
nvelope 0.1.0 (Neovim 0.12.6)
```

The command exits with status 0 on success and status 1 on failure. Errors are
written to stderr. `--help` prints usage and exits successfully.

### `init`

```text
Usage: nvl init [<name>]
```

`init` scaffolds a project in the current directory. The project name is
`<name>` when given, and otherwise the directory's basename without a trailing
`.nvim` or a leading `nvim-`: `foo.nvim/` and `nvim-foo/` both become `foo`.

It writes these files:

| File                           | Contents                                                     |
| ------------------------------ | ------------------------------------------------------------ |
| `nvelope.json`                 | The address of its [schema](#schema), the name, `"libs": ["neovim"]`, the `publish` settings, and the scripts described below. |
| `lua/<name>.lua`               | A module with one function.                                  |
| `spec/<name>_spec.lua`         | One case for that function, for [`nvl test`](#test).         |
| `mise.toml`                    | The tools described below.                                   |
| `.emmyrc.json`                 | The type checker's settings.                                 |
| `.luarc.json`                  | lua-language-server settings: read the files git ignores, except `dist/`. |
| `.gitignore`                   | Ignores for `dist/` and `nvelope.local.json`.                |
| `.github/workflows/ci.yaml`    | A GitHub Actions job that installs the tools, runs `nvl install --frozen`, and runs `ci`. |

`init` also chooses the branches, so that [`nvl publish`](#publish) works from the start. You
write on the branch `src`, and users install another one, the line. It finds the line in git:

| The folder                         | What `init` does                                          | The line |
| ---------------------------------- | --------------------------------------------------------- | -------- |
| is in no repository                | Runs `git init`, starts on `src`, and turns `publish` on. | The setting `init.defaultBranch` of git, or else `main`. |
| is a repository without commits    | Moves to `src`, and turns `publish` on. Staged files stay staged. | The branch that it was on. |
| is a repository with commits       | Changes no branch, leaves `publish` off, and prints the steps that turn it on. | The default branch of `origin`, or else the current branch. |
| is inside a bigger repository      | Nothing. The branches belong to that repository.          | |

When the branch is `src` already, the line is `main`. Without git, `init` leaves this out.

`publish` stays off in a repository with commits, because people may install its branch today. With
`publish` on, git ignores `vendor/`, so their next update would miss those files.

`mise.toml` pins Neovim and the `nvelope` that ran `init`
(`"github:jrop/nvelope.nvim" = "<version>"`). `nvelope.json` defines these
scripts, which [`nvl run`](#run) runs:

| Script             | Runs                                                              |
| ------------------ | ----------------------------------------------------------------- |
| `fmt`, `fmt:check` | `nvl fmt`, and `nvl fmt --check`                                  |
| `lint`             | [`nvl check`](#check)                                             |
| `test`             | [`nvl test`](#test)                                               |
| `test:all`         | `test` on 0.10.4, 0.11.7, 0.12.6, 0.13.0, and nightly             |
| `test:coverage`    | `test` with line coverage                                         |
| `ci`               | `fmt:check`, `lint`, `test:all`                                   |

With `publish` on, `test:all` adds [`--lower`](#test), so each version runs the plain Lua that
users install.

`.emmyrc.json` loads Neovim's runtime as a type library through
`$VIMRUNTIME`. Neovim sets that variable for the language server it starts,
so the types work there without any setup.
Another editor gets the types only when `VIMRUNTIME` is set before it starts,
for example with `eval "$(nvl nvim env 0.12.6)"`.

`init` fails, and writes nothing, when `nvelope.json` already exists. Any
other file that already exists is kept as it is, and the output names it, for
example `kept .gitignore`.

Only a release knows its version. So `init` with an `nvl` that you built from a
checkout warns that the version in `mise.toml` is not a release.

### `check`

`check` checks every Lua file of the project in the current directory, and
[the Lua blocks in its Markdown files](#lua-in-markdown), except
the files under `lua/<name>/vendor/`, hidden folders,
[the folders that tools fill](#folders-that-tools-fill), and git
submodules. Those belong to dependencies, builds, and tools. It checks the types
against the LuaCATS annotations of the project, of its `vendor/`, and of the
[libraries](#libraries) that it runs in, such as Neovim. It takes no types from the
other folders. To use those of a submodule, name its folder under `libs`. It also
checks how the code is written. The `lint` script that [`init`](#init) writes runs it.

`--fix` also [fixes](#fixes) the findings that need no judgment.

The findings are about the outputs of the [build scripts](#build) on disk. So `check` runs the
scripts, and warns on stderr about each output that differs, as in
`nvl: warning: lua/myplugin/types.lua is stale: run nvl build`. With `--fix`, it writes the
outputs instead.

A value has to fit the place that gets it. The code says which place it is:

| Code | Place |
| ---- | ----- |
| `assign-type-mismatch` | A variable or a field that gets the value. |
| `param-type-mismatch`  | A parameter that gets the argument. |
| `return-type-mismatch` | The declared result of the function. |

`missing-parameter` and `redundant-parameter` report a call with too few or too many arguments,
`call-non-callable` a call of a value that is not a function, `missing-fields` a table that lacks
fields which its type needs, and `missing-return` a function that can end without its result.

The type rules are stricter than those of `emmylua_check`:

- A value that may be nil needs a test before use (`need-check-nil`). This includes list items and
  table values, such as `list[1]`. `for i = 1, #list`, a loop with `ipairs`, `pairs`, or
  `next`, and a test of `#list` count as tests. A test of the length proves `list[i]` only when `i`
  is also above 0, as in `if i > 0 and i <= #list`, because `list[0]` and `list[-1]` are nil. The
  same is true for `s:byte(i)`, which gives nil past the ends of the string: write
  `assert(s:byte(i))` where the code makes sure of it.
- A test of one result says something about another only when the annotation
  does. With `--- @return string? path` and `--- @return string? err`, `err` may
  still be nil when `path` is nil. To say that a function gives one or the other,
  write `--- @return_overload string` and `--- @return_overload nil, string`. The
  same is true for a callback such as `fun(err: string?, data: string?)`: test
  `data` itself, because at the end of a stream both are nil. To say that a
  callback gets one or the other, [list its calls](#callbacks-with-several-calls).
- A call can undo a test. After `if node.next then rename(node) end`, the
  checker reads what `rename` assigns, and forgets `node.next` only when
  `rename` may change it. A call to a function that it cannot read, such as a
  callback, undoes the tests of all fields. Calls to `vim.*` undo none. This is
  also true inside a condition: in `if node.next and rename(node) then`, the call
  comes after the test. A write to `node[key]` undoes the tests of the fields that
  `key` can name. A write to a field also undoes the tests of that field in another variable that
  may hold the same table.
- A parameter needs a type (`missing-param-type`). A function that is passed to
  a call gets its types from that call, and a local function that is only ever
  called gets them from its calls. When other code can call the function, the checker still
  reports the parameter, and finds its type from the body. After `n - 1`, `n` is a `number`, and
  after `n == 'auto'` it can be that text too. This type counts only when the body has no
  error with it. If it has one, the parameter is `any`. The finding names the type, and an editor
  offers to write it as a `--- @param` line.
- A value of type `unknown` needs a test before use (`need-check-unknown`), see
  [Values of type `unknown`](#values-of-type-unknown).
  `vim.json.decode` gives such a value, although Neovim's own annotation says
  `any`. So does a loop over the fields of an object, as in `for name, value in pairs(opts)`,
  because the object can have fields that its class does not declare. A class with a
  `@field [string]` gives their type. So does a Vim variable without a declared type, such as
  `vim.g.my_option`, because any code can set it. To declare one, write
  `--- @class vim.g` and `--- @field my_option? string` in a file of the project.
- The result of `vim.tbl_extend` and `vim.tbl_deep_extend` has the fields of the
  tables that it merges, when their types say which fields they have. An example is
  `vim.tbl_extend('force', { size = 1 }, opts)`: when `opts.size` is a `string?`,
  the new `size` is an `integer|string`. When a type does not say that, the
  checker knows less about the result.
- `table.sort` without a function needs items that Lua can compare with each other,
  such as only numbers or only strings.
- A table with a declared type does not go to a place that may put other values in
  it. A `string[]` is no `(string|integer)[]`, because code that holds the wider
  list may add an integer. This is so for an argument, an assignment, a field of a
  constructor, a `return`, and the arguments of a class, such as `Queue<string>` for
  `Queue<string|integer>`. Three things are allowed:
  - A table without a declared type. After `local names = { 'a' }`, the list goes to a
    `(string|integer)[]`, and `names` has that type from there on.
  - A function whose body only reads the table, or that passes the check with your
    table's own type for its parameter. The functions of Lua and Neovim only read,
    except those that change a list, such as `table.insert`.
  - A place that is `Readonly`. When only a function's type is known, as for a
    callback, the checker expects it to write all that its parameter allows. If it only
    reads the list, write `Readonly`, or the exact type.
- The body of a function has to pass for each `@overload`. After
  `--- @overload fun()`, each parameter can be nil in the body. Each `return` has to give
  all the values of one `@return_overload`.
- A write to a union has to fit each table that it can be, so `shape.kind = 'square'` is
  an error for a `{ kind: 'circle', radius: number }|{ kind: 'square', side: number }`. A
  write with a key such as `'width'|'height'` has to fit both fields.
- A list can be shorter than what a call needs. In `shout(...)` and `shout(unpack(names))`,
  each parameter gets a value or nil. The items of a tuple, such as `[string, string]`, are
  certain.
- The `...` of a local function without annotations holds what its calls in the file pass, as
  each of its parameters does. For a function that others call, write the types, as in
  `--- @param ... string`, or `A...` to pass on whatever a call gives. A function that only passes
  its `...` on, as in `function M.show(...) return show(...) end`, needs no types: it takes the
  parameters of `show`.
- A constructor may have a field that its class lacks only when a child class has it.
- `Readonly<T>` is a table that nothing may write through that name, such as
  `fun(list: Readonly<(string|integer)[]>)`. That callback accepts a `string[]`,
  because it cannot add an integer to it. A write is an error (`readonly`), and
  so is a call that can change the table, or that keeps it under a type without
  `Readonly`. The tables inside are read-only too: an item of a
  `Readonly<string[][]>` is a `Readonly<string[]>`. A `vim.deepcopy` of it can be
  written. To see whether a function of the project changes the table, the checker
  runs its body with that parameter as `Readonly`. It does not read the bodies of
  vendored functions, so it does not report what they do to such a table.
- A cast has to say more or less about the same value. `--[[@as string]]` on a
  `string|integer` is fine, and `--[[@as string|boolean]]` is an error
  (`cast-type-mismatch`). The same is true for `--- @cast name string`. A cast to the type that the value already has is a
  warning (`redundant-cast`). Two table types are the same when all their fields are, whichever
  comment wrote them. A cast to a wider type, such as from `string` to `string|integer`, is not
  redundant, because later code then sees the wider type. A `--- @cast` is about the next code, also
  when other comments stand between them. A cast to `any` always fits, but `explicit-any` warns about it. Nothing tests a cast when the code runs, and
  [`unchecked-cast`](#unchecked-casts) finds those that the code does not prove.
- The values of a constant `string.format` format have to fit its conversions,
  such as a number for `%d`. A conversion that Lua does not know is
  `invalid-format`.

`Readonly` is nvelope's own, so emmylua reports it as an unknown type. Declare
it once in a project to make the editor read it as the type inside it:

```lua check
--- @alias Readonly<T> T
```

A test of a tag narrows a union to the members with that tag, whatever the name
of the field. An example is a list of shapes:

```lua check
--- @alias Shape { kind: 'circle', radius: number }|{ kind: 'square', side: number }

--- @param shape Shape
--- @return number
const width = shape -> shape.kind == 'circle' ? shape.radius * 2 : shape.side
```

#### Callbacks with several calls

A union of function types with the same returns is one function that has to take
each of those calls. An example is a callback that gets an error or a result:

```lua check
--- @param path string
--- @param cb fun(err: string)|fun(err: nil, text: string)
const read = |path, cb| -> do
  const file, problem = io.open(path)
  if !file then return cb(problem) end
  cb(nil, file:read '*a')
end

read('notes.txt', |err, text| -> do
  if err then return print(err) end
  print(#text)
end)
```

A test of `err` says what `text` is, and a test of `text` says what `err` is.
Three things are errors: a call that is not in the list, such as `cb(nil)`, a
callback that takes only some of the calls, such as one whose parameter is
`err: string`, and a use of `text` without a test. A callback may pass both
values on, as in `cb(err, text)`, to a function that takes the same calls.

A class that has `@overload` lines and no fields means the same:

```lua
--- @class myplugin.ReadCallback
--- @overload fun(err: string)
--- @overload fun(err: nil, text: string)
```

In a union, functions with different returns stay alternatives: the value is one
of them.

#### Tables and fields

Any key of a map can be missing, so each read of a `table<K, V>` needs a test for nil. This
is also true when the keys have names, as in `table<'left'|'right', string>`. For a table
that has them all, write `{ left: string, right: string }` or a class: its constructor needs
each field, and its values need no test.

A table without an annotation has the fields that its own file gives it. A field
that another file adds is known only in that other file, so declare it where the
table is made. An example is a module with `M.on_done = nil --- @type fun()?`, which
a spec then sets.

A field that has an annotation where it is first assigned keeps that type. This
applies to a function with `@param` too, and in every file. An example is a spec
that replaces a function of a module: the replacement must fit the annotation, its
parameters get their types from it, and other calls keep the annotated type:

```lua
--- @param items string[]
--- @param on_choice fun(item?: string)
function M.pick(items, on_choice) on_choice(items[1]) end

-- In a spec:
menu.pick = |items, on_choice| -> on_choice(items[2])
menu.pick = 3 -- assign-type-mismatch
```

A table of a library, such as `vim.o`, has only the fields that the library declares. A
write to another field, such as `vim.o.shiftwith = 2`, is an `inject-field` error.

A misspelled field is an error in a table that goes directly to a place with a declared type,
and in a variable that code uses only once, to pass its new table on:

```lua check
const options = { relative = 'editor', width = 9, height = 1, row = 0, col = 0, titel = 'x' }
vim.api.nvim_open_win(0, false, options) -- expect: inject-field (no field `titel`)
```

`_G` holds each global that Lua, Neovim, and the libraries declare. A new global has the type
that the file itself gives it, such as `_G.count = 1`. A global that only another file sets is
`unknown`, so test or cast it before you use it.

A global that nothing declares, such as one of another plugin, is `undefined-global`. A file
declares a global when it gives it a value outside every function, as `function fib() end` does.
An assignment inside a function does not, because it is often a forgotten `local`. A test
through `_G` proves that it is there, and nothing is known about its type:

```lua check
if _G.MiniInput ~= nil then
  print(MiniInput.get) -- expect: need-check-unknown (nothing says what `MiniInput` is)
end
```

#### Values that come later

A type without nil says that each read gives a value. So a variable that is declared
without a value needs one on each path before code reads it:

```lua check
const is_open = vim.o.wrap
local icon --- @type string
if is_open then icon = '-' end
print(icon) -- expect: use-before-assign
```

Assign the variable on the other path too, or write `string?`. A function can read a
variable that gets its value later. It is an error when no code assigns the variable, and
when a call runs the function before the variable has a value. That is also so for a callback
that the call runs at once.

The same is true for an object. A constructor can set the fields after `setmetatable`, but
each required field needs a value before the constructor returns the object:

```lua check
--- @class myplugin.Window
--- @field buf integer
--- @field title string
const Window = {}
Window.__index = Window

--- @param title? string
--- @return myplugin.Window
function Window.new(title)
  const self = setmetatable({}, Window)
  self.buf = vim.api.nvim_create_buf(false, true)
  if title then self.title = title end
  return self -- expect: missing-fields (it needs `title`)
end
```

A method that sets the fields counts too, such as `self:reset()` before the `return`. A
method that reads a field without a value yet is an error where the constructor calls it. So is
a call that gives the unfinished table to a function that reads the field. An
object that does not go into a new variable first, as in `return setmetatable({}, Window)`,
needs all its fields in the table.

The table of the class itself, `Window` here, has no constructor. It has a declared field only
after code gives it one, so `print(Window.title)` is an error in this example. A field that
code always reads through the class, such as a default, belongs in its table:
`const Window = { width = 80 }`.

#### Child classes

An object of a child class can go wherever its parent can. So each field that both declare
has to fit the type of the parent, and a method has to take each argument that the method of
the parent takes:

```lua check
--- @class myplugin.Shape
const Shape = {}
Shape.__index = Shape
function Shape:draw() end

--- @class myplugin.Circle: myplugin.Shape
const Circle = setmetatable({}, { __index = Shape })
Circle.__index = Circle
--- @param color string
function Circle:draw(color) print(color) end -- expect: override-type-mismatch
```

An optional parameter, `color? string`, is correct here. A function without `self`, such as
`Circle.new`, belongs to one class, so it can differ.

A plain table can stand for an object only when it has the methods of the class too. So
`draw { color = 'red' }` is an error for a class with methods, and `setmetatable` makes the
object.

The annotation alone gives an object no methods. An object finds only what the `__index` of its
class leads to, so without `Circle.__index = Circle`, or without the `setmetatable` that leads
to `Shape`, `setmetatable({}, Circle)` is an error. The class also has to define each
`@operator` that it declares, such as `__add`, and a class table that code calls needs a
`__call`. Each of them has to return what the class says.

#### What a function proves

A call proves what the body of the function tested. An example is a function that raises an
error, and one that returns a boolean:

```lua check
--- @param value string?
local function must(value) assert(value, 'missing') end

--- @param value unknown
const is_text = value -> type(value) == 'string'

--- @param name string?
--- @param size string|integer
return function(name, size)
  must(name)
  print(#name)
  if is_text(size) then return #size end
  return size + 1
end
```

1. `must(name)` returns only when `name` is not nil, so `#name` is fine after it.
2. A true result of `is_text(size)` proves that `size` is a string. A false one proves that it
   is not, so `size + 1` is fine at the end.
3. When `value` is `unknown`, a false result leaves each other kind of value. See
   [Values of type `unknown`](#values-of-type-unknown).

A function also proves what it tested about the variables around it, and about their fields:

```lua check
local state = {} --- @type { buffer: integer? }
local function is_open() return state.buffer ~= nil end

--- @param buffer integer?
return function(buffer)
  state.buffer = buffer
  if not is_open() then return nil end
  return state.buffer + 1
end
```

The caller has to see the same variable. That is so when it calls the function by the name of the
local variable that always holds it, or when the variable is outside every function and loop of
the file.

The check finds a proof only for a function of the project that is not a method, does not call
itself, and does not assign to the parameter that it tests.

#### What a comparison proves

- **The value of a condition.** After `is_text == false`, everything holds that a false `is_text`
  proves. The same is true for `is_text ~= true`, and for `find(name) == nil`.
- **An equal value.** After `a == b`, what a later test proves about `a` also holds for `b`. So
  `type(a) == type(b) and type(a) == 'string'` proves that both are strings.
- **A chain.** In `if name?.:lower() == 'y' then`, `name` is not nil, because a nil `name` makes
  the whole chain nil.
- **A length.** `n > 0` after `local n = #list` proves that `list[1]` exists, until code removes an
  item, puts nil in the list, or calls a function that nothing describes.

`--- @return_cast value T` says the same by hand, for a function that the check cannot read. When
the function returns true, the argument for `value` is a `T`, which can be a type parameter:

```lua check
--- @generic T
--- @param value unknown
--- @param class T
--- @return boolean
--- @return_cast value T
--- @diagnostic disable-next-line: unchecked-cast
return |value, class| -> getmetatable(value) == class
```

The tag replaces what the body proves. When the body shows another type, the tag is an error
(`cast-type-mismatch`). When the body shows less, [`unchecked-cast`](#unchecked-casts) finds it,
and the comment of the example turns that rule off.

#### Functions that suspend

A function suspends when it can call `coroutine.yield` before it returns. An
example is a function that calls `vim.async.sleep`. Other code runs during that
time, so after the call `nvl check` forgets what it knew about fields, and about
variables that another function assigns:

```lua check
--- @param box { name?: string }
return function(box)
  if !box.name then return end
  vim.async.sleep(10)
  print(#box.name) -- expect: need-check-nil
end
```

It also forgets them after a function whose purpose is to run other code, such as
`coroutine.resume`, `vim.wait`, or `vim.api.nvim_exec_autocmds`. Most other
functions of Neovim can trigger an autocommand too, and the check assumes that
they change nothing.

Four tags say what a function does when the check cannot see it:

| Tag               | Meaning                                                             |
| ----------------- | ------------------------------------------------------------------- |
| `@runs_code`      | The function runs other code, so a call forgets the same facts.     |
| `@shares_name <param>` | The argument names something for the whole session (`shared-name`). |
| `@writes <param>` | The function changes that table, so its type has to fit exactly.    |
| `@intrinsic <name>` | The function does the same as a function that the check knows.    |

An example is a function that triggers an autocommand with a plain `vim.api` call:

```lua
--- @runs_code
function M.close(win) vim.api.nvim_win_close(win, true) end
```

`@writes target or list` names two parameters: the function changes the first one
that the call gives. `@intrinsic` is for a function that does the work of one that the check
knows. After `if !M.is_empty(names)` with the function below, `names[1]` is not nil:

```lua
--- @intrinsic is_empty
function M.is_empty(list) return next(list) == nil end
```

A function that wraps `assert` needs no tag, because
[its body proves the same](#what-a-function-proves). The most useful names are `assert`, `is_empty` (a false result means that the list
has a first item), `append` (as `table.insert`), `append_all` (as
`vim.list_extend`), `deep_copy`, `shallow_copy`, `merge` (as `vim.tbl_extend`),
`deep_merge` (as `vim.tbl_deep_extend`) and `sort` (as `table.sort`). Any other name
is an error (`unknown-intrinsic`).

A class with the same name as a global table adds fields to it. A plugin that
calls a function that Vim script defines declares it that way:

```lua
--- @class vim.fn
--- @field MyFunction fun(name: string): integer
--- @field ['my#auto#load'] fun(): string
```

Without that, `vim.fn.MyFunction()` is an `undefined-field` error, the same as a
misspelled name.

In your own code, the check follows the calls to find which functions suspend. A
library's function suspends when its annotation has `--- @async` or `async fun()`.
A callback suspends its caller only when the function that gets it calls it
directly, as `vim.tbl_map` does.

- `not-yieldable` reports a function that suspends in a place whose type is a
  plain `fun()`. An example is a callback of `vim.schedule` or `table.sort` that
  calls `vim.async.sleep`. The place needs the type `async fun()`, or the
  function has to start a task. A place with the type `function` takes both.
- `missing-async` reports a function that suspends without `--- @async`, when
  users of the project can reach it from a [public module](#unused-functions).
  A function with `--- @async` does not have to suspend.

`coroutine.wrap` and `coroutine.resume` give what the body yields and returns:

```lua check
for name, size in coroutine.wrap(|| -> do coroutine.yield('a.txt', 10) end) do
  print(name:upper(), size + 1)
end
```

A call can also reach the end of the body, so outside a `for` loop its result may
be nil. `coroutine.yield` gives what later calls send, when one local variable
holds the coroutine and nothing else can resume it. Otherwise it gives `unknown`.

#### Generic functions

A call solves each type parameter from its arguments. When an argument is a function
without annotations, its body says the rest. Here `R` is `vim.SystemCompleted`, because
that is what `vim.system` gives `done`:

```lua
--- @generic R
--- @param start fun(done: fun(value: R))
--- @return R
function M.await(start) end

const result = M.await(done -> vim.system({ 'ls' }, {}, done))
print(result.code + 1)
```

A direct call such as `done(5)` counts too, also in a function inside the body. When
several calls give different types, `R` is any of them. When nothing gives a value, `R`
is `unknown`. With `fun(...: R...)`, the call solves all the values that `done` gets.

A function inside a table gets its types in the same way. The call first reads the fields
without functions, and the functions with annotations, in any order. Here `items` says that
`T` is `demo.Node`, so `label` needs no `@param`:

```lua
--- @class demo.View<T>
--- @field items T[]
--- @field label fun(item: T): string

--- @generic T
--- @param view demo.View<T>
function M.show(view) end

M.show { label = item -> item.name, items = nodes }
```

A generic function can itself be an argument. The call solves its type parameters too, so
`h(List, { ... })` checks the table against the props of `List`, where `List` gets a
`morph.Ctx<demo.View<T>>`.

What a function takes counts only when no value says more. A `fun(item: { name: string })`
that gets the items of a `demo.Node[]` leaves `T` as `demo.Node`.

A `setmetatable` with a constructor and a generic class makes an object in the same way. The
fields of the constructor say what the type parameters of the class are:

```lua
--- @generic T
--- @param value T
--- @return demo.Box<T>
function Box.new(value) return setmetatable({ value = value }, Box) end
```

When no field says it, the place of the object can. An example is a task that has no result
yet: `const task = setmetatable({}, Task) --- @type demo.Task<R>`. Without either, it is
an object of the class's own `Task<R>`.

#### Rules about how the code is written

These rules need no types. They report:

- `goto` statements and labels (`no-goto`)
- an `else` after branches that all return (`else-after-return`)
- an `if` that wraps a whole function body (`if-wraps-function-body`)
- blocks nested more than 4 deep (`nesting-depth`)
- locals that are never read, except names that start with `_` (`unused-local`)
- globals that neither LuaJIT, nor a [library](#libraries), nor a
  [definition file](#definition-files), nor the file itself defines (`undefined-global`)
- a `require` of a module that does not exist (`unresolved-require`), see below
- names that every vendored copy of a library would share (`shared-name`)
- functions in the project's tables that nothing uses (`unused-function`), see
  below
- type names in LuaCATS annotations that nothing declares (`undefined-type`)
- types in LuaCATS annotations that cannot be read (`invalid-type`)
- a class with a field, an alias, or a global of a [definition file](#definition-files), that has
  another type in another file (`duplicate-type`), see below
- a function with code in a [definition file](#definition-files), which nothing checks
  (`definition-body`)
- each `any` in a LuaCATS annotation (`explicit-any`), see [Values of type `any`](#values-of-type-any)
- each bare `table` or `function` in a LuaCATS annotation (`bare-type`), see
  [Bare types](#bare-types)
- each variable that is `any` although no annotation says so (`implicit-any`), see
  below
- a `@param` or `@writes` whose name the function does not have
  (`undefined-doc-param`), and a second `@param` for one name
  (`duplicate-doc-param`)
- a key that a table constructor writes twice, so that the first value is lost
  (`duplicate-index`)
- a local that hides another local of the same function (`redefined-local`), see below
- code after a statement that never ends or always leaves, such as `return`, `error()`,
  or a `while true` without a `break` (`unreachable-code`)
- a `@cast` or `@as` to the type that the value already has (`redundant-cast`)
- a `@cast`, `@as`, or `@return_cast` that the code does not prove (`unchecked-cast`), which is
  off by default, see [Unchecked casts](#unchecked-casts)
- a `@diagnostic` comment that turns off nothing (`unused-disable`), see below

`undefined-type` knows the classes, aliases, and enums of the project, of its
`vendor/`, and of its [libraries](#libraries), and the types that emmylua builds
in. A type parameter, such as `T` in `@generic T`, counts as declared in its
whole file.

`unresolved-require` looks in `lua/`, in the root of the project, and in its
[libraries](#libraries). It says nothing about `pcall(require, 'name')`, which is how code
asks for a module that a user may not have, nor about a name that the code computes. To
find the plugins that you installed, see [Installed plugins](#installed-plugins).

`duplicate-type` is a warning, because the check uses only one of the two types. An
example is a copy of a dependency's types that is older than the dependency. Several
files can still add fields to one class. The warning names the first field that differs,
and it says nothing about two files in `vendor/`.

`redefined-local` allows three cases. A name can start with `_`. The new value can read
the variable that it hides, as `local opts = opts ?? {}` does. A local can also hide one
of an outer function, because a function that another Neovim runs has to declare its
names again.

#### Unchecked casts

A cast is a claim that nothing tests. An example is `local port = raw --[[@as integer]]`: when
`raw` is `'80'`, the code goes on with a wrong value. `unchecked-cast` finds each such claim. It
is off by default, so turn it on in [`nvelope.json`](#levels):

```json
{ "diagnostics": { "unchecked-cast": "warning" } }
```

It says nothing about a cast to a wider type, such as from `string` to `string?`. A cast to
`unknown` claims nothing either.

[`types.check`](#types) tests the value instead, so `types.check(raw, 'integer')` raises an error
for `'80'`. [`--fix`](#fixes) writes that check for a cast to `nil`, a boolean, a number, a
string, a literal such as `'n'`, or a union of those:

| Before | After |
| ------ | ----- |
| `raw --[[@as integer]]` | `types.check(raw, 'integer')` |
| `--- @cast mode 'n'\|'v'` | `types.check(mode, "'n'\|'v'")` |

A fixed cast that was wrong raises an error when the code runs, so run the tests after the fix.
An example is a cast to `'buf'` of a value that is `'buffer'` on an older Neovim.

`--fix` leaves these casts for you:

- A cast to a table type. A check of a table reads every field on each call, which can be slow.
- A cast to a function type or to a type parameter. A check cannot see the parameters of a
  function, and a type parameter has no meaning when the code runs.
- A `@cast` with `+` or `-`. Test the value instead, as in `if name then`.
- A cast of a call that returns more values, because the check would drop them.
- A cast outside `lua/`, or in a project that does not have exactly one [types module](#types).

The fix adds `local types = require '<module>'` below the first `require` lines when the file
does not load the module. It does not when another variable of the file has the name `types`.

#### Rules that use the types

These rules find code that runs, but cannot be right:

- `never-equal` reports an `==` or a `~=` whose two sides have no value in common. An
  example is `mode == 'nn'` where `mode` is `'n'|'v'`. A comparison with nil is never
  reported, because a caller without types can still pass nil. Nor is a question to a
  function that can give both values, such as `vim.fn.has 'nvim-0.5' == 0`, when an
  `@overload` for this argument already says the answer.
- `never-true` reports an `or` whose left side is always false or nil, so that the result is
  always the right side. An example is `ok and nil or message`: it never gives nil. Write an
  `if` in its place. A left side that a `not` can make true, as in `not name or name == ''`, is
  never reported, because it can test for a nil that the type does not have. `--fix` leaves the
  code alone, because only its author knows what it was to give.
- `undefined-field` reports an index of a value that may be a boolean, a number, or a
  function, because Lua raises an error for it. An example is `node.name` where `node` is
  `Node|false`. A `?.` skips only nil, so `node?.name` is reported too, and
  `node and node.name` is not. A table that lacks the field gives nil, so in a union of
  tables one table with the field is enough.
- `operand-type-mismatch` also reports an order comparison that fails when it runs, such
  as `1 < '2'`. When a value has several types, the operator must work for each of them. So
  `size + 1` is reported for a `Vec|boolean`, also when `Vec` defines `__add`.
- `zero-step` reports a `for` loop whose step is 0.
- `lost-variable` reports a variable from outside in a function that goes to `string.dump`,
  because the variable is nil when the dumped function runs. The rule follows a function
  through each parameter that its callee dumps, so it covers `nvim:run(|| -> buf)`
  in a spec. Pass the value as an argument: `nvim:run(buf -> buf, buf)`.
  Code that dumps a function which it kept in a table or a variable first is not covered.
- `gave-up` reports a file whose check takes far more work than that of any real file. It is
  a bug in nvl, not in your code, so please report it with the file. `nvl check` still checks
  the other files. What it says about files that use this one can be wrong.
- `use-before-assign` reports a read of a variable or a field that may not have a value
  yet, although its type has no nil. See [Values that come later](#values-that-come-later).
- `override-type-mismatch` reports a field or a method of a child class that does not fit
  the one of its parent. See [Child classes](#child-classes).
- `require-cycle` reports modules that load each other, and shows the way, such as
  `a` → `b` → `a`. Lua raises an error for such a loop. Move one `require` into the
  function that uses it. A `require` in a function runs later, so it is not part of a loop.
- `unbalanced-assignments` reports more variables than values, when a call ends the list
  and returns too few.
- `access-invisible` reports a use of a private or a protected field in a file that may
  not use it. A `@private`, `@package`, or `@field private` field belongs to the files that
  declare its class. A `@protected` one belongs also to the files that declare a child
  class. The rule covers the files below `lua/`, so a spec may look inside.
- `deprecated` reports each use of a field whose definition has `--- @deprecated`, and
  shows the text of that tag.
- `discard-returns` reports a call that drops the results of a `--- @nodiscard` function.

#### Values of type `any`

`explicit-any` reports `any` because nothing checks a value of that type: code
can read each field of it and pass it to each function. Write the real type. When
the code cannot know the type, write `unknown`. It takes each value too, but code
must test or cast the value before it uses it:

```lua check
--- @param value unknown
--- @return string?
const name_of = value -> type(value) == 'string' ? value : nil
```

`implicit-any` reports the same type where nobody wrote it. An example is
`const names = vim.fn.readdir(dir)`, because Neovim declares that function to
return `any`. The report is at the variable, a loop variable included, that gets
the value first. Values that come out of that variable give no second report. A
variable that nothing reads gives none. A parameter without a type in a function
type, such as `item` in `fun(item)`, is `any` too. Write the type above the
variable, or cast the value:

```lua
--- @type string[]
const names = vim.fn.readdir(dir)

for _, path in ipairs(vim.fn.glob('*.lua', false, true) --[[@as string[] ]]) do
  print(path)
end
```

`dofile 'spec/util.lua'` has the type of what that file returns when the project
has the file. A path is relative to the root of the project.

The rule reads only what the project's annotations write. It does not report a
value that is `any` because a library says so.

A test for a table or a function does not end the trust in an `any`. After
`type(value) == 'table'`, code can still read each field of it. `unchecked-cast` reports a
cast of it to a type with fields.

#### Values of type `unknown`

`unknown` is the union of each kind of value that `type` can name: `nil`, `boolean`, `number`,
`string`, `table`, `function`, `thread`, `userdata`, and the `cdata` of FFI. A test takes
kinds away, as it does for each other union:

```lua check
--- @param value unknown
--- @return string
const function describe(value)
  if value == nil then return 'nothing' end
  if type(value) == 'table' then return 'a table' end
  print(value + 1) -- expect: need-check-unknown (it can still be a string)
  return type(value) == 'string' ? value : 'something else'
end
```

A message names what the tests took away, such as `unknown except nil|table`. Nothing checks a
value of the kind `cdata`, because the library says `any` for what FFI makes.

#### Bare types

A bare `table` or `function` names a kind of value, and nothing more:

- A field of a `table` is `unknown`. Code cannot write to the table, and it does not fit a
  `demo.User`, a `string[]`, or a `table<string, integer>`. So a `table` is a
  `Readonly<table<unknown, unknown>>`.
- A call of a `function` gives `unknown` values, and nothing checks its arguments.

`bare-type` reports each one in an annotation. Write what the value holds or takes:

| Bare | Precise |
| ---- | ------- |
| `table` with known fields | `{ name: string, size?: integer }`, or a class |
| `table` as a list or a map | `string[]`, `table<string, integer>` |
| `table` that code only passes on | `unknown`, or a type parameter |
| `table` with values of each type | `table<string, unknown>` |
| `function` | `fun(name: string): integer` |
| `function` that takes anything | `fun(...: unknown): unknown` |

The limit of a type parameter can be bare, because the parameter keeps the type of the argument:

```lua check
--- @generic T: table
--- @param object T
--- @return T
const function freeze(object) return object end

print(freeze({ size = 1 }).size + 1)
```

You cannot correct the annotations of a library or of vendored code. So when one of those says
that a function returns a `table`, or that a field holds one, code can read each field of that
value, as it can for an `any`. nvelope also has better types for many functions of `vim.fn`, such
as `vim.fn.readdir`, where the help of Neovim says more than its annotations.

A table whose type only a test gives, as in `if type(value) == 'table'`, is a bare one too.
To get its fields, test each one, use [`types.check`](#types), or cast the table.

#### Names that copies share

Each plugin that vendors a library loads its own copy, and all the copies run
in one Neovim session. So `shared-name` reports a new global, a global written through `_G`,
an augroup, or a namespace whose name is a fixed string. An example is
`nvim_create_augroup('mylib', {})`: the second copy to load clears the
handlers of the first. The id of an anonymous namespace is unique in the
session, so it makes a name for each copy:

```lua check
const ns = vim.api.nvim_create_namespace ''
const group = vim.api.nvim_create_augroup('mylib.' .. ns, {})
```

The rule checks only files under `lua/`, and only in a project without a
`plugin/` folder. A project with that folder is a plugin that a user installs,
so only one copy of it runs.

#### Unused functions

`unused-function` uses the types. It reports a function such as `M.old` or
`Doc:close` when no code of the project reads it, or when only other unused
functions do. Two functions with one name are told apart by the type they are
read from. The rule keeps:

- what users can reach: what a public module returns, and the methods of each
  type that its functions give or take
- each function that a computed key or a `pairs` loop can read
- each function whose name is read from a value of an unknown type, such as `any`
- metamethods, `check` in a `health.lua`, and names in a string that calls
  `require`

What users can reach is your API, so the rule says nothing about it, also when
nothing in the project uses it yet. It reports only what you mark as internal:

| Mark                                                  | Internal                             |
| ----------------------------------------------------- | ------------------------------------ |
| a name that starts with `_`, such as `M._reset`       | the function                         |
| `--- @private`, `--- @protected`, or `--- @package`   | the function                         |
| a folder or file that starts with `_`, such as `lua/demo/_internal/util.lua` | each function in the module |

Every other module below `lua/` is public. A read in a spec counts as a use.

#### Comments that turn off a finding

`unused-disable` reports each code in a `--- @diagnostic` comment that hides no
finding, because such a comment would hide a later mistake. It also reports an
`enable` that ends no `disable`, and an action that does not exist. It skips the
outputs of build scripts. Some findings exist only on some versions of Neovim. A
comment for one of those also names `unused-disable`:

```lua
--- @diagnostic disable-next-line: undefined-field, unused-disable
```

Codes have commas between them, and the text after the last code can say why the
comment is there. A comment inside a string or a `--[[ ]]` comment has no effect.

The codes are those of `emmylua_check` where both report the same mistake, so
one `--- @diagnostic disable-next-line: need-check-nil` comment serves both.
`bare-type`, `definition-body`, `duplicate-type`, `explicit-any`, `implicit-any`, `missing-async`, `missing-param-type`, `need-check-unknown`,
`never-equal`, `never-true`, `not-yieldable`, `operand-type-mismatch`, `override-type-mismatch`,
`require-cycle`, `unmet-expect`, `use-before-assign`, `zero-step`, `gave-up`, `lost-variable`, and the codes of the rules about how the code is written exist only here. Of those rules, `duplicate-index`,
`duplicate-doc-param`, `redefined-local`, and `unreachable-code` have the names that emmylua
gives them.

#### Lua in Markdown

`check` also reads the fenced `lua` blocks of the project's `.md` files, which it looks for in the
same folders. The word after `lua` says how:

| Block starts with | What `check` does |
| ----------------- | ----------------- |
| ` ```lua `         | Reports syntax errors. |
| ` ```lua check `   | Checks the block as a file of its own, with the rules for types and for style. |
| ` ```lua nocheck ` | Skips the block. |

A block can be a program or an expression. An example of an expression is the table that a plugin
manager takes, `{ 'me/hello.nvim', opts = {} }`. A piece of a table is neither, such as the same
line with a comma at its end. `check` then reports the errors of the reading that gets further.

A finding has the line and the column of the Markdown file. A block can be in a list, and it can
start with `~~~`. `check` does not see a block in a quote, whose lines start with `>`.

A block with `check` can require the modules of the project, and use its types and its
[libraries](#libraries). It shares nothing with other blocks, and a class that it declares does not
exist in the project. The rules about what the rest of the project uses do not apply, such as
`unused-function`, and `unused-local` does not either, because an example can define what it never
uses. `--- @diagnostic` comments work.

`-- expect: <code>` at the end of a line says that the line has this finding, and hides it. Several
codes have commas between them, and text after the last code can say why:

```lua check
--- @type string[]
const names = {}
print(names[1]:upper()) -- expect: need-check-nil (the list is empty)
```

When the line has no such finding, `check` reports `unmet-expect`, which is an error.

[`lsp`](#lsp) and [`fmt`](#fmt) do not read Markdown, and `--fix` does not change it.

#### Output and exit status

A file with a syntax error gets only that finding (`syntax`).

Each finding is one line on stdout. The summary line goes to stderr, so `:make`
with `makeprg` set to `nvl check` adds only findings to the quickfix list. An
example is a project with one unused local:

```text
lua/myplugin/init.lua:1:7: warning: unused-local: 'unused' is never read
0 errors, 1 warning in 3 files
```

The output has color when it goes to a terminal. `NO_COLOR=1` turns the color off, and
`CLICOLOR_FORCE=1` turns it on everywhere, here and in [`test`](#test).

Each finding is an error or a warning. An error says that the program may do the
wrong thing, or that the checker cannot tell. A warning is about code that works
but needs a cleanup. These codes are warnings, and all others are errors:

- `else-after-return`, `if-wraps-function-body`, `nesting-depth`, and `no-goto`
- `unused-local`, `unused-function`, `unused-disable`, `redefined-local`, and
  `unreachable-code`
- `access-invisible`, `deprecated`, `discard-returns`, and `never-true`
- `bare-type`, `explicit-any`, `implicit-any`, `redundant-cast`, and `missing-async`
- `duplicate-type` and `definition-body`

`unchecked-cast` is off.

A project can give a code [another level](#levels).

`check` exits with status 1 when it finds an error, and with status 0 otherwise.
With `--fail-on-warnings`, it exits with status 1 for a warning too. A project
that wants no warnings sets the option in its `lint` script, so CI fails on them:

```json
{ "scripts": { "lint": "nvl check --fail-on-warnings" } }
```

#### Levels

A project can change the level of a code. `diagnostics` in
[`nvelope.json`](#manifest-nvelopejson) maps the code to `"error"`, `"warning"`, or `"off"`:

```json
{
  "diagnostics": {
    "deprecated": "error",
    "missing-param-type": "warning",
    "nesting-depth": "off"
  }
}
```

A code that is not listed keeps its default level. The levels hold for `check`, for
[`lsp`](#lsp), and for the Lua blocks in Markdown. Only the project's own `nvelope.json` counts,
not that of a dependency.

`"off"` hides the findings of the code, and changes nothing else:

- The types stay the same. With `need-check-nil` off, hover still shows `string?` for `names[1]`.
- A `--- @diagnostic` or `-- expect:` comment that names the code still counts as used.
- `--fix` leaves the code alone.
- The summary line says how many codes are off, as in `0 errors, 0 warnings in 3 files (2 codes off)`.

`syntax` and `gave-up` keep their level, because they say that the rest of a file was not
checked. A level for one of them is an error in `nvelope.json`, and so is an unknown code.

With `--fail-on-warnings`, each warning fails the check, whatever made it a warning. To fail only
on some warnings, leave the option out, and make those codes errors.

#### Fixes

`nvl check --fix` changes the code of the findings that have only one right fix,
and that a fix cannot make behave differently. The exception is
[`unchecked-cast`](#unchecked-casts), whose fix tests what the cast only claimed. It is off by
default, and the others are warnings:

| Code                     | Fix                                                       |
| ------------------------ | --------------------------------------------------------- |
| `redundant-cast`         | Removes the cast.                                         |
| `unchecked-cast`         | Writes a `types.check` in place of the cast.              |
| `unused-disable`         | Removes the codes that hide nothing, or the whole comment. |
| `missing-async`          | Adds `--- @async` to the function's comment.              |
| `else-after-return`      | Removes the `else`, and moves its body out of the `if`.   |
| `if-wraps-function-body` | Inverts the condition, returns early, and unwraps the body. |

An `else` stays when code follows its `if` in the same block, because a local of
its body could then hide a name that this code reads. An order comparison such as
`a < b` becomes `not (a < b)`, because `a >= b` is also false when a value is NaN.
Lengths and written numbers are never NaN, so `#list > 0` becomes `#list <= 0`.

It formats each file that it changes, as [`nvl fmt`](#fmt) does. It skips findings
that a `--- @diagnostic` comment turns off, files with a syntax error, and the
outputs of build scripts. Then it checks again, fixes what the first fixes
uncovered, and lists what is left:

```text
fixed 2 findings
lua/myplugin/init.lua:8:3: error: undefined-global: 'undefined_thing' is not a known global
1 error, 0 warnings in 1 file
```

The exit status is about what is left.

### `lsp`

`lsp` is a language server for editors. It talks to the editor over stdin and
stdout. The guide
[Show findings in your editor](how-to.md#show-findings-in-your-editor) sets it
up.

It gives these things:

- **Diagnostics.** They are the findings of [`check`](#check), with the same
  codes and [levels](#levels). The server checks
  the whole project when it starts, after each save, and when you have not typed for
  200 ms. It reads the text that you have not saved, also of a new file that is not on
  disk yet. An example is an edit that changes what `a.lua` returns: the server then also
  reports the call in `b.lua` that no longer fits. While your unsaved text does not parse,
  only the files that you edit get new diagnostics, because half-written code gives wrong
  findings in the others. The server leaves a file with the finding `gave-up` alone until its text changes.
- **Build outputs.** After each save, the server runs the [build scripts](#build) and writes their
  outputs, so a new `types.check` works at once. When a script fails, it shows the error, and
  shows it again only after another one.
- **Hover.** It shows the type of the name under the cursor at that place in the
  code. An example is `box.name`, a `string?` that is a `string` inside
  `if box.name then`. A table lists up to 20 fields. A function also shows the
  text of the comment above it. Hover reads the text that you have not saved, also
  when a line is not complete. In an annotation, hover works on three things: a type
  shows what it declares and the text above it, a name shows its type, such as the
  one in `@param box`, `@cast box`, or `{ size: integer }`, and a tag such as `@cast` shows how to write it and what it means.
- **Completion.** After a `.`, it offers the fields of the value before it. After a
  `:`, it offers only the functions that take that value as their first argument.
  Where a key can be in a table, it first offers the fields that the table can still
  have, with the text of each `@field` line. An example is `{ title = 'x', | }` for a
  parameter of the type `demo.Window`, which offers the fields of that class without
  `title`. In the string of a `require`, or of a `pcall(require, 'name')`, it offers the
  modules that the file can load, those of the project first. Only a file outside `lua/`, such as a spec, gets `nvl.test`
  and the modules below the root. Anywhere else, and after those fields, it offers the
  variables in scope and then the globals of Lua and Neovim. An example is `box.` on a
  line of its own, which offers the fields of `box`, although the line is not complete. A
  value of type `any` offers nothing.
- **Signature help.** Between the `(` and the `)` of a call, it shows the parameters
  and the returns of the function, and marks the parameter that the cursor is at. A
  function with overloads shows each one, and starts at the first one that takes as
  many arguments as the call has.
- **Go to definition.** It goes to where a variable, a field, or a global is defined.
  On the string in `require 'name'` or `pcall(require, 'name')`, it opens the module. In a comment, it goes to
  the class or the alias under the cursor. `nvl` describes the functions of Lua
  itself, such as `assert`, in a source that it carries, so the server opens a copy
  of that source in `$XDG_CACHE_HOME/nvelope/lsp/`.
- **References.** It finds each place in the project that names the variable, the global, the
  field, or the type under the cursor, also in annotations such as `@param`, `@field`, and
  `@cast`. The name can come from elsewhere: on `vim.keymap.set`, it finds each call in your
  project. Two uses of a field belong together when they have a definition in common, and a
  method belongs together with the ones that it overrides. The server searches the files that
  `nvl check` checks and those that are open, so it leaves out vendored files that are not
  open. It finds a field of a table type inside a comment, such as `{ x: integer }`, only in the
  code of the same file, and it finds nothing for a type parameter.
- **Code actions.** It offers the fix of each finding that starts in the lines you ask about,
  for the codes that [`nvl check --fix`](#fixes) can fix. For `missing-param-type`, it also offers
  the `--- @param` line with the type that the body uses the parameter as. `--fix` does not write
  that line, because only you know whether a `number` has to be an `integer`. It formats the file as part of the
  fix, and reads the text that you have not saved. It offers nothing in a file that a tool
  writes, nor while an unsaved text in the project does not parse, because findings can then be wrong.
- **Rename.** It gives a variable, a global, a field, or a type another name in every file of
  the project, and in the comments that name it, such as `@param` and `@field`. A
  method changes together with the ones that it overrides. It refuses when the new
  name is already in use there, and when a definition is in a file that a person
  does not edit, such as a vendored one. A type is a class, an alias, or an enum, and its
  name changes in every annotation. Three names stay as they are: a field in a table type
  inside a comment, such as `{ x: integer }`, a field of a table that only later becomes a
  class, and the name of a type inside a string, such as `types.check(value, 'my.Box')`.
  Run the check after a rename to find the first two. The editor changes the files but does not save them, so write
  them with `:wall`.
- **Formatting.** It formats the text that you have not saved, as [`nvl fmt`](#fmt) does.
  It leaves a file alone that a tool writes, such as a vendored one. A syntax error stops
  it, and the message says where the error is.
- **Document symbols.** It lists the functions, the top-level variables and fields, and the
  classes, aliases, and enums of a file. A class holds its declared fields, and a function
  holds the functions inside it.
- **Semantic tokens.** It tells the editor what each word is, so the colors are right also
  where the parser of the editor does not know the syntax. An example is `const x = a ?? b`:
  the server says that `const` is a keyword and `??` an operator. The types are `keyword`,
  `operator`, `number`, `variable`, `parameter`, `property`, `function`, and `method`. In
  annotations there are also `type` and `string`, and the text of a description has none.
  In the code, the server leaves strings, comments, `nil`, `true`, and `false` to the editor.
- **Highlight.** It finds the other places in the file that use the variable or the
  field under the cursor, and tells reads from writes. Two uses of a field belong
  together when they have a definition in common. An example is `a.size` and `b.size`
  for two separate tables: each is a field of its own. The editor asks for this only
  when you set it up, see
  [Show findings in your editor](how-to.md#show-findings-in-your-editor).

The server reads a file for these answers when you open it, and again when you
stop typing. A hover before that is done waits for it. The first read of a session
takes a few seconds. After that, the server reads again only what an edit changes,
which takes about a tenth of a second for most files.

The server is one process. It answers a hover between two files of a check of the
whole project. It keeps the types of the project in memory, which takes less
than 1 GB for a project of 150 files.

The server uses one project folder: the first workspace folder that the editor
gives, or else the current directory. It ignores files outside that folder.

### `fmt`

`fmt` formats every Lua file of the project in the current directory, except
the files under `lua/<name>/vendor/`, hidden folders,
[the folders that tools fill](#folders-that-tools-fill), and git
submodules, and the outputs of build scripts, which `build` formats. The style
has no settings. It is close to stylua's, but some lines break in other places,
so use one of the two in a project.

- A line has at most 100 columns, and an indent is 2 spaces. A name, string, or
  comment that is longer than that does not break.
- Strings use single quotes, unless double quotes need fewer escapes.
- A call whose only argument is a string or a table has no parentheses, as in
  `f 'x'`, unless an index or another call follows it.
- A function or an `if` whose body is one short statement goes on one line when
  it fits. A short function with a block follows the same rule, as in
  `on(|| -> do close() end)`.
- Each run of adjacent top-level `const x = require 'x'` or `local x = require 'x'`
  statements is sorted by name. A blank line or a comment starts a new run.

Three things carry over from the source: comments, blank lines (at most one in a
row), and open tables. A table is open when its first field starts on a new
line, and it keeps one field per line even when it fits on one:

```lua
const open = {
  a = 1,
}
const closed = { a = 1 }
```

A `-- stylua: ignore` comment leaves the statement below it alone. The
`-- stylua: ignore start` and `end` pair has no effect.

`fmt` prints one line for each file it changes, and then a summary:

```text
formatted lua/myplugin/init.lua
1 of 3 files changed
```

With `--check`, it writes nothing, lists the files that would change, and exits
with status 1 when there are any. A file with a syntax error is left as it is
and reported as `<file>:<line>:<column>: <message>`, and `fmt` then exits with
status 1.

`nvl fmt -` formats stdin to stdout, for an editor that formats a buffer. It
returns a build output as it is. When stdin has a syntax error, it writes
nothing to stdout, reports `nvl: stdin:<line>:<column>: <message>` on stderr,
and exits with status 1. It does not accept `--check`.

#### Folders that tools fill

`fmt`, `check`, `build`, and `lsp` skip a folder with one of these names, wherever it is:

| Folder          | What fills it |
|-----------------|---------------|
| `dist/`         | `nvl bundle`  |
| `lua_modules/`  | LuaRocks      |
| `node_modules/` | npm           |
| `target/`       | Cargo         |
| `venv/`         | Python        |

They also skip each hidden folder, such as `.venv/`. Below `lua/`, only hidden folders and
`vendor/` count, because there a folder is part of a module's name: `lua/myplug/target/init.lua`
is the module `myplug.target`.

### `install`

```text
Usage: nvl install [<spec> [<entry>]] [options]

Options:
  --root <dir>       Source root in the repository (default: lua)
  --exclude <glob>   Skip paths matching <glob> (repeatable)
  --as <alias>       Vendor as lua/<name>/vendor/<alias>.lua (default: the
                     package of <entry>, or the repository's one package)
  --force            Overwrite a vendored file that install did not create
  --frozen           With no <spec>, fail instead of changing any file
  --dev              Record it under dev_dependencies: it is vendored the
                     same way, but no build of this project includes it
  -h, --help         Show this help
```

`install <spec> [<entry>]` clones one [dependency](#dependencies), builds it
from source, writes it below `lua/<name>/vendor/` as
[vendored files](#vendored-files), and records it in both [`nvelope.json`](#manifest-nvelopejson) and
[`nvelope.lock.json`](#lock-file-nvelopelockjson). A missing manifest is
created. A spec without a ref resolves to the newest stable tag, and the
manifest records that tag.

`<entry>`, `--root`, and `--exclude` mean exactly what they mean for
[`bundle`](#bundle); see
[How a dependency is built](#how-a-dependency-is-built). An example is
`install jrop/args.nvim@v0.1.0 args`: the vendored file returns `args`, so
`require 'myplugin.vendor.args'` behaves like `require 'args'`. Without
`<entry>`, it returns a table of loaders keyed by module id, as a registry
bundle does.

`--dev` records the dependency under `dev_dependencies` instead; see
[Dev dependencies](#dev-dependencies). Installing an alias again moves it to
the section the new command names, i.e., to `dependencies` without `--dev`.

`install` refuses to overwrite a file in `vendor/` that the lock does not list,
so a hand-written module is never replaced by accident. `--force` replaces it
anyway.

`install` with no spec makes `vendor/` match the manifest. Each dependency
gets one of these outcomes:

| Situation                                                      | Outcome                                                        |
| -------------------------------------------------------------- | -------------------------------------------------------------- |
| The lock matches the entry, and the files match their hashes   | Nothing happens, and git is not run.                           |
| The lock matches, but a file is missing or edited              | **restore**: rebuild the locked commit and record its hashes.  |
| The lock is missing, or records another repo, ref, or setting  | **resolve**: build the entry again.                            |
| The lock has an entry the manifest no longer has               | **remove**: delete the vendored file.                          |

`vendor/` belongs to nvelope, so after those outcomes `install` deletes every
file there that the lock does not record, besides `vendor/.gitignore` and the
generated [virtual module](#virtual-modules) files under `nvl/`, and each
folder this leaves empty. An example is a folder left behind by an older lock,
or a module put there by hand: both are deleted. `install` then rewrites
[`vendor/.gitignore`](#files-that-git-ignores) and reports each missing
or edited virtual module file as `restored virtual module <kind>`. The types
module files are the same in every project, so a change to one is an edit to
undo.

`--frozen` changes no file that git tracks. It reports the planned outcomes,
the files it would delete, an out-of-date `vendor/.gitignore`, and a virtual
module file that differs from what `install` would write as an error,
and changes nothing, so CI fails on a stale `vendor/` directory. The one
outcome it carries out is restoring a dev dependency, whose files git ignores,
so a fresh clone in CI gets its test runner from the same command that checks
everything else. A frozen restore leaves the lock as it is, even when the
rebuilt bytes differ from its hashes. `--frozen` also fails while
[`nvelope.local.json`](#local-overrides-nvelopelocaljson) overrides a
dependency.

When git still tracks files that `vendor/.gitignore` ignores, `install` ends
with the command that untracks them, for example:

```text
git tracks 3 files that lua/myplug/vendor/.gitignore ignores; untrack them with: git rm -r --cached --quiet lua/myplug/vendor && git add lua/myplug/vendor
```

It only asks git which files those are; running the command is up to you.

In a project with a [`publish`](#publish) key, git ignores all of `vendor/`. So `--frozen`
restores each dependency and virtual module there, and deletes what the lock does not
record. It also writes the output of a build script when git ignores it. It still fails
when the manifest and the lock disagree.

### `remove`

`remove <alias>` deletes `lua/<name>/vendor/<alias>.lua` and its manifest and
lock entries. Every command that changes `vendor/` then deletes the registry
files that no dependency reaches any more.

### `link`

`link <alias> <spec>` sets the override of `<alias>` in
[`nvelope.local.json`](#local-overrides-nvelopelocaljson) to `<spec>`, in the
section of `nvelope.json` that lists `<alias>`. It then syncs `vendor/` as
`install` with no spec does. An alias that `nvelope.json` does not list is an
error.

### `unlink`

`unlink <alias>` removes the override of `<alias>` from
[`nvelope.local.json`](#local-overrides-nvelopelocaljson), and deletes the file
when it overrides nothing else. It then syncs `vendor/` as `install` does,
which puts back the locked files. An alias that the file does not override is
an error.

### `update`

`update [<alias>]` moves every tagged dependency, or only `<alias>`, to its
newest stable tag, and rewrites the tag in the manifest. A branch moves to its
remote head, and the new commit is recorded in the lock. A rev never moves.

### `outdated`

`outdated` prints one line per dependency that `update` would move, such as
`args v0.1.0 -> v0.2.0` or `dep 1a2b3c4 -> 5d6e7f8` for a branch, and one line
per rev, such as `dep is pinned to 1a2b3c4`. It changes no file.

### `ls`

`ls` prints the tree of vendored dependencies, including the dependencies each
one vendors itself, as `npm ls` does. It reads only the lock, so it needs no
network and changes no file. An example is a project that vendors `outer` and
`shared`, where `outer` vendors `shared` as well:

```text
myplug
├── outer@v1.0.0
│   └── shared@v1.0.0
└── shared@v1.0.0 deduped
```

A dependency is labeled `deduped`, and its children are not repeated, when
the project's registry already holds its files, i.e. when one with the same
source and commit was printed above it.

A dependency whose vendored file is missing is labeled `(not installed)`. An
example is a dev dependency in a fresh clone, before `nvl install` restores it.
A dependency that [`nvelope.local.json`](#local-overrides-nvelopelocaljson)
replaces is labeled `(local)`, wherever it appears in the tree.

### `test`

```text
Usage: nvl test [<path>...] [options]

Options:
  --host <command>     The command that runs a Lua file where the project's code runs
  --neovim <versions>  Run on this Neovim, installing it first. Several versions,
                       such as 0.11.7,nightly, run one after another
  --exclude <glob>     Skip the paths that match <glob>; repeatable
  --filter <text>      Run only the cases whose full name contains <text>
  --isolate <unit>     Run each file, or each case, in a process of its own (default: file)
  -j, --jobs <n>       Run at most <n> processes at once (default: the number of CPUs)
  --timeout <ms>       Stop a process that reports nothing for <ms>
  --lower              Run the specs in a temporary copy whose Lua files are Lua 5.1
  --coverage           Report which lines of lua/ ran
  --color              Color the output even when stdout is not a terminal
```

`test` runs the specs of the project. A `<path>` is a spec file, a folder, in which
`test` takes each `*_spec.lua`, or a glob, such as `spec/ui/**`. Without one, `test`
runs `spec/`. The status is 0 when each case passed, and 1 when one failed or no file
matched.

`test` runs [`build`](#build) first, and prints each output that changed.

The specs run where the project's code runs, by the same rule as a Lua file under
[`run`](#run): `--neovim` first, then the host of `libs`, then the LuaJIT inside `nvl`.
`--host 'nvim --clean -l'` names another command, whose words are split at spaces. Use
it for a spec that needs a host that nvl does not know: the LuaJIT inside `nvl` lacks the
functions of that host, although `check` knows their types.

`--lower` is for a source with syntax that only the newest LuaJIT loads, such as
`a?.b ?? c` (see [LuaJIT syntax](#luajit-syntax)). It runs the specs in a temporary copy of the project, whose Lua files are as
[`publish`](#publish) makes them. A Neovim that a spec starts loads the same copy. The copy
leaves out `.git` and [the folders that tools fill](#folders-that-tools-fill), and what a
spec writes there goes away with it. Without `--lower`, the specs run on the source as it
is, and a run that fails on such syntax says so.

`--coverage` adds a report after the summary:

```text
Coverage
  lua/myplugin/init.lua   87.5%  7/8  missed: 6
  total                   87.5%  7/8
```

- **Files.** It lists each Lua file below `lua/`, also one that no spec loads. It leaves out
  `vendor/`, and [definition files](#definition-files).
- **Lines.** A line counts when the LuaJIT of the host has an instruction for it, so a comment
  does not count. Two versions of Neovim can differ by a few lines. Lines from
  `-- luacov: disable` to `-- luacov: enable`, or to the end of the file, do not count. Each
  marker needs a line of its own.
- **Processes.** It counts what each spec process runs, and what a Neovim runs that a spec
  starts with `Nvim.start` or `Nvim.script`. A process that crashes, calls `os.exit`, or runs
  into `--timeout` counts up to that point.
- **Status.** Coverage never changes the exit status.

It needs a host with LuaJIT. It does not go with `--lower`, which can move lines. A run with
`--coverage` is slower.

`test` fails when a dependency is not installed, or when `vendor/` is older than the lock,
as it is after a `git pull` that moved a dependency. `run` does the same, and `check` and
`lsp` warn.

A spec can require the project's modules, and `nvl.test`:

| Function                                | What it does                                                        |
| --------------------------------------- | ------------------------------------------------------------------- |
| `describe(name, fn)`                    | Groups the cases that `fn` declares.                                |
| `it(name, fn)`                          | Declares a case. It fails when `fn` raises an error.                |
| `pending(name)`                         | Declares a case that does not run.                                  |
| `before_all(fn)`, `after_all(fn)`       | Runs `fn` once around the cases of the group.                       |
| `before_each(fn)`, `after_each(fn)`     | Runs `fn` around each case of the group and of the groups inside it. |
| `assert(value, msg)`, `assert.ok`       | Fails for false and nil, and returns `value` without nil.           |
| `assert.is_nil(value, msg)`             | Accepts only nil. `vim.NIL` is not nil.                             |
| `assert.equal(got, want, msg)`, `assert.not_equal` | Compares with `==`.                                      |
| `assert.deep_equal(got, want, msg)`, `assert.not_deep_equal` | Compares what tables hold.                     |
| `assert.contains(haystack, needle, msg)` | Finds a plain text in a string, or an equal item in a list.        |
| `assert.matches(value, pattern, msg)`   | Finds a Lua pattern.                                                |
| `assert.raises(fn, text, msg)`          | Calls `fn`, which must raise an error with `text`. Returns the error. |

`test` sets no global: a spec requires what it uses, so `assert` stays Lua's own until a
spec replaces it.

The specs do not see the terminal, the SSH connection, or the editor that you start `nvl test`
from, so they give the same result in each of them. `test` removes these variables from their
environment: `SSH_CLIENT`, `SSH_CONNECTION`, `SSH_TTY`, `TERM`, `COLORTERM`, `TERM_PROGRAM`,
`TERM_PROGRAM_VERSION`, `TMUX`, `TMUX_PANE`, `WEZTERM_EXECUTABLE`, `NVIM`, `NVIM_APPNAME`, and
`NVIM_LISTEN_ADDRESS`. An example is `SSH_CONNECTION`: with it, Neovim 0.13 shows the name of the
host in the status line, and a spec that compares the screen fails only over SSH. A spec that
needs one of them sets it, for example `vim.env.TMUX = '/tmp/tmux,1,0'`. Every other variable
stays.

A process that ends early, such as by a crash, `os.exit`, or the time limit, fails the case
that it ran, and each case that it did not reach. A failed case shows what it printed.
Whatever a process started ends with it.

In Neovim, a case also fails when Neovim reports an error that the case did not raise,
such as one in an autocommand or a scheduled callback. A case that expects one sets
`vim.v.errmsg = ''`. `nvl.test.neovim` has:

- `drain()`, which runs the callbacks that are already scheduled.
- `Nvim.start(opts)`, which starts a second Neovim and returns its driver. The options are
  `columns`, `rows`, `rtp`, and `env`. The driver has `run(fn, ...)`, `run_async(fn)`,
  `input(keys)`, `screen()`, `drain()`, `wait_until(fn)`, `request(method, ...)`,
  `notify(method, ...)`, and `stop()`. `run` sends the function without its upvalues, so
  pass it what it needs. `nvl check` reports a variable that the function would lose. The second
  Neovim starts with `--clean`, so it loads none of your settings and plugins. It inherits the
  environment of the spec, and `env` adds to it.
- `Nvim.script(path, args, opts)`, which runs a Lua file in the same Neovim, and returns
  its output and its status.

### `run`

```text
Usage: nvl run [--neovim <versions>] [<script>|<file.lua>] [-- <args>]
```

`run` runs a script: a shell command under `scripts` in
[`nvelope.json`](#manifest-nvelopejson). An example is this manifest, in which
`nvl run test` builds the project and then runs its specs:

```json
{
  "name": "myplugin",
  "scripts": {
    "test": "nvl test",
    "test:all": "nvl run --neovim 0.10.4,0.11.7,nightly test"
  }
}
```

The command runs through `sh -c` in the project folder, and `run` exits with
its status. When a signal ends the command, the status is 128 plus the
signal's number, as in a shell. Without `<script>`, `run` lists the scripts.

`<args>` are added to the end of the command, each as one word. So
`nvl run test -- --filter 'two words'` passes the filter to the test runner,
the last command of the script above.

A name that is no script and ends in `.lua` is a Lua file, as in
`nvl run tools/show.lua -- a b`. It runs where the project's code runs:

| The project or the option        | The file runs in                             |
| -------------------------------- | -------------------------------------------- |
| `--neovim <versions>`            | `nvim --clean -l`, on each of these versions |
| `libs` in the manifest has `neovim` | `nvim --clean -l`, with the `nvim` on `PATH` |
| anything else, also with other `libs` | the LuaJIT inside `nvl`                 |

The file gets `<args>` in `arg` and `...`, and it can require the project's modules,
because `run` puts `lua/` in `LUA_PATH`.

A script or a Lua file gets the environment of `nvl`, with two differences:

- `nvl` is the copy that runs the script, so a script that runs `nvl` never mixes
  two versions.
- `VIMRUNTIME` is the runtime of the Neovim that the script runs on.

nvl does not put other tools on `PATH`. When mise installs them and your shell
does not activate mise, use `mise exec -- nvl run <script>`.

`--neovim <version>` runs the script on another Neovim, which nvl installs first,
as [`nvl nvim exec`](#nvim) does. Several versions, separated by commas, run
one after another. nvl checks and installs all of them before it runs the
script. A version that fails does not stop the others. `run` then names each one
that failed, and exits with status 1:

```text
nvl: test failed on Neovim 0.10.4, nightly
```

A fresh clone lacks the git-ignored dev dependencies, so `run` stops before the
script when a dependency has no vendored file:

```text
nvl: not installed: test; run `nvl install`
```

nvl never reads the scripts of a dependency, so `nvl install` cannot run them.

### `nvim`

```text
Usage: nvl nvim <command> [<version>...] [-- <args>]
       nvl nvim@<version> [<args>]
```

`nvim` installs Neovim releases for testing a plugin. A version is exact, such
as `0.11.7` (or `v0.11.7`), or `nightly`. A partial version, such as `0.11`,
fails.

| Command                      | Does                                                          |
| ---------------------------- | ------------------------------------------------------------- |
| `install <version>...`       | Installs each version.                                        |
| `exec <version> [-- <args>]` | Runs the version's `nvim` with `<args>`, and exits with its status. |
| `path <version>`             | Prints the path of the version's `nvim`.                      |
| `env <version>`              | Prints shell exports that put the version first on `PATH`.    |
| `ls`                         | Lists the installed versions, oldest first, nightly last.     |
| `ls-remote`                  | Lists the versions Neovim released, nightly first, then newest first. |
| `upgrade nightly`            | Compares nightly with its release now.                        |
| `remove <version>...`        | Deletes each installed version.                               |

`nvl nvim@<version> <args>` is short for `nvl nvim exec <version> -- <args>`.
`exec`, `path`, and `env` install a missing version first. `exec` runs the
version with the variables that `env` prints: its `bin` first on `PATH`, so a
`nvim` that the version starts, such as one a spec starts, is the same version,
and its own `VIMRUNTIME`, in place of one that another version set. `env` exists because
nvl cannot change the environment of the shell that runs it. To use a version
in the current shell, run `eval "$(nvl nvim env 0.11.7)"`.

nvl downloads a version from the Neovim releases on GitHub. It picks the
archive for the platform: Linux, macOS, or Windows, on x64 or arm64. Neovim has no
build for Windows on arm64 before 0.11. Before it extracts the archive, nvl checks
its sha256 against the published one. The published sha256 is GitHub's asset
digest, or else a line of the release's `shasum.txt` or `<archive>.sha256sum`,
which older releases have. An archive whose sha256 differs fails, and nothing
of it is kept:

```text
nvl: nvim-linux-x86_64.tar.gz does not match its sha256: expected <hex>, got <hex>
```

Versions are kept in `$XDG_CACHE_HOME/nvelope/nvim/<version>/`, or
`~/.cache/nvelope/nvim/<version>/` when `XDG_CACHE_HOME` is not set. Every
project shares them. An exact version never changes, so once installed, it is
used without the network. Neovim rebuilds nightly every day, so nvl compares an
installed nightly with its release when it was last compared a day ago or
more. nvl downloads it again only when the release changed. When the release
cannot be read, for example offline, nvl warns and uses the installed nightly.

`NVL_NEOVIM_RELEASES` replaces the URL of the release list, which is
`https://api.github.com/repos/neovim/neovim/releases` by default. When
`GITHUB_TOKEN` is set, nvl sends it to the GitHub API, which allows more
requests than an anonymous client gets.

### `build`

```text
Usage: nvl build [options]

Options:
  --check            Fail when an output is stale, and write nothing
  -h, --help         Show this help
```

A build script is a file named `<module>.build.lua` under the project. `build`
runs each one and writes its result to `<module>.lua` beside it. An example
is `lua/my/colors.build.lua`, which writes `lua/my/colors.lua`.

A script is a plain Lua chunk. It runs in the LuaJIT inside `nvl`, with
the project directory as its working directory, and it can `require` the project's own
modules. Each script has a Lua state of its own, without the `vim` module. It receives
no arguments. It returns one of these:

| Result   | Output                                                                     |
| -------- | -------------------------------------------------------------------------- |
| a string | The string as Lua source, laid out as [`nvl fmt`](#fmt) does, between the comment lines below. |
| a table  | `return <table>`: a [constant module](#constant-modules), with sorted keys. |

Every output starts with a `-- Generated by nvl build from <script>. Do not
edit.` line. A `-- stylua: ignore start` line follows it, and the output ends
with `-- stylua: ignore end`. So in a project that uses stylua, stylua leaves
the output as `build` formatted it, and `stylua --check` and `build --check`
agree.

A table may hold strings, numbers, booleans, and other tables, under string
or number keys, and no table twice on one path. `build` fails, and names the
script, when a script raises an error, returns another type, or returns Lua
that does not parse.

Commit the outputs, so that a plain `git clone` has them, unless the project has a
[`publish`](#publish) key. When you delete a
script, delete its output too.

`build` also writes the development files of the
[virtual modules](#virtual-modules). It prints each file it writes, or
`build outputs are up to date`.

`--check` writes nothing. It fails, with one `<file> is stale: run nvl build`
line per file, when an output differs from what its script returns.
CI runs it to make sure the committed outputs are current.

[`test`](#test), [`publish`](#publish), [`bundle`](#bundle), and [`install`](#install) run `build` first.
[`lsp`](#lsp) runs it after each save, and so does [`check --fix`](#fixes) before and after it changes
the code. `check` runs the scripts too, but writes nothing.
`install --frozen` fails instead of writing an output, so CI finds an output
that nobody committed.

A build script may require the [built-in module](#built-in-modules) `nvl.types`. Its
`generate()` writes a types module; see [Types](#types).

### `publish`

```text
Usage: nvl publish [<version>] [options]

Options:
  --line <branch>  Commit to this branch
  --dry-run        Show the plan, and publish nothing
  -y, --yes        Skip the question and the editor
```

`publish` commits what the users of the project get to a **line**: a branch that holds
only such commits. An example is a project whose source is on `src`: `nvl publish v0.3.0`
adds a commit to `main`, which is what plugin managers install.

A release holds the files that git tracks, as they are in the working directory now, with
these changes:

- Each Lua file is Lua 5.1, so every Neovim build loads it. The newer
  [LuaJIT syntax](#luajit-syntax) is lowered. What Lua 5.1 cannot express, such as `goto` or `1LL`, stops the release, and
  the error names the place.
- It has the outputs of the [build scripts](#build), which `publish` runs itself, and the
  runtime dependencies in `vendor/`.
- The virtual module [`build`](#build-1) gives the version, the commit of the source, and
  the mode `production`.
- It has no `spec/`, no `*.build.lua`, no hidden file or folder, no dev dependency, and no
  git submodule.

`publish` in `nvelope.json` holds the settings, and both are optional:

```json
{ "name": "myplugin", "publish": { "line": "master", "exclude": ["screenshots/**"] } }
```

- `line` names the branch of the newest release. It is `main` without this setting.
- `exclude` lists [globs](#bundle) of more files to leave out.

The key also says that git needs nothing that `nvl` makes, so a project can write
`"publish": {}`. See [Files that git ignores](#files-that-git-ignores).

#### Lines

| Command | Line | The commit follows |
| --- | --- | --- |
| `nvl publish v0.3.0`, the newest version | `main`, or the one in the settings | its newest commit |
| `nvl publish v0.2.14`, when `v0.3.0` exists | `v0.2` | its newest commit, or `v0.2.13` when the line is new |
| `nvl publish v1.0.0-beta.1 --line next` | `next` | its newest commit, or that of `main` when the line is new |
| `nvl publish --line next` | `next` | the same. The commit gets no tag |

A pre-release must name its line, so it never reaches `main` by mistake. `--line` works
with any version. Each commit holds every file, so the commit it follows changes nothing
in it: that commit only decides what `git log` and `git diff` show.

When the remote has a newer commit of the line than your branch, `publish` follows that
one. It reads what git fetched last, and does not use the network.

#### What it does

1. It prints the line, the source, and the size of the change. It warns about untracked
   files, which do not ship, and about [local overrides](#local-overrides-nvelopelocaljson),
   which do.
2. It asks. `--dry-run` ends here, and `--yes` answers.
3. It opens your git editor on the message, with the subject of each commit of the source
   since the last release. An empty message stops the release. `--yes` takes the message as
   it is.
4. It makes the commit, the tag `<version>`, and the tag `src/<version>` on the commit of
   the source. The message ends with `Source: <commit>`, which also says when the source
   had uncommitted changes.
5. It prints the `git push` command. It never pushes.

`publish` changes no file and does not switch branches. It fails, and changes nothing,
when the version exists, when the line already has a newer one, when the line is checked
out, or when `vendor/` does not match the lock.

### `bundle`

```text
Usage: nvl bundle [<entry>] [options]

Options:
  --root <dir>       Source root to scan (default: lua)
  --out <file>       Output bundle (default: dist/<entry>.lua, or
                     dist/<package>.lua for a registry)
  --exclude <glob>   Skip paths matching <glob> (repeatable)
  --bin              Make an executable (needs <entry>)
  --define <k>=<v>   Replace each read of the global name or dotted path <k>
                     with the Lua expression <v> (repeatable)
  --force            Bundle even with local overrides or stray files in vendor/
  -h, --help         Show this help
```

`<entry>` names the module that requiring the bundle returns:

| Command                      | The bundle returns                                  |
| ---------------------------- | --------------------------------------------------- |
| `nvl bundle demo`    | `demo`'s value, as `require 'demo'` would.          |
| `nvl bundle`         | A [registry](#generated-bundle) of every module.    |
| `nvl bundle cli --bin`| `cli`'s value, in an executable file.               |

With an entry, the bundle leaves out each module that the entry cannot reach
through linked requires.

`<entry>` is a [module id](#module-ids), not a file path, so `myplugin.core`
means `lua/myplugin/core.lua`, or `lua/myplugin/core/init.lua` when the first
file does not exist. With no `<entry>`, the default output is named after the
one package under `--root`, such as `dist/demo.lua` for `lua/demo/`. A root with
several packages needs `--out`. The command scans `--root`, writes one file,
and prints a summary such as `bundled 2 modules into dist/demo.lua (returns
demo)` or `(registry)`.

| Option             | Behavior                                                          |
| ------------------ | ----------------------------------------------------------------- |
| `--root <dir>`     | Changes the directory that is scanned. The default is `lua`.      |
| `--out <file>`     | Changes the generated file.                                       |
| `--exclude <glob>` | Skips matching files. Repeat the option to add more globs.        |
| `--bin`            | Adds a shebang and a modeline, and makes the file executable.     |
| `--define <k>=<v>` | Replaces reads of `<k>` with `<v>`; see [Defines](#defines).      |
| `--force`          | Bundles even with local overrides or stray files in `vendor/`.    |
| `-h`, `--help`     | Prints the `bundle` usage without bundling anything.              |

`bundle` runs [`build`](#build) first, so the bundle holds fresh build
outputs, and it leaves the build scripts themselves out.

`bundle` also leaves out the [dev dependencies](#dev-dependencies) listed in the
current directory's `nvelope.json`, so a bundle contains what a
consumer's vendored copy contains. `-C <dir>` bundles the project in `<dir>`.

`bundle` refuses to run while `vendor/` holds a file the lock does not record,
i.e. a file the next `install` would delete, and it names each one. An example
is a vendor folder that a merge brought back: the tree no longer matches its
lock, so a bundle of it would ship code that no dependency accounts for. Run
`nvl install` to delete the files, then bundle again. A tree with neither
`nvelope.json` nor `nvelope.lock.json` does not use nvelope, so its `vendor/`
is its own and `bundle` does not check it. Pass `--force` to bundle anyway.

`bundle` also refuses to run while
[`nvelope.local.json`](#local-overrides-nvelopelocaljson) overrides a
dependency, because the vendored files then hold code that the lock does not
record. Pass `--force` to bundle the overridden tree.

#### Defines

`--define <key>=<value>` replaces every read of `<key>` in every bundled
module, vendored bundles included, with `<value>`:

```sh
nvl bundle myplugin --define '__DEV__=false' --define 'vim.g.myplugin_env="production"'
```

- `<key>` is a global name or a dotted path of plain names, such as `__DEV__`
  or `vim.g.myplugin_env`. It cannot start with `require`, `pcall`, or
  `xpcall`.
- `<value>` is one Lua expression on one line, written as it should appear,
  so a string needs its own quotes. The option splits on the first `=`, so a
  value may contain `=`.
- A read means the key as an expression. Strings, comments, table keys such as
  `{ k = 1 }`, and field names such as `t.k` are left alone.
- When two keys match, the longer one wins: with `vim.g` and `vim.g.x` both
  defined, `vim.g.x` is replaced whole.
- A value that is indexed or called is wrapped in parentheses, so
  `vim.g.env:upper()` becomes `("production"):upper()`.
- A module that declares the key's first name itself, as a local, a parameter,
  a loop variable, or a local function, keeps all of its reads of that key.
- A key written across several lines is replaced too. Every replacement keeps
  the module's line numbers: the missing line breaks go before it, and a value
  that starts a statement after another statement is preceded by `;`.
- A module that cannot be parsed keeps all of its reads.
- A key that matches nothing is ignored.

The bundle fails when a key or value is malformed, when a key is given twice,
or when a module assigns to a defined key or to a field reached through it,
such as `vim.g.env = 'x'`, `vim.g.env.y = 1`, or `function vim.g.env() end`.

#### Dead-code removal

Every bundle removes the branches of `if` and `while` statements whose
conditions have a fixed value, such as the literals that `--define` inserts.
A condition has a fixed value when it is built from `true`, `false`, `nil`,
numbers, strings, parentheses, `not`, `==`, and `~=`, or when the left side of
`and` or `or` decides the result, as in `false and f()`. Any other condition
is kept as written.

| Source                                          | Bundle                        |
| ----------------------------------------------- | ----------------------------- |
| `if false then A end`, `while false do A end`   | `do end`                      |
| `if true then A else B end`                     | `do A end`                    |
| `if false then A elseif x then B end`           | `if x then B end`             |
| `if x then A elseif true then B else C end`     | `if x then A else B end`      |

A kept branch stays a block, so its locals, `return`, and labels behave as
before. Removed text is replaced with line breaks, so later lines keep their
numbers. A `require` in a removed branch is not linked, but its module is
still bundled.

#### Constant modules

A module whose whole body is `return` and a literal table is a constant
module. Each read of one of its scalar fields, through a local bound to its
`require`, is replaced with the value:

```lua nocheck
-- lua/my/limits.lua
return { max = 10, name = 'my' }

-- lua/my/init.lua
const limits = require 'my.limits'
print(limits.max) -- the bundle has print(10)
```

A literal table holds strings, numbers, booleans, `nil`, negative numbers,
and other literal tables, under literal keys. A read of a table field stays a
read. The bundle fails on a read of a field the table does not have, such as
`my.limits has no field min`, and on an assignment through the local, such as
`cannot assign to my.limits, a module of constants`. The replacements happen
before [dead-code removal](#dead-code-removal), so `if limits.debug then`
can drop a branch. Data that a [build script](#build) returns is a constant
module.

### `skill`

```text
Usage: nvl skill
```

`skill` prints the agent skill `skills/nvelope/SKILL.md` to stdout. The file
teaches a coding agent how to use nvelope in a plugin, a library, or a Lua
app. It starts with the `name` and `description` frontmatter that agent skill
folders use. The text is embedded in `nvl`, so the command needs no
checkout and no network.

### `self-update`

`self-update` replaces the running `nvl` file with the latest GitHub release.
It downloads the file for your platform, such as `nvl-linux-x64`, and checks it
against its `.sha256` file before it touches the installed file. Then it asks the
download for its version, and:

- prints `nvl 0.6.0 is up to date` and changes nothing when the versions match;
- otherwise moves the download over the installed file, keeping its
  permissions, and prints `updated nvl from 0.5.0 to 0.6.0`.

A symlinked `nvl` updates the file the link points to.

Two kinds of copy refuse to update themselves, because something else owns
their version:

- A copy that mise installed fails with
  `mise installed this nvl; change its version in mise.toml, or run 'mise upgrade'`,
  since mise keeps one directory per version and overwriting one would make it
  lie about what is installed.
- An `nvl` that you built from a checkout fails with
  `a checkout cannot self-update; run 'git pull' and build it again`.

`NVL_RELEASES_URL` replaces the release address,
`https://github.com/jrop/nvelope.nvim/releases/latest/download`, with another
`https://`, `http://`, or `file://` address, such as that of a mirror.

## Manifest: `nvelope.json`

```json
{
  "dependencies": {
    "args": { "entry": "args", "ref": "v0.1.0", "repo": "jrop/args.nvim" },
    "dep": "https://example.com/dep.nvim@main"
  },
  "dev_dependencies": {
    "test": "https://example.com/test.nvim@v1.0.0"
  },
  "libs": ["neovim"],
  "name": "myplugin",
  "scripts": {
    "fmt": "nvl fmt"
  }
}
```

| Field              | Meaning                                                                    |
| ------------------ | -------------------------------------------------------------------------- |
| `name`             | The module root, i.e., `lua/<name>/`. Inferred from `lua/` when missing.   |
| `dependencies`     | Alias → [dependency](#dependencies). The alias names `vendor/<alias>.lua`. |
| `dev_dependencies` | The same, for [dev dependencies](#dev-dependencies). Omitted when empty.   |
| `diagnostics`      | Code → [level](#levels), for [`check`](#check) and [`lsp`](#lsp).          |
| `libs`             | The [libraries](#libraries) that the project runs in. Without it, `check` knows only LuaJIT. |
| `publish`          | The settings of [`nvl publish`](#publish). With this key, git ignores all of `vendor/`. |
| `scripts`          | Script name → shell command, for [`nvl run`](#run).                        |
| `virtual`          | The [virtual modules](#virtual-modules) that the project uses, `"build"` and `"embed"`. Without it, none. |

An alias may appear in only one of the two sections, because both name the
same `vendor/<alias>.lua`. An object entry accepts only `repo`, `ref`, `entry`,
`root`, and `exclude`.
Other top-level keys are kept as they are. A JSON `null` counts as a missing
field.

### Schema

Each release has a JSON Schema of this file, `nvelope.schema.json`. `init` writes its address in
the first line, and an older project can add the line by hand:

```json
{ "$schema": "https://github.com/jrop/nvelope.nvim/releases/latest/download/nvelope.schema.json" }
```

An editor with a language server for JSON then completes the fields and the codes, and explains
them on hover. It also marks a top-level key that the schema does not have, which `nvl` accepts.
`nvl` never reads the schema.

The address is that of the latest release. When your project uses an older `nvl`, the editor can
offer a code that this `nvl` reports as an `unexpected key`.

The commands rewrite the file with sorted keys and two-space indentation, so a
one-dependency change is a one-line diff.

### Libraries

A library describes a host, i.e. a program that runs Lua code and gives it more functions,
with annotated Lua files. An example is Neovim, which gives a plugin `vim`. `libs` lists the
libraries whose names [`check`](#check) and [`lsp`](#lsp) know:

```json
{ "libs": ["neovim", "./types/game"] }
```

Without `libs`, the check knows only the library of LuaJIT, so `vim` is an
`undefined-global` error, and the build has no [`check_json`](#types)
to write. An entry is one of these:

| Entry            | Library                                                                     |
| ---------------- | --------------------------------------------------------------------------- |
| `neovim`         | The one that `nvl` carries. It reads the types of the `nvim` on `PATH`, or of `VIMRUNTIME` when that is set. |
| `neovim-plugins` | The modules of the [plugins that you installed](#installed-plugins).        |
| an alias         | A [dependency](#dependencies) or dev dependency of the project, at its locked commit. |
| `./types/game`   | A folder of the project. The path starts with `./` or `../`.                |

`init` writes `"libs": ["neovim"]`.

#### Code for one version of Neovim

The check knows what `vim.fn.has 'nvim-0.12'` returns in the Neovim that it reads. So it leaves
out the code that this Neovim never runs, which can use functions that it does not have:

```lua
if vim.fn.has 'nvim-0.12' == 0 then
  old_way() -- not checked with Neovim 0.12 or later
else
  new_way() -- not checked with Neovim 0.11 or earlier
end
```

To check both sides, run the check with an old and a new version. With
`"scripts": { "lint": "nvl check" }` in `nvelope.json`:

```sh
nvl run --neovim 0.11.7,0.12.6 lint
```

This works for each minor version from `nvim-0.5` to `nvim-0.30`, also as `nvim-0.12.0`. For a patch, such as
`nvim-0.10.4`, and for a feature, such as `mac`, the check looks at both sides.

`unused-disable` says nothing about a comment in code that is not checked, because another version
can need it.

A library is a folder with Lua files. Each file declares globals, classes, and functions
as a plugin's own code does:

```lua
--- @class engine
engine = {}

--- @param name string
--- @return integer
function engine.load(name) end
```

Its own `nvelope.json` can say more under `lib`:

```json
{
  "lib": {
    "application": "levels",
    "called": { "scene.lua": ["draw"] },
    "sources": ["${ENGINE_HOME}/lua"]
  }
}
```

| Field         | Meaning                                                                       |
| ------------- | ----------------------------------------------------------------------------- |
| `sources`     | More folders with Lua files of the host. `${NAME}` is a variable of the environment. |
| `called`      | The end of a file's path → the functions that the host calls there, so that `unused-function` keeps them. |
| `application` | A folder that only an application has, not a library. A project with this folder may use a fixed name in `shared-name`. An example is `plugin` for Neovim. |

#### Definition files

A definition file describes code that is somewhere else, such as a global that a host adds. It is a
Lua file of the project whose first line starts with `---@meta`, as in LuaLS:

```lua
---@meta

--- @class game.Entity
--- @field hp number

game = {}

--- @param name string
--- @return game.Entity
function game.spawn(name) end
```

`check` and `lsp` then know `game` in the whole project. The file can be in any folder of the
project, and `libs` does not name it. Use a folder in `libs` instead for definitions that several
projects share, or that need the settings under `lib`.

- **The order of the files does not matter.** `check` finds what every file declares before it
  asks for the type of a name.
- **A library wins.** When a definition file gives a global another type than a library does,
  `check` uses the type of the library. Of two definition files, it uses the one whose path comes
  first. In both cases, it reports the other one (`duplicate-type`).
- **Nothing checks the code.** So a function with a body that is not empty is a finding
  (`definition-body`). `check` still reports mistakes in the annotations.
- **The definition files of a dependency do not count.** A file in `vendor/` gives the project its
  types, but no globals. To use its globals, name the dependency in `libs`.
- **The name after `@meta` has no effect.** `---@meta engine.sound` does not make a module for
  `require 'engine.sound'`.

#### Installed plugins

Without `neovim-plugins`, a `require` of a plugin that you installed is an
`unresolved-require` error. A configuration of Neovim uses such plugins, so it lists both:

```json
{ "libs": ["neovim", "neovim-plugins"] }
```

`check` and `lsp` then find the modules of each installed plugin, and know their types. They
ask the `nvim` on `PATH` for its folders, without your configuration, and look in these:

- `pack/*/start/*/lua` and `pack/*/opt/*/lua` below each folder of `packpath`, where
  `vim.pack` and most plugin managers put plugins
- `lazy/*/lua` below `stdpath('data')`, where lazy.nvim puts them

Those folders depend on `NVIM_APPNAME`. For a project that is a folder in `~/.config`, such as
`~/.config/work`, `nvl` uses the name of that folder. Any other project uses the variable.

- **The result depends on your computer.** So do not use this in a plugin that others
  install. There, a `require` of a plugin that its users may not have must stay an error.
- **An installed plugin counts, also when nothing loads it.** An example is one in `opt`
  without a `packadd`.
- **A module that two plugins have is an error** (`unresolved-require`) where the project
  requires it, because the plugins that you load decide which one runs. An example is a
  backup, such as `oil.nvim.bak`, beside `oil.nvim`.
- **A folder that your configuration adds to `runtimepath` is not found.** Name it under
  [`sources`](#libraries) in a library of your own.
- **Only `check` and `lsp` use it.** `nvl test` starts Neovim without your plugins, and a
  bundle keeps the `require`.

## Lock file: `nvelope.lock.json`

Each entry records what its dependency resolved to:

| Field                     | Meaning                                                        |
| ------------------------- | -------------------------------------------------------------- |
| `source`                  | The URL git cloned, such as `https://github.com/jrop/args.nvim`. |
| `ref`                     | The tag, branch, or SHA, as the manifest names it.             |
| `kind`                    | What `ref` turned out to be: `tag`, `branch`, or `rev`.        |
| `entry`, `root`, `exclude` | The build settings, copied from the manifest entry when it has them. |
| `commit`                  | The commit that was built, which `install` rebuilds to restore. |
| `built_with`              | The nvelope version that last built the files.             |
| `storage`                 | Always `fs`, which nvl 0.7 and older need to read the entry.   |
| `files`                   | Each file it wrote, relative to the project, → its sha256.     |
| `dependencies`            | What the dependency vendors itself, for [`ls`](#ls): alias path (`inner`, `inner/leaf`) → `source`, `ref`, and `commit`. Absent when it vendors nothing. |

`lock_version` is `1`, and a lock with any other version is rejected. An entry
accepts only the fields above, and `sha256`, which older releases recorded for a
dependency vendored as one bundle. `install` rebuilds such an entry. Commit
both files alongside `vendor/`.

### Merge conflicts

A lock with unresolved git conflict markers can be fixed by running `install`
with no spec. The manifest settles the lock, so only the manifest has to be
merged by hand. For example, suppose one branch moved `args` to `v0.1.2` and
another added `guard`, and the merged manifest asks for both:

1. Each side of the lock is read as a whole lock, and the base section of
   `diff3` style is dropped.
2. Each dependency keeps our entry while it still matches the manifest, and
   takes theirs otherwise, so `args` comes from one side and `guard` from the
   other. A dependency that neither side matches is resolved again.
3. The files either side vendored count as written by `install`, so the files
   only the losing side vendored are deleted.
4. A clean lock is written, ready to `git add`.

`install --frozen` fails on a conflicted lock, because a clean lock is always
a change. A manifest with conflict markers is rejected, because it records what
you asked for, and only you can merge that.

## Local overrides: `nvelope.local.json`

`nvelope.local.json` replaces dependencies for one machine, and changes neither
`nvelope.json` nor the lock. An example is a test of an edit to `guard.nvim`
that you did not commit:

```json
{ "dependencies": { "guard": "../guard.nvim" } }
```

The file has the same format as [`nvelope.json`](#manifest-nvelopejson), with
these rules:

- It may set only `dependencies` and `dev_dependencies`. Any other field is an
  error.
- Each alias must be in the same section of `nvelope.json`. Any other alias is
  an error.
- An entry replaces the `repo` and `ref` of the entry it overrides. It keeps
  that entry's `entry`, `root`, and `exclude`, unless it sets them itself.
- An entry without a ref names a folder, and nvelope links the files in it as
  they are now, without git. Its registry folder ends in `@worktree` instead
  of a commit.
- An entry with a ref is checked out with git, like any dependency.
- The override also replaces the repo where another dependency vendors it. An
  example is an override of `args`, which `guard` also vendors: both copies
  then come from the override.

Every command that changes `vendor/` first makes it match the lock, then
rebuilds each dependency that an override changes. `install` prints one
`built <alias> from nvelope.local.json` line for each of them.
[`unlink`](#unlink) puts back the locked files.
[`link`](#link) and `unlink` edit the file for you, and you can also edit it
by hand and run `nvl install`. `bundle` and `install --frozen` refuse to run
while an override is in place. Pass `--force` to `nvl bundle` to bundle the
overridden tree. `nvl init` adds the file to `.gitignore`.

## Dependencies

Every dependency is a git repository, built from source by the installed
nvelope. A manifest entry is a string or an object.

**A string** is a repository with an optional ref:

| String                    | Clones                                         |
| ------------------------- | ---------------------------------------------- |
| `owner/repo[@<ref>]`      | `https://github.com/owner/repo`                |
| `../path[@<ref>]`         | The folder at that path from the project       |
| `<git url>[@<ref>]`       | Any URL or path git can clone, as written      |

A path that starts with `./` or `../` is relative to the project. The manifest
and lock keep it as written, so it works on any machine that has the same
folders side by side. An example is `../dep.nvim@main` in a project whose
checkout sits beside `dep.nvim`. Like any dependency, it is built from a
commit, so uncommitted changes in that folder are not vendored.

The ref is an `@` in the **last path segment** only. An example is
`git@host:me/dep.nvim@v1.0.0`: the first `@` belongs to the location, and the
ref is `v1.0.0`.

The first `install` decides what kind of ref it is, and the lock records the
answer, so later syncs need no remote:

| The ref is                         | It is treated as | `update` moves it to       |
| ---------------------------------- | ---------------- | -------------------------- |
| A full commit SHA (40 or 64 hex)   | a rev            | nowhere; it stays pinned   |
| A tag on the remote                | a tag            | the newest stable tag      |
| Otherwise, a branch on the remote  | a branch         | the branch's current head  |

A tag wins over a branch of the same name, as it does in git. A ref that is
neither fails with `<ref> is neither a tag nor a branch of <url>`. The
manifest keeps the string as written, except that `update` replaces a tag
with the newer one.

**An object** is the same dependency with build settings. `install` writes
one whenever `<entry>`, `--root`, or `--exclude` was given:

```json
{ "repo": "owner/dep.nvim", "ref": "main", "entry": "dep.core", "root": "src", "exclude": ["**/_test/**"] }
```

| Field      | Meaning                                                                       |
| ---------- | ----------------------------------------------------------------------------- |
| `repo`     | Required. The same forms as a string, without the ref.                        |
| `ref`      | A tag, branch, or SHA, resolved as above. With none, the newest stable tag is used and recorded. |
| `entry`    | The module that a `require` of the dependency returns. Without it, a table of loaders. |
| `root`     | The source root in the repository, as `bundle --root`. The default is `lua`.   |
| `exclude`  | Globs to skip, as `bundle --exclude`.                                         |

"Newest stable tag" means the highest tag named exactly `vX.Y.Z` or `X.Y.Z`,
so `v0.10.0` is newer than `v0.2.0`. A pre-release such as `v0.11.0-rc1` is
skipped, and so is any other name that holds a version, such as
`artifact-v1.0.0`.

### How a dependency is built

A dependency is built from a checkout of its commit, build scripts included,
with the entry's `entry`, `root`, and `exclude`, which mean what they mean for
[`bundle`](#bundle). So no `entry` means a registry. Of the dependency's own
`nvelope.json`, only `name` and its two dependency sections are read: its
runtime dependencies are built too, and its dev dependencies are left out.
Every build setting comes from the consumer's entry. A repository without the
file is built as it is, so any Lua repository can be vendored, whether or not
it uses nvelope.

A dependency's checkout can also name the file `nvim-bundle.json`, and its
lock `nvim-bundle.lock.json`, because nvelope had that name before and an old
tag keeps its files.

Every vendored file silences its diagnostics. See
[Why vendored files silence their diagnostics](explanation.md#why-vendored-files-silence-their-diagnostics).

The default alias is the first segment of `entry`, else the one package under
the root. An example is `entry = "plenary.async"`, which vendors as
`vendor/plenary.lua`; `--as` picks another name.

### Vendored files

`install` writes one registry file per module, so two dependencies that vendor
the same library at one commit share its files on disk and one instance in
memory. An example is two plugins that both vendor `canvas.nvim` at one
commit: the project's registry holds canvas's modules once.

The layout has two parts:

1. **`lua/<name>/vendor/<folder>/<path>`** holds one module, at
   its path below the dependency's source root. `<folder>` names where the
   source came from: the repository URL without its scheme, one folder per
   segment, with `@` and the commit's first 12 hex digits after the last
   one. A URL without a host, such as `file:///src/dep`, starts with its
   scheme instead (`file/src/dep@…`). In every folder and file name, `.`
   becomes `+`, because `require` reads `.` as `/`, and any other character
   outside `[A-Za-z0-9_-]` is percent-encoded. An example is
   `https://github.com/jrop/img.nvim` at `701d339208b7…`, whose `lua/img.lua`
   is `vendor/github+com/jrop/img+nvim@701d339208b7/img.lua`.
2. **`lua/<name>/vendor/<alias>.lua`** is a shim. With an entry, it returns
   the entry's registry module. Without one, it returns
   `<folder>/@index.lua`, a table of loaders, as a registry bundle does. A
   shim executed as the script, e.g. with
   `nvim -l lua/<name>/vendor/<alias>.lua`, runs the entry's registry file as
   the script, and that file prepends `./lua` to `package.path`, and in Neovim
   also `.` to `runtimepath`, so a run from the project's root can find the rest
   of the registry. `luajit` runs a shim in the same way.

A registry module's requires of other modules name their registry files,
e.g. `require '<name>.vendor.github+com.jrop.img+nvim@701d339208b7.img.util'`.
The name follows the module id, so `dep/init.lua` is required as `….dep`,
unless a `dep.lua` shadows it.

A registry file keeps the module's code on the source file's own lines, so an
error names the line of `lua/img.lua` that raised it. Its loader sits on the
first line, before the module's first line. It caches the module in
`package.loaded` under `nvelope/2:<url>@<commit>:<path>`, so two
registries that hold the same module share its instance. Only the script
receives `arg`; every other module receives an empty table.

The dependency's own `nvelope.json` decides what it vendors. Each of its
runtime dependencies is built from source at the commit its lock records, and
its own vendored copies are left out of its build. An example is a dependency
that vendors `inner`: `install` builds `inner` from source, so the registry holds `inner`'s modules, and the
dependency's `require '<its name>.vendor.inner'` links to them.

The lock records the sha256 of every file of each dependency, its shim
included. `install` with no spec checks those hashes, and restores a
dependency whose files were edited or deleted. A restore rebuilds the locked
commit and accepts the output, so a newer nvelope can restore a dependency
that an older one built. Every command that changes
`vendor/` deletes each file there that the lock does not record, besides
`vendor/.gitignore`, and the folders that this leaves empty.

A shim is a file named after its alias, and every registry file lives in a
folder named after its repository, so the two share `vendor/` without
colliding.

### Dev dependencies

A dev dependency is a dependency that a project needs only while it is
developed, such as a test runner. It is vendored like any other, to
`lua/<name>/vendor/<alias>.lua`, and `remove`, `update`, `outdated`, and
`install` with no spec treat it the same way. Builds tell the two apart: no
build of the project includes its dev dependencies.

An example is guard.nvim, which lists `test` under `dev_dependencies`:

1. guard's checkout holds `lua/guard/vendor/test.lua` once it is installed, so
   its own specs can require it.
2. `nvl publish` and `nvl bundle` in guard's checkout leave that file out.
3. `nvl install jrop/guard.nvim` in another project reads guard's
   manifest and leaves the file out too, so that project's `vendor/guard.lua`
   contains no test runner.

Only the dev dependencies under the build's root are left out, because a file
outside the root is never bundled. A library module that requires its own dev
dependency keeps a host `require`, which fails in a consumer as any missing
module does; listing a dependency as dev is a promise that the library does
not use it.

#### Files that git ignores

In a project with a [`publish`](#publish) key, `vendor/.gitignore` ignores the whole folder,
and itself. Users get those files from a release, and `nvl install` restores them in a
clone. The outputs of build scripts are beside your own files, so add them to the
`.gitignore` of the project yourself. `install` names each one that is not there yet.

Any other project commits what its users need, and only the dev dependencies stay out of
git:

A dev dependency is only for developing the project, so git ignores its files,
and each developer and CI job restores them with `nvl install`. Every command
that changes `vendor/` writes `lua/<name>/vendor/.gitignore`, which lists each
dev dependency's shim and the registry files that only dev dependencies reach,
one path per line, anchored to `vendor/`. The list never holds the generated
[virtual module](#virtual-modules) files under `nvl/`, because the source
requires them at run time:

```text
# Written by `nvl install`: the files only development uses.
/github+com/jrop/test+nvim@ad7f531c963a/test/assert.lua
/github+com/jrop/test+nvim@ad7f531c963a/test/cli.lua
…
/test.lua
```

A file that a runtime dependency also reaches stays tracked. An example is a
library that both `test` and a runtime dependency vendor at one commit: its
registry files are not listed, because the plugin needs them at run time.

The list lives in `vendor/`, which nvelope owns, so it never touches the
project's own `.gitignore`. Folder names hold commits, so the list changes with
every update, and nvelope rewrites it rather than relying on a pattern.

## LuaJIT syntax

nvelope reads Lua 5.1 and the syntax that LuaJIT adds to it. `check`, `fmt`, and `lsp` need no
setting for it. Which program can run it depends on its LuaJIT:

| The code runs in                                                   | The newest syntax |
| ------------------------------------------------------------------ | ----------------- |
| Neovim 0.13 or newer, with LuaJIT                                  | works             |
| Neovim 0.12 or older                                               | needs lowering    |
| the LuaJIT inside `nvl`: a build script, and a spec or a file of a project without `neovim` in `libs` | works |

**Lowering** writes the same code in Lua 5.1, the language that every Neovim build loads.
[`publish`](#publish), [`bundle`](#bundle), and [`install`](#install) lower what they write,
and [`test --lower`](#test) lowers a temporary copy. These parts are lowered:

| Syntax                                          | Example                      | Becomes |
| ----------------------------------------------- | ---------------------------- | ------- |
| Safe navigation                                 | `a?.b.c`                     | `((a ~= nil or nil) and a.b.c)` |
| Default for nil                                 | `a ?? 80`                    | `(a == nil and 80 or a)` |
| Ternary                                         | `ok ? 1 : 2`                 | an expression with the same value |
| Short functions                                 | `x -> x + 1`, `\|x, y\| -> x * y`, `\|x\| -> do … end` | `function(x) return x + 1 end` |
| Constants                                       | `const width = 80`           | `local width = 80` |
| Compound assignment                             | `x += 1`                     | `x = x + (1)` |
| `continue`                                      | `if done then continue end`  | a `break` out of an inner block |
| Operators from C                                | `&&`, `\|\|`, `!=`, `!`    | `and`, `or`, `~=`, `not` |
| Bitwise operators                               | `a & b`, `a << 2`            | calls of the `bit` module, which every Neovim build has |
| Numbers and escapes                             | `0b101`, `1_000`, `\x`, `\z`, `\u{}` | the same value in Lua 5.1 |

The rest of the module keeps the layout its author gave it. Lowering can put an expression that
spans several lines on fewer lines.

`?.` and `??` have the short forms above only after a local. The `??` form also needs a
default that is `false` or can only be true, such as a number, a string, or a table. Any other
left side or default, such as `t.x ?? 80` or `a ?? f()`, becomes a function that is called at
once. So does a call that gives several values, as in `local a, b = t?.f()`, or that is a
statement. One function takes a whole chain with its default, such as
`opts?.ui?.width ?? 80`. It costs more in a loop that runs often, so give the value a name
first: `const x = t.x`.

A `const` name cannot be declared or assigned again anywhere below it in its scope, not even as a
parameter. A `local` that hides another `local` still works.

`?.` also goes before an index, a call, and a method: `list?.[1]`, `done?.()`, and
`name?.:upper()`. It skips the rest of the chain only for nil.

In a ternary, put parentheses around a method call before the `:`, as in
`loud ? (name:upper()) : name`. Without them, LuaJIT reads the `:` as part of the call.

Lua 5.1 has no form for `goto`, labels, 64-bit integers (`1LL`), and imaginary numbers (`1i`).
A command that lowers code stops at one, and names the place.

## Types

A types module checks a value against a LuaCATS class or alias at runtime.
The annotations are the only definition of each type. A build script writes
the module with the [built-in module](#built-in-modules) `nvl.types`:

```lua
-- lua/myplugin/types.build.lua
return require('nvl.types').generate()
```

`generate()` returns the source of the module that the script writes, here
`myplugin.types`. It reads the `.lua` files under `lua/`, finds each check
through a local that requires that module, and writes a checker for each class
that a check names. Code then requires the module:

```lua
--- @class (exact) myplugin.Opts
--- @field name string
--- @field mode? 'n'|'v'
--- @field keys table<string, fun()>

const types = require 'myplugin.types'

function M.setup(opts)
  const checked = types.check(opts, 'myplugin.Opts')
  vim.keymap.set(checked.mode ?? 'n', 'gz', M.open)
end
```

`types.check(value, name, what)` returns `value` itself when it matches.
Otherwise it raises an error that lists each mismatch. It also raises when
the module does not hold the type `name`. For the editor, `check` returns the
type that `name` names. `name` can be any type that a check can test, such as
`'string'`, `'string[]?'`, or `'myplugin.Opts|integer'`.

For `nvl check`, the argument has that type after the call too, so a check can
stand alone:

```lua
--- @param opts unknown
function M.setup(opts)
  types.check(opts, 'myplugin.Opts')
  vim.keymap.set(opts.mode ?? 'n', 'gz', M.open)
end
```

To get a result in place of an error, call it through `pcall`:
`const ok, err = pcall(types.check, value, 'myplugin.Opts')`. `nvl build`
finds the name in this form too. The message then has no location,
because `pcall` is the caller.

`nvl build` must see the name in each check. A variable can hold the function,
as in `const check = types.check`, and `pcall` or `xpcall` can call it. Any other
use, such as passing `types.check` to a function of your own, fails the build,
and the error gives its line.

`what` is optional. It names the value in the error, in place of the type
name. An example is `types.check(opts, 'myplugin.Opts', 'setup opts')`, whose
error reads `setup opts: .name: expected string, got 1`.

`types.check_list(value, name, what)` checks that `value` is a list whose
items each match `name`, and returns `value`. For the editor, it returns a
list of the type that `name` names, so a list needs no alias of its own. An
error names the value `name[]` when `what` is not given, as in
`myplugin.Item[]: [2].id: expected integer, got "x"`. Like `check`, it can be
called through `pcall`.

`types.check_json(text, name, what)` decodes the JSON `text` and checks the
result as `check` does. JSON `null` becomes nil, so an optional field accepts
it. Text that is not JSON raises an error of the same form, as in
`gh output: invalid JSON: Expected value but found T_END at character 1`.
When `text` is nil, such as the output of a command that wrote nothing, the
error reads `gh output: expected JSON text, got nil`.
`types.check_json_list(text, name, what)` does the same and checks the result
as `check_list` does, so a `null` item is reported as a hole.

Both functions decode with the host that the code runs in, so they need the
library `neovim` in [`libs`](#libraries). The decoder is then
`vim.json.decode`. Without that library, `nvl build` writes neither function,
and it fails at each check that calls one. Such a project decodes the text with
a library of its own, and gives the result to `check`. When `install` builds a
dependency, the `libs` of your project decide, because the dependency runs where
your project runs.

A mismatch error starts with the location of the call, then the type name. One
problem fits on one line. Several problems are sorted by path, one per line:

```text
lua/myplugin/init.lua:11: myplugin.Opts: 2 problems:
  .color: unexpected key
  .name: expected string, got 1
```

When a value matches no alternative of a union, the error reports the
problems of one alternative when it can choose one:

- It chooses the only alternative whose problems are inside the value, such
  as the one table alternative of a table. For `my.Circle|string` and the
  value `{ r = 'x' }`, the error is `.r: expected number, got "x"`.
- When each class of the union declares one field as a different literal,
  it chooses the class whose literal the value has. For
  `my.Circle|my.Square`, where `kind` is `'circle'` or `'square'`, the value
  `{ kind = 'square', r = 2 }` gives `.r: unexpected key` and
  `.side: expected number, got nil`.
- Otherwise it names the whole union. For `integer|'auto'` and the value
  `1.5`, the error is `expected integer|'auto', got 1.5`. An alias is its
  type, so `my.Mode` gives `expected 'n'|'v', got "x"`.

A path is `.name`, `["other key"]`, or `[1]`. A tail call such as
`return types.check(...)` has no location, because Lua drops the caller's
frame.

Supported annotations:

- `@class` with fields, parents (`: Base`), and the `(exact)` modifier. A class
  accepts keys it does not declare, and `(exact)` rejects them.
- `@field` with a name, a quoted key (`["key"]`), a number key (`[1]`), or an
  index type (`[string]`). A trailing `?` makes the field optional. Access
  modifiers such as `private` are ignored.
- `@alias`, on one line or with `---|` alternatives.
- Annotations are read from lines that start with `---`. A line in a
  multi-line string that starts with `---@class` is read too.
- In a type: `any`, `unknown`, `nil`, `boolean`, `number`, `integer`, `string`,
  `table`, `function`, `thread`, `userdata`, `lightuserdata`, unions (`A|B`),
  optional types (`T?`), arrays (`T[]`), `table<K, V>`, shapes
  (`{ k: T, k?: T, [K]: V }`), tuples (`[A, B]`), string, number, and boolean
  literals, parentheses, and `fun(...)`. A function type checks only that the
  value is a function.
- An array checks each index from 1 to the largest, as `table.maxn` gives
  it, so a hole such as `{ [1] = 'a', [3] = 'c' }` reports
  `[2]: expected string, got nil`.

These forms cannot be checked, so the build fails when a check reaches one:
a generic class or alias, any class modifier other than `(exact)`,
and a generic type other than `table<K, V>`. A table whose fields come from its
constructor, with no `@field` lines, has no fields to check.

The types module is generated Lua: the combinators that `nvl` carries, then one entry per type that a literal
`check` name writes or reaches, written as the combinator calls that make its checker:

```lua
entries['myplugin.Opts'] = t.record('myplugin.Opts', {
  mode = t.optional(t.union(t.literal 'n', t.literal 'v')),
  name = t.string,
}, { exact = true })
```

The module holds only what the project uses. An example is a project whose one
check is `types.check(name, 'myplugin.Name')`, where the alias is `string`: its
module has `t.string` and `check`, but no other combinator and no `check_list`.
A first call of another function, such as `types.check_list`, therefore needs
`nvl build` before it runs. When the code uses the module in a way that does not
show which function it reads, such as `return types`, the module holds every
function.

The runtime has these combinators:

- a checker for each built-in type, such as `t.string`, `t.integer`, or
  `t['nil']`. A `fun(...)` type is `t['function']`.
- `t.literal(value)`, for `'n'`, `42`, or `true`.
- `t.record(text, fields, opts)`, for a class, a table literal type such as
  `{ x: number }`, a tuple, or `table<K, V>`. Errors name it by `text`: the
  class name, or the type as written. `opts` holds `exact`, and `key` and
  `value` for a `[K]: V` field.
- `t.array(item)` for `T[]`, and `t.optional(inner)` for `T?`.
- `t.union(...)`, for `A|B`.
- `t.ref(name)`, for a field that names another class or alias.
- `t.refined(name, inner)`, for a refined name. It runs `inner`, the type's
  checker, then the predicate that `types.refine` stored. A refined class
  has no `inner`.

An alias is its type, with no combinator of its own. `t.ref` finds its
checker when the check runs, so a class can name itself. The
module reads no source file at runtime. A name it does not hold raises
``unknown class or alias '<name>': run `nvl build` after adding a check``, after
the location of the call.
Literal strings are written with single quotes in the checkers and in their
errors.

A union of tables reports the problems of the one alternative that the value
does not rule out. A value rules out an alternative when it has another type,
or when one of its literal fields holds another value. An example is
`my.Circle|my.Square`, whose classes declare `kind: 'circle'` and
`kind: 'square'`: a table with `kind = 'square'` reports only the problems of
`my.Square`.

Build behavior:

- The build fails when a check names a class that is unknown or cannot be
  checked, or passes a name that is not a string literal. The error names the
  file and line of the check, as in
  `nvl: lua/myplugin/types.build.lua failed: lua/myplugin/init.lua:4: myplugin/init.lua:3: field 'inner' of myplugin.Bad: unknown type 'myplugin.Missing'`.
  It reads every check, including one in a branch that a bundle removes.
- A bundle bundles the module as any other module, and a dependency builds
  its own.
- `nvl.types` was `<name>.vendor.nvl.types` up to nvl 0.8. A build script with the
  old name fails, also one of a dependency, and the error says the new name.

### Refinements

`types.refine(name, predicate, expects)` adds a test that a type cannot
express, such as a range or a non-empty string. `name` names an alias or a
class, `predicate` takes the value and returns true when the value is
allowed, and `expects` describes an allowed value in the error:

```lua
--- @alias myplugin.Port integer

types.refine('myplugin.Port', n -> n >= 1 && n <= 65535, 'a port in 1..65535')

--- @class (exact) myplugin.Opts
--- @field port? myplugin.Port
```

`types.check({ port = 0 }, 'myplugin.Opts', 'setup opts')` then raises
`setup opts: .port: expected a port in 1..65535, got 0`. The editor infers the
predicate's parameter from `name`, so `n` above is an `integer`.

- **A refined alias** runs the check of its type first, then the predicate.
  So the predicate gets only a value of the right type, and `{ port = 'x' }`
  gives `.port: expected integer, got "x"`.
- **A refined class** runs the predicate alone, and the build writes no field
  checks for it. Use this for an object that its own module makes, such as
  `types.refine('myplugin.Path', Path.is, 'a path from myplugin.path()')`,
  where `Path.is` compares the metatable. The predicate should not read
  fields, because it gets a value of any type.
- **A refined key**, as in `table<myplugin.Name, true>`, gives an error such
  as `[""]: key expected a non-empty name, got ""`.

Every refinement must run before the first check that reaches its name.
Call `refine` at the top level of the module that defines the type. A module
whose class names a refined type of another module requires that module,
even when it uses nothing else from it. A check that reaches a refined name
before its `refine` has run raises
``myplugin.Port is refined, but types.refine('myplugin.Port', ...) has not run``.

The build reads `refine` calls as it reads checks: the name must be a string
literal, and an unknown name fails the build with the file and line of the
call. A name that only `refine` names gets a checker too.

## Built-in modules

A module id that starts with `nvl.` names a module inside `nvl`. It exists only while
`nvl` runs the code, so it has no file, and a plugin's own code cannot use it. `check`
knows the types of each one, and reports a `require` of one in any other place. `bundle`
fails on it.

| Module            | Exists in                                          | Supplies                                     |
| ----------------- | -------------------------------------------------- | -------------------------------------------- |
| `nvl.types`       | a build script                                     | `generate()`; see [Types](#types)            |
| `nvl.test`        | a spec                                             | the cases and the assertions; see [`test`](#test) |
| `nvl.test.neovim` | a spec of a project with `neovim` in `libs`        | `Nvim` and `drain`; see [`test`](#test)      |

Code that runs in the LuaJIT inside `nvl` can use the newest [LuaJIT syntax](#luajit-syntax).

## Virtual modules

A module id of the form `<name>.vendor.nvl.<kind>` is reserved for nvelope.
Nvelope supplies both its development implementation and its build-time
evaluation. The virtual modules are `build` and `embed`. A project lists the ones
that it uses in `nvelope.json`:

```json
{ "name": "myplugin", "virtual": ["embed"] }
```

Development behavior for every module:

- `nvl install` writes `lua/<name>/vendor/nvl/<kind>.lua` for each listed module,
  and deletes the file of one that is no longer listed.
- `check` and `bundle` report a `require` of one that is not listed, and say what to
  add.
- Each file is a real development implementation, not a no-op.
- Git tracks the files: `vendor/.gitignore` does not list them, so a fresh
  clone runs without `nvl install`. In a project with a [`publish`](#publish) key, git
  ignores them, and a release holds them.
- `nvl install` restores a missing or edited file, and reports it as
  `restored virtual module <kind>`. `install --frozen` fails on one instead.
- `nvl bundle` skips the generated development files, and `nvl publish` puts the real
  version and commit in the one of `build`.

### `build`

`<name>.vendor.nvl.build` exposes build metadata:

```lua
const build = require 'myplugin.vendor.nvl.build'

return {
  mode = build.mode,
  version = build.version,
  commit = build.commit,
}
```

The development implementation reports `mode = 'development'`,
`version = 'dev'`, and `commit = 'dev'`.

A production build reports `mode = 'production'`. It runs
`git describe --tags --always --dirty` from the project root for `version`,
and removes a leading `v` before a digit, so tag `v0.2.0` reports `0.2.0`.
It reads the full current commit SHA for `commit`. Outside a git repository,
it reports `version = '0.0.0'` and `commit = 'unknown'`.

A bundle holds the production module as a
[constant module](#constant-modules), so each read of `mode`, `version`, and
`commit` becomes a string literal before dead-code removal. A branch such as
`if build.mode == 'production' then ... end` therefore disappears from a
production bundle. The bundle fails when the binding reads an unknown field,
as in `myplugin.vendor.nvl.build has no field arch`, or assigns to a field.

### `embed`

`<name>.vendor.nvl.embed` makes a file available to source code:

```lua
const embed = require 'myplugin.vendor.nvl.embed'
const query = embed.text 'queries/highlights.scm'
```

`embed.text(path)` takes one literal string path, relative to the project
root. The project root is the folder holding the nearest `nvelope.json` above
the source root, or the parent of a source root named `lua` when there is no
manifest, or the source root itself otherwise.

The development implementation returns the file contents from disk.

Build and install behavior:

- The build transform follows a local binding such as
  `const embed = require 'myplugin.vendor.nvl.embed'`.
- `embed.text('literal')` becomes a Lua string literal with the file contents,
  encoded on one line so line numbers stay intact.
- The build fails when the file is missing, the path is not a literal string,
  or the local binding calls a method other than `text`.
- Calls inside a branch removed by dead-code elimination do not read assets.
- Installed dependencies are evaluated the same way,
  so a consumer never needs their asset files at runtime.

## Module ids

Every `.lua` file below the source root becomes a module. The id is derived by
removing the `.lua` suffix and replacing directory separators with dots:

| File                                                        | Module id       |
| ----------------------------------------------------------- | --------------- |
| `lua/myplugin.lua`                                          | `myplugin`      |
| `lua/myplugin/core.lua`                                     | `myplugin.core` |
| `lua/myplugin/init.lua`                                     | `myplugin`      |
| `lua/myplugin/init.lua` when `lua/myplugin.lua` also exists | `myplugin.init` |
| `lua/init.lua`                                              | `init`          |

`lua/foo.lua` shadows `lua/foo/init.lua` for `require 'foo'`, so the directory's
init file remains addressable as `foo.init`. A root `lua/init.lua` becomes
`init` because there is no parent module name to attach it to.

Two files can map to the same id when dots are used in filenames. For example,
`lua/a/b.lua` and `lua/a.b.lua` both become `a.b`. The bundler rejects that
layout with `module id collision`.

## Generated bundle

The generated file defines a module table named `__mods` and returns either the
named module's value or, with no module, a registry table keyed by module id.

- Every module is written as Lua 5.1, the language every Neovim build loads. See
  [LuaJIT syntax](#luajit-syntax).
- Each module is stored as a function named after a hash of its code,
  `__mods._<hash>`, where `<hash>` is 32 hex digits. Identical modules of one
  package share one function; see
  [Why bundles share identical modules](explanation.md#why-bundles-share-identical-modules).
- A resolved `require 'myplugin.util'` becomes a direct call to that function,
  `__mods._<hash>("myplugin.util")`, which passes the id to the module's `...`.
- A call the linker cannot resolve remains a host `require` call.
- A bundled module is evaluated at most once per Lua state and caches its
  value in `package.loaded` under `nvelope/1:<hash>`, with the hash
  from its name, so every bundle shares it. So executing the same file again, for example
  with `nvim -l` and then `require`, reuses every library module, and two
  bundles that vendor the same build of a library load it once; see
  [Why bundles share identical modules](explanation.md#why-bundles-share-identical-modules).
- A file executed again evaluates its entry again, outside the cache and with
  an empty `arg`, because the entry's value from the earlier execution may not
  exist yet. State local to the entry is therefore not shared, as with
  `require` on the source; see
  [Why a file executed again shares its modules](explanation.md#why-a-file-executed-again-shares-its-modules).
- A require cycle raises `loop or previous error loading module '<name>'`.
- A bundle that returns a module evaluates that module, and only what it
  statically requires, when it is required. Installing `bundle myplugin`'s
  output as `lua/myplugin.lua` makes `require 'myplugin'` behave as it did for
  the source tree.
- A registry contains one loader per bundled module:

  ```lua
  const bundle = require 'myplugin'
  const myplugin = bundle['myplugin']()
  const core = bundle['myplugin.core']()
  ```

- The registry is lazy: creating it evaluates no modules, and calling a loader
  evaluates that module at most once. A loader returns the module's value as a
  static call would.
- A module with no return value yields `true`, exactly as `require` yields for
  the source, whether it is reached by a static call, a loader, or `require`
  on the bundle.
- Indexing the registry with a literal id lets the language server use the
  module's type. This is less ergonomic than a callable `bundle('id')`, but the
  call form would need a written return type for every module; see
  [When to choose a registry](explanation.md#when-to-choose-a-registry).
- In both shapes the bundle's modules are private: the host caches only the
  bundle itself under the bundle's name, and the module cache under a key that
  is not a module name.
- The header records the shape as `-- returns: <entry>` or
  `-- returns: registry`.
- Every module except the returned one sees `arg` as an empty table, so a
  library's own main guard never runs. In a registry, every module sees it.
  `debug.getinfo` reports the bundle file for every module; see
  [Why libraries see an empty `arg`](explanation.md#why-libraries-see-an-empty-arg).

With `--bin`, the file also starts with the shebang
`#!/usr/bin/env -S nvim --clean -l` and a modeline, and carries the executable
bit. The returned module decides whether it is the main script, so executing
the file runs its own `main` guard and requiring it returns its exports.

See [How static linking works](explanation.md#how-static-linking-works) for the
reason behind these rules.

## Validation

The bundler stops before writing a bundle when:

- The named module is not in the bundle, because no file maps to it or because
  it is excluded.
- `--bin` is given without a module.
- No module is named, no `--out` is given, and the root does not hold exactly
  one package.
- A module has a syntax error. The error names the source file.
- A module uses syntax that Lua 5.1 cannot express: `goto`, labels, or
  64-bit integer (`1LL`) or imaginary (`1i`) literals. The error names the
  source file.
- The output path is inside the source root.
- Two files map to the same module id.
- An `--exclude` glob is invalid.
- A virtual module call has a missing asset, a non-literal path, an unknown
  method or field, or assigns to a field.
- A `types` call names a class or alias that is unknown or cannot be checked,
  or names it with something other than a literal string.
- A module reads a field that a constant module does not have, or assigns to
  a constant module.

Every command that reads `nvelope.json` or `nvelope.lock.json` stops
before changing anything when either file is not valid JSON or does not match
its class. The error names the file and lists each problem with its path, for
example `nvelope.json: .dependencies.dep.repo: expected string, got nil`.

Byte-order marks and shebangs are removed from module sources, and a missing
final newline is added. The line of a shebang stays, but empty, so the line numbers
do not change.
