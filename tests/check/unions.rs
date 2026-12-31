use crate::{TYPES, check, expects, project};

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

#[test]
fn wants_a_test_before_a_value_that_lua_may_not_index_is_indexed() {
    expects(
        r#"
local M = {}
--- @param node demo.Node|false
function M.read(node) return node.name end -- expect: undefined-field
--- @param node demo.Node|false|nil
function M.skips_only_nil(node) return node?.name end -- expect: undefined-field
--- @param node demo.Node|false
function M.write(node) node.name = 'x' end -- expect: undefined-field
--- @param node demo.Node|number|fun()
function M.number(node) return node.name end -- expect: undefined-field
--- @param box false|{ size: fun(self: unknown): integer }
function M.method(box) return box:size() + 1 end -- expect: undefined-field
--- @param list false|integer[]
--- @param i integer
function M.item(list, i) return list[i] end -- expect: undefined-field
--- @param node demo.Node|false
function M.once(node)
  print(node.name) -- expect: undefined-field
  print(node.name:upper())
end
return M
"#,
    );
}

#[test]
fn indexes_what_is_left_of_a_union_after_a_test() {
    expects(
        r#"
local M = {}
--- @param node demo.Node|false|nil
function M.both(node) return node and node.name:upper() end
--- @param node demo.Node|false
function M.early(node)
  if not node then return end
  return node.name:upper()
end
--- @param node demo.Node|number
function M.kind(node)
  if type(node) == 'number' then return node + 1 end
  return node.name:upper()
end
--- @param text string|{ size: integer }
function M.text(text) return text.size end
return M
"#,
    );
}

#[test]
fn names_the_part_of_a_union_that_lua_cannot_index() {
    let source = "--- @param node demo.Node|false|nil\nreturn function(node) return node?.name end\n";
    let found = check(&project(&[("lua/demo/types.lua", TYPES), ("lua/demo/init.lua", source)]).0);
    assert_eq!(found[0].message, "`node` may be `false`, which has no field `name`");
}

#[test]
fn a_write_to_a_union_has_to_fit_each_table_that_it_can_be() {
    expects(
        r#"
--- @alias demo.Item { kind: 'file', path: string, size?: integer }|{ kind: 'link', url: string, size?: integer }

local item = { kind = 'file', path = 'a.txt' } --- @type demo.Item
item.kind = 'link' -- expect: assign-type-mismatch
item.size = 1
if item.kind == 'link' then print(item.url:upper()) end
item = { kind = 'link', url = 'b' }
if item.kind == 'link' then
  item.kind = 'link'
  item.url = 'c'
end

--- @param pair { value: string }|{ value: integer }|{ other: string }
--- @param text string
local function set(pair, text)
  pair.value = text -- expect: assign-type-mismatch
  pair.other = text
end
set({ value = 1 }, 'a')
"#,
    );
}

#[test]
fn a_value_fits_each_field_that_its_key_can_name() {
    expects(
        r#"
--- @param size { width: string, height: integer }
--- @param key 'width'|'height'
local function set(size, key) size[key] = 5 end -- expect: assign-type-mismatch
local size = { width = 'auto', height = 1 } --- @type { width: string, height: integer }
set(size, 'width')
print(size.width:upper())
"#,
    );
}

#[test]
fn an_extra_field_fits_the_alternative_that_names_it() {
    expects(
        r#"
--- @param value { name: string }|{ size: integer }
local function show(value)
  if value.name then print(value.name:upper()) end
end
local value = { size = 1, name = 5 }
show(value) -- expect: param-type-mismatch
"#,
    );
}

/// No alternative has the field, so a test of it says nothing about which one the value is.
#[test]
fn a_test_of_a_field_that_no_alternative_has_does_not_end_the_code() {
    expects(
        r#"
local cache = {}
local function reset() cache = { count = 1 } end
local function calls() return cache.calls or 1 end -- expect: undefined-field
reset()
calls()
if cache.other then print 'other' end -- expect: undefined-field
if cache.third == 'a' then print 'a' end -- expect: undefined-field
print(('x'):match('y'):upper()) -- expect: need-check-nil
"#,
    );
}

#[test]
fn shows_every_way_that_a_function_returns() {
    let source = "--- @param count integer?
local function text(count)
  if count == nil then return 'none' end
  return count
end
--- @param count integer?
local function pair(count)
  if count == nil then return nil, 'none' end
  return count
end
--- @param count integer?
local function quiet(count)
  if count == nil then return end
  return count
end
print(text(1), pair(1), quiet(1))
local a = text --- @type string
local b = pair --- @type string
local c = quiet --- @type string
return { a, b, c }
";
    let found = check(&project(&[("lua/demo/init.lua", source)]).0);
    let mut shown = Vec::new();
    for finding in &found {
        shown.push(finding.message.split_once("): ").expect("the function returns").1);
    }
    assert_eq!(shown, ["integer|'none'`", "(nil, 'none')|(integer)`", "integer?`"]);
}
