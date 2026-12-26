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

--- The edit that puts `@async` above the first tag of a function's comment, or
--- right above a function without a tag.
--- @param definition nvelope.check.Reachable
--- @return Edit
local function add_async(definition)
  local file, statement = definition.file, definition.statement
  local block = file.docs.before[statement.line]
  for _, comment in ipairs(block and block.comments or {}) do
    if comment.tag then
      return { start = comment.start, stop = comment.start - 1, text = '--- @async\n' }
    end
  end
  return { start = statement.start, stop = statement.start - 1, text = '--- @async\n' }
end

--- The functions that may suspend, although nothing tells the project's users.
--- @param program nvelope.check.Program
--- @param flow nvelope.check.Flow
--- @param exported nvelope.check.Reachable[]
--- @param uses table<nvelope.check.File, nvelope.check.Uses>
--- @return nvelope.Finding[]
local function missing_async(program, flow, exported, uses)
  local out, seen = {}, {}
  for _, definition in ipairs(exported) do
    local file, class = definition.file, definition.class
    local node = definition.node or definition.statement
    local doc = program:doc_at(file, definition.statement.line)
    local is_stated = doc and doc.is_async or class and class.decl.declared[definition.name]
    local is_missing = definition.body
      and not is_stated
      and flow:body_suspends(file, definition.body)
    if
      is_missing
      and not seen[node]
      and not disable.hides(file.disables, node.line, 'missing-async', assert(uses[file]))
    then
      seen[node] = true
      local message = ('`%s` may suspend its coroutine, so it needs `--- @async`'):format(
        file.src:sub(node.start, node.stop)
      )
      table.insert(
        out,
        new_finding(file.path, node, 'missing-async', message, { add_async(definition) })
      )
    end
  end
  return out
end

--- Everything that a check knows, which a later check can start from.
--- @param root string
--- @return nvelope.check.Program
function M.open(root)
  root = vim.fs.normalize(vim.fn.fnamemodify(root, ':p')):gsub('/$', '')
  return open(root)
end

M.check_next = Flow.check_next

--- @param program nvelope.check.Program
--- @return nvelope.Finding[]
--- @return integer files how many sources were checked
function M.recheck(program)
  local root = program.root
  local flow, own = Flow.check(program)
  local findings = {} --- @type nvelope.Finding[]
  local uses = {} --- @type table<nvelope.check.File, nvelope.check.Uses>
  for _, file in ipairs(own) do
    -- What the rules about the whole project hide can change without the file.
    local used = vim.deepcopy(file.uses)
    uses[file] = used
    vim.list_extend(findings, file.findings)
    if #file.errors == 0 then
      local found = lint.annotations(file, program)
      for _, finding in ipairs(vim.list_extend(found, file.lint)) do
        if not disable.hides(file.disables, finding.line, finding.code, used) then
          table.insert(findings, finding)
        end
      end
    end
    for _, err in ipairs(file.errors) do
      table.insert(findings, new_finding(file.path, err, 'syntax', err.message))
    end
  end
  local unreached, exported = reach.unreached(program, own)
  vim.list_extend(findings, missing_async(program, flow, exported, uses))
  for _, definition in ipairs(unreached) do
    local file, node = definition.file, definition.node
    local used = assert(uses[file])
    if
      node
      and definition.body
      and file.followed[node]
      and not disable.hides(file.disables, node.line, 'unused-function', used)
    then
      local message = ('nothing uses `%s`'):format(file.src:sub(node.start, node.stop))
      table.insert(findings, new_finding(file.path, node, 'unused-function', message))
    end
  end
  local hand_written = {} --- @type table<string, true>
  for _, rel in ipairs(files.hand_written(root)) do
    hand_written[root .. '/' .. rel] = true
  end
  for _, file in ipairs(own) do
    if #file.errors == 0 and hand_written[file.path] then
      vim.list_extend(
        findings,
        disable.unused(file.path, file.src, file.disables, assert(uses[file]))
      )
    end
  end
  table.sort(findings, function(a, b)
    if a.path ~= b.path then return a.path < b.path end
    if a.line ~= b.line then return a.line < b.line end
    if a.column ~= b.column then return a.column < b.column end
    return a.code < b.code
  end)
  --- @param finding nvelope.Finding
  local function below_root(finding)
    return vim.tbl_extend('force', finding, { path = finding.path:sub(#root + 2) })
  end
  return vim.tbl_map(below_root, findings), #own
end

--- @param root string
--- @return nvelope.Finding[]
--- @return integer files how many sources were checked
function M.check(root) return M.recheck(M.open(root)) end

--- @param code integer an ANSI style, which the terminal's own theme draws
--- @param text string
--- @return string
local function styled(code, text) return ('\27[%dm%s\27[0m'):format(code, text) end

--- The codes about code that works but needs a cleanup. Every other finding is an
--- error: the program may do the wrong thing, or the checker cannot tell.
local WARNINGS = {
  ['else-after-return'] = true,
  ['explicit-any'] = true,
  ['if-wraps-function-body'] = true,
  ['implicit-any'] = true,
  ['missing-async'] = true,
  ['nesting-depth'] = true,
  ['no-goto'] = true,
  ['redundant-cast'] = true,
  ['unused-disable'] = true,
  ['unused-function'] = true,
  ['unused-local'] = true,
}

--- @param finding nvelope.Finding
--- @return boolean
function M.is_warning(finding) return WARNINGS[finding.code] == true end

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
  local program = M.open(root)
  local findings, count = M.recheck(program)
  local fixed = 0
  while should_fix do
    local now = fix.apply(root, findings)
    if now == 0 then break end
    fixed = fixed + now
    -- A fix can uncover another, such as an `if` that now ends the function.
    program:hold {}
    findings, count = M.recheck(program)
  end
  local lines = {} --- @type string[]
  if fixed > 0 then lines[1] = ('fixed %d findings'):format(fixed) end
  local errors, warnings = 0, 0
  for _, f in ipairs(findings) do
    local is_warning = M.is_warning(f)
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
