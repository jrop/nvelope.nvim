local Test = require 'nvelope.vendor.test'
local assert = Test.assert

local M = require 'nvelope.parser'
local ast = require 'nvelope.parser.ast'

---Require that the tokens of `root`, with their comments and whitespace, cover
---`source` from its first byte to its last, with no gap and no overlap. So the
---parser neither lost a token nor put one in the tree twice.
---@param root Node
---@param source string
return function(root, source)
  ---@type Token[]
  local tokens = {}
  ---@param token Token
  local function add(token) tokens[#tokens + 1] = token end
  M.visit(root, {
    Node = function(node)
      ast.each_part(node, add, function() end)
    end,
  })
  table.sort(tokens, function(a, b) return a.start < b.start end)

  local pos = 1
  ---@param piece Token
  local function cover(piece)
    if piece.start ~= pos or piece.text ~= source:sub(piece.start, piece.stop) then
      error(('the tree does not hold byte %d once, of:\n%s'):format(pos, source), 0)
    end
    pos = piece.stop + 1
  end
  for _, token in ipairs(tokens) do
    for _, trivia in ipairs(token.leading) do
      cover(trivia)
    end
    cover(token)
    for _, trivia in ipairs(token.trailing) do
      cover(trivia)
    end
  end
  assert.equal(pos, #source + 1, source)
end
