local nodes = require 'nvelope.parser.nodes'
local parser = require 'nvelope.parser'
local virtual = require 'nvelope.virtual'

local M = {}

--- @param content string
--- @return string
local function quote(content)
  local escaped = content:gsub('[%z\1-\31\127\\"]', function(ch)
    if ch == '\\' then return '\\\\' end
    if ch == '"' then return '\\"' end
    return ('\\%03d'):format(assert(ch:byte()))
  end)
  return '"' .. escaped .. '"'
end

--- @param tree nvelope.transform.Tree
--- @param node Node
--- @param message string
--- @return never
local function fail(tree, node, message)
  error(('nvl: %s:%d: %s'):format(tree.path, node.line, message), 0)
end

--- @param tree nvelope.transform.Tree
--- @param node Node
--- @param path string
--- @return string
local function file_contents(tree, node, path)
  local root = tree.build.virtual_root
  local file, err = io.open(root .. '/' .. path, 'rb')
  if not file then fail(tree, node, ('cannot embed %s: %s'):format(path, err)) end
  local content = file:read '*a'
  file:close()
  return content
end

--- The method of the `embed` module that `node` reads, such as `text`.
--- @param tree nvelope.transform.Tree
--- @param node Node?
--- @return string?
local function embed_method(tree, node)
  if not node or node.kind ~= 'OperatorExpr' or node.op ~= '.' or node.arguments then return nil end
  local module = tree:requires():module_of(node.left)
  return module and virtual.kind(module) == 'embed' and nodes.name_of(node.right) or nil
end

--- @param tree nvelope.transform.Tree
--- @return nvelope.transform.Tree
function M.after_dead_code(tree)
  --- @type nvelope.transform.Replacement[]
  local replacements = {}
  parser.visit(tree.chunk, {
    OperatorExpr = function(call)
      local arguments = call.arguments
      if not arguments or (call.op and call.op ~= '(') then return nil end
      local loaded = tree:requires().calls[call]
      local module = loaded and not loaded.passed and loaded.module
      if module and virtual.kind(module) == 'embed' then
        local message = ("nvl: virtual module '%s' was not evaluated at build time"):format(module)
        replacements[#replacements + 1] =
          { node = call, text = ('{ text = function() error(%q, 2) end }'):format(message) }
        return 'skip'
      end
      local method = embed_method(tree, call.left)
      if not method then return nil end
      if method ~= 'text' then
        fail(tree, call, ("virtual module 'embed' has no method %s"):format(method))
      end
      local path = nodes.string_value(arguments[1])
      if not path then fail(tree, call, "virtual module 'embed'.text needs a literal path") end
      replacements[#replacements + 1] =
        { node = call, text = quote(file_contents(tree, call, path)) }
      return 'skip'
    end,
  })
  return tree:replace(replacements)
end

return M
