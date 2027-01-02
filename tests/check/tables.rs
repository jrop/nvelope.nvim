use crate::{expects, expects_with};

#[test]
fn a_comment_about_one_parameter_of_a_field_leaves_the_others_to_the_place_of_the_table() {
    expects(
        r#"
--- @class demo.Options
--- @field join fun(count: integer, name: string): string
--- @param options demo.Options
local function run(options) return options.join(1, 'x') end
print(run({
  --- @param count integer
  join = function(count, name) return name:upper() .. (count + 1) end,
}))
print(run({
  --- @param count integer
  join = function(count, name) return name + count end, -- expect: operand-type-mismatch
}))
print(run({
  --- @param count string
  join = function(count, name) return name .. count end, -- expect: assign-type-mismatch
}))
--- @param options demo.Options
return function(options)
  --- @param count integer
  options.join = function(count, name) return name:upper() .. (count + 1) end
end
"#,
    );
}

#[test]
fn lets_a_table_grow_and_knows_its_fields() {
    expects(
        r#"
local M = {}
function M.one() return M.two() + 1 end
function M.two() return 2 end
local names = {}
for _, name in ipairs { 'a', 'b' } do names[#names + 1] = name end
print(table.concat(names), M.three) -- expect: undefined-field
return M
"#,
    );
}

#[test]
fn separate_writes_give_an_empty_table_its_shape() {
    expects(
        r#"
local t = {}
t.name = 'x'
t.size = 1
print(t.name:upper(), t.size + 1)
print(t.size:upper()) -- expect: undefined-field
print(t.other) -- expect: undefined-field
local fits = t --- @type { name: string, size: integer }
local wrong = t --- @type { name: string, size: string } -- expect: assign-type-mismatch
return { fits, wrong }
"#,
    );
}

#[test]
fn a_field_holds_each_type_that_code_writes_and_right_after_a_write_only_that_one() {
    expects(
        r#"
local t = {}
t.id = 'x'
print(t.id:upper())
t.id = 1
print(t.id + 1)
print(t.id:upper()) -- expect: undefined-field
local lacks_text = t --- @type { id: integer } -- expect: assign-type-mismatch
local lacks_integer = t --- @type { id: string } -- expect: assign-type-mismatch
return { lacks_text, lacks_integer }
"#,
    );
}

#[test]
fn computed_keys_give_an_empty_table_the_types_of_a_map() {
    expects(
        r#"
--- @param words string[]
return function(words)
  local lengths = {}
  for _, word in ipairs(words) do lengths[word] = #word end
  for word, length in pairs(lengths) do
    print(word:upper(), length + 1)
    print(length:upper()) -- expect: undefined-field
  end
end
"#,
    );
}

#[test]
fn a_later_write_counts_where_code_used_the_table_before() {
    expects(
        r#"
--- @param names string[]
local function show(names) print(names[1]) end
local t = {}
show(t) -- expect: param-type-mismatch
t[1] = 5
local good = {}
show(good)
good[1] = 'x'
"#,
    );
}

#[test]
fn an_annotation_of_an_empty_table_puts_the_error_at_the_wrong_write() {
    expects(
        r#"
--- @param names string[]
local function show(names) print(names[1]) end
local names = {} --- @type string[]
show(names)
names[1] = 'x'
names[2] = 5 -- expect: assign-type-mismatch
"#,
    );
}

#[test]
fn knows_the_field_that_a_key_with_one_value_names() {
    expects(
        r#"
--- @param shape { side: integer }
local function draw(shape) return shape end
local key = (vim.fn.has 'nvim-0.12' == 1 and 'side' or 'edge') --[[@as 'side']]
draw { [key] = 1 }
draw { [key] = 'x' } -- expect: assign-type-mismatch
"#,
    );
}

#[test]
fn knows_that_a_function_may_fill_the_empty_table_that_it_gets() {
    expects(
        r#"
--- @param out { message: string }[]
local function collect(out) out[#out + 1] = { message = 'x' } end
local problems = {}
collect(problems)
if problems[1] then print(problems[1].message:upper()) end
print(problems[1].message) -- expect: need-check-nil
--- @param code string
return function(code) return ('x'):rep(tonumber(code, 16) or 0) end
"#,
    );
}

#[test]
fn follows_setmetatable_to_a_class_and_to_an_unannotated_prototype() {
    expects(
        r#"
--- @class demo.Counter
--- @field count integer
local Counter = {}
Counter.__index = Counter
--- @return demo.Counter
function Counter.new() return setmetatable({ count = 0 }, Counter) end
function Counter:add() self.count = self.count + 1 end
function Counter:bad() self.count = 'x' end -- expect: assign-type-mismatch
function Counter.broken() return setmetatable({ coun = 0 }, Counter) end -- expect: inject-field, missing-fields
Counter.new():add()
Counter.new():nope() -- expect: undefined-field

local Plain = {}
Plain.__index = Plain
function Plain.new() return setmetatable({ size = 1 }, Plain) end
function Plain:grow() return self.size + 1 end
print(Plain.new():grow() + 1)
return { Counter, Plain }
"#,
    );
}

#[test]
fn lets_a_returned_table_keep_private_fields_for_its_methods() {
    expects(
        r#"
--- @return { add: fun(self: { _count: integer }), size?: integer }
local function new()
  return { _count = 0, add = function(self) self._count = self._count + 1 end }
end
--- @return { size: integer }
local function plain() return { size = 1, _count = 0 } end -- expect: inject-field
return { new, plain }
"#,
    );
}

#[test]
fn calls_a_class_through_call() {
    expects(
        r#"
--- @class demo.Point
--- @field x integer
local Point = {}
Point.__index = Point
setmetatable(Point, {
  --- @param x integer
  --- @return demo.Point
  __call = function(_, x) return setmetatable({ x = x }, Point) end,
})
print(Point(1).x + 1)
Point 'x' -- expect: param-type-mismatch
return Point
"#,
    );
}

#[test]
fn reads_another_module_and_neovim_itself() {
    let others = [
        ("lua/demo/other.lua", r#"
return { size = 1 }
"#),
    ];
    expects_with(
        r#"
local other = require 'demo.other'
print(other.size + 1)
print(other.nope) -- expect: undefined-field
print(vim.api.nvim_buf_get_name(0):upper())
vim.api.nvim_buf_get_name 'x' -- expect: param-type-mismatch
print(vim.bo[0].buftype:upper(), vim.o.columns + 1)
print(vim.nope) -- expect: undefined-field
print(vim.treesitter.language.get_lang 'lua':upper()) -- expect: need-check-nil
require 'demo.missing' -- expect: unresolved-require
return other
"#,
        &others,
    );
}

#[test]
fn a_constructor_gives_each_key_once() {
    expects(
        r#"
local size = 'width'
return {
  width = 1,
  width = 2, -- expect: duplicate-index
  ['width'] = 3, -- expect: duplicate-index
  [size] = 4,
  'first',
  [1] = 'one', -- expect: duplicate-index
  [2] = 'two',
  inner = { width = 1 },
}
"#,
    );
}

#[test]
fn a_map_can_lack_any_key_and_a_shape_none() {
    expects(
        r#"
--- @param side 'left'|'right'
--- @param icons table<'left'|'right', string>
--- @param all { left: string, right: string }
return function(side, icons, all)
  icons = { left = '<' }
  print(icons.right:upper()) -- expect: need-check-nil
  print(icons[side]:upper()) -- expect: need-check-nil
  if icons.right then print(icons.right:upper()) end
  icons.left = nil
  icons.up = '^' -- expect: inject-field
  print(all.right:upper(), all[side]:upper())
  all = { left = '<' } -- expect: missing-fields
end
"#,
    );
}

#[test]
fn an_index_function_gives_what_it_returns() {
    expects(
        r#"
--- @class demo.Names
--- @field [string] string

local names = setmetatable({}, { __index = function() return 5 end }) --- @type demo.Names -- expect: assign-type-mismatch
print(names.first:upper())
"#,
    );
}

#[test]
fn a_write_fits_each_field_that_its_key_can_name() {
    expects(
        r#"
--- @param list (string|integer)[]
local function fill(list) list[1] = 5 end
--- @param list (string|integer)[]
local function show(list) print(list[1]) end
local pair = { 'a', 1 } --- @type [string, integer]
show(pair)
fill(pair) -- expect: param-type-mismatch

--- @param i integer
--- @param name string
--- @param size { width: string, height: integer }
local function set(i, name, size)
  pair[i] = 5 -- expect: assign-type-mismatch
  size[name] = 5
  local numbers = { 1, 2 } --- @type [integer, integer]
  numbers[i] = 5
end
set(1, 'width', { width = 'a', height = 1 })
"#,
    );
}

#[test]
fn treats_a_variable_that_holds_one_name_like_the_name() {
    expects(
        r#"
--- @class demo.Made
local Made = {}
local name = 'size'
Made[name] = function() return 1 end
print(Made.size() + 1)
print(Made.width) -- expect: undefined-field
local options, missing = { a = 1 }, 'b'
print(options[missing]) -- expect: undefined-field
print(options.b) -- expect: undefined-field
return Made
"#,
    );
}

#[test]
fn a_call_at_the_end_of_a_constructor_gives_all_its_values() {
    expects(
        r#"
--- @return string
--- @return integer
local function two() return 'a', 1 end
--- @param ok boolean
--- @return string, integer?
local function one_or_two(ok)
  if ok then return 'a', 1 end
  return 'b'
end

local pair = { two() } --- @type [string, integer]
local after = { 'x', two() } --- @type [string, string, integer]
local first = { two(), 1 } --- @type [string, integer]
local only = { (two()) } --- @type string[]
local names = { two() } --- @type string[] -- expect: assign-type-mismatch
local swapped = { two(), two() } --- @type [string, integer, integer] -- expect: assign-type-mismatch
local short = { (two()) } --- @type [string, integer] -- expect: missing-fields
local extra = { two() } --- @type [string] -- expect: inject-field
local maybe = { one_or_two(#names > 1) } --- @type [string, integer?]
--- @param ... string
local function rest(...)
  local all = { ... } --- @type string[]
  local wrong = { ... } --- @type integer[] -- expect: assign-type-mismatch
  local later = { 1, ... } --- @type integer[] -- expect: assign-type-mismatch
  return all, wrong, later
end

--- @class demo.Pair
--- @field [1] string
--- @field [2] integer
local Pair = { two() }
print(Pair[1]:upper(), Pair[2] + 1)
--- @class demo.Swapped
--- @field [1] integer
--- @field [2] integer
local Swapped = { two() } -- expect: assign-type-mismatch

local free = { two() }
print(free[1]:upper(), free[2] + 1)
return { pair, after, first, only, names, swapped, short, extra, maybe, rest, Swapped }
"#,
    );
}
