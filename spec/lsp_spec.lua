local Test = require 'nvelope.vendor.test'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

local TIMEOUT = 15000

--- @param message string
--- @param condition fun(): boolean
local function wait_for(message, condition)
  assert.ok(vim.wait(TIMEOUT, condition, 20), 'timed out: ' .. message)
end

--- Opens a file of a project in this Neovim, with `nvl lsp` attached.
--- @param files table<string, string>
--- @param path string
--- @return integer buf
--- @return string project
local function open(files, path)
  --- @type string
  local project = assert(vim.uv.fs_realpath(h.fixture(files)))
  vim.cmd.edit(vim.fn.fnameescape(project .. '/' .. path))
  local buf = vim.api.nvim_get_current_buf()
  local id = vim.lsp.start({
    name = 'nvl',
    cmd = { vim.v.progpath, '--clean', '-l', vim.fn.fnamemodify('lua/nvelope.lua', ':p'), 'lsp' },
    root_dir = project,
  }, { bufnr = buf, reuse_client = function() return false end })
  local client = assert(vim.lsp.get_client_by_id(assert(id)))
  wait_for('the server to start', function() return client.initialized == true end)
  return buf, project
end

--- @param buf integer
--- @param text string
local function set_text(buf, text)
  vim.api.nvim_buf_set_lines(buf, 0, -1, false, vim.split(text, '\n'))
end

after_each(function()
  for _, client in ipairs(vim.lsp.get_clients()) do
    -- Neovim 0.10 types `stop` without the client.
    local stop = client.stop --[[@as unknown]]
    --- @cast stop fun(client: vim.lsp.Client)
    stop(client)
  end
  wait_for('the server to stop', function() return #vim.lsp.get_clients() == 0 end)
  vim.cmd 'silent! %bwipeout!'
  h.remove_created()
end)

--- Each diagnostic as `<first column>-<end column> <severity> <code>`, from 0.
--- @param buf integer
--- @return string[]
local function shown(buf)
  return vim.tbl_map(
    function(d)
      return ('%s:%s-%s:%s %s %s'):format(
        d.lnum,
        d.col,
        d.end_lnum,
        d.end_col,
        vim.diagnostic.severity[d.severity],
        d.code
      )
    end,
    vim.diagnostic.get(buf)
  )
end

describe('nvl lsp: diagnostics', function()
  it('shows the findings of a file when it opens, and again when it is saved', function()
    local buf = open(
      { ['lua/demo/init.lua'] = "local unused = 1\nprint('é𝄞', missing)\n" },
      'lua/demo/init.lua'
    )
    wait_for('the first findings', function() return #shown(buf) > 0 end)
    assert.deep_equal(
      shown(buf),
      { '0:6-0:12 WARN unused-local', '1:16-1:23 ERROR undefined-global' }
    )

    set_text(buf, 'print(missing)')
    vim.cmd 'silent write'
    wait_for('the findings of the saved text', function() return #shown(buf) == 1 end)
    assert.deep_equal(shown(buf), { '0:6-0:13 ERROR undefined-global' })

    set_text(buf, 'print(1)')
    vim.cmd 'silent write'
    wait_for('the findings to go away', function() return #shown(buf) == 0 end)
  end)
end)

--- What hover says about the first `|` in the source line that holds it.
--- @param buf integer
--- @param marked string such as `print(na|me)`, a line of the buffer with a cursor
--- @return string? text nil when hover says nothing
local function hover(buf, marked)
  local before = assert(marked:match '^(.-)|')
  local line = marked:gsub('|', '', 1)
  --- @type integer
  local row = assert(vim.fn.index(vim.api.nvim_buf_get_lines(buf, 0, -1, false), line))
  assert.ok(row >= 0, 'no line ' .. line)
  local character = vim.fn.strutf16len(before)
  local params = {
    textDocument = { uri = vim.uri_from_bufnr(buf) },
    position = { line = row, character = character },
  }
  local answers = vim.lsp.buf_request_sync(buf, 'textDocument/hover', params, TIMEOUT)
  local answer = assert(answers and select(2, next(answers)), 'no answer')
  assert.equal(answer.error, nil)
  return answer.result and answer.result.contents.value
end

--- @param text string
--- @return string
local function code(text) return '```lua\n' .. text .. '\n```' end

local DEMO = [==[
local M = {}

--- @class demo.Box
--- @field name? string
--- @field size integer
--- @field words string[]

--- Reads a box.
---
---     M.read(box)
--- @param box demo.Box
function M.read(box)
  local size = box.size
  if box.name then print('é𝄞', box.name) end
  for _, word in ipairs(box.words) do print(word) end
  return size, 'x'
end

local function wait() coroutine.yield() end
M.stop = { force = true, wait = wait }
print(('x'):rep(2), M.read)
return M
]==]

describe('nvl lsp: hover', function()
  it('shows the type of each name', function()
    local buf = open({ ['lua/demo/init.lua'] = DEMO }, 'lua/demo/init.lua')
    assert.equal(hover(buf, '  local si|ze = box.size'), code 'size: integer')
    assert.equal(hover(buf, '  local size = box.siz|e'), code 'size: integer')
    assert.equal(
      hover(buf, '  local size = b|ox.size'),
      code 'box: demo.Box {\n  name?: string,\n  size: integer,\n  words: string[],\n}'
    )
    assert.equal(
      hover(buf, "  if box.na|me then print('é𝄞', box.name) end"),
      code 'name: string?'
    )
    assert.equal(
      hover(buf, "  if box.name then print('é𝄞', box.na|me) end"),
      code 'name: string'
    )
    assert.equal(
      hover(buf, '  for _, wo|rd in ipairs(box.words) do print(word) end'),
      code 'word: string'
    )
    assert.equal(hover(buf, 'M.stop = { fo|rce = true, wait = wait }'), code 'force: true')
    assert.equal(
      hover(buf, 'local function wa|it() coroutine.yield() end'),
      code 'wait: async fun()'
    )
    assert.equal(hover(buf, "  return size, |'x'"), nil)
  end)

  it('shows what a function returns, and the text above it', function()
    local buf = open({ ['lua/demo/init.lua'] = DEMO }, 'lua/demo/init.lua')
    local wanted = code "read: fun(box: demo.Box): integer, 'x'"
      .. '\n\nReads a box.\n\n    M.read(box)'
    assert.equal(hover(buf, 'function M.re|ad(box)'), wanted)
    assert.equal(hover(buf, "print(('x'):rep(2), M.re|ad)"), wanted)
    assert.contains(assert(hover(buf, "print(('x'):re|p(2), M.read)")), 'rep: fun(')
  end)

  it('reads the unsaved text, also when it does not parse', function()
    local buf = open({
      ['lua/demo/init.lua'] = "return require 'demo.other'\n",
      ['lua/demo/other.lua'] = 'return { count = 1 }\n',
    }, 'lua/demo/init.lua')
    set_text(
      buf,
      "local other = require 'demo.other'\nlocal n = other.count\nlocal broken = other.\n"
    )
    assert.equal(hover(buf, 'local |n = other.count'), code 'n: integer')
    set_text(buf, "local n = 'text'\nprint(n)")
    assert.equal(hover(buf, 'print(|n)'), code "n: 'text'")
  end)

  it('follows a change to another file once that file is saved', function()
    local buf, project = open({
      ['lua/demo/init.lua'] = "local other = require 'demo.other'\nprint(other.count + 1)\n",
      ['lua/demo/other.lua'] = 'return { count = 1 }\n',
    }, 'lua/demo/init.lua')
    assert.equal(hover(buf, 'print(other.cou|nt + 1)'), code 'count: integer')
    assert.deep_equal(shown(buf), {})
    vim.cmd.edit(vim.fn.fnameescape(project .. '/lua/demo/other.lua'))
    local other = vim.api.nvim_get_current_buf()
    vim.lsp.buf_attach_client(other, assert(vim.lsp.get_clients()[1]).id)
    set_text(other, 'return { count = true }')
    vim.cmd 'silent write'
    assert.equal(hover(buf, 'print(other.cou|nt + 1)'), code 'count: boolean')
    wait_for('the finding in the other file', function() return #shown(buf) == 1 end)
  end)

  it('answers about a file soon after an edit of another file', function()
    local buf, project = open({
      ['lua/demo/init.lua'] = 'local n = 1\nprint(n)\n',
      ['lua/demo/other.lua'] = 'return 1\n',
    }, 'lua/demo/init.lua')
    vim.cmd.edit(vim.fn.fnameescape(project .. '/lua/demo/other.lua'))
    local other = vim.api.nvim_get_current_buf()
    vim.lsp.buf_attach_client(other, assert(vim.lsp.get_clients()[1]).id)
    -- The server reads the other file half a second after this, while it still
    -- works on the answer.
    vim.wait(400)
    assert.equal(hover(buf, 'local |n = 1'), code 'n: 1')
  end)
end)
