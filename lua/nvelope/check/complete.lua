local T = require 'nvelope.check.types'
local definition = require 'nvelope.check.definition'
local hover = require 'nvelope.check.hover'
local literal = require 'nvelope.literal'
local relate = require 'nvelope.check.relate'
local scope = require 'nvelope.parser.scope'
local sorted_keys = require 'nvelope.sorted_keys'
local visit = require 'nvelope.parser.visit'

--- Says which names can come at a place in the code: the members of the value before
--- a `.` or a `:`, or else the variables.
local M = {}

--- @class nvelope.check.Completion
--- @field name string
--- @field kind 'field'|'function'|'method'|'module'|'variable'
--- @field detail string the type as code
--- @field text string the text above a function

--- Finds the expression whose field or method the cursor is at, such as `box` in
--- `box.na|me` and in `box.|`.
--- @param program nvelope.check.Program
--- @param path string
--- @param at integer the byte after the cursor
--- @return Node? object
--- @return ':'|'.'|nil operator
--- @return boolean? is_later whether the name after the operator comes after the cursor
local function object_at(program, path, at)
  local src = program:text(path)
  local object, operator, is_later --- @type Node?, (':'|'.')?, boolean?
  visit(program:tree(path).chunk, {
    OperatorExpr = function(node)
      local left, name = node.left, node.right
      if not left or not name or name.kind ~= 'NameExpr' then return end
      if at <= left.stop or at > math.max(name.stop + 1, name.start) then
        -- Spaces can come between the operator and a name that is still missing.
        local is_missing = name.stop < name.start and at > name.start
        if not is_missing or src:sub(name.start, at - 1):find '%S' then return end
      end
      local typed = src:sub(left.stop + 1, at - 1):match '^[%s?]*%.?([.:])%s*[%w_]*$'
      if not typed then return end
      object, operator, is_later = left, typed --[[@as ':'|'.']], at < name.start
    end,
  })
  return object, operator, is_later
end

--- Whether `object:name()` can pass the object to a function.
--- @param fn nvelope.check.Type
--- @param object nvelope.check.Type
--- @return boolean
local function takes(fn, object)
  if fn.k ~= 'fn' then return false end
  for _, call in ipairs(relate.calls(fn)) do
    local first = call.params[1]
    local wanted = first and first.type or not first and call.vararg
    if first and not wanted then return true end
    if wanted and (wanted.k == 'var' or relate.is_sub(object, wanted)) then return true end
  end
  return false
end

--- @param t nvelope.check.Type
--- @param operator? ':'|'.' nil for a variable
--- @return 'field'|'function'|'method'|'module'|'variable'
local function kind_of(t, operator)
  if t.k == 'namespace' then return 'module' end
  if t.k ~= 'fn' then return operator and 'field' or 'variable' end
  return operator == ':' and 'method' or 'function'
end

--- Answers a question as if some text were at the cursor.
--- @generic T
--- @param program nvelope.check.Program
--- @param path string
--- @param at integer
--- @param added string
--- @param read fun(): T
--- @return T
local function with_added(program, path, at, added, read)
  local src = program:text(path)
  return program:with_text(path, src:sub(1, at - 1) .. added .. src:sub(at), read)
end

--- @param flow nvelope.check.Flow
--- @param name string
--- @param t? nvelope.check.Type
--- @param operator? ':'|'.'
--- @return nvelope.check.Completion
local function completion(flow, name, t, operator)
  if not t then return { name = name, kind = 'variable', detail = '', text = '' } end
  local value = T.force(T.non_nil(t))
  return {
    name = name,
    kind = kind_of(value, operator),
    detail = hover.signature(flow, t),
    text = hover.text_above(value),
  }
end

--- The members of the value in `node`.
--- @param program nvelope.check.Program
--- @param path string
--- @param node Node
--- @param operator ':'|'.'
--- @return nvelope.check.Completion[]
local function members(program, path, node, operator)
  local flow, file = hover.read(program, path)
  local object = file.names[node]
  if not object then return {} end
  object = T.non_nil(object)
  local out = {} --- @type nvelope.check.Completion[]
  flow:alone(function()
    -- What this file adds to a table of another file is part of the table here.
    flow.file = file
    for _, name in ipairs(sorted_keys(relate.names(object))) do
      local member = literal.is_name(name) and relate.member(object, name)
      if member and (operator == '.' or takes(T.force(T.non_nil(member)), object)) then
        out[#out + 1] = completion(flow, name, member, operator)
      end
    end
  end)
  return out
end

--- The variables in scope at a name, and then the globals.
--- @param program nvelope.check.Program
--- @param path string
--- @param node NameExpr
--- @return nvelope.check.Completion[]
local function variables(program, path, node)
  local tree = program:tree(vim.fs.joinpath(program.root, path))
  local visible = scope(tree.chunk, node).visible
  if not visible then return {} end
  local flow, file = hover.read(program, path)
  local out = {} --- @type nvelope.check.Completion[]
  for _, name in ipairs(sorted_keys(visible)) do
    local binding = assert(visible[name])
    -- Nothing declares `self`, so its type is the one where the code reads it.
    local place = binding.declaration or binding.reads[1]
    if literal.is_name(name) then
      out[#out + 1] = completion(flow, name, place and file.names[place])
    end
  end
  for _, name in ipairs(program:globals()) do
    local t = not visible[name] and program:global(name)
    if t then out[#out + 1] = completion(flow, name, t) end
  end
  return out
end

--- @param program nvelope.check.Program
--- @param path string below the root of the project
--- @param at integer the byte after the cursor
--- @return nvelope.check.Completion[] the best ones first
function M.at(program, path, at)
  local full = vim.fs.joinpath(program.root, path)
  local object, operator, is_later = object_at(program, full, at)
  if object and operator then
    if not is_later then return members(program, path, object, operator) end
    -- Lua reads a name on the next line as the field: `foo.` before `y = 2` assigns
    -- `foo.y`. A `;` at the cursor keeps the two apart.
    return with_added(program, full, at, ';', function() return M.at(program, path, at) end)
  end
  local name = definition.name_at(program:tree(full).chunk, at - 1)
  if name then return variables(program, path, name) end
  if program:text(full):sub(at - 1, at - 1):find '[%w_.:]' then return {} end
  -- Nothing is written yet, so a name shows what one could refer to here.
  return with_added(program, full, at, '_', function()
    local added = definition.name_at(program:tree(full).chunk, at)
    return added and variables(program, path, added) or {}
  end)
end

return M
