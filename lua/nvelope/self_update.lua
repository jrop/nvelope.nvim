--- Replace the running nvl with the latest GitHub release.
local files = require 'nvelope.files'

local M = {}

local RELEASES = 'https://github.com/jrop/nvelope.nvim/releases/latest/download'

--- @param msg string
--- @return never
local function die(msg) error('nvl: ' .. msg, 0) end

--- @param url string
--- @param out string?
--- @return string # the body, empty when written to `out`
local function fetch(url, out)
  local cmd = { 'curl', '-fsSL', url }
  if out then vim.list_extend(cmd, { '-o', out }) end
  local proc = vim.system(cmd, { text = true }):wait()
  if proc.code ~= 0 then
    die(('cannot download %s: %s'):format(url, vim.trim(proc.stderr or '')))
  end
  return proc.stdout or ''
end

--- @param path string
--- @return string
local function version_of(path)
  local proc = vim
    .system({ vim.v.progpath, '--clean', '-l', path, '--version' }, { text = true })
    :wait()
  local version = (proc.stdout or ''):match '^nvelope (%S+)'
  if proc.code ~= 0 or not version then
    die('the downloaded nvl does not run: ' .. vim.trim(proc.stderr or ''))
  end
  return version
end

--- @param path string the running nvl
--- @param current string? its release version; nil in a checkout, which the
--- release script never stamps
--- @return string
function M.run(path, current)
  if not current then die 'a checkout cannot self-update; run `git pull` instead' end
  --- @type string
  local target = assert(vim.uv.fs_realpath(path))
  if target:find('/mise/installs/', 1, true) then
    die 'mise installed this nvl; change its version in mise.toml, or run `mise upgrade`'
  end

  --- @type string
  local releases = vim.env.NVL_RELEASES_URL or RELEASES
  local expected = fetch(releases .. '/nvl.sha256'):match '^%x+'
  local part = target .. '.part'
  local ok, result = pcall(function()
    fetch(releases .. '/nvl', part)
    if vim.fn.sha256(assert(files.read(part))) ~= expected then
      die 'the downloaded nvl does not match nvl.sha256'
    end
    local latest = version_of(part)
    if latest == current then return ('nvl %s is up to date'):format(current) end
    vim.uv.fs_chmod(part, assert(vim.uv.fs_stat(target)).mode)
    local renamed, err = os.rename(part, target)
    if not renamed then die(('cannot replace %s: %s'):format(target, err)) end
    return ('updated nvl from %s to %s'):format(current, latest)
  end)
  os.remove(part)
  if not ok then error(result, 0) end
  return result
end

return M
