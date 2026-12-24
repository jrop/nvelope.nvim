#!/usr/bin/env -S nvim --clean -l
-- vim: set ft=lua:
-- nvl: bundle lua/**/*.lua into a single Lua file, and vendor
-- git dependencies as bundles built from source.
--
-- Resolvable `require` calls are linked directly to the bundled module
-- functions. Calls that cannot be resolved (computed names, a shadowed
-- `require`, or a module outside the bundle) remain ordinary host `require`
-- calls.

--- @return boolean
local function is_main()
  local info = debug.getinfo(1, 'S')
  local argv0 = arg and arg[0]
  if not info or not argv0 or info.source:sub(1, 1) ~= '@' then return false end
  local this = vim.fs.normalize(vim.fn.fnamemodify(info.source:sub(2), ':p'))
  return this == vim.fs.normalize(vim.fn.fnamemodify(argv0, ':p'))
end

-- A checkout runs this file directly, so `lua/` is not on `package.path`; the
-- published bundle inlines the vendored module and needs no bootstrap. The
-- vendor-file check keeps a required bundle from touching the host's path.
local running_as_main = is_main()
--- Resolved before `-C` changes the folder that `arg[0]` is relative to.
local script = running_as_main and arg and arg[0] and vim.fn.fnamemodify(arg[0], ':p') or nil
if script then
  local script_dir = vim.fs.dirname(script)
  if vim.uv.fs_stat(script_dir .. '/nvelope/vendor/args.lua') then
    package.path = script_dir .. '/?.lua;' .. package.path
  end
end

local args = require 'nvelope.vendor.args'
local build = require 'nvelope.build'
local bundle = require 'nvelope.bundle'
local check = require 'nvelope.check'
local deps = require 'nvelope.deps'
local embed = require 'nvelope.vendor.nvl.embed'
local fmt = require 'nvelope.fmt'
local lsp = require 'nvelope.lsp'
local lsp_worker = require 'nvelope.lsp.worker'
local nvim = require 'nvelope.nvim'
local scaffold = require 'nvelope.scaffold'
local scripts = require 'nvelope.scripts'
local self_update = require 'nvelope.self_update'
local types_code = require 'nvelope.types.code'
local version = require 'nvelope.version'

local M = { _types = types_code.module }

local USAGE = [[
Usage: nvl <command> [options]

Commands:
  init [<name>]      Scaffold a project in the current directory
  build              Run the build scripts (*.build.lua)
  bundle [<entry>]   Bundle a source tree into one Lua file
  install [<spec>]   Vendor a dependency, or sync lua/<name>/vendor/
  remove <alias>     Delete a vendored dependency
  link <alias> <spec>
                     Override a dependency in nvelope.local.json
  unlink <alias>     Remove an override from nvelope.local.json
  update [<alias>]   Move dependencies to newer tags or branch heads
  outdated           List dependencies that update would move
  ls                 Print the tree of vendored dependencies
  fmt                Format the project's own Lua
  check              Check the types and the style of the project's own Lua
                     (experimental)
  lsp                Show what check finds in an editor (experimental)
  nvim <command>     Install and run Neovim releases
  run [<script>]       Run a script from nvelope.json, or list the scripts
  skill              Print a SKILL.md that teaches coding agents to use nvl
  self-update        Replace this nvl with the latest release

Options:
  -C <dir>           Run as if started in <dir>
  -h, --help         Show this help
  -V, --version      Print the nvelope and Neovim versions

Run `nvl <command> --help` for a command's options.
]]

--- @param msg string
--- @return never
local function die(msg) error('nvl: ' .. msg, 0) end

--- Split each `key=value` on its first `=`, since a value is Lua code and may
--- contain `=` itself. The build validates keys and values, so this only
--- shapes them.
--- @param specs string[]?
--- @return table<string, string>?
local function parse_defines(specs)
  if not specs then return nil end
  local define = {}
  for _, spec in ipairs(specs) do
    local key, value = spec:match '^([^=]*)=(.*)$'
    if not key then die(('--define needs <key>=<value>, got %q'):format(spec)) end
    if define[key] then die(('--define %s is given twice'):format(key)) end
    define[key] = value
  end
  return define
end

--- @param lines string[]
--- @return string
local function report(lines)
  if #lines == 0 then return 'dependencies are up to date' end
  return table.concat(lines, '\n')
end

--- What args.nvim reads an option as. A list is an option that can repeat, and
--- another option's name is an alias of it.
--- @alias nvelope.OptionKind string|string[]

--- The arguments after a command, as args.nvim gives them: each command gets
--- only the options that it owns.
--- @class nvelope.Parsed
--- @field _ string[] the ones that are not options
--- @field ['--help']? boolean
--- @field ['--check']? boolean
--- @field ['--root']? string
--- @field ['--out']? string
--- @field ['--exclude']? string[]
--- @field ['--bin']? boolean
--- @field ['--define']? string[]
--- @field ['--force']? boolean
--- @field ['--as']? string
--- @field ['--frozen']? boolean
--- @field ['--dev']? boolean
--- @field ['--fix']? boolean
--- @field ['--fail-on-warnings']? boolean
--- @field ['--worker']? boolean
--- @field ['--neovim']? string

--- Each command owns its options, its usage text, and a `run` that turns the
--- parsed options into stdout lines, so `main` owns every process-level concern.
--- Every command also accepts `-h`/`--help`, added when the spec is built.
--- @class nvelope.Command
--- @field options table<string, nvelope.OptionKind>
--- @field usage string
--- @field run fun(parsed: nvelope.Parsed): string?, integer? the output, if any, then the exit status when it is not 0

--- @type table<string, nvelope.Command>
local COMMANDS = {
  init = {
    options = {},
    usage = [[
Usage: nvl init [<name>]

Scaffolds a project named <name> in the current directory, and installs
jrop/test.nvim as a dev dependency.

Options:
  -h, --help         Show this help
]],
    run = function(parsed)
      if parsed._[2] then die('unexpected argument ' .. parsed._[2]) end
      local name, kept = scaffold.init(parsed._[1])
      -- Only the release script defines the version, so a checkout's fallback
      -- may name a version that mise cannot install.
      if vim.g.nvelope_version == nil then
        io.stderr:write(
          ('nvl: warning: pinned unreleased nvelope %s in mise.toml\n'):format(version)
        )
      end
      local lines = { 'initialized ' .. name }
      for _, path in ipairs(kept) do
        lines[#lines + 1] = 'kept ' .. path
      end
      return table.concat(lines, '\n')
    end,
  },

  build = {
    options = { ['--check'] = 'boolean' },
    usage = [[
Usage: nvl build [options]

Runs every build script, a file named <module>.build.lua, and writes its
result to <module>.lua beside it. A string result is Lua source, and a table
result is data, written as `return <table>`. Commit the outputs, so that a plain
`git clone` has them.

Options:
  --check            Fail when an output is stale, and write nothing
  -h, --help         Show this help
]],
    run = function(parsed)
      if parsed._[1] then die('unexpected argument ' .. parsed._[1]) end
      if parsed['--check'] then
        local stale = build.check '.'
        if #stale > 0 then die(table.concat(stale, '\nnvl: ')) end
        return 'build outputs are up to date'
      end
      local lines = build.run '.'
      for _, kind in ipairs(deps.write_dev_files()) do
        lines[#lines + 1] = 'wrote virtual module ' .. kind
      end
      if #lines == 0 then return 'build outputs are up to date' end
      return table.concat(lines, '\n')
    end,
  },

  bundle = {
    options = {
      ['--root'] = 'string',
      ['--out'] = 'string',
      ['--exclude'] = { 'string' },
      ['--bin'] = 'boolean',
      ['--define'] = { 'string' },
      ['--force'] = 'boolean',
    },
    usage = [[
Usage: nvl bundle [<entry>] [options]

The bundle returns the module <entry>, like `require '<entry>'` would. With
no <entry>, it returns a registry of lazy loaders, one per module.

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

Examples:
  nvl bundle myplugin
  nvl bundle myplugin --exclude '**/_test/**'
  nvl bundle myplugin --define 'vim.g.myplugin_env="production"'
]],
    run = function(parsed)
      local entry = parsed._[1]
      if parsed._[2] then die('unexpected argument ' .. parsed._[2]) end
      -- The cwd is the project being built, as it is for `install`, so a
      -- release leaves out the same dev dependencies that a consumer's
      -- vendored copy does.
      -- A stray in vendor/ means the tree no longer matches its lock, so a
      -- bundle of it would ship code that no dependency accounts for.
      if not parsed['--force'] then
        local overridden = deps.overridden()
        if #overridden > 0 then
          die(
            ('nvelope.local.json overrides %s; run `nvl unlink <alias>` for each before you bundle, or pass --force'):format(
              table.concat(overridden, ', ')
            )
          )
        end
        local stray = deps.strays()
        if #stray > 0 then
          die(
            ('vendor/ holds files the lock does not record; run `nvl install` to delete them, or pass --force: %s'):format(
              table.concat(stray, ', ')
            )
          )
        end
      end
      local root = parsed['--root'] or bundle.DEFAULT_ROOT
      local exclude = vim.list_extend(deps.dev_excludes(root), parsed['--exclude'] or {})
      local result = bundle.bundle {
        entry = entry,
        root = root,
        out = parsed['--out'],
        exclude = exclude,
        bin = parsed['--bin'],
        define = parse_defines(parsed['--define']),
        salt = deps.manifest_name(root),
      }
      local shape = result.entry and ('returns ' .. result.entry) or 'registry'
      return ('bundled %d modules into %s (%s)'):format(result.modules, result.out, shape)
    end,
  },

  install = {
    options = {
      ['--root'] = 'string',
      ['--exclude'] = { 'string' },
      ['--as'] = 'string',
      ['--force'] = 'boolean',
      ['--frozen'] = 'boolean',
      ['--dev'] = 'boolean',
    },
    -- `[=[` because the usage line itself contains `]]`.
    usage = [=[
Usage: nvl install [<spec> [<entry>]] [options]

With no <spec>, install makes lua/<name>/vendor/ match nvelope.json,
reusing nvelope.lock.json wherever it still applies.

A <spec> is a git repository with an optional ref, built from source:
  owner/repo[@<ref>]              Shorthand for https://github.com/owner/repo
  ../path[@<ref>], ./path[@<ref>] A folder relative to the project
  <git url>[@<ref>]               Any URL or path that git can clone
A <ref> is a tag, a branch, or a full commit SHA; a tag wins over a branch of
the same name. Without one, the newest stable tag (vX.Y.Z or X.Y.Z) is used.

<entry>, --root, and --exclude mean what they mean for `nvl bundle`, and
nvelope.json records them.

A dependency is written as one file per module under
lua/<name>/vendor/<repository>/, shared by every dependency that holds it.

Options:
  --root <dir>       Source root in the repository (default: lua)
  --exclude <glob>   Skip paths matching <glob> (repeatable)
  --as <alias>       Vendor as lua/<name>/vendor/<alias>.lua (default: the
                     package of <entry>, or the repository's one package)
  --force            Overwrite a vendored file that install did not create
  --frozen           With no <spec>, fail instead of changing a file git
                     tracks; git-ignored dev dependencies are still restored
  --dev              Record it under dev_dependencies: it is vendored the
                     same way, but no build of this project includes it
  -h, --help         Show this help

Examples:
  nvl install jrop/args.nvim@v0.1.0 args
  nvl install https://codeberg.org/me/dep.nvim@main
  nvl install --frozen
]=],
    run = function(parsed)
      local spec = parsed._[1]
      if not spec then
        return report(deps.sync { frozen = parsed['--frozen'], force = parsed['--force'] })
      end
      if parsed._[3] then die('unexpected argument ' .. parsed._[3]) end
      local alias, path = deps.install(spec, {
        entry = parsed._[2],
        root = parsed['--root'],
        exclude = parsed['--exclude'],
        as = parsed['--as'],
        force = parsed['--force'],
        dev = parsed['--dev'],
      })
      return ('installed %s into %s'):format(alias, path)
    end,
  },

  remove = {
    options = {},
    usage = [[
Usage: nvl remove <alias>

Deletes lua/<name>/vendor/<alias>.lua and its manifest and lock entries.

Options:
  -h, --help         Show this help
]],
    run = function(parsed)
      local alias = parsed._[1]
      if not alias then die 'missing alias (for example: nvl remove args)' end
      if parsed._[2] then die('unexpected argument ' .. parsed._[2]) end
      deps.remove(alias)
      return 'removed ' .. alias
    end,
  },

  link = {
    options = {},
    usage = [[
Usage: nvl link <alias> <spec>

Overrides <alias> with <spec> in nvelope.local.json, then syncs
lua/<name>/vendor/ as `install` does. A path without a ref, such as
../guard.nvim, vendors the folder as it is, without a commit.

Options:
  -h, --help         Show this help
]],
    run = function(parsed)
      local alias, spec = parsed._[1], parsed._[2]
      if not alias or not spec then
        die 'missing alias or spec (for example: nvl link guard ../guard.nvim)'
      end
      if parsed._[3] then die('unexpected argument ' .. parsed._[3]) end
      return report(deps.link(alias, spec))
    end,
  },

  unlink = {
    options = {},
    usage = [[
Usage: nvl unlink <alias>

Removes the override of <alias> from nvelope.local.json, and deletes the file
when it overrides nothing else. Then syncs lua/<name>/vendor/ as `install`
does, which restores the locked files.

Options:
  -h, --help         Show this help
]],
    run = function(parsed)
      local alias = parsed._[1]
      if not alias then die 'missing alias (for example: nvl unlink guard)' end
      if parsed._[2] then die('unexpected argument ' .. parsed._[2]) end
      return report(deps.unlink(alias))
    end,
  },

  update = {
    options = {},
    usage = [[
Usage: nvl update [<alias>]

Moves every tagged dependency, or only <alias>, to its newest stable tag, and
each branch to its head. Tags are rewritten in nvelope.json; a rev stays.

Options:
  -h, --help         Show this help
]],
    run = function(parsed)
      if parsed._[2] then die('unexpected argument ' .. parsed._[2]) end
      return report(deps.update(parsed._[1]))
    end,
  },

  outdated = {
    options = {},
    usage = [[
Usage: nvl outdated

Lists each dependency that `update` would move, and each pinned rev. Nothing
is changed.

Options:
  -h, --help         Show this help
]],
    run = function(parsed)
      if parsed._[1] then die('unexpected argument ' .. parsed._[1]) end
      return report(deps.outdated())
    end,
  },
  ls = {
    options = {},
    usage = [[
Usage: nvl ls

Prints the tree of vendored dependencies, read from the lock, including the
dependencies each one vendors. A dependency stored as fs whose files another
fs dependency already holds is labeled deduped, and one whose vendored file
is missing, as a dev dependency is in a fresh clone, is labeled (not
installed). Nothing is changed.

Options:
  -h, --help         Show this help
]],
    run = function(parsed)
      if parsed._[1] then die('unexpected argument ' .. parsed._[1]) end
      return report(deps.ls())
    end,
  },
  fmt = {
    options = { ['--check'] = 'boolean' },
    usage = [[
Usage: nvl fmt [options]
       nvl fmt -

Formats every Lua file of the project, except lua/<name>/vendor/, dist/, hidden
folders, and the outputs of build scripts. The style has no settings: 100
columns, 2 spaces, single quotes, and no parentheses around a call's only
string or table. A table that starts on a line of its own stays open. A
`-- stylua: ignore` comment leaves the statement below it alone. Exits 1 when a
file has a syntax error, and leaves that file as it is.

With `-`, formats stdin to stdout, for an editor.

Options:
  --check            List the files that would change, write nothing, and exit
                     1 when there are any
  -h, --help         Show this help
]],
    run = function(parsed)
      local target = parsed._[1]
      if target == '-' then
        if parsed['--check'] then die '--check does not work with -' end
        io.stdout:write(fmt.stdin(io.read '*a'))
        return nil
      end
      if target then die('unexpected argument ' .. target) end
      local report, ok = fmt.run('.', parsed['--check'] == true)
      return report, ok and 0 or 1
    end,
  },
  check = {
    options = { ['--fix'] = 'boolean', ['--fail-on-warnings'] = 'boolean' },
    usage = [[
Usage: nvl check [options]

Checks every Lua file of the project, except lua/<name>/vendor/, dist/, and
hidden folders. It is experimental.

It checks the types against the LuaCATS annotations, more strictly than
emmylua_check: a list item or a table value may be nil until the code tests it,
and each parameter needs a type.

It also reports syntax errors, goto statements and labels, an else after
branches that all return, an if that wraps a whole function body, blocks nested
more than 4 deep, locals that are never read, globals that are not LuaJIT's or
`vim`, and types in annotations that nothing declares. In a project without a
plugin/ folder, it also reports fixed names in lua/ that vendored copies would
share: globals written through `_G`, augroups, and namespaces.

Each finding is a line `<file>:<line>:<column>: <severity>: <code>: <message>`,
and `--- @diagnostic` comments turn off findings by their code. A warning is
about code that works but needs a cleanup, and any other finding is an error.
The output has color in a terminal. Exits 1 when it finds an error.

Options:
  --fix              Fix what needs no judgment, format the changed files, and
                     list what is left
  --fail-on-warnings Exit 1 for a warning too
  -h, --help         Show this help
]],
    run = function(parsed)
      if parsed._[1] then die('unexpected argument ' .. parsed._[1]) end
      local is_terminal = vim.uv.guess_handle(1) == 'tty'
      local report, errors, warnings = check.run('.', is_terminal, parsed['--fix'] == true)
      local fails = errors > 0 or warnings > 0 and parsed['--fail-on-warnings'] == true
      return report, fails and 1 or 0
    end,
  },
  nvim = {
    options = {},
    usage = [[
Usage: nvl nvim <command> [<version>...] [-- <args>]
       nvl nvim@<version> [<args>]

Installs Neovim releases for testing a plugin. A version is exact, such as
0.11.7, or nightly. Each is downloaded from Neovim's GitHub releases, checked
against its published sha256, and kept in $XDG_CACHE_HOME/nvelope/nvim
(~/.cache/nvelope/nvim by default). nightly is compared with its release at
most once a day.

Commands:
  install <version>...  Install versions
  exec <version> [-- <args>]
                        Run a version's nvim with <args>, installing it first
  path <version>        Print the path of a version's nvim, installing it first
  env <version>         Print shell exports that put a version first on PATH
  ls                    List the installed versions
  ls-remote             List the versions Neovim released
  upgrade nightly       Compare nightly with its release now
  remove <version>...   Delete installed versions

`nvl nvim@<version> <args>` is short for `nvl nvim exec <version> -- <args>`.

Options:
  -h, --help         Show this help
]],
    run = function(parsed)
      local command = parsed._[1]
      local versions = vim.list_slice(parsed._, 2)
      if command == 'install' then
        if #versions == 0 then die 'missing version (for example: nvl nvim install 0.11.7)' end
        return table.concat(nvim.install(versions), '\n')
      end
      --- @param rest_allowed? boolean
      --- @return string
      local function the_version(rest_allowed)
        local version = versions[1]
        if not version then
          die(('missing version (for example: nvl nvim %s 0.11.7)'):format(command))
        end
        if versions[2] and not rest_allowed then die('unexpected argument ' .. versions[2]) end
        return version
      end
      if command == 'exec' then
        return nil, nvim.exec(the_version(true), vim.list_slice(versions, 2))
      end
      if command == 'path' then return nvim.path(the_version()) end
      if command == 'env' then return table.concat(nvim.env(the_version()), '\n') end
      if command == 'upgrade' then return nvim.upgrade(the_version()) end
      if command == 'ls-remote' then return table.concat(nvim.remote(), '\n') end
      if command == 'remove' then
        if #versions == 0 then die 'missing version (for example: nvl nvim remove 0.11.7)' end
        return table.concat(vim.tbl_map(nvim.remove, versions), '\n')
      end
      if command == 'ls' then
        local installed = nvim.installed()
        if #installed == 0 then return 'no Neovim version is installed' end
        return table.concat(installed, '\n')
      end
      if not command then die 'missing command (for example: nvl nvim install 0.11.7)' end
      die('unknown nvim command ' .. command)
    end,
  },
  lsp = {
    options = { ['--worker'] = 'boolean' },
    usage = [[
Usage: nvl lsp

Runs a language server on stdin and stdout. It shows what `nvl check` finds when
it starts and when a file is saved. It is experimental.

Options:
  --worker           Do one check for a running `nvl lsp`, which starts this
                     itself
  -h, --help         Show this help
]],
    run = function(parsed)
      if parsed._[1] then die('unexpected argument ' .. parsed._[1]) end
      if parsed['--worker'] then return lsp_worker.run() end
      return lsp.run(assert(script))
    end,
  },
  run = {
    options = { ['--neovim'] = 'string' },
    usage = [[
Usage: nvl run [--neovim <versions>] [<script>] [-- <args>]

Runs <script>, a shell command under "scripts" in nvelope.json, with <args> added
to its end, and exits with its status. Without <script>, lists the scripts. In a
script, `nvl` is this nvl, and VIMRUNTIME is the runtime of the script's Neovim.

Options:
  --neovim <versions>
                     Run the script on this Neovim, installing it first. With
                     several versions, such as 0.11.7,nightly, run it on each
                     in turn, then exit 1 if it failed on any
  -h, --help         Show this help
]],
    run = function(parsed)
      local name = parsed._[1]
      if not name then return table.concat(scripts.list(), '\n') end
      local versions = parsed['--neovim'] and vim.split(parsed['--neovim'], ',') or {}
      return nil, scripts.run(name, vim.list_slice(parsed._, 2), versions, assert(script))
    end,
  },
  skill = {
    options = {},
    usage = [[
Usage: nvl skill

Prints SKILL.md, which teaches a coding agent how to use nvelope. Save it as
a skill, for example as ~/.claude/skills/nvelope/SKILL.md.

Options:
  -h, --help         Show this help
]],
    run = function(parsed)
      if parsed._[1] then die('unexpected argument ' .. parsed._[1]) end
      io.stdout:write(embed.text 'skills/nvelope/SKILL.md')
      return nil
    end,
  },
  ['self-update'] = {
    options = {},
    usage = [[
Usage: nvl self-update

Downloads the latest release of nvl from GitHub, checks it against the
release's nvl.sha256, and replaces this file with it. A copy that mise
installed is left to mise.

Options:
  -h, --help         Show this help
]],
    run = function(parsed)
      if parsed._[1] then die('unexpected argument ' .. parsed._[1]) end
      return self_update.run(assert(arg[0]), vim.g.nvelope_version)
    end,
  },
}

--- @type table<string, nvelope.OptionKind|table<string, nvelope.OptionKind>>
local ARGS_SPEC = {
  ['--help'] = 'boolean',
  ['-h'] = '--help',
  ['--version'] = 'boolean',
  ['-V'] = '--version',
  ['-C'] = 'string',
}
for name, command in pairs(COMMANDS) do
  ARGS_SPEC[name] =
    vim.tbl_extend('error', command.options, { ['--help'] = 'boolean', ['-h'] = '--help' })
end

local function exit_error(err)
  io.stderr:write(tostring(err) .. '\n')
  os.exit(1)
end

--- `nvl nvim@<version> <args>`, after any `-C <dir>`, as
--- `nvl nvim exec <version> -- <args>`, so the parser leaves `<args>` alone.
--- @param argv string[]
--- @return string[]
local function with_nvim_shorthand(argv)
  local at = argv[1] == '-C' and 3 or 1
  local version = argv[at] and argv[at]:match '^nvim@(.+)$'
  if not version then return argv end
  local rewritten = vim.list_slice(argv, 1, at - 1)
  vim.list_extend(rewritten, { 'nvim', 'exec', version, '--' })
  return vim.list_extend(rewritten, vim.list_slice(argv, at + 1))
end

-- Process boundary: parse argv, run one command, and turn its result into
-- stdout, stderr, and an exit status. `bundle` is the only public function.
local function main(argv)
  argv = with_nvim_shorthand(argv)
  local parse_ok, parsed = pcall(args.parse, ARGS_SPEC, argv)
  if not parse_ok then exit_error('nvl: ' .. tostring(parsed)) end

  if parsed['--version'] then
    local v = vim.version()
    local neovim = ('%d.%d.%d'):format(v.major, v.minor, v.patch)
    if v.prerelease then neovim = neovim .. '-' .. v.prerelease end
    io.stdout:write(('nvelope %s (Neovim %s)\n'):format(version, neovim))
    return
  end
  --- @type string?
  local dir = parsed['-C']
  if dir then
    --- @type 0?, string?
    local ok, err = vim.uv.chdir(dir)
    if not ok then exit_error(('nvl: cannot change to %s: %s'):format(dir, err)) end
  end

  local command, opts --- @type nvelope.Command?, nvelope.Parsed?
  for name, candidate in pairs(COMMANDS) do
    if parsed[name] then
      command, opts = candidate, parsed[name]
    end
  end
  if not command or not opts then
    if parsed['--help'] then
      io.stdout:write(USAGE)
      return
    end
    return exit_error 'nvl: missing command (for example: nvl bundle myplugin)'
  end

  if opts['--help'] then
    io.stdout:write(command.usage)
    return
  end

  local ok, message, status = pcall(command.run, opts)
  if not ok then exit_error(message) end
  if message then io.stdout:write(message .. '\n') end
  if status and status ~= 0 then os.exit(status) end
end

if running_as_main then main(arg) end

return M
