local Flow = require 'nvelope.check.flow'
local T = require 'nvelope.check.types'
local files = require 'nvelope.files'
local open = require('nvelope.check.program').open
local relate = require 'nvelope.check.relate'
local sorted_keys = require 'nvelope.sorted_keys'

--- Says what each name in a file holds, as the check sees it at that place.
local M = {}

--- @class nvelope.check.Hover
--- @field start integer
--- @field stop integer
--- @field text string Markdown

--- How many fields of a table hover lists.
local MOST_FIELDS = 20

--- The type as code. A table lists its fields, one on each line.
--- @param flow nvelope.check.Flow
--- @param t nvelope.check.Type
--- @return string
local function shown(flow, t)
  if t.k == 'fn' then
    local rets = flow:returns(t)
    local joined = {} --- @type nvelope.check.Pack
    for _, pack in ipairs(rets) do
      joined.rest = joined.rest or pack.rest
      for i in ipairs(pack) do
        joined[i] = T.at(rets, i)
      end
    end
    local whole = { rets = { joined }, async = flow:suspends(t) or nil }
    return T.show(T.new(vim.tbl_extend('force', t, whole)))
  end
  if t.k ~= 'class' and t.k ~= 'shape' then return T.show(t) end
  local fields = relate.fields(t) or {}
  local names = sorted_keys(fields)
  local head = t.k == 'class' and T.show(t) .. (#names > 0 and ' ' or '') or ''
  if #names == 0 then return t.k == 'class' and head or T.show(t) end
  local lines = {} --- @type string[]
  for i, name in ipairs(names) do
    if i > MOST_FIELDS then
      lines[i] = '  ...'
      break
    end
    local field = assert(fields[name])
    local mark = field.optional and '?' or ''
    lines[i] = ('  %s%s: %s,'):format(name, mark, T.show(field.type))
  end
  return head .. '{\n' .. table.concat(lines, '\n') .. '\n}'
end

--- The text above a function, up to the first tag.
--- @param t nvelope.check.Type
--- @return string
local function text_above(t)
  local file = t.k == 'fn' and t.file
  local node = t.k == 'fn' and t.node
  local block = file and node and file.docs.before[node.line]
  if not file or not block then return '' end
  local lines = {}
  for _, comment in ipairs(block.comments) do
    if comment.tag then break end
    lines[#lines + 1] = file.src:sub(comment.start, comment.stop):gsub('^%-%-%- ?', '')
  end
  return vim.trim(table.concat(lines, '\n'))
end

--- @param node Node
--- @param src string
--- @return string
local function name_of(node, src)
  if node.kind == 'NameExpr' then return node.name.text end
  if node.kind == 'OperatorExpr' and node.right and node.right.kind == 'NameExpr' then
    return node.right.name.text
  end
  return src:sub(node.start, node.stop)
end

--- @param root string
--- @param path string below `root`
--- @param buffers table<string, string> the text to read in place of a file on disk
--- @return nvelope.check.Hover[]
function M.names(root, path, buffers)
  local program = open(root, nil, buffers)
  local flow, own = Flow.check(program, files.own_lua(root), path)
  local src = assert(own[1]).src
  local out = {} --- @type nvelope.check.Hover[]
  local texts = {} --- @type table<nvelope.check.Type, { type: string, above: string }>
  for node, t in pairs(assert(flow.names)) do
    texts[t] = texts[t] or { type = shown(flow, t), above = text_above(t) }
    local said = assert(texts[t])
    local text = ('```lua\n%s: %s\n```'):format(name_of(node, src), said.type)
    if said.above ~= '' then text = text .. '\n\n' .. said.above end
    out[#out + 1] = { start = node.start, stop = node.stop, text = text }
  end
  return out
end

return M
