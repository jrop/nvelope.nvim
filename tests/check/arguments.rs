use crate::expects;

#[test]
fn reports_a_list_that_a_function_may_put_another_type_in() {
    expects(
        r#"
--- @param list (string|integer)[]
local function add(list) list[#list + 1] = 1 end
--- @param list (string|integer)[]
local function insert(list) table.insert(list, 1) end
--- @param list (string|integer)[]
local function pass_on(list) add(list) end
--- @param list (string|integer)[]
local function show(list) print(list[1]) end
--- @param list (string|integer)[]
local function add_text(list) list[#list + 1] = 'a' end
--- @param names string[]
return function(names)
  show(names)
  add_text(names)
  add(names) -- expect: param-type-mismatch
  insert(names) -- expect: param-type-mismatch
  pass_on(names) -- expect: param-type-mismatch
end
"#,
    );
}

#[test]
fn takes_a_function_without_a_known_body_to_put_in_what_its_type_allows() {
    expects(
        r#"
--- @param names string[]
--- @param ages table<string, integer>
--- @param user { name: string }
--- @param visit fun(list: (string|integer)[])
--- @param visit_map fun(map: table<string, string|integer>)
--- @param visit_user fun(user: { name: string|integer })
return function(names, ages, user, visit, visit_map, visit_user)
  visit(names) -- expect: param-type-mismatch
  visit_map(ages) -- expect: param-type-mismatch
  visit_user(user) -- expect: param-type-mismatch
end
"#,
    );
}

#[test]
fn accepts_a_table_for_a_function_without_a_known_body_when_the_types_agree() {
    expects(
        r#"
--- @param names string[]
--- @param node demo.Node
--- @param same fun(list: string[], node: demo.Node)
--- @param either fun(list: string[]|(string|integer)[])
--- @param anything fun(list: any[]) -- expect: explicit-any
--- @param generic fun<T>(list: T[]): T
return function(names, node, same, either, anything, generic)
  same(names, node)
  either(names)
  anything(names)
  return generic(names)
end
"#,
    );
}

#[test]
fn counts_what_a_callback_may_put_in_a_parameter_of_its_caller() {
    expects(
        r#"
--- @param list (string|integer)[]
--- @param visit fun(list: (string|integer)[])
local function pass_on(list, visit) visit(list) end
--- @param names string[]
return function(names)
  pass_on(names, function(list) print(#list) end) -- expect: param-type-mismatch
end
"#,
    );
}

#[test]
fn checks_what_the_library_puts_in_a_list() {
    expects(
        r#"
--- @param names string[]
--- @param maybe string?
return function(names, maybe)
  table.insert(names, 'a')
  table.insert(names, 1) -- expect: param-type-mismatch
  table.insert(names, 1, 'a')
  table.insert(names, 1, 2) -- expect: param-type-mismatch
  vim.list_extend(names, { 'a' })
  vim.list_extend(names, { 1 }) -- expect: param-type-mismatch
  local mixed = { 'a' }
  table.insert(mixed, 1)
  table.insert(mixed, maybe)
  return mixed
end
"#,
    );
}

#[test]
fn widens_a_list_without_a_declared_type() {
    expects(
        r#"
--- @param list (string|integer)[]
local function add(list) list[#list + 1] = 1 end
local names = { 'a' }
add(names)
local first = names[1] --- @type string -- expect: assign-type-mismatch
return first
"#,
    );
}

#[test]
fn reports_a_map_and_a_field_that_a_function_may_put_another_type_in() {
    expects(
        r#"
--- @param map table<string, string|integer>
--- @param key string
local function set(map, key) map[key] = 1 end
--- @param opts { name: string|integer }
local function rename(opts) opts.name = 1 end
--- @param map table<string, string>
--- @param opts { name: string }
return function(map, opts)
  set(map, 'a') -- expect: param-type-mismatch
  rename(opts) -- expect: param-type-mismatch
end
"#,
    );
}

#[test]
fn a_function_may_not_put_nil_or_a_parent_class_in_a_field_that_does_not_allow_it() {
    expects(
        r#"
--- @class demo.Pet
--- @field name string
--- @class demo.Dog: demo.Pet
--- @field bark string

--- @param t { name: string? }
local function clear(t) t.name = nil end
--- @param t { pet: demo.Pet }
--- @param pet demo.Pet
local function adopt(t, pet) t.pet = pet end

--- @type { name: string }
local named = { name = 'a' }
clear(named) -- expect: param-type-mismatch
--- @type { name: string? }
local maybe = { name = 'a' }
clear(maybe)

--- @param map table<string, string>
local function forget(map) map.name = nil end
--- @type table<string, string>
local names = { name = 'a' }
forget(names)

--- @type { pet: demo.Dog }
local home = { pet = { name = 'a', bark = 'b' } }
adopt(home, { name = 'cat' }) -- expect: param-type-mismatch
--- @type { pet: demo.Pet }
local any_home = { pet = { name = 'a' } }
adopt(any_home, { name = 'cat' })
return { named, maybe, names, home, any_home }
"#,
    );
}

#[test]
fn reports_a_list_that_a_constructor_puts_in_a_field_for_more_types() {
    expects(
        r#"
--- @class demo.Row
--- @field cells (string|integer)[]

local names = { 'a' } --- @type string[]
local row = { cells = names } --- @type demo.Row -- expect: assign-type-mismatch
row.cells[1] = 5
print(names[1] and names[1]:upper())
"#,
    );
}

#[test]
fn reports_a_list_that_a_function_keeps_or_returns_as_one_for_more_types() {
    expects(
        r#"
local kept = {} --- @type (string|integer)[]
--- @param list (string|integer)[]
local function keep(list) kept = list end
local names = { 'a' } --- @type string[]
keep(names) -- expect: param-type-mismatch
kept[1] = 5
print(names[1] and names[1]:upper())
"#,
    );
    expects(
        r#"
--- @param list (string|integer)[]
--- @return (string|integer)[]
local function same(list) return list end
local names = { 'a' } --- @type string[]
local both = same(names) -- expect: param-type-mismatch
both[1] = 5
print(names[1] and names[1]:upper())
"#,
    );
}

#[test]
fn reports_a_position_of_table_insert_that_is_not_a_number() {
    expects(
        r#"
local names = { 'a' }
table.insert(names, 'x', 'y') -- expect: param-type-mismatch
"#,
    );
}

#[test]
fn takes_a_list_for_more_types_where_nothing_writes_it() {
    expects(
        r#"
--- @class demo.Opts
--- @field target? 'tab'|'current'
--- @field cells? (string|integer)[]

--- @param opts? demo.Opts
local function open(opts)
  opts = opts or {}
  if opts.target ~= 'current' then print(1) end
  for _, cell in ipairs(opts.cells or {}) do print(cell) end
end
--- @param run fun(opts: { target: 'current' })
local function start(run) run({ target = 'current' }) end
--- @param opts { target: 'current' }
--- @param names string[]
--- @param env table<string, string>?
--- @param fixed Readonly<string[]>
return function(opts, names, env, fixed)
  open(opts)
  start(open)
  vim.system({ 'ls' }, { env = env })
  table.concat(names)
  table.concat(fixed)
end
"#,
    );
}

#[test]
fn widens_a_list_without_a_declared_type_wherever_it_goes() {
    expects(
        r#"
--- @class demo.Row
--- @field cells (string|integer)[]

--- @param names string[]
return function(names)
  local inferred = { 'a' }
  local row = { cells = inferred } --- @type demo.Row
  row.cells[1] = 5
  print(inferred[1]:upper()) -- expect: undefined-field
  local out = vim.list_extend({}, names)
  vim.list_extend(out, { 1 })
  local mixed = { { size = 1 } }
  local other = { size = 2, path = 'a' } --- @type { size: integer, path?: string }
  table.insert(mixed, other)
  vim.list_extend(mixed, { other })
  for _, item in ipairs(mixed) do print(item.path or item.size) end
  local rows = {}
  table.insert(rows, { cells = names }) -- expect: assign-type-mismatch
  local all = rows --- @type { cells: (string|integer)[] }[]
  return out, all, vim.list_extend(names, { 1 }) -- expect: param-type-mismatch
end
"#,
    );
}

#[test]
fn a_list_of_arguments_can_be_too_short() {
    expects(
        r#"
--- @param text string
local function shout(text) print(text:upper()) end
--- @param ... string
local function all(...) shout(...) end -- expect: param-type-mismatch
all()
"#,
    );
    expects(
        r#"
--- @param text string
local function shout(text) print(text:upper()) end
local names = {} --- @type string[]
shout(unpack(names)) -- expect: param-type-mismatch
"#,
    );
    expects(
        r#"
--- @generic A
--- @param run fun(...: A...)
--- @param ... A...
local function call(run, ...) run(...) end
--- @param a string
--- @param b string
local function join(a, b) print(a:upper(), b:upper()) end
call(join, 'a') -- expect: param-type-mismatch
"#,
    );
}

#[test]
fn a_choice_between_tables_gets_the_type_of_its_place_also_with_overloads() {
    expects(
        r#"
--- @class demo.Text
--- @field kind 'text'
--- @field text string

--- @class demo.Target
--- @field kind 'target'
--- @field label string

local nodes = {} --- @type (demo.Text|demo.Target)[]
--- @param byte integer?
local function add(byte)
  table.insert(nodes, byte and { kind = 'target', label = 'a' } or { kind = 'text', text = 'x' })
  table.insert(nodes, byte and { kind = 'target', label = 1 } or { kind = 'text', text = 'x' }) -- expect: assign-type-mismatch
end
add(1)
return nodes
"#,
    );
}

#[test]
fn choosing_an_overload_hides_no_finding_in_an_argument() {
    expects(
        r#"
local rows = {} --- @type string[][]
--- @param cache table<string, string[]>?
local function add(cache)
  table.insert(rows, cache['a'] or {}) -- expect: need-check-nil
end
add()
return rows
"#,
    );
}

#[test]
fn an_overload_may_keep_its_argument_in_a_variable_without_a_declared_type() {
    expects(
        r#"
local last
--- @param value string|integer
--- @overload fun(value: boolean)
local function keep(value) last = value end
keep(1)
keep(true)
return function() return last end
"#,
    );
}

#[test]
fn reports_a_list_that_comes_back_or_stays_in_a_table_for_more_types() {
    expects(
        r#"
--- @class demo.Box
--- @field items (string|integer)[]
local Box = {}
Box.__index = Box
--- @param items (string|integer)[]
function Box.new(items) return setmetatable({ items = items }, Box) end
function Box:add() self.items[1] = 5 end

local box = { items = {}, add = Box.add } --- @type demo.Box
--- @param items (string|integer)[]
local function keep(items) box.items = items end
--- @param items (string|integer)[]
--- @return { items: (string|integer)[] }
local function wrap(items) return { items = items } end
--- @generic T
--- @param value T
--- @return T
local function same(value) return value end

local names = { 'a' } --- @type string[]
keep(names) -- expect: param-type-mismatch
wrap(names).items[1] = 5 -- expect: param-type-mismatch
Box.new(names):add() -- expect: param-type-mismatch
local wide = same(names) --- @type (string|integer)[] -- expect: assign-type-mismatch
wide[1] = 5
print(names[1] and names[1]:upper())
"#,
    );
}
