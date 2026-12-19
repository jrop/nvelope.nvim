local parser = require 'nvelope.parser'

local M = {}

--- @return table<string, LintRule>
local function rules()
  local r = parser.rules
  return {
    no_goto = r.no_goto(),
    else_after_return = r.else_after_return(),
    if_wraps_function_body = r.if_wraps_function_body(),
    nesting_depth = r.nesting_depth(),
    unused_local = r.unused_local(),
    undefined_global = r.undefined_global { allowed = { 'vim' } },
  }
end

--- @param rel string a path relative to the project root
--- @return boolean
local function is_own(rel)
  return rel:match '%.lua$' ~= nil
    and not rel:match '^lua/[^/]+/vendor/'
    and not rel:match '^dist/'
    and not rel:match '^%.'
    and not rel:match '/%.'
end

--- @param root string
--- @return string[]
function M.files(root)
  local found = {}
  for rel, kind in vim.fs.dir(root, { depth = 100 }) do
    if kind == 'file' and is_own(rel) then found[#found + 1] = rel end
  end
  table.sort(found)
  return found
end

--- @param rel string
--- @param line integer
--- @param column integer
--- @param rule string
--- @param message string
--- @return string
local function finding(rel, line, column, rule, message)
  return ('%s:%d:%d: %s: %s'):format(rel, line, column, rule, message)
end

--- @param root string
--- @return string report one line per finding, then a summary
--- @return integer count the number of findings
function M.run(root)
  local files = M.files(root)
  local lines = {}
  for _, rel in ipairs(files) do
    local file = assert(io.open(vim.fs.joinpath(root, rel), 'rb'))
    local result = parser.parse(file:read '*a')
    file:close()
    for _, err in ipairs(result.errors) do
      lines[#lines + 1] = finding(rel, err.line, err.column, 'syntax', err.message)
    end
    if #result.errors == 0 then
      for _, diagnostic in ipairs(parser.lint(result.ast, rules())) do
        local node = diagnostic.node
        lines[#lines + 1] =
          finding(rel, node.line, node.column, diagnostic.rule, diagnostic.message)
      end
    end
  end
  local noun = #files == 1 and 'file' or 'files'
  lines[#lines + 1] = ('%d findings in %d %s'):format(#lines, #files, noun)
  return table.concat(lines, '\n'), #lines - 1
end

return M
