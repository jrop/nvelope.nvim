use crate::{expects, expects_with};

#[test]
fn follows_dofile_into_a_file_of_the_project() {
    let others = [
        ("spec/util.lua", r#"
return { name = 'a' }"#),
    ];
    expects_with(
        r#"
        local util = dofile 'spec/util.lua'
        print(util.name:upper())
        print(util.nope) -- expect: undefined-field
      "#,
        &others,
    );
}

#[test]
fn keeps_the_type_that_a_comment_gives_a_field_of_a_module() {
    let others = [
        ("lua/demo/menu.lua", r#"
          local M = {}
          --- @param items string[]
          --- @param on_choice fun(item?: string)
          function M.pick(items, on_choice) on_choice(items[1]) end
          return M
        "#),
    ];
    expects_with(
        r#"
        local menu = require 'demo.menu'
        local function replace()
          menu.pick = function(items, on_choice) on_choice(items[2]) end
          menu.pick = 3 -- expect: assign-type-mismatch
          --- @param items string[]
          menu.pick = function(items, _on_choice) print(items) end
        end
        menu.pick({ 'a' }, function(choice)
          print(assert(choice).nope) -- expect: undefined-field
        end)
        return replace
      "#,
        &others,
    );
}

#[test]
fn keeps_the_type_that_a_comment_gives_a_variable_whose_value_holds_any() {
    expects(
        r#"
      --- @type string[]
      local lines = vim.iter({ 'a' }):map(function(line) return line end):totable()
      for _, line in ipairs(lines) do
        print(line.nope) -- expect: undefined-field
      end
      --- @type string[]?
      local words
      words = vim.iter({ 'a' }):map(function(word) return word end):totable()
      print(#words)
    "#,
    );
}

#[test]
fn knows_what_a_function_of_lua_does_wherever_the_value_is() {
    expects(
        r#"
    local lua = { check = assert, kind_of = type }
    --- @param first string?
    --- @param second string?
    --- @param third string|integer
    --- @param fourth string|integer
    local function f(first, second, third, fourth)
      _G.assert(first)
      lua.check(second)
      print(#first, #second)
      if _G.type(third) == 'string' then print(third:upper()) end
      if lua.kind_of(fourth) == 'string' then print(fourth:upper()) end
      for _, name in _G.ipairs { 'a' } do
        print(name.nope) -- expect: undefined-field
      end
      print(_G.setmetatable({}, { __index = { size = 1 } }).size)
      local ok, size = _G.pcall(string.len, 'a')
      if ok then print(size.nope) end -- expect: undefined-field
    end
    return f
  "#,
    );
}

#[test]
fn reports_a_missing_table_whose_function_a_call_uses() {
    expects(
        r#"
    --- @class (exact) demo.Tool
    --- @field run fun()

    --- @param tools { first?: demo.Tool, second?: demo.Tool }
    local function f(tools)
      tools.first.run() -- expect: need-check-nil
      local kind = type(tools.second.run()) -- expect: need-check-nil
      return kind
    end
    return f
  "#,
    );
}

#[test]
fn knows_which_argument_a_library_function_writes() {
    expects(
        r#"
    --- @param names string[]
    --- @param fixed Readonly<string[]>
    local function f(names, fixed)
      table.move(fixed, 1, 2, 1, names)
      table.move(names, 1, 2, 1, fixed) -- expect: param-type-mismatch
      table.move(names, 1, 2, 3)
      table.move(fixed, 1, 2, 3) -- expect: param-type-mismatch
      vim.list_extend(names, fixed)
      vim.list_extend(fixed, names) -- expect: param-type-mismatch
    end
    return f
  "#,
    );
}

#[test]
fn lets_code_write_to_every_copy_that_neovim_makes() {
    expects(
        r#"
    --- @param fixed Readonly<string[]>
    local function f(fixed)
      --- @type string[], string[]
      local first, second = vim.fn.copy(fixed), vim.fn.deepcopy(fixed)
      first[1] = 'a'
      second[1] = 'b'
      fixed[1] = 'c' -- expect: readonly
    end
    return f
  "#,
    );
}

#[test]
fn forgets_a_field_after_a_library_function_that_runs_other_code() {
    expects(
        r#"
    --- @param box { name?: string }
    local function f(box)
      if not box.name then return end
      vim.api.nvim_get_current_buf()
      print(#box.name)
      vim.api.nvim_exec_autocmds('User', {})
      print(#box.name) -- expect: need-check-nil
      vim.uv.run()
      print(#box.name) -- expect: need-check-nil
      local job = vim.system { 'true' }
      print(#box.name)
      print(job:wait().code + 1)
      print(#box.name) -- expect: need-check-nil
    end
    return f
  "#,
    );
}

#[test]
fn reads_what_a_function_does_from_its_tags() {
    expects(
        r#"
    local M = {}

    --- @runs_code
    function M.redraw() end

    --- @param box { name?: string }
    function M.f(box)
      if not box.name then return end
      M.redraw()
      print(#box.name) -- expect: need-check-nil
    end

    return M
  "#,
    );
}

#[test]
fn gives_a_function_of_the_project_the_behavior_of_a_library_function() {
    expects(
        r#"
    local M = {}

    --- @generic T
    --- @param value T?
    --- @return T
    --- @intrinsic assert
    function M.must(value) return assert(value, 'missing') end

    --- @param list unknown[]
    --- @return boolean
    --- @intrinsic is_empty
    function M.is_empty(list) return #list == 0 end

    --- @generic T: table
    --- @param value T
    --- @return T
    --- @intrinsic deep_copy
    function M.copy(value) return vim.deepcopy(value) end

    --- @param name string?
    --- @param list string[]
    --- @param fixed Readonly<string[]>
    function M.f(name, list, fixed)
      print(#name) -- expect: need-check-nil
      print(#list[1]) -- expect: need-check-nil
      if not M.is_empty(list) then print(#list[1]) end
      local copy = M.copy(fixed)
      copy[1] = 'a'
    end

    --- @param name string?
    function M.g(name)
      M.must(name)
      print(#name)
    end

    return M
  "#,
    );
}

#[test]
fn reports_an_intrinsic_that_does_not_exist() {
    expects(
        r#"
    --- @intrinsic asert -- expect: unknown-intrinsic
    --- @param value unknown
    local function must(value) assert(value) end
    return must
  "#,
    );
}

#[test]
fn knows_a_library_function_through_any_alias() {
    expects(
        r#"
    local api, libs = vim.api, { uv = vim.uv, lsp = vim.lsp }
    local exec, globals, cmd = api.nvim_exec_autocmds, _G, vim.cmd
    --- @param box { name?: string }
    --- @param first string?
    local function f(box, first)
      if not box.name then return end
      libs.uv.run()
      print(#box.name) -- expect: need-check-nil
      cmd 'edit'
      print(#box.name) -- expect: need-check-nil
      cmd.edit 'a.lua'
      print(#box.name) -- expect: need-check-nil
      exec('User', {})
      print(#box.name) -- expect: need-check-nil
      libs.lsp.buf_request_sync(0, 'shutdown')
      print(#box.name) -- expect: need-check-nil
      globals.assert(first)
      print(#first, globals.tostring(1).nope) -- expect: undefined-field
      print(_G['tostring'](1).nope) -- expect: undefined-field
    end
    return f
  "#,
    );
}

#[test]
fn lets_an_older_neovim_lack_a_field_of_an_aliased_library() {
    expects(
        r#"
    local api, vim_ = vim.api, vim
    --- @param bytes string
    local function send(bytes) return bytes end
    local M = {}
    function M.first()
      if api.nvim_buf_set_lines then return end
      send(1) -- expect: param-type-mismatch
    end
    function M.second()
      if vim_.treesitter then return end
      send(2) -- expect: param-type-mismatch
    end
    return M
  "#,
    );
}

#[test]
fn takes_any_callback_where_nothing_says_what_it_gets() {
    expects(
        r#"
    --- @param fn fun(...): string
    --- @param typed fun(...: integer)
    local function run(fn, typed) return fn(1), typed(1) end

    --- @param name string
    local function named(name) return name end
    --- @param name string
    local function quiet(name) print(name) end
    run(named, quiet) -- expect: param-type-mismatch
    run(named, function() end)
    return run
  "#,
    );
}

#[test]
fn reads_the_comment_above_a_line_for_the_first_function_on_it() {
    expects(
        r#"
    --- @param fn function -- expect: bare-type
    --- @param ... unknown
    local function run(fn, ...) fn(...) end

    --- @param name string
    run(function(name) print(name.nope) end, 'a') -- expect: undefined-field

    --- @param name string
    run(function(name)
      print(name.nope) -- expect: undefined-field
    end, 'a')

    --- @param name string
    local later = vim.schedule_wrap(function(name) print(name.nope) end) -- expect: undefined-field

    --- @param nam string -- expect: undefined-doc-param
    run(function() end)

    --- @param name string
    local function outer(name) run(function(other) print(other, name) end) end -- expect: missing-param-type
    return { later, outer }
  "#,
    );
}

#[test]
fn reports_a_tag_that_names_no_parameter_of_the_function() {
    expects(
        r#"
    --- @writes lits -- expect: undefined-doc-param
    --- @param list string[]
    local function fill(list) list[1] = 'a' end
    return fill
  "#,
    );
}

#[test]
fn reads_a_function_of_lua_through_g() {
    expects(
        r#"
    local text = _G.tostring(1)
    print(text.nope) -- expect: undefined-field
  "#,
    );
}

#[test]
fn is_reported_where_the_any_comes_in_and_not_at_each_later_name() {
    expects(
        r#"
    local lib = dofile 'lib.lua' -- expect: implicit-any
    local size = lib.size
    local text = tostring(lib.text)
    for _, item in ipairs(lib.items) do print(item, size, text) end
    for _, line in ipairs(dofile 'lines.lua') do print(line) end -- expect: implicit-any
    local later
    later = dofile 'later.lua' -- expect: implicit-any
    print(later)
  "#,
    );
}

#[test]
fn is_not_reported_when_a_comment_gives_the_type() {
    expects(
        r#"
    local size = dofile 'size.lua' --- @type integer
    local value = dofile('value.lua') --[[@as unknown]]
    --- @param item any -- expect: explicit-any
    return function(item)
      local name = item.name
      print(size, value, name)
    end
  "#,
    );
}

#[test]
fn is_not_reported_when_nothing_reads_it() {
    expects(
        r#"
    local _unused = dofile 'lib.lua'
  "#,
    );
}

#[test]
fn is_reported_once_when_the_call_of_a_callback_uses_it() {
    expects(
        r#"
    local lib = dofile 'lib.lua' -- expect: implicit-any
    lib.each(function(item) print(item) end)
    dofile 'each.lua'(function(item) print(item) end) -- expect: implicit-any
    dofile 'each.lua'(item -> print(item)) -- expect: implicit-any
  "#,
    );
}

#[test]
fn is_not_reported_when_its_value_already_has_a_finding() {
    expects(
        r#"
    local count = 'a' + 1 -- expect: operand-type-mismatch
    --- @diagnostic disable-next-line: unresolved-require
    local made = require 'made.later'
    print(count, made)
  "#,
    );
}

#[test]
fn is_reported_in_a_function_type() {
    expects(
        r#"
    --- @param each fun(item, index: integer) -- expect: implicit-any
    return function(each) each(1, 2) end
  "#,
    );
}

#[test]
fn keeps_the_declared_type_of_a_field_that_gets_any() {
    expects(
        r#"
--- @param node demo.Node
--- @param name any -- expect: explicit-any
return function(node, name)
  node.name = name
  return node.name.nope -- expect: undefined-field
end
"#,
    );
}

#[test]
fn gives_the_rest_of_a_local_function_what_its_calls_pass() {
    expects(
        r#"
--- @param a string
--- @param b string
local function join(a, b) return a:upper() .. b:upper() end

local short = function(...) return join('a', ...) end -- expect: param-type-mismatch
print(short())
local function good(...) return join('a', ...) end
print(good 'b', good('c'))
local function wrong(first, ...) return first .. join(...) end -- expect: param-type-mismatch
print(wrong('a', 'b', 2))

local function count(...)
  local total = select('#', ...)
  for _, value in ipairs { ... } do total = total + #value end
  return total
end
print(count(), count('a', 'b'))

--- @param ... any -- expect: explicit-any
local function trusted(...) return join('a', ...) end
print(trusted())

local kept = function(...) return join('a', ...) end
return { kept = kept }
"#,
    );
}

#[test]
fn is_reported_once_whatever_expression_reads_it() {
    expects(
        r#"
    --- @param pick boolean
    return function(pick)
      local lib = dofile 'lib.lua' -- expect: implicit-any
      local either = pick and lib.a or lib.b
      local chosen = pick ? lib.a : lib.b
      local called = (pick ? lib.a : lib.b)(1)
      local item = lib.items[1]
      local fresh = pick ? dofile 'a.lua' : dofile 'b.lua' -- expect: implicit-any
      print(either, chosen, called, item, fresh)
    end
  "#,
    );
}

#[test]
fn a_loop_over_an_object_can_give_fields_that_its_class_does_not_declare() {
    expects(
        r#"
    --- @class demo.Options
    --- @field size integer
    --- @field name? string
    --- @field group? any -- expect: explicit-any

    --- @class demo.Colors
    --- @field [string] string

    --- @param options demo.Options
    --- @param colors demo.Colors
    --- @param map table<string, string>
    --- @param shape { size: integer }
    return function(options, colors, map, shape)
      for key, value in pairs(options) do
        print(key:upper(), value)
        print(value + 1) -- expect: need-check-unknown
      end
      for key, value in next, options do
        print(key:upper(), value:upper()) -- expect: need-check-unknown
      end
      for _, value in pairs(options) do
        if type(value) == 'string' then print(value:upper()) end
      end
      for _, value in pairs(colors) do print(value:upper()) end
      for _, value in pairs(map) do print(value:upper()) end
      for _, value in pairs(shape) do print(value + 1) end
    end
  "#,
    );
}

#[test]
fn a_function_that_calls_itself_gets_its_parameter_from_how_the_body_uses_it() {
    expects(
        r#"
local function fib(n)
  if n == 1 || n == 2 then return 1 end
  print(n.nope) -- expect: undefined-field
  return fib(n - 2) + fib(n - 1)
end
print(fib(10))
"#,
    );
}

#[test]
fn a_parameter_that_other_code_gives_is_what_the_body_uses_it_as() {
    expects(
        r#"
local M = {}
function M.half(n) -- expect: missing-param-type
  if n == 1 then return 1 end
  return n / 2
end
print(M.half(3):upper()) -- expect: undefined-field
--- @param node demo.Node
--- @return demo.Node?
local function after(node) return node.next end
function M.show(node) -- expect: missing-param-type
  print(after(node))
  return node
end
print(M.show({ name = 'x' }).nope) -- expect: undefined-field
return M
"#,
    );
}

#[test]
fn a_parameter_can_be_what_the_body_tests_it_for() {
    expects(
        r#"
local M = {}
function M.word(x) -- expect: missing-param-type
  if x == 'auto' or x == true then return 0 end
  return x + 1
end
function M.kind(x) -- expect: missing-param-type
  if type(x) == 'table' then return x.name end
  return x + 1
end
function M.unset(x) -- expect: missing-param-type
  if x == nil then return 0 end
  return x + 1
end
function M.given(x) return x and x + 1 end -- expect: missing-param-type
function M.list(items) -- expect: missing-param-type
  local first, second = unpack(items)
  return first, second
end
return M
"#,
    );
}

#[test]
fn a_function_does_not_get_its_parameters_from_itself() {
    expects(
        r#"
--- @class demo.Parent
--- @field stop fun(code: number)
local M = {}
function M.first(x) return x end -- expect: missing-param-type
M.second = function(x) return x end -- expect: missing-param-type
--- @class demo.Own
local Own = {}
function Own.first(x) return x end -- expect: missing-param-type
Own.second = function(x) return x end -- expect: missing-param-type
function Own:third(x) return x end -- expect: missing-param-type
function _G.third(x) return x end -- expect: missing-param-type, shared-name
_G.fourth = function(x) return x end -- expect: missing-param-type, shared-name

--- @class demo.Child: demo.Parent
local Child = {}
function Child.stop(code) return code:upper() end -- expect: undefined-field
Child.stop = function(code) return code:upper() end -- expect: undefined-field
return { M, Own, Child }
"#,
    );
}

#[test]
fn a_function_that_replaces_one_of_another_file_gets_its_parameters() {
    let other = "
--- @class demo.Img
local M = {}
--- @param rows integer
--- @return integer
function M.show(rows) return rows end
return M
";
    expects_with(
        r#"
local img = require 'demo.img'
do
  img.show = function(rows) return rows.nope end -- expect: undefined-field
  function img.show(rows) return rows.nope end -- expect: undefined-field
end
print(img.show(1))
"#,
        &[("lua/demo/img.lua", other)],
    );
}
