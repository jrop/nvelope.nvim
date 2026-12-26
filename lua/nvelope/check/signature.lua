local T = require 'nvelope.check.types'
local hover = require 'nvelope.check.hover'
local nodes = require 'nvelope.parser.nodes'
local relate = require 'nvelope.check.relate'
local visit = require 'nvelope.parser.visit'

--- Says what the call around the cursor takes.
local M = {}

--- @class nvelope.check.Signature
--- @field label string such as `add(a: integer): boolean`
--- @field before string what comes before the first parameter in `label`
--- @field params string[] each parameter as `label` shows it, with `, ` between them
--- @field text string the text above the function

--- @class nvelope.check.SignatureHelp
--- @field signatures nvelope.check.Signature[] one for each overload
--- @field best integer the first signature that takes as many arguments as the call has
--- @field argument integer the argument that the cursor is at, from 1. One with `...` counts as that parameter

--- Finds the innermost call with the cursor between its `(` and `)`.
--- @param tree nvelope.check.Tree
--- @param src string
--- @param at integer the byte after the cursor
--- @return CallExpr?
local function call_at(tree, src, at)
  local found --- @type CallExpr?
  visit(tree.chunk, {
    OperatorExpr = function(node)
      local callee, close = node.left, node.close
      if not node.arguments or not callee or not close then return end
      local open = src:match('^%s*%??%.?%s*%(()', callee.stop + 1)
      if not open or at < open then return end
      local is_inside = at <= close.start
      if close.text == '' then
        -- The call goes on until something else is written.
        is_inside = is_inside or not src:sub(close.start, at - 1):find '%S'
      end
      if is_inside then found = node end
    end,
    -- The code of a function is not an argument of the call that takes the function.
    FunctionBody = function(node)
      if node.start < at and at <= node.stop then found = nil end
    end,
  })
  return found
end

--- @param call CallExpr
--- @param src string
--- @param at integer
--- @return integer from 1
local function argument_at(call, src, at)
  local current = 1
  for i, argument in ipairs(call.arguments) do
    local following = call.arguments[i + 1]
    local stop = math.min(at, following and following.start or at) - 1
    if src:sub(argument.stop + 1, stop):find(',', 1, true) then current = i + 1 end
  end
  return current
end

--- @param program nvelope.check.Program
--- @param path string below the root of the project
--- @param at integer the byte after the cursor
--- @return nvelope.check.SignatureHelp?
function M.at(program, path, at)
  local full = vim.fs.joinpath(program.root, path)
  local src = program:text(full)
  local call = call_at(program:tree(full), src, at)
  if not call then return nil end
  local flow, file = hover.read(program, path)
  local callee = call.left
  local t = file.names[callee]
  if not t then return nil end
  local named = nodes.is_index(callee) and callee.op ~= '[' and callee.op ~= '?.[' and callee.right
  local name = nodes.name_of(named or callee) or 'fun'
  local argument = argument_at(call, src, at)
  if callee.op == ':' or callee.op == '?.:' then argument = argument + 1 end
  local signatures, best = {}, nil --- @type nvelope.check.Signature[], integer?
  for _, member in ipairs(T.members(T.non_nil(t))) do
    local main = relate.call_of(member)
    for _, fn in ipairs(main and relate.calls(main) or {}) do
      -- Each overload has a signature of its own.
      local alone =
        T.new(vim.tbl_extend('force', fn, { overloads = {} })) --[[@as nvelope.check.Fn]]
      local label = hover.signature(flow, alone):gsub('fun%(', function() return name .. '(' end, 1)
      local params = T.show_params(fn, 1)
      signatures[#signatures + 1] = {
        label = label,
        before = assert(label:match '^[^(]*%('),
        params = params,
        text = hover.text_above(fn),
      }
      if fn.vararg or argument <= #params then best = best or #signatures end
    end
  end
  best = best or 1
  local shown = signatures[best]
  if not shown then return nil end
  if argument > #shown.params and shown.params[#shown.params] == '...' then
    argument = #shown.params
  end
  return { signatures = signatures, best = best, argument = argument }
end

return M
