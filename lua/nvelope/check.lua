local Flow = require 'nvelope.check.flow'
local disable = require 'nvelope.check.disable'
local files = require 'nvelope.files'
local fix = require 'nvelope.check.fix'
local lint = require 'nvelope.check.lint'
local new_finding = require 'nvelope.finding'
local open = require('nvelope.check.program').open
local reach = require 'nvelope.check.reach'

--- Checks a project's Lua: its types against its LuaCATS annotations, and how
--- the code is written.
local M = {}

--- @param root string
--- @return nvelope.Finding[]
--- @return integer files how many sources were checked
function M.check(root)
  root = vim.fs.normalize(vim.fn.fnamemodify(root, ':p')):gsub('/$', '')
  local program = open(root)
  local flow, own = Flow.check(program, files.own_lua(root))
  for _, file in ipairs(own) do
    if #file.errors == 0 then
      local found = lint.annotations(file, program)
      for _, finding in ipairs(vim.list_extend(found, file.lint or {})) do
        if not disable.hides(program:disables(file), finding.line, finding.code) then
          table.insert(flow.findings, finding)
        end
      end
    end
    for _, err in ipairs(file.errors) do
      table.insert(flow.findings, new_finding(file.path, err, 'syntax', err.message))
    end
  end
  for _, definition in ipairs(reach.unreached(program, own, flow)) do
    local file, node = definition.file, definition.node
    local is_function = definition.body and flow.followed[node]
    if is_function and not disable.hides(program:disables(file), node.line, 'unused-function') then
      local message = ('nothing uses `%s`'):format(file.src:sub(node.start, node.stop))
      table.insert(flow.findings, new_finding(file.path, node, 'unused-function', message))
    end
  end
  local hand_written = {} --- @type table<string, true>
  for _, rel in ipairs(files.hand_written(root)) do
    hand_written[root .. '/' .. rel] = true
  end
  for _, file in ipairs(own) do
    if #file.errors == 0 and hand_written[file.path] then
      vim.list_extend(flow.findings, disable.unused(file.path, file.src, program:disables(file)))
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

--- The codes about code that works but needs a cleanup. Every other finding is an
--- error: the program may do the wrong thing, or the checker cannot tell.
local WARNINGS = {
  ['else-after-return'] = true,
  ['if-wraps-function-body'] = true,
  ['nesting-depth'] = true,
  ['no-goto'] = true,
  ['redundant-cast'] = true,
  ['unused-disable'] = true,
  ['unused-function'] = true,
  ['unused-local'] = true,
}

--- @param count integer
--- @param noun string
--- @return string
local function counted(count, noun)
  return ('%d %s%s'):format(count, noun, count == 1 and '' or 's')
end

local BOLD, DIM, RED, GREEN, YELLOW, CYAN = 1, 2, 31, 32, 33, 36

--- @param root string
--- @param color boolean
--- @param should_fix boolean whether to fix the findings that carry a fix
--- @return string report one line per finding that is left, then a summary
--- @return integer errors
--- @return integer warnings
function M.run(root, color, should_fix)
  -- LuaJIT compiles this program's code again and again, and drops it each time.
  -- The interpreter alone checks a 147-file project in 7.5 s instead of 11 s.
  jit.off()
  local findings, count = M.check(root)
  local fixed = 0
  while should_fix do
    local now = fix.apply(root, findings)
    if now == 0 then break end
    fixed = fixed + now
    -- A fix can uncover another, such as an `if` that now ends the function.
    findings, count = M.check(root)
  end
  local lines = {} --- @type string[]
  if fixed > 0 then lines[1] = ('fixed %d findings'):format(fixed) end
  local errors, warnings = 0, 0
  for _, f in ipairs(findings) do
    local is_warning = WARNINGS[f.code] == true
    if is_warning then
      warnings = warnings + 1
    else
      errors = errors + 1
    end
    local path, at, message = f.path, (':%d:%d:'):format(f.line, f.column), f.message
    local severity = is_warning and 'warning' or 'error'
    if color then
      path, at = styled(BOLD, path), styled(DIM, at)
      severity = styled(is_warning and YELLOW or RED, severity)
      message = message:gsub('`[^`]*`', function(quoted) return styled(CYAN, quoted) end)
    end
    lines[#lines + 1] = ('%s%s %s: %s: %s'):format(path, at, severity, f.code, message)
  end
  local summary = ('%s, %s in %s'):format(
    counted(errors, 'error'),
    counted(warnings, 'warning'),
    counted(count, 'file')
  )
  local style = errors > 0 and RED or warnings > 0 and YELLOW or GREEN
  lines[#lines + 1] = color and styled(style, summary) or summary
  return table.concat(lines, '\n'), errors, warnings
end

return M
