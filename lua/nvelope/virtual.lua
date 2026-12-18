local files = require 'nvelope.files'
local git = require 'nvelope.git'

local M = {}

local NAMES = { 'build', 'embed' }
local BY_NAME = { build = true, embed = true }

---@type table<string, string>
local DEV = {
  build = [[
local M = {
  mode = 'development',
  version = 'dev',
  commit = 'dev',
}

return M
]],
  embed = [[
local M = {}

---@param path string
---@return string
function M.text(path)
  local source = debug.getinfo(1, 'S').source
  local dir = source:sub(1, 1) == '@' and vim.fs.dirname(source:sub(2)) or vim.uv.cwd()
  local root
  while dir do
    if vim.uv.fs_stat(dir .. '/nvelope.json') then
      root = dir
      break
    end
    local parent = vim.fs.dirname(dir)
    if parent == dir then break end
    dir = parent
  end
  local file, err = io.open((root or vim.uv.cwd()) .. '/' .. path, 'rb')
  if not file then error(('@MODULE@: cannot read %s: %s'):format(path, err), 2) end
  local content = file:read '*a'
  file:close()
  return content
end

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

--- @param project string
--- @return string[]
function M.used(project)
  local root = 'lua/' .. project
  if not vim.uv.fs_stat(root) then return {} end
  local found = {}
  for rel, type in
    vim.fs.dir(root, {
      depth = math.huge --[[@as integer]],
    })
  do
    if type == 'file' and rel:match '%.lua$' and not rel:match '^vendor/' then
      local content = files.read(root .. '/' .. rel)
      if content then
        for _, kind in ipairs(NAMES) do
          if content:find(project .. '.vendor.nvl.' .. kind, 1, true) then found[kind] = true end
        end
      end
    end
  end
  local names = vim.tbl_keys(found)
  table.sort(names)
  return names
end

--- @param project string
--- @param kind string
--- @return string
function M.dev_source(project, kind)
  local module = ('%s.vendor.nvl.%s'):format(project, kind)
  local template = DEV[kind]
  return (template:gsub('@MODULE@', function() return module end))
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

return M
