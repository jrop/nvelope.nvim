use crate::expects;

#[test]
fn narrows_a_union_by_its_tag() {
    expects(
        r#"
local M = {}
--- @param shape demo.Shape
function M.branches(shape)
  if shape.kind == 'circle' then
    print(shape.radius + 1)
    print(shape.side + 1) -- expect: undefined-field
  else
    print(shape.side + 1)
  end
end
--- @param shape demo.Shape
function M.early(shape)
  if shape.kind ~= 'square' then return shape.radius + 1 end
  return shape.side + 1
end
--- @param shape demo.Shape
function M.copied(shape)
  local kind = shape.kind
  if kind == 'circle' then return shape.radius + 1 end
  return shape.side + 1
end
--- @param shapes demo.Shape[]
function M.each(shapes)
  for _, shape in ipairs(shapes) do
    if shape.kind == 'circle' then print(shape.radius + 1) end
  end
end
--- @param box { shape: demo.Shape }
function M.nested(box)
  if box.shape.kind == 'circle' then print(box.shape.radius + 1) end
end
--- @param shape demo.Shape
--- @return number
function M.all(shape)
  if shape.kind == 'circle' then
    return shape.radius
  elseif shape.kind == 'square' then
    return shape.side
  end
end
return M
"#,
    );
}

#[test]
fn narrows_a_union_by_a_field_that_only_some_members_have() {
    expects(
        r#"
--- @param shape demo.Shape
return function(shape)
  if shape.radius then return shape.radius + 1 end
  return shape.side + 1
end
"#,
    );
}

#[test]
fn narrows_by_type_directly_and_through_a_variable() {
    expects(
        r#"
--- @param value string|demo.Node
return function(value)
  local kind = type(value)
  if kind == 'string' then
    print(value:upper())
    print(value.name) -- expect: undefined-field
  end
  if type(value) == 'table' then return value.name end
  return value:upper()
end
"#,
    );
}

#[test]
fn builds_the_member_that_a_literal_tag_names() {
    expects(
        r#"
local list = {} --- @type demo.Shape[]
list[1] = { kind = 'circle', radius = 1 }
list[2] = { kind = 'circle' } -- expect: missing-fields
list[3] = { kind = 'square', side = 'x' } -- expect: assign-type-mismatch
return list
"#,
    );
}
