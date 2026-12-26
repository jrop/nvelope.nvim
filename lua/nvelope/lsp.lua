--- `nvl lsp`: a language server on stdin and stdout. It keeps the text of the open
--- files, and one `Program` that answers every question about them. A check of the
--- whole project goes file by file, and the server reads its messages in between.
local check = require 'nvelope.check'
local complete = require 'nvelope.check.complete'
local definition = require 'nvelope.check.definition'
local files = require 'nvelope.files'
local globals = require 'nvelope.check.globals'
local highlight = require 'nvelope.check.highlight'
local hover = require 'nvelope.check.hover'
local nvim = require 'nvelope.nvim'
local signature = require 'nvelope.check.signature'
local types = require 'nvelope.checks'

--- A request when it has an `id`, else a notification.
--- @class nvelope.lsp.Message
--- @field id? string|integer
--- @field method? string
--- @field params? unknown

--- @class nvelope.lsp.Folder
--- @field uri string

--- @class nvelope.lsp.InitializeParams
--- @field rootUri? string
--- @field workspaceFolders? nvelope.lsp.Folder[]

--- @class nvelope.lsp.Document
--- @field uri string
--- @field text? string

--- @class nvelope.lsp.DocumentParams
--- @field textDocument nvelope.lsp.Document
--- @field position? nvelope.lsp.Position
--- @field contentChanges? { text: string }[] each with the whole text

--- @class nvelope.lsp.Position
--- @field line integer from 0
--- @field character integer from 0, in UTF-16 units

--- @class nvelope.lsp.Diagnostic
--- @field range { start: nvelope.lsp.Position, end: nvelope.lsp.Position }
--- @field severity integer
--- @field code string
--- @field source string
--- @field message string

--- How long nobody has to type before the server reads the new text.
local PAUSE_MS = 200

local METHOD_NOT_FOUND, REQUEST_FAILED = -32601, -32803
local ERROR, WARNING = 1, 2

--- The numbers of LSP's `CompletionItemKind`.
local ITEM_KINDS = { method = 2, ['function'] = 3, field = 5, variable = 6, module = 9 }

--- @class nvelope.lsp.Server
--- @field root string
--- @field buffers table<string, string> the text of each open file, by its path below the root
--- @field program? nvelope.check.Program what it knows about the project
--- @field is_stale boolean whether the project may have changed since `program` last looked
--- @field to_read? string a file to read before something asks about it
--- @field is_checking boolean whether a check of the whole project goes on
--- @field is_working boolean whether `Server:work` runs soon
--- @field edits integer how many texts came in, which says whether someone still types
--- @field shown table<string, true> the files that the client shows diagnostics of
--- @field is_shut_down boolean
local Server = {}
Server.__index = Server

--------------------------------------------------------------------------------
-- Messages
--------------------------------------------------------------------------------

--- What the server sends: a notification, or the answer to a request.
--- @class nvelope.lsp.Reply
--- @field id? string|integer
--- @field method? string
--- @field params? table<string, unknown>
--- @field result? unknown
--- @field error? { code: integer, message: string }

--- @param message nvelope.lsp.Reply
local function send(message)
  local body = vim.json.encode(vim.tbl_extend('error', { jsonrpc = '2.0' }, message))
  io.stdout:write(('Content-Length: %d\r\n\r\n%s'):format(#body, body))
  io.stdout:flush()
end

--- @param method string
--- @param params table<string, unknown>
local function notify(method, params) send { method = method, params = params } end

--- Calls `handle` with each whole message that arrives on stdin.
--- @param handle fun(message: nvelope.lsp.Message)
--- @param on_end fun()
local function listen(handle, on_end)
  local received = ''
  --- @type { open: (fun(self: table, fd: integer): 0?, string?), read_start: fun(self: table, callback: fun(err: string?, chunk: string?)) }
  local stdin = assert(vim.uv.new_pipe())
  assert(stdin:open(0))
  --- @param err string?
  --- @param chunk string?
  local function receive(err, chunk)
    if err or not chunk then return on_end() end
    received = received .. chunk
    while true do
      local length, start = received:match '^.-Content%-Length: *(%d+).-\r\n\r\n()'
      if not length or not start then return end
      local stop = start + tonumber(length) --[[@as integer]] - 1
      if #received < stop then return end
      local message = files.decode_json(received:sub(start, stop), 'the message')
      received = received:sub(stop + 1)
      handle(types.check(message, 'nvelope.lsp.Message', 'message'))
    end
  end
  stdin:read_start(vim.schedule_wrap(receive))
end

--------------------------------------------------------------------------------
-- Questions about the project
--------------------------------------------------------------------------------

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

--- Asks the program about the project as it is now.
--- @generic T
--- @param question fun(program: nvelope.check.Program): T
--- @return T
function Server:ask(question)
  local ok, result = pcall(function()
    local program = self.program or check.open(self.root)
    self.program = program
    if self.is_stale then program:hold(self.buffers) end
    self.is_stale = false
    return question(program)
  end)
  if ok then return result end
  -- An error leaves signals that are half computed.
  self.program, self.is_stale = nil, true
  error(result, 0)
end

--- Does one piece of the work that no request waits for: it reads the file that
--- someone types in, or it checks one file of the project.
function Server:work()
  local path = self.to_read
  if path then
    self.to_read = nil
    if self.buffers[path] then self:ask(function(program) hover.read(program, path) end) end
  elseif self:ask(check.check_next) then
    self.is_checking = false
    self:show(self:ask(check.recheck))
  end
end

--- Calls `Server:work` until nothing is left. Messages that came in go first.
function Server:work_soon()
  if self.is_working or not self.to_read and not self.is_checking then return end
  self.is_working = true
  -- A timer lets the event loop read stdin, which `vim.schedule` alone does not.
  vim.defer_fn(function()
    self.is_working = false
    local ok, err = pcall(self.work, self)
    if not ok then
      self.is_checking = false
      notify('window/logMessage', { type = 1, message = 'nvl: ' .. tostring(err) })
    end
    self:work_soon()
  end, 1)
end

--- Checks the whole project.
function Server:check()
  self.is_stale, self.is_checking = true, true
  self:work_soon()
end

--- @param findings nvelope.Finding[]
function Server:show(findings)
  local found = {} --- @type table<string, nvelope.lsp.Diagnostic[]>
  local lines = {} --- @type table<string, string[]>
  for path in pairs(self.shown) do
    found[path] = {}
  end
  self.shown = {}
  for _, finding in ipairs(findings) do
    local path = finding.path
    if not lines[path] then
      local text = self.buffers[path] or assert(files.read(vim.fs.joinpath(self.root, path)))
      found[path], lines[path] = {}, vim.split(text, '\n')
      self.shown[path] = true
    end
    table.insert(assert(found[path]), diagnostic(finding, assert(lines[path])))
  end
  for path, diagnostics in pairs(found) do
    --- @type string
    local uri = vim.uri_from_fname(vim.fs.joinpath(self.root, path))
    notify('textDocument/publishDiagnostics', { uri = uri, diagnostics = diagnostics })
  end
end

--- Reads a file whose text is new once nobody types, so that hover does not have
--- to wait for a large one.
--- @param path string
function Server:read_soon(path)
  self.is_stale = true
  self.edits = self.edits + 1
  local edit = self.edits
  vim.defer_fn(function()
    if self.edits ~= edit then return end
    self.to_read = path
    self:work_soon()
  end, PAUSE_MS)
end

--------------------------------------------------------------------------------
-- Requests and notifications
--------------------------------------------------------------------------------

--- @param uri string
--- @return string? path below the root, or nil for a file outside it
function Server:path_of(uri)
  local path = vim.fs.normalize(vim.uri_to_fname(uri))
  return vim.startswith(path, self.root .. '/') and path:sub(#self.root + 2) or nil
end

--- @param text string
--- @param line integer from 0
--- @param character integer in UTF-16 units
--- @return integer byte from 1
local function byte_at(text, line, character)
  local start = 1
  for _ = 1, line do
    start = (text:find('\n', start, true) or #text) + 1
  end
  local content = assert(text:match('^[^\n]*', start))
  local before = vim.fn.byteidx(content, character, true)
  return start + (before < 0 and #content or before)
end

--- @param message nvelope.lsp.Message
--- @return nvelope.lsp.DocumentParams params
--- @return string? path
function Server:document(message)
  local params = types.check(message.params, 'nvelope.lsp.DocumentParams', 'params')
  return params, self:path_of(params.textDocument.uri)
end

--- @class nvelope.lsp.CompletionItem
--- @field label string
--- @field kind integer
--- @field sortText string keeps the order of the answer
--- @field detail string
--- @field documentation? { kind: string, value: string }

--- @param found nvelope.check.Completion
--- @param place integer
--- @return nvelope.lsp.CompletionItem
local function completion_item(found, place)
  return {
    label = found.name,
    kind = ITEM_KINDS[found.kind],
    sortText = ('%05d'):format(place),
    detail = found.detail,
    documentation = found.text ~= '' and { kind = 'markdown', value = found.text } or nil,
  }
end

--- The protocol's numbers for a place that reads a name, and for one that writes it.
local HIGHLIGHT_READ, HIGHLIGHT_WRITE = 2, 3

--- The place that a request asks about.
--- @param message nvelope.lsp.Message
--- @return string? path nil when the file is not open
--- @return integer? at the byte after the cursor
function Server:cursor(message)
  local params, path = self:document(message)
  local text, position = path and self.buffers[path], params.position
  if not text or not position then return nil end
  return path, byte_at(text, position.line, position.character)
end

--- @class nvelope.lsp.Signature
--- @field label string
--- @field documentation? { kind: string, value: string }
--- @field parameters { label: [integer, integer] }[]

--- @param found nvelope.check.SignatureHelp
--- @return { signatures: nvelope.lsp.Signature[], activeSignature: integer, activeParameter: integer }
local function signature_help(found)
  local signatures = {} --- @type nvelope.lsp.Signature[]
  for i, one in ipairs(found.signatures) do
    local parameters = {} --- @type { label: [integer, integer] }[]
    local start = #one.before
    -- The client highlights the first parameter for a place that the list does not
    -- have, so a call with too many arguments gets no list.
    for j, param in ipairs(found.argument <= #one.params and one.params or {}) do
      local stop = start + #param
      parameters[j] = {
        label = {
          vim.fn.strutf16len(one.label:sub(1, start)),
          vim.fn.strutf16len(one.label:sub(1, stop)),
        },
      }
      start = stop + #', '
    end
    signatures[i] = {
      label = one.label,
      documentation = one.text ~= '' and { kind = 'markdown', value = one.text } or nil,
      parameters = parameters,
    }
  end
  return {
    signatures = signatures,
    activeSignature = found.best - 1,
    activeParameter = found.argument - 1,
  }
end

--- The file to open for a source. The checker carries its description of Lua inside
--- it, so the editor gets a copy in the cache.
--- @param path string
--- @return string
local function file_of(path)
  local carried = globals.std_sources[path]
  if not carried then return path end
  local dir = vim.fs.joinpath(vim.fs.dirname(nvim.cache_dir()), 'lsp')
  local file = vim.fs.joinpath(dir, path:gsub('[<>]', '') .. '.lua')
  if files.read(file) ~= carried then
    files.make_dir(dir)
    files.write(file, carried)
  end
  return file
end

--- @param origin nvelope.check.Origin
--- @param text string the source that it is in
--- @return { uri: string, range: { start: nvelope.lsp.Position, end: nvelope.lsp.Position } }
local function location(origin, text)
  local at = position(vim.split(text, '\n'), origin.line, origin.column - 1)
  --- @type string
  local uri = vim.uri_from_fname(file_of(origin.path))
  return { uri = uri, range = { start = at, ['end'] = at } }
end

--- @type table<string, fun(self: nvelope.lsp.Server, message: nvelope.lsp.Message)>
local NOTIFICATIONS = {
  initialized = function(self) self:check() end,
  ['textDocument/didOpen'] = function(self, message)
    local params, path = self:document(message)
    if not path then return end
    self.buffers[path] = params.textDocument.text
    self:read_soon(path)
  end,
  ['textDocument/didChange'] = function(self, message)
    local params, path = self:document(message)
    local changes = params.contentChanges or {}
    local last = changes[#changes]
    if not path or not last then return end
    self.buffers[path] = last.text
    self:read_soon(path)
  end,
  ['textDocument/didSave'] = function(self) self:check() end,
  ['textDocument/didClose'] = function(self, message)
    local _, path = self:document(message)
    if not path then return end
    self.buffers[path], self.is_stale = nil, true
  end,
  exit = function(self) self:exit() end,
}

--- Each one returns what it answers.
--- @type table<string, fun(self: nvelope.lsp.Server, message: nvelope.lsp.Message): unknown>
local REQUESTS = {
  initialize = function(self, message)
    local params = types.check(message.params, 'nvelope.lsp.InitializeParams', 'params')
    local folder = (params.workspaceFolders or {})[1]
    local uri = folder and folder.uri or params.rootUri
    if uri then self.root = vim.fs.normalize(vim.uri_to_fname(uri)) end
    return {
      serverInfo = { name = 'nvl' },
      capabilities = {
        textDocumentSync = { openClose = true, change = 1, save = true },
        hoverProvider = true,
        definitionProvider = true,
        documentHighlightProvider = true,
        completionProvider = { triggerCharacters = { '.', ':' } },
        signatureHelpProvider = { triggerCharacters = { '(', ',' } },
      },
    }
  end,
  shutdown = function(self)
    self.is_shut_down = true
    return nil
  end,
  ['textDocument/hover'] = function(self, message)
    local path, at = self:cursor(message)
    if not path or not at then return nil end
    local value = self:ask(function(program) return hover.at(program, path, at) end)
    return value and { contents = { kind = 'markdown', value = value } }
  end,
  ['textDocument/completion'] = function(self, message)
    local path, at = self:cursor(message)
    if not path or not at then return nil end
    local found = self:ask(function(program) return complete.at(program, path, at) end)
    local items = {} --- @type nvelope.lsp.CompletionItem[]
    for i, completion in ipairs(found) do
      items[i] = completion_item(completion, i)
    end
    return items
  end,
  ['textDocument/definition'] = function(self, message)
    local path, at = self:cursor(message)
    if not path or not at then return nil end
    return self:ask(function(program)
      return vim.tbl_map(
        --- @param origin nvelope.check.Origin
        function(origin) return location(origin, program:text(origin.path)) end,
        definition.at(program, path, at)
      )
    end)
  end,
  ['textDocument/documentHighlight'] = function(self, message)
    local path, at = self:cursor(message)
    local text = path and self.buffers[path]
    if not path or not at or not text then return nil end
    local found = self:ask(function(program) return highlight.at(program, path, at) end)
    local lines = vim.split(text, '\n')
    return vim.tbl_map(
      --- @param one nvelope.check.Highlight
      function(one)
        local node = one.node
        local first = node.column - 1
        return {
          range = {
            start = position(lines, node.line, first),
            ['end'] = position(lines, node.line, first + #node.name.text),
          },
          kind = one.is_write and HIGHLIGHT_WRITE or HIGHLIGHT_READ,
        }
      end,
      found
    )
  end,
  ['textDocument/signatureHelp'] = function(self, message)
    local path, at = self:cursor(message)
    if not path or not at then return nil end
    local found = self:ask(function(program) return signature.at(program, path, at) end)
    return found and signature_help(found)
  end,
}

function Server:exit() os.exit(self.is_shut_down and 0 or 1) end

--- @param message nvelope.lsp.Message
function Server:handle(message)
  local id, method = message.id, message.method
  if not method then return end
  if id == nil then
    local react = NOTIFICATIONS[method]
    if react then react(self, message) end
    return
  end
  local answer = REQUESTS[method]
  if not answer then
    local err = { code = METHOD_NOT_FOUND, message = 'nvl does not support ' .. method }
    return send { id = id, error = err }
  end
  local ok, result = pcall(answer, self, message)
  if ok then return send { id = id, result = result == nil and vim.NIL or result } end
  send { id = id, error = { code = REQUEST_FAILED, message = tostring(result) } }
end

local M = {}

--- Serves one client until it leaves.
function M.run()
  jit.off() -- It makes a check slower, as in `nvelope.check`.
  --- @type nvelope.lsp.Server
  local server = setmetatable({
    root = vim.fs.normalize((assert(vim.uv.cwd()))),
    buffers = {},
    is_stale = true,
    is_checking = false,
    is_working = false,
    edits = 0,
    shown = {},
    is_shut_down = false,
  }, Server)
  listen(function(message) server:handle(message) end, function() server:exit() end)
  while true do
    vim.wait(2 ^ 31 - 1, function() return false end, 60000)
  end
end

return M
