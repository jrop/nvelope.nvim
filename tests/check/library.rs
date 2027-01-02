use crate::{check, expects, project};

#[test]
fn the_values_of_a_list_that_may_be_empty_come_together() {
    expects(
        r#"
--- @param place [integer, string]|[]
return function(place)
  local size, name = unpack(place)
  print(size + 1) -- expect: need-check-nil
  if not name then return end
  print(size + 1, name:upper())
end
"#,
    );
}

#[test]
fn a_function_that_this_neovim_lacks_is_nil_where_a_test_says_so() {
    expects(
        r#"
if not vim.api.nvim_get_option_value then
  vim.api.nvim_get_option_value('tabstop', {}) -- expect: need-check-nil
end
if vim.system == nil then
  print(vim.system + 1) -- expect: need-check-nil
  return
end
vim.system({ 'ls' })
if not vim.uv then vim.uv = vim.loop end -- expect: deprecated
print(vim.uv.cwd())
"#,
    );
}

#[test]
fn neovim_functions_say_what_they_give_in_every_case() {
    expects(
        r#"
--- @param ns integer
--- @param id integer
return function(ns, id)
  if vim.in_fast_event() then return 0 end
  local mark = vim.api.nvim_buf_get_extmark_by_id(0, ns, id, { details = true })
  print(mark[1] + 1) -- expect: need-check-nil
  if not mark[1] then return 0 end
  local row, col, details = mark[1], mark[2], mark[3]
  if details then print(details.virt_text) end
  return row + col
end
"#,
    );
}

#[test]
fn a_byte_of_a_string_may_be_missing_whatever_a_test_of_its_length_says() {
    expects(
        r#"
--- @param s string
--- @param i integer
return function(s, i)
  if #s > 0 then print(s:byte() + 1) end -- expect: need-check-nil
  if i > 0 and i <= #s then print(s:byte(i) + 1) end -- expect: need-check-nil
  if i <= #s then print(s[i]) end -- expect: undefined-field
  local first, second = s:byte(1, 2)
  if first and second then print(first + second) end
  for _, byte in ipairs({ s:byte(1, -1) }) do print(byte + 1) end
  print(string.byte(s, i) + 1) -- expect: need-check-nil
end
"#,
    );
}

#[test]
fn takes_decoded_json_for_unknown_until_it_is_tested() {
    expects(
        r#"
local value = vim.json.decode '{}'
print(value.name) -- expect: need-check-unknown
if type(value) == 'string' then print(value:upper()) end
return vim.json.encode { 1 }
"#,
    );
}

#[test]
fn knows_the_functions_that_neovim_defines_inside_a_block() {
    expects(
        r#"
vim.paste({ 'text' }, -1)
vim.notify_once({}) -- expect: param-type-mismatch
local ring = vim.ringbuf(3)
ring:push(1)
vim.no_such_thing() -- expect: undefined-field
"#,
    );
}

#[test]
fn knows_the_functions_of_vim_fn_and_those_that_the_project_declares() {
    expects(
        r#"
--- @class vim.fn
--- @field Declared fun(name: string): integer
--- @field ['my#auto#load'] fun(): string

print(vim.fn.expand '%', vim.fn.nvim_get_current_buf() + 1)
print(vim.fn.Declared 'a' + 1, vim.fn['my#auto#load']():upper())
print(vim.fn.Declared(1)) -- expect: param-type-mismatch
print(vim.fn.NotDeclared()) -- expect: undefined-field
print(vim.fn.expnad '%') -- expect: undefined-field
"#,
    );
}

#[test]
fn knows_the_variables_whose_type_neovim_says_and_takes_any_other() {
    expects(
        r#"
--- @type integer
vim.g.my_count = 1
vim.b[0].my_name = 'a'
print(vim.g.my_count, vim.b.my_name, vim.w['a#b'], vim.t[1].x)
local settings = vim.g or {}
print(settings.my_font)
"#,
    );
}

#[test]
fn takes_any_name_as_a_command_of_vim_cmd() {
    expects(
        r#"
vim.cmd 'edit a.lua'
vim.cmd.MyCommand 'a.lua'
vim.cmd.edit { 'a.lua', bang = true }
vim.cmd { cmd = 'edit', args = { 'a.lua' }, bang = true }
vim.cmd(1) -- expect: param-type-mismatch
"#,
    );
}

#[test]
fn knows_the_modules_that_have_no_source() {
    expects(
        r#"
local ffi = require 'ffi'
print(ffi.C, require('luv').hrtime() + 1, require('bit').band(1, 2) + 1, require('string').rep('a', 2))
print(require('string').nope) -- expect: undefined-field
print(require 'ffi2') -- expect: unresolved-require
"#,
    );
}

#[test]
fn reads_a_global_from_the_definition_that_has_an_annotation() {
    expects(
        r#"
print(vim.empty_dict().name)
local size = vim.empty_dict() + 1 -- expect: operand-type-mismatch
print(size)
"#,
    );
}

#[test]
fn knows_the_functions_of_lua_under_another_name() {
    expects(
        r#"
local type, assert, pairs, kind_of = type, assert, pairs, type
--- @param x string|integer
--- @param y? string
--- @param z table<string, integer>
return function(x, y, z)
  if type(x) == 'string' then return x:upper() end
  local kind = kind_of(x)
  if kind == 'string' then return x:upper() end
  assert(y)
  for name in pairs(z) do print(z[name] + 1) end
  return y:upper()
end
"#,
    );
}

#[test]
fn takes_a_function_of_the_project_for_itself_whatever_its_name() {
    expects(
        r#"
--- @param x string|integer
--- @return string
local function type(x) return tostring(x) end
--- @param x string|integer
return function(x)
  if type(x) == 'string' then return x:upper() end -- expect: undefined-field
end
"#,
    );
}

#[test]
fn knows_each_item_of_a_long_list() {
    expects(
        r#"
local list = { 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20 }
print(list[20] + 1)
print(list[21]) -- expect: undefined-field
return list
"#,
    );
}

#[test]
fn keeps_every_type_that_a_variable_can_hold() {
    expects(
        r#"
local M = {}
local x = 'a'
function M.get() return x.nope end -- expect: undefined-field
function M.f1() x = { n1 = 1 } end
function M.f2() x = { n2 = 1 } end
function M.f3() x = { n3 = 1 } end
function M.f4() x = { n4 = 1 } end
function M.f5() x = { n5 = 1 } end
function M.f6() x = { n6 = 1 } end
function M.f7() x = { n7 = 1 } end
function M.f8() x = { n8 = 1 } end
function M.f9() x = { n9 = 1 } end
function M.f10() x = { n10 = 1 } end
function M.f11() x = { n11 = 1 } end
function M.f12() x = { n12 = 1 } end
function M.f13() x = { n13 = 1 } end
function M.f14() x = { n14 = 1 } end
function M.f15() x = { n15 = 1 } end
function M.f16() x = { n16 = 1 } end
function M.f17() x = { n17 = 1 } end
function M.f18() x = { n18 = 1 } end
function M.f19() x = { n19 = 1 } end
function M.f20() x = { n20 = 1 } end
function M.f21() x = { n21 = 1 } end
function M.f22() x = { n22 = 1 } end
function M.f23() x = { n23 = 1 } end
function M.f24() x = { n24 = 1 } end
function M.f25() x = { n25 = 1 } end
function M.f26() x = { n26 = 1 } end
function M.f27() x = { n27 = 1 } end
function M.f28() x = { n28 = 1 } end
function M.f29() x = { n29 = 1 } end
function M.f30() x = { n30 = 1 } end
return M
"#,
    );
}

#[test]
fn tells_a_field_from_a_variable_whatever_its_name() {
    expects(
        r#"
--- @class demo.Many
--- @field b1? string
--- @field b2? string
--- @field b3? string
--- @field b4? string
--- @field b5? string
--- @field b6? string
--- @field b7? string
--- @field b8? string
--- @field b9? string
--- @field b10? string
--- @field b11? string
--- @field b12? string
--- @field b13? string
--- @field b14? string
--- @field b15? string
--- @field b16? string
--- @field b17? string
--- @field b18? string
--- @field b19? string
--- @field b20? string
--- @field b21? string
--- @field b22? string
--- @field b23? string
--- @field b24? string
--- @field b25? string
--- @field b26? string
--- @field b27? string
--- @field b28? string
--- @field b29? string
--- @field b30? string
--- @field b31? string
--- @field b32? string
--- @field b33? string
--- @field b34? string
--- @field b35? string
--- @field b36? string
--- @field b37? string
--- @field b38? string
--- @field b39? string
--- @field b40? string
--- @param o demo.Many
--- @param n integer
return function(o, n)
  local k = n
  if not o.b1 or not o.b2 or not o.b3 or not o.b4 or not o.b5 or not o.b6 or not o.b7 or not o.b8 or not o.b9 or not o.b10 or not o.b11 or not o.b12 or not o.b13 or not o.b14 or not o.b15 or not o.b16 or not o.b17 or not o.b18 or not o.b19 or not o.b20 or not o.b21 or not o.b22 or not o.b23 or not o.b24 or not o.b25 or not o.b26 or not o.b27 or not o.b28 or not o.b29 or not o.b30 or not o.b31 or not o.b32 or not o.b33 or not o.b34 or not o.b35 or not o.b36 or not o.b37 or not o.b38 or not o.b39 or not o.b40 then return end
  n, k = n + 1, k + 1
  print(#o.b1)
  print(#o.b2)
  print(#o.b3)
  print(#o.b4)
  print(#o.b5)
  print(#o.b6)
  print(#o.b7)
  print(#o.b8)
  print(#o.b9)
  print(#o.b10)
  print(#o.b11)
  print(#o.b12)
  print(#o.b13)
  print(#o.b14)
  print(#o.b15)
  print(#o.b16)
  print(#o.b17)
  print(#o.b18)
  print(#o.b19)
  print(#o.b20)
  print(#o.b21)
  print(#o.b22)
  print(#o.b23)
  print(#o.b24)
  print(#o.b25)
  print(#o.b26)
  print(#o.b27)
  print(#o.b28)
  print(#o.b29)
  print(#o.b30)
  print(#o.b31)
  print(#o.b32)
  print(#o.b33)
  print(#o.b34)
  print(#o.b35)
  print(#o.b36)
  print(#o.b37)
  print(#o.b38)
  print(#o.b39)
  print(#o.b40)
end
"#,
    );
}

#[test]
fn keeps_what_a_test_of_a_key_says_whatever_the_key() {
    expects(
        r#"
--- @param o table<string, string>
--- @param list string[]
return function(o, list)
  if o['foo-bar'] and o[''] then print(#o['foo-bar'], #o['']) end
  if o['1'] then print(#o['1']) end
  if o['a.b'] and o.a then print(#o['a.b'], #o.a) end
  if list[1] and o['1'] then
    o['1'] = nil
    print(#list[1])
  end
  return o
end
"#,
    );
}

#[test]
fn forgets_an_item_at_any_index_when_the_list_gets_shorter() {
    expects(
        r#"
--- @param a string[]
--- @param b integer[]
--- @param rows { name?: string }[]
return function(a, b, rows)
  if not b[1] or not a[b[1]] then return end
  print(#a[b[1]])
  table.remove(a)
  print(#a[b[1]]) -- expect: need-check-nil
  local has = a[1] ~= nil
  table.remove(a)
  if has then print(#a[1]) end -- expect: need-check-nil
  if rows[1] and rows[1].name then
    table.remove(rows, 1)
    if rows[1] then print(#rows[1].name) end -- expect: need-check-nil
  end
  return a
end
"#,
    );
}

#[test]
fn knows_what_vim_spairs_walks_over() {
    expects(
        r#"
--- @param sizes table<string, integer>
return function(sizes)
  for name, size in vim.spairs(sizes) do
    print(name:upper(), size + 1)
    print(name + 1) -- expect: operand-type-mismatch
  end
end
"#,
    );
}

#[test]
fn reads_the_text_after_a_return_type_as_its_description() {
    expects(
        r#"
--- @return fun(): string? : Iterator over the names
local function names() return function() return 'a' end end
for name in names() do print(name:upper(), name + 1) end -- expect: operand-type-mismatch
for part in vim.gsplit('a b', ' ') do print(part:upper()) end

--- @param size fun(): width: integer, height: integer?
return function(size)
  local width, height = size()
  return width + height -- expect: need-check-nil
end
"#,
    );
}

#[test]
fn checks_the_arguments_of_a_constant_format() {
    expects(
        r#"
--- @param name string
--- @param count integer?
--- @param ... any -- expect: explicit-any
return function(name, count, ...)
  print(('%s has %5.2f%%'):format(name, 1), string.format('%q %c', name, 65))
  print(('%s'):format(nil), ('%-5s %p'):format({}, {}), ('%d %d'):format(...))
  print(('%d'):format(name)) -- expect: param-type-mismatch
  print(('%d'):format(count)) -- expect: param-type-mismatch
  print(string.format('%q', count)) -- expect: param-type-mismatch
  print(('%s %s'):format(name)) -- expect: missing-parameter
  print(('%s'):format(name, name)) -- expect: redundant-parameter
  print(('%y'):format(name)) -- expect: invalid-format
  print(name:format(1, 2))
end
"#,
    );
}

#[test]
fn setmetatable_needs_tables() {
    expects(
        r#"
--- @param n integer
--- @param list? string[]
--- @param object table -- expect: bare-type
--- @param meta? table -- expect: bare-type
return function(n, list, object, meta)
  setmetatable(n, {}) -- expect: param-type-mismatch
  setmetatable(list, {}) -- expect: param-type-mismatch
  setmetatable({}, n) -- expect: param-type-mismatch
  setmetatable(object, meta)
  return setmetatable({}, { __index = object })
end
"#,
    );
}

#[test]
fn a_window_that_does_not_float_has_an_empty_relative() {
    expects(
        r#"
local config = vim.api.nvim_win_get_config(0)
print(config.relative == '', config.relative == 'win')
print(config.relative == 'floating') -- expect: never-equal
"#,
    );
}

#[test]
fn a_sort_without_a_function_needs_items_that_have_an_order() {
    expects(
        r#"
--- @param nodes demo.Node[]
--- @param mixed (string|integer)[]
--- @param names string[]
return function(nodes, mixed, names)
  table.sort(names)
  table.sort({ 3, 1 })
  table.sort(nodes) -- expect: operand-type-mismatch
  table.sort(mixed) -- expect: operand-type-mismatch
  table.sort({ true, false }) -- expect: operand-type-mismatch
  table.sort(nodes, function(a, b) return a.name < b.name end)
end
"#,
    );
}

#[test]
fn a_raw_read_can_find_nothing_and_a_raw_write_must_fit() {
    expects(
        r#"
--- @param node demo.Node
--- @param map table<string, string>
--- @param key string
return function(node, map, key)
  print(rawget(node, 'name'):upper()) -- expect: need-check-nil
  print(rawget(map, key):upper()) -- expect: need-check-nil
  local name = rawget(node, 'name')
  if name then print(name + 1) end -- expect: operand-type-mismatch
  rawset(node, 'name', 'a')
  rawset(node, 'name', 5) -- expect: param-type-mismatch
  rawset(map, key, 'a')
  rawset(map, key, nil)
  rawset(map, key, 5) -- expect: param-type-mismatch
end
"#,
    );
}

#[test]
fn a_value_can_have_no_metatable() {
    expects(
        r#"
print(getmetatable({}).__index) -- expect: need-check-nil
local meta = getmetatable({})
if meta then print(meta.__index) end
print(getmetatable('').__index)
"#,
    );
}

#[test]
fn a_list_function_may_not_move_the_items_of_a_tuple() {
    expects(
        r#"
--- @param pair [string, integer]
--- @param list string[]
return function(pair, list)
  table.insert(pair, 1, 'a') -- expect: param-type-mismatch
  table.remove(pair, 1) -- expect: param-type-mismatch
  table.remove(list, 1)
  print(table.concat(pair, ','))
end
"#,
    );
}

#[test]
fn a_library_function_wants_each_argument_even_one_of_any_type() {
    expects(
        r#"
print(tostring()) -- expect: missing-parameter
print(tostring(nil))
print(vim.tbl_extend('force', {})) -- expect: missing-parameter
"#,
    );
}

#[test]
fn a_merged_table_has_the_fields_of_the_table_that_wins() {
    expects(
        r#"
--- @class demo.Options
--- @field name string
--- @field size integer
--- @field inner { wide: boolean }

--- @param defaults demo.Options
--- @param given { name?: string }
--- @param wrong { size: string }
return function(defaults, given, wrong)
  --- @type demo.Options
  local fine = vim.tbl_extend('force', defaults, given)
  print(fine.name:upper())
  print(vim.tbl_extend('force', defaults, { size = 5 }).size + 1)
  print(vim.tbl_extend('force', defaults, wrong).size + 1) -- expect: operand-type-mismatch
  print(vim.tbl_extend('keep', defaults, wrong).size + 1)
  print(vim.tbl_extend('force', defaults, { more = 1 }).more + 1)
  local deep = vim.tbl_deep_extend('force', defaults, { inner = { wide = false, high = 1 } })
  print(deep.inner.high + 1, deep.inner.wide, deep.name:upper())
  print(vim.tbl_extend('force', {}, given).name:upper()) -- expect: need-check-nil
end
"#,
    );
}

#[test]
fn a_merge_with_a_table_that_may_be_empty_may_lack_its_fields() {
    expects(
        r#"
local M = {}
--- @param given? demo.Node
function M.fill(given)
  print(vim.tbl_deep_extend('force', {}, given or {}).name:upper()) -- expect: need-check-nil
  print(vim.tbl_deep_extend('force', { name = 'a' }, given or {}).name:upper())
end
--- @param a table<string, demo.Node>
--- @param b table<string, demo.Node>
function M.maps(a, b)
  for _, node in pairs(vim.tbl_extend('force', a, b)) do
    print(node.name + 1) -- expect: operand-type-mismatch
  end
end
return M
"#,
    );
}

#[test]
fn a_value_that_a_path_of_keys_reaches_has_the_type_of_the_last_field() {
    expects(
        r#"
--- @param node demo.Node
--- @param raw unknown
return function(node, raw)
  print(vim.tbl_get(node, 'name'):upper()) -- expect: need-check-nil
  local name = vim.tbl_get(node, 'next', 'name')
  if name then print(name + 1) end -- expect: operand-type-mismatch
  print(vim.tbl_get(node, 'next', 'next', 'name'):upper()) -- expect: need-check-nil
  print(vim.tbl_get(node, 'next', 'next', 'next', 'name'):upper()) -- expect: need-check-nil
  local far = vim.tbl_get(node, 'next', 'next', 'next', 'next', 'name')
  print(far:upper(), raw) -- expect: need-check-unknown
end
"#,
    );
}

#[test]
fn a_vim_variable_needs_a_test_before_it_is_used() {
    expects(
        r#"
vim.g.my_name = 'a'
print(vim.g.other:upper()) -- expect: need-check-unknown
if type(vim.g.other) == 'string' then print(vim.g.other:upper()) end
if vim.g.other then print 'set' end
print((vim.g.colors_name or 'default'):upper())
print(vim.b.other + 1) -- expect: need-check-unknown
print(vim.b.changedtick + vim.b[1].changedtick)
print(vim.b[1].other + 1) -- expect: need-check-unknown
"#,
    );
}

#[test]
fn the_index_of_a_class_comes_before_the_index_of_its_parent() {
    expects(
        r#"
--- @class demo.Store
--- @field size integer
--- @field [string] string
--- @class demo.Counts : demo.Store
--- @field [string] integer
local M = {}
--- @param counts demo.Counts
--- @param key string
function M.sum(counts, key)
  print(counts.first + counts[key] + counts.size)
  print(counts.first:upper()) -- expect: undefined-field
end
return M
"#,
    );
}

#[test]
fn a_raw_write_may_not_empty_a_field_that_is_always_there() {
    expects(
        r#"
--- @param node demo.Node
--- @param names table<string, string>
return function(node, names)
  rawset(node, 'name', nil) -- expect: param-type-mismatch
  rawset(node, 'next', nil)
  rawset(names, 'a', nil)
  rawset(vim.cmd, 'redraw', nil)
  rawset(node, 'name', 'b')
  rawset(node, 'name', 1) -- expect: param-type-mismatch
end
"#,
    );
}

#[test]
fn a_date_needs_its_day() {
    expects(
        r#"
print(os.time { year = 2020 }) -- expect: missing-fields
print(os.time { year = 2020, month = 1, day = 2 }, os.time(), os.time(os.date '*t'))
"#,
    );
}

#[test]
fn a_write_needs_a_field_that_the_library_declares() {
    expects(
        r#"
vim.o.shiftwith = 2 -- expect: inject-field
vim.bo[0].filetyp = 'lua' -- expect: inject-field
vim.o.shiftwidth = 2
vim.bo[0].filetype = 'lua'
vim.wo.number = true
vim.go.swapfile = false
vim.go.swapfil = false -- expect: inject-field
vim.g.anything = 1
string.trim = nil -- expect: inject-field
"#,
    );
}

#[test]
fn the_accessors_of_options_have_the_names_of_the_options() {
    expects(
        r#"
vim.opt.numbr = true -- expect: inject-field
vim.opt_local.number = true
vim.opt.runtimepath:append 'x'
print(vim.opt.numbr) -- expect: undefined-field
"#,
    );
}

#[test]
fn awaits_a_function_of_neovim_where_neovim_can_await() {
    let runtime = nvelope::nvim::default_runtime().expect("the tests need Neovim");
    if !runtime.join("lua/vim/async.lua").exists() {
        return expects("print(vim.async.await, vim.async.wrap) -- expect: undefined-field, undefined-field\n");
    }
    expects(
        r#"
local async = vim.async
--- @async
return function()
  local result = async.await(3, vim.system, { 'ls' }, {})
  print(result.code + 1)
  print(result.nope) -- expect: undefined-field
  local err, stat = async.await(2, vim.uv.fs_stat, '/')
  print(err and err:upper(), stat and stat.size + 1)
  async.await(2, vim.uv.fs_stat, 5) -- expect: param-type-mismatch
  local err2, stat2 = async.wrap(2, vim.uv.fs_stat)('/')
  print(err2 and err2:upper(), stat2 and stat2.size + 1)
  local ok, value = async.pawait(3, vim.system, { 'ls' }, {})
  if ok then
    print(value.code + 1)
  else
    print(value.code) -- expect: need-check-unknown
  end
end
"#,
    );
}

#[test]
fn a_function_that_calls_its_argument_gives_what_that_returns() {
    expects(
        r#"
print(vim.api.nvim_buf_call(0, function() return 5 end) + 1)
print(vim.api.nvim_buf_call(0, function() return 5 end):upper()) -- expect: undefined-field
print(vim.api.nvim_win_call(0, function() return 'a' end):upper())
vim.api.nvim_buf_call(0, function() vim.cmd 'edit!' end)
"#,
    );
}

#[test]
fn a_match_of_lpeg_can_give_anything() {
    expects(
        r#"
print(vim.lpeg.P('x'):match('a') + 1) -- expect: need-check-unknown
local at = vim.lpeg.match(vim.lpeg.P 'x', 'a')
if type(at) == 'number' then print(at + 1) end
"#,
    );
}

#[test]
fn an_option_value_belongs_to_its_name() {
    expects(
        r#"
print(vim.api.nvim_get_option_value('filetype', { buf = 0 }):upper())
print(vim.api.nvim_get_option_value('nope', {})) -- expect: param-type-mismatch
vim.api.nvim_set_option_value('number', true, { win = 0 })
vim.api.nvim_set_option_value('number', 'yes', { win = 0 }) -- expect: param-type-mismatch
for name, value in pairs { number = false, foldcolumn = '0' } do
  vim.api.nvim_set_option_value(name, value, { win = 0 })
end
"#,
    );
}

#[test]
fn an_option_object_has_methods_and_a_write_takes_the_value() {
    expects(
        r#"
vim.opt.wildignore = { '*.o' }
vim.opt.wildignore:append '*.a'
vim.opt.wildignore:appendd '*.a' -- expect: undefined-field
vim.opt.number = true
vim.opt.number = 'yes' -- expect: assign-type-mismatch
vim.opt.shiftwidth = 2
vim.opt_local.rtp = vim.opt.rtp + 'x'
print(vim.opt.shiftwidth:get())
"#,
    );
}

#[test]
fn a_validated_value_has_the_type_that_the_call_names() {
    // Before Neovim 0.11, it takes only one table.
    if !check(&project(&[("lua/demo/init.lua", "vim.validate('x', 'y', 'string')\n")]).0).is_empty() {
        return;
    }
    expects(
        r#"
vim.validate('x', 5, 'string') -- expect: param-type-mismatch
--- @param name string?
--- @param opts unknown
local function run(name, opts)
  vim.validate('name', name, 'string', true)
  vim.validate('opts', opts, 'string')
  print(opts:upper(), name:upper()) -- expect: need-check-nil
  vim.validate('name', name, 'string')
  print(name:upper())
  vim.validate('name', name, 'number', true) -- expect: param-type-mismatch
end
run('a', 1)
"#,
    );
}

#[test]
fn a_float_needs_its_size_and_its_position() {
    expects(
        r#"
local open = vim.api.nvim_open_win
open(0, false, { relative = 'editor', width = 1, height = 1, row = 0, col = 0 })
open(0, false, { relative = 'editor', width = 1, height = 1 }) -- expect: missing-fields
open(0, false, { relative = 'win', width = 1, height = 1, bufpos = { 1, 1 } })
open(0, false, { split = 'left', win = 0 })
open(0, false, { external = true, width = 1, height = 1 })
open(0, false, { split = 'left', titel = 'a' }) -- expect: inject-field
open(0, false, { relative = 'editor', width = 1, height = 1, row = 0, col = 0, titel = 'a' }) -- expect: inject-field
local options = { relative = 'editor', width = 1, height = 1, row = 0, col = 0, titel = 'a' }
open(0, false, options) -- expect: inject-field
local config = { width = 1 } --- @type vim.api.keyset.win_config
open(0, false, config)
vim.api.nvim_win_set_config(0, { title = 'a' })
"#,
    );
}

#[test]
fn knows_what_the_checked_neovim_has() {
    let versions = (5..=30).flat_map(|minor| [format!("nvim-0.{minor}"), format!("nvim-0.{minor}.0")]);
    let versions: Vec<String> = versions.collect();
    let print = "lua for name in vim.gsplit(vim.env.FEATURES, ' ') do io.stdout:write(vim.fn.has(name)) end";
    let mut nvim = std::process::Command::new("nvim");
    nvim.args(["--clean", "--headless", "--cmd", print, "--cmd", "quit"]).env("FEATURES", versions.join(" "));
    let answers = String::from_utf8(nvim.output().expect("the tests need Neovim").stdout).unwrap();
    assert_eq!(answers.len(), versions.len(), "{answers}");
    // The file of the newest version leaves later ones open, because they can read it too.
    let is_newest = answers.starts_with(&"1".repeat(2 * (14 - 5 + 1)));
    let known = if is_newest { 2 * (14 - 5 + 1) } else { versions.len() };
    let mut source = String::new();
    for (version, answer) in versions.iter().zip(answers.chars()).take(known) {
        source += &format!("do\n  local has = vim.fn.has '{version}' --- @type {answer}\n  print(has)\nend\n");
    }
    expects(&source);
}

#[test]
fn does_not_check_what_is_for_another_neovim() {
    expects(
        r#"
if vim.fn.has 'nvim-0.5' == 0 then vim.missing() end
if vim.fn.has 'nvim-0.5' == 1 then vim.missing() end -- expect: undefined-field
if vim.fn.has 'mac' == 1 then vim.missing() end -- expect: undefined-field
if vim.fn.has 'nvim-0.5.1' == 1 then vim.missing() end -- expect: undefined-field
"#,
    );
}

#[test]
fn knows_what_the_help_of_neovim_says_about_a_result() {
    expects(
        r#"
local fn = vim.fn
--- @param list boolean
return function(list)
  print(fn.mode():upper(), fn.glob('*.lua'):upper(), fn.getreginfo('a').regtype, fn.environ().HOME)
  for _, path in ipairs(fn.glob('*.lua', true, true)) do print(path:upper()) end
  for _, name in ipairs(fn.readdir('.')) do print(name:upper()) end
  for _, name in ipairs(fn.matchfuzzy({ 'a' }, 'a')) do print(name:upper()) end
  for _, buf in ipairs(fn.tabpagebuflist()) do print(buf + 1) end
  local found = fn.glob('*.lua', true, list)
  local text = found --- @type string -- expect: assign-type-mismatch
  print(vim.print(text, 1):upper())
  print(fn.api_info().version.major + 1, fn.matchstrpos('ab', 'b')[2] + 1)
  print(fn.cursor({ 1, 1 }) == 2) -- expect: never-equal
  fn.writefile('text', 'path') -- expect: param-type-mismatch
end
"#,
    );
}
