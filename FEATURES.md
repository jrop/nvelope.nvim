# Features

Owner of every entry: jrop. "The sibling plugins" are the maintainer's other
Neovim plugins, such as morph.nvim, canvas.nvim, and guard.nvim.

## Product features

### Dependencies

- A plugin ships its own copy of each library it uses, under the plugin's own
  name, so its users install one plugin and nothing else (consumers: the users
  of the sibling plugins).
- Any git repository with Lua code can be a dependency, at a tag, a branch, or
  a commit, whether or not its author uses nvelope (consumers: the sibling
  plugins).
- An author chooses what a dependency gives back: one of its modules, or a
  table of loaders for all of them (consumers: the sibling plugins).
- A dependency that only development needs, such as a test runner, never
  reaches a user of the plugin, and git ignores its files (consumers: the
  sibling plugins, for test.nvim).
- An author lists the dependencies, sees which ones have a newer version, moves
  them to it, and removes them (consumer: jrop).
- An author tries a local change to a library inside a plugin that uses it,
  without a change to what the plugin records (consumer: jrop).
- Two dependencies that bring the same library at the same commit share one
  copy, on disk and in memory (consumers: minimap.nvim, startup.nvim, and
  tuis.nvim, which get canvas.nvim or img.nvim by more than one way).

### Releases

- An author keeps only what they write on one branch, and users install plain Lua with every
  dependency and generated file from another (owner: jrop, 2026-12-27, consumers: the sibling
  plugins once they move to it).
- An author releases a fix of an old version without a change to what the newest users get,
  and lets people try a version before its release (owner: jrop, 2026-12-27, consumers: the
  same).
- An author sees what a release changes, and writes its message, before anything happens, and
  sends it to others in a step of its own (owner: jrop, 2026-12-27, consumer: jrop).

### Bundles

- A plugin or a library becomes one Lua file, which returns one module or a
  table of loaders (consumer: none since nvelope is no longer Lua, 2026-12-26).
- A command-line program becomes one file that Neovim runs (consumer: none since
  nvelope is no longer Lua, 2026-12-26).
- A bundle can fix the value of a global when it is built, and the code that
  the value makes unreachable is left out (consumer: none since nvelope is no
  longer Lua, 2026-12-26).
- A module can read a file of the project as text, from disk during
  development and from inside the bundle after it (consumer: none since nvelope is
  no longer Lua, 2026-12-26).

### Generated code

- A project writes a Lua module from a script, and the result is an ordinary
  file that the project commits (consumers: canvas.nvim, hot.nvim, img.nvim,
  minimap.nvim, mise.nvim, morph.nvim, range.nvim, screenshot.nvim, test.nvim,
  tuis.nvim).
- A project checks a value at run time against a type that its annotations
  already declare, with an error that names the wrong field (consumers: the
  same plugins). The check then knows the type of that value, also without a new variable
  (owner: jrop, 2026-12-29).
- An author's generated files follow the code: a save in the editor writes them, and the check
  warns about an old one (owner: jrop, 2026-12-29, consumer: projects that check values at run
  time, where a new check needs new generated code).
- A project adds a test that an annotation cannot express, such as a range
  (consumers: canvas.nvim, hot.nvim, mise.nvim).

### Checking and formatting

- An author checks a project's types and its style from the command line, with
  no language server and no other tool (consumers: the sibling plugins, and
  their CI).
- The check separates errors from warnings. Only errors fail it, unless the
  project asks for more (consumers: nvelope and tuis.nvim, which ask for more).
- A project chooses which kinds of findings are errors, warnings, or off, and the check says
  how many are off. The defaults stay strict (owner: jrop, 2026-12-29, consumers: existing
  projects that start to use the check).
- An editor completes and explains the project's settings, from a schema that comes with each
  release (owner: jrop, 2026-12-29, consumer: jrop).
- An author sees only findings in the quickfix list of `:make`, because `nvl check`
  writes its summary to stderr (owner: jrop, 2026-12-29, consumer: jrop).
- An author states each call that a callback has to take, such as an error or a
  result, and a test of one value says what the other is (owner: jrop, consumer:
  tuis.nvim).
- An author passes a function without annotations to a generic function, and the check
  learns the result from what that function does (owner: jrop, 2026-12-28, consumer: the
  planned async library).
- An author writes the functions in a table for a generic function without annotations, and
  the check gives them types from the other fields. A table of props is also checked when
  the component is generic (owner: jrop, 2026-12-28, consumer: the pickers in tuis.nvim).
- An author makes an object of a class with type parameters without a cast (owner: jrop,
  2026-12-28, consumer: the planned async library).
- An author learns where other code can run in the middle of a function, and
  where a function that waits cannot be used (owner: jrop, 2026-12-23. No sibling
  plugin suspends a coroutine yet).
- An author sees the findings in the editor, and the type of the name under the cursor,
  while the code is being written and before it is saved (owner: jrop, 2026-12-23 and
  2026-12-29, consumer: nvelope's own `.nvim.lua`).
- Half-written code in one file does not change the findings that the editor shows in the
  files that the author does not edit (on 2026-12-29, one incomplete line in tuis.nvim gave
  20 false warnings in 14 other files).
- An author sees correct colors for the code and its annotations, also for syntax that the
  editor does not know (owner: jrop, 2026-12-27, consumer: the author's editor).
- An author reads what a type, a name, or a tag in an annotation means (owner: jrop,
  2026-12-27, consumer: the author's editor).
- An author sees the parameters of the call that they write (owner: jrop, 2026-12-25,
  consumer: the author's editor).
- An author goes from a name to the place that defines it (owner: jrop, 2026-12-25,
  consumer: the author's editor).
- An author sees the other uses of a variable or a field in the file, and which of
  them write it (owner: jrop, 2026-12-25, consumer: the author's editor).
- An author sees each place in the project that uses a variable, a global, a field, or a type,
  also one that Neovim or a dependency defines (owner: jrop, 2026-12-30, consumer: the author's
  editor).
- An author applies the fix of a finding in the editor, to text that is not saved yet (owner:
  jrop, 2026-12-30, consumer: the author's editor).
- An author gives a variable, a global, a field, or a type another name in every file and
  comment that uses it, unless the new name is taken (owner: jrop, 2026-12-26,
  consumer: the author's editor).
- An author formats the file in the editor before it is saved, and sees a list of the
  functions, types, and fields in it (owner: jrop, 2026-12-26, consumer: the author's
  editor).
- An author sees code that runs but cannot mean what it says, such as a comparison that is
  always false or code that never runs, and uses of what a type marks as private or
  deprecated (owner: jrop, 2026-12-26, consumers: the sibling plugins).
- An author's findings and formatting leave out the folders that other tools fill,
  such as `target/` and `node_modules/` (owner: jrop, 2026-12-26, consumer:
  nvelope, whose Rust build holds Lua files of LuaJIT).
- An author learns that two files give one type different meanings (owner: jrop,
  2026-12-28, on trial, consumer: the sibling plugins).
- An author gets the names that fit at the cursor while the line is still
  incomplete: fields, methods, the keys that a table can still have, variables,
  globals, and the modules that a `require` can load (owner: jrop, 2026-12-25, consumer:
  nvelope's own `.nvim.lua`).
- An author sees each place where `any` turns the check off, whether an annotation
  writes it or a value brings it in
  (owner: jrop, 2026-12-23, consumer: nvelope).
- An author sees each annotation that says only "a table" or "a function" (owner: jrop,
  2027-01-01, consumer: the sibling plugins, which had about 125 of them).
- The check repairs the findings that need no judgment (consumer: jrop).
- An author finds each cast that claims more than the code proves, and turns those to plain
  types into tests that run with the program. A project has to ask for this (owner: jrop,
  2026-12-29, consumer: canvas.nvim, where 35 of 124 such casts became tests, and one of them
  was wrong on Neovim 0.11).
- An author checks the Lua examples in Markdown files. Each needs the correct syntax of a program
  or of an expression, such as the table that a plugin manager takes, and one that is
  marked is checked against the project's code, with the findings that its text promises (owner:
  jrop, 2026-12-29, consumer: nvelope's own documentation).
- An author turns off one finding with a comment, and the check reports a
  comment that turns off nothing (consumers: the sibling plugins).
- An author sees the functions that nothing uses, when a mark such as `_` or `@private` says that
  they are internal. What users can reach is the API, so the check says nothing about it
  (owner: jrop, 2026-12-30, consumers: tuis.nvim, which had to turn off six such findings, and
  nvelope).
- An author formats a project in one fixed style, with no settings (consumers:
  the sibling plugins, and their CI).

### Projects and tools

- An author starts a new plugin with a passing spec, a lint, and CI already set
  up, and with its source apart from what users install (owner: jrop, 2026-12-29, consumer:
  jrop).
- An author who starts it in a repository with commits keeps the branch that people may
  install today, and learns how to keep the source apart (owner: jrop, 2026-12-29).
- An author runs a project's own commands by name, or one Lua file, on one Neovim
  version or on several (consumers: the sibling plugins, and their CI. The Lua file:
  owner jrop, 2026-12-27).
- An author runs a project's specs without another library, in the host that the project
  names or in plain LuaJIT, and picks them by path or by name (owner: jrop, 2026-12-27,
  consumers: the sibling plugins once they leave test.nvim, and nvelope).
- An author runs the specs on the code that users get, on a Neovim that cannot load the
  source (owner: jrop, 2026-12-27, consumers: the sibling plugins once their source uses
  newer syntax than Neovim 0.10 to 0.12 load).
- An author sees which lines of a project no spec ran, also when the code runs in a Neovim that
  a spec starts, and marks the code that does not count (owner: jrop, 2026-12-27, consumers:
  the sibling plugins, 7 of which had a script for it).
- A spec drives a second Neovim as a person would, with keys and a screen, when the
  project runs in Neovim (owner: jrop, 2026-12-27, consumers: morph.nvim and the other
  sibling plugins with a user interface).
- An author installs and runs an exact Neovim release or the nightly
  (consumers: the sibling plugins, for their specs).
- nvelope is one program for Linux, macOS, and Windows, on x64 and arm64, that needs
  nothing else to start, and it can replace itself with the newest release (owner:
  jrop, 2026-12-26, consumer: jrop).
- A project says which hosts its code runs in, such as Neovim, and the check knows the
  names of those hosts and no others (owner: jrop, 2026-12-26, consumers: the sibling
  plugins).
- A configuration of Neovim uses the plugins that its user installed, and the check knows
  their modules and types. A project asks for this, because a plugin for others must not
  pass only on its author's computer (owner: jrop, 2026-12-28, consumer: jrop's
  configuration, where the check found two calls of a function that no longer exists).
- A coding agent can ask nvelope how to use it (consumer: jrop's agents).
- A maintainer sees how the check reads one file, step by step: each statement that it reaches,
  what it finds out there, and what it tries. Only a debug build of nvelope has this (owner:
  jrop, 2026-12-30, consumer: jrop, who learns how a type checker works from it).

## Engineering features

### What nvelope writes

- A project gets a file of nvelope's own only when it asks for the module in it (owner:
  jrop, 2026-12-27. All 13 sibling plugins tracked two such files, and none used them).
- A clone of the branch that users install works before anyone runs nvelope (hard constraint:
  a Neovim package manager copies the repository and runs no build).
- A release changes no file and no branch that the author works on, and it happens as a whole
  or not at all (a release that stops halfway leaves a tag that has to be found and deleted).
- A release of nvelope installs on each platform whose file is in it, also when it became public
  before the others passed (on 2026-12-30, the build of one platform hung, and the public v0.8.12
  had no install script and no checksums, so the install command failed everywhere).
- A release says which source it was made from, and whether that had uncommitted changes
  (without this, nobody can start a fix from the code that users have).
- What nvelope writes loads in every Neovim build (hard constraint: a build
  without LuaJIT has only Lua 5.1).
- What nvelope writes runs without Neovim (owner: jrop, 2026-12-27. nvelope is to
  serve any LuaJIT program, and until then a vendored library failed on its first
  line outside Neovim). The exception is a check that decodes JSON: it uses the
  decoder of the host, and a build fails when the project names no host with one.
- An error in a bundle or a vendored file is on the line that the source has it
  on, counted from where its module starts (without this, an error in a
  library points at code that its author does not have).
- Types stay visible to a type checker through a bundle or a vendored file
  (without this, every value from a dependency is untyped in the plugin).
- A spec that loads the test runner while it runs gets the same state as the
  runner (with a second copy, a spec registers its cases where the runner never
  reads them).
- A library inside another program never takes that program's arguments
  (guard.nvim is also a command, and would run its own command line on the
  arguments of a program that bundles it).

### What a run of the specs says

- A run passes only when each case that exists ran to its end. A crash, a hang with a
  time limit, or an exit in the middle fails the case and names those that never ran (on
  2026-12-27, a worker that ended with success before it loaded a spec counted as a pass
  in the first version).
- The specs run on generated code that is up to date (on 2026-12-29, a spec passed on the old
  output of a script that had changed, and nothing said so).
- A case fails when Neovim reports an error that the case did not see, such as one in a
  callback (without this, Neovim prints a message and the case passes).
- The specs give the same result in each terminal, over SSH, and beside any configuration of
  Neovim (on 2026-12-29, 31 specs of tuis.nvim and 10 of morph.nvim failed only over SSH or in
  tmux, because Neovim 0.13 shows the name of the host there).
- What a spec starts ends with the spec, also when a person stops the run (a child in
  an endless loop otherwise runs until the machine restarts).

### What nvelope records

- A moved tag or a branch with new commits never changes what a project
  installs (git lets anyone who can push move a tag).
- Specs do not run on a copy of a dependency that is older than the record (once git ignores
  the copies, a pull changes only the record, and errors would point at the wrong code).
- In CI, an install fails instead of a change to a file that git tracks
  (without this, CI passes on files that differ from what was committed).
- An upgrade of nvelope never makes an old record unusable, although it can
  write other bytes from the same source (a lock that demanded the same bytes
  would break in every project at each upgrade).
- A project on nvl 0.7 can vendor a plugin that a newer nvl locked (that
  release rejects a lock entry without the field it expects).
- A dependency from before nvelope had its name still installs with what it
  needs (the sibling plugins pin args.nvim v0.1.2, canvas.nvim v0.0.3, and
  img.nvim v0.2.4, on 2026-12-22).

### What the check says

- An annotation or a definition counts only where Lua sees it, never inside a
  string or for a variable that has the same name (on 2026-12-22, a text search
  missed 23 definitions in Neovim, so the check said that `vim.validate` does
  not exist).
- A git submodule changes no finding, also one that an older branch left behind (on
  2026-12-28, two of them gave tuis.nvim 792 errors on one computer and none on another).
- The check asks for proof where a value can be nil or unknown, and does not
  guess in favor of the code (owner's choice: strict over lenient).
- An unknown value is the union of each kind of Lua value, so a test that fails says something
  about it too (owner: jrop, 2027-01-01. The check learned nothing from `if value == nil then
  return end`).
- Nothing is taken on trust about a table without described fields, or about what a function
  without a described type returns (owner: jrop, 2027-01-01. About 180 uses in the sibling plugins
  passed the check for this reason).
- A type without nil is a promise: a variable, and each required field of a new object, has
  a value before code reads it (owner: jrop. On 2026-12-26, a constructor in tuis.nvim left
  a field unset on one path, and nothing said so).
- An object of a child class can go wherever its parent can, and modules that load each
  other are an error (owner: jrop. On 2026-12-26, the check accepted ten programs that
  broke one of the two and then failed).
- A table with a declared type goes only where no code can put another value in it, and
  one without a declared type gets the wider type (owner: jrop. On 2026-12-28, 25 of
  about 400 programs that crash passed the check for this reason, or because a body did
  not take the arguments of its own overload).
- A call proves what the body of the function tested, without an annotation. An annotation that
  the body contradicts is an error (owner: jrop, 2026-12-29, who wants fewer special
  annotations and a stronger check). This includes what it tested about the variables around it,
  when its caller sees the same ones (owner: jrop, 2026-12-30).
- A comparison proves what the value of either side proves, and two equal values share what later
  code learns about one of them (owner: jrop, 2026-12-30. Without it, the check reported the
  correct sort function in Neovim's own `vim.inspect`).
- The length of a list proves nothing after an item goes away (owner: jrop, 2026-12-30. The check
  accepted a read of `list[1]` after code had emptied the list).
- An annotation is not proof that something exists. A class has to define the methods and
  operators that it declares, and a list has to be long enough for the call (owner: jrop, who
  asked on 2026-12-28 to close the known gaps. 17 programs that crash passed the check).
  The same is true for the fields of a class's own table, and for a global that no library
  declares (owner: jrop, 2026-12-28).
- A project describes the globals of its host in files of its own that open with `---@meta`, without
  a setting. The order of the files changes nothing, and two that disagree are a finding (owner:
  jrop, 2026-12-31. The check read such a file as code, reported each stub in it, and did not know
  its globals anywhere else).
- A file knows the globals that it defines, and an assignment to a new global inside a function is
  still an error (owner: jrop, 2026-12-31. The check called a global unknown on the line that
  defined it).
- A parameter without a type is what the calls or the body say that it is, before it is `any`
  (owner: jrop, 2026-12-31. The check knew nothing about `n` after `n - 1`, and reported a
  correct recursive function).
- An author adds the type that the check found for a parameter from the editor. An automatic fix
  never writes it, because the type is a promise to the callers (owner: jrop, 2026-12-31,
  consumer: the author's editor).
- A spec cannot send a function to another Neovim that uses a variable from outside, because
  that variable is nil there (owner: jrop, 2026-12-28).
- The arguments that a function passes on with `...` are checked like the others (owner: jrop,
  2026-12-28).
- The checked project's Neovim version decides what exists (`vim.validate`
  takes one argument in 0.10 and up to five in 0.11). Code for another version, below a test
  such as `vim.fn.has 'nvim-0.12' == 0`, is not checked. A definition file for each version says
  so, and not the checker itself (owner: jrop, 2026-12-30, consumer: mise.nvim, whose code for
  0.10 needed a comment that 0.11 called useless).
- A check that starts from what an earlier one knows says the same as a new check
  (without this, the editor shows findings that `nvl check` does not. On
  2026-12-26, both agreed after each of 600 random edits of Neovim's own sources).
- After an edit, the type of a name in most files is known in about a tenth of a
  second (on 2026-12-25, reading `check.lua` again took 3.5 s without this, and
  0.05 s with it).
- A check of a project of about 130 files takes about a second (on 2026-12-26, the
  check of nvelope's 129 Lua files took 1.2 s, and 10 s before nvelope was a Rust
  program).
- A check never crashes because of the order in which it reads files (on 2026-12-27, the
  check of morph.nvim against Neovim 0.11.7 did).
- A check ends, whatever the code (on 2026-12-26, the check of Neovim's own `health.lua`
  did not, because its generic methods call each other. On 2026-12-28, a program of 13 lines
  did not either). When a mistake in the check makes a file take too much work, the check
  names the file and the line, and checks the others (owner: jrop).

### How the source is read

- A formatted file is the same program with the same comments (without this, a
  formatter can break code that no spec covers).
- The parser reads any source without a crash, and says where a syntax error is
  (an editor formats files that are half written).

## Kept on purpose

- Reading build metadata, such as the version, from the plugin's own code.
  Proposed for removal, because no sibling plugin uses it. Kept (jrop,
  2026-12-22).
- A bundle or a dependency without a chosen module, which gives back a table of
  loaders. Proposed as a question. Kept, because a dependency that names no
  module needs it (jrop, 2026-12-22).
- The types of the values that go in and out of a coroutine with `coroutine.yield`.
  Proposed for removal, because no finding in a sibling plugin depends on it. Kept
  (jrop, 2026-12-29).
