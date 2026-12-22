local ast = require 'nvelope.parser.ast'
local Token = require('nvelope.parser.token').Token

---Print `node` back to source by emitting each of its tokens in source order,
---each with the comments and whitespace attached to it. A tree parsed
---without errors holds every token of its source exactly once, so printing an
---unedited chunk reproduces the source byte for byte, and changing one token's
---text changes only that token in the output.
---
---The walk keeps its own stack for the same reason `visit` does: trees can be
---far deeper than the Lua call stack.
---@param node Node
---@return string
local function stringify(node)
  ---@type string[]
  local out = {}
  ---@type table<integer, Token|Node>
  local pending, top = { node }, 1
  ---@param part Token|Node
  local function push(part)
    top = top + 1
    pending[top] = part
  end

  while top > 0 do
    local part = pending[top]
    pending[top] = nil
    top = top - 1

    if getmetatable(part) == Token then
      local token = part
      for _, trivia in ipairs(token.leading) do
        out[#out + 1] = trivia.text
      end
      out[#out + 1] = token.text
      for _, trivia in ipairs(token.trailing) do
        out[#out + 1] = trivia.text
      end
    else
      -- Parts are pushed in source order, so reversing just that segment
      -- makes the first part pop first.
      local first = top + 1
      ast.each_part(part --[[@as Node]], push, push)
      local i, j = first, top
      while i < j do
        pending[i], pending[j] = pending[j], pending[i]
        i, j = i + 1, j - 1
      end
    end
  end
  return table.concat(out)
end

return stringify
