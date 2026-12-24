local Test = require 'nvelope.vendor.test'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

after_each(h.remove_created)

local CLOCK = [[
local M = {}

--- @class demo.Box
--- @field name? string

--- @async
--- @param ms integer
function M.sleep(ms) print(ms) end

--- Starts `task`, and does not wait for it.
--- @param task async fun()
function M.start(task) print(task) end

--- @param on_done fun()
function M.later(on_done) print(on_done) end

return M
]]

--- Checks `source`, whose lines name in `-- expect: <code>` what they must report.
--- @param source string
local function expects(source)
  h.expect_findings(
    { ['lua/clock.lua'] = CLOCK, ['lua/demo/init.lua'] = source },
    'lua/demo/init.lua'
  )
end

describe('check: what a suspension changes', function()
  it('forgets a field when other code can run', function() expects [==[
local clock = require 'clock'

--- @async
--- @param box demo.Box
return function(box)
  if not box.name then return end
  print(#box.name)
  clock.sleep(1)
  print(#box.name) -- expect: need-check-nil
end
]==] end)

  it('follows the calls of functions without an annotation', function() expects [==[
local clock = require 'clock'
local function wait() clock.sleep(1) end

--- @param n integer
local function pause(n)
  if n > 0 then pause(n - 1) end
  wait()
end

--- @async
--- @param box demo.Box
return function(box)
  if not box.name then return end
  wait()
  print(#box.name) -- expect: need-check-nil
  if not box.name then return end
  pause(2)
  print(#box.name) -- expect: need-check-nil
end
]==] end)

  it('forgets in each round of a loop that suspends', function() expects [==[
local clock = require 'clock'
local function wait() clock.sleep(1) end

--- @async
--- @param box demo.Box
return function(box)
  if not box.name then return end
  for _ = 1, 3 do
    print(#box.name) -- expect: need-check-nil
    wait()
  end
end
]==] end)

  it('counts a callback only when the function that gets it calls it', function() expects [==[
local clock = require 'clock'

--- @param list integer[]
--- @param visit fun(item: integer)
local function each(list, visit)
  for _, item in ipairs(list) do visit(item) end
end

--- @async
--- @param box demo.Box
return function(box)
  if not box.name then return end
  clock.start(function() clock.sleep(1) end)
  print(#box.name)
  each({ 1 }, function(ms) clock.sleep(ms) end)
  print(#box.name) -- expect: need-check-nil
  if not box.name then return end
  vim.tbl_map(function(ms) clock.sleep(ms) end, { 1 })
  print(#box.name) -- expect: need-check-nil
  if not box.name then return end
  pcall(clock.sleep, 1)
  print(#box.name) -- expect: need-check-nil
end
]==] end)

  it('counts what a resumed coroutine and the event loop run', function() expects [==[
--- @param box demo.Box
--- @param co thread
return function(box, co)
  if not box.name then return end
  coroutine.resume(co)
  print(#box.name) -- expect: need-check-nil
  if not box.name then return end
  vim.wait(10)
  print(#box.name) -- expect: need-check-nil
end
]==] end)

  it('counts an iterator that suspends', function() expects [==[
--- @async
--- @param box demo.Box
--- @param next_task async fun(): integer?
return function(box, next_task)
  if not box.name then return end
  for task in next_task do
    print(task, #box.name) -- expect: need-check-nil
  end
end
]==] end)
end)

describe('check: functions that suspend', function()
  it('reports one where a function that cannot suspend is wanted', function() expects [==[
local clock = require 'clock'
local function save() clock.sleep(1) end
local function log() print 'saved' end

clock.start(save)
clock.start(log)
clock.later(log)
clock.later(save) -- expect: not-yieldable
clock.later(function() clock.sleep(1) end) -- expect: not-yieldable
clock.later(function() clock.start(save) end)
vim.schedule(save) -- expect: not-yieldable
local list = { 2, 1 }
table.sort(list, function(a, b) -- expect: not-yieldable
  clock.sleep(1)
  return a < b
end)
print(pcall(save), vim.tbl_map(save, list), coroutine.wrap(save))
]==] end)

  it('reports one in a field and in a variable with a declared type', function() expects [==[
local clock = require 'clock'
local function save() clock.sleep(1) end

--- @class demo.Handlers
--- @field on_exit fun()
--- @field on_start async fun()

--- @type demo.Handlers
local handlers = {
  on_exit = save, -- expect: not-yieldable
  on_start = save,
}
handlers.on_exit = save -- expect: not-yieldable

--- @type fun()
local stop = save -- expect: not-yieldable

--- @return fun()
local function make() return save end -- expect: not-yieldable

--- @param opts { callback?: string|fun() }
local function listen(opts) print(opts.callback) end
listen {
  callback = function() clock.sleep(1) end, -- expect: not-yieldable
}
print(handlers, stop, make())
]==] end)
end)

--- The shape of the declarations of `vim.async`, which Neovim 0.13 added.
local TASKS = [[
--- @diagnostic disable: unused-local, explicit-any
local M = {}

--- @class tasks.Task<R>
--- @field wait fun(self: tasks.Task<R>): R...

--- @generic T, R
--- @param func async fun(...: T...): R...
--- @param ... T...
--- @return tasks.Task<R...>
function M.run(func, ...) error 'stub' end

--- @async
--- @generic T, R
--- @param ... any see overloads
--- @overload async fun(func: (fun(callback: fun(...: R...)))): R...
--- @overload async fun(argc: integer, func: (fun(...: T..., callback: fun(...: R...))), ...: T...): R...
--- @overload async fun(task: tasks.Task<R>): R...
--- @return R...
function M.await(...) error 'stub' end

--- @async
--- @generic T, R
--- @param ... any see overloads
--- @overload async fun(task: tasks.Task<R>): boolean, R...
--- @return boolean ok
--- @return R... ...
--- @return_overload true, R...
--- @return_overload false, any
function M.pawait(...) error 'stub' end

--- @generic T, R
--- @param argc integer
--- @param func fun(...: T..., callback: fun(...: R...))
--- @return async fun(...: T...): R...
function M.wrap(argc, func) error 'stub' end

return M
]]

describe('check: the results of a task', function()
  --- @param source string
  local function expects_tasks(source)
    local head = "local tasks = require 'tasks'\n"
    local files = { ['lua/tasks.lua'] = TASKS, ['lua/demo/init.lua'] = head .. source }
    h.expect_findings(files, 'lua/demo/init.lua')
  end

  it('gives what the function of the task returns', function() expects_tasks [==[
--- @async
--- @param handle tasks.Task<integer>
return function(handle)
  local text = tasks.await(tasks.run(function() return 'text' end))
  print(text:upper())
  print(text + 1) -- expect: operand-type-mismatch
  local name, size = tasks.await(tasks.run(function() return 'text', 1 end))
  print(name:upper(), size + 1)
  print(tasks.await(handle) + 1)
  print(tasks.run(vim.startswith, 'x', 'y'), handle:wait() + 1)
end
]==] end)

  it('gives each result that the function can return', function() expects_tasks [==[
--- @async
--- @param flag boolean
return function(flag)
  local got = tasks.await(tasks.run(function()
    if flag then return 'text' end
    return nil
  end))
  print(got:upper()) -- expect: need-check-nil
end
]==] end)

  it('gives what a callback gets', function() expects_tasks [==[
--- @param path string
--- @param on_read fun(err: string?, text: string)
local function read(path, on_read) on_read(nil, path) end

--- @async
return function()
  local err, text = tasks.await(2, read, 'x')
  print(text:upper())
  print(err:upper()) -- expect: need-check-nil
  local read_now = tasks.wrap(2, read)
  local _, again = read_now 'x'
  print(again:upper())
  read_now(1) -- expect: param-type-mismatch
  tasks.await(2, read, 1) -- expect: param-type-mismatch
end
]==] end)

  it('reads the overload of a function that takes a callback', function() expects_tasks [==[
--- @param path string
--- @param on_read? nil
--- @return string
--- @overload fun(path: string, on_read: fun(size: integer))
local function read(path, on_read)
  if on_read then return '' end
  return path
end

--- @async
return function()
  print(read 'x', tasks.await(2, read, 'x') + 1)
end
]==] end)

  it('knows a result only after a test of whether the task failed', function() expects_tasks [==[
--- @async
--- @param handle tasks.Task<integer>
return function(handle)
  local ok, value = tasks.pawait(handle)
  if ok then print(value + 1) end
end
]==] end)
end)

describe('check: exported functions that suspend', function()
  it('asks for `@async` only where users of the project see the function', function() expects [==[
local clock = require 'clock'
local M = {}
local function wait() clock.sleep(1) end

function M.save() wait() end -- expect: missing-async
--- @async
function M.load() wait() end
function M.start() clock.start(wait) end
function M._flush() wait() end
M.stop = function() coroutine.yield() end -- expect: missing-async

print(M._flush)
return M
]==] end)

  it('adds the tag with --fix', function()
    local source = [[
local M = {}

--- Waits for the next event.
--- @param name string
--- @return string
function M.next_event(name)
  coroutine.yield()
  return name
end

--- Waits.
function M.wait() coroutine.yield() end

return M
]]
    local project = h.fixture { ['lua/demo/init.lua'] = source }
    local proc = h.cli { '-C', project, 'check', '--fix' }
    local wanted = source
      :gsub('%-%-%- @param', '--- @async\n%0')
      :gsub('function M.wait', '--- @async\n%0')
    assert.equal(h.slurp(project .. '/lua/demo/init.lua'), wanted)
    assert.equal(proc.stdout, 'fixed 2 findings\n0 errors, 0 warnings in 1 file\n')
  end)
end)

describe('check: generators', function()
  it('gives what the body yields', function() expects [==[
--- @param count integer
local function emit(count) coroutine.yield('item', count) end

for name, count in coroutine.wrap(function() emit(1) end) do
  print(name:upper(), count + 1)
  print(name + 1) -- expect: operand-type-mismatch
end

--- @return fun(): string?
local function words()
  return coroutine.wrap(function()
    coroutine.yield 'one'
    coroutine.yield 'two'
  end)
end
for word in words() do print(word:upper()) end

--- @return fun(): integer?
local function numbers()
  return coroutine.wrap(function() coroutine.yield 'one' end) -- expect: return-type-mismatch
end
print(numbers())
]==] end)

  it('may be at its end', function() expects [==[
local short = coroutine.wrap(function() coroutine.yield(1) end)
print(short() + 1) -- expect: need-check-nil

local endless = coroutine.wrap(function()
  while true do coroutine.yield(1) end
end)
print(endless() + 1)
]==] end)

  it('links the results of resume to whether it failed', function() expects [==[
local co = coroutine.create(function()
  coroutine.yield 'text'
  return 'last'
end)
local ok, word = coroutine.resume(co)
if ok then print(word:upper()) end
local _, unsure = coroutine.resume(co)
print(unsure:upper()) -- expect: need-check-unknown
print(coroutine.status(co))
]==] end)

  it('gives a yield what later calls send', function() expects [==[
local sum = coroutine.wrap(function()
  local total = 0
  while true do
    local added = coroutine.yield(total)
    print(added:upper()) -- expect: undefined-field
    total = total + added
  end
end)
sum()
print(sum(1), sum(2))

local co = coroutine.create(function()
  local name = coroutine.yield()
  print(name:upper())
end)
coroutine.resume(co)
coroutine.resume(co, 'text')
]==] end)

  it('follows a coroutine whatever the functions that use it are called', function() expects [==[
local resume, lib = coroutine.resume, { status = coroutine.status }
local co = coroutine.create(function()
  local name = coroutine.yield()
  print(name:upper())
end)
resume(co)
print(lib.status(co))
resume(co, 'text')

local kept = {}
local shared = coroutine.create(function()
  local name = coroutine.yield()
  print(name:upper()) -- expect: need-check-unknown
end)
table.insert(kept, shared)
resume(shared)
resume(shared, 'text')
return kept
]==] end)

  it('does not know what a yield gives when other code can resume', function() expects [==[
local shared = coroutine.wrap(function()
  local sent = coroutine.yield()
  print(sent:upper()) -- expect: need-check-unknown
end)
shared()
shared 'text'

local used = coroutine.wrap(function()
  local sent = coroutine.yield()
  print(sent:upper()) -- expect: need-check-nil
end)
local function start() used() end
start()
used 'text'

local waiting = coroutine.wrap(function()
  local co = assert(coroutine.running())
  vim.schedule(function() coroutine.resume(co, 1) end)
  local sent = coroutine.yield()
  print(sent:upper()) -- expect: need-check-unknown
end)
waiting()
waiting 'text'
return { shared }
]==] end)
end)
