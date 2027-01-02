//! `table` says only that a value is a table, and `function` only that it is a function.
use crate::expects;

#[test]
fn a_field_of_a_bare_table_needs_a_test() {
    expects(
        r#"
local M = {}
--- @param opts table -- expect: bare-type
--- @return string
function M.name(opts)
  return opts.name -- expect: return-type-mismatch
end
--- @param opts table -- expect: bare-type
--- @return string
function M.tested(opts)
  local name = opts.name
  return type(name) == 'string' and name or ''
end
--- @param opts table -- expect: bare-type
function M.sum(opts)
  print(opts.size + 1) -- expect: need-check-unknown
  for key, value in pairs(opts) do
    print(key, value, #opts)
    print(value.size) -- expect: need-check-unknown
  end
end
--- @param value unknown
function M.narrowed(value)
  if type(value) == 'table' then
    print(value.size + 1) -- expect: need-check-unknown
  end
end
return M
"#,
    );
}

#[test]
fn a_bare_table_is_not_a_table_with_fields() {
    expects(
        r#"
--- @class demo.User
--- @field name string

--- @param user demo.User
local function greet(user) return user.name end
--- @param names string[]
local function join(names) return table.concat(names) end
--- @param sizes table<string, integer>
local function total(sizes) return sizes.a or 0 end
--- @param options { size?: integer }
local function resize(options) return options.size or 0 end
--- @param value table -- expect: bare-type
local function any_table(value) return value end
--- @param value Readonly<table<unknown, unknown>>
local function any_fields(value) return value end

--- @param raw table -- expect: bare-type
return function(raw)
  greet(raw) -- expect: param-type-mismatch
  join(raw) -- expect: param-type-mismatch
  total(raw) -- expect: param-type-mismatch
  resize(raw) -- expect: param-type-mismatch
  any_table(raw)
  any_fields(raw)
  any_table({ 1 })
  any_table({ name = 'a' })
  any_table(setmetatable({}, { __index = raw }))
end
"#,
    );
}

#[test]
fn a_bare_table_cannot_be_written() {
    expects(
        r#"
--- @param raw table -- expect: bare-type
return function(raw)
  raw.name = 1 -- expect: readonly
  raw[1] = 1 -- expect: readonly
  table.insert(raw, 1) -- expect: param-type-mismatch
end
"#,
    );
}

#[test]
fn a_call_of_a_bare_function_gives_an_unknown_value() {
    expects(
        r#"
local M = {}
--- @param run function -- expect: bare-type
--- @return string
function M.run(run)
  local first, second = run(1, 'a')
  print(second.name) -- expect: need-check-unknown
  return first -- expect: return-type-mismatch
end
--- @param value unknown
function M.narrowed(value)
  if type(value) == 'function' then
    print(value().name) -- expect: need-check-unknown
  end
end
--- @param run function -- expect: bare-type
function M.protected(run)
  local ok, result = pcall(run)
  if ok then print(result.name) end -- expect: need-check-unknown
end
return M
"#,
    );
}

#[test]
fn a_test_keeps_the_trust_in_an_any() {
    expects(
        r#"
--- @param value any -- expect: explicit-any
--- @return string
return function(value)
  if type(value) == 'table' then return value.name end
  if type(value) == 'function' then return value(1) end
  return ''
end
"#,
    );
}

#[test]
fn warns_about_each_bare_type_that_an_annotation_writes() {
    expects(
        r#"
--- @class demo.Box
--- @field value table -- expect: bare-type
--- @field hooks table<string, function> -- expect: bare-type
--- @field sizes table<string, integer>
--- @field same demo.Alias
local Box = {}

--- @alias demo.Alias function|nil -- expect: bare-type

--- @param items table[] -- expect: bare-type
--- @param use fun(item: table): function -- expect: bare-type, bare-type
--- @return table? -- expect: bare-type
function Box.first(items, use)
  print(use(items[1] or {}))
  local first = items[1] --[[@as table]] -- expect: bare-type
  return first
end

--- @generic T: table, F: function
--- @generic B: table|string
--- @param object T
--- @param run F
--- @param wrap fun<U: table>(item: U): U
--- @param either B
--- @return T, F
function Box.same(object, run, wrap, either)
  print(wrap(object), either)
  return object, run
end

return Box
"#,
    );
}

#[test]
fn a_metatable_takes_metamethods() {
    expects(
        r#"
local Id = {} --- @type metatable
--- @param a { id: integer }
--- @param b { id: integer }
function Id.__eq(a, b) return a.id == b.id end
return setmetatable({ id = 1 }, Id) == setmetatable({ id = 2 }, Id)
"#,
    );
}

#[test]
fn a_declared_function_type_stays_when_a_bare_function_comes_in() {
    expects(
        r#"
--- @param given function -- expect: bare-type
--- @return string
return function(given)
  local read = given --- @type fun(text: string): string
  return read('a')
end
"#,
    );
}
