--- The shell commands under `scripts` in the project's manifest. The scripts of a
--- dependency are never read, so installing one cannot run its commands.
local deps = require 'nvelope.deps'
local files = require 'nvelope.files'
local nvim = require 'nvelope.nvim'
local process = require 'nvelope.process'
local sorted_keys = require 'nvelope.sorted_keys'
local types = require 'nvelope.checks'

local M = {}

local MANIFEST = 'nvelope.json'

--- @alias nvelope.scripts.Scripts table<string, string> each script's shell command, by its name

--- @param msg string
--- @return never
local function die(msg) error('nvl: ' .. msg, 0) end

--- @return nvelope.scripts.Scripts
local function read_scripts()
  local content = files.read(MANIFEST)
  local manifest = content and files.decode_json(content, MANIFEST) or {}
  local scripts = (manifest --[[@as { scripts: unknown }]]).scripts or {}
  local ok, err = pcall(types.check, scripts, 'nvelope.scripts.Scripts', MANIFEST .. ': scripts')
  if not ok then die(tostring(err)) end
  return scripts --[[@as nvelope.scripts.Scripts]]
end

--- @param scripts nvelope.scripts.Scripts
--- @return string[]
local function sorted_names(scripts)
  local names = sorted_keys(scripts)
  return names
end

--- @return string[] lines one for each script, with its command
function M.list()
  local scripts = read_scripts()
  local names = sorted_names(scripts)
  if #names == 0 then return { MANIFEST .. ' has no scripts' } end
  local width = 0
  for _, name in ipairs(names) do
    width = math.max(width, #name)
  end
  return vim.tbl_map(
    function(name) return name .. (' '):rep(width - #name + 2) .. assert(scripts[name]) end,
    names
  )
end

--- A folder whose `nvl` runs this copy, so a script that runs `nvl` never
--- mixes two versions. Neovim deletes the folder when it exits.
--- @param nvl_path string the absolute path of this copy
--- @return string dir
local function nvl_dir(nvl_path)
  local dir = vim.fn.tempname()
  local quoted = "'" .. nvl_path:gsub("'", [['\'']]) .. "'"
  files.write(dir .. '/nvl', '#!/bin/sh\nexec nvim --clean -l ' .. quoted .. ' "$@"\n')
  assert(vim.uv.fs_chmod(dir .. '/nvl', 493)) -- 0755
  return dir
end

--- @param name string
--- @param argv string[] appended to the script's command
--- @param versions string[] the Neovim versions to run it on, one after another; none means the Neovim that runs nvl
--- @param nvl_path string the absolute path of this copy of nvl
--- @return integer status
function M.run(name, argv, versions, nvl_path)
  local scripts = read_scripts()
  local command = scripts[name]
  if not command then
    local names = table.concat(sorted_names(scripts), ', ')
    die(('%s has no script %s; its scripts are %s'):format(MANIFEST, name, names))
  end
  local missing = deps.missing()
  if #missing > 0 then
    die(('not installed: %s; run `nvl install`'):format(table.concat(missing, ', ')))
  end

  if #argv > 0 then command = command .. ' "$@"' end
  local sh_argv = vim.list_extend({ '-c', command, name }, argv)
  local dir = nvl_dir(nvl_path)
  --- @param environment table<string, string>
  --- @return integer status
  local function run(environment)
    environment.PATH = dir .. ':' .. (environment.PATH or '')
    return process.run('sh', sh_argv, environment)
  end

  if #versions == 0 then return run(vim.fn.environ()) end
  local environments = vim.tbl_map(nvim.environment, versions)
  if #versions == 1 then return run(assert(environments[1])) end

  local failed = {}
  for i, version in ipairs(versions) do
    io.stdout:write(('--- Neovim %s\n'):format(version))
    if run(assert(environments[i])) ~= 0 then failed[#failed + 1] = version end
  end
  if #failed == 0 then return 0 end
  io.stderr:write(('nvl: %s failed on Neovim %s\n'):format(name, table.concat(failed, ', ')))
  return 1
end

return M
