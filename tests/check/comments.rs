use crate::{check, expects, project, text};
use nvelope::check::run;
use nvelope::files::read;

/// What `--fix` makes of a source.
enum Fixed {
    Same,
    To(&'static str),
}

/// `wanted` has each finding, as `<line>: <code>: <message>`.
fn finds(source: &str, wanted: &[&str], fixed: Fixed) {
    const PATH: &str = "lua/demo/init.lua";
    let folder = project(&[(PATH, source)]);
    let found = check(&folder.0);
    let show = |finding: &nvelope::check::Finding| {
        format!("{}: {}: {}", finding.span.line, finding.code, finding.message)
    };
    assert_eq!(found.iter().map(show).collect::<Vec<_>>(), wanted);
    run(&folder.0, true).unwrap();
    let left = read(&folder.0.join(PATH)).unwrap().unwrap();
    let want = match fixed {
        Fixed::Same => text(source),
        Fixed::To(fixed) => text(fixed),
    };
    assert_eq!(String::from_utf8(left).unwrap(), want);
}

#[test]
fn reports_one_that_turns_off_nothing() {
    finds(
        r#"
--- @param name string?
return function(name)
  --- @diagnostic disable-next-line: need-check-nil
  print(name:upper())
  --- @diagnostic disable-next-line: need-check-nil
  print(name)
  print(name) --- @diagnostic disable-line: need-check-nil
end
"#,
        &[
            "5: unused-disable: this comment turns off no `need-check-nil`",
            "7: unused-disable: this comment turns off no `need-check-nil`",
        ],
        Fixed::To(r#"
--- @param name string?
return function(name)
  --- @diagnostic disable-next-line: need-check-nil
  print(name:upper())
  print(name)
  print(name)
end
"#),
    );
}

#[test]
fn keeps_the_codes_that_do_turn_something_off() {
    finds(
        r#"
--- @param name string?
return function(name)
  --- @diagnostic disable-next-line: undefined-field, need-check-nil, unused-local because
  print(name:upper())
end
"#,
        &[
            "3: unused-disable: this comment turns off no `undefined-field`, `unused-local`",
        ],
        Fixed::To(r#"
--- @param name string?
return function(name)
  --- @diagnostic disable-next-line: need-check-nil because
  print(name:upper())
end
"#),
    );
}

#[test]
fn reports_one_without_codes_only_when_nothing_is_left_to_turn_off() {
    finds(
        r#"
--- @diagnostic disable-next-line
local unused = 1
--- @diagnostic disable-next-line
return 1
"#,
        &[
            "3: unused-disable: this comment turns off nothing",
        ],
        Fixed::To(r#"
--- @diagnostic disable-next-line
local unused = 1
return 1
"#),
    );
}

#[test]
fn knows_the_comments_that_turn_off_and_on_the_rest_of_a_file() {
    finds(
        r#"
--- @diagnostic disable: unused-local
local one = 1
--- @diagnostic enable: unused-local
--- @diagnostic disable: need-check-nil
return 1
--- @diagnostic enable: need-check-nil
"#,
        &[
            "4: unused-disable: this comment turns off no `need-check-nil`",
        ],
        Fixed::To(r#"
--- @diagnostic disable: unused-local
local one = 1
--- @diagnostic enable: unused-local
return 1
"#),
    );
}

#[test]
fn can_be_turned_off_for_a_finding_that_only_some_neovim_versions_have() {
    finds(
        r#"
--- @diagnostic disable-next-line: need-check-nil, unused-disable
local one = 1
return one
"#,
        &[],
        Fixed::Same,
    );
    finds(
        r#"
--- @diagnostic disable: unused-disable
--- @diagnostic disable-next-line: need-check-nil
return 1
"#,
        &[],
        Fixed::Same,
    );
}

#[test]
fn reports_an_action_that_does_not_exist() {
    finds(
        r#"
--- @diagnostic disable-next: unused-local
return 1
"#,
        &[
            "1: unused-disable: `disable-next` is not an action of @diagnostic",
        ],
        Fixed::Same,
    );
}

#[test]
fn reads_no_comments_inside_a_string() {
    finds(
        r#"
local header = '--- @diagnostic disable\n'
local unused = header .. [[
--- @diagnostic disable: unused-local
]]
return [[
  --- @diagnostic disable-next-line: need-check-nil
]]
"#,
        &[
            "2: unused-local: 'unused' is never read",
        ],
        Fixed::Same,
    );
}

#[test]
fn reports_one_that_changes_nothing() {
    finds(
        r#"
--- @param name string
--- @param other string?
return function(name, other)
  --- @cast name string
  print(name)
  --- @cast name -nil
  print(name)
  --- @cast other +nil
  print(other)
  --- @cast other -nil
  print(other:upper())
  --- @cast other string
  print(other)
end
"#,
        &[
            "4: redundant-cast: `name` already has the type `string`",
            "6: redundant-cast: `name` already has the type `string`",
            "8: redundant-cast: `other` already has the type `string?`",
            "12: redundant-cast: `other` already has the type `string`",
        ],
        Fixed::To(r#"
--- @param name string
--- @param other string?
return function(name, other)
  print(name)
  print(name)
  print(other)
  --- @cast other -nil
  print(other:upper())
  print(other)
end
"#),
    );
}

#[test]
fn applies_one_once_also_above_a_line_with_a_statement_inside_another() {
    finds(
        r#"
--- @param name string?
--- @param short boolean
return function(name, short)
  --- @cast name string
  if short then return name:sub(1, 1) end
  return name:upper()
end
"#,
        &[],
        Fixed::Same,
    );
}

#[test]
fn keeps_one_that_says_something_and_one_about_a_value_of_any_type() {
    finds(
        r#"
--- @param item any
--- @param size integer
return function(item, size)
  --- @cast item string
  print(item:upper())
  --- @cast size number
  return size
end
"#,
        &[
            "1: explicit-any: nothing checks a value of type `any`: write its real type, or `unknown`",
        ],
        Fixed::Same,
    );
}

#[test]
fn reports_each_name_that_the_function_does_not_have_and_leaves_it_to_the_author() {
    finds(
        r#"
--- @param unit string
--- @param on_refresh fun()
--- @param on_refresh.wide boolean
return function(unit, refresh)
  print(unit)
  refresh()
end
"#,
        &[
            "2: undefined-doc-param: the function has no parameter `on_refresh`",
            "4: missing-param-type: `refresh` has no type",
        ],
        Fixed::Same,
    );
}

#[test]
fn knows_self_varargs_and_the_fields_of_a_parameter() {
    finds(
        r#"
--- @class demo.Box
local Box = {}

--- @param self demo.Box
--- @param opts table
--- @param opts.wide boolean
--- @param ... string
function Box:show(opts, ...) return self, opts, ... end

--- @param ... string
function Box.none() end

return Box
"#,
        &[
            "5: bare-type: nothing says what a `table` holds: write its fields, or a type such as `table<string, integer>`",
            "10: undefined-doc-param: the function has no parameter `...`",
        ],
        Fixed::Same,
    );
}

#[test]
fn gives_no_type_to_the_code_after_the_string() {
    finds(
        r#"
local text = [[
--- @type string
]] local count = 1
return text, count + 1
"#,
        &[],
        Fixed::Same,
    );
}

#[test]
fn declares_no_type() {
    finds(
        r#"
local text = [[
--- @class demo.Ghost
--- @field name string
]]
--- @param ghost demo.Ghost
local function show(ghost) return ghost.name end
return { text, show }
"#,
        &[
            "5: undefined-type: nothing declares the type 'demo.Ghost'",
        ],
        Fixed::Same,
    );
}

#[test]
fn casts_nothing() {
    finds(
        r#"
local count = 1
local text = [[
--- @cast count string
]] .. '--[[@as integer]]'
return text:upper(), count + 1
"#,
        &[],
        Fixed::Same,
    );
}

#[test]
fn warns_about_each_any_that_an_annotation_writes() {
    finds(
        r#"
--- @class demo.Box
--- @field value any
--- @field any string a name, such as any other
local Box = {}

--- @param items table<string, any[]>
--- @param use fun(item: any): string
--- @return any
function Box.map(items, use)
  local first = items.a --[=[@as any]=]
  return use(first)
end

--- @param item unknown
function Box.put(item)
  --- @diagnostic disable-next-line: explicit-any
  local value = item --[=[@as any]=]
  Box.value = value
end

return Box
"#,
        &[
            "2: explicit-any: nothing checks a value of type `any`: write its real type, or `unknown`",
            "6: explicit-any: nothing checks a value of type `any`: write its real type, or `unknown`",
            "7: explicit-any: nothing checks a value of type `any`: write its real type, or `unknown`",
            "8: explicit-any: nothing checks a value of type `any`: write its real type, or `unknown`",
            "10: explicit-any: nothing checks a value of type `any`: write its real type, or `unknown`",
        ],
        Fixed::Same,
    );
}

#[test]
fn leaves_the_comments_of_a_build_output_alone() {
    let folder = project(&[
        ("lua/demo/made.build.lua", "return \"return 1\"\n"),
        ("lua/demo/made.lua", "---@diagnostic disable\nreturn 1\n"),
    ]);
    assert!(check(&folder.0).is_empty());
}

#[test]
fn a_tag_describes_each_parameter_once() {
    expects(
        r#"
--- @param size integer
--- @param size string -- expect: duplicate-doc-param
--- @param opts { wide: boolean }
--- @param opts.wide boolean
return function(size, opts) return size, opts end
"#,
    );
}

#[test]
fn a_comment_is_about_the_whole_line_not_about_a_statement_inside_it() {
    expects(
        r#"
local M = {}
--- @class demo.Count
--- @field total integer
--- @param t { n: integer|string }
function M.set(t) t.n = 'x' end
--- @type { n: integer }
local count = { n = 1 }
M.set(count) -- expect: param-type-mismatch

local size = 1
M.grow = function() size = size + 1 end --- @type fun()
if size > 1 then size = 5 end --- @type string
return { M, size }
"#,
    );
}
