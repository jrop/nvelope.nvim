use crate::{expects, expects_with};

#[test]
fn allows_a_cast_that_says_more_and_reports_one_that_says_something_else() {
    expects(
        r#"
--- @param value string|integer
--- @param name string?
--- @param given any -- expect: explicit-any
return function(value, name, given)
  local text = value --[[@as string]]
  local other = value --[[@as string|boolean]] -- expect: cast-type-mismatch
  local sure = name --[[@as string]]
  local items = {} --[[@as string[] ]]
  local anything = value --[[@as any]] -- expect: explicit-any
  return text, other, sure, items, anything, given --[[@as integer]]
end
"#,
    );
}

#[test]
fn reports_a_cast_that_changes_nothing() {
    expects(
        r#"
--- @param name string
return function(name)
  return name --[[@as string]] -- expect: redundant-cast
end
"#,
    );
}

#[test]
fn reports_a_cast_to_a_table_type_that_another_comment_wrote() {
    expects(
        r#"
--- @alias Add<T> { kind: 'add', item: T, tags: { name: T }[] }
--- @alias Change<T> Add<T>|{ kind: 'delete', index: integer }
--- @alias Plain { kind: 'add', item: string, tags: { name: string }[] }

--- @param change Change<string>
--- @param state { query: string }?
--- @param by_name table<string, { count: integer }>
return function(change, state, by_name)
  if change.kind == 'add' then
    --- @cast change Add<string> -- expect: redundant-cast
    print(change.item, change --[[@as Plain]]) -- expect: redundant-cast
  end
  local sure = assert(state) --[[@as { query: string }]] -- expect: redundant-cast
  print(sure, by_name --[[@as table<string, { count: integer }>]]) -- expect: redundant-cast
end
"#,
    );
}

#[test]
fn allows_a_cast_to_a_table_type_that_differs_in_one_detail() {
    expects(
        r#"
--- @class demo.Named
--- @field name string

--- @param value { name: string }
--- @param maybe { name?: string }
--- @param list { name: string }[]
return function(value, maybe, list)
  local optional = value --[[@as { name?: string }]]
  local sure = maybe --[[@as { name: string }]]
  local wide = value --[[@as { name: string|integer }]]
  local class = value --[[@as demo.Named]]
  local frozen = value --[[@as Readonly<{ name: string }>]]
  local lists = list --[[@as { name: string|integer }[] ]]
  local literal = { name = 'a' } --[[@as { name: string }]]
  return optional, sure, wide, class, frozen, lists, literal
end
"#,
    );
}

#[test]
fn a_cast_tag_may_say_which_type_a_type_parameter_stands_for() {
    expects(
        r#"
--- @generic T: string|nil
--- @param file T
return function(file)
  --- @cast file string
  print(file:upper())
end
"#,
    );
}

#[test]
fn a_cast_tag_is_about_the_next_code_also_with_other_comments_between() {
    expects(
        r#"
--- @param first string|integer
--- @param second string|integer
--- @param third string|integer
return function(first, second, third)
  --- @cast first string
  -- An ordinary comment.
  print(first:len())
  --- @cast second string

  --[[ A long
       comment. ]]
  --- @cast third string
  -- An ordinary comment.

  -- Another one.
  print(second:len(), third:len())
end
"#,
    );
}

#[test]
fn a_cast_tag_has_to_say_more_or_less_about_the_same_value() {
    expects(
        r#"
--- @param value string|integer
--- @param node demo.Node?
--- @param raw unknown
return function(value, node, raw)
  --- @cast node demo.Node
  --- @cast raw string
  print(node.name, raw:upper())
  local count = 5
  --- @cast count string -- expect: cast-type-mismatch
  print(count)
  --- @cast value table -- expect: cast-type-mismatch, bare-type
  print(value)
  local more = 'x'
  --- @cast more +integer
  print(more)
  --- @type demo.Circle|demo.Square
  local shape = { kind = 'circle', radius = 1 }
  --- @cast shape demo.Square
  print(shape.side)
end
"#,
    );
}

/// The same as `expects`, in a project that reports casts which nothing proves.
fn expects_unchecked(source: &str) {
    let manifest = r#"{ "name": "demo", "libs": ["neovim"], "diagnostics": { "unchecked-cast": "warning" } }"#;
    expects_with(source, &[("nvelope.json", manifest)]);
}

#[test]
fn reports_a_cast_that_claims_more_than_the_code_proves() {
    expects_unchecked(
        r#"
--- @generic T
--- @param raw unknown
--- @param name string?
--- @param given any -- expect: explicit-any
--- @param item T
--- @return T
return function(raw, name, given, item)
  local text = raw --[[@as string]] -- expect: unchecked-cast
  local sure = name --[[@as string]] -- expect: unchecked-cast
  local count = given --[[@as integer]] -- expect: unchecked-cast
  local call = raw --[[@as fun()]] -- expect: unchecked-cast
  local node = {} --[[@as demo.Node]] -- expect: unchecked-cast
  call()
  print(text, sure, count, node.name, item)
  return raw --[[@as T]] -- expect: unchecked-cast
end
"#,
    );
}

#[test]
fn a_cast_that_claims_nothing_is_no_unchecked_cast() {
    expects_unchecked(
        r#"
--- @param name string
--- @param circle demo.Circle
return function(name, circle)
  local maybe = name --[[@as string?]]
  local shape = circle --[[@as demo.Shape]]
  local names = {} --[[@as string[] ]]
  local some = name --[[@as unknown]]
  --- @cast name +integer
  print(maybe, shape, names, some, name)
end
"#,
    );
}

#[test]
fn reports_a_cast_tag_that_claims_more_than_the_code_proves() {
    expects_unchecked(
        r#"
--- @param raw unknown
--- @param name string?
--- @param node demo.Node
return function(raw, name, node)
  --- @cast raw string -- expect: unchecked-cast
  print(raw:upper())
  --- @cast name -? -- expect: unchecked-cast
  print(name:upper())
  --- @cast node.next demo.Node -- expect: unchecked-cast
  print(node.next.name)
end
"#,
    );
}

#[test]
fn reports_a_return_cast_that_the_body_does_not_prove() {
    expects_unchecked(
        r#"
local M = {}
--- @param raw unknown
--- @return boolean
--- @return_cast raw demo.Node
function M.is_node(raw)
  return type(raw) == 'table' -- expect: unchecked-cast
end
--- @param raw unknown
--- @return boolean
--- @return_cast raw string|number
function M.is_plain(raw)
  if type(raw) == 'string' then return true end
  return type(raw) == 'number'
end
--- @param raw unknown
--- @return boolean
--- @return_cast raw string
function M.is_text(raw)
  if raw == nil then return false end
  return true -- expect: unchecked-cast
end
return M
"#,
    );
}

#[test]
fn a_test_for_a_table_does_not_prove_what_is_in_it() {
    expects_unchecked(
        r#"
--- @param raw any -- expect: explicit-any
--- @param value unknown
--- @param bare table -- expect: bare-type
return function(raw, value, bare)
  if type(raw) == 'table' then
    print(raw --[[@as demo.Node]]) -- expect: unchecked-cast
    print(raw --[[@as { name?: string }]]) -- expect: unchecked-cast
    print(raw --[[@as table]], raw --[[@as table?]]) -- expect: bare-type, bare-type
  end
  if type(raw) == 'function' then
    print(raw --[[@as fun(): string]]) -- expect: unchecked-cast
  end
  if type(value) == 'table' then
    print(value --[[@as demo.Node]]) -- expect: unchecked-cast
  end
  print(bare --[[@as { name?: string }]]) -- expect: unchecked-cast
  print(bare --[[@as table?]]) -- expect: bare-type
end
"#,
    );
}
