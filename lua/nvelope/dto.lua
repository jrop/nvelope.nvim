--- The shapes of data that cross into nvelope from outside: the manifest and
--- lock files, and the options a Lua caller passes to `bundle`. The classes
--- below are the only definition of each shape: `dto/checks.build.lua` writes
--- their checkers into `dto/checks.lua`. The rules a type cannot state are
--- checked here, after the checkers.
local checks = require 'nvelope.dto.checks'

local M = {}

--- The fields that say how a dependency is built. They appear in the manifest,
--- in the lock, and in `bundle` options.
--- @class nvelope.dto.BuildSettings
--- @field entry? string
--- @field root? string
--- @field exclude? string[]

--- @alias nvelope.dto.RefKind 'tag'|'branch'|'rev'

--- How a project vendors every dependency: `fs`, one file per module in a
--- folder of `vendor/` named after its repository, or `bundle`, one
--- self-contained file per dependency. A manifest that names neither stores
--- `fs`. In the lock, an entry without it is a bundle.
--- @alias nvelope.dto.Storage 'bundle'|'fs'

--- The object form of a manifest entry. It is exact, because a misspelled
--- setting would otherwise be dropped and the dependency built without it.
--- @class (exact) nvelope.dto.DependencyObject: nvelope.dto.BuildSettings
--- @field repo string
--- @field ref? string

--- A manifest entry: `repo[@ref]`, or an object when it has build settings.
--- @alias nvelope.dto.ManifestDependency string|nvelope.dto.DependencyObject

--- Unknown top-level keys pass through, so a rewrite keeps whatever else the
--- user keeps in the file.
--- @class nvelope.dto.Manifest
--- @field name? string
--- @field storage? nvelope.dto.Storage
--- @field dependencies table<string, nvelope.dto.ManifestDependency>
--- @field dev_dependencies table<string, nvelope.dto.ManifestDependency>

--- A dependency that a vendored dependency brings with it, as `ls` prints it.
--- @class (exact) nvelope.dto.LockedDependency
--- @field source string
--- @field ref string
--- @field commit string
--- @field storage? nvelope.dto.Storage

--- What one dependency resolved to. The lock is written by nvelope, so an
--- unknown key means the file was edited or comes from another version.
--- @class (exact) nvelope.dto.LockEntry: nvelope.dto.BuildSettings
--- @field source string
--- @field ref string
--- @field kind nvelope.dto.RefKind
--- @field commit string
--- @field built_with string
--- @field storage? nvelope.dto.Storage
--- @field sha256? string
--- @field files? table<string, string> each file `fs` storage wrote, relative to the project, and its sha256
--- @field dependencies? table<string, nvelope.dto.LockedDependency> the dependencies this one brings with it, keyed by their alias path below it, such as `inner/leaf`

--- The version is checked, so a lock in a format this release does not know
--- is rejected rather than misread.
--- @class nvelope.dto.Lock
--- @field lock_version 1
--- @field dependencies table<string, nvelope.dto.LockEntry>

--- Options for the public `bundle` API. Exact, so a misspelled option fails
--- instead of being silently ignored.
--- @class (exact) nvelope.dto.BundleOptions: nvelope.dto.BuildSettings
--- @field out? string
--- @field bin? boolean
--- @field define? table<string, string> each global name or dotted path, and the Lua expression that replaces it
--- @field salt? string the package every module belongs to, such as a repo URL, which salts each module's hash, so identical code from unrelated packages stays apart

--- @param what string names the value, such as a file name
--- @param message string
--- @return never
local function reject(what, message) error(('nvl: %s: %s'):format(what, message), 0) end

--- These values come from the user, so the error names the file, not the line
--- of nvelope that checks it.
--- @param value any
--- @param name string
--- @param what string
local function check(value, name, what)
  local ok, err = pcall(checks.check, value, name, what)
  if not ok then error('nvl: ' .. err, 0) end
end

--- A manifest, with each section it leaves out empty, so no reader handles a
--- nil that parsing already ruled out.
--- @param value any the decoded file
--- @param what string
--- @return nvelope.dto.Manifest
function M.manifest(value, what)
  if type(value) == 'table' then
    value.dependencies = value.dependencies or {}
    value.dev_dependencies = value.dev_dependencies or {}
  end
  check(value, 'nvelope.dto.Manifest', what)
  --- @cast value nvelope.dto.Manifest
  for alias in pairs(value.dev_dependencies) do
    if value.dependencies[alias] then
      reject(what, 'An alias is listed in dependencies or dev_dependencies, not both')
    end
  end
  return value
end

--- A bundle is checked by the sha256 of its file, and `fs` storage by the
--- sha256 of each file it writes, so an entry records the one its storage
--- needs.
--- @param entry nvelope.dto.LockEntry
--- @return boolean
local function has_its_check(entry)
  if entry.storage == 'fs' then return entry.files ~= nil and entry.sha256 == nil end
  return entry.sha256 ~= nil and entry.files == nil
end

--- @param value any the decoded file
--- @param what string
--- @return nvelope.dto.Lock
function M.lock(value, what)
  if type(value) == 'table' then value.dependencies = value.dependencies or {} end
  check(value, 'nvelope.dto.Lock', what)
  --- @cast value nvelope.dto.Lock
  for alias, entry in pairs(value.dependencies) do
    if not has_its_check(entry) then
      reject(what, ('%s: A bundle records sha256, and fs storage records files'):format(alias))
    end
  end
  return value
end

--- The define pass matches only a global name or a dotted path of plain
--- names, so a key of any other form could never match.
--- @param key string
--- @return boolean
local function is_dotted_name(key)
  for part in (key .. '.'):gmatch '(.-)%.' do
    if not part:match '^[%a_][%w_]*$' then return false end
  end
  return true
end

--- A value replaces one expression on one line. `return v` rejects a value
--- that would leak past the expression, such as `x) (y`, and `return (v)`
--- rejects a list of values, such as `1, 2`.
--- @param value string
--- @return boolean
local function is_expression(value)
  if value:find '[\r\n]' then return false end
  return loadstring('return ' .. value) ~= nil and loadstring('return (' .. value .. ')') ~= nil
end

--- @param value any
--- @return nvelope.dto.BundleOptions
function M.bundle_options(value)
  local what = 'bundle options'
  check(value, 'nvelope.dto.BundleOptions', what)
  --- @cast value nvelope.dto.BundleOptions
  for key, expression in pairs(value.define or {}) do
    local root = key:match '^[^.]+'
    if not is_dotted_name(key) then
      reject(
        what,
        ('define %q: Expected a global name or a dotted path, such as vim.g.x'):format(key)
      )
    end
    if root == 'require' or root == 'pcall' or root == 'xpcall' then
      reject(what, ('define %q: require, pcall, and xpcall cannot be defined'):format(key))
    end
    if not is_expression(expression) then
      reject(what, ('define %q: Expected one Lua expression on one line'):format(key))
    end
  end
  return value
end

return M
