local dead_code = require 'nvelope.transform.dead_code'
local define = require 'nvelope.transform.define'
local fold = require 'nvelope.transform.fold'
local link = require 'nvelope.transform.require'
local parser = require 'nvelope.parser'
local requires = require 'nvelope.transform.requires'
local virtual = require 'nvelope.transform.virtual'

--- @param msg string
--- @return never
local function die(msg) error('nvl: ' .. msg, 0) end

--- What the build knows that a pass needs. A pass is only a function of its
--- tree, so the build travels with the tree.
--- @class nvelope.transform.Build
--- @field keys_by_id table<string, string> module id -> the key a linked require names
--- @field link fun(key: string, args: string): string the call that a linked
---   require becomes, given the key and the call's arguments (`"<id>"` or `...`)
--- @field define table<string, string> key -> Lua expression
--- @field virtual_root string directory that virtual module paths are relative to
--- @field constants table<string, table> module id -> the literal table a constant module returns

--- @class nvelope.transform.Replacement
--- @field node { start: integer, stop: integer } a node, a token, or a span of either
--- @field text string

--- @alias nvelope.transform.Pass fun(tree: nvelope.transform.Tree): nvelope.transform.Tree

--------------------------------------------------------------------------------
-- Tree
--------------------------------------------------------------------------------

--- @class nvelope.transform.Tree
--- @field src string
--- @field chunk Chunk
--- @field path string names the module in an error
--- @field build nvelope.transform.Build
--- @field links? table<string, true> the module ids the require pass linked
--- @field private parents? table<Node, Node>
--- @field private follows? table<integer, boolean>
--- @field private required? table<Node, nvelope.transform.RequireCall>
local Tree = {}
Tree.__index = Tree

--- @param src string
--- @param path string
--- @param build nvelope.transform.Build
--- @return nvelope.transform.Tree? tree nil when the source cannot be parsed
--- @return Diagnostic? error the first syntax error
local function parse(src, path, build)
  local result = parser.parse(src)
  if #result.errors > 0 then return nil, result.errors[1] end
  return setmetatable({ src = src, chunk = result.ast, path = path, build = build }, Tree)
end

--- @param node { start: integer, stop: integer }
--- @return string
function Tree:text(node) return self.src:sub(node.start, node.stop) end

--- The value of a number or string literal. The node is a literal, so
--- evaluating its text cannot run user code.
--- @param node Node
--- @return boolean known, any value
function Tree:literal(node)
  local chunk = loadstring('return ' .. self:text(node))
  if not chunk then return false, nil end
  local ok, value = pcall(chunk)
  return ok, value
end

--- @param node Node
--- @return Node?
function Tree:parent(node)
  if not self.parents then
    local parents = {}
    parser.visit(self.chunk, {
      Node = function(child, parent) parents[child] = parent end,
    })
    self.parents = parents
  end
  return self.parents[node]
end

--- The calls that load a module.
--- @return table<Node, nvelope.transform.RequireCall>
function Tree:requires()
  self.required = self.required or requires(self.src, self.chunk)
  return self.required
end

--- @type table<string, boolean>
local INDEX = { ['.'] = true, ['['] = true }

--- @param node Node
--- @return boolean
function Tree:is_assignment_target(node)
  local target, parent = node, self:parent(node)
  while
    parent
    and parent.kind == 'OperatorExpr'
    and INDEX[parent.op or '']
    and not parent.arguments
    and parent.left == target
  do
    target, parent = parent, self:parent(parent)
  end
  if not parent then return false end
  if parent.kind == 'FunctionStmt' then return parent.target == target end
  if parent.kind == 'AssignStmt' then return vim.list_contains(parent.targets, target) end
  return parent.kind == 'CompoundAssignStmt' and parent.target == target
end

--------------------------------------------------------------------------------
-- Replacement
--------------------------------------------------------------------------------

--- @param s string
--- @return integer
local function newlines(s) return select(2, s:gsub('\n', '')) end

--- @param tree nvelope.transform.Tree
--- @param node { start: integer }
--- @return boolean
local function follows_unterminated_statement(tree, node)
  if not tree.follows then
    local follows = {}
    parser.visit(tree.chunk, {
      Block = function(block)
        for i = 2, #block.body do
          if (block.body[i - 1] --[[@as Statement]]).kind ~= 'EmptyStmt' then
            follows[block.body[i].start] = true
          end
        end
      end,
    })
    tree.follows = follows
  end
  return tree.follows[node.start] == true
end

--- The text that actually replaces `node`, made safe wherever it lands. The
--- bundle keeps every module's line numbers, so an error's line, minus the
--- module's offset in the bundle, is the line in the source. So the text is
--- padded to the line count of `old`, and text with more lines is a bug in
--- its pass.
--- @param tree nvelope.transform.Tree
--- @param node { start: integer }
--- @param old string the text being replaced
--- @param text string what the pass asked for
--- @return string
local function placed(tree, node, old, text)
  local missing = newlines(old) - newlines(text)
  if missing < 0 then die('a transform added lines to ' .. tree.path) end
  -- The missing line breaks go first: a break before an expression is always
  -- valid, while one after it can split a call (`("x")\n(1)`), and the text
  -- after the node then stays on the line where it was.
  local padded = string.rep('\n', missing) .. text
  -- A `(` at the start of a statement continues the previous line's
  -- expression, which LuaJIT rejects as ambiguous. The `;` ends that
  -- statement first. It cannot go before the first statement of a block,
  -- where nothing precedes the `(` to continue.
  if text:sub(1, 1) == '(' and follows_unterminated_statement(tree, node) then
    return ';' .. padded
  end
  return padded
end

--- Replace each node's text and return the tree of the result.
--- @param replacements nvelope.transform.Replacement[]
--- @return nvelope.transform.Tree
function Tree:replace(replacements)
  if #replacements == 0 then return self end
  local sorted = vim.list_slice(replacements)
  table.sort(sorted, function(a, b) return a.node.start < b.node.start end)

  local pieces, copied_through = {}, 0
  for _, r in ipairs(sorted) do
    if r.node.start <= copied_through then die('overlapping replacements in ' .. self.path) end
    pieces[#pieces + 1] = self.src:sub(copied_through + 1, r.node.start - 1)
    pieces[#pieces + 1] = placed(self, r.node, self:text(r.node), r.text)
    copied_through = r.node.stop
  end
  pieces[#pieces + 1] = self.src:sub(copied_through + 1)

  -- A pass that produced invalid Lua has a bug. Failing here names the module,
  -- rather than the generated bundle.
  return parse(table.concat(pieces), self.path, self.build)
    or die('a transform produced invalid Lua in ' .. self.path)
end

--------------------------------------------------------------------------------
-- Pipeline
--------------------------------------------------------------------------------

local M = {}

-- Each pass sees the source the previous pass produced. Define runs first, so
-- dead-code removal sees the literals it inserts, and a define value that
-- contains a `require` is still linked. Constant modules fold before dead-code
-- removal, so a branch chosen by `build.mode` disappears. Virtual calls run
-- after it, so a call in a removed branch embeds nothing. Require runs last, so
-- a require in a removed branch is never linked.
--- @type nvelope.transform.Pass[]
local PASSES = {
  define,
  fold.pass,
  dead_code,
  virtual.after_dead_code,
  link,
}

--- @param tree nvelope.transform.Tree
--- @return nvelope.transform.Tree
local function lowered(tree)
  local ok, src, chunk = pcall(parser.compile, tree.src, tree.chunk)
  if not ok then die(('%s: %s'):format(tree.path, src)) end
  return setmetatable({ src = src, chunk = chunk, path = tree.path, build = tree.build }, Tree)
end

--- @param src string
--- @param path string
--- @param build nvelope.transform.Build
--- @return string src, table<string, true> links the module ids it calls
function M.run(src, path, build)
  local tree, err = parse(src, path, build)
  if not tree then
    ---@cast err -?
    die(('syntax error in %s: %s:%d:%d: %s'):format(path, path, err.line, err.column, err.message))
  end
  tree = lowered(tree)
  for _, pass in ipairs(PASSES) do
    tree = pass(tree)
  end
  local out = parser.format(tree.src, tree.chunk)
  -- The output is Lua 5.1, so this Neovim's LuaJIT can compile it to find
  -- the errors that LuaJIT reports only then, such as a `break` outside a loop.
  local chunk, load_err = loadstring(out, '@' .. path)
  if not chunk then die(('syntax error in %s: %s'):format(path, load_err)) end
  return out, tree.links or {}
end

return M
