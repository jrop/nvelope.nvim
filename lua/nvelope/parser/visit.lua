local ast = require 'nvelope.parser.ast'

---@type table<string, boolean>
local KINDS = { Node = true }
for _, kind in ipairs(ast.kinds) do
  KINDS[kind] = true
end

---Nothing flags a misspelled kind key in a visitor table, and such a callback
---would silently never run, so every key is checked before the walk
---starts. Values need no check: the annotations already catch a wrong type,
---and one that slips through still fails loudly at its first call.
---@param visitor Visitor
local function check_keys(visitor)
  for key in pairs(visitor) do
    if key ~= 'leave' and not KINDS[key] then
      error(("unknown visitor key '%s'"):format(tostring(key)), 3)
    end
  end
  for key in pairs(visitor.leave or {}) do
    if not KINDS[key] then error(("unknown visitor key 'leave.%s'"):format(tostring(key)), 3) end
  end
end

---@alias VisitCallback fun(node: Node, parent: Node?): string?

---The stack entry that stands for "every child of the innermost open node is
---done", so popping it runs that node's leave callbacks.
local LEAVE = {}

---Walk `root` depth-first in source order. The walk keeps its own stack
---instead of recursing, because the parser builds left-associative chains
---such as `1 + 1 + ...` in a loop, so their trees can be far deeper than the
---Lua call stack. Measured on LuaJIT: a recursive walk overflowed at about
---4,670 levels, the parser accepted a 200,000-term chain, and this walk took
---the same time as the recursive one on a 41k-node file (about 4 ms).
---@param root Node
---@param visitor Visitor
local function visit(root, visitor)
  check_keys(visitor)
  local leave = visitor.leave or {}
  -- A callback under a kind takes nodes of that kind only, and `node.kind`
  -- picks it, which no type here can say.
  local enter_kind = visitor --[[@as any]] ---@type table<string, VisitCallback>
  local leave_kind = leave --[[@as any]] ---@type table<string, VisitCallback>

  local enter_node = visitor.Node --[[@as VisitCallback?]]
  local leave_node = leave.Node --[[@as VisitCallback?]]

  -- `pending` holds nodes still to enter, plus a LEAVE marker above each
  -- entered node's children. `open` holds the entered nodes whose LEAVE has
  -- not popped yet, so its top is the parent of whatever enters next.
  local pending, top = { root }, 1
  ---@type table<integer, Node>
  local open, depth = {}, 0
  ---@param child Node|table a node, or LEAVE
  local function push(child)
    top = top + 1
    pending[top] = child
  end

  while top > 0 do
    local item = pending[top]
    pending[top] = nil
    top = top - 1

    if item == LEAVE then
      -- Each LEAVE is pushed right after its node opens, so one is always open.
      local node = open[depth] --[[@as Node]]
      open[depth] = nil
      depth = depth - 1
      local parent = open[depth]
      local on_kind = leave_kind[node.kind]
      if on_kind and on_kind(node, parent) == 'stop' then return end
      if leave_node and leave_node(node, parent) == 'stop' then return end
    else
      local node = item --[[@as Node]]
      local parent = open[depth]
      local action = enter_node and enter_node(node, parent)
      if action == 'stop' then return end
      local on_kind = enter_kind[node.kind]
      local kind_action = on_kind and on_kind(node, parent)
      if kind_action == 'stop' then return end

      depth = depth + 1
      open[depth] = node
      push(LEAVE)
      if action ~= 'skip' and kind_action ~= 'skip' then
        -- Children are pushed in source order, so reversing just that segment
        -- makes the first child pop first.
        local first = top + 1
        ast.each_child(node, push)
        local i, j = first, top
        while i < j do
          pending[i], pending[j] = pending[j], pending[i]
          i, j = i + 1, j - 1
        end
      end
    end
  end
end

return visit
