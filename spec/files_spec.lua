local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local WRITERS = 4

--- Writes one file per round into a folder that no writer has made yet. Every
--- round starts at a time all writers agree on, so they make it together.
local WRITER = [[
  package.path = arg[1] .. '/lua/?.lua;' .. package.path
  local files = require 'nvelope.files'
  local root, id, start_ms = arg[2], arg[3], tonumber(arg[4])
  for round = 1, 100 do
    while vim.uv.now() < start_ms + round do vim.uv.update_time() end
    files.write(('%s/%d/a/b/c/%s'):format(root, round, id), id)
  end
]]

describe('files.write', function()
  it('makes the same folders as other processes at the same time', function()
    local root = vim.fn.tempname()
    vim.fn.mkdir(root, 'p')
    local script = root .. '/writer.lua'
    vim.fn.writefile(vim.split(WRITER, '\n'), script)

    vim.uv.update_time()
    local start_ms = tostring(vim.uv.now() + 300)
    local writers = {} --- @type vim.SystemObj[]
    for id = 1, WRITERS do
      local cmd =
        { vim.v.progpath, '--clean', '-l', script, vim.fn.getcwd(), root, tostring(id), start_ms }
      writers[id] = vim.system(cmd, { text = true })
    end
    for _, writer in ipairs(writers) do
      local result = writer:wait()
      assert.equal(result.code, 0, result.stderr)
    end
  end)
end)
