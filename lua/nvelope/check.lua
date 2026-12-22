local Flow = require 'nvelope.check.flow'
local docs = require 'nvelope.check.docs'
local files = require 'nvelope.files'
local lint = require 'nvelope.check.lint'
local open = require('nvelope.check.program').open

--- Checks a project's Lua: its types against its LuaCATS annotations, and how
--- the code is written.
local M = {}

--- @param root string
--- @return nvelope.check.Finding[]
--- @return integer files how many sources were checked
function M.check(root)
  root = vim.fs.normalize(vim.fn.fnamemodify(root, ':p')):gsub('/$', '')
  local program = open(root)
  -- The program drops a name when it loads the sources that declare it.
  local declared = vim.tbl_extend('force', {}, program.names)
  local flow = Flow.new(program)
  local own = {}
  for i, rel in ipairs(files.own_lua(root)) do
    own[i] = program:file(vim.fs.joinpath(root, rel))
    own[i].own = true
  end
  -- The first pass learns what each variable and table holds, and the second
  -- one reports.
  for _, file in ipairs(own) do
    flow:run_file(file, true, true)
  end
  for _, file in ipairs(own) do
    if #file.errors == 0 then
      flow:run_file(file, false, true)
      local found = lint.annotations(file.path, file.src, declared)
      for _, finding in ipairs(vim.list_extend(found, file.lint or {})) do
        if not docs.is_disabled(file.docs, finding.line, finding.code) then
          table.insert(flow.findings, finding)
        end
      end
    end
    for _, err in ipairs(file.errors) do
      table.insert(flow.findings, {
        path = file.path,
        line = err.line,
        column = err.column,
        code = 'syntax',
        message = err.message,
      })
    end
  end
  table.sort(flow.findings, function(a, b)
    if a.path ~= b.path then return a.path < b.path end
    if a.line ~= b.line then return a.line < b.line end
    return a.column < b.column
  end)
  for _, finding in ipairs(flow.findings) do
    finding.path = finding.path:sub(#root + 2)
  end
  return flow.findings, #own
end

--- @param code integer an ANSI style, which the terminal's own theme draws
--- @param text string
--- @return string
local function styled(code, text) return ('\27[%dm%s\27[0m'):format(code, text) end

local BOLD, DIM, RED, GREEN, YELLOW, CYAN = 1, 2, 31, 32, 33, 36

--- @param root string
--- @param color boolean
--- @return string report one line per finding, then a summary
--- @return integer count
function M.run(root, color)
  -- LuaJIT compiles this program's code again and again, and drops it each time.
  -- The interpreter alone checks a 147-file project in 7.5 s instead of 11 s.
  jit.off()
  local findings, count = M.check(root)
  local lines = {}
  for i, f in ipairs(findings) do
    local path, at, code, message = f.path, (':%d:%d:'):format(f.line, f.column), f.code, f.message
    if color then
      path, at, code = styled(BOLD, path), styled(DIM, at), styled(YELLOW, code)
      message = message:gsub('`[^`]*`', function(quoted) return styled(CYAN, quoted) end)
    end
    lines[i] = ('%s%s %s: %s'):format(path, at, code, message)
  end
  local summary =
    ('%d findings in %d %s'):format(#findings, count, count == 1 and 'file' or 'files')
  lines[#lines + 1] = color and styled(#findings == 0 and GREEN or RED, summary) or summary
  return table.concat(lines, '\n'), #findings
end

return M
