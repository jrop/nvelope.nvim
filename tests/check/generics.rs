use std::sync::mpsc::channel;
use std::time::Duration;

use crate::{expects, expects_with};

#[test]
fn solves_type_parameters_from_the_arguments() {
    expects(
        r#"
--- @generic T, R
--- @param list T[]
--- @param fn fun(item: T): R
--- @return R[]
local function map(list, fn)
  local out = {}
  for i, item in ipairs(list) do out[i] = fn(item) end
  return out
end
--- @param nodes demo.Node[]
return function(nodes)
  for _, size in ipairs(map(nodes, function(node) return #node.name end)) do
    print(size + 1)
    print(size:upper()) -- expect: undefined-field
  end
end
"#,
    );
}

#[test]
fn checks_a_bound_and_keeps_a_type_parameter_opaque_in_the_body() {
    expects(
        r#"
--- @generic T: demo.Node
--- @param node T
--- @return T
local function same(node) return node end
same 'x' -- expect: param-type-mismatch
--- @generic T
--- @param _value T
--- @return T
return function(_value)
  same { name = 'x' }
  return 'x' -- expect: return-type-mismatch
end
"#,
    );
}

#[test]
fn keeps_the_item_type_of_a_list_that_is_written_in_the_ipairs_call() {
    expects(
        r#"
    --- @param names? string[]
    return function(names)
      for _, name in ipairs(names or {}) do
        print(name.nope) -- expect: undefined-field
      end
      for _, name in ipairs { 'a', 'b' } do
        print(name.nope) -- expect: undefined-field
      end
    end
  "#,
    );
}

#[test]
fn keeps_the_item_type_of_a_list_that_falls_back_to_a_shared_empty_table() {
    expects(
        r#"
    local EMPTY = {}
    --- @param names? string[]
    return function(names)
      for _, name in ipairs(names or EMPTY) do
        print(name.nope) -- expect: undefined-field
      end
    end
  "#,
    );
}

#[test]
fn knows_which_names_a_list_in_the_ipairs_call_holds() {
    expects(
        r#"
    local limits = { low = 1, high = 2 }
    for _, name in ipairs { 'low', 'high' } do
      print(limits[name] + 1)
    end
    for _, name in ipairs { 'low', 'top' } do
      print(limits[name] + 1) -- expect: need-check-nil
    end
  "#,
    );
}

#[test]
fn solves_a_generic_class_from_the_fields_of_a_table_literal() {
    expects(
        r#"
    --- @class View<T, P>
    --- @field title string
    --- @field filter fun(item: T): boolean
    --- @field keys? fun(item: T, props: P): string

    --- @generic T, P
    --- @param view View<T, P>
    --- @return fun(items: T[], props: P)
    local function show(view)
      return function(_items, _props) print(view.title) end
    end

    local pods = show {
      title = 'Pods',
      --- @param item { name: string }
      filter = function(item) return item.name ~= '' end,
      --- @param item { name: string }
      --- @param props { region: string }
      keys = function(item, props) return item.name .. props.region end,
    }
    pods({ { name = 'a' } }, { region = 'b' })
    pods({ { name = 1 } }, { region = 'b' }) -- expect: assign-type-mismatch
    pods({ { name = 'a' } }, { region = 1 }) -- expect: assign-type-mismatch
  "#,
    );
}

#[test]
fn leaves_the_nil_of_an_optional_field_out_of_a_type_parameter() {
    expects(
        r#"
    --- @alias Ctx<S> { state?: S, update: fun(state: S) }

    --- @generic S
    --- @param _ctx Ctx<S>
    local function redraw(_ctx) end

    --- @generic S
    --- @param ctx Ctx<S>
    return function(ctx) redraw(ctx) end
  "#,
    );
}

#[test]
fn reads_a_generic_alias_that_names_itself() {
    expects(
        r#"
    --- @alias Ctx<S> { state?: S, update: fun(self: Ctx<S>, state: S) }

    --- @generic S
    --- @param ctx Ctx<S>
    --- @param state S
    local function set(ctx, state) ctx:update(state) end

    --- @param ctx Ctx<string>
    return function(ctx)
      set(ctx, 'x')
      ctx:update('x')
      ctx:update(1) -- expect: param-type-mismatch
    end
  "#,
    );
}

#[test]
fn reads_a_generic_alias_whose_arguments_grow() {
    expects(
        r#"
    --- @alias Nest<S> { value: S, next?: Nest<S[]> }

    --- @param nest Nest<string>
    return function(nest)
      print(nest.value:upper())
      print(nest.next.value) -- expect: need-check-nil
      --- @type Nest<integer>
      local other = nest -- expect: assign-type-mismatch
      --- @type Nest<string|integer>
      local wider = nest -- expect: assign-type-mismatch
      print(other, wider)
    end
  "#,
    );
}

#[test]
fn fills_in_generic_classes_and_aliases() {
    expects(
        r#"
--- @class demo.Box<T>
--- @field value T
--- @alias demo.Maybe<T> { some: T }|{ none: true }
--- @param box demo.Box<string>
--- @param maybe demo.Maybe<integer>
return function(box, maybe)
  print(box.value:upper())
  print(box.value + 1) -- expect: operand-type-mismatch
  if maybe.some then print(maybe.some + 1) end
end
"#,
    );
}

#[test]
fn names_a_class_by_a_string_argument() {
    expects(
        r#"
--- @generic T
--- @param value any -- expect: explicit-any
--- @param _name `T`
--- @return T
local function check(value, _name) return value end
local node = check({}, 'demo.Node')
print(node.name)
print(node.nope) -- expect: undefined-field
return check
"#,
    );
}

#[test]
fn solves_a_mapped_type_field_by_field() {
    expects(
        r#"
--- @class demo.Guard<T>
--- @field parse fun(value: any): T -- expect: explicit-any
--- @generic S
--- @param _shape { [K in keyof S]: demo.Guard<S[K]> }
--- @return demo.Guard<S>
local function object(_shape) return { parse = function(value) return value end } end
--- @type demo.Guard<string>
local text = { parse = function(value) return value end }
local user = object({ name = text }).parse {}
print(user.name:upper())
print(user.nope) -- expect: undefined-field
return object
"#,
    );
}

#[test]
fn solves_a_mapped_type_whose_fields_are_functions() {
    expects(
        r#"
--- @generic T
--- @param source { [K in keyof T]: fun(): T[K] }
--- @return T
local function read(source)
  print(source)
  error 'not here'
end
local got = read { name = || -> 'a', size = || -> 1 }
print(got.name:upper(), got.size + 1)
print(got.name + 1) -- expect: operand-type-mismatch
"#,
    );
}

#[test]
fn reads_methods_of_a_generic_class_that_call_each_other_once() {
    let source = r#"
--- @class demo.Task<R>
--- @field value R
local Task = {}
Task.__index = Task
--- @param n integer
function Task:open(n)
  if n == 1 then return self:close(n) end
  if n == 2 then return self:wait(n) end
  if n == 3 then return self:open(n - 1) end
  return self:stop(n)
end
--- @param n integer
function Task:close(n)
  if n == 1 then return self:open(n) end
  if n == 2 then return self:wait(n) end
  return self:stop(n)
end
--- @param n integer
function Task:wait(n)
  if n == 1 then return self:open(n) end
  if n == 2 then return self:close(n) end
  return self:stop(n)
end
--- @param n integer
function Task:stop(n)
  if n == 1 then return self:open(n) end
  if n == 2 then return self:close(n) end
  if n == 3 then return self:wait(n) end
  return 'stopped'
end
--- @param task demo.Task<integer>
--- @return integer
return function(task) return task:open(4) end -- expect: return-type-mismatch
"#;
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        expects(source);
        sender.send(()).expect("the test waits");
    });
    receiver.recv_timeout(Duration::from_secs(5)).expect("the check ends, and finds what the comments expect");
}

const AWAIT: &str = r#"
--- @generic R
--- @param start fun(done: fun(value: R))
--- @return R
return function(start)
  local out = {} --- @type R[]
  start(function(value) out[1] = value end)
  return (assert(out[1]))
end
"#;

#[test]
fn solves_a_type_parameter_from_what_an_inline_function_gives_its_callback() {
    expects_with(
        r#"
local await = require 'demo.await'
local count = await(function(done) done(5) end)
print(count + 1)
print(count:upper()) -- expect: undefined-field
"#,
        &[("lua/demo/await.lua", AWAIT)],
    );
}

#[test]
fn leaves_the_checks_of_a_file_that_an_inline_function_requires_to_that_file() {
    expects_with(
        r#"
local await = require 'demo.await'
await(function(done) done(require('demo.other').version) end)
"#,
        &[
            ("lua/demo/await.lua", AWAIT),
            (
                "lua/demo/other.lua",
                r#"
--- @diagnostic disable: assign-type-mismatch
local M = { version = 1 }
print('this file is longer than the one', 'that requires it', 'so its last nodes', 'exist only here')
print('this file is longer than the one', 'that requires it', 'so its last nodes', 'exist only here')
print('this file is longer than the one', 'that requires it', 'so its last nodes', 'exist only here')
print('this file is longer than the one', 'that requires it', 'so its last nodes', 'exist only here')
function vim.deepcopy(_value) return 1 end
return M
"#,
            ),
        ],
    );
}

#[test]
fn solves_several_values_from_what_an_inline_function_gives_its_callback() {
    expects(
        r#"
--- @param await fun<R>(start: fun(done: fun(...: R...))): R...
--- @param read fun(path: string, callback: fun(err?: string, node?: demo.Node))
return function(await, read)
  local count, name = await(function(done) done(5, 'x') end)
  print(count + 1, name:upper())
  print(count:upper()) -- expect: undefined-field
  local err, node = await(function(done) read('/', done) end)
  if err then print(err:upper()) end
  print(node.name) -- expect: need-check-nil
end
"#,
    );
}

#[test]
fn solves_a_type_parameter_from_the_function_that_a_callback_is_passed_on_to() {
    expects(
        r#"
--- @param await fun<R, H>(start: (fun(done: fun(value: R)): H), stop?: fun(handle: H)): R
return function(await)
  local result = await(function(done)
    return vim.system({ 'ls' }, {}, done)
  end, function(job)
    job:kill 'sigterm'
    job:explode() -- expect: undefined-field
  end)
  print(result.code + 1)
  print(result.nope) -- expect: undefined-field
  local later = await(function(done) vim.schedule(function() done(5) end) end)
  print(later + 1)
  print(later:upper()) -- expect: undefined-field
end
"#,
    );
}

#[test]
fn checks_an_inline_function_against_what_its_own_calls_solve() {
    expects(
        r#"
--- @param each fun<T>(fn: fun(value: T, set: fun(value: T)))
return function(each)
  each(function(value, set)
    set(5)
    print(vim.startswith(value, 'x')) -- expect: param-type-mismatch
  end)
  each(function(value, set)
    set 'x'
    print(vim.startswith(value, 'x'))
  end)
end
"#,
    );
}

#[test]
fn keeps_the_type_parameters_of_a_call_inside_another_one_apart() {
    expects_with(
        r#"
local await = require 'demo.await'
local size = await(function(done)
  local name = await(function(inner) inner 'x' end)
  done(#name:upper())
end)
print(size + 1)
print(size:upper()) -- expect: undefined-field
"#,
        &[("lua/demo/await.lua", AWAIT)],
    );
}

#[test]
fn lets_a_generic_function_pass_all_its_arguments_on() {
    expects(
        r#"
--- @generic T, R
--- @param fn fun(...: T...): R...
--- @param list unknown[]
--- @return fun(...: T...): R...
return function(fn, list)
  fn()
  fn(unpack(list))
  fn(5) -- expect: param-type-mismatch
  return function(...) return fn(...) end
end
"#,
    );
}

#[test]
fn reports_a_wrong_result_of_an_inline_function_only_at_its_return() {
    expects(
        r#"
--- @param await fun<R>(start: (fun(done: fun(value: R)): string?)): R
return function(await)
  local size = await(function(done)
    done(5)
    return 1 -- expect: return-type-mismatch
  end)
  print(size + 1)
end
"#,
    );
}

/// A class with a type parameter.
const BOX: &str = "
--- @class demo.Box<T>
--- @field value T
--- @field on? fun(value: T)
local Box = {}
Box.__index = Box
";

#[test]
fn setmetatable_solves_the_type_parameters_of_a_class_from_the_fields() {
    expects(&format!(
        "{BOX}{}",
        r#"
--- @generic U
--- @param value U
--- @return demo.Box<U>
function Box.new(value) return setmetatable({ value = value }, Box) end
print(Box.new(5).value + 1)
print(Box.new('a').value.nope) -- expect: undefined-field
return Box
"#
    ));
}

#[test]
fn setmetatable_solves_the_type_parameters_that_no_field_says_from_the_place_of_the_object() {
    expects(&format!(
        "{BOX}{}",
        r#"
--- @generic U
--- @param value U
--- @return demo.Box<U>
function Box.later(value)
  local box = setmetatable({}, Box) --- @type demo.Box<U>
  box.value = value
  return box
end
--- @generic U
--- @param value U
--- @return demo.Box<U>
function Box.unsaid(value)
  local box = setmetatable({}, Box)
  box.value = value -- expect: assign-type-mismatch
  return box -- expect: return-type-mismatch
end
--- @param value T
--- @return demo.Box<T>
function Box.own(value)
  local box = setmetatable({}, Box)
  box.value = value
  return box
end
return Box
"#
    ));
}

#[test]
fn setmetatable_still_checks_the_fields_of_a_generic_class() {
    expects(&format!(
        "{BOX}{}",
        r#"
--- @return demo.Box<integer>
function Box.wrong() return setmetatable({ value = 'a' }, Box) end -- expect: return-type-mismatch
--- @generic U
--- @return demo.Box<U>
function Box.empty() return setmetatable({}, Box) end -- expect: missing-fields
function Box.more() return setmetatable({ value = 1, size = 1 }, Box) end -- expect: inject-field
local box = setmetatable({ value = 5, on = function(value) print(value:upper()) end }, Box) -- expect: undefined-field
print(box.value + 1)
return Box
"#
    ));
}

#[test]
fn setmetatable_solves_the_type_parameters_in_a_method_and_in_a_child_class() {
    expects(&format!(
        "{BOX}{}",
        r#"
--- @return demo.Box<T>
function Box:clone() return setmetatable({ value = self.value }, Box) end
--- @return demo.Box<T>
function Box:broken() return setmetatable({ value = 1 }, Box) end -- expect: return-type-mismatch

--- @class demo.Named<T>: demo.Box<T>
--- @field name string
local Named = setmetatable({}, { __index = Box })
Named.__index = Named
--- @generic U
--- @param value U
--- @return demo.Named<U>
function Named.new(value) return setmetatable({ value = value, name = 'a' }, Named) end
print(Named.new(5).value + 1, Named.new('a'):clone().value:upper())
return Named
"#
    ));
}

/// A function that takes a table whose functions get the items of another field.
const VIEW: &str = r#"
--- @class demo.View<T>
--- @field items? T[]
--- @field title? fun(count: integer): string
--- @field is_shown? fun(item: T): boolean
--- @field label fun(item: T): string
--- @field keys? table<string, fun(item: T): string>

--- @generic T
--- @param view demo.View<T>
--- @return T[]
local function show(view) return view.items or {} end
local nodes = {} --- @type demo.Node[]
"#;

#[test]
fn solves_the_parameters_of_a_function_in_a_table_from_the_other_fields() {
    expects(&format!(
        "{VIEW}{}",
        r#"
show { items = nodes, label = node -> node.name:upper() }
show { label = node -> node.nope, items = nodes } -- expect: undefined-field
show {
  --- @param node demo.Node
  is_shown = function(node) return node.name ~= '' end,
  label = node -> node.nope, -- expect: undefined-field
}
"#
    ));
}

#[test]
fn types_every_function_in_a_table_that_a_generic_function_gets() {
    expects(&format!(
        "{VIEW}{}",
        r#"
show { items = nodes, title = count -> count:upper(), label = node -> node.name } -- expect: undefined-field
show { items = nodes, label = node -> node.name, keys = { a = node -> node.nope } } -- expect: undefined-field
show { items = { { name = 'a' } }, label = item -> item.name .. item.nope } -- expect: undefined-field
show { items = nodes, label = _ -> 5 } -- expect: return-type-mismatch
show { items = nodes, label = node -> node.name, nope = 1 } -- expect: inject-field
show { items = nodes } -- expect: missing-fields
show { label = item -> item.name } -- expect: undefined-field
for _, node in ipairs(show { items = nodes, label = node -> node.name }) do
  print(node.nope) -- expect: undefined-field
end
--- @generic T
--- @param items T[]
--- @param label fun(item: T): string
local function show_all(items, label)
  show { items = items, label = item -> label(item) }
  show { items = items, label = item -> item.name } -- expect: undefined-field
end
show_all(nodes, node -> node.name)
"#
    ));
}

#[test]
fn checks_the_props_of_a_generic_component() {
    expects(&format!(
        "{VIEW}{}",
        r#"
--- @generic P
--- @param component fun(ctx: { props: P })
--- @param props P
local function mount(component, props) component { props = props } end
--- @generic T
--- @param ctx { props: demo.View<T> }
local function List(ctx) print(#show(ctx.props)) end

mount(List, { items = nodes, label = node -> node.name })
mount(List, { items = nodes, label = node -> node.nope }) -- expect: undefined-field
mount(List, { items = nodes, title = count -> count:upper(), label = node -> node.name }) -- expect: undefined-field
mount(List, { items = nodes, label = node -> node.name, nope = 1 }) -- expect: inject-field
mount(List, { items = nodes }) -- expect: missing-fields
mount(List, { items = 'a', label = node -> tostring(node) }) -- expect: assign-type-mismatch
"#
    ));
}

#[test]
fn solves_the_type_parameters_of_a_generic_function_that_a_call_gets() {
    expects(
        r#"
local nodes = {} --- @type demo.Node[]
--- @generic T
--- @param value T
--- @return T
local function same(value) return value end
--- @generic T
--- @param items T[]
local function first(items) return items[1] end
--- @generic A, B
--- @param run fun(value: A): B
--- @param value A
--- @return B
local function call(run, value) return run(value) end
--- @generic A, B
--- @param run fun(value: A): B
--- @param values A[]
--- @return B[]
local function map(run, values) return { run(assert(values[1])) } end

print(call(same, nodes)[1]?.nope) -- expect: undefined-field
print(call(first, nodes)?.name, call(first, nodes)?.nope) -- expect: undefined-field
for _, node in ipairs(map(same, nodes)) do
  print(node.name, node.nope) -- expect: undefined-field
end
local ok, count = pcall(same, 5)
if ok then print(count + 1, count:upper()) end -- expect: undefined-field
"#,
    );
}

#[test]
fn gives_a_type_parameter_the_whole_table_that_stands_for_it() {
    expects(
        r#"
--- @generic P
--- @param component fun(props: P)
--- @param props P & { key?: string }
--- @return P
local function mount(component, props)
  component(props)
  return props
end
local views = {} --- @type { view: function }[] -- expect: bare-type
for _, config in ipairs(views) do mount(config.view, { items = { 1 }, on_close = || -> print 'bye' }) end
"#,
    );
}

#[test]
fn widens_the_literals_in_a_table_that_solve_a_type_parameter() {
    expects(
        r#"
--- @generic T
--- @param options { items: T[], selected: T[], label?: fun(item: T): string }
--- @return T
local function pick(options) return assert(options.selected[1] or options.items[1]) end
local name = pick { items = { 'a', 'b' }, selected = { 'x' }, label = item -> item:upper() }
name = 'c'
return name
"#,
    );
}

#[test]
fn a_list_or_class_that_a_generic_call_returns_takes_other_values_than_its_arguments() {
    expects(
        r#"
--- @class demo.Model<T>
--- @field items T[]
--- @field pick fun(item: T)

--- @generic T
--- @param ... T
--- @return T[]
local function list(...) return { ... } end
--- @generic T
--- @param items T[]
--- @return demo.Model<T>
local function model(items) return { items = items, pick = item -> print(item) } end

local names = list('a', 'b')
names[1] = 'c'
names[2] = 1 -- expect: assign-type-mismatch
local shown = model { 'a', 'b' }
shown.items = { 'c' }
shown.pick 'd'
shown.pick(1) -- expect: param-type-mismatch
"#,
    );
}

#[test]
fn a_function_that_a_generic_call_returns_takes_other_values_than_its_arguments() {
    expects(
        r#"
--- @generic T
--- @param first T
--- @return T, fun(value: T)
local function state(first)
  local held = first
  return held, function(value)
    held = value
    print(held)
  end
end

local name, set = state 'a'
set 'b'
set(1) -- expect: param-type-mismatch
print(name)
"#,
    );
}

#[test]
fn does_not_widen_a_type_parameter_for_a_function_that_needs_less() {
    expects(
        r#"
--- @class demo.File : demo.Node
--- @field size integer

local files = {} --- @type demo.File[]
--- @param node { name: string }
--- @return string
local function name_of(node) return node.name end
--- @generic T
--- @param options { label: (fun(item: T): string), items: T[], on_pick: fun(items: T[]) }
local function pick(options) print(options) end
--- @param picked demo.File[]
local function open(picked) print(picked) end
pick { label = name_of, items = files, on_pick = open }
pick { items = files, label = name_of, on_pick = picked -> print(picked[1]?.size, picked[1]?.nope) } -- expect: undefined-field
--- @generic T
--- @param label fun(item: T): string
--- @param items T[]
--- @param on_pick fun(items: T[])
local function pick_from(label, items, on_pick) print(label, items, on_pick) end
pick_from(name_of, files, open)
"#,
    );
}

#[test]
fn checks_deeply_nested_tables_without_repeating_the_work_at_each_level() {
    let nest = |open: &str, close: &str| format!("{}nodes{}", open.repeat(16), close.repeat(16));
    expects(&format!(
        "{VIEW}print({}, {}, {})",
        nest("show { items = ", ", label = node -> node.name }"),
        nest("show { items = { assert(", "[1]) }, label = node -> node.name }"),
        nest("show { label = node -> node.name .. #", ", items = nodes }")
    ));
}

#[test]
fn solves_a_type_parameter_that_several_functions_take() {
    expects(
        r#"
--- @generic T
--- @param f fun(x: T)
--- @param g fun(x: T)
--- @return T
local function both(f, g)
  print(f, g)
  return nil -- expect: return-type-mismatch
end
--- @param x integer|string
local function wide(x) print(x) end
--- @param x integer|boolean
local function other(x) print(x) end
print(both(wide, other):upper()) -- expect: undefined-field
"#,
    );
}

#[test]
fn lets_a_body_call_a_callback_and_pass_it_on() {
    expects(
        r#"
--- @generic R
--- @param start fun(done: fun(...: R...))
--- @return R...
local function await(start) return start(print) end
--- @param done fun(err: string)
local function fails(done) done 'x' end
--- @param done fun(err: string?)
local function may_fail(done) done(nil) end
--- @param done fun(err: string)|fun(err: nil, result: integer)
local function count(done) done(nil, 1) end

local err, result = await(function(done)
  done(nil, 1)
  fails(done)
end)
print(err and err:upper(), result and result + 1)
print(await(done -> do done(nil) may_fail(done) end)?.nope) -- expect: undefined-field
local failure, size = await(done -> do count(done) end)
print(failure and failure:upper(), size and size + 1)
"#,
    );
}

#[test]
fn learns_nothing_from_an_overload_that_a_call_does_not_fit() {
    expects_with(
        r#"
local await = require 'demo.await'
--- @param done fun(value: string)
--- @param kind 'text'
--- @overload fun(done: fun(value: integer), kind: 'count')
local function read(done, kind) print(done, kind) end
print(await(done -> do read(done, 'count') end):upper()) -- expect: undefined-field
"#,
        &[("lua/demo/await.lua", AWAIT)],
    );
}

#[test]
fn gives_an_inline_function_the_types_of_the_values_that_come_after_it() {
    expects(
        r#"
--- @generic A, R
--- @param f fun(...: A...): R...
--- @param ... A...
--- @return R...
local function call(f, ...) return f(...) end
local name, count = call(function(name, count) return name:upper(), count + 1 end, 'a', 1)
print(name:upper(), count + 1)
call(function(name) print(name.nope) end, 'a') -- expect: undefined-field
"#,
    );
}

#[test]
fn reports_a_generic_function_that_puts_a_value_in_a_list_of_another_type() {
    expects(
        r#"
--- @generic T
--- @param list T[]
--- @param value T
local function push(list, value) list[#list + 1] = value end
local names = {} --- @type string[]
push(names, 5) -- expect: param-type-mismatch
print(names[1] and names[1]:upper())
"#,
    );
    expects(
        r#"
--- @generic T
--- @param a { value: T }
--- @param b { value: T }
local function swap(a, b) a.value, b.value = b.value, a.value end
local name = { value = 'a' } --- @type { value: string }
local size = { value = 1 } --- @type { value: integer }
swap(name, size) -- expect: param-type-mismatch, param-type-mismatch
print(name.value:upper())
"#,
    );
}

#[test]
fn reports_a_generic_class_whose_type_parameter_a_function_widens() {
    expects(
        r#"
--- @class demo.Queue<T>
--- @field items T[]

--- @param queue demo.Queue<string|integer>
local function fill(queue) queue.items[1] = 5 end
local queue = { items = { 'a' } } --- @type demo.Queue<string>
fill(queue) -- expect: param-type-mismatch
print(queue.items[1] and queue.items[1]:upper())
"#,
    );
}

#[test]
fn a_callback_that_only_reads_its_argument_takes_a_wider_table() {
    let picker = |fields: &str| {
        format!(
            r#"
--- @class demo.Props<T>
--- @field items T[]
--- @field chosen? fun(): T[]
--- @field format fun(item: T, index: integer): string
--- @class demo.Item
--- @field name string
--- @field size integer
--- @class demo.Model<T>
--- @field items T[]
--- @field chosen fun(): T[]

--- @generic T
--- @param props demo.Props<T>
local function pick(props) print(props) end
--- @param model demo.Model<demo.Item>
return function(model)
  --- @param item {{ name: string, size: number }}
  local function format(item, _) return item.name end
  --- @param item {{ name: string, size: number }}
  local function grow(item, _)
    item.size = 1.5
    return item.name
  end
  pick({{ {fields} }})
  pick({{ items = model.items, format = grow }}) -- expect: assign-type-mismatch
end
"#
        )
    };
    expects(&picker("items = model.items, chosen = model.chosen, format = format"));
    expects(&picker("format = format, items = model.items, chosen = model.chosen"));
}

#[test]
fn a_key_of_a_type_parameter_reads_its_field() {
    expects(
        r#"
--- @generic T, K: keyof T
--- @param t T
--- @param key K
--- @return T[K]
local function get(t, key) return t[key] end
print(get({ size = 5 }, 'size') + 1)
"#,
    );
}

#[test]
fn a_function_in_a_generic_class_takes_all_that_the_wider_class_gives() {
    expects(
        r#"
--- @class demo.Signal<T>
--- @field emit fun(value: T)

--- @param signal demo.Signal<string|integer>
local function send(signal) signal.emit(5) end
--- @param text string
local function shout(text) print(text:upper()) end
local signal = { emit = shout } --- @type demo.Signal<string>
send(signal) -- expect: param-type-mismatch
"#,
    );
}

#[test]
fn a_list_in_a_constructor_fits_the_solution_too() {
    expects(
        r#"
--- @generic T
--- @param given { list: T[], value: T }
local function push(given) given.list[#given.list + 1] = given.value end
local names = { 'a' } --- @type string[]
push { list = names, value = 5 } -- expect: assign-type-mismatch
print(names[2] and names[2]:upper())
"#,
    );
}

#[test]
fn a_generic_write_fits_each_field_that_the_key_can_name() {
    expects(
        r#"
--- @generic T, K: keyof T
--- @param t T
--- @param k K
--- @param v T[K]
local function set(t, k, v) t[k] = v end
--- @generic T, K: keyof T
--- @param t T
--- @param k K
--- @param default T[K]
--- @return T[K]
local function get(t, k, default)
  if t[k] == nil then return default end
  return t[k]
end

local size = { width = 'a', height = 1 } --- @type { width: string, height: integer }
local side = { left = 1, right = 2 } --- @type { left: integer, right: integer }
local name = #vim.v.progname > 100 and 'height' or 'width'
local edge = #vim.v.progname > 100 and 'left' or 'right'
set(size, name, 5) -- expect: param-type-mismatch
set(size, 'height', 5)
set(side, edge, 5)
print(get(size, name, 5))
"#,
    );
}

#[test]
fn a_loop_calls_its_function_with_the_state() {
    expects(
        r#"
--- @generic T
--- @param list T[]
--- @param i integer?
--- @return integer?, T?
local function step(list, i)
  local at = (i or 0) + 1
  return list[at] ~= nil and at or nil, list[at]
end
--- @param names string[]
--- @param sizes integer[]
return function(names, sizes)
  for _, name in step, names do print(name and name:upper()) end
  for _, size in step, sizes do print(size and size + 1) end
  for _, size in step, sizes do print(size and size:upper()) end -- expect: undefined-field
  for i in step, 5 do print(i) end -- expect: param-type-mismatch
end
"#,
    );
}

#[test]
fn an_alias_can_name_itself_inside_a_map() {
    expects(
        r#"
--- @alias demo.Spec table<string, string|string[]|demo.Spec>
--- @alias demo.Tree { [string]: integer|demo.Tree }
--- @alias demo.Nested<T> table<string, T|demo.Nested<T>>

--- @param spec demo.Spec
--- @param tree demo.Tree
--- @param nested demo.Nested<integer>
return function(spec, tree, nested)
  local child = spec.child
  if type(child) == 'string' then print(child:upper()) end
  spec.child = { ['--name'] = 'string', add = { ['--tags'] = { 'string' } } }
  spec.child = 1 -- expect: assign-type-mismatch
  tree.a = { b = { c = 1 } }
  nested.a = { b = 2 }
  nested.a = 'b' -- expect: assign-type-mismatch
end
"#,
    );
}

#[test]
fn a_function_that_only_reads_says_what_a_readonly_type_parameter_is() {
    expects(
        r#"
--- @class demo.Item
--- @field name string

--- @class demo.View<T>
--- @field matches fun(item: Readonly<T>): boolean

--- @generic T
--- @param view demo.View<T>
--- @return fun(items: T[])
local function make(view)
  return function(items)
    for _, item in ipairs(items) do print(view.matches(item)) end
  end
end

local show = make {
  --- @param item demo.Item
  matches = function(item) return item.name == '' end,
}
make {
  --- @param item demo.Item
  matches = function(item) -- expect: assign-type-mismatch
    item.name = ''
    return true
  end,
}
--- @param items demo.Item[]
return function(items)
  show(items)
  show({ 1 }) -- expect: assign-type-mismatch
end
"#,
    );
}
