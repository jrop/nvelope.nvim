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
