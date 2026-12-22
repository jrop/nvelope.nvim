---Pretty printing after Wadler's "A prettier printer". A `Doc` describes a text
---and the places where it may break; `render` picks the breaks that fit a width.

---@class DocLine
---@field kind 'line'
---@field flat string what it prints when its group stays on one line
---@field hard boolean whether it always breaks

---@class DocIndent
---@field kind 'indent'
---@field content Doc

---Prints on one line when it fits, and otherwise breaks each of its own lines.
---@class DocGroup
---@field kind 'group'
---@field content Doc
---@field broken boolean whether it breaks even when it fits
---@field ends_in_comment boolean

---Prints the first option whose first line fits, else the last option. The first
---option is the flattest one, and the second breaks earliest.
---@class DocChoice
---@field kind 'choice'
---@field options DocList

---@class DocIfBroken
---@field kind 'if_broken'
---@field text string printed only when its group breaks

---A `--` comment. It waits for the next line break, so that no code can end up
---inside it, and the next line of its group cannot stay flat.
---@class DocLineComment
---@field kind 'line_comment'
---@field text string

---Prints its parts in order.
---@class DocList
---@field kind nil
---@field [integer] Doc

---A string prints as it is.
---@alias Doc string|DocList|DocLine|DocIndent|DocGroup|DocChoice|DocIfBroken|DocLineComment

local INDENT = 2

local M = {
  ---@type DocLine
  LINE = { kind = 'line', flat = ' ', hard = false },
  ---@type DocLine
  SOFT_LINE = { kind = 'line', flat = '', hard = false },
  ---@type DocLine
  HARD_LINE = { kind = 'line', flat = '', hard = true },
}

---@param doc Doc
---@param after_comment boolean whether a line comment waits for a line break
---@return boolean breaks whether a line in `doc` cannot stay flat
---@return boolean ends_in_comment
local function scan(doc, after_comment)
  if type(doc) == 'string' then return false, after_comment end
  if doc.kind == 'line' then return doc.hard or after_comment, false end
  if doc.kind == 'line_comment' then return false, true end
  if doc.kind == 'if_broken' then return false, after_comment end
  if doc.kind == 'group' then return doc.broken, after_comment or doc.ends_in_comment end
  if doc.kind == 'indent' then return scan(doc.content, after_comment) end
  if doc.kind == 'choice' then return scan(doc.options[1], after_comment) end
  local breaks = false
  for _, part in ipairs(doc) do
    local part_breaks
    part_breaks, after_comment = scan(part, after_comment)
    breaks = breaks or part_breaks
  end
  return breaks, after_comment
end

---@param doc Doc
---@return boolean
function M.must_break(doc) return (scan(doc, false)) end

---@param doc Doc
---@return boolean
function M.ends_in_comment(doc) return select(2, scan(doc, false)) end

---@param content Doc
---@return DocIndent
function M.indent(content) return { kind = 'indent', content = content } end

---@param content Doc
---@param broken? boolean
---@return DocGroup
function M.group(content, broken)
  local breaks, ends_in_comment = scan(content, false)
  return {
    kind = 'group',
    content = content,
    broken = broken or breaks,
    ends_in_comment = ends_in_comment,
  }
end

---@param options DocList
---@return DocChoice
function M.choice(options) return { kind = 'choice', options = options } end

---@param text string
---@return DocIfBroken
function M.if_broken(text) return { kind = 'if_broken', text = text } end

---@param text string
---@return DocLineComment
function M.line_comment(text) return { kind = 'line_comment', text = text } end

---@param docs DocList
---@param separator Doc
---@return DocList
function M.join(docs, separator)
  local out = {}
  for i, doc in ipairs(docs) do
    if i > 1 then out[#out + 1] = separator end
    out[#out + 1] = doc
  end
  return out
end

---@class RenderItem
---@field indent integer
---@field flat boolean
---@field doc Doc
---@field at? integer the first part of a list that is still to be read

---Push the parts that `item` consists of, so that the first one is on top.
---@param stack RenderItem[]
---@param item RenderItem
---@param parts DocList
local function push_parts(stack, item, parts)
  for i = #parts, 1, -1 do
    stack[#stack + 1] = { indent = item.indent, flat = item.flat, doc = parts[i] }
  end
end

---Whether the first line of `candidate`, and what follows it on that line, fits.
---A candidate that starts with a line break is measured from the line after it.
---@param candidate RenderItem
---@param rest RenderItem[] what follows, the next item last
---@param column integer
---@param width integer
---@return boolean
local function fits(candidate, rest, column, width)
  ---@type RenderItem[]
  local stack = { candidate }
  local top = 1
  local next_rest = #rest
  local at_start = true
  while column <= width do
    if top == 0 then
      local following = rest[next_rest]
      if not following then return true end
      stack[1], top = following, 1
      next_rest = next_rest - 1
    end
    local item = assert(stack[top])
    top = top - 1
    local doc = item.doc
    if type(doc) == 'string' then
      local line_end = doc:find('\n', 1, true)
      if line_end then return column + line_end - 1 <= width end
      column = column + #doc
      at_start = at_start and doc == ''
    elseif doc.kind == 'line' then
      if doc.hard or not item.flat then
        if not at_start then return true end
        column = item.indent
      else
        column = column + #doc.flat
      end
      at_start = false
    elseif doc.kind == 'indent' then
      top = top + 1
      stack[top] = { indent = item.indent + INDENT, flat = item.flat, doc = doc.content }
    elseif doc.kind == 'group' then
      top = top + 1
      stack[top] = { indent = item.indent, flat = not doc.broken, doc = doc.content }
    elseif doc.kind == 'choice' then
      local option = doc.options[item.flat and 1 or 2]
      top = top + 1
      stack[top] = { indent = item.indent, flat = item.flat, doc = option }
    elseif doc.kind == 'if_broken' then
      if not item.flat then column = column + #doc.text end
    elseif not doc.kind then
      -- Most lines end within a few parts, so the later parts wait together.
      local at = item.at or 1
      local part = doc[at]
      if part then
        stack[top + 1] = { indent = item.indent, flat = item.flat, doc = doc, at = at + 1 }
        stack[top + 2] = { indent = item.indent, flat = item.flat, doc = part }
        top = top + 2
      end
    end
  end
  return false
end

---@param doc Doc
---@param width integer
---@return string
function M.render(doc, width)
  ---@type string[]
  local out = {}
  local column = 0
  ---@type string[]
  local comments = {}
  ---@type integer? the indentation of a line that has no text yet
  local pending_indent
  local line_indent = 0
  ---@type RenderItem[]
  local stack = { { indent = 0, flat = false, doc = doc } }

  local function write(text)
    if text == '' then return end
    if pending_indent then
      if pending_indent > 0 then out[#out + 1] = (' '):rep(pending_indent) end
      line_indent, pending_indent = pending_indent, nil
    end
    out[#out + 1] = text
    local last_line = text:match '\n([^\n]*)$'
    column = last_line and #last_line or column + #text
  end

  ---@param indent integer
  local function break_line(indent)
    if out[#out] == ' ' then out[#out] = nil end
    out[#out + 1] = '\n'
    column, pending_indent = indent, indent
  end

  ---Print the waiting comments, the first beside the code before it.
  local function flush_comments()
    local indent = pending_indent or line_indent
    for i, comment in ipairs(comments) do
      if i > 1 then break_line(indent) end
      if not pending_indent and out[#out] and out[#out] ~= ' ' then write ' ' end
      write(comment)
    end
    comments = {}
  end

  ---@param item RenderItem
  ---@param options DocList
  ---@return Doc
  local function first_fitting(item, options)
    for i = 1, #options - 1 do
      local option = options[i]
      local flat = { indent = item.indent, flat = true, doc = option }
      if fits(flat, stack, column, width) then return option end
    end
    return options[#options]
  end

  while #stack > 0 do
    local item = table.remove(stack) --[[@as RenderItem]]
    local current = item.doc
    if type(current) == 'string' then
      write(current)
    elseif current.kind == 'line' then
      if current.hard or not item.flat then
        flush_comments()
        break_line(item.indent)
      else
        write(current.flat)
      end
    elseif current.kind == 'line_comment' then
      comments[#comments + 1] = current.text
    elseif current.kind == 'if_broken' then
      if not item.flat then write(current.text) end
    elseif current.kind == 'indent' then
      stack[#stack + 1] = { indent = item.indent + INDENT, flat = item.flat, doc = current.content }
    elseif current.kind == 'group' then
      local flat = { indent = item.indent, flat = true, doc = current.content }
      local stays_flat = not current.broken and (item.flat or fits(flat, stack, column, width))
      flat.flat = stays_flat
      stack[#stack + 1] = flat
    elseif current.kind == 'choice' then
      local option = item.flat and current.options[1] or first_fitting(item, current.options)
      stack[#stack + 1] = { indent = item.indent, flat = item.flat, doc = option }
    else
      push_parts(stack, item, current)
    end
  end
  flush_comments()
  return table.concat(out)
end

return M
