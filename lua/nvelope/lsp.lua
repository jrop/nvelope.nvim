--- `nvl lsp`: a language server on stdin and stdout. It keeps the text of the
--- open files, and starts a worker process for each check. The checker never
--- drops a type or rereads a file, so a worker does one check and exits.
local files = require 'nvelope.files'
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

--- A hover request that waits for a worker.
--- @class nvelope.lsp.Question
--- @field id string|integer
--- @field path string
--- @field at integer the byte of the text that it is about

--- What a worker has to do.
--- @class nvelope.lsp.Job
--- @field buffers table<string, string> the text of each open file, by its path below the root
--- @field path? string the file to say what its names hold, or nil to check the project

--- @class nvelope.lsp.Position
--- @field line integer from 0
--- @field character integer from 0, in UTF-16 units

--- @class nvelope.lsp.Diagnostic
--- @field range { start: nvelope.lsp.Position, end: nvelope.lsp.Position }
--- @field severity integer
--- @field code string
--- @field source string
--- @field message string

--- How long nobody has to type before a worker reads the new text.
local PAUSE_MS = 500

local METHOD_NOT_FOUND, REQUEST_FAILED = -32601, -32803

--- @class nvelope.lsp.Server
--- @field script string the file of this copy of nvl
--- @field root string
--- @field buffers table<string, string>
--- @field workers table<string, vim.SystemObj> the running ones, by what they are for
--- @field names table<string, nvelope.check.Hover[]> what the names of a file hold, until something changes it
--- @field reading? string the file whose names a worker reads now
--- @field questions nvelope.lsp.Question[] about the file that a worker reads, or will read after a pause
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
-- Workers
--------------------------------------------------------------------------------

--- Starts a worker, and stops the one that did the same with an older text.
--- @param purpose string
--- @param job nvelope.lsp.Job
--- @param done fun(result: unknown) gets nil when the worker fails
function Server:work(purpose, job, done)
  self:stop(purpose)
  local command =
    { vim.v.progpath, '--clean', '-l', self.script, '-C', self.root, 'lsp', '--worker' }
  local worker --- @type vim.SystemObj
  --- @param result vim.SystemCompleted
  local function finish(result)
    if self.workers[purpose] ~= worker then return end
    self.workers[purpose] = nil
    if result.code == 0 then return done(vim.mpack.decode(assert(result.stdout))) end
    notify('window/logMessage', { type = 1, message = 'nvl: ' .. (result.stderr or '') })
    done(nil)
  end
  worker = vim.system(command, { stdin = vim.mpack.encode(job) }, vim.schedule_wrap(finish))
  self.workers[purpose] = worker
end

--- @param purpose string
function Server:stop(purpose)
  local worker = self.workers[purpose]
  self.workers[purpose] = nil
  if worker then worker:kill 'sigkill' end
end

--- Checks the whole project, and shows what it finds in each file.
function Server:check()
  self:work('check', { buffers = self.buffers }, function(result)
    if not result then return end
    local found = result --[[@as table<string, nvelope.lsp.Diagnostic[]>]]
    for path in pairs(self.shown) do
      found[path] = found[path] or {}
    end
    self.shown = {}
    for path, diagnostics in pairs(found) do
      if #diagnostics > 0 then self.shown[path] = true end
      --- @type string
      local uri = vim.uri_from_fname(vim.fs.joinpath(self.root, path))
      notify('textDocument/publishDiagnostics', { uri = uri, diagnostics = diagnostics })
    end
  end)
end

--- Answers each hover request that waits.
function Server:answer()
  local questions = self.questions
  self.questions = {}
  for _, question in ipairs(questions) do
    local best --- @type nvelope.check.Hover?
    for _, name in ipairs(self.names[question.path] or {}) do
      local holds = name.start <= question.at and question.at <= name.stop
      -- The smallest name wins, such as `box` in `box.name`.
      if holds and (not best or name.stop - name.start < best.stop - best.start) then
        best = name
      end
    end
    local contents = best and { kind = 'markdown', value = best.text }
    send { id = question.id, result = contents and { contents = contents } or vim.NIL }
  end
end

--- Finds what the names of an open file hold. One worker at a time does this,
--- so an editor that opens many files at once does not start one for each.
--- @param path string
function Server:read_names(path)
  self.reading = path
  self:work('hover', { path = path, buffers = self.buffers }, function(result)
    self.reading = nil
    self.names[path] = result --[[@as nvelope.check.Hover[]?]]
    self:answer()
  end)
end

--- Reads the names of a file whose text is new, once nobody types.
--- @param path string
function Server:read_names_soon(path)
  self.names[path], self.reading = nil, nil
  self:stop 'hover'
  -- What a waiting request is about may have moved.
  self:answer()
  self.edits = self.edits + 1
  local edit = self.edits
  vim.defer_fn(function()
    local is_wanted = self.edits == edit and self.buffers[path] and not self.names[path]
    -- A hover that waits goes first, and may be about another file.
    if is_wanted and not self.reading then self:read_names(path) end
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

--- @type table<string, fun(self: nvelope.lsp.Server, message: nvelope.lsp.Message)>
local NOTIFICATIONS = {
  initialized = function(self) self:check() end,
  ['textDocument/didOpen'] = function(self, message)
    local params, path = self:document(message)
    if not path then return end
    self.buffers[path] = params.textDocument.text
    self:read_names_soon(path)
  end,
  ['textDocument/didChange'] = function(self, message)
    local params, path = self:document(message)
    local changes = params.contentChanges or {}
    local last = changes[#changes]
    if not path or not last then return end
    self.buffers[path] = last.text
    self:read_names_soon(path)
  end,
  ['textDocument/didSave'] = function(self, message)
    local _, path = self:document(message)
    -- The other files may use what this one changed.
    self.names = { [path or ''] = self.names[path] }
    if self.reading then self:read_names(self.reading) end
    self:check()
  end,
  ['textDocument/didClose'] = function(self, message)
    local _, path = self:document(message)
    if path then
      self.buffers[path], self.names[path] = nil, nil
    end
  end,
  exit = function(self) self:exit() end,
}

--- Each one sends its own answer, because hover may have to wait for a worker.
--- @type table<string, fun(self: nvelope.lsp.Server, message: nvelope.lsp.Message)>
local REQUESTS = {
  initialize = function(self, message)
    local params = types.check(message.params, 'nvelope.lsp.InitializeParams', 'params')
    local folder = (params.workspaceFolders or {})[1]
    local uri = folder and folder.uri or params.rootUri
    if uri then self.root = vim.fs.normalize(vim.uri_to_fname(uri)) end
    local result = {
      serverInfo = { name = 'nvl' },
      capabilities = {
        textDocumentSync = { openClose = true, change = 1, save = true },
        hoverProvider = true,
      },
    }
    send { id = message.id, result = result }
  end,
  shutdown = function(self, message)
    self.is_shut_down = true
    send { id = message.id, result = vim.NIL }
  end,
  ['textDocument/hover'] = function(self, message)
    local params, path = self:document(message)
    local text, position = path and self.buffers[path], params.position
    if not path or not text or not position then
      return send { id = message.id, result = vim.NIL }
    end
    local at = byte_at(text, position.line, position.character)
    table.insert(self.questions, { id = assert(message.id), path = path, at = at })
    if self.names[path] then return self:answer() end
    if self.reading ~= path then self:read_names(path) end
  end,
}

function Server:exit()
  for purpose in pairs(self.workers) do
    self:stop(purpose)
  end
  os.exit(self.is_shut_down and 0 or 1)
end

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
  local ok, err = pcall(answer, self, message)
  if not ok then send { id = id, error = { code = REQUEST_FAILED, message = tostring(err) } } end
end

local M = {}

--- Serves one client until it leaves.
--- @param script string the absolute path of this copy of nvl
function M.run(script)
  --- @type nvelope.lsp.Server
  local server = setmetatable({
    script = script,
    root = vim.fs.normalize((assert(vim.uv.cwd()))),
    buffers = {},
    workers = {},
    names = {},
    questions = {},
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
