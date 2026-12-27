use crate::expects;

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
  --- @cast value table -- expect: cast-type-mismatch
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
