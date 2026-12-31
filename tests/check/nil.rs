use crate::{check, expects, expects_with, project};

#[test]
fn wants_a_test_before_a_value_that_may_be_nil_is_used() {
    expects(
        r#"
--- @param node demo.Node?
return function(node)
  print(node.name) -- expect: need-check-nil
end
"#,
    );
}

#[test]
fn knows_more_after_a_guard_an_early_return_an_assert_and_an_and() {
    expects(
        r#"
local M = {}
--- @param node demo.Node?
function M.guard(node) if node then print(node.name) end end
--- @param node demo.Node?
function M.early(node)
  if not node then return end
  print(node.name)
end
--- @param node demo.Node?
function M.assert(node) assert(node) print(node.name) end
--- @param node demo.Node?
function M.both(node) return node and node.next and node.next.name end
--- @param node demo.Node?
function M.loop(node) while node do print(node.name) node = node.next end end
--- @param node demo.Node?
function M.error(node) if node == nil then error 'none' end return node.name end
return M
"#,
    );
}

#[test]
fn treats_list_items_and_table_values_as_missing_until_the_code_tests_them() {
    expects(
        r#"
--- @param list string[]
--- @param map table<string, demo.Node>
return function(list, map)
  print(list[1]:upper()) -- expect: need-check-nil
  print(map.a.name) -- expect: need-check-nil
  if map.b then print(map.b.name) end
  if #list > 0 then print(list[1]:upper(), list[#list]:upper()) end
  for i = 1, #list do print(list[i]:upper()) end
  for i = 1, #list do
    print(list[i + 1]:upper()) -- expect: need-check-nil
  end
  for _, item in ipairs(list) do print(item:upper()) end
end
"#,
    );
}

#[test]
fn follows_an_index_that_code_computes() {
    expects(
        r#"
local M = {}
--- @param list string[]
--- @param i integer
function M.after(list, i)
  if not list[i + 1] then return end
  print(list[i + 1]:upper())
  i = i + 1
  print(list[i + 1]:upper()) -- expect: need-check-nil
end
--- @param list string[]
function M.last(list)
  if #list == 0 then return end
  local n = #list
  print(list[n]:upper())
  table.remove(list)
  print(list[n]:upper()) -- expect: need-check-nil
end
--- @param list string[]
function M.pushed(list)
  local n = #list
  list[#list + 1] = 'x'
  print(list[#list]:upper())
  print(list[n]:upper()) -- expect: need-check-nil
end
--- @param list string[]
--- @param i integer
--- @param j integer
function M.other(list, i, j)
  if not list[i + 1] then return end
  list[j] = nil -- expect: assign-type-mismatch
  print(list[i + 1]:upper()) -- expect: need-check-nil
end
return M
"#,
    );
}

#[test]
fn keeps_a_row_while_code_fills_its_cells() {
    expects(
        r#"
local rows = {} --- @type table<integer, table<integer, integer>>
for i = 1, 3 do
  rows[i] = {}
  for j = 1, 3 do
    rows[i][j] = i + j
  end
  print(#rows[i])
end
return rows
"#,
    );
}

#[test]
fn reads_a_field_of_value_or_as_one_that_may_be_missing() {
    expects(
        r#"
--- @param node demo.Node?
return function(node)
  local name = (node or {}).name
  print(name:upper()) -- expect: need-check-nil
  if name then print(name:upper()) end
end
"#,
    );
}

#[test]
fn lets_a_callback_see_the_variable_that_its_own_call_gives_a_value() {
    expects(
        r#"
local id
id = vim.api.nvim_create_autocmd('User', {
  callback = function() vim.api.nvim_del_autocmd(id --[[@as integer]]) end,
})
return id
"#,
    );
}

#[test]
fn forgets_what_it_knew_when_the_value_may_have_changed() {
    expects(
        r#"
local M = {}
--- @param node demo.Node
local function clear(node) node.next = nil end
--- @param node demo.Node
local function rename(node) node.name = 'x' end
--- @param node demo.Node
function M.call(node)
  if not node.next then return end
  rename(node)
  print(node.next.name)
  clear(node)
  print(node.next.name) -- expect: need-check-nil
end
--- @param a demo.Node
--- @param b demo.Node
function M.alias(a, b)
  if not a.next then return end
  b.next = nil
  print(a.next.name) -- expect: need-check-nil
end
--- @param node demo.Node
--- @param callback fun()
function M.unknown(node, callback)
  if not node.next then return end
  callback()
  print(node.next.name) -- expect: need-check-nil
end
--- @param node demo.Node?
function M.closure(node)
  if not node then return end
  local function late() return node.name end -- expect: need-check-nil
  node = nil
  return late
end
--- @param list string[]
function M.remove(list)
  for i = 1, #list do
    table.remove(list)
    print(list[i]:upper()) -- expect: need-check-nil
  end
end
return M
"#,
    );
}

#[test]
fn keeps_what_it_knew_after_an_overload_whose_body_changes_nothing() {
    expects(
        r#"
--- @param ... any -- expect: explicit-any
--- @return integer
--- @overload fun(low: integer, high: integer): integer
local function count(...) return select('#', ...) end

--- @param node demo.Node
return function(node)
  if not node.next then return end
  print(count(1, 2), node.next.name)
  count('low', 2) -- expect: param-type-mismatch
end
"#,
    );
}

#[test]
fn checks_the_fallback_for_a_function_that_an_older_neovim_lacks() {
    expects(
        r#"
--- @param bytes string
local function send(bytes) return bytes end
local M = {}
function M.guard()
  if vim.api.nvim_buf_set_lines then return end
  send(1) -- expect: param-type-mismatch
end
function M.compared()
  if vim.api.nvim_buf_set_lines ~= nil then return end
  send(2) -- expect: param-type-mismatch
end
function M.negated()
  if not vim.api.nvim_buf_set_lines then send(3) end -- expect: param-type-mismatch
end
function M.module()
  if vim.treesitter then return end
  send(4) -- expect: param-type-mismatch
end
return M
"#,
    );
}

#[test]
fn knows_that_a_default_is_never_missing() {
    expects(
        r#"
local DEFAULT = 5
--- @param ttl integer?
return function(ttl)
  local kept = ttl == nil and DEFAULT or ttl
  return kept + 1
end
"#,
    );
}

#[test]
fn gives_a_table_behind_an_and_or_an_or_the_type_of_its_parameter() {
    expects(
        r#"
--- @param roles table<string, 'entry'|'library'>
local function link(roles) return roles end
--- @param id string?
return function(id)
  link(id and { [id] = 'entry' } or {})
  link(id and { [id] = 'other' } or {}) -- expect: assign-type-mismatch
end
"#,
    );
}

#[test]
fn gives_a_function_the_parameter_types_of_the_variable_that_it_fills() {
    expects(
        r#"
local shout --- @type fun(text: string): string
function shout(text) return text:upper() end
function shout(text) return #text end -- expect: return-type-mismatch
return shout
"#,
    );
}

#[test]
fn defines_a_method_on_a_class_whose_variable_was_cast_to_be_callable_too() {
    expects(
        r#"
--- @class Pos
--- @field row integer
local Pos = {}

--- @cast Pos Pos & fun(row: integer): Pos

--- @return string
function Pos.name() return 'pos' end

return Pos.name() .. Pos(1).row + Pos.name -- expect: operand-type-mismatch
"#,
    );
}

#[test]
fn leaves_the_type_of_a_generic_argument_behind_an_or_to_its_value() {
    expects(
        r#"
--- @param rows { subrs?: string[] }[]?
--- @param subrs string[]
return function(rows, subrs)
  return vim.tbl_map(function(row) return #(row.subrs or {}) end, rows or { { subrs = subrs } })
end
"#,
    );
}

#[test]
fn chooses_an_overload_by_the_value_of_an_argument_with_an_or() {
    expects(
        r#"
--- @generic T
--- @param next fun(state: integer): T
--- @return T
--- @overload fun<T>(list: T[]): T
local function first(next)
  if type(next) == 'table' then return assert(next[1]) end
  return next(1)
end
--- @param names string[]?
return function(names)
  print(first(names or {}):upper())
  print(first(names or {}) + 1) -- expect: operand-type-mismatch
end
"#,
    );
}

#[test]
fn applies_a_cast_that_stands_above_a_blank_line() {
    expects(
        r#"
--- @param value string?
return function(value)
  --- @cast value string

  print(value:upper())
end
"#,
    );
}

#[test]
fn knows_the_last_item_of_a_list_that_has_a_first_one() {
    expects(
        r#"
--- @param names string[]
return function(names)
  local first = names[1]
  if not first then return end
  print(first:upper(), names[#names]:upper())
  print(names[2]:upper()) -- expect: need-check-nil
end
"#,
    );
}

#[test]
fn knows_the_items_after_those_of_another_list() {
    expects(
        r#"
--- @param given string[]
--- @param names string[]
--- @param from integer
return function(given, names, from)
  for i = #given + 1, #names do print(names[i]:upper()) end
  for i = #given, #names do print(names[i]:upper()) end -- expect: need-check-nil
  for i = from, #names do print(names[i]:upper()) end -- expect: need-check-nil
end
"#,
    );
}

#[test]
fn keeps_a_guard_in_a_loop_that_only_assigns_tested_values() {
    expects(
        r#"
local M = {}
--- @param node demo.Node?
function M.kept(node)
  if not node then return end
  for _ = 1, 3 do
    print(node.name)
    local after = node.next
    if after then node = after end
  end
end
--- @param node demo.Node?
function M.lost(node)
  if not node then return end
  for _ = 1, 3 do
    print(node.name) -- expect: need-check-nil
    node = node.next
  end
end
return M
"#,
    );
}

#[test]
fn keeps_what_a_call_and_its_error_say_after_an_and() {
    expects(
        r#"
local ok, info = pcall(vim.api.nvim_get_hl, 0, { name = 'Normal' })
local bg = ok and info and info.bg
print(bg and bg + 1)
print(info.bg) -- expect: need-check-unknown
if ok then print(info.bg) end
return bg
"#,
    );
}

#[test]
fn keeps_what_it_knew_in_a_closure_over_a_variable_that_no_longer_changes() {
    expects(
        r#"
--- @param node demo.Node?
return function(node)
  node = node or { name = 'x' }
  return function() return node.name end
end
"#,
    );
}

#[test]
fn links_the_values_that_one_call_returns() {
    expects(
        r#"
local M = {}
function M.pcall()
  local ok, value = pcall(function() return 'x' end)
  if ok then return value:upper() end
end
function M.open()
  local file, err = io.open 'x'
  if not file then error('cannot open: ' .. err) end
  return file:read '*a':upper()
end
--- @param text string
function M.match(text)
  local name, pos = text:match '^(%a+)()'
  if not name then return end
  return name:upper(), pos + 1
end
return M
"#,
    );
}

#[test]
fn links_a_value_to_its_error_only_when_the_declaration_does() {
    expects(
        r#"
local M = {}
--- @param read fun(callback: fun(err: string?, data: string?))
function M.read(read)
  read(function(err, data)
    if not err then print(#data) end -- expect: need-check-nil
  end)
end
--- @param name string
--- @return string? path
--- @return string? err
function M.find(name)
  if name == '' then return nil end
  return name
end
function M.use()
  local path, err = M.find 'x'
  if not path then print(#err) end -- expect: need-check-nil
end
--- @param name string
--- @return_overload string
--- @return_overload nil, string
function M.stated(name)
  if name == '' then return nil, 'no name' end
  return name
end
function M.use_stated()
  local path, problem = M.stated 'x'
  if not path then print(#problem) end
end
function M.library()
  local chunk, a = loadstring 'x'
  if not chunk then print(#a) end
  local loaded, b = loadfile 'x'
  if not loaded then print(#b) end
  local found, c = package.searchpath('x', package.path)
  if not found then print(#c) end
  local file = assert(io.open 'x')
  local at, d = file:seek 'end'
  if not at then print(#d) end
  local written, e = file:write 'x'
  if not written then print(#e) end
end
return M
"#,
    );
}

#[test]
fn links_the_parameters_of_a_callback_that_a_union_of_functions_lists() {
    expects(
        r#"
local M = {}
--- @param cb fun(err: string)|fun(err: nil, node: demo.Node)
function M.read(cb)
  cb 'failed'
  cb(nil, { name = 'x' })
  cb(nil) -- expect: param-type-mismatch
end
M.read(function(err, node)
  if err then return print(#err) end
  print(#node.name)
end)
M.read(function(err, node)
  if not node then return print(#err) end
  print(#node.name)
end)
M.read(function(_, node)
  print(node.name) -- expect: need-check-nil
end)
return M
"#,
    );
}

#[test]
fn links_the_parameters_of_a_callback_that_the_overloads_of_a_class_list() {
    expects(
        r#"
local M = {}
--- @class demo.Callback
--- @overload fun(err: string)
--- @overload fun(err: nil, node: demo.Node)

--- @param cb demo.Callback
function M.read(cb)
  cb 'failed'
  cb(nil, { name = 'x' })
  cb(nil) -- expect: param-type-mismatch
end
M.read(function(err, node)
  if err then return print(#err) end
  print(#node.name)
end)
M.read(function(_, node)
  print(node.name) -- expect: need-check-nil
end)
return M
"#,
    );
}

#[test]
fn asks_a_callback_to_take_each_call_that_its_type_lists() {
    expects(
        r#"
local M = {}
--- @class demo.Callback
--- @overload fun(err: string)
--- @overload fun(err: nil, node: demo.Node)

--- @class demo.Named: demo.Callback
--- @field name string

--- @param cb demo.Callback
function M.class(cb) cb 'failed' end
--- @param cb fun(err: string)|fun(err: nil, node: demo.Node)
function M.union(cb) M.class(cb) end
--- @param cb demo.Named
function M.named(cb) M.union(cb) end

--- @param err string
local function only_error(err) print(#err) end
--- @param err string?
--- @param node demo.Node?
local function both(err, node) print(err, node) end
M.class(only_error) -- expect: param-type-mismatch
M.union(only_error) -- expect: param-type-mismatch
M.class(both)
M.union(both)
M.named(both) -- expect: param-type-mismatch
return M
"#,
    );
}

#[test]
fn links_the_parameters_of_a_callback_through_an_alias_with_a_type_parameter() {
    expects(
        r#"
local M = {}
--- @alias demo.Result<T> fun(err: string)|fun(err: nil, result: T)

--- @param cb demo.Result<demo.Node>?
function M.read(cb)
  if type(cb) == 'function' then cb(nil, { name = 'x' }) end
end
M.read(function(err, node)
  if err then return print(#err) end
  print(#node.name)
  print(node.nope) -- expect: undefined-field
end)

--- @generic T
--- @param item T
--- @param cb fun(err: string)|fun(err: nil, result: T)
function M.give(item, cb) cb(nil, item) end
M.give('x', function(err, text)
  if err then return print(#err) end
  print(#text)
end)
return M
"#,
    );
}

#[test]
fn keeps_the_link_in_a_closure_over_variables_that_no_longer_change() {
    expects(
        r#"
--- @param cb fun(err: string)|fun(err: nil, node: demo.Node)
local function read(cb) cb(nil, { name = 'x' }) end
read(function(err, node)
  vim.schedule(function()
    if err then return print(#err) end
    print(#node.name)
  end)
end)
read(function(err, node)
  vim.schedule(function()
    if err then return end
    print(node.name) -- expect: need-check-nil
  end)
  err = nil
end)
return read
"#,
    );
}

#[test]
fn passes_linked_values_on_to_a_function_that_takes_each_combination() {
    expects(
        r#"
--- @alias demo.Callback fun(err: string)|fun(err: nil, node: demo.Node)

--- @param cb demo.Callback
local function read(cb) cb(nil, { name = 'x' }) end
--- @param cb demo.Callback
--- @param err string?
--- @param node demo.Node?
local function forward(cb, err, node)
  read(cb)
  read(function(e, n) cb(e, n) end)
  read(function(e, n) cb(n and 'x', e) end) -- expect: param-type-mismatch, param-type-mismatch
  cb(err, node) -- expect: param-type-mismatch, param-type-mismatch
end
return forward
"#,
    );
}

#[test]
fn solves_a_type_parameter_from_any_call_that_a_callback_takes() {
    expects(
        r#"
--- @generic T
--- @param cb fun(err: string)|fun(err: nil, result: T)
--- @return T[]
local function results(cb)
  local out = {}
  cb 'x'
  print(cb)
  return out
end
--- @param err string?
--- @param node demo.Node?
local function done(err, node) print(err, node) end
for _, node in ipairs(results(done)) do
  print(node.name)
  print(node.nope) -- expect: undefined-field
end
return results
"#,
    );
}

#[test]
fn lets_a_function_stand_in_for_a_definition_with_overloads() {
    expects(
        r#"
local saved = vim.fn.stdpath
vim.fn.stdpath = function(what) return what == 'cache' and '/tmp' or saved(what) end
return saved
"#,
    );
}

#[test]
fn keeps_functions_with_different_returns_apart_in_a_union() {
    expects(
        r#"
local M = {}
--- @param make fun(): string|fun(n: integer): string
function M.nested(make) return make() end
--- @param make (fun(n: integer): string)|(fun(n: string): integer)
function M.apart(make) return make end
--- @param n integer
--- @return string
local function text(n) return ('x'):rep(n) end
M.apart(text)
return M
"#,
    );
}

#[test]
fn keeps_the_literal_type_that_a_comment_gives_a_field_also_in_other_files() {
    let others = [
        ("lua/demo/a.lua", r#"
local M = {}
--- @type true
M.assigned = true
M.guessed = true
M.nested = {
  --- @type 1
  one = 1,
}
--- @class demo.Class
local Class = {
  --- @type 1
  one = 1,
}
--- @type true
Class.assigned = true
Class.guessed = true
M.Class = Class
return M
"#),
    ];
    expects_with(
        r#"
local a = require 'demo.a'
--- @param _on true
--- @param _one 1
local function takes(_on, _one) end
takes(a.assigned, a.nested.one)
takes(a.guessed, 1) -- expect: param-type-mismatch
takes(a.Class.assigned, a.Class.one)
takes(a.Class.guessed, 1) -- expect: param-type-mismatch
"#,
        &others,
    );
}

#[test]
fn names_every_call_that_a_callback_has_to_take() {
    let source = r#"
--- @param cb fun(err: string)|fun(err: nil, count: integer)
local function read(cb) cb(nil, 1) end
--- @param err string
local function failed(err) print(#err) end
read(failed)
return read
"#;
    let folder = project(&[("lua/demo/init.lua", source)]);
    let messages: Vec<String> = check(&folder.0).into_iter().map(|finding| finding.message).collect();
    let wanted = "expected `fun(err: string)|fun(err: nil, count: integer)` but found `fun(err: string)`";
    assert_eq!(messages, [wanted]);
}

#[test]
fn forgets_the_fields_of_a_variable_that_a_loop_assigns() {
    expects(
        r#"
--- @param node demo.Node
return function(node)
  if not node.next then return end
  while true do
    print(node.next.name) -- expect: need-check-nil
    node = node.next or node
  end
end
"#,
    );
}

#[test]
fn a_write_needs_a_key() {
    expects(
        r#"
--- @param t table<string, integer>
--- @param key? string
--- @param other? string
return function(t, key, other)
  print(t[key])
  t[key] = 1 -- expect: need-check-nil
  return { [other] = 1 } -- expect: need-check-nil
end
"#,
    );
}

#[test]
fn a_call_in_a_condition_undoes_the_tests_before_it() {
    expects(
        r#"
local M = {}
--- @type string?
local held = 'x'
local function drop() held = nil return true end
local function keep() return true end

function M.both() if held and drop() then print(held:upper()) end end -- expect: need-check-nil
function M.neither()
  if not held or not drop() then return end
  print(held:upper()) -- expect: need-check-nil
end
function M.loop()
  while held and drop() do print(held:upper()) end -- expect: need-check-nil
end
function M.named()
  local is_held = held and drop()
  if is_held then print(held:upper()) end -- expect: need-check-nil
end
function M.later() if drop() and held then print(held:upper()) end end
function M.kept() if held and keep() then print(held:upper()) end end

--- @type { cur: string? }
local state = { cur = 'x' }
local function clear() state.cur = nil return true end
function M.field() if state.cur and clear() then print(state.cur:upper()) end end -- expect: need-check-nil
function M.valid(win) if state.cur and vim.api.nvim_win_is_valid(0) then print(state.cur:upper(), win) end end -- expect: missing-param-type
return M
"#,
    );
}

#[test]
fn a_write_with_a_computed_key_undoes_the_tests_of_the_fields_that_it_can_reach() {
    expects(
        r#"
local M = {}
--- @class demo.Pair
--- @field left string?
--- @field right string?
--- @field size integer?

--- @param pair demo.Pair
--- @param side 'left'|'right'
function M.named(pair, side)
  if not pair.left or not pair.size then return end
  pair[side] = nil
  print(pair.size + 1)
  print(pair.left:upper()) -- expect: need-check-nil
end

--- @param pair demo.Pair
--- @param side 'left'|'right'
local function clear(pair, side) pair[side] = nil end
--- @param pair demo.Pair
function M.called(pair)
  if not pair.left then return end
  clear(pair, 'left')
  print(pair.left:upper()) -- expect: need-check-nil
end

--- @param map table<string, string>
--- @param other table<string, string>
--- @param key string
function M.map(map, other, key)
  if not map.a or not other.a then return end
  map[key] = nil
  print(other.a:upper())
  print(map.a:upper()) -- expect: need-check-nil
end
return M
"#,
    );
}

#[test]
fn a_write_with_a_computed_key_may_change_a_field_that_the_table_started_with() {
    expects(
        r#"
local M = {}
--- @param t table<string, integer?>
--- @param k string
local function clear(t, k) t[k] = nil end
--- @param t table<string, integer|string>
--- @param k string
local function set(t, k) t[k] = 's' end
--- @param t table<string, integer>
local function show(t) print(t.x) end

--- @param k string
function M.own(k)
  local t = { x = 1 }
  print(t.x + 1)
  t[k] = nil
  print(t.x + 1) -- expect: need-check-nil
end

--- @param k string
function M.other_type(k)
  local t = { x = 1 }
  t[k] = 's'
  print(t.x + 1) -- expect: operand-type-mismatch
end

function M.called()
  local t, u, box = { x = 1 }, { x = 1 }, { t = { x = 1 } }
  clear(t, 'x')
  print(t.x + 1) -- expect: need-check-nil
  set(u, 'x')
  print(u.x + 1) -- expect: operand-type-mismatch
  clear(box.t, 'x')
  print(box.t.x + 1) -- expect: need-check-nil
end

function M.kept()
  local t, u = { x = 1 }, { x = 1 }
  show(t)
  clear(u, 'y')
  print(t.x + 1)
  u.x = 2
  print(u.x + 1)
  u = { x = 3 }
  print(u.x + 1)
end
return M
"#,
    );
}

#[test]
fn a_write_ends_what_was_known_about_each_table_that_can_be_the_written_one() {
    expects(
        r#"
local M = {}
--- @param t table<integer, string|number>
--- @param rows boolean[][]
--- @param k integer
function M.item(t, rows, k)
  if type(t[1]) ~= 'string' or not rows[1] or not rows[1][1] then return end
  t[k] = 42
  local row = rows[1][1] --- @type boolean
  print(row)
  print(t[1]:upper()) -- expect: undefined-field
end

--- @generic T
--- @param list T[]
--- @param value T
local function set(list, value) list[1] = value end
--- @param list ('a'|'b')[]
function M.generic(list)
  if list[1] ~= 'a' then return end
  set(list, 'b')
  local first = list[1] --- @type 'a'? -- expect: assign-type-mismatch
  print(first)
end

--- @class demo.Name
--- @field value string?
--- @class demo.Count
--- @field value integer?
--- @param name demo.Name
--- @param count demo.Count
--- @param other demo.Name
function M.field(name, count, other)
  if not name.value then return end
  count.value = 1
  print(name.value:upper())
  count.value = nil
  print(name.value:upper())
  other.value = nil
  print(name.value:upper()) -- expect: need-check-nil
end
return M
"#,
    );
}

#[test]
fn a_call_keeps_what_is_known_when_the_function_only_writes_a_table_that_it_makes() {
    expects(
        r#"
local M = {}
--- @class demo.Bag
--- @field name string?
--- @field items string[]
local Bag = {}
Bag.__index = Bag

--- @return demo.Bag
function Bag.new()
  local self = setmetatable({ items = {} }, Bag)
  self.name = nil
  return self
end

local function own()
  local list = {} --- @type string[]
  table.remove(list)
  return list
end

--- @param given string[]
local function given_too(given)
  local list = given
  table.remove(list)
end

--- @param given string[]
local function given_later(given)
  local list = {} --- @type string[]
  list = given
  table.remove(list)
end

local shared = { 'a' } --- @type string[]
local function around() table.remove(shared) end

--- @param bag demo.Bag
--- @param list string[]
function M.run(bag, list)
  if not bag.name or not list[1] then return end
  Bag.new()
  own()
  print(bag.name:upper(), list[1]:upper())
  given_too(list)
  print(list[1]:upper()) -- expect: need-check-nil
end

--- @param list string[]
function M.later(list)
  if not list[1] or not shared[1] then return end
  given_later(list)
  print(list[1]:upper()) -- expect: need-check-nil
end

function M.around()
  if not shared[1] then return end
  around()
  print(shared[1]:upper()) -- expect: need-check-nil
end
return M
"#,
    );
}

#[test]
fn a_call_that_puts_another_table_in_a_field_ends_what_was_known_inside_it() {
    expects(
        r#"
local M = {}
--- @class demo.Cache
--- @field list string[]
--- @field size integer?

--- @param cache demo.Cache
local function reset(cache) cache.list = {} end
--- @param cache demo.Cache
local function count(cache) cache.size = #cache.list end

--- @param cache demo.Cache
function M.run(cache)
  if #cache.list == 0 then return end
  local list = cache.list
  if not list[1] or not cache.list[1] then return end
  count(cache)
  print(cache.list[1]:upper())
  reset(cache)
  print(list[1]:upper())
  print(cache.list[1]:upper()) -- expect: need-check-nil
end
return M
"#,
    );
}

#[test]
fn a_sort_keeps_every_item_but_may_move_each_one() {
    expects(
        r#"
--- @param names string[]
return function(names)
  if #names == 0 or names[1] ~= 'b' then return end
  local first = names[1] --- @type 'b'
  table.sort(names)
  print(first, names[1]:upper(), names[#names]:upper())
  local now = names[1] --- @type 'b' -- expect: assign-type-mismatch
  table.remove(names)
  print(now, names[1]:upper()) -- expect: need-check-nil
end
"#,
    );
}

#[test]
fn a_call_gives_an_outside_variable_what_the_function_always_leaves_in_it() {
    expects(
        r#"
local M = {}
local size --- @type integer?
--- @param by integer
local function set(by) size = by end
--- @param by integer
local function set_once(by)
  if not size then size = by end
end
--- @param by integer
local function set_large(by)
  if by > 1 then size = by end
end
--- @param by integer?
local function clear(by) size = nil; print(by) end
--- @param run fun()
local function set_and_run(run)
  size = 1
  run()
end
set(1)
print(size + 1)
size = nil
set_once(1)
print(size + 1)

function M.set() set(1); print(size + 1) end
function M.set_once() set_once(1); print(size + 1) end
function M.set_large() set_large(1); print(size + 1) end -- expect: need-check-nil
function M.set_and_run() set_and_run(clear); print(size + 1) end -- expect: need-check-nil
--- @param is_set boolean
function M.either(is_set)
  (is_set and set or clear)(1)
  print(size + 1) -- expect: need-check-nil
end

--- @param other { set: fun() }
function M.counter(other)
  local count --- @type integer?
  local function start() count = 1 end
  if other then other.set() else start() end
  print(count + 1) -- expect: need-check-nil
  return { set = start }
end
return M
"#,
    );
}

#[test]
fn an_index_up_to_the_length_is_in_the_list_only_when_it_is_above_0() {
    expects(
        r#"
local M = {}
--- @param t string[]
--- @param i integer
function M.tested(t, i)
  if i <= #t then print(t[i]:upper()) end -- expect: need-check-nil
  if i > 0 and i <= #t then print(t[i]:upper()) end
  if 1 <= i and #t >= i then print(t[i]:upper()) end
  if i >= 0 and i <= #t then print(t[i]:upper()) end -- expect: need-check-nil
  if i < 1 or i > #t then return end
  print(t[i]:upper())
  i = i - 1
  if i <= #t then print(t[i]:upper()) end -- expect: need-check-nil
end

--- @param t string[]
--- @param from integer
function M.loops(t, from)
  local i = 1
  while i <= #t do
    print(t[i]:upper())
    if t[i] == 'x' then i = i + 2 else i += 1 end
  end
  local j = 1
  while j <= #t do
    print(t[j]:upper()) -- expect: need-check-nil
    j = t[1] == 'x' and j - 1 or 5
  end
  local a, b = 1, from
  while a <= #t do
    print(t[a]:upper()) -- expect: need-check-nil
    a, b = b, b - 1
  end
  for k = 1, 10 do
    if k <= #t then print(t[k]:upper()) end
  end
  for k = from, 10 do
    if k <= #t then print(t[k]:upper()) end -- expect: need-check-nil
  end
end

--- @class demo.Reader
--- @field at integer
--- @field lines string[]

--- @param reader demo.Reader
local function back(reader) reader.at = reader.at - 1 end
--- @param reader demo.Reader
function M.field(reader)
  reader.at = 1
  while reader.at <= #reader.lines do
    print(reader.lines[reader.at]:upper())
    reader.at = reader.at + 1
  end
  if reader.at < 1 then return end
  back(reader)
  if reader.at <= #reader.lines then
    print(reader.lines[reader.at]:upper()) -- expect: need-check-nil
  end
end
return M
"#,
    );
}

#[test]
fn a_value_from_a_guarded_call_proves_that_nothing_skipped_the_call() {
    expects(
        r#"
--- @class demo.Item
--- @field next demo.Item?
--- @field run (fun(self: demo.Item): string?)?
local M = {}
--- @param s string?
--- @param item demo.Item?
function M.calls(s, item)
  if s?.:lower() == 'y' then print(s:upper()) end
  if s?.:lower() then print(s:upper()) end
  if s?.:lower() ~= nil then print(s:upper()) end
  if item?.next?.run?.(item.next) == 'a' then print(item.next) end
  local low = s?.:lower()
  if low == 'y' then print(s:upper()) end
  if s?.:lower() ~= 'y' then print(s:upper()) end -- expect: need-check-nil
  if s?.:lower() == nil then return end
  print(s:upper())
end

--- @param item demo.Item?
function M.changed(item)
  local function drop() item = nil; return true end
  if item?.next?.run?.(item) and drop() then print(item.next) end -- expect: need-check-nil
end
return M
"#,
    );
}

#[test]
fn a_test_in_a_variable_tells_what_each_part_of_it_says() {
    expects(
        r#"
--- @param node demo.Node
--- @param other demo.Node?
return function(node, other)
  local both = node.next ~= nil and other ~= nil
  if both then print(node.next.name, other.name) end
  if not both then return print(other.name) end -- expect: need-check-nil
  node.next = nil
  if both then
    print(other.name)
    print(node.next.name) -- expect: need-check-nil
  end
  return node.name
end
"#,
    );
}

#[test]
fn the_error_of_a_failed_call_is_unknown_where_the_call_may_have_worked() {
    expects(
        r#"
local ok, info = pcall(vim.api.nvim_get_hl, 0, { name = 'Normal' })
if ok then print(info.bg) else print(info.reason) end
print(info.bg) -- expect: need-check-unknown
"#,
    );
}

#[test]
fn a_call_in_a_loop_condition_undoes_the_tests_before_it() {
    expects(
        r#"
--- @return boolean
return function()
  local text = os.getenv 'HOME'
  local function drop()
    text = os.getenv 'USER'
    return math.random() > 0.5
  end
  while text and drop() do
    print(text:upper()) -- expect: need-check-nil
  end
  local size = (text and drop()) and #text or 0 -- expect: need-check-nil
  return not (text and drop()) or text:upper() == 'A' or size == 1 -- expect: need-check-nil
end
"#,
    );
}

#[test]
fn a_condition_runs_once_however_deep_it_is() {
    // Were each level to run twice, this would never end.
    let deep = (0..40).fold("a".to_string(), |inner, _| format!("(count({inner}) == 1 and a)"));
    let source = r#"
--- @param value boolean
--- @return integer
local function count(value) return value and 1 or 0 end
--- @param a boolean
return function(a) return DEEP end
"#;
    expects(&source.replace("DEEP", &deep));
}

#[test]
fn a_nil_through_a_key_that_names_fields_can_empty_each_of_them() {
    expects(
        r#"
local t = { n = 1, s = 'a' }
for key in pairs(t) do t[key] = nil end
print(t.n + 1) -- expect: need-check-nil
print(t.s:upper()) -- expect: need-check-nil

--- @type { n: integer }
local u = { n = 1 }
for key in pairs(u) do u[key] = nil end -- expect: assign-type-mismatch
"#,
    );
}

#[test]
fn a_pass_of_a_loop_starts_with_what_the_pass_before_it_changed() {
    expects(
        r#"
--- @class demo.N
--- @field v integer?
--- @field next demo.N?

--- @return boolean
local function coin() return math.random() > 0.5 end
--- @param n demo.N
local function wipe(n) n.v = nil end

--- @param n demo.N
local function by_continue(n)
  if not n.v then return end
  for _ = 1, 3 do
    print(n.v + 1) -- expect: need-check-nil
    if coin() then n.v = nil continue end
    n.v = 2
  end
end
--- @param n demo.N
local function by_break(n)
  if not n.v then return end
  for _ = 1, 3 do
    print(n.v + 1)
    if coin() then n.v = nil break end
  end
  print(n.v + 1) -- expect: need-check-nil
end
--- @param n demo.N
local function by_return(n)
  if not n.v then return end
  while coin() do
    print(n.v + 1)
    if coin() then n.v = nil return end
  end
  print(n.v + 1)
end
--- @param n demo.N
local function by_call(n)
  if not n.v then return end
  while coin() do
    print(n.v + 1) -- expect: need-check-nil
    if coin() then wipe(n) end
  end
  print(n.v + 1) -- expect: need-check-nil
end
--- @param n demo.N
local function nested(n)
  if not n.v then return end
  for _ = 1, 2 do
    print(n.v + 1)
    for _ = 1, 2 do
      print(n.v + 1) -- expect: need-check-nil
      for _ = 1, 2 do if coin() then wipe(n) end end
    end
    n.v = 1
  end
  print(n.v + 1)
end
--- @param n demo.N
local function outer_goto(n)
  if not n.v then return end
  for _ = 1, 2 do
    print(n.v + 1) -- expect: need-check-nil
    for _ = 1, 2 do
      if coin() then n.v = nil goto next_outer end -- expect: no-goto
    end
    ::next_outer:: -- expect: no-goto
  end
end
local function repeated()
  local x = nil --- @type integer?
  repeat x = coin() and 1 or nil until x
  print(x + 1)
  local y = 1 --- @type integer?
  repeat
    print(y + 1) -- expect: need-check-nil
    y = nil
  until coin()
  print(y + 1) -- expect: need-check-nil
end
--- @param n demo.N
local function left_by_goto(n)
  while n.v == nil do
    if coin() then goto done end -- expect: no-goto
    n.v = 1
  end
  print(n.v + 1)
  ::done:: -- expect: no-goto
  print(n.v + 1) -- expect: need-check-nil
end
local function by_closure()
  local v = 1 --- @type integer?
  local function clear() v = nil end
  for _ = 1, 3 do
    print(v + 1) -- expect: need-check-nil
    clear()
  end
end
by_continue({}) by_break({}) by_return({}) by_call({})
nested({}) outer_goto({}) left_by_goto({}) repeated() by_closure()
"#,
    );
}

#[test]
fn a_goto_goes_on_at_its_label() {
    expects(
        r#"
--- @class demo.N
--- @field v integer?

--- @return boolean
local function coin() return math.random() > 0.5 end

--- @param n demo.N
local function skip(n)
  if not n.v then goto done end -- expect: no-goto
  print(n.v + 1)
  do return end
  print(n.v + 1)
  ::done:: -- expect: no-goto
  print(n.v + 1) -- expect: need-check-nil
end

--- @param n demo.N
local function pass(n)
  if not n.v then return end
  for _ = 1, 3 do
    print(n.v + 1) -- expect: need-check-nil
    if coin() then n.v = nil goto continue end -- expect: no-goto
    n.v = 2
    ::continue:: -- expect: no-goto
  end
end

skip({}) pass({})
"#,
    );
}

#[test]
fn a_function_returns_what_the_last_look_at_its_loop_shows() {
    expects(
        r#"
--- @return boolean
local function coin() return math.random() > 0.5 end

local function by_return()
  local out = 1 --- @type integer?
  for _ = 1, 3 do
    if coin() then return out end
    out = 2
  end
  return 0
end

local function by_goto()
  local out = 1 --- @type integer?
  for _ = 1, 3 do
    if coin() then goto done end -- expect: no-goto
    out = 2
  end
  ::done:: -- expect: no-goto
  return out
end

local a, b = by_return(), by_goto()
local function add() a, b = a + 1, b + 1 end
local function show() print(a + 1, b + 1) end
add()
show()
"#,
    );
}

#[test]
fn a_second_name_can_make_a_list_shorter() {
    expects(
        r#"
local names = { 'a' } --- @type string[]
local same = names
if #names > 0 then
  table.remove(same)
  print(names[1]:upper()) -- expect: need-check-nil
end
"#,
    );
}

#[test]
fn a_loop_calls_its_function() {
    expects(
        r#"
local text = { value = 'a' } --- @type { value?: string }
if text.value then
  local function take()
    local value = text.value
    text.value = nil
    return value
  end
  for _ in take do print(text.value:upper()) end -- expect: need-check-nil
end
"#,
    );
}

#[test]
fn a_length_says_nothing_after_an_item_goes_away() {
    expects(
        r#"
local M = {}
--- @param list string[]
function M.counted(list)
  local n = #list
  table.remove(list)
  if n > 0 then print(list[1]:upper()) end -- expect: need-check-nil
end
--- @param list string[]
function M.cleared(list)
  local n = #list
  list[#list] = nil
  if n > 0 then print(list[1]:upper()) end -- expect: need-check-nil
end
--- @param list string[]
--- @param run fun()
function M.runs(list, run)
  local n = #list
  run()
  if n > 0 then print(list[1]:upper()) end -- expect: need-check-nil
end
--- @param list string[]
function M.added(list)
  local n = #list
  list[#list + 1] = 'x'
  table.insert(list, 'y')
  if n > 0 then print(list[1]:upper()) end
end
return M
"#,
    );
}

#[test]
fn a_loop_reads_its_bounds_once() {
    expects(
        r#"
local M = {}
--- @param list string[]
--- @param run fun(text: string)
function M.stored(list, run)
  local n = #list
  for i = 1, n do run(list[i]) end
end
--- @param list string[]
--- @param other string[]
function M.replaced(list, other)
  for i = 1, #list do
    print(list[i]:upper()) -- expect: need-check-nil
    list = other
  end
end
return M
"#,
    );
}

#[test]
fn a_write_proves_the_last_item_when_its_key_is_the_length_or_the_number_after_it() {
    expects(
        r#"
--- @param list string[]
--- @param other string[]
--- @param at { k: integer }
--- @param i integer
return function(list, other, at, i)
  local function by_field() list[at.k] = 'x'; print(list[#list]:upper()) end -- expect: need-check-nil
  local function by_sum() list[i + 0] = 'x'; print(list[#list]:upper()) end -- expect: need-check-nil
  local function by_other() list[#other + 1] = 'x'; print(list[#list]:upper()) end -- expect: need-check-nil
  local function too_far() list[#list + 2] = 'x'; print(list[#list]:upper()) end -- expect: need-check-nil
  local function after_end() list[#list + 1] = 'x'; print(list[#list]:upper()) end
  local function before_sum() list[1 + #list] = 'x'; print(list[#list]:upper()) end
  local function at_end() list[#list] = 'x'; print(list[#list]:upper()) end
  local function stored() local n = #list + 1; list[n] = 'x'; print(list[#list]:upper()) end
  local function from_stored() local n = #list; list[n + 1] = 'x'; print(list[#list]:upper()) end
  local function in_steps() local n = #list; local next = n + 1; list[next] = 'x'; print(list[#list]:upper()) end
  return { by_field, by_sum, by_other, too_far, after_end, before_sum, at_end, stored, from_stored, in_steps }
end
"#,
    );
}

#[test]
fn a_nil_removes_the_last_item_when_its_key_is_the_length() {
    expects(
        r#"
--- @param list string[]
--- @param other string[]
--- @param i integer
return function(list, other, i)
  local function direct() list[#list] = nil end
  local function stored() local n = #list; list[n] = nil end
  local function in_steps() local n = #list + 1; list[n - 1] = nil end
  local function by_index() list[i] = nil end -- expect: assign-type-mismatch
  local function by_other() list[#other] = nil end -- expect: assign-type-mismatch
  local function before() list[#list - 1] = nil end -- expect: assign-type-mismatch
  local function after_another() local n = #list; list[#list + 1] = 'x'; list[n] = nil end -- expect: assign-type-mismatch
  local function twice() local n = #list; list[n] = nil; list[n] = nil end -- expect: assign-type-mismatch
  local function rest()
    list[#list] = nil
    if list[#list] then print(list[#list]:nope()) end -- expect: undefined-field
    print(list[#list]:upper()) -- expect: need-check-nil
  end
  return { direct, stored, in_steps, by_index, by_other, before, after_another, twice, rest }
end
"#,
    );
}

#[test]
fn a_loop_gives_the_keys_of_the_table_that_its_iterator_goes_over() {
    expects(
        r#"
--- @param map table<string, string>
--- @param other table<string, string>
--- @param list string[]
return function(map, other, list)
  for key in pairs(map) do print(map[key]:upper()) end
  for key in next, map do print(map[key]:upper()) end
  for key, value in next, map, nil do print(key:upper(), value:upper(), map[key]:upper()) end
  local each = next
  for key in each, map do print(map[key]:upper()) end
  local iter = pairs(map)
  for key in iter, map do print(map[key]:upper()) end
  local step, state = pairs(map)
  for key in step, state do print(state[key]:upper()) end
  local items = ipairs(list)
  for i in items, list, 0 do print(list[i]:upper()) end
  for key in next, other do print(map[key]:upper()) end -- expect: need-check-nil
  for key in pairs(other) do print(map[key]:upper()) end -- expect: need-check-nil
  local old = pairs(map)
  map = other
  for key in old, other do print(other[key]:upper()) end
  for key in next, map do
    map = {}
    print(map[key]:upper()) -- expect: need-check-nil
  end
  for key, value in next, list do print(key + 1, value:upper()) end
end
"#,
    );
}
