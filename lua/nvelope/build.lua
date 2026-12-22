--- `nvl build`: runs the project's build scripts. A build script `x.build.lua`
--- is a Lua chunk, and its result becomes the module `x.lua` beside it: a
--- string is Lua source, and a table is data. A script may require the
--- build-time module `<name>.vendor.nvl.types`, whose `generate` only a build
--- implements.
local files = require 'nvelope.files'
local format = require('nvelope.parser').format

local M = {}

--- @param msg string
--- @return never
local function die(msg) error('nvl: ' .. msg, 0) end

--- The file that loads nvl, and the folder that its modules need on
--- `package.path`: `lua/nvelope.lua` and `lua/` in a checkout, or the
--- published bundle and nothing.
local NVL_ENTRY, NVL_PATH = (function()
  local source = vim.fn.fnamemodify(assert(debug.getinfo(1, 'S')).source:sub(2), ':p')
  local lua_dir = source:match '^(.*)/nvelope/build%.lua$'
  if lua_dir then return lua_dir .. '/nvelope.lua', lua_dir end
  return source, ''
end)()

local RUNNER = [=[
local script, out, nvl_entry, nvl_path = arg[1], arg[2], arg[3], arg[4]
vim.opt.rtp:prepend(vim.fn.getcwd())
local output = script:match '^lua/(.+)%.build%.lua$'
local output_module = output and output:gsub('/init$', ''):gsub('/', '.')
table.insert(package.loaders, 2, function(name)
  if not name:match '%.vendor%.nvl%.types$' then return nil end
  return function()
    if nvl_path ~= '' then package.path = nvl_path .. '/?.lua;' .. package.path end
    local generate = dofile(nvl_entry)._types
    return {
      generate = function()
        if not output_module then error('a types module is written by a build script under lua/', 2) end
        return generate(output_module)
      end,
    }
  end
end)
local seen = {}
local function check(value, path)
  local kind = type(value)
  if kind == 'string' or kind == 'number' or kind == 'boolean' then return end
  if kind ~= 'table' then error(('%s is a %s'):format(path, kind), 0) end
  if seen[value] then error(path .. ' contains itself', 0) end
  seen[value] = true
  for key, item in pairs(value) do
    if type(key) ~= 'string' and type(key) ~= 'number' then
      error(('%s has a %s key'):format(path, type(key)), 0)
    end
    check(item, ('%s[%s]'):format(path, vim.inspect(key)))
  end
  seen[value] = nil
end
local ok, err = pcall(function()
  local result = dofile(script)
  if type(result) ~= 'string' and type(result) ~= 'table' then
    error(('returns a %s, not a string or a table'):format(type(result)), 0)
  end
  check(result, 'the result')
  local f = assert(io.open(out, 'wb'))
  f:write(vim.mpack.encode { result })
  f:close()
end)
if not ok then
  io.stderr:write(tostring(err), '\n')
  os.exit(1)
end
]=]

--- Run `script` in its own Neovim, with the project first on the runtime path
--- and as the working directory, so it reads and requires the project's files.
--- @param dir string the project
--- @param script string relative to `dir`
--- @return string|table
local function run_script(dir, script)
  local runner = vim.fn.tempname()
  local out = runner .. '.out'
  files.write(runner, RUNNER)
  local proc = vim
    .system(
      { vim.v.progpath, '--clean', '-l', runner, script, out, NVL_ENTRY, NVL_PATH },
      { cwd = dir, text = true }
    )
    :wait()
  os.remove(runner)
  if proc.code ~= 0 then die(('%s failed: %s'):format(script, vim.trim(proc.stderr or ''))) end
  local result = vim.mpack.decode(assert(files.read(out)))[1]
  os.remove(out)
  return result
end

local KEYWORDS = {}
for word in ('and break do else elseif end false for function goto if in local nil not or repeat return then true until while'):gmatch '%a+' do
  KEYWORDS[word] = true
end

--- @param value string|number|boolean
--- @return string
local function scalar(value)
  if type(value) == 'string' then return (('%q'):format(value):gsub('\\\n', '\\n')) end
  if type(value) == 'number' and tonumber(tostring(value)) ~= value then
    return ('%.17g'):format(value)
  end
  return tostring(value)
end

--- @param key string|number
--- @return string
local function key_text(key)
  if type(key) == 'string' and key:match '^[%a_][%w_]*$' and not KEYWORDS[key] then return key end
  return '[' .. scalar(key) .. ']'
end

--- @param value table
--- @return (string|number)[] keys, boolean is_list
local function sorted_keys(value)
  local keys = vim.tbl_keys(value)
  table.sort(keys, function(a, b)
    if type(a) ~= type(b) then return type(a) == 'number' end
    return a < b
  end)
  return keys, #keys == #value
end

--- @param value any
--- @param indent string
--- @return string
local function data(value, indent)
  if type(value) ~= 'table' then return scalar(value) end
  local keys, is_list = sorted_keys(value)
  if #keys == 0 then return '{}' end
  local inner = indent .. '  '
  local lines = { '{' }
  for _, key in ipairs(keys) do
    local item = data(value[key], inner)
    lines[#lines + 1] = inner .. (is_list and item or key_text(key) .. ' = ' .. item) .. ','
  end
  lines[#lines + 1] = indent .. '}'
  return table.concat(lines, '\n')
end

--- @param script string
--- @param result string|table
--- @return string
local function render(script, result)
  local source = type(result) == 'string' and result or 'return ' .. data(result, '')
  local header = ('-- Generated by nvl build from %s. Do not edit.\n-- stylua: ignore start\n'):format(
    vim.fs.basename(script)
  )
  local ok, formatted = pcall(format, header .. source)
  if not ok then die(('%s returned Lua that does not parse: %s'):format(script, formatted)) end
  if formatted:sub(-1) ~= '\n' then formatted = formatted .. '\n' end
  -- stylua documents only a range that ends at the same scope it starts in,
  -- so the range closes at the end of the file rather than staying open.
  return formatted .. '-- stylua: ignore end\n'
end

local BEGIN, END = '# Written by `nvl build`.', '# End of `nvl build` outputs.'

--- The lines of `.gitignore` outside nvelope's block, and the outputs the
--- block lists.
--- @param text string
--- @return string[] rest, string[] listed
local function read_block(text)
  local rest, listed, inside = {}, {}, false
  for _, line in ipairs(vim.split(text, '\n')) do
    if line == BEGIN or line == END then
      inside = line == BEGIN
    elseif inside then
      listed[#listed + 1] = line:sub(2)
    else
      rest[#rest + 1] = line
    end
  end
  while rest[#rest] == '' do
    rest[#rest] = nil
  end
  return rest, listed
end

--- @param rest string[]
--- @param ignored string[]
--- @return string
local function with_block(rest, ignored)
  local lines = vim.list_extend({}, rest)
  if #ignored > 0 then
    if #lines > 0 then lines[#lines + 1] = '' end
    lines[#lines + 1] = BEGIN
    for _, output in ipairs(ignored) do
      lines[#lines + 1] = '/' .. output
    end
    lines[#lines + 1] = END
  end
  if #lines == 0 then return '' end
  return table.concat(lines, '\n') .. '\n'
end

--- @param dir string
--- @param paths string[]
--- @return table<string, true>
local function tracked(dir, paths)
  local found = {}
  if #paths == 0 then return found end
  local argv = vim.list_extend({ 'git', '-C', dir, 'ls-files', '--' }, paths)
  local proc = vim.system(argv, { text = true }):wait()
  if proc.code ~= 0 then return found end
  for _, path in ipairs(vim.split(proc.stdout or '', '\n', { trimempty = true })) do
    found[path] = true
  end
  return found
end

--- @param list string[]
--- @return string[]
local function sorted(list)
  table.sort(list)
  return list
end

--- @class nvelope.build.Plan
--- @field changed table<string, string> each output that differs from its file, by path relative to the project
--- @field deleted string[] the outputs the `.gitignore` block lists whose script is gone
--- @field gitignore? string the new text of `.gitignore`, when its block changes
--- @field ignored string[] the outputs the block lists

--- Run every build script under `dir`, and compare with what is on disk: the
--- outputs, and the `.gitignore` block. The block lists the output of each
--- script with a `--- @nvl ignore` line, unless git tracks it. Any other output
--- is committed, so a plain `git clone` has every module.
--- @param dir string the project
--- @return nvelope.build.Plan
local function plan(dir)
  local changed, ignorable, current = {}, {}, {}
  for _, script in ipairs(files.own_lua(dir)) do
    if script:match '%.build%.lua$' then
      local output = script:gsub('%.build%.lua$', '.lua')
      local content = render(script, run_script(dir, script))
      if files.read(dir .. '/' .. output) ~= content then changed[output] = content end
      current[output] = true
      local source = '\n' .. assert(files.read(dir .. '/' .. script))
      if source:find '\n%-%-%-%s*@nvl%s+ignore' then ignorable[#ignorable + 1] = output end
    end
  end
  sorted(ignorable)
  local rest, listed = read_block(files.read(dir .. '/.gitignore') or '')
  local is_tracked = tracked(dir, ignorable)
  local ignored = vim.tbl_filter(function(output) return not is_tracked[output] end, ignorable)
  local gitignore = not vim.deep_equal(listed, ignored) and with_block(rest, ignored) or nil
  return {
    changed = changed,
    deleted = vim.tbl_filter(function(output) return not current[output] end, listed),
    gitignore = gitignore,
    ignored = ignored,
  }
end

--- Run every build script under `dir` and write what changed. An output the
--- `.gitignore` block lists whose script is gone is deleted. When `frozen`,
--- a change to any file but an ignored output fails instead.
--- @param dir string the project
--- @param opts? { frozen?: boolean }
--- @return string[] lines one per output written or deleted
function M.run(dir, opts)
  local result, lines = plan(dir), {}
  if opts and opts.frozen then
    local would = {}
    for _, output in ipairs(sorted(vim.tbl_keys(result.changed))) do
      if not vim.list_contains(result.ignored, output) then
        would[#would + 1] = 'would write ' .. output
      end
    end
    if result.gitignore then would[#would + 1] = 'would rewrite .gitignore' end
    if #would > 0 then die('install --frozen: ' .. table.concat(would, ', ')) end
  end
  for _, output in ipairs(sorted(vim.tbl_keys(result.changed))) do
    files.write(dir .. '/' .. output, assert(result.changed[output]))
    lines[#lines + 1] = 'built ' .. output
  end
  for _, output in ipairs(result.deleted) do
    os.remove(dir .. '/' .. output)
    lines[#lines + 1] = 'deleted ' .. output
  end
  if result.gitignore then files.write(dir .. '/.gitignore', result.gitignore) end
  return lines
end

--- Each output, deleted output, or `.gitignore` that `run` would write.
--- @param dir string the project
--- @return string[] lines one per stale file
function M.check(dir)
  local result = plan(dir)
  local stale = sorted(vim.tbl_keys(result.changed))
  vim.list_extend(stale, result.deleted)
  if result.gitignore then stale[#stale + 1] = '.gitignore' end
  return vim.tbl_map(function(path) return path .. ' is stale: run nvl build' end, stale)
end

return M
