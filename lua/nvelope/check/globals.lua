local nodes = require 'nvelope.parser.nodes'
local parser = require 'nvelope.parser'

local M = {}

--- @class nvelope.check.GlobalDefinition
--- @field statement FunctionStmt|AssignStmt the function statement or the assignment
--- @field value? Expression what an assignment gives the path

--- The path of a target. A module without a source has the path
--- `package.loaded.` and its name, from `package.loaded['name'] = value`.
--- @param target Node
--- @return string? path
--- @return Node? root the name that the path starts with
local function path_of(target)
  if target.kind ~= 'OperatorExpr' or target.op ~= '[' then return nodes.dotted(target) end
  local base, root = nodes.dotted(target.left)
  local name = nodes.string_value(target.right)
  if base ~= 'package.loaded' or not name then return nil end
  return base .. '.' .. name, root
end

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
    local path, root = path_of(target)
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

--- The sources that describe Lua and Neovim, by the name that stands for the
--- path of each one.
--- @type table<string, string>
M.std_sources = {
  ['<std>'] = require 'nvelope.check.std',
  ['<std_nvim>'] = require 'nvelope.check.std_nvim',
}

--- Each global path that `M.std_sources` declares, such as `string` and
--- `string.format`. It has `vim`, but not the paths that Neovim itself declares.
--- @type table<string, true>
M.std = {}

--- The paths of `M.std` that each source declares.
--- @type table<string, string[]>
M.std_paths = {}

--- Each name that `@intrinsic` can have.
--- @type table<string, true>
M.intrinsics = {}

for name, source in pairs(M.std_sources) do
  for intrinsic in source:gmatch '@intrinsic ([%w_%.]+)' do
    M.intrinsics[intrinsic] = true
  end
  local declared = parser.parse(source).ast
  M.std_paths[name] = vim.tbl_keys(M.definitions(declared, parser.scope(declared)))
  for _, path in ipairs(M.std_paths[name]) do
    M.std[path] = true
    M.std[assert(path:match '^[^.]+')] = true
  end
end

--- Whether a global path is in the library of Lua or Neovim.
--- @param path string
--- @return boolean
function M.is_library(path) return M.std[path:match '^[^.]+'] ~= nil end

return M
