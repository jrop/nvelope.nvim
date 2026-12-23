local nodes = require 'nvelope.parser.nodes'
local parser = require 'nvelope.parser'
local std = require 'nvelope.check.std'

local M = {}

--- @class nvelope.check.GlobalDefinition
--- @field statement any the function statement or the assignment
--- @field value? any what an assignment gives the path

--- The global paths, such as `string.format`, that a source defines when it
--- loads. A function body is left out, because it runs later or never.
--- @param chunk Chunk
--- @param scope Scope
--- @return table<string, nvelope.check.GlobalDefinition[]>
function M.definitions(chunk, scope)
  local out = {} --- @type table<string, nvelope.check.GlobalDefinition[]>
  --- @param target Node
  --- @param definition nvelope.check.GlobalDefinition
  local function add(target, definition)
    local path, root = nodes.dotted(target)
    if not path or scope.binding_of[root] then return end
    out[path] = out[path] or {}
    table.insert(out[path], definition)
  end
  local function skip() return 'skip' end
  parser.visit(chunk, {
    FunctionBody = skip,
    ArrowFunctionExpr = skip,
    FunctionStmt = function(node) add(node.target, { statement = node }) end,
    AssignStmt = function(node)
      for i, target in ipairs(node.targets) do
        add(target, { statement = node, value = node.values[i] })
      end
    end,
  })
  return out
end

--- Each global path that `nvelope.check.std` declares, such as `string` and
--- `string.format`. It has `vim`, but not the paths that Neovim itself declares.
--- @type table<string, true>
M.std = {}
local declared = parser.parse(std).ast
for path in pairs(M.definitions(declared, parser.scope(declared))) do
  M.std[path] = true
  M.std[assert(path:match '^[^.]+')] = true
end

return M
