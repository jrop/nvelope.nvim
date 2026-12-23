local docs = require 'nvelope.types.docs'
local globals = require 'nvelope.check.globals'
local new_finding = require 'nvelope.finding'
local parser = require 'nvelope.parser'
local syntax = require 'nvelope.types.syntax'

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
    ['undefined-global'] = r.undefined_global(globals.std),
  }
  if vendorable then by_code['shared-name'] = r.shared_name() end
  return by_code
end

--- @param path string
--- @param chunk Chunk
--- @param vendorable boolean whether other plugins can vendor the file
--- @return nvelope.Finding[]
function M.code(path, chunk, vendorable) return parser.lint(path, chunk, rules(vendorable)) end

--- The types of a file that cannot be read or that nothing declares. A type
--- parameter counts as declared in its whole source, not only in its scope.
--- @param file nvelope.check.File
--- @param program nvelope.check.Program
--- @return nvelope.Finding[]
function M.annotations(file, program)
  local out = {} --- @type nvelope.Finding[]
  local function report(node, code, message)
    out[#out + 1] = new_finding(file.path, docs.position(file.docs, node.start), code, message)
  end
  local types, params = docs.written(file.docs)
  syntax.each(types, function(node)
    if node.kind == 'invalid' then report(node, 'invalid-type', node.message) end
    if node.kind == 'name' and not params[node.name] and not program:is_type(node.name) then
      report(node, 'undefined-type', ("nothing declares the type '%s'"):format(node.name))
    end
  end)
  return out
end

return M
