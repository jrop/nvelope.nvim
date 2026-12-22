local annotations = require 'nvelope.types.annotations'
local parser = require 'nvelope.parser'

--- The rules about how the code is written, which need no types.
local M = {}

--- @param vendorable boolean whether other plugins can vendor the file
--- @return table<string, LintRule>
local function rules(vendorable)
  local r = parser.rules
  --- @type table<string, LintRule>
  local by_code = {
    ['no-goto'] = r.no_goto(),
    ['else-after-return'] = r.else_after_return(),
    ['if-wraps-function-body'] = r.if_wraps_function_body(),
    ['nesting-depth'] = r.nesting_depth(),
    ['unused-local'] = r.unused_local(),
    ['undefined-global'] = r.undefined_global { allowed = { 'vim' } },
  }
  if vendorable then by_code['shared-name'] = r.shared_name() end
  return by_code
end

--- @param src string
--- @param offset integer
--- @return integer line, integer column
local function position(src, offset)
  local before = src:sub(1, offset - 1)
  local last_line = before:match '[^\n]*$' or ''
  return select(2, before:gsub('\n', '')) + 1, #last_line + 1
end

--- @param path string
--- @param chunk Chunk
--- @param vendorable boolean whether other plugins can vendor the file
--- @return nvelope.check.Finding[]
function M.code(path, chunk, vendorable)
  local out = {} --- @type nvelope.check.Finding[]
  for _, diagnostic in ipairs(parser.lint(chunk, rules(vendorable))) do
    local node = diagnostic.node
    out[#out + 1] = {
      path = path,
      line = node.line,
      column = node.column,
      code = diagnostic.rule,
      message = diagnostic.message,
    }
  end
  return out
end

--- @param path string
--- @param src string
--- @param declared table<string, any> the names of the types that any source declares
--- @return nvelope.check.Finding[]
function M.annotations(path, src, declared)
  local out = {} --- @type nvelope.check.Finding[]
  for _, source in ipairs(annotations.scan({ { path = path, src = src } }).sources) do
    for _, problem in ipairs(annotations.problems(source, declared)) do
      local line, column = position(src, problem.start)
      out[#out + 1] = {
        path = path,
        line = line,
        column = column,
        code = problem.rule,
        message = problem.message,
      }
    end
  end
  return out
end

return M
