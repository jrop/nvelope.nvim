local docs = require 'nvelope.types.docs'
local globals = require 'nvelope.check.globals'
local new_finding = require 'nvelope.finding'
local parser = require 'nvelope.parser'
local syntax = require 'nvelope.types.syntax'

--- The rules about how the code is written, which need no types.
local M = {}

local ANY_MESSAGE = 'nothing checks a value of type `any`: write its real type, or `unknown`'
local UNTYPED_PARAM = 'the parameter `%s` has no type, so it is `any`'

--- @return table<string, LintRule>
local function rules()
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
  return by_code
end

--- @param path string
--- @param chunk Chunk
--- @return nvelope.Finding[]
function M.code(path, chunk) return parser.lint(path, chunk, rules()) end

--- The types of a file that cannot be read, that nothing declares, or that are
--- `any`, also where a parameter has no type. A type parameter counts as declared in its whole source, not only in
--- its scope.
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
    if node.kind == 'name' and node.name == 'any' then report(node, 'explicit-any', ANY_MESSAGE) end
    for _, param in ipairs(node.kind == 'function' and node.params or {}) do
      if not param.type and param.name ~= 'self' and param.name:find '^%a' then
        report(node, 'implicit-any', UNTYPED_PARAM:format(param.name))
      end
    end
  end)
  return out
end

return M
