--- Runs cases of one spec file in this process, and writes each event to a file, which
--- `nvl test` reads when the process has ended. So a crash loses nothing that happened before.
local coverage = require 'nvl.test.coverage'
local suite = require 'nvl.test.suite'

--- What a host does for each case. An example is Neovim, which reports some errors as a
--- message, and does not pass them to the case.
--- @class nvl.test.Host
--- @field clock? fun(): number  the seconds since some moment
--- @field cwd? fun(): string?  the working directory, also where Neovim allows few calls
--- @field before_case? fun()
--- @field after_case? fun(): string?  what went wrong, if the case does not know it

--- @class nvl.test.Job
--- @field path string
--- @field events string  the file to write
--- @field filter string  a text in the full name of each case to run
--- @field id? integer  the only case to run
--- @field first? boolean  whether to run only the first case that `filter` keeps
--- @field coverage? string  the file to write the lines to that run

--- `done` is the last event. Without it, the process ended early, also when its status is 0.
--- @alias nvl.test.Kind 'chosen'|'load_error'|'start'|'pass'|'fail'|'pending'|'done'

--- @class nvl.test.Event
--- @field kind nvl.test.Kind
--- @field id? integer  nil when it is not about a case, but about an `after_all`
--- @field name string
--- @field ms? number
--- @field message? string

--- The CPU time, for a host that gives no clock. Lua itself has no better one.
--- @type nvl.test.Host
local ANY = { clock = os.clock }

--- @class nvl.test.Run
--- @field path string
--- @field host nvl.test.Host
--- @field clock fun(): number
--- @field ids table<integer, true>
--- @field events file*
local Run = {}
Run.__index = Run

local ESCAPES = { ['\\'] = '\\\\', ['\n'] = '\\n', ['\t'] = '\\t' }

--- Writes a line of fields with a tab between them. The first one is the size of this
--- process's output so far, which says what the program printed between two events.
--- @param event nvl.test.Event
function Run:emit(event)
  io.stdout:flush()
  local fields = {
    tostring(io.stdout:seek 'cur' or 0),
    event.kind,
    event.id and tostring(event.id) or '',
    event.ms and ('%.3f'):format(event.ms) or '',
    event.name,
    event.message or '',
  }
  for i, field in ipairs(fields) do
    fields[i] = field:gsub('[\\\n\t]', ESCAPES)
  end
  self.events:write(table.concat(fields, '\t'), '\n')
  self.events:flush()
end

--- Runs a case with its hooks. The `before_each` hooks go from the outer scope to the inner
--- one, and a failure skips the rest and the case. The `after_each` hooks go the other way, and
--- always run.
--- @param case nvl.test.Case
function Run:case(case)
  local name, fn = suite.full_name(case), case.fn
  if not fn then return self:emit { kind = 'pending', id = case.id, name = name } end

  self:emit { kind = 'start', id = case.id, name = name }
  local started = self.clock()
  local errors = {} --- @type string[]
  --- @param code fun()
  --- @return boolean
  local function attempt(code)
    local ok, err = suite.protect(code)
    if not ok then errors[#errors + 1] = err or '' end
    return ok
  end

  if self.host.before_case then self.host.before_case() end
  local scopes = {} --- @type nvl.test.Scope[]
  local scope = case.parent --- @type nvl.test.Scope?
  while scope do
    table.insert(scopes, 1, scope)
    scope = scope.parent
  end
  local is_ready = true
  for _, outer in ipairs(scopes) do
    for _, hook in ipairs(outer.before_each) do
      is_ready = is_ready and attempt(hook)
    end
  end
  if is_ready then attempt(fn) end
  for i = #scopes, 1, -1 do
    for _, hook in ipairs(assert(scopes[i]).after_each) do
      attempt(hook)
    end
  end
  errors[#errors + 1] = self.host.after_case and self.host.after_case()

  local ms = (self.clock() - started) * 1000
  if #errors == 0 then return self:emit { kind = 'pass', id = case.id, name = name, ms = ms } end
  local message = table.concat(errors, '\n\n')
  self:emit { kind = 'fail', id = case.id, name = name, message = message, ms = ms }
end

--- @param scope nvl.test.Scope
--- @param out nvl.test.Case[]
--- @return nvl.test.Case[]
function Run:chosen(scope, out)
  for _, child in ipairs(scope.children) do
    if child.children then
      self:chosen(child, out)
    elseif self.ids[child.id] then
      out[#out + 1] = child
    end
  end
  return out
end

--- Runs the chosen cases of a scope between its `before_all` and `after_all` hooks. A scope
--- without one runs no hook. When a `before_all` fails, so does each case, and `after_all`
--- still runs, because it may have to undo a part.
--- @param scope nvl.test.Scope
function Run:scope(scope)
  local chosen = self:chosen(scope, {})
  if #chosen == 0 then return end
  local scope_name = scope.parent and suite.full_name(scope) or self.path

  local problem --- @type string?
  for _, hook in ipairs(scope.before_all) do
    local ok, err = suite.protect(hook)
    if not ok then
      problem = ('before_all in %s failed:\n%s'):format(scope_name, err)
      break
    end
  end

  if problem then
    for _, case in ipairs(chosen) do
      local kind = case.fn and 'fail' or 'pending' --- @type nvl.test.Kind
      self:emit { kind = kind, id = case.id, name = suite.full_name(case), message = problem }
    end
  else
    for _, child in ipairs(scope.children) do
      if child.children then
        self:scope(child)
      elseif self.ids[child.id] then
        self:case(child)
      end
    end
  end

  for _, hook in ipairs(scope.after_all) do
    local ok, err = suite.protect(hook)
    if not ok then
      self:emit { kind = 'fail', name = scope_name .. ' (after_all)', message = err }
    end
  end
end

--- Finds the cases to run, and writes which ones the filter keeps, unless the job names one.
--- @param cases nvl.test.Case[]
--- @param job nvl.test.Job
function Run:choose(cases, job)
  if job.id then
    self.ids[job.id] = true
    return
  end
  local has_one = false
  for _, case in ipairs(cases) do
    local name = suite.full_name(case)
    if name:find(job.filter, 1, true) then
      self:emit { kind = 'chosen', id = case.id, name = name }
      if not (job.first and has_one) then self.ids[case.id] = true end
      has_one = true
    end
  end
end

--- @param job nvl.test.Job
--- @param host nvl.test.Host?
return function(job, host)
  host = host or ANY
  local run = setmetatable({
    path = job.path,
    host = host,
    clock = host.clock or os.clock,
    ids = {},
    events = assert(io.open(job.events, 'wb')),
  }, Run)
  if job.coverage then coverage.start(job.coverage, host.cwd) end
  local root, cases, err = suite.collect(job.path)
  if root then
    run:choose(cases, job)
    run:scope(root)
  else
    run:emit { kind = 'load_error', name = job.path, message = err }
  end
  run:emit { kind = 'done', name = job.path }
  run.events:close()
end
