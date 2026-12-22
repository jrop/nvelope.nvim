local git = require 'nvelope.git'

local M = {}

local NAMES = { 'build', 'embed', 'types' } --- @type ('build'|'embed'|'types')[]
M.NAMES = NAMES
local BY_NAME = { build = true, embed = true, types = true }

---@type table<string, string>
local DEV = {
  build = [[
return { commit = 'dev', mode = 'development', version = 'dev' }
]],
  embed = [[
local M = {}

---@param path string
---@return string
function M.text(path)
  local info = debug.getinfo(1, 'S')
  local source = info and info.source or ''
  local cwd = vim.fn.getcwd()
  local dir = source:sub(1, 1) == '@' and vim.fs.dirname(source:sub(2)) or cwd
  local root
  while dir do
    if vim.fn.filereadable(dir .. '/nvelope.json') == 1 then
      root = dir
      break
    end
    local parent = vim.fs.dirname(dir)
    if parent == dir then break end
    dir = parent
  end
  local file, err = io.open((root or cwd) .. '/' .. path, 'rb')
  if not file then error(('@MODULE@: cannot read %s: %s'):format(path, err), 2) end
  local content = file:read '*a'
  file:close()
  return content
end

return M
]],
  types = [[
local M = {}

--- The source of the types module that the calling build script writes: a
--- checker for each class that a check through that module names. Only
--- `nvl build` implements it, so a script returns its result:
---
--- ```lua
--- -- lua/<name>/types.build.lua
--- --- @nvl no-ignore
--- return require('@MODULE@').generate()
--- ```
--- @return string
function M.generate() error('@MODULE@.generate runs only inside nvl build', 2) end

return M
]],
}

--- The virtual module name in `module`, or nil for an ordinary module.
--- @param module string
--- @return string?
function M.kind(module)
  local name = module:match '%.vendor%.nvl%.([^%.]+)$'
  if name and BY_NAME[name] then return name end
  return nil
end

--- @param project string
--- @param kind string
--- @return string
function M.dev_path(project, kind) return ('lua/%s/vendor/nvl/%s.lua'):format(project, kind) end

--- @param rel string path below the source root
--- @return boolean
function M.is_dev_path(rel) return rel:match '^[^/]+/vendor/nvl/' ~= nil end

--- @param value string|number|boolean|table
--- @return string
local function sorted_literal(value)
  if type(value) == 'number' or type(value) == 'boolean' then return tostring(value) end
  if type(value) == 'string' then return (('%q'):format(value):gsub('\\\n', '\\n')) end
  local keys = vim.tbl_keys(value)
  table.sort(keys, function(a, b)
    if type(a) ~= type(b) then return type(a) == 'number' end
    return a < b
  end)
  local parts = {}
  for _, key in ipairs(keys) do
    parts[#parts + 1] = ('[%s] = %s'):format(sorted_literal(key), sorted_literal(value[key]))
  end
  return '{ ' .. table.concat(parts, ', ') .. ' }'
end

--- @param project string
--- @param kind 'build'|'embed'|'types'
--- @return string
function M.dev_source(project, kind)
  local module = ('%s.vendor.nvl.%s'):format(project, kind)
  return (assert(DEV[kind]):gsub('@MODULE@', function() return module end))
end

--- The development implementations of every virtual module, by path relative
--- to the project directory.
--- @param project string
--- @return table<string, string>
function M.dev_files(project)
  local contents = {}
  for _, kind in ipairs(NAMES) do
    contents[M.dev_path(project, kind)] = M.dev_source(project, kind)
  end
  return contents
end

--- The directory that embedded paths are relative to: the project holding the
--- nearest `nvelope.json` above `root`, else the parent of a root named `lua`,
--- else `root` itself.
--- @param root string
--- @return string
function M.asset_root(root)
  local path = vim.fn.fnamemodify(root, ':p'):gsub('/+$', '')
  local dir = path
  while true do
    if vim.uv.fs_stat(dir .. '/nvelope.json') then return dir end
    local parent = vim.fs.dirname(dir)
    if parent == dir then break end
    dir = parent
  end
  if vim.fs.basename(path) == 'lua' then return vim.fs.dirname(path) end
  return path
end

--- @class nvelope.virtual.BuildInfo
--- @field mode 'production'
--- @field version string
--- @field commit string

--- The values that `<name>.vendor.nvl.build` exposes in a production build.
--- @param root string
--- @return nvelope.virtual.BuildInfo
function M.build_info(root)
  local revision = git.revision(root)
  if not revision then return { mode = 'production', version = '0.0.0', commit = 'unknown' } end
  return {
    mode = 'production',
    version = (revision.version:gsub('^v(%d)', '%1')),
    commit = revision.commit,
  }
end

--- The source of `<name>.vendor.nvl.build` in a production build: a constant
--- module, whose reads the fold pass replaces with its values.
--- @param root string
--- @return string
function M.build_source(root) return 'return ' .. sorted_literal(M.build_info(root)) .. '\n' end

return M
