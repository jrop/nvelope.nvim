--- Dependency vendoring: every dependency is a git repository built from
--- source into `lua/<name>/vendor/`, as registry files (`fs` storage, the
--- default) or as one bundle, and the manifest and lock record what was asked
--- for and what it resolved to.
local build = require 'nvelope.build'
local bundle = require 'nvelope.bundle'
local files = require 'nvelope.files'
local git = require 'nvelope.git'
local registry = require 'nvelope.registry'
local types = require 'nvelope.checks'
local version = require 'nvelope.version'
local virtual = require 'nvelope.virtual'

local M = {}

local MANIFEST = 'nvelope.json'
local LOCK = 'nvelope.lock.json'
local LOCAL_MANIFEST = 'nvelope.local.json'

-- nvelope was named nvim-bundle, and so were these files. A tag made before
-- the rename keeps the old names forever, so a dependency's checkout is read
-- under either. The project being worked on is renamed once, by `migrate`.
--- @type table<string, string>
local LEGACY = { [MANIFEST] = 'nvim-bundle.json', [LOCK] = 'nvim-bundle.lock.json' }
local LOCK_VERSION = 1

-- A diagnostic inside a vendored file cannot be fixed in the consuming
-- project: the file is generated, and `install` would overwrite an edit. So
-- every vendored file silences its own diagnostics. Code that calls into it is
-- still checked against its types, which the comment does not hide.
local VENDORED_HEADER = '---@diagnostic disable\n'

--- @param msg string
--- @return never
local function die(msg) error('nvl: ' .. msg, 0) end

--- How a project vendors every dependency: `fs`, one file per module in a
--- folder of `vendor/` named after its repository, or `bundle`, one
--- self-contained file per dependency. A manifest that names neither stores
--- `fs`. In the lock, an entry without it is a bundle.
--- @alias nvelope.deps.Storage 'bundle'|'fs'

--- The object form of a manifest entry. It is exact, because a misspelled
--- setting would otherwise be dropped and the dependency built without it.
--- @class (exact) nvelope.deps.DependencyObject: nvelope.bundle.BuildSettings
--- @field repo string
--- @field ref? string

--- A manifest entry: `repo[@ref]`, or an object when it has build settings.
--- @alias nvelope.deps.ManifestDependency string|nvelope.deps.DependencyObject

--- Unknown top-level keys pass through, so a rewrite keeps whatever else the
--- user keeps in the file.
--- @class nvelope.deps.Manifest
--- @field name? string
--- @field storage? nvelope.deps.Storage
--- @field dependencies table<string, nvelope.deps.ManifestDependency>
--- @field dev_dependencies table<string, nvelope.deps.ManifestDependency>

--- A dependency that a vendored dependency brings with it, as `ls` prints it.
--- @class (exact) nvelope.deps.LockedDependency
--- @field source string
--- @field ref string
--- @field commit string
--- @field storage? nvelope.deps.Storage

--- What one dependency resolved to. The lock is written by nvelope, so an
--- unknown key means the file was edited or comes from another version.
--- @class (exact) nvelope.deps.LockEntry: nvelope.bundle.BuildSettings
--- @field source string
--- @field ref string
--- @field kind nvelope.git.RefKind
--- @field commit string
--- @field built_with string
--- @field storage? nvelope.deps.Storage
--- @field sha256? string
--- @field files? table<string, string> each file `fs` storage wrote, relative to the project, and its sha256
--- @field dependencies? table<string, nvelope.deps.LockedDependency> the dependencies this one brings with it, keyed by their alias path below it, such as `inner/leaf`

--- The version is checked, so a lock in a format this release does not know
--- is rejected rather than misread.
--- @class nvelope.deps.Lock
--- @field lock_version 1
--- @field dependencies table<string, nvelope.deps.LockEntry>

--- The manifest and the lock come from the user, so a problem names the file,
--- not the line of nvelope that checks it: a check through `pcall` reports no
--- location.
--- @param ok boolean
--- @param err any
local function rethrow(ok, err)
  if not ok then die(tostring(err)) end
end

--- A manifest, with each section it leaves out empty, so no reader handles a
--- nil that parsing already ruled out.
--- @param value any the decoded file
--- @param what string
--- @return nvelope.deps.Manifest
local function check_manifest(value, what)
  if type(value) == 'table' then
    value.dependencies = value.dependencies or {}
    value.dev_dependencies = value.dev_dependencies or {}
  end
  rethrow(pcall(types.check, value, 'nvelope.deps.Manifest', what))
  --- @cast value nvelope.deps.Manifest
  for alias in pairs(value.dev_dependencies) do
    if value.dependencies[alias] then
      die(what .. ': An alias is listed in dependencies or dev_dependencies, not both')
    end
  end
  return value
end

--- One manifest entry, with the string form split into its repo and ref.
--- @class nvelope.deps.Dependency: nvelope.bundle.BuildSettings
--- @field repo string as written: a git URL or `owner/repo`
--- @field url string what git clones
--- @field ref? string a tag, branch, or commit; nil until the newest tag is chosen
--- @field kind? nvelope.git.RefKind what `ref` names, once resolved
--- @field dev? boolean listed under `dev_dependencies`
--- @field storage? 'fs' the project's storage; nil for a bundle

--- A dependency whose ref and kind are known, which is what building and
--- comparing need.
--- @class nvelope.deps.Resolved: nvelope.deps.Dependency
--- @field ref string
--- @field kind nvelope.git.RefKind

--- `owner/repo` is shorthand for its GitHub URL; anything else is a location
--- git understands, so it is cloned as written. A GitHub owner never starts
--- with `.`, so `../dep.nvim` stays a path.
--- @param repo string
--- @return string
local function clone_url(repo)
  if repo:match '^[%w_-][%w_.-]*/[%w_.-]+$' then return 'https://github.com/' .. repo end
  return repo
end

--- One spelling of a repo URL, which names a dependency's package, so two
--- consumers that write the same repo differently still share its modules.
--- For example, `HTTPS://GitHub.com/me/dep.nvim.git/` becomes
--- `https://github.com/me/dep.nvim`. A `file://` path is kept as written,
--- because its case can matter.
--- @param url string
--- @return string
local function canonical_url(url)
  local scheme, host, path = url:match '^(%a[%w+.-]*://)([^/]*)(.*)$'
  if scheme and host and path and scheme:lower() ~= 'file://' then
    url = scheme:lower() .. host:lower() .. path
  end
  return (url:gsub('/+$', ''):gsub('%.git$', ''))
end

--- @param entry nvelope.deps.ManifestDependency
--- @return nvelope.deps.Dependency
local function parse(entry)
  if type(entry) == 'string' then
    -- The ref is an `@` in the last path segment only, because an earlier `@`
    -- belongs to the location (for example `git@host:me/dep.nvim`).
    local segment = entry:match '[^/]*$' or ''
    local name, ref = segment:match '^(.-)@([^@]+)$'
    local repo = name and entry:sub(1, #entry - #segment) .. name or entry
    return { repo = repo, url = clone_url(repo), ref = ref }
  end
  return {
    repo = entry.repo,
    url = clone_url(entry.repo),
    ref = entry.ref,
    entry = entry.entry,
    root = entry.root,
    exclude = entry.exclude,
  }
end

--- A project stores every dependency one way, `fs` unless its manifest says
--- `bundle`.
--- @param manifest nvelope.deps.Manifest
--- @return 'fs'?
local function storage(manifest) return manifest.storage ~= 'bundle' and 'fs' or nil end

--- Both manifest sections as one table, because every command treats a dev
--- dependency like any other; only a build of the project tells them apart.
--- @param manifest nvelope.deps.Manifest
--- @return table<string, nvelope.deps.Dependency>
local function dependencies(manifest)
  local deps = {}
  for alias, entry in pairs(manifest.dependencies) do
    deps[alias] = parse(entry)
  end
  for alias, entry in pairs(manifest.dev_dependencies) do
    deps[alias] = parse(entry)
    deps[alias].dev = true
  end
  for _, dep in pairs(deps) do
    dep.storage = storage(manifest)
  end
  return deps
end

--- Record `entry` in the section `dev` names. An alias lives in exactly one
--- section, so this also clears it from the other, and a nil entry clears both.
--- @param manifest nvelope.deps.Manifest
--- @param alias string
--- @param entry nvelope.deps.ManifestDependency?
--- @param dev boolean?
local function record(manifest, alias, entry, dev)
  manifest.dependencies[alias] = not dev and entry or nil
  manifest.dev_dependencies[alias] = dev and entry or nil
end

--- @param dep nvelope.deps.Dependency | nvelope.deps.LockEntry
--- @return nvelope.bundle.BuildSettings
local function settings(dep)
  return { entry = dep.entry, root = dep.root, exclude = dep.exclude }
end

--- @param dep nvelope.deps.Dependency
--- @return nvelope.deps.ManifestDependency
local function manifest_entry(dep)
  if not next(settings(dep)) then return dep.repo .. (dep.ref and '@' .. dep.ref or '') end
  return {
    repo = dep.repo,
    ref = dep.ref,
    entry = dep.entry,
    root = dep.root,
    exclude = dep.exclude,
  }
end

--- A lock entry still describes a dependency when it records the same source,
--- ref, build settings, and storage. A dependency with no ref pins nothing
--- yet, so it never matches.
--- @param dep nvelope.deps.Dependency
--- @param entry nvelope.deps.LockEntry
--- @return boolean
local function locked(dep, entry)
  return dep.ref ~= nil
    and entry.source == dep.url
    and entry.ref == dep.ref
    and entry.storage == dep.storage
    and vim.deep_equal(settings(entry), settings(dep))
end

--- Fill in what `dep.ref` names. A locked dependency takes its kind from the
--- lock, so only a new or changed ref asks the remote, and a dependency with
--- no ref gets the newest stable tag.
--- @param dep nvelope.deps.Dependency
--- @param entry nvelope.deps.LockEntry? the lock entry
--- @return nvelope.deps.Resolved
local function resolve(dep, entry)
  if dep.kind then
    return dep --[[@as nvelope.deps.Resolved]]
  end
  if entry and locked(dep, entry) then
    dep.kind = entry.kind
  elseif dep.ref then
    dep.kind = git.ref_kind(dep.url, dep.ref)
  else
    dep.ref, dep.kind = git.latest_tag(dep.url), 'tag'
  end
  return dep --[[@as nvelope.deps.Resolved]]
end

--- Commands walk dependencies in sorted order, so their output and the order
--- of their writes never depend on table iteration.
--- @param t table<string, any>
--- @return string[]
local function sorted_keys(t)
  local keys = vim.tbl_keys(t)
  table.sort(keys)
  return keys
end

--- A project's files are in `dir`, or in the cwd when `dir` is nil, so that
--- messages about the cwd's project name its files as the user sees them.
--- @param dir string?
--- @param file string
--- @return string
local function in_project(dir, file) return dir and dir .. '/' .. file or file end

--- Where `file` is: under its own name, or under its legacy name in a
--- dependency's checkout that has only that.
--- @param dir string? a dependency's checkout, or nil for the project
--- @param file string MANIFEST or LOCK
--- @return string
local function project_file(dir, file)
  local path, legacy = in_project(dir, file), in_project(dir, LEGACY[file])
  if vim.uv.fs_stat(path) or not vim.uv.fs_stat(legacy) then return path end
  if not dir then die(('found %s; run `nvl migrate` to rename it'):format(legacy)) end
  return legacy
end

--- @param content string
--- @return boolean
local function has_conflicts(content) return ('\n' .. content):find('\n<<<<<<<', 1, true) ~= nil end

--- An unresolved git merge leaves both sides of a file in it, each whole
--- outside the other's sections. The base section of `diff3` style is neither.
--- @param content string? nil when the file does not exist
--- @return string? ours the whole file when it has no conflicts
--- @return string? theirs
local function conflict_sides(content)
  if not content or not has_conflicts(content) then return content end
  local ours, theirs, section = {}, {}, nil
  for line in vim.gsplit(content, '\n', { plain = true }) do
    if vim.startswith(line, '<<<<<<<') then
      section = 'ours'
    elseif vim.startswith(line, '|||||||') then
      section = 'base'
    elseif line == '=======' then
      section = 'theirs'
    elseif vim.startswith(line, '>>>>>>>') then
      section = nil
    else
      if section == nil or section == 'ours' then ours[#ours + 1] = line end
      if section == nil or section == 'theirs' then theirs[#theirs + 1] = line end
    end
  end
  return table.concat(ours, '\n'), table.concat(theirs, '\n')
end

--- A missing manifest is valid: `install` creates one. The absent value still
--- goes through the schema, so its defaults come from one place.
--- @param dir string?
--- @return nvelope.deps.Manifest
local function read_manifest(dir)
  local path = project_file(dir, MANIFEST)
  local content = files.read(path)
  if content and has_conflicts(content) then
    die(('%s has merge conflicts; resolve them first'):format(path))
  end
  local manifest = content and files.decode_json(content, path) or {}
  return check_manifest(manifest, path)
end

--- The project's module root is `lua/<name>/`: the manifest's `name`, else the
--- one package under `lua/`.
--- @param manifest nvelope.deps.Manifest
--- @param dir string?
--- @return string
local function module_name(manifest, dir)
  local hint = ('add "name" to %s'):format(in_project(dir, MANIFEST))
  return manifest.name or bundle.package_name(in_project(dir, 'lua'), hint)
end

--- The package name the cwd's project declares, which every module of a build
--- of that project belongs to. A source root outside the project is another
--- project's code, so it gets nil, as does a manifest that names none.
--- @param root string the build's source root
--- @return string?
function M.manifest_name(root)
  local project = vim.fn.fnamemodify('.', ':p')
  if not vim.startswith(vim.fn.fnamemodify(root, ':p'), project) then return nil end
  return read_manifest().name
end

--- @class nvelope.deps.Project
--- @field name? string inferred on first use, so commands that fail early never need it
--- @field manifest nvelope.deps.Manifest
--- @field lock nvelope.deps.Lock
--- @field conflicted boolean the lock file holds both sides of an unresolved merge
--- @field overrides nvelope.deps.Overrides

--- @alias nvelope.deps.Overrides table<string, nvelope.deps.Dependency> each replacement, by the canonical URL of the repo it replaces

--- A bundle is checked by the sha256 of its file, and `fs` storage by the
--- sha256 of each file it writes, so an entry records the one its storage
--- needs.
--- @param entry nvelope.deps.LockEntry
--- @return boolean
local function has_its_check(entry)
  if entry.storage == 'fs' then return entry.files ~= nil and entry.sha256 == nil end
  return entry.sha256 ~= nil and entry.files == nil
end

--- A missing lock is valid, as a missing manifest is.
--- @param content string?
--- @param path string
--- @return nvelope.deps.Lock
local function check_lock(content, path)
  local lock = content and files.decode_json(content, path) or { lock_version = LOCK_VERSION }
  if type(lock) == 'table' then lock.dependencies = lock.dependencies or {} end
  rethrow(pcall(types.check, lock, 'nvelope.deps.Lock', path))
  --- @cast lock nvelope.deps.Lock
  for alias, entry in pairs(lock.dependencies) do
    if not has_its_check(entry) then
      die(('%s: %s: A bundle records sha256, and fs storage records files'):format(path, alias))
    end
  end
  return lock
end

--- @param dir string?
--- @return nvelope.deps.Lock
local function read_lock(dir)
  local path = project_file(dir, LOCK)
  return check_lock(files.read(path), path)
end

--- The files that the `fs` dependencies `aliases` hold, as their lock entries
--- record them, relative to the project directory.
--- @param lock nvelope.deps.Lock
--- @param aliases string[]
--- @return table<string, true>
local function locked_files(lock, aliases)
  local found = {}
  for _, alias in ipairs(aliases) do
    local entry = lock.dependencies[alias]
    for path in pairs(entry and entry.files or {}) do
      found[path] = true
    end
  end
  return found
end

--- @return nvelope.deps.Manifest
local function read_local_manifest()
  local content = files.read(LOCAL_MANIFEST)
  local overrides = content and files.decode_json(content, LOCAL_MANIFEST) or {}
  return check_manifest(overrides, LOCAL_MANIFEST)
end

--- @param manifest nvelope.deps.Manifest
--- @return nvelope.deps.Overrides
local function read_overrides(manifest)
  local overrides = read_local_manifest()
  for key in pairs(overrides) do
    if key ~= 'dependencies' and key ~= 'dev_dependencies' then
      die(
        ('%s sets %s; it may set only dependencies and dev_dependencies'):format(
          LOCAL_MANIFEST,
          key
        )
      )
    end
  end
  local replacements = {}
  for _, section in ipairs { 'dependencies', 'dev_dependencies' } do
    for alias, entry in pairs(overrides[section]) do
      local base = manifest[section][alias]
      if not base then
        die(
          ('%s overrides %s, which %s does not list in %s'):format(
            LOCAL_MANIFEST,
            alias,
            MANIFEST,
            section
          )
        )
      end
      local original, replacement = parse(base), parse(entry)
      for key, value in pairs(settings(original)) do
        replacement[key] = replacement[key] or value
      end
      replacement.storage = 'fs'
      replacements[canonical_url(original.url)] = replacement
    end
  end
  if next(replacements) and not storage(manifest) then
    die(('%s needs fs storage, but %s stores bundles'):format(LOCAL_MANIFEST, MANIFEST))
  end
  return replacements
end

--- A project with neither file is valid: `install` creates both.
--- @return nvelope.deps.Project
local function load_project()
  local manifest, content = read_manifest(), files.read(project_file(nil, LOCK))
  local ours, theirs_content = conflict_sides(content)
  local lock, theirs = check_lock(ours, LOCK), theirs_content and check_lock(theirs_content, LOCK)
  if theirs then
    -- The manifest was merged by hand, so it decides which side still
    -- describes each dependency; one that neither side describes is resolved.
    local deps = dependencies(manifest)
    for alias, entry in pairs(theirs.dependencies) do
      local ours = lock.dependencies[alias]
      if not (ours and deps[alias] and locked(deps[alias], ours)) then
        lock.dependencies[alias] = entry
      end
    end
  end
  return {
    name = manifest.name,
    manifest = manifest,
    lock = lock,
    conflicted = theirs ~= nil,
    overrides = read_overrides(manifest),
  }
end

--- @param project nvelope.deps.Project
--- @return string
local function project_name(project)
  project.name = project.name or module_name(project.manifest)
  return project.name
end

--- Where a project with module root `name` vendors `alias`, relative to the
--- project directory.
--- @param name string
--- @param alias string
--- @return string
local function vendored_path(name, alias) return ('lua/%s/vendor/%s.lua'):format(name, alias) end

--- The registry of project `name`: the directory that `fs` storage writes
--- into, and the module path its requires start with. It is `vendor/` itself,
--- because every registry file lives in a folder named after its repository,
--- and a shim is a file named after its alias, so neither can take the
--- other's place.
--- @param name string
--- @return string dir, string prefix
local function registry_of(name) return ('lua/%s/vendor'):format(name), name .. '.vendor' end

--- The excludes that leave `paths`, relative to `dir`, out of a build from
--- `root`. An exclude is matched against the path below the root, and a file
--- outside the root is never bundled, so only the paths under `root` need one.
--- @param root string
--- @param dir string?
--- @param paths string[]
--- @return string[]
local function excludes_below(root, dir, paths)
  local below = vim.fn.fnamemodify(root, ':p')
  local excludes = {}
  for _, path in ipairs(paths) do
    local file = vim.fn.fnamemodify(in_project(dir, path), ':p')
    if vim.startswith(file, below) then excludes[#excludes + 1] = file:sub(#below + 1) end
  end
  return excludes
end

--- The files that only dev dependencies vendor, relative to the project
--- directory: each dev dependency's vendored file, and the registry files that
--- no other dependency reaches.
--- @param name string the project's module root
--- @param manifest nvelope.deps.Manifest
--- @param lock nvelope.deps.Lock
--- @return string[] sorted
local function dev_only(name, manifest, lock)
  local aliases = sorted_keys(manifest.dev_dependencies)
  local found = locked_files(lock, aliases)
  for _, alias in ipairs(aliases) do
    found[vendored_path(name, alias)] = true
  end
  local kept = locked_files(lock, sorted_keys(manifest.dependencies))
  return vim.tbl_filter(function(path) return not kept[path] end, sorted_keys(found))
end

--- A project vendors its dev dependencies only for developing it, so no build
--- of the project includes them. This returns them as excludes for a build of
--- the project in `dir` (the cwd when nil) from `root`.
--- @param root string the build's source root
--- @param dir string? the project directory, which holds its manifest
--- @return string[]
function M.dev_excludes(root, dir)
  local manifest = read_manifest(dir)
  -- Returning before the name is inferred keeps a project without dev
  -- dependencies buildable when its name is ambiguous.
  if not next(manifest.dev_dependencies) then return {} end
  return excludes_below(root, dir, dev_only(module_name(manifest, dir), manifest, read_lock(dir)))
end

--- Where a project with module root `name` lists the files git ignores.
--- @param name string
--- @return string
local function gitignore_of(name) return registry_of(name) .. '/.gitignore' end

--- Dev dependencies are only for developing the project, so git ignores their
--- files, and `install` restores them in a fresh clone. Generated virtual
--- modules stay out of the list: the source requires them at run time, so a
--- fresh clone needs them committed. The list sits in `vendor/`, which nvelope
--- owns, so it never touches the project's own ignores.
--- @param project nvelope.deps.Project
--- @return string
local function gitignore(project)
  local name = project_name(project)
  local paths = dev_only(name, project.manifest, project.lock)
  local lines = { '# Written by `nvl install`: the files only development uses.' }
  for _, path in ipairs(paths) do
    lines[#lines + 1] = path:sub(#registry_of(name) + 1)
  end
  return table.concat(lines, '\n') .. '\n'
end

--- @param project nvelope.deps.Project
local function save_project(project)
  project.manifest.name = project_name(project)
  project.lock.lock_version = LOCK_VERSION
  -- Most projects have no dev dependencies, so their manifest keeps no empty
  -- section for them.
  local manifest = vim.deepcopy(project.manifest)
  if not next(manifest.dev_dependencies) then manifest.dev_dependencies = nil end
  files.write_json(MANIFEST, manifest)
  files.write_json(LOCK, project.lock)
  files.write(gitignore_of(project_name(project)), gitignore(project))
end

--- Every file a project in `dir` vendors, as excludes for a build from
--- `root`: each dependency's vendored file and every `fs` file its lock
--- records. `fs` storage builds those dependencies on their own instead.
--- @param root string
--- @param dir string
--- @param manifest nvelope.deps.Manifest
--- @return string[]
local function vendored_excludes(root, dir, manifest)
  local aliases = sorted_keys(dependencies(manifest))
  if #aliases == 0 then return {} end
  local name = module_name(manifest, dir)
  local paths = vim.tbl_map(function(alias) return vendored_path(name, alias) end, aliases)
  vim.list_extend(paths, sorted_keys(locked_files(read_lock(dir), aliases)))
  return excludes_below(root, dir, paths)
end

--- Record `node` under `alias` in `tree`, and the tree below it under paths
--- that start with `alias`, e.g. `inner/leaf` for `leaf` below `inner`.
--- @param tree table<string, nvelope.deps.LockedDependency>
--- @param alias string
--- @param node nvelope.deps.LockedDependency|nvelope.deps.LockEntry
--- @param below table<string, nvelope.deps.LockedDependency>?
local function add_subtree(tree, alias, node, below)
  tree[alias] =
    { source = node.source, ref = node.ref, commit = node.commit, storage = node.storage }
  for path, sub in pairs(below or {}) do
    tree[alias .. '/' .. path] = sub
  end
end

--- Check out `ref` and build it exactly as `nvl bundle` would in that
--- checkout, with the consumer's settings as its arguments. Of the
--- dependency's own `nvelope.json`, only its dev dependencies are read for
--- the build, so any Lua repository can be vendored; its runtime dependencies
--- and their lock entries are read only to record what the bundle holds.
--- Returns the vendored file's content, the alias (`alias`, else the entry's
--- package, else the root's one package), the commit that was built, and the
--- dependencies it brings, by alias path.
--- @param dep nvelope.deps.Dependency
--- @param kind nvelope.git.RefKind
--- @param ref string
--- @param alias string?
--- @return string content, string alias, string commit, table<string, nvelope.deps.LockedDependency> tree
local function build_from_source(dep, kind, ref, alias)
  local checkout = vim.fn.tempname()
  local out = checkout .. '.bundle.lua'
  -- The checkout and output are removed whether or not the build succeeds.
  local ok, built = pcall(function()
    local commit = git.checkout(dep.url, kind, ref, checkout)
    local root = checkout .. '/' .. (dep.root or bundle.DEFAULT_ROOT)
    local exclude = vim.list_extend(M.dev_excludes(root, checkout), dep.exclude or {})
    local tree = {}
    if vim.uv.fs_stat(project_file(checkout, MANIFEST)) then
      local lock = read_lock(checkout)
      for _, name in ipairs(sorted_keys(read_manifest(checkout).dependencies)) do
        local entry = lock.dependencies[name]
        if entry then add_subtree(tree, name, entry, entry.dependencies) end
      end
    end
    bundle.bundle {
      entry = dep.entry,
      root = root,
      exclude = exclude,
      out = out,
      salt = canonical_url(dep.url),
    }
    local name = alias
      or dep.entry and dep.entry:match '^[^.]+'
      or bundle.package_name(root, 'pass an entry or --as')
    -- build either wrote `out` or raised, so the file is there to read.
    local bundle = files.read(out) --[[@as string]]
    return { content = VENDORED_HEADER .. bundle, alias = name, commit = commit, tree = tree }
  end)
  vim.fn.delete(checkout, 'rf')
  vim.fn.delete(out)
  if not ok then error(built, 0) end
  return built.content, built.alias, built.commit, built.tree
end

local WORKTREE_COMMIT = 'worktree'

--- @type fun(dep: nvelope.deps.Dependency, dir: string, commit: string, alias: string?, overrides: nvelope.deps.Overrides): nvelope.deps.FsBuild
local link_fs

--- @class nvelope.deps.FsBuild
--- @field modules table<string, nvelope.registry.Module> registry name -> module
--- @field main string the registry name the shim returns: the entry, else a table of loaders
--- @field commit string
--- @field alias string
--- @field tree table<string, nvelope.deps.LockedDependency> what it brings, by alias path

--- @param dep nvelope.deps.Dependency
--- @param kind nvelope.git.RefKind
--- @param ref string
--- @param alias string?
--- @param overrides nvelope.deps.Overrides
--- @return nvelope.deps.FsBuild
local function build_fs(dep, kind, ref, alias, overrides)
  local checkout = vim.fn.tempname()
  -- The checkout is removed whether or not the build succeeds.
  local ok, built = pcall(
    function()
      return link_fs(dep, checkout, git.checkout(dep.url, kind, ref, checkout), alias, overrides)
    end
  )
  vim.fn.delete(checkout, 'rf')
  if not ok then error(built, 0) end
  return built
end

--- @param dep nvelope.deps.Dependency
--- @param alias string
--- @param overrides nvelope.deps.Overrides
--- @return nvelope.deps.FsBuild
local function build_override(dep, alias, overrides)
  if dep.ref then
    local resolved = resolve(dep)
    return build_fs(dep, resolved.kind, resolved.ref, alias, overrides)
  end
  local dir = vim.fn.fnamemodify(dep.url, ':p')
  if vim.fn.isdirectory(dir) == 0 then
    die(
      ('%s overrides %s with %s, which has no ref and is not a folder'):format(
        LOCAL_MANIFEST,
        alias,
        dep.repo
      )
    )
  end
  return link_fs(dep, dir, WORKTREE_COMMIT, alias, overrides)
end

--- A dependency's own `nvelope.json` is authoritative for what it vendors:
--- each of its runtime dependencies is built from source at the commit its
--- lock records, also as `fs`, and its vendored copies are left out of its
--- build. Its `require '<name>.vendor.<alias>'` then links to the modules
--- just built, so a library vendored by two dependencies is one set of
--- modules. A dependency without a manifest is linked from its files as they
--- are.
--- @param dep nvelope.deps.Dependency
--- @param dir string the dependency's files
--- @param commit string what `dir` holds, which names its registry folder
--- @param alias string?
--- @param overrides nvelope.deps.Overrides
--- @return nvelope.deps.FsBuild
function link_fs(dep, dir, commit, alias, overrides)
  local root = dir .. '/' .. (dep.root or bundle.DEFAULT_ROOT)
  local modules, extern, tree = {}, {}, {}
  local exclude = vim.deepcopy(dep.exclude or {})
  if vim.uv.fs_stat(project_file(dir, MANIFEST)) then
    local manifest, lock = read_manifest(dir), read_lock(dir)
    vim.list_extend(exclude, vendored_excludes(root, dir, manifest))
    for _, name in ipairs(sorted_keys(manifest.dependencies)) do
      local sub = parse(manifest.dependencies[name])
      local replacement = overrides[canonical_url(sub.url)]
      local locked_entry = lock.dependencies[name]
      local sub_built, sub_ref
      if replacement then
        sub_built, sub_ref =
          build_override(replacement, name, overrides), replacement.ref or WORKTREE_COMMIT
      elseif locked_entry then
        sub_built, sub_ref =
          build_fs(sub, 'rev', locked_entry.commit, name, overrides), locked_entry.ref
      else
        local resolved = resolve(sub)
        sub_built, sub_ref =
          build_fs(sub, resolved.kind, resolved.ref, name, overrides), resolved.ref
      end
      local node = { source = sub.url, ref = sub_ref, commit = sub_built.commit, storage = 'fs' }
      add_subtree(tree, name, node, sub_built.tree)
      modules = vim.tbl_extend('force', modules, sub_built.modules)
      extern[('%s.vendor.%s'):format(module_name(manifest, dir), name)] = sub_built.main
    end
  end

  local url = canonical_url(dep.url)
  local folder = registry.folder(url, commit)
  local linked = bundle.link {
    root = root,
    exclude = exclude,
    entry = dep.entry,
    folder = folder,
    key = url .. '@' .. commit,
    extern = extern,
  }
  modules = vim.tbl_extend('force', modules, linked.modules)
  local main = linked.entry
  if not main then
    local path = registry.index_path(folder)
    main = registry.name(path, '@index')
    modules[main] = {
      path = path,
      name = main,
      key = url .. '@' .. commit,
      text = registry.index(linked.names),
    }
  end
  return {
    modules = modules,
    main = main,
    commit = commit,
    tree = tree,
    alias = alias
      or dep.entry and dep.entry:match '^[^.]+'
      or bundle.package_name(root, 'pass an entry or --as'),
  }
end

--- What `fs` storage writes for `built` in project `name`: each file's
--- content, by its path relative to the project, i.e. the shim and every
--- registry file the shim reaches.
--- @param name string
--- @param built nvelope.deps.FsBuild
--- @return table<string, string>
local function fs_layout(name, built)
  local registry_dir, prefix = registry_of(name)
  local contents =
    { [vendored_path(name, built.alias)] = registry.shim(prefix, built.modules[built.main]) }
  local pending = { built.main }
  while #pending > 0 do
    local module = built.modules[table.remove(pending)]
    local file = registry_dir .. '/' .. module.path
    if not contents[file] then
      contents[file] = registry.render(module, prefix)
      vim.list_extend(pending, registry.refs(module.text, registry.PLACEHOLDER))
    end
  end
  return contents
end

--- The sha256 of each file in `contents`, which the lock records.
--- @param contents table<string, string>
--- @return table<string, string>
local function hashes(contents)
  return vim.tbl_map(function(content) return vim.fn.sha256(content) end, contents)
end

--- @param contents table<string, string>
local function write_all(contents)
  for path, content in pairs(contents) do
    files.write(path, content)
  end
end

--- Whether every file an `fs` lock entry records still has its locked hash.
--- @param locked table<string, string> path -> sha256
--- @return boolean
local function fs_intact(locked)
  for path, sha256 in pairs(locked) do
    local content = files.read(path)
    if not content or vim.fn.sha256(content) ~= sha256 then return false end
  end
  return true
end

--- `vendor/` belongs to nvelope, so every file there that the lock does not
--- record, besides its `.gitignore`, is a leftover: from an older lock, or put
--- there by hand.
--- @param project nvelope.deps.Project
--- @param override_files table<string, true> the files the overrides wrote
--- @return string[]
local function strays(project, override_files)
  local name = project_name(project)
  local vendor_dir = registry_of(name)
  local kept = vim.tbl_extend(
    'keep',
    locked_files(project.lock, vim.tbl_keys(project.lock.dependencies)),
    override_files
  )
  for _, kind in ipairs(virtual.NAMES) do
    kept[virtual.dev_path(name, kind)] = true
  end
  kept[gitignore_of(name)] = true
  for alias in pairs(project.lock.dependencies) do
    kept[vendored_path(name, alias)] = true
  end
  local found = {}
  for rel, type in vim.fs.dir(vendor_dir, {
    depth = math.huge --[[@as integer]],
  }) do
    local path = vendor_dir .. '/' .. rel
    if type ~= 'directory' and not kept[path] then found[#found + 1] = path end
  end
  table.sort(found)
  return found
end

--- The files in the project's `vendor/` that its lock does not record, i.e.
--- what the next `install` would delete. A tree with neither a manifest nor a
--- lock does not use nvelope, so its `vendor/` is its own and holds no strays.
--- @return string[]
function M.strays()
  if
    not vim.uv.fs_stat(project_file(nil, MANIFEST))
    and not vim.uv.fs_stat(project_file(nil, LOCK))
  then
    return {}
  end
  return strays(load_project(), {})
end

--- Delete every stray file, then each folder that this leaves empty.
--- @param project nvelope.deps.Project
--- @param override_files table<string, true> the files the overrides wrote
local function collect_garbage(project, override_files)
  local vendor_dir = registry_of(project_name(project))
  for _, path in ipairs(strays(project, override_files)) do
    os.remove(path)
    local folder = vim.fs.dirname(path)
    while folder ~= vendor_dir and vim.uv.fs_rmdir(folder) do
      folder = vim.fs.dirname(folder)
    end
  end
end

--- @param project nvelope.deps.Project
--- @return string[] sorted
local function overridden_aliases(project)
  local deps = dependencies(project.manifest)
  return vim.tbl_filter(
    function(alias) return project.overrides[canonical_url(deps[alias].url)] ~= nil end,
    sorted_keys(deps)
  )
end

--- The aliases that the cwd's `nvelope.local.json` overrides, sorted.
--- @return string[]
function M.overridden() return overridden_aliases(load_project()) end

--- @param project nvelope.deps.Project
--- @param dep nvelope.deps.Dependency
--- @param entry nvelope.deps.LockEntry?
--- @return boolean
local function affected_by_override(project, dep, entry)
  if project.overrides[canonical_url(dep.url)] then return true end
  for _, node in pairs(entry and entry.dependencies or {}) do
    if project.overrides[canonical_url(node.source)] then return true end
  end
  return false
end

--- The virtual modules' development files that differ from what `install`
--- would write.
--- @param project nvelope.deps.Project
--- @return string[] paths sorted
local function stale_dev_files(project)
  local contents = virtual.dev_files(project_name(project))
  return vim.tbl_filter(
    function(path) return files.read(path) ~= contents[path] end,
    sorted_keys(contents)
  )
end

--- Write each virtual module's development file that differs from its file.
--- @param project nvelope.deps.Project
--- @return string[] kinds the kinds of the files written
local function write_dev_files(project)
  local written = {}
  local contents = virtual.dev_files(project_name(project))
  for _, path in ipairs(sorted_keys(contents)) do
    if files.read(path) ~= contents[path] then
      files.write(path, contents[path])
      written[#written + 1] = path:match '([^/]+)%.lua$'
    end
  end
  return written
end

--- Write the virtual modules' development files of the cwd's project, and
--- return the kinds written. A tree without a manifest gets none.
--- @return string[]
function M.write_dev_files()
  if not files.read(MANIFEST) then return {} end
  return write_dev_files(load_project())
end

--- @param project nvelope.deps.Project
--- @return string[] aliases the overrides rebuilt
--- @return string[] kinds of restored virtual modules
local function finish_vendor_change(project)
  local deps = dependencies(project.manifest)
  local written, aliases = {}, {}
  for _, alias in ipairs(sorted_keys(deps)) do
    local dep, entry = deps[alias], project.lock.dependencies[alias]
    if affected_by_override(project, dep, entry) then
      local replacement = project.overrides[canonical_url(dep.url)]
      local built = replacement and build_override(replacement, alias, project.overrides)
        or build_fs(dep, 'rev', entry.commit, alias, project.overrides)
      local contents = fs_layout(project_name(project), built)
      write_all(contents)
      for path in pairs(contents) do
        written[path] = true
      end
      aliases[#aliases + 1] = alias
    end
  end
  collect_garbage(project, written)
  save_project(project)
  return aliases, write_dev_files(project)
end

--- Resolve and build `dep`, and record the result in both files. A file the
--- lock does not know was not vendored by install, so it is only replaced
--- under `force`.
--- @param project nvelope.deps.Project
--- @param dep nvelope.deps.Dependency
--- @param alias string? overrides the package name as the file name
--- @param force boolean?
--- @param commit string? build this commit of the resolved ref, not its tip
--- @return string alias, string path
local function add(project, dep, alias, force, commit)
  local resolved = resolve(dep, alias and project.lock.dependencies[alias])
  local kind, ref = resolved.kind, resolved.ref
  if commit then
    kind, ref = 'rev', commit
  end
  local name = project_name(project)
  --- @type fun(path: string)
  local write
  local commit, sha256, fs_files, tree
  if dep.storage == 'fs' then
    local built = build_fs(dep, kind, ref, alias, {})
    local contents = fs_layout(name, built)
    alias, commit, tree, fs_files = built.alias, built.commit, built.tree, hashes(contents)
    write = function() write_all(contents) end
  else
    local content
    content, alias, commit, tree = build_from_source(dep, kind, ref, alias)
    sha256 = vim.fn.sha256(content)
    write = function(path) files.write(path, content) end
  end

  local path = vendored_path(name, alias)
  if not force and not project.lock.dependencies[alias] and files.read(path) then
    die(('%s exists but is not in the lock; move it, pass --as, or pass --force'):format(path))
  end
  write(path)

  record(project.manifest, alias, manifest_entry(dep), dep.dev)
  project.lock.dependencies[alias] = {
    source = dep.url,
    ref = resolved.ref,
    kind = resolved.kind,
    commit = commit,
    built_with = version,
    storage = dep.storage,
    sha256 = sha256,
    files = fs_files,
    dependencies = next(tree) and tree or nil,
    entry = dep.entry,
    root = dep.root,
    exclude = dep.exclude,
  }
  return alias, path
end

--- Rebuild the locked commit, not the ref, so a moved tag or an advanced
--- branch cannot change what is restored. The lock pins the source, so the
--- rebuilt bytes may differ from the recorded hashes, which only witness the
--- last build: a newer nvelope can emit other bytes from the same commit.
--- @param dep nvelope.deps.Dependency
--- @param alias string
--- @param entry nvelope.deps.LockEntry updated to witness this build when `record`
--- @param path string
--- @param name string the project's module root
--- @param record boolean
local function restore(dep, alias, entry, path, name, record)
  if entry.files then
    local contents = fs_layout(name, build_fs(dep, 'rev', entry.commit, alias, {}))
    write_all(contents)
    if record then
      entry.files, entry.built_with = hashes(contents), version
    end
    return
  end
  local content = build_from_source(dep, 'rev', entry.commit, alias)
  files.write(path, content)
  if record then
    entry.sha256, entry.built_with = vim.fn.sha256(content), version
  end
end

--- @class nvelope.deps.InstallOptions: nvelope.bundle.BuildSettings
--- @field as? string overrides the package name as the file name
--- @field force? boolean overwrite a file that install did not create
--- @field dev? boolean record it under `dev_dependencies`

--- @param spec string `repo[@ref]`
--- @param opts nvelope.deps.InstallOptions
--- @return string alias, string path
function M.install(spec, opts)
  local project = load_project()
  local dep = parse(spec)
  dep.entry, dep.root, dep.exclude, dep.dev = opts.entry, opts.root, opts.exclude, opts.dev
  dep.storage = storage(project.manifest)
  local alias, path = add(project, dep, opts.as, opts.force)
  finish_vendor_change(project)
  return alias, path
end

--- Move a project from nvim-bundle, nvelope's former name: rename its files,
--- then rebuild each locked dependency at its locked commit, because the files
--- nvim-bundle generated name a loader and registry that nvelope does not
--- link. Returns one line per change, then one per line of a tracked file that
--- still names nvim-bundle, which only its author can rewrite.
--- @return string[]
function M.migrate()
  local changes = {}
  for _, file in ipairs { MANIFEST, LOCK } do
    if vim.uv.fs_stat(LEGACY[file]) and not vim.uv.fs_stat(file) then
      git.move(LEGACY[file], file)
      changes[#changes + 1] = ('renamed %s to %s'):format(LEGACY[file], file)
    end
  end

  local project = load_project()
  local deps = dependencies(project.manifest)
  for _, alias in ipairs(sorted_keys(project.lock.dependencies)) do
    local entry = project.lock.dependencies[alias]
    if deps[alias] and locked(deps[alias], entry) then
      add(project, deps[alias], alias, false, entry.commit)
      changes[#changes + 1] = 'rebuilt ' .. alias
    end
  end
  finish_vendor_change(project)

  local mise = files.read 'mise.toml'
  local pin = ('"github:jrop/nvelope.nvim" = "%s"'):format(version)
  local repinned, count = (mise or ''):gsub('"github:jrop/nvim%-bundle"%s*=%s*"[^"\n]*"', pin)
  if count > 0 then
    files.write('mise.toml', repinned)
    changes[#changes + 1] = ('pinned nvelope %s in mise.toml'):format(version)
  end

  for _, line in ipairs(git.grep('nvim-bundle', registry_of(project_name(project)))) do
    changes[#changes + 1] = 'still mentions nvim-bundle: ' .. line
  end
  return changes
end

--- @param alias string
function M.remove(alias)
  local project = load_project()
  if not dependencies(project.manifest)[alias] then die(alias .. ' is not a dependency') end
  os.remove(vendored_path(project_name(project), alias))
  record(project.manifest, alias, nil)
  project.lock.dependencies[alias] = nil
  finish_vendor_change(project)
end

--- @param overrides nvelope.deps.Manifest
local function write_local_manifest(overrides)
  if not next(overrides.dependencies) and not next(overrides.dev_dependencies) then
    os.remove(LOCAL_MANIFEST)
    return
  end
  files.write_json(LOCAL_MANIFEST, {
    dependencies = next(overrides.dependencies) and overrides.dependencies or nil,
    dev_dependencies = next(overrides.dev_dependencies) and overrides.dev_dependencies or nil,
  })
end

--- Override `alias` with `spec` in `nvelope.local.json`, then sync.
--- @param alias string
--- @param spec string `repo[@ref]`
--- @return string[]
function M.link(alias, spec)
  local manifest = read_manifest()
  local section = manifest.dependencies[alias] and 'dependencies'
    or manifest.dev_dependencies[alias] and 'dev_dependencies'
  if not section then die(alias .. ' is not a dependency') end
  local overrides = read_local_manifest()
  overrides[section][alias] = spec
  write_local_manifest(overrides)
  return M.sync()
end

--- Remove the override of `alias` from `nvelope.local.json`, then sync.
--- @param alias string
--- @return string[]
function M.unlink(alias)
  local overrides = read_local_manifest()
  if not overrides.dependencies[alias] and not overrides.dev_dependencies[alias] then
    die(('%s does not override %s'):format(LOCAL_MANIFEST, alias))
  end
  overrides.dependencies[alias], overrides.dev_dependencies[alias] = nil, nil
  write_local_manifest(overrides)
  return M.sync()
end

--- @param commit string?
--- @return string
local function short(commit) return commit and commit:sub(1, 7) or '(unlocked)' end

--- Where `update` would move a resolved dependency, or nil when it is current
--- or a rev. A tag moves to the newest stable tag, and a branch to its remote
--- head, compared with the locked commit.
--- @param dep nvelope.deps.Resolved
--- @param entry nvelope.deps.LockEntry? the lock entry
--- @return { from: string, to: string, ref: string }?
local function newer(dep, entry)
  if dep.kind == 'rev' then return nil end
  if dep.kind == 'branch' then
    local head = git.branch_head(dep.url, dep.ref)
    local commit = entry and entry.commit
    if head == commit then return nil end
    return { from = short(commit), to = short(head), ref = dep.ref }
  end
  local newest = git.latest_tag(dep.url)
  if newest == dep.ref then return nil end
  return { from = dep.ref, to = newest, ref = newest }
end

--- Move each dependency, or only `alias`, where `newer` says. Returns one line
--- per change.
--- @param alias string?
--- @return string[]
function M.update(alias)
  local project = load_project()
  local deps = dependencies(project.manifest)
  if alias and not deps[alias] then die(alias .. ' is not a dependency') end

  local changes = {}
  for _, name in ipairs(alias and { alias } or sorted_keys(deps)) do
    local entry = project.lock.dependencies[name]
    local dep = resolve(deps[name], entry)
    local move = newer(dep, entry)
    if move then
      dep.ref = move.ref
      add(project, dep, name)
      changes[#changes + 1] = ('updated %s %s -> %s'):format(name, move.from, move.to)
    end
  end

  finish_vendor_change(project)
  return changes
end

--- Report each dependency that `update` would move, and each rev, without
--- changing any file.
--- @return string[]
function M.outdated()
  local project = load_project()
  local deps = dependencies(project.manifest)
  local lines = {}
  for _, alias in ipairs(sorted_keys(deps)) do
    local entry = project.lock.dependencies[alias]
    local dep = resolve(deps[alias], entry)
    local move = newer(dep, entry)
    if dep.kind == 'rev' then
      lines[#lines + 1] = ('%s is pinned to %s'):format(alias, short(dep.ref))
    elseif move then
      lines[#lines + 1] = ('%s %s -> %s'):format(alias, move.from, move.to)
    end
  end
  return lines
end

--- A fresh clone lacks the git-ignored dev dependencies until `install`.
--- @param project nvelope.deps.Project
--- @param alias string
--- @return boolean
local function is_vendored(project, alias)
  return vim.uv.fs_stat(vendored_path(project_name(project), alias)) ~= nil
end

--- @return string[] aliases the manifest's dependencies without a vendored file, sorted
function M.missing()
  local project = load_project()
  return vim.tbl_filter(
    function(alias) return not is_vendored(project, alias) end,
    sorted_keys(dependencies(project.manifest))
  )
end

--- The tree of vendored dependencies, read from the lock alone, one line per
--- dependency, as `npm ls` prints it. A dependency whose files another one
--- already holds is labeled `deduped`, and its children are not repeated.
--- Only `fs` storage shares files, and only when every dependency above it is
--- `fs` as well, because a bundle carries its own copy of what it vendors.
--- @return string[]
function M.ls()
  local project = load_project()
  local lines = { project_name(project) }
  local seen = {}

  --- @param nodes table<string, nvelope.deps.LockedDependency> alias path -> dependency
  --- @param path string the parent's alias path, or '' for the project
  --- @param indent string
  --- @param shared boolean whether the parent's files are the project's own
  local function print_level(nodes, path, indent, shared)
    local aliases = {}
    for key in pairs(nodes) do
      local alias = key:sub(#path + 1)
      if vim.startswith(key, path) and not alias:find '/' then aliases[#aliases + 1] = alias end
    end
    table.sort(aliases)
    for i, alias in ipairs(aliases) do
      local node = nodes[path .. alias]
      local last = i == #aliases
      local key = canonical_url(node.source) .. '@' .. node.commit
      local fs = shared and node.storage == 'fs'
      local deduped = fs and seen[key]
      if fs then seen[key] = true end
      local missing = path == '' and not is_vendored(project, alias)
      lines[#lines + 1] = ('%s%s %s@%s%s%s%s'):format(
        indent,
        last and '└──' or '├──',
        alias,
        node.ref,
        deduped and ' deduped' or '',
        missing and ' (not installed)' or '',
        project.overrides[canonical_url(node.source)] and ' (local)' or ''
      )
      if not deduped then
        print_level(nodes, path .. alias .. '/', indent .. (last and '    ' or '│   '), fs)
      end
    end
  end

  local nodes = {}
  for alias, entry in pairs(project.lock.dependencies) do
    add_subtree(nodes, alias, entry, entry.dependencies)
  end
  print_level(nodes, '', '', true)
  return lines
end

--- @alias nvelope.deps.SyncAction 'resolve' | 'restore' | 'remove'

--- Whether the vendored files of `alias` still match its lock entry.
--- @param name string
--- @param alias string
--- @param entry nvelope.deps.LockEntry
--- @return boolean
local function intact(name, alias, entry)
  if entry.files then return fs_intact(entry.files) end
  local current = files.read(vendored_path(name, alias))
  return current ~= nil and vim.fn.sha256(current) == entry.sha256
end

--- Decide what each dependency needs before touching anything, so a frozen
--- run can report the whole plan and leave every file as it was.
--- @param project nvelope.deps.Project
--- @param deps table<string, nvelope.deps.Dependency> both manifest sections
--- @return { action: nvelope.deps.SyncAction, alias: string }[]
local function plan_sync(project, deps)
  local plan = {}
  for _, alias in ipairs(sorted_keys(deps)) do
    local entry = project.lock.dependencies[alias]
    if not entry or not locked(deps[alias], entry) then
      plan[#plan + 1] = { action = 'resolve', alias = alias }
    elseif
      not affected_by_override(project, deps[alias], entry)
      and not intact(project_name(project), alias, entry)
    then
      plan[#plan + 1] = { action = 'restore', alias = alias }
    end
  end

  for _, alias in ipairs(sorted_keys(project.lock.dependencies)) do
    if not deps[alias] then plan[#plan + 1] = { action = 'remove', alias = alias } end
  end
  return plan
end

--- @class nvelope.deps.SyncOptions
--- @field frozen? boolean fail instead of changing anything
--- @field force? boolean overwrite a file that install did not create

--- Make `vendor/` match the manifest, using the lock wherever it still
--- applies. Returns one line per dependency that changed.
--- @param opts nvelope.deps.SyncOptions?
--- @return string[]
function M.sync(opts)
  local project = load_project()
  local deps = dependencies(project.manifest)
  local plan = plan_sync(project, deps)
  if opts and opts.frozen then
    local overriding = overridden_aliases(project)
    if #overriding > 0 then
      die(
        ('install --frozen: %s overrides %s'):format(LOCAL_MANIFEST, table.concat(overriding, ', '))
      )
    end
    -- A frozen install changes no file that git tracks. A dev dependency's
    -- own files are git-ignored, so a fresh clone restores them; a file it
    -- shares is also another dependency's, which then fails the check.
    local would = {}
    for _, step in ipairs(plan) do
      if not (step.action == 'restore' and project.manifest.dev_dependencies[step.alias]) then
        would[#would + 1] = ('would %s %s'):format(step.action, step.alias)
      end
    end
    for _, path in ipairs(strays(project, {})) do
      would[#would + 1] = 'would delete ' .. path
    end
    for _, path in ipairs(stale_dev_files(project)) do
      would[#would + 1] = 'would rewrite ' .. path
    end
    local ignores = gitignore_of(project_name(project))
    if files.read(ignores) ~= gitignore(project) then
      would[#would + 1] = 'would rewrite ' .. ignores
    end
    if project.conflicted then
      table.insert(would, 1, ('would rewrite %s, which has merge conflicts'):format(LOCK))
    end
    if #would > 0 then die('install --frozen: ' .. table.concat(would, ', ')) end
  end

  local done = { resolve = 'resolved', restore = 'restored', remove = 'removed' }
  local changes = {}
  for _, step in ipairs(plan) do
    local alias = step.alias
    local path = vendored_path(project_name(project), alias)
    if step.action == 'remove' then
      os.remove(path)
      project.lock.dependencies[alias] = nil
    else
      local dep = deps[alias]
      if step.action == 'resolve' then
        add(project, dep, alias, opts and opts.force)
      else
        local entry = project.lock.dependencies[alias]
        restore(dep, alias, entry, path, project_name(project), not (opts and opts.frozen))
      end
    end
    changes[#changes + 1] = done[step.action] .. ' ' .. alias
  end

  local built, restored = finish_vendor_change(project)
  for _, alias in ipairs(built) do
    changes[#changes + 1] = ('built %s from %s'):format(alias, LOCAL_MANIFEST)
  end
  for _, kind in ipairs(restored) do
    changes[#changes + 1] = 'restored virtual module ' .. kind
  end
  vim.list_extend(changes, build.run('.', { frozen = opts and opts.frozen }))
  local name = project_name(project)
  local vendor_dir = registry_of(name)
  local tracked = git.tracked_ignored(vendor_dir)
  if #tracked > 0 then
    changes[#changes + 1] = (
      'git tracks %d files that %s ignores; untrack them with: '
      .. 'git rm -r --cached --quiet %s && git add %s'
    ):format(#tracked, gitignore_of(name), vendor_dir, vendor_dir)
  end
  return changes
end

return M
