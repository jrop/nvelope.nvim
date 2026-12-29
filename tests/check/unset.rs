//! A type that has no nil is a promise: the variable or the field has a value before code
//! reads it.
use super::expects;

#[test]
fn a_variable_has_a_value_before_code_reads_it() {
    expects(
        r#"
--- @type string
local a
print(a:upper()) -- expect: use-before-assign
print(a:upper())

local b --- @type string
if vim.g.demo then b = 'b' end
print(b) -- expect: use-before-assign

local c --- @type string
if vim.g.demo then c = 'c' else c = 'd' end
print(c:upper())

local d --- @type string?
print(d)

local total --- @type integer
for i = 1, 3 do total = total + i end -- expect: use-before-assign

local e --- @type string
if vim.g.demo then e = 'e' else error 'none' end
print(e:upper())

local f, g --- @type string, integer
f, g = 'f', 1
print(f:upper(), g + 1)
"#,
    );
}

#[test]
fn a_function_may_read_a_variable_that_gets_its_value_later() {
    expects(
        r#"
local later --- @type string
local function read() return later:upper() end
later = 'a'
print(read())

local never --- @type string
print(function() return never:upper() end) -- expect: use-before-assign

local inside --- @type integer
local function fill() inside = 1 end
fill()
print(inside + 1)

local timer --- @type integer
timer = vim.fn.timer_start(10, function() vim.fn.timer_stop(timer) end)
"#,
    );
}

#[test]
fn an_object_has_each_field_when_its_constructor_returns_it() {
    expects(
        r#"
--- @class demo.Box
--- @field size integer
--- @field name string
--- @field note? string
local Box = {}
Box.__index = Box
Box.__tostring = function() return 'box' end

--- @param size integer
--- @return demo.Box
function Box.new(size)
  local self = setmetatable({}, Box)
  self.size = size
  self.name = 'a'
  return self
end

--- @return demo.Box
function Box.partly()
  local self = setmetatable({ size = 1 }, Box)
  if vim.g.demo then self.name = 'a' end
  return self -- expect: missing-fields
end

--- @return demo.Box
function Box.early()
  local self = setmetatable({}, Box)
  if vim.g.demo then return self end -- expect: missing-fields
  self.size, self.name = 1, 'a'
  return self
end

function Box:fill() self.size, self.name = 1, 'a' end

--- @return demo.Box
function Box.filled()
  local self = setmetatable({}, Box)
  self:fill()
  return self
end

--- @return demo.Box
function Box.read()
  local self = setmetatable({ name = 'a' }, Box)
  self.size = #self.name + self.size -- expect: use-before-assign
  return self
end

--- @return demo.Box
function Box.empty() return setmetatable({}, Box) end -- expect: missing-fields
return Box
"#,
    );
}

#[test]
fn a_field_of_a_new_table_has_no_value_until_code_sets_it() {
    expects(
        r#"
local M = {}
M.a = M.b + 1 -- expect: need-check-nil
M.b = 1
M.c = M.b + 1
M.cache = M.cache or {} -- expect: never-true
M.started = vim.g.demo and M.started
--- @return integer
function M.sum() return M.a + M.d end
function M.set() M.e = 1 end
M.set()
M.f = M.e or 1
M.d = 4
local t = { x = 1 }
print(t.x + 1, t.y) -- expect: undefined-field
return M
"#,
    );
}

#[test]
fn a_method_that_the_constructor_calls_reads_only_fields_with_a_value() {
    expects(
        r#"
--- @class demo.Job
--- @field done fun()
local Job = {}
Job.__index = Job
function Job.new()
  local self = setmetatable({}, Job)
  self:run() -- expect: use-before-assign
  self.done = function() end
  return self
end
function Job:run() self.done() end
Job.new()
"#,
    );
}

#[test]
fn a_function_that_runs_now_reads_only_what_has_a_value_now() {
    expects(
        r#"
local later --- @type string
local function read() return later:upper() end
print(read()) -- expect: use-before-assign
later = 'a'
print(read())

local t = {}
local function name() return t.name:upper() end
local function outer() return name() end
print(outer()) -- expect: use-before-assign
t.name = 'a'
print(outer())

--- @class demo.Task
--- @field done fun()
--- @field title string
local Task = {}
Task.__index = Task
--- @param run fun()
local function call(run) run() end
--- @type fun()[]
local queue = {}
--- @param run fun()
local function wait(run) queue[#queue + 1] = run end
--- @param task demo.Task
local function start(task) task.done() end
function Task.new()
  local self = setmetatable({ title = 'a' }, Task)
  call(function() print(self.title) end)
  call(function() if self.done then self.done() end end)
  wait(function() self.done() end)
  self.done = function() end
  call(function() self.done() end)
  start(self)
  return self
end
function Task.early()
  local self = setmetatable({ title = 'a' }, Task)
  call(function() self.done() end) -- expect: use-before-assign
  self.done = function() end
  return self
end
function Task.started()
  local self = setmetatable({ title = 'a' }, Task)
  start(self) -- expect: use-before-assign
  self.done = function() end
  return self
end
return Task
"#,
    );
}

#[test]
fn the_table_of_a_class_has_only_the_fields_that_code_gives_it() {
    expects(
        r#"
--- @class demo.Counter
--- @field count integer
--- @field total integer
--- @field names string[]
--- @field size integer
local Counter = { names = {} }
Counter.__index = Counter
print(Counter.count + #Counter.names) -- expect: use-before-assign
function Counter.add() Counter.total = Counter.total + 1 end
Counter.add() -- expect: use-before-assign
Counter.total = 0
Counter.add()
print(Counter.total)

--- @class demo.Child: demo.Counter
--- @field own integer
local Child = setmetatable({}, { __index = Counter })
Child.__index = Child
print(#Child.names)
print(Child.own) -- expect: use-before-assign
--- @return demo.Child
function Child.new()
  return setmetatable({ own = 1, count = 1, total = 1, names = {}, size = 1 }, Child)
end
print(Child.new().own)
return { Counter, Child }
"#,
    );
}

#[test]
fn a_field_that_code_adds_later_has_no_value_before() {
    expects(
        r#"
local t = {}
local function read() return t.name:upper() end
print(read()) -- expect: use-before-assign
t.name = 'a'
"#,
    );
}
