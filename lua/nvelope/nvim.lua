--- Neovim versions for testing a plugin: exact releases, and nightly, which
--- Neovim rebuilds every day. Each is downloaded from Neovim's GitHub releases,
--- checked against its sha256, and kept in a cache that every project shares.
local files = require 'nvelope.files'
local types = require 'nvelope.vendor.nvl.types'

local M = {}

local NIGHTLY = 'nightly'
local DAY_S = 24 * 60 * 60

--- @class nvelope.nvim.Asset
--- @field name string
--- @field browser_download_url string
--- @field updated_at string when GitHub last changed the file, which tells one nightly from the next
--- @field digest? string `sha256:<hex>`, which GitHub records for the files it hashed

--- @class nvelope.nvim.Release
--- @field tag_name string such as `v0.11.7` or `nightly`
--- @field assets nvelope.nvim.Asset[]

--- @alias nvelope.nvim.Releases nvelope.nvim.Release[]

--- What the cache holds for one version, in `<version>/install.json`.
--- @class (exact) nvelope.nvim.Install
--- @field tag string
--- @field asset string the name of the downloaded archive
--- @field sha256 string
--- @field updated_at string the asset's `updated_at` when it was downloaded
--- @field checked_at integer when nvl last compared the install with its release, in seconds since the epoch
--- @field root string the folder the archive holds, which holds `bin/nvim`

--- The archive names Neovim has used for each platform, newest first.
local ARCHIVES = {
  Linux = {
    x86_64 = { 'nvim-linux-x86_64.tar.gz', 'nvim-linux64.tar.gz' },
    aarch64 = { 'nvim-linux-arm64.tar.gz' },
  },
  Darwin = {
    x86_64 = { 'nvim-macos-x86_64.tar.gz', 'nvim-macos.tar.gz' },
    arm64 = { 'nvim-macos-arm64.tar.gz', 'nvim-macos.tar.gz' },
  },
}

--- @param msg string
--- @return never
local function die(msg) error('nvl: ' .. msg, 0) end

--- @return string
function M.cache_dir()
  local base = os.getenv 'XDG_CACHE_HOME'
  if not base or base == '' then base = vim.fs.joinpath(assert(vim.uv.os_homedir()), '.cache') end
  return vim.fs.joinpath(base, 'nvelope', 'nvim')
end

--- @param version string as given, such as `v0.11.7`
--- @return string version such as `0.11.7`, or `nightly`
local function exact(version)
  if version == NIGHTLY then return version end
  local found = version:match '^v?(%d+%.%d+%.%d+)$'
  if found then return found end
  error(("nvl: expected an exact version, such as 0.11.7, or nightly; got '%s'"):format(version), 0)
end

--- @param version string
--- @return string
local function tag_of(version) return version == NIGHTLY and version or 'v' .. version end

--- @param version string
--- @return string
local function dir_of(version) return vim.fs.joinpath(M.cache_dir(), version) end

--- @param url string
--- @param out? string the file to write, in place of returning the body
--- @return string? body, string? err
local function curl(url, out)
  local cmd = { 'curl', '-fsSL', url }
  local token = os.getenv 'GITHUB_TOKEN'
  if token and token ~= '' and vim.startswith(url, 'https://api.github.com/') then
    vim.list_extend(cmd, { '-H', 'Authorization: Bearer ' .. token })
  end
  if out then vim.list_extend(cmd, { '-o', out }) end
  local proc = vim.system(cmd, { text = true }):wait()
  if proc.code ~= 0 then
    return nil, ('cannot download %s: %s'):format(url, vim.trim(proc.stderr or ''))
  end
  return proc.stdout or ''
end

--- Every release in one request: Neovim has fewer than 100.
--- @return nvelope.nvim.Release[]? releases, string? err
local function fetch_releases()
  local url = (
    os.getenv 'NVL_NEOVIM_RELEASES' or 'https://api.github.com/repos/neovim/neovim/releases'
  ) .. '?per_page=100'
  local body, err = curl(url)
  if not body then return nil, err end
  local releases = files.decode_json(body, url)
  local ok, problem = pcall(types.check, releases, 'nvelope.nvim.Releases', url)
  if not ok then die(tostring(problem)) end
  return releases
end

--- @param version string
--- @return nvelope.nvim.Release? release, string? err why the releases could not be read
local function find_release(version)
  local releases, err = fetch_releases()
  if not releases then return nil, err end
  for _, release in ipairs(releases) do
    if release.tag_name == tag_of(version) then return release end
  end
  error(('nvl: Neovim has no release %s; see nvl nvim ls-remote'):format(version), 0)
end

--- @param release nvelope.nvim.Release
--- @return nvelope.nvim.Asset archive, table<string, nvelope.nvim.Asset> by_name
local function pick_archive(release)
  local uname = assert(vim.uv.os_uname())
  local names = (ARCHIVES[uname.sysname] or {})[uname.machine]
  if not names then
    die(('Neovim builds no release for %s %s'):format(uname.sysname, uname.machine))
  end
  local by_name = {}
  for _, asset in ipairs(release.assets) do
    by_name[asset.name] = asset
  end
  for _, name in ipairs(names) do
    if by_name[name] then return by_name[name], by_name end
  end
  local platform = uname.sysname .. ' ' .. uname.machine
  error(('nvl: Neovim %s has no build for %s'):format(release.tag_name, platform), 0)
end

--- The sha256 the release publishes for `archive`: GitHub's digest, or a line
--- of the release's `shasum.txt` or `<archive>.sha256sum`, as older releases have.
--- @param archive nvelope.nvim.Asset
--- @param by_name table<string, nvelope.nvim.Asset>
--- @return string
local function published_sha256(archive, by_name)
  local digest = archive.digest and archive.digest:match '^sha256:(%x+)$'
  if digest then return digest:lower() end
  local sums = by_name[archive.name .. '.sha256sum'] or by_name['shasum.txt']
  if not sums then die(archive.name .. ' has no published sha256, so it cannot be checked') end
  local body, err = curl(sums.browser_download_url)
  if not body then
    die(err --[[@as string]])
  end
  for line in body:gmatch '[^\n]+' do
    local hex, name = line:match '^(%x+)%s+%*?(%S+)%s*$'
    if hex and vim.fs.basename(name) == archive.name then return hex:lower() end
  end
  error(('nvl: %s lists no sha256 for %s'):format(sums.name, archive.name), 0)
end

--- Neovim 0.10's `sha256()` refuses a string that holds a NUL byte, as an
--- archive does, so the system's tool hashes the file.
--- @param path string
--- @return string
local function sha256_file(path)
  local cmd = vim.fn.executable 'sha256sum' == 1 and { 'sha256sum', path }
    or { 'shasum', '-a', '256', path }
  local proc = vim.system(cmd, { text = true }):wait()
  local hex = proc.code == 0 and (proc.stdout or ''):match '^%x+'
  if not hex then die(('cannot hash %s: %s'):format(path, vim.trim(proc.stderr or ''))) end
  return hex
end

--- @param version string
--- @return nvelope.nvim.Install?
local function read_install(version)
  local path = vim.fs.joinpath(dir_of(version), 'install.json')
  local content = files.read(path)
  if not content then return nil end
  local install = files.decode_json(content, path)
  local ok, problem = pcall(types.check, install, 'nvelope.nvim.Install', path)
  if not ok then die(tostring(problem)) end
  return install
end

--- @param dir string
--- @param install nvelope.nvim.Install
local function write_install(dir, install)
  files.write_json(vim.fs.joinpath(dir, 'install.json'), install)
end

--- Download, check, and extract `release` into a folder of its own, then move
--- that folder into place, so a failure or a second nvl never sees half of it.
--- @param version string
--- @param release nvelope.nvim.Release
--- @return nvelope.nvim.Install
local function download(version, release)
  local archive, by_name = pick_archive(release)
  local want = published_sha256(archive, by_name)
  local tmp = vim.fs.joinpath(
    M.cache_dir(),
    ('.%s-%d-%d'):format(version, vim.uv.os_getpid(), vim.uv.hrtime())
  )
  vim.fn.mkdir(tmp, 'p')
  local ok, result = pcall(function()
    local file = vim.fs.joinpath(tmp, archive.name)
    local _, err = curl(archive.browser_download_url, file)
    if err then die(err) end
    local got = sha256_file(file)
    if got ~= want then
      die(('%s does not match its sha256: expected %s, got %s'):format(archive.name, want, got))
    end
    local tar = vim.system({ 'tar', '-xzf', file, '-C', tmp }, { text = true }):wait()
    if tar.code ~= 0 then
      die(('cannot extract %s: %s'):format(archive.name, vim.trim(tar.stderr or '')))
    end
    os.remove(file)
    local root = vim.fn.readdir(tmp)[1]
    if not root then die(archive.name .. ' is empty') end
    --- @type nvelope.nvim.Install
    local install = {
      tag = release.tag_name,
      asset = archive.name,
      sha256 = got,
      updated_at = archive.updated_at,
      checked_at = os.time(),
      root = root,
    }
    write_install(tmp, install)
    return install
  end)
  if not ok then
    vim.fn.delete(tmp, 'rf')
    error(result, 0)
  end
  local dir = dir_of(version)
  local old = tmp .. '.old'
  if vim.uv.fs_stat(dir) then assert(vim.uv.fs_rename(dir, old)) end
  assert(vim.uv.fs_rename(tmp, dir))
  vim.fn.delete(old, 'rf')
  return result
end

--- Compare an install of nightly with its release, and download the release
--- when it changed. Without a network, an install is used as it is.
--- @param version string
--- @param install? nvelope.nvim.Install
--- @return nvelope.nvim.Install, boolean downloaded
local function refresh(version, install)
  local release, err = find_release(version)
  if not release then
    if not install then
      die(err --[[@as string]])
    end
    io.stderr:write(('nvl: %s; using nvim %s from %s\n'):format(err, version, install.updated_at))
    return install, false
  end
  local archive = pick_archive(release)
  if install and install.asset == archive.name and install.updated_at == archive.updated_at then
    install.checked_at = os.time()
    write_install(dir_of(version), install)
    return install, false
  end
  return download(version, release), true
end

--- The install of `version`, downloaded when it is missing. Nightly is
--- compared with its release when it was last compared a day ago or more.
--- @param version string
--- @return nvelope.nvim.Install, boolean downloaded, string version
local function ensure(version)
  version = exact(version)
  local install = read_install(version)
  if install and (version ~= NIGHTLY or os.time() - install.checked_at < DAY_S) then
    return install, false, version
  end
  local found, downloaded = refresh(version, install)
  return found, downloaded, version
end

--- @param versions string[]
--- @return string[] lines
function M.install(versions)
  local lines = {}
  for _, given in ipairs(versions) do
    local _, downloaded, version = ensure(given)
    lines[#lines + 1] = downloaded and ('installed nvim %s'):format(version)
      or ('nvim %s is already installed'):format(version)
  end
  return lines
end

--- The `nvim` of `version`, installed first when it is missing.

--- @return string[] versions sorted, nightly last
function M.installed()
  local found = {}
  for name, kind in vim.fs.dir(M.cache_dir()) do
    if kind == 'directory' and name:sub(1, 1) ~= '.' then found[#found + 1] = name end
  end
  table.sort(found, function(a, b)
    if a == NIGHTLY or b == NIGHTLY then return b == NIGHTLY and a ~= NIGHTLY end
    return vim.version.lt(a, b)
  end)
  return found
end

--- @param version string
--- @return string root the folder that holds `bin/nvim`
local function root_of(version)
  local install, _, found = ensure(version)
  return vim.fs.joinpath(dir_of(found), install.root)
end

--- The `nvim` of `version`, installed first when it is missing.
--- @param version string
--- @return string
function M.path(version) return vim.fs.joinpath(root_of(version), 'bin', 'nvim') end

--- Shell exports that put `version` first on PATH, for an interactive
--- session: nvl runs inside Neovim, so it cannot become another process.
--- @param version string
--- @return string[] lines
function M.env(version)
  local root = root_of(version)
  return {
    ('export PATH="%s/bin:$PATH"'):format(root),
    ('export VIMRUNTIME="%s/share/nvim/runtime"'):format(root),
  }
end

--- Run `version` with `argv` on nvl's own stdin, stdout, and stderr, with
--- the variables `env` prints.
--- @param version string
--- @param argv string[]
--- @return integer status
function M.exec(version, argv)
  local root = root_of(version)
  local nvim = root .. '/bin/nvim'
  -- A child `nvim`, such as one a spec starts, must be the same version, and a
  -- VIMRUNTIME that another version set would load the wrong runtime.
  local environment = vim.fn.environ()
  environment.PATH = root .. '/bin:' .. (environment.PATH or '')
  environment.VIMRUNTIME = root .. '/share/nvim/runtime'
  local env = {}
  for name, value in pairs(environment) do
    env[#env + 1] = name .. '=' .. value
  end
  io.stdout:flush()
  local status
  local handle, err = vim.uv.spawn(
    nvim,
    { args = argv, stdio = { 0, 1, 2 }, env = env },
    function(code) status = code end
  )
  if not handle then die(('cannot run %s: %s'):format(nvim, err)) end
  vim.wait(2 ^ 31 - 1, function() return status ~= nil end, 10)
  handle:close()
  return status --[[@as integer]]
end

--- @param version string
--- @return string line
function M.remove(version)
  version = exact(version)
  local dir = dir_of(version)
  if not vim.uv.fs_stat(dir) then die(('nvim %s is not installed'):format(version)) end
  vim.fn.delete(dir, 'rf')
  return ('removed nvim %s'):format(version)
end

--- Compare nightly with its release now, rather than once a day.
--- @param version string
--- @return string line
function M.upgrade(version)
  version = exact(version)
  if version ~= NIGHTLY then
    die(('%s is an exact version, so it never changes; only nightly upgrades'):format(version))
  end
  local _, downloaded = refresh(version, read_install(version))
  return downloaded and 'installed nvim nightly' or 'nvim nightly is up to date'
end

--- @return string[] versions nightly, then the exact versions, newest first
function M.remote()
  local releases, err = fetch_releases()
  if not releases then
    die(err --[[@as string]])
  end
  local found = {}
  for _, release in ipairs(releases) do
    local version = release.tag_name == NIGHTLY and NIGHTLY
      or release.tag_name:match '^v(%d+%.%d+%.%d+)$'
    if version then found[#found + 1] = version end
  end
  table.sort(found, function(a, b)
    if a == NIGHTLY or b == NIGHTLY then return a == NIGHTLY and b ~= NIGHTLY end
    return vim.version.lt(b, a)
  end)
  return found
end

return M
