local Flow = require 'nvelope.check.flow'
local T = require 'nvelope.check.types'
local relate = require 'nvelope.check.relate'
local sorted_keys = require 'nvelope.sorted_keys'

--- Says what each name in a file holds, as the check sees it at that place.
local M = {}

--- How many fields of a table hover lists.
local MOST_FIELDS = 20

--- The type as code, on one line. A function says what its body returns.
--- @param flow nvelope.check.Flow
--- @param t nvelope.check.Type
--- @return string
function M.signature(flow, t)
  if t.k ~= 'fn' then return T.show(t) end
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

--- The type as code. A table lists its fields, one on each line.
--- @param flow nvelope.check.Flow
--- @param t nvelope.check.Type
--- @return string
local function shown(flow, t)
  if t.k ~= 'class' and t.k ~= 'shape' then return M.signature(flow, t) end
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
function M.text_above(t)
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

--- Whether hover says something about a node: a name, or what a `.` or a `[` reads.
--- @param node Node
--- @return boolean
local function is_name(node)
  if node.kind == 'NameExpr' then return true end
  return node.kind == 'OperatorExpr' and node.left ~= nil and not node.arguments
end

--- Finds what the names of a file hold, so that `M.at` can answer at once.
--- @param program nvelope.check.Program
--- @param path string below the root of the project
--- @return nvelope.check.Flow
--- @return nvelope.check.File
function M.read(program, path)
  local flow = program.flow or Flow.new(program)
  local file = program:file(vim.fs.joinpath(program.root, path))
  flow:check_file(file)
  return flow, file
end

--- @param program nvelope.check.Program
--- @param path string below the root of the project
--- @param at integer a byte of its text
--- @return string? text Markdown about the name there
function M.at(program, path, at)
  local flow, file = M.read(program, path)
  local best --- @type Node?
  for node in pairs(file.names) do
    local holds = is_name(node) and node.start <= at and at <= node.stop
    -- The smallest name wins, such as `box` in `box.name`.
    if holds and (not best or node.stop - node.start < best.stop - best.start) then best = node end
  end
  if not best then return nil end
  local t = assert(file.names[best])
  local text = ('```lua\n%s: %s\n```'):format(name_of(best, file.src), shown(flow, t))
  local above = M.text_above(t)
  return above == '' and text or text .. '\n\n' .. above
end

return M
