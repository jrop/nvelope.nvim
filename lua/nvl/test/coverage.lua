--- Finds which lines of a file hold code, and which of them run. A process writes a line the
--- first time that it runs, so a crash loses nothing that happened before.
local M = {}

--- The file that this process writes to, or nil when nobody asked for coverage.
local file --- @type string?

--- How many other processes got a file from this one.
local children = 0

--- Writes the number, the working directory, and the file of each line that runs from now on.
--- It has no upvalues, because another process can get it as bytecode.
--- @param path string  the file to write
--- @param cwd? fun(): string?  the working directory, which Lua itself cannot tell
local function record(path, cwd)
  local out = assert(io.open(path, 'ab'))
  out:setvbuf 'no'
  local getinfo = debug.getinfo
  local seen = {} --- @type table<string, table<integer, true>>
  --- @param line integer
  local function hook(_, line)
    local info = getinfo(2, 'S')
    if not info then return end
    local source = info.source
    local lines = seen[source]
    if not lines then
      lines = {}
      seen[source] = lines
    end
    if lines[line] then return end
    lines[line] = true
    -- Any other name is one of a text, not of a file.
    if source:sub(1, 1) ~= '@' then return end
    out:write(('%d\t%s\t%s\n'):format(line, cwd and cwd() or '', source:sub(2)))
  end
  debug.sethook(hook, 'l')
end

--- Records the lines that this process runs from now on.
--- @param path string
--- @param cwd? fun(): string?
function M.start(path, cwd)
  file = path
  record(path, cwd)
end

--- Lua code that records the lines of another process, or nil when nobody asked for it.
--- @param cwd string  the code of a function that returns the working directory
--- @return string?
function M.code_for_child(cwd)
  if not file then return nil end
  children = children + 1
  -- The code goes through a command line, so it has only plain characters.
  local bytecode = string
    .dump(record)
    :gsub('[^%w ]', function(char) return ('\\%03d'):format(assert(char:byte())) end)
  return ('loadstring("%s")(%q, %s)'):format(bytecode, ('%s-%d'):format(file, children), cwd)
end

--- The lines of a chunk that some instruction belongs to. Only the LuaJIT that runs the code
--- knows them: versions differ in where they put an instruction.
--- @param chunk fun()
--- @return integer[]
local function code_lines(chunk)
  --- @type { funcbc: (fun(fn: unknown, pc: integer): integer?), funcinfo: (fun(fn: unknown, pc: integer): { currentline?: integer }), funck: (fun(fn: unknown, at: integer): unknown) }
  local util = require 'jit.util'
  local seen = {} --- @type table<integer, true>
  --- @param fn unknown  a function, or the prototype of one inside another
  local function walk(fn)
    local pc = 1
    while util.funcbc(fn, pc) do
      local line = util.funcinfo(fn, pc).currentline
      if line then seen[line] = true end
      pc = pc + 1
    end
    -- The constants below 0 hold the functions inside this one.
    local at = -1
    local constant = util.funck(fn, at)
    while constant ~= nil do
      if type(constant) == 'proto' then walk(constant) end
      at = at - 1
      constant = util.funck(fn, at)
    end
  end
  walk(chunk)
  local lines = {} --- @type integer[]
  for line in pairs(seen) do
    lines[#lines + 1] = line
  end
  return lines
end

--- `nvl test` calls it. Writes one line for each file: `lines` and their numbers, or `error` and why the file does
--- not load.
--- @param paths string[]
--- @param path string  the file to write
function M.list(paths, path)
  local out = assert(io.open(path, 'wb'))
  if pcall(require, 'jit.util') then
    for _, source in ipairs(paths) do
      local chunk, err = loadfile(source)
      if chunk then
        out:write('lines\t', table.concat(code_lines(chunk), ' '), '\n')
      else
        out:write('error\t', (tostring(err):gsub('\n', ' ')), '\n')
      end
    end
  end
  out:close()
end

return M
