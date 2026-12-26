local docs = require 'nvelope.types.docs'
local new_finding = require 'nvelope.finding'

--- The comments that turn findings off and on, such as
--- `--- @diagnostic disable-next-line: need-check-nil`.
local M = {}

--- @class nvelope.check.Disable
--- @field line integer
--- @field column integer
--- @field start integer
--- @field stop integer
--- @field action string
--- @field codes { name: string, start: integer, stop: integer }[] empty for all codes

--- The codes of the findings that each comment turned off, by where the comment starts.
--- @alias nvelope.check.Uses table<integer, table<string, true>>

local ACTIONS = {
  ['disable'] = true,
  ['enable'] = true,
  ['disable-line'] = true,
  ['disable-next-line'] = true,
}

--- @param src string
--- @param comments nvelope.types.Comment[]
--- @return nvelope.check.Disable[]
function M.read(src, comments)
  local out = {} --- @type nvelope.check.Disable[]
  for _, comment in ipairs(comments) do
    local action, pos = nil, nil --- @type string?, integer?
    if comment.tag == 'diagnostic' then
      action, pos = src:match('^([%a-]+)[ \t]*:?[ \t]*()', comment.pos)
    end
    local codes = {}
    while pos do
      local start, stop = src:find('^[%a_][%w_-]*', pos)
      if not start or not stop then break end
      codes[#codes + 1] = { name = src:sub(start, stop), start = start, stop = stop }
      pos = src:match('^[ \t]*,[ \t]*()', stop + 1)
    end
    if action then
      out[#out + 1] = {
        line = comment.line,
        column = comment.column,
        start = comment.start,
        stop = comment.stop,
        action = action,
        codes = codes,
      }
    end
  end
  return out
end

--- @param comment nvelope.check.Disable
--- @param code string
--- @return boolean
local function names(comment, code)
  if #comment.codes == 0 then return true end
  for _, named in ipairs(comment.codes) do
    if named.name == code then return true end
  end
  return false
end

--- The comment that turns off the findings called `code` on `line`. One about
--- that line alone goes before one about the rest of the file.
--- @param comments nvelope.check.Disable[]
--- @param line integer
--- @param code string
--- @return nvelope.check.Disable?
function M.find(comments, line, code)
  local switch --- @type nvelope.check.Disable?
  for _, comment in ipairs(comments) do
    local action = comment.action
    if names(comment, code) then
      if action == 'disable-line' and comment.line == line then return comment end
      if action == 'disable-next-line' and comment.line + 1 == line then return comment end
      local is_switch = action == 'disable' or action == 'enable'
      if is_switch and comment.line <= line then switch = comment end
    end
  end
  return switch and switch.action == 'disable' and switch or nil
end

--- Whether a comment turns off a finding, which that comment is then used for.
--- @param comments nvelope.check.Disable[]
--- @param line integer
--- @param code string
--- @param uses nvelope.check.Uses gets the use
--- @return boolean
function M.hides(comments, line, code, uses)
  local comment = M.find(comments, line, code)
  if not comment then return false end
  local used = uses[comment.start] or {}
  uses[comment.start], used[code] = used, true
  return true
end

--- Whether an `enable` comment follows a `disable` that it ends.
--- @param earlier nvelope.check.Disable[]
--- @param code string? nil for all codes
--- @return boolean
local function ends_disable(earlier, code)
  local off = false
  for _, comment in ipairs(earlier) do
    if comment.action == 'disable' and (not code or names(comment, code)) then
      off = true
    elseif
      comment.action == 'enable'
      and (code and names(comment, code) or #comment.codes == 0)
    then
      off = false
    end
  end
  return off
end

--- @param src string
--- @param comment nvelope.check.Disable
--- @param earlier nvelope.check.Disable[]
--- @param used table<string, true>
--- @return string? message nil when the comment has an effect
--- @return Edit[]? fix
local function problem(src, comment, earlier, used)
  if not ACTIONS[comment.action] then
    return ('`%s` is not an action of @diagnostic'):format(comment.action)
  end
  local is_enable = comment.action == 'enable'
  local verb = is_enable and 'on' or 'off'
  local removal = docs.without_comment(src, comment)
  local first, last = comment.codes[1], comment.codes[#comment.codes]
  if not first or not last then
    local is_used = next(used) ~= nil
    if is_enable then is_used = ends_disable(earlier) end
    if is_used then return nil end
    return ('this comment turns %s nothing'):format(verb), { removal }
  end
  local kept, unused = {}, {}
  for _, code in ipairs(comment.codes) do
    local is_used = used[code.name] or is_enable and ends_disable(earlier, code.name)
    table.insert(is_used and kept or unused, code.name)
  end
  if #unused == 0 then return nil end
  local list = '`' .. table.concat(unused, '`, `') .. '`'
  local fix = #kept == 0 and removal
    or { start = first.start, stop = last.stop, text = table.concat(kept, ', ') }
  return ('this comment turns %s no %s'):format(verb, list), { fix }
end

--- The comments, or the codes in them, that have no effect. Call it after every
--- other finding of the file has asked `hides`.
--- @param path string
--- @param src string
--- @param comments nvelope.check.Disable[]
--- @param uses nvelope.check.Uses
--- @return nvelope.Finding[]
function M.unused(path, src, comments, uses)
  local out = {} --- @type nvelope.Finding[]
  -- A comment can turn off what is said about a later one, which makes it used.
  -- So the last comment goes first.
  for i = #comments, 1, -1 do
    local comment = assert(comments[i])
    local others = vim.list_slice(comments)
    table.remove(others, i)
    local names_itself = #comment.codes > 0 and names(comment, 'unused-disable')
    local message, fix =
      problem(src, comment, vim.list_slice(comments, 1, i - 1), uses[comment.start] or {})
    if
      message
      and not names_itself
      and not M.hides(others, comment.line, 'unused-disable', uses)
    then
      out[#out + 1] = new_finding(path, comment, 'unused-disable', message, fix)
    end
  end
  return out
end

return M
