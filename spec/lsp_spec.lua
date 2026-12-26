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

  it('shows a function whose calls the check reads in its own way', function()
    local lines = {
      '|assert(x)',
      '|pcall(print)',
      '|setmetatable({}, {})',
      "|require 'demo.other'",
      'for _ in |ipairs {} do end',
      'print(|select(1, 2))',
    }
    local source = 'local x = 1\n' .. table.concat(lines, '\n'):gsub('|', '')
    local buf = open({
      ['lua/demo/init.lua'] = source,
      ['lua/demo/other.lua'] = 'return 1\n',
    }, 'lua/demo/init.lua')
    for _, line in ipairs(lines) do
      assert.contains(hover(buf, line) or 'nothing', assert(line:match '|(%a+)') .. ': fun(', line)
    end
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

  it('answers everything in one process', function()
    local buf = open({ ['lua/demo/init.lua'] = 'local n = 1\nprint(m)\n' }, 'lua/demo/init.lua')
    wait_for('the findings', function() return #shown(buf) > 0 end)
    assert.equal(hover(buf, 'local |n = 1'), code 'n: 1')
    local servers = vim.api.nvim_get_proc_children(vim.fn.getpid()) --[[@as integer[] ]]
    assert.equal(#servers, 1)
    assert.deep_equal(vim.api.nvim_get_proc_children(assert(servers[1])), {})
  end)

  it('answers about a file soon after an edit of another file', function()
    local buf, project = open({
      ['lua/demo/init.lua'] = 'local n = 1\nprint(n)\n',
      ['lua/demo/other.lua'] = 'return 1\n',
    }, 'lua/demo/init.lua')
    vim.cmd.edit(vim.fn.fnameescape(project .. '/lua/demo/other.lua'))
    local other = vim.api.nvim_get_current_buf()
    vim.lsp.buf_attach_client(other, assert(vim.lsp.get_clients()[1]).id)
    -- The server reads the other file about when it has to answer.
    vim.wait(200)
    assert.equal(hover(buf, 'local |n = 1'), code 'n: 1')
  end)
end)

--- What the server offers at the `|` in the text of a buffer.
--- @param buf integer
--- @param marked string
--- @return table<string, lsp.CompletionItem> by label
local function completions(buf, marked)
  local before = assert(marked:match '^(.-)|')
  set_text(buf, (marked:gsub('|', '', 1)))
  local lines = vim.split(before, '\n')
  local params = {
    textDocument = { uri = vim.uri_from_bufnr(buf) },
    position = { line = #lines - 1, character = vim.fn.strutf16len(assert(lines[#lines])) },
  }
  local answers = vim.lsp.buf_request_sync(buf, 'textDocument/completion', params, TIMEOUT)
  local answer = assert(answers and select(2, next(answers)), 'no answer')
  assert.equal(answer.error, nil)
  local out = {} --- @type table<string, lsp.CompletionItem>
  local items = (answer.result or {}) --[[@as lsp.CompletionItem[] ]]
  for _, item in ipairs(items) do
    out[item.label] = item
  end
  return out
end

--- @param buf integer
--- @param marked string
--- @return string labels
local function labels(buf, marked)
  local names = vim.tbl_keys(completions(buf, marked))
  table.sort(names)
  return table.concat(names, ' ')
end

describe('nvl lsp: completion', function()
  it('offers the fields of what is before the cursor, in code that is not complete', function()
    local buf = open({ ['lua/demo/init.lua'] = 'return 1\n' }, 'lua/demo/init.lua')
    for _, line in ipairs {
      'foo.|',
      'foo.a|',
      'local x = foo.|',
      'print(foo.|',
      'print(foo.|)',
      'if foo.| then end',
      'if c then foo.|',
      'if foo.|',
      'foo.|\n  local y = 2',
      'foo.|\n  y = 2',
      'foo.|\n  print(1)',
      'local t = { x = foo.|\n  y = 2 }',
      'on(function() foo.|',
      'foo.| = 3',
      'local s = "𝄞" .. foo.|',
      '(foo).|',
      'get().|',
      'list[1].|',
      'maybe.|',
      'maybe?.|',
      'if maybe then print(maybe.|) end',
    } do
      local text = table.concat({
        'local foo = { a = 1, sub = { b = 2 } }',
        'local list = { foo }',
        'local function get() return foo end',
        '--- @param c boolean',
        '--- @param maybe { a: integer, sub: table }?',
        '--- @param on fun(run: fun())',
        'local function f(c, maybe, on)',
        '  ' .. line,
        '  return c',
        'end',
        'return f',
      }, '\n')
      assert.equal(labels(buf, text), 'a sub', line)
    end
    assert.equal(labels(buf, 'local foo = { sub = { b = 2 } }\nfoo.sub.|'), 'b')
    assert.equal(completions(buf, 'local foo = { sub = 1 }\nprint(foo .. |').sub, nil)
    assert.equal(labels(buf, 'local foo = 1.|'), '')
    assert.equal(labels(buf, "local s = 'foo.|'"), '')
    assert.equal(labels(buf, 'local foo = { a = 1 }\n-- foo.|'), '')
  end)

  it('offers names after the last statement of a block, which leaves its result alone', function()
    local buf = open({ ['lua/demo/init.lua'] = 'return 1\n' }, 'lua/demo/init.lua')
    local foo = 'local foo = { a = 1, sub = 2 }\n'
    assert.equal(labels(buf, foo .. 'return foo\nfoo.|'), 'a sub')
    assert.equal(labels(buf, foo .. 'return foo\n\nlocal x = foo.|\n'), 'a sub')
    local inside = foo
      .. 'local function f()\n  return 1\n  foo.|\nend\nlocal function g() return foo end\nreturn f, g'
    assert.equal(labels(buf, inside), 'a sub')
    assert.equal(hover(buf, 'local function |f()'), code 'f: fun(): 1')
    assert.equal(
      hover(buf, 'local function |g() return foo end'),
      code 'g: fun(): { a: integer, sub: integer }'
    )
  end)

  it('offers only what can be called with the value after a colon', function()
    local buf = open({ ['lua/demo/init.lua'] = 'return 1\n' }, 'lua/demo/init.lua')
    local class = table.concat({
      '--- @class demo.Animal',
      '--- @field name string',
      'local Animal = {}',
      'Animal.__index = Animal',
      'function Animal:speak() return self.name end',
      '--- @param name string',
      '--- @return demo.Animal',
      'function Animal.new(name) return setmetatable({ name = name }, Animal) end',
      '--- @class demo.Dog: demo.Animal',
      'local Dog = {}',
      'function Dog:fetch() return 1 end',
      '--- @param dog demo.Dog',
      'local function f(dog)',
      '  dog%s',
      '  print(1)',
      'end',
      'return f',
    }, '\n')
    assert.equal(labels(buf, class:format ':|'), 'fetch speak')
    assert.equal(labels(buf, class:format ':sp|'), 'fetch speak')
    assert.equal(labels(buf, class:format '.|'), '__index fetch name new speak')
    local text = completions(buf, "local s = 'x'\ns:|")
    assert.equal(assert(text.upper).kind, assert(vim.lsp.protocol.CompletionItemKind).Method)
    assert.equal(text.char, nil)
    assert.equal(text.format ~= nil, true)
  end)

  it('offers what modules and the parts of Neovim hold', function()
    local buf = open({
      ['lua/demo/init.lua'] = 'return 1\n',
      ['lua/demo/other.lua'] = "local M = { count = 1, ['a b'] = 2, ['end'] = 3 }\n"
        .. '--- Runs it.\nfunction M.run() end\nreturn M\n',
    }, 'lua/demo/init.lua')
    local other = completions(buf, "local other = require 'demo.other'\nother.|")
    assert.deep_equal(vim.tbl_count(other), 2)
    assert.equal(assert(other.count).detail, 'integer')
    assert.equal(assert(other.run).detail, 'fun()')
    local api = completions(buf, 'vim.api.|')
    assert.equal(
      assert(api.nvim_get_current_buf).kind,
      assert(vim.lsp.protocol.CompletionItemKind).Function
    )
    local parts = completions(buf, 'vim.|')
    assert.ok(parts.api and parts.fn and parts.split and parts.uv, 'some parts are missing')
    assert.ok(completions(buf, 'string.|').format)
  end)

  it('offers the variables in scope and the globals', function()
    local buf = open({ ['lua/demo/init.lua'] = 'return 1\n' }, 'lua/demo/init.lua')
    --- @param line string
    --- @return table<string, lsp.CompletionItem>
    local function at(line)
      return completions(
        buf,
        table.concat({
          'local before = { a = 1 }',
          'local function helper() return 1 end',
          'local Class = {}',
          'do local hidden = 1; print(hidden) end',
          'function Class:method(param)',
          '  for index = 1, 3 do',
          '    ' .. line,
          '  end',
          '  local later = 1',
          '  return later',
          'end',
          'local last = 1',
          'return { helper, last }',
        }, '\n')
      )
    end
    for _, line in ipairs {
      'be|',
      'b|\n    print(1)',
      'local x = be|',
      'print(be|',
      'print(1, be|)',
      'if be|',
      'if be| then end',
      'local t = { be| }',
      'local t = { be|',
      'be| = 1',
      'return be|',
      'return 1\n    be|',
      'print(|)',
      'local x = |',
      '|',
    } do
      local found = at(line)
      for _, name in ipairs {
        'before',
        'helper',
        'Class',
        'self',
        'param',
        'index',
        'assert',
        'debug',
        'vim',
        'print',
      } do
        assert.ok(found[name], ('%s: no %s'):format(line, name))
      end
      for _, name in ipairs { 'hidden', 'later', 'last', 'x', 'be', '_' } do
        assert.equal(found[name], nil, ('%s: %s'):format(line, name))
      end
    end
    local found = at 'be|'
    assert.equal(assert(found.helper).detail, 'fun(): 1')
    assert.equal(assert(found.index).detail, 'integer')
    assert.equal(assert(found.helper).kind, assert(vim.lsp.protocol.CompletionItemKind).Function)
    local first, second = assert(found.before).sortText, assert(found.assert).sortText
    assert.ok(assert(first) < assert(second), 'globals come first')
    for _, line in ipairs {
      '-- be|',
      "print('be|')",
      'local be|',
      'local function be|() end',
      'local t = { be| = 1 }',
      'goto be|',
      'print(12|)',
      'end|',
    } do
      assert.deep_equal(at(line), {}, line)
    end
  end)

  it('leaves the project as it is', function()
    local buf = open({ ['lua/demo/init.lua'] = 'return 1\n' }, 'lua/demo/init.lua')
    local text = 'local foo = { a = 1 }\nfoo.|\ny = 2'
    assert.equal(labels(buf, text), 'a')
    assert.equal(hover(buf, '|y = 2'), code 'y: 2')
  end)
end)

--- What the server says about the call around the `|` in the text of a buffer.
--- @param buf integer
--- @param marked string
--- @return string? shown the signature, with `<` and `>` around the current parameter
--- @return lsp.SignatureHelp?
local function signature(buf, marked)
  local before = assert(marked:match '^(.-)|')
  set_text(buf, (marked:gsub('|', '', 1)))
  local lines = vim.split(before, '\n')
  local params = {
    textDocument = { uri = vim.uri_from_bufnr(buf) },
    position = { line = #lines - 1, character = vim.fn.strutf16len(assert(lines[#lines])) },
  }
  local answers = vim.lsp.buf_request_sync(buf, 'textDocument/signatureHelp', params, TIMEOUT)
  local answer = assert(answers and select(2, next(answers)), 'no answer')
  assert.equal(answer.error, nil)
  local help = answer.result --[[@as lsp.SignatureHelp?]]
  if not help then return nil end
  local shown_one = assert(help.signatures[assert(help.activeSignature) + 1])
  local label = shown_one.label
  local active = help.activeParameter --[[@as integer]]
  local parameter = (shown_one.parameters or {})[active + 1]
  if not parameter then return label, help end
  local range = parameter.label --[[@as [integer, integer] ]]
  local start, stop = range[1], range[2]
  local marked_label = label:sub(1, start) .. '<' .. label:sub(start + 1, stop) .. '>'
  return marked_label .. label:sub(stop + 1), help
end

describe('nvl lsp: signature help', function()
  it('shows the call around the cursor and the argument that it is at', function()
    local buf = open({ ['lua/demo/init.lua'] = 'return 1\n' }, 'lua/demo/init.lua')
    local code_before = table.concat({
      '--- Adds things.',
      '--- @param a integer',
      '--- @param b? string',
      '--- @return boolean',
      'local function add(a, b) return a == b end',
      'local t = { add = add, list = { add } }',
      'local function get() return add end',
      '',
    }, '\n')
    local first = 'add(<a: integer>, b?: string): boolean'
    local second = 'add(a: integer, <b?: string>): boolean'
    for _, case in ipairs {
      { 'add(|', first },
      { 'add(|)', first },
      { 'add(1|)', first },
      { 'add(1,|', second },
      { 'add(1, |', second },
      { 'add(1, |)', second },
      { 'add(1, "é, 𝄞, |")', second },
      { 'add((1), { 1, 2, |', second },
      { 'add(|, 2)', first },
      { 'add(1, 2, |)', 'add(a: integer, b?: string): boolean' },
      { 'local x = add(1, |\nlocal y = 2', second },
      { 'if add(1, | then end', second },
      { 'print(1, add(|', first },
      { 'add(tostring(1), |', second },
      { 't.add(1, |', second },
      { 'add(1, function() add(| end)', first },
      { 'return 1\nadd(|', first },
    } do
      assert.equal(signature(buf, code_before .. case[1]), case[2], case[1])
    end
    local _, help = signature(buf, code_before .. 'add(|')
    local shown_one = assert(assert(help).signatures[1])
    assert.deep_equal(shown_one.documentation, { kind = 'markdown', value = 'Adds things.' })
    for _, line in ipairs {
      'add|',
      'add|(1)',
      'add(1)|',
      '-- add(|',
      'print "|"',
      'add(1, function() |  end)',
      'local n = 1; n(|',
      'local function f(|) end',
      '(1 + |)',
    } do
      assert.equal(signature(buf, code_before .. line), nil, line)
    end
    assert.equal(
      signature(buf, code_before .. 't.list[1](|'),
      'fun(<a: integer>, b?: string): boolean'
    )
    assert.equal(signature(buf, code_before .. 'get()(|'), 'fun(<a: integer>, b?: string): boolean')
  end)

  it('shows functions of Lua, methods, and each overload', function()
    local buf = open({ ['lua/demo/init.lua'] = 'return 1\n' }, 'lua/demo/init.lua')
    assert.equal(signature(buf, 'assert(|'), 'assert(<value: T>, message?: any, ...): T')
    assert.equal(signature(buf, 'assert(1, 2, 3, |'), 'assert(value: T, message?: any, <...>): T')
    assert.equal(
      signature(buf, "local s = 'x'\ns:rep(|"),
      'rep(s: number|string, <count: integer>, separator?: string): string'
    )
    local overloaded = table.concat({
      '--- @overload fun(a: string, b: integer): string',
      '--- @param a integer',
      '--- @return integer',
      'local function f(a) return a end',
      '--- @class demo.Callable',
      '--- @overload fun(x: integer): string',
      '--- @param c demo.Callable',
      'local function g(c)',
      '  %s',
      'end',
      'return f, g',
    }, '\n')
    local text, help = signature(buf, overloaded:format 'f(|')
    assert.equal(text, 'f(<a: integer>): integer')
    assert.equal(#assert(help).signatures, 2)
    assert.equal(signature(buf, overloaded:format 'f(1, |'), 'f(a: string, <b: integer>): string')
    assert.equal(signature(buf, overloaded:format 'c(|'), 'c(<x: integer>): string')
  end)
end)

--- Where the name at the first `|` in a line of a buffer is defined, each place as
--- `<path> <text from there on>`. The path is only the file's name outside the project.
--- @param buf integer
--- @param project string
--- @param marked string
--- @return string[]
local function definitions(buf, project, marked)
  local before = assert(marked:match '^(.-)|')
  local line = marked:gsub('|', '', 1)
  --- @type integer
  local row = assert(vim.fn.index(vim.api.nvim_buf_get_lines(buf, 0, -1, false), line))
  assert.ok(row >= 0, 'no line ' .. line)
  local params = {
    textDocument = { uri = vim.uri_from_bufnr(buf) },
    position = { line = row, character = vim.fn.strutf16len(before) },
  }
  local answers = vim.lsp.buf_request_sync(buf, 'textDocument/definition', params, TIMEOUT)
  local answer = assert(answers and select(2, next(answers)), 'no answer')
  assert.equal(answer.error, nil)
  local out = {} --- @type string[]
  local locations = (answer.result or {}) --[[@as lsp.Location[] ]]
  for i, location in ipairs(locations) do
    local path = vim.uri_to_fname(location.uri) --- @type string
    local start = location.range.start
    --- @type string
    local text = assert(vim.fn.readfile(path)[start.line + 1], 'no such line in ' .. path)
    local byte = vim.fn.byteidx(text, start.character, true)
    local shown_path = vim.startswith(path, project .. '/') and path:sub(#project + 2)
      or vim.fs.basename(path):gsub('%.gen%.lua$', '.lua')
    out[i] = shown_path .. ' ' .. text:sub(byte + 1)
  end
  return out
end

describe('nvl lsp: definition', function()
  it('finds where variables, fields, modules, and globals are defined', function()
    local main = table.concat({
      "local other = require 'demo.other'",
      'local settings = { size = 1, nested = { deep = 2 } }',
      'settings.later = 3',
      'local function helper(argument) return argument end',
      'print(helper(settings.size), settings.later, settings.nested.deep)',
      'print(other.run(), other.count, other.made)',
      '--- @param box demo.Box',
      'local function use(box) return box.width, box:grow(), box.name end',
      "assert(use, 'é𝄞' .. settings.size)",
      "print(vim.split('a', 'b'), ('x'):rep(2), vim.api.nvim_get_current_buf())",
      'print(missing, helper.nothing)',
      'local wide = { width = 1 } --- @type demo.Box',
      'return helper',
    }, '\n') .. '\n'
    local buf, project = open({
      ['lua/demo/init.lua'] = main,
      ['lua/demo/other.lua'] = table.concat({
        'local M = { count = 1 }',
        'function M.run() end',
        'M.made = {}',
        'return M',
        '',
      }, '\n'),
      ['lua/demo/box.lua'] = table.concat({
        '--- @class demo.Base',
        '--- @field name string',
        '',
        '--- @class demo.Box: demo.Base',
        '--- @field width integer',
        'local Box = {}',
        'function Box:grow() return self.width end',
        'return Box',
        '',
      }, '\n'),
    }, 'lua/demo/init.lua')
    for _, case in ipairs {
      {
        'local settings = { si|ze = 1, nested = { deep = 2 } }',
        'lua/demo/init.lua size = 1, nested = { deep = 2 } }',
      },
      { 'local wide = { wi|dth = 1 } --- @type demo.Box', 'lua/demo/box.lua width integer' },
      {
        'print(hel|per(settings.size), settings.later, settings.nested.deep)',
        'lua/demo/init.lua helper(argument) return argument end',
      },
      {
        'local function helper(argument) return argu|ment end',
        'lua/demo/init.lua argument) return argument end',
      },
      {
        'print(helper(settings.si|ze), settings.later, settings.nested.deep)',
        'lua/demo/init.lua size = 1, nested = { deep = 2 } }',
      },
      {
        "assert(use, 'é𝄞' .. settings.|size)",
        'lua/demo/init.lua size = 1, nested = { deep = 2 } }',
      },
      {
        'print(helper(settings.size), settings.la|ter, settings.nested.deep)',
        'lua/demo/init.lua later = 3',
      },
      {
        'print(helper(settings.size), settings.later, settings.nested.de|ep)',
        'lua/demo/init.lua deep = 2 } }',
      },
      { "local other = require 'demo|.other'", 'lua/demo/other.lua local M = { count = 1 }' },
      { 'print(other.r|un(), other.count, other.made)', 'lua/demo/other.lua run() end' },
      { 'print(other.run(), other.co|unt, other.made)', 'lua/demo/other.lua count = 1 }' },
      { 'print(other.run(), other.count, other.ma|de)', 'lua/demo/other.lua made = {}' },
      {
        'local function use(box) return box.wi|dth, box:grow(), box.name end',
        'lua/demo/box.lua width integer',
      },
      {
        'local function use(box) return box.width, box:gr|ow(), box.name end',
        'lua/demo/box.lua grow() return self.width end',
      },
      {
        'local function use(box) return box.width, box:grow(), box.na|me end',
        'lua/demo/box.lua name string',
      },
      { '--- @param box demo.B|ox', 'lua/demo/box.lua demo.Box: demo.Base' },
      { "ass|ert(use, 'é𝄞' .. settings.size)", 'std.lua assert(value, message, ...) end' },
      {
        "print(vim.sp|lit('a', 'b'), ('x'):rep(2), vim.api.nvim_get_current_buf())",
        'shared.lua split(s, sep, opts)',
      },
      {
        "print(vim.split('a', 'b'), ('x'):re|p(2), vim.api.nvim_get_current_buf())",
        'std.lua rep(s, count, separator) end',
      },
      {
        "print(vim.split('a', 'b'), ('x'):rep(2), vim.api.nvim_get_curr|ent_buf())",
        'api.lua nvim_get_current_buf() end',
      },
    } do
      assert.deep_equal(definitions(buf, project, case[1]), { case[2] }, case[1])
    end
    for _, line in ipairs {
      'print(mis|sing, helper.nothing)',
      'print(missing, helper.not|hing)',
      're|turn helper',
    } do
      assert.deep_equal(definitions(buf, project, line), {}, line)
    end
  end)

  it('follows a definition that moves', function()
    local box = table.concat({
      '--- @class demo.Box',
      '--- @field width integer',
      'local Box = {}',
      'function Box:grow() return self.width end',
      'local M = { count = 1 }',
      'function M.run() end',
      '--- @return demo.Box',
      'function M.make() return Box end',
      'return M',
    }, '\n')
    local buf, project = open({
      ['lua/demo/init.lua'] = table.concat({
        "local other = require 'demo.box'",
        'local box = other.make()',
        'return { box.width, box:grow(), other.count, other.run() }',
        '',
      }, '\n'),
      ['lua/demo/box.lua'] = box .. '\n',
    }, 'lua/demo/init.lua')
    local function expect_all()
      for marked, want in pairs {
        ['return { box.wi|dth, box:grow(), other.count, other.run() }'] = 'width integer',
        ['return { box.width, box:gr|ow(), other.count, other.run() }'] = 'grow() return self.width end',
        ['return { box.width, box:grow(), other.co|unt, other.run() }'] = 'count = 1 }',
        ['return { box.width, box:grow(), other.count, other.r|un() }'] = 'run() end',
      } do
        assert.deep_equal(
          definitions(buf, project, marked),
          { 'lua/demo/box.lua ' .. want },
          marked
        )
      end
    end
    expect_all()
    vim.cmd.edit(vim.fn.fnameescape(project .. '/lua/demo/box.lua'))
    local other = vim.api.nvim_get_current_buf()
    vim.lsp.buf_attach_client(other, assert(vim.lsp.get_clients()[1]).id)
    set_text(other, '\n\n-- moved\n' .. box)
    vim.cmd 'silent write'
    expect_all()
  end)
end)

--- The lines of a buffer that have a highlight for the name at the first `|`, with
--- `<name>` around each place that reads it and `[name]` around each that writes it.
--- @param buf integer
--- @param marked string
--- @return string[]
local function highlights(buf, marked)
  local before = assert(marked:match '^(.-)|')
  local lines = vim.api.nvim_buf_get_lines(buf, 0, -1, false)
  --- @type integer
  local row = assert(vim.fn.index(lines, (marked:gsub('|', '', 1))))
  assert.ok(row >= 0, 'no line ' .. marked)
  local params = {
    textDocument = { uri = vim.uri_from_bufnr(buf) },
    position = { line = row, character = vim.fn.strutf16len(before) },
  }
  local answers = vim.lsp.buf_request_sync(buf, 'textDocument/documentHighlight', params, TIMEOUT)
  local answer = assert(answers and select(2, next(answers)), 'no answer')
  assert.equal(answer.error, nil)
  local found = (answer.result or {}) --[[@as lsp.DocumentHighlight[] ]]
  local changed = {} --- @type table<integer, true>
  for i = #found, 1, -1 do
    local one = assert(found[i])
    local first, last = one.range.start, one.range['end']
    local text = assert(lines[first.line + 1])
    local start = vim.fn.byteidx(text, first.character, true)
    local stop = vim.fn.byteidx(text, last.character, true)
    local marks = one.kind == assert(vim.lsp.protocol.DocumentHighlightKind).Write and '[]' or '<>'
    lines[first.line + 1] = text:sub(1, start)
      .. marks:sub(1, 1)
      .. text:sub(start + 1, stop)
      .. marks:sub(2)
      .. text:sub(stop + 1)
    changed[first.line + 1] = true
  end
  local out = {} --- @type string[]
  for i, line in ipairs(lines) do
    if changed[i] then out[#out + 1] = line end
  end
  return out
end

describe('nvl lsp: highlight', function()
  it('marks each use of a variable, and not another variable with its name', function()
    local buf = open({
      ['lua/demo/init.lua'] = table.concat({
        'local size = 1',
        "print('é𝄞', size, { size = 2 }.size)",
        'size = size + 1',
        'local function grow(size) return size * 2 end',
        'made = size',
        'print(made, grow(3))',
        'return grow',
        '',
      }, '\n'),
    }, 'lua/demo/init.lua')
    local outer = {
      'local [size] = 1',
      "print('é𝄞', <size>, { size = 2 }.size)",
      '[size] = <size> + 1',
      'made = <size>',
    }
    assert.deep_equal(highlights(buf, 'local si|ze = 1'), outer)
    assert.deep_equal(highlights(buf, 'made = |size'), outer)
    assert.deep_equal(
      highlights(buf, 'local function grow(size) return si|ze * 2 end'),
      { 'local function grow([size]) return <size> * 2 end' }
    )
    assert.deep_equal(
      highlights(buf, 'print(ma|de, grow(3))'),
      { '[made] = size', 'print(<made>, grow(3))' }
    )
    assert.deep_equal(highlights(buf, 'return gr|ow'), {
      'local function [grow](size) return size * 2 end',
      'print(made, <grow>(3))',
      'return <grow>',
    })
    assert.deep_equal(highlights(buf, 'ret|urn grow'), {})
  end)

  it('marks each use of a field, and not a field of another table', function()
    local buf = open({
      ['lua/demo/init.lua'] = table.concat({
        '--- @class demo.Box',
        '--- @field width integer',
        'local Box = {}',
        'function Box:grow() self.width = self.width + 1 end',
        '--- @return demo.Box',
        'local function make() return { width = 1, grow = Box.grow } end',
        'local a, b = { width = 1 }, { width = 2 }',
        'a.width = b.width',
        'local box = make()',
        'box:grow()',
        'print(make().width, box.width, a.width)',
        'make().width = 3',
        '--- @class demo.Count',
        'local Count = { total = 0 }',
        'function Count:add() self.total = self.total + 1 end',
        '--- @param one { x: integer, y: integer }',
        '--- @param two { x: string }',
        '--- @param other any',
        'local function inline(one, two, other) return one.x, one.x, two.x, other.x end',
        'print(inline)',
        "print(string.rep('a', 2), ('b'):rep(3))",
        'return Box',
        '',
      }, '\n'),
    }, 'lua/demo/init.lua')
    local of_box = {
      'function Box:grow() self.[width] = self.<width> + 1 end',
      'local function make() return { [width] = 1, grow = Box.grow } end',
      'print(make().<width>, box.<width>, a.width)',
      'make().[width] = 3',
    }
    assert.deep_equal(highlights(buf, 'print(make().width, box.wi|dth, a.width)'), of_box)
    assert.deep_equal(
      highlights(buf, 'local function make() return { wi|dth = 1, grow = Box.grow } end'),
      of_box
    )
    assert.deep_equal(highlights(buf, 'a.wi|dth = b.width'), {
      'local a, b = { [width] = 1 }, { width = 2 }',
      'a.[width] = b.width',
      'print(make().width, box.width, a.<width>)',
    })
    assert.deep_equal(highlights(buf, 'box:gr|ow()'), {
      'function Box:[grow]() self.width = self.width + 1 end',
      'local function make() return { width = 1, [grow] = Box.<grow> } end',
      'box:<grow>()',
    })
    local inline = 'local function inline(one, two, other) return one.x, one.x, two.x, other.x end'
    assert.deep_equal(
      highlights(buf, (inline:gsub('one%.x', 'one.|x', 1))),
      { (inline:gsub('one%.x', 'one.<x>')) }
    )
    assert.deep_equal(highlights(buf, (inline:gsub('other%.x', 'other.|x'))), {})
    assert.deep_equal(highlights(buf, 'local Count = { to|tal = 0 }'), {
      'local Count = { [total] = 0 }',
      'function Count:add() self.[total] = self.<total> + 1 end',
    })
    assert.deep_equal(
      highlights(buf, "print(string.re|p('a', 2), ('b'):rep(3))"),
      { "print(string.<rep>('a', 2), ('b'):<rep>(3))" }
    )
  end)
end)
