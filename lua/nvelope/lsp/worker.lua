--- The process that does one job of `nvl lsp`: a job on stdin, its result on
--- stdout.
local check = require 'nvelope.check'
local files = require 'nvelope.files'
local hover = require 'nvelope.check.hover'

local ERROR, WARNING = 1, 2

--- The place of a byte as LSP counts it: from 0, and in UTF-16 units.
--- @param lines string[]
--- @param line integer
--- @param byte integer how many bytes of the line come before it
--- @return nvelope.lsp.Position
local function position(lines, line, byte)
  local before = (lines[line] or ''):sub(1, byte)
  return { line = line - 1, character = vim.fn.strutf16len(before) }
end

--- @param finding nvelope.Finding
--- @param lines string[]
--- @return nvelope.lsp.Diagnostic
local function diagnostic(finding, lines)
  local before = finding.column - 1
  return {
    range = {
      start = position(lines, finding.line, before),
      -- What goes on below its first line would underline a whole function.
      ['end'] = position(lines, finding.line, before + finding.width),
    },
    severity = check.is_warning(finding) and WARNING or ERROR,
    code = finding.code,
    source = 'nvl',
    message = finding.message,
  }
end

--- @param buffers table<string, string>
--- @return table<string, nvelope.lsp.Diagnostic[]> by path
local function diagnostics(buffers)
  local out = {} --- @type table<string, nvelope.lsp.Diagnostic[]>
  local lines = {} --- @type table<string, string[]>
  for _, finding in ipairs((check.check('.', buffers))) do
    local path = finding.path
    if not out[path] then
      out[path] = {}
      lines[path] = vim.split(buffers[path] or assert(files.read(path)), '\n')
    end
    table.insert(out[path], diagnostic(finding, assert(lines[path])))
  end
  return out
end

local M = {}

function M.run()
  jit.off() -- It makes a check slower, as in `nvelope.check`.
  local job = vim.mpack.decode(io.stdin:read '*a') --[[@as nvelope.lsp.Job]]
  local result = job.path and hover.names('.', job.path, job.buffers) or diagnostics(job.buffers)
  io.stdout:write(vim.mpack.encode(result))
end

return M
