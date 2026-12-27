use std::sync::mpsc::channel;
use std::time::Duration;

use crate::expects;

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
      local wider = nest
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
