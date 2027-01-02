use crate::{expects, expects_with};

#[test]
fn the_metatable_of_a_value_says_its_class_also_when_the_class_is_callable() {
    expects(
        r#"
--- @class demo.Pos
--- @field row integer
local Pos = {}
Pos.__index = Pos
function Pos:up() return self.row - 1 end
--- @param row integer
--- @return demo.Pos
function Pos.new(row) return setmetatable({ row = row }, Pos) end
setmetatable(Pos, { __call = function(_, ...) return Pos.new(...) end })

--- @cast Pos demo.Pos & fun(row: integer): demo.Pos
--- @param value demo.Pos|string
return function(value)
  if getmetatable(value) == Pos then return value.row end
  return value:upper()
end
"#,
    );
}

#[test]
fn a_function_that_only_passes_on_its_rest_takes_what_the_other_one_takes() {
    expects_with(
        r#"
local Pos = require 'demo.pos'
print(Pos(1):up().row, Pos.new(1).row)
print(Pos('bad')) -- expect: param-type-mismatch
print(Pos()) -- expect: missing-parameter
print(Pos(1, 2)) -- expect: redundant-parameter
print(Pos(1):nope()) -- expect: undefined-field
local make = Pos --- @type fun(row: integer): demo.Pos
print(make(1))

local M = {}
--- @param row integer
--- @param name string?
--- @return string
local function show(row, name) return row .. (name or '') end
--- @param _level integer
function M.log(_level, ...) return show(...) end
M.short = |...| -> show(...)
print(M.log(1, 2, 'x'):upper(), M.short(1):upper())
M.log(1, 'x') -- expect: param-type-mismatch
--- @param _level integer
M.note = function(_level, ...) return show(...) end
M.note(1, 'x') -- expect: param-type-mismatch
M.short(1, 2) -- expect: param-type-mismatch
return M
"#,
        &[(
            "lua/demo/pos.lua",
            r#"
--- @class demo.Pos
--- @field row integer
local Pos = {}
Pos.__index = Pos
--- @param row integer
--- @return demo.Pos
function Pos.new(row) return setmetatable({ row = row }, Pos) end
--- @return demo.Pos
function Pos:up() return Pos(self.row - 1) end
return setmetatable(Pos, { __call = function(_, ...) return Pos.new(...) end })
"#,
        )],
    );
}

#[test]
fn checks_arguments_their_number_and_what_a_function_returns() {
    expects(
        r#"
--- @param count integer
--- @param name? string
--- @return string
local function make(count, name)
  if count > 1 then return count end -- expect: return-type-mismatch
  return name or 'x'
end
make('x') -- expect: param-type-mismatch
make() -- expect: missing-parameter
make(1, 'a', 2) -- expect: redundant-parameter
make(1.5) -- expect: param-type-mismatch
print(make(1) + 1) -- expect: operand-type-mismatch
--- @return integer
return function(x) -- expect: missing-param-type
  if x then return 1 end
end -- expect: missing-return
"#,
    );
}

#[test]
fn gives_a_callback_the_parameter_types_that_its_caller_declares() {
    expects(
        r#"
--- @param run fun(node: demo.Node)
local function each(run) run { name = 'x' } end
each(function(node)
  print(node.name)
  print(node.nope) -- expect: undefined-field
end)
return each
"#,
    );
}

#[test]
fn gives_a_function_the_parameter_types_of_the_field_that_it_fills() {
    expects(
        r#"
--- @type table<string, fun(n: integer): string>
local handlers = {}
function handlers.good(n) return ('x'):rep(n) end
function handlers.bad(n) return n:upper() end -- expect: undefined-field
--- @class demo.Hooks
--- @field on_name fun(name: string): integer
local hooks = {} --- @type demo.Hooks
function hooks.on_name(name) return #name end
return { handlers, hooks }
"#,
    );
}

#[test]
fn knows_that_gsub_calls_its_function_with_strings() {
    expects(
        r#"
local upper = ('x'):gsub('x', function(char) return char:upper() end)
local wrong = ('x'):gsub('x', function(char) return char.name end) -- expect: undefined-field
return { upper, wrong }
"#,
    );
}

#[test]
fn gives_a_local_function_the_parameter_types_that_its_calls_pass() {
    expects(
        r#"
local function shout(text) return text:upper() end
return shout 'x' .. shout 'y'
"#,
    );
}

#[test]
fn does_not_let_unknown_values_through() {
    expects(
        r#"
--- @param value unknown
--- @param other unknown
--- @param want fun(count: integer)
return function(value, other, want)
  if type(value) == 'number' then print(value + 1) end
  want(value) -- expect: param-type-mismatch
  print(other.name) -- expect: need-check-unknown
end
"#,
    );
}

#[test]
fn lets_a_cast_narrow_a_type_not_replace_it() {
    expects(
        r#"
--- @param name string?
--- @param text string
return function(name, text)
  print(name --[[@as string]]:upper())
  return text --[[@as integer]] -- expect: cast-type-mismatch
end
"#,
    );
}

#[test]
fn a_variable_needs_a_result_of_the_call() {
    expects(
        r#"
--- @return integer
local function one() return 1 end
--- @param name string
--- @return integer?
--- @return string? err
local function open(name)
  if name == '' then return nil, 'no name' end
  return 1
end
--- @param cb fun(): string...
--- @param list string[]
return function(cb, list)
  local a, b = one() -- expect: unbalanced-assignments
  local c, d = open 'x'
  local e, f = 1, one()
  local g, h = cb()
  local ok, value = pcall(one)
  local first, second = unpack(list)
  c, d = one() -- expect: unbalanced-assignments
  local later, unset = nil
  print(a, b, c, d, e, f, g, h, ok, value, first, second, later, unset)
end
"#,
    );
}

#[test]
fn a_comment_describes_a_short_function_like_any_other_function() {
    expects(
        r#"
--- @param text string
--- @return integer
local size = text -> #text
size(5) -- expect: param-type-mismatch
--- @param text string
--- @return integer
const wrong = |text| -> text -- expect: return-type-mismatch
--- @param text string
const show = text -> do print(text:upper()) end
show(5) -- expect: param-type-mismatch
--- @param name string -- expect: undefined-doc-param
--- @param text string
const other = text -> text
local M = {
  --- @param text string
  --- @return integer
  size = text -> #text,
}
M.size(5) -- expect: param-type-mismatch
--- @param text string
--- @return integer
M.length = text -> #text
M.length(5) -- expect: param-type-mismatch
--- @param text string
--- @return fun(count: integer): string
const repeated = text -> count -> text:rep(count)
repeated('a')('b') -- expect: param-type-mismatch
--- @param text string
--- @return integer
return text -> text, wrong, other -- expect: return-type-mismatch
"#,
    );
}

#[test]
fn checks_what_a_short_function_returns() {
    expects(
        r#"
--- @param label fun(name: string): string
--- @param done? fun(name: string)
--- @param point? fun(): { x: integer, next?: fun(count: integer) }
local function each(label, done, point) print(label 'a', done, point) end
each(_ -> 5) -- expect: return-type-mismatch
each(name -> print(name)) -- expect: return-type-mismatch
each(name -> name:upper(), name -> #name)
each(name -> name, name -> print(name))
each(name -> name, nil, || -> { x = 1, next = count -> print(count + 1) })
each(name -> name, nil, || -> { x = 'a' }) -- expect: assign-type-mismatch
"#,
    );
}

#[test]
fn a_body_has_to_take_the_arguments_of_each_overload() {
    expects(
        r#"
--- @param text string
--- @overload fun()
local function shout(text) print(text:upper()) end -- expect: need-check-nil
shout()
"#,
    );
    expects(
        r#"
--- @param text string
--- @overload fun(text: integer)
local function shout(text) print(text:upper()) end -- expect: undefined-field
shout(5)
"#,
    );
}

#[test]
fn a_return_has_to_give_all_the_values_of_one_return_overload() {
    expects(
        r#"
--- @return_overload integer
--- @return_overload nil, string
local function read() return nil end -- expect: return-type-mismatch
local size, problem = read()
if size == nil then print(#problem) end
"#,
    );
}

#[test]
fn a_body_runs_with_the_arguments_of_each_overload() {
    expects(
        r#"
--- @class demo.Box
--- @field items string[]
local Box = {}
Box.__index = Box
--- @param key string
--- @param value string
--- @overload fun(self: demo.Box, all: string[])
function Box:set(key, value)
  if type(key) == 'table' then
    self.items = key
    return
  end
  table.insert(self.items, key .. value)
end
--- @param key string
--- @overload fun(self: demo.Box, all: string[])
function Box:show(key) print(key:upper(), self.items[1]) end -- expect: undefined-field

--- @param list string[]
--- @param at integer|string
--- @param value? string
--- @overload fun(list: string[], value: string)
local function put(list, at, value)
  if value == nil then
    at, value = #list + 1, at --[[@as string]]
  end
  table.insert(list, at --[[@as integer]], value)
end

--- @param x string|integer
--- @return string|integer
--- @overload fun(x: string): string
--- @overload fun(x: integer): integer
local function same(x)
  if type(x) == 'string' then return x:upper() end
  return x + 1
end
--- @param x string|integer
--- @return string|integer
--- @overload fun(x: string): string
--- @overload fun(x: integer): string
local function text(x)
  if type(x) == 'string' then return x:upper() end
  return x + 1 -- expect: return-type-mismatch
end
return { Box, put, same, text }
"#,
    );
}

#[test]
fn a_return_may_hold_values_that_can_fit_a_return_overload() {
    expects(
        r#"
--- @param text string
--- @return_overload integer
--- @return_overload nil, string
return function(text)
  local size = tonumber(text) and 1
  local problem = nil --- @type string?
  if not size then problem = 'no number' end
  return size, problem
end
"#,
    );
}

#[test]
fn a_test_of_the_metatable_leaves_the_other_types() {
    expects(
        r#"
--- @class demo.Task
--- @field name string
local Task = {}
Task.__index = Task
function Task:run() print(self.name) end
--- @class demo.Base
local Base = {}
Base.__index = Base
function Base:run() print(self) end
--- @class demo.Child: demo.Base
--- @param x demo.Task|fun()
--- @param y demo.Base|fun()
return function(x, y)
  if getmetatable(x) == Task then print(x.name) else x() end
  if getmetatable(y) ~= Base then y() end -- expect: call-non-callable
end
"#,
    );
}

#[test]
fn a_loop_can_call_what_a_call_can() {
    expects(
        r#"
--- @class demo.Plain
local Plain = {}
--- @class demo.Each
--- @overload fun(): string?
local Each = setmetatable({}, { __call = function() return nil end })

--- @param t table -- expect: bare-type
--- @param f function -- expect: bare-type
--- @param n integer
return function(t, f, n)
  t() -- expect: call-non-callable
  for item in t do print(item) end -- expect: call-non-callable
  f()
  for item in f do print(item.name) end -- expect: need-check-unknown
  Each()
  for item in Each do print(item:upper()) end
  Plain() -- expect: call-non-callable
  for item in Plain do print(item) end -- expect: call-non-callable
  n() -- expect: call-non-callable
  for item in n do print(item) end -- expect: call-non-callable
end
"#,
    );
}

const FILL: &str = "
local M = {}

--- @param map table<string, integer>
--- @param key string
function M.fill(map, key) map[key] = 1 end

--- @param map table<string, integer>
--- @param key string
function M.fill_later(map, key) M.fill(map, key) end

return M
";

#[test]
fn a_call_changes_no_variable_of_its_caller_that_has_the_same_number_in_another_file() {
    for call in ["fill.fill(other, 'k')", "fill.fill_later(other, 'k')"] {
        // The numbers of the variables follow from how many come before them.
        for before in 0..8 {
            let source = format!(
                "{}local fill = require 'demo.fill'
--- @param box table<string, string|integer>
--- @param other table<string, integer>
--- @return string
return function(box, other)
  box.name = 'x'
  {call}
  print(other)
  return box.name:upper()
end
",
                "print(function(_) end)\n".repeat(before)
            );
            expects_with(&source, &[("lua/demo/fill.lua", FILL)]);
        }
    }
}

#[test]
fn a_call_in_the_same_file_changes_only_the_table_that_it_writes() {
    expects(
        "
--- @param map table<string, integer>
--- @param key string
local function fill(map, key) map[key] = 1 end

--- @param box table<string, string|integer>
--- @param other table<string, integer>
--- @return string
return function(box, other)
  box.name = 'x'
  fill(other, 'k')
  return box.name:upper()
end
",
    );
}
