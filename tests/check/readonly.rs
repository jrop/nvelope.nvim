use crate::expects;

#[test]
fn reads_like_the_type_inside_it_and_reports_writes() {
    expects(
        r#"
--- @param names Readonly<string[]>
--- @param node Readonly<demo.Node>?
return function(names, node)
  for _, name in ipairs(names) do print(name:upper()) end
  if node then
    print(node.name:upper(), #names)
    node.name = 'b' -- expect: readonly
  end
  names[1] = 'a' -- expect: readonly
  names[#names + 1] = 'a' -- expect: readonly
  table.insert(names, 'a') -- expect: param-type-mismatch
  table.remove(names) -- expect: param-type-mismatch
  table.sort(names) -- expect: param-type-mismatch
end
"#,
    );
}

#[test]
fn takes_a_table_with_a_narrower_type_also_from_a_callback() {
    expects(
        r#"
--- @param names string[]
--- @param show fun(list: Readonly<(string|integer)[]>)
--- @param change fun(list: string[])
--- @param fixed Readonly<string[]>
return function(names, show, change, fixed)
  show(names)
  show(fixed)
  change(names)
  change(fixed) -- expect: param-type-mismatch
end
"#,
    );
}

#[test]
fn goes_only_to_functions_that_leave_the_table_alone() {
    expects(
        r#"
--- @param list string[]
local function show(list) print(list[1], table.concat(list), vim.inspect(list)) end
--- @param list string[]
local function pop(list) table.remove(list) end
--- @param list string[]
local function clear(list) list[#list] = nil end
--- @param list string[]
local function pass_on(list) clear(list) end
--- @param list string[]
--- @param visit fun(list: string[])
local function give_away(list, visit) visit(list) end
--- @param list any[] -- expect: explicit-any
--- @param value any -- expect: explicit-any
local function add(list, value) list[#list + 1] = value end
--- @param names Readonly<string[]>
--- @param visit fun(list: string[])
return function(names, visit)
  show(names)
  pop(names) -- expect: param-type-mismatch
  pass_on(names) -- expect: param-type-mismatch
  give_away(names, visit) -- expect: param-type-mismatch
  add(names, 'a') -- expect: param-type-mismatch
end
"#,
    );
}

#[test]
fn counts_what_a_method_or_a_later_callback_writes() {
    expects(
        r#"
--- @class demo.Stack
--- @field items string[]
local Stack = {}
Stack.__index = Stack
--- @param item string
function Stack:replace(item) self.items = { item } end
--- @return integer
function Stack:size() return #self.items end
--- @param list string[]
local function later(list)
  vim.schedule(function() list[#list + 1] = 'a' end)
end
--- @param stack Readonly<demo.Stack>
--- @param names Readonly<string[]>
return function(stack, names)
  print(stack:size(), vim.iter(names):totable())
  stack:replace 'a' -- expect: param-type-mismatch
  later(names) -- expect: param-type-mismatch
end
"#,
    );
}

#[test]
fn does_not_go_to_a_function_that_keeps_the_table_under_a_writable_type() {
    expects(
        r#"
local kept = {} --- @type { list?: string[] }
--- @param list string[]
local function store(list) kept.list = list end
--- @param list string[]
local function rename(list)
  local other = list or {}
  other[1] = 'a'
end
--- @param list string[]
local function same(list) return list end
--- @param list string[]
local function wrap(list) return { items = list } end
--- @param list Readonly<string[]>
local function same_readonly(list) return list end
--- @param list string[]
local function first(list) return list[1] end
--- @param names Readonly<string[]>
return function(names)
  store(names) -- expect: param-type-mismatch
  rename(names) -- expect: param-type-mismatch
  same(names) -- expect: param-type-mismatch
  wrap(names) -- expect: param-type-mismatch
  print(same_readonly(names), first(names))
end
"#,
    );
}

#[test]
fn covers_the_tables_inside() {
    expects(
        r#"
--- @class demo.Tree
--- @field name string
--- @field kids demo.Tree[]
--- @param rows Readonly<string[][]>
--- @param by_name Readonly<table<string, string[]>>
--- @param tree Readonly<demo.Tree>
--- @return string[]?
return function(rows, by_name, tree)
  for _, row in ipairs(rows) do
    row[1] = 'a' -- expect: readonly
  end
  for _, row in pairs(by_name) do
    table.insert(row, 'a') -- expect: param-type-mismatch
  end
  local kid = tree.kids[1]
  if kid then
    print(kid.name, #kid.kids)
    kid.name = 'b' -- expect: readonly
    kid.kids[1] = nil -- expect: readonly
  end
  tree.kids[2] = tree -- expect: readonly
  return rows[1] -- expect: return-type-mismatch
end
"#,
    );
}

#[test]
fn takes_a_table_with_a_narrower_type_inside() {
    expects(
        r#"
--- @param rows string[][]
--- @param marked Readonly<string[]>[]
--- @param show fun(rows: Readonly<(string|integer)[][]>)
--- @param change fun(rows: (string|integer)[][])
return function(rows, marked, show, change)
  show(rows)
  show(marked)
  change(rows) -- expect: param-type-mismatch
end
"#,
    );
}

#[test]
fn goes_only_to_functions_that_leave_the_tables_inside_alone() {
    expects(
        r#"
local last = {} --- @type string[]
local cache = {}
--- @param rows string[][]
local function show(rows)
  for _, row in ipairs(rows) do print(row[1]) end
end
--- @param rows string[][]
local function direct(rows)
  if rows[1] then rows[1][1] = 'a' end
end
--- @param rows string[][]
local function by_loop(rows)
  for _, row in ipairs(rows) do table.sort(row) end
end
--- @param row string[]
local function clear(row) row[#row] = nil end
--- @param rows string[][]
local function by_helper(rows) vim.iter(rows):each(function(row) print(row) end); clear(rows[1] or {}) end
--- @param rows string[][]
local function store(rows) last = rows[1] or {} end
--- @param rows string[][]
local function store_in_field(rows) cache.rows = rows end
--- @param rows string[][]
local function first(rows) return rows[1] end
--- @param rows string[][]
--- @return integer
local function count(rows) return #rows + (rows[2] and count(rows) or 0) end
--- @param rows Readonly<string[][]>
return function(rows)
  show(rows)
  direct(rows) -- expect: param-type-mismatch
  by_loop(rows) -- expect: param-type-mismatch
  by_helper(rows) -- expect: param-type-mismatch
  store(rows) -- expect: param-type-mismatch
  store_in_field(rows) -- expect: param-type-mismatch
  first(rows) -- expect: param-type-mismatch
  store_in_field({ { 'a' } })
  if cache.rows and cache.rows[1] then cache.rows[1][1] = 'a' end
  return last, count(rows)
end
"#,
    );
}

#[test]
fn stays_read_only_under_another_name() {
    expects(
        r#"
local M = {}
--- @param names Readonly<string[]>
--- @return string[]
function M.same(names)
  local list = names
  list[1] = 'a' -- expect: readonly
  local open = names --- @type string[] -- expect: assign-type-mismatch
  open[1] = 'a'
  return names -- expect: return-type-mismatch
end
--- @param names string[]
function M.closed(names)
  local list = names --- @type Readonly<string[]>
  list[1] = 'a' -- expect: readonly
  list = names
  list[1] = 'a' -- expect: readonly
  names[1] = 'a'
end
return M
"#,
    );
}

#[test]
fn ends_at_a_copy_and_works_with_type_parameters() {
    expects(
        r#"
local M = {}
--- @generic T
--- @param list Readonly<T[]>
--- @return Readonly<T>?
function M.last(list) return list[#list] end
--- @generic T
--- @param value Readonly<T>
--- @param visit fun(value: Readonly<T>)
function M.with(value, visit) visit(value) end
--- @param names Readonly<string[]>
--- @return integer
function M.use(names)
  local copy = vim.deepcopy(names)
  copy[1] = 'a'
  M.with(names, function(list)
    list[1] = 'a' -- expect: readonly
  end)
  return M.last(names) -- expect: return-type-mismatch
end
return M
"#,
    );
}
