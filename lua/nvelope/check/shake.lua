local Flow = require 'nvelope.check.flow'
local Lexer = require 'nvelope.parser.lexer'
local sorted_keys = require 'nvelope.sorted_keys'
local open = require('nvelope.check.program').open
local reach = require 'nvelope.check.reach'

--- Removes the top-level statements of a project that its code cannot reach,
--- such as a function of a module that nothing calls. It decides that as
--- `nvl check` does for `unused-function`, but it asks for more proof: when a
--- table goes where the types do not follow it, all of its fields stay.
local M = {}

--- The comments that have their lines to themselves, by their last line.
--- @param src string
--- @param lines string[]
--- @return table<integer, integer> first the first line of each
local function comments_of(src, lines)
  local first = {} --- @type table<integer, integer>
  for _, token in ipairs((Lexer.new(src):outline())) do
    local text = vim.split(token.text, '\n', { plain = true })
    local last = token.line + #text - 1
    local before = assert(lines[token.line]):sub(1, token.column - 1)
    local column = #text == 1 and token.column or 1
    local after = assert(lines[last]):sub(column + #assert(text[#text]))
    if vim.trim(before .. after) == '' then first[last] = token.line end
  end
  return first
end

--- `src` without `statements`, and without the comments right above them. Later
--- lines move up.
--- @param src string
--- @param body Statement[] every top-level statement
--- @param statements table<Statement, true> those to remove
--- @return string
local function without(src, body, statements)
  local lines = vim.split(src, '\n', { plain = true })
  local comments = comments_of(src, lines)
  local shared = {} --- @type table<integer, true> the lines that a statement that stays is on
  for _, statement in ipairs(body) do
    if not statements[statement] then
      shared[statement.line], shared[statement.end_line] = true, true
    end
  end
  local dropped = {} --- @type table<integer, true>
  for statement in pairs(statements) do
    if not shared[statement.line] and not shared[statement.end_line] then
      for line = statement.line, statement.end_line do
        dropped[line] = true
      end
      local above = statement.line - 1
      while comments[above] do
        local first = comments[above]
        for line = first, above do
          dropped[line] = true
        end
        above = first - 1
      end
    end
  end
  local out = {} --- @type string[]
  local after_gap = false
  for i, line in ipairs(lines) do
    if dropped[i] then
      after_gap = true
    elseif not (after_gap and line == '' and (out[#out] or '') == '') then
      out[#out + 1] = line
      after_gap = after_gap and line == ''
    end
  end
  return table.concat(out, '\n')
end

--- The project `sources` without what nothing reaches from its entry modules,
--- `lua/<name>.lua` and `lua/<name>/init.lua`. What those modules return is for
--- the project's users, so it stays without a use in the project.
--- @param sources table<string, string> by path, such as `lua/demo/util.lua`
--- @return table<string, string>
function M.shake(sources)
  local program = open('<project>', sources)
  local paths = sorted_keys(sources)
  local flow, own = Flow.check(program, paths)
  local removed = {} --- @type table<nvelope.check.File, table<Statement, true>>
  for _, definition in ipairs(reach.unreached(program, own, flow, true)) do
    removed[definition.file] = removed[definition.file] or {}
    removed[definition.file][definition.statement] = true
  end
  local out = {} --- @type table<string, string>
  for i, file in ipairs(own) do
    local problem = file.errors[1]
    if problem then error(('%s:%d: %s'):format(paths[i], problem.line, problem.message), 0) end
    out[assert(paths[i])] = without(file.src, program:chunk(file).body.body, removed[file] or {})
  end
  return out
end

return M
