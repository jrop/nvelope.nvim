use super::*;

/// Runs `nvl check --fix` on a project that has only `source`, and returns what the file holds
/// after the run.
fn fix(source: &str) -> (String, Output) {
    let project = Project::new(&[("lua/myplug/init.lua", source)]);
    let output = project.nvl(&["check", "--fix"]);
    (project.read("lua/myplug/init.lua"), output)
}

#[test]
fn removes_a_cast_to_the_type_that_the_value_has() {
    let (fixed, output) = fix("\
--- @param name string
return function(name)
  local key = name --[[@as string]]
  return key .. (name --[[@as string]]) -- a comment that stays
end
");
    assert_eq!(
        fixed,
        "\
--- @param name string
return function(name)
  local key = name
  return key .. (name) -- a comment that stays
end
"
    );
    assert_eq!(output.code, Some(0), "{output:#?}");
    assert_eq!(output.stdout, "fixed 2 findings\n");
    assert_eq!(output.stderr, "0 errors, 0 warnings in 1 file\n");
}

#[test]
fn drops_an_else_after_branches_that_all_return() {
    let (fixed, _) = fix("\
--- @param n integer
return function(n)
  if n > 0 then
    return 'more'
  elseif n < 0 then
    return 'less'
  else
    -- Neither.
    local word = 'same'
    return word
  end
end
");
    assert_eq!(
        fixed,
        "\
--- @param n integer
return function(n)
  if n > 0 then
    return 'more'
  elseif n < 0 then
    return 'less'
  end
  -- Neither.
  local word = 'same'
  return word
end
"
    );
}

#[test]
fn leaves_an_else_alone_when_its_locals_could_reach_the_code_below_it() {
    let source = "\
local word = 'outer'

--- @param n integer
return function(n)
  if n > 0 then
    return 'more'
  else
    local word = 'inner'
    print(word)
  end
  return word
end
";
    let (fixed, output) = fix(source);
    assert_eq!(fixed, source);
    contains(&output.ok(), "else-after-return");
}

#[test]
fn leaves_an_else_alone_when_an_until_condition_could_read_its_locals() {
    let source = "\
local done = true
repeat
  if not done then
    return
  else
    local done = false
    print(done)
  end
until done
";
    assert_eq!(fix(source).0, source);
}

#[test]
fn keeps_the_comments_of_a_condition() {
    let (fixed, _) = fix("\
--- @param a unknown
--- @param b unknown
return function(a, b)
  if
    a -- the first
    and b -- the second
  then -- both
    print(a)
    print(b)
  end -- done
end
");
    let words: Vec<&str> = fixed.split_whitespace().collect();
    assert_eq!(
        words.join(" "),
        "--- @param a unknown --- @param b unknown return function(a, b) if not a -- the first or not b \
         -- the second then return end -- both print(a) print(b) -- done end"
    );
}

#[test]
fn fixes_what_an_earlier_fix_uncovers_and_lists_what_is_left() {
    let (fixed, output) = fix("\
--- @param a unknown
--- @param b unknown
return function(a, b)
  if a then
    print(a)
    if b then
      print(b)
      undefined_thing()
    end
  end
end
");
    assert_eq!(
        fixed,
        "\
--- @param a unknown
--- @param b unknown
return function(a, b)
  if not a then return end
  print(a)
  if not b then return end
  print(b)
  undefined_thing()
end
"
    );
    assert_eq!(
        output.stdout,
        "fixed 2 findings\n\
         lua/myplug/init.lua:8:3: error: undefined-global: 'undefined_thing' is not a known global\n"
    );
    assert_eq!(output.stderr, "1 error, 0 warnings in 1 file\n");
    assert_eq!(output.code, Some(1));
}

#[test]
fn leaves_findings_that_a_comment_turns_off_and_does_not_touch_a_file_without_a_fix() {
    let source = "\
--- @param name string
return function(name)
      --- @diagnostic disable-next-line: redundant-cast
      return name --[[@as string]]
end
";
    let (fixed, output) = fix(source);
    assert_eq!(fixed, source);
    assert_eq!(output.stdout, "");
    assert_eq!(output.stderr, "0 errors, 0 warnings in 1 file\n");
}

#[test]
fn does_not_edit_what_a_build_script_writes() {
    let script = "return '--- @param name string\\nreturn function(name) return name --[[@as string]] end'\n";
    let project = Project::new(&[("lua/myplug/made.build.lua", script)]);
    project.nvl(&["build"]).ok();
    let output = project.read("lua/myplug/made.lua");
    let report = project.nvl(&["check", "--fix"]).stdout;
    assert_eq!(project.read("lua/myplug/made.lua"), output);
    contains(&report, "redundant-cast");
}

#[test]
fn adds_the_async_tag() {
    let source = "\
local M = {}

--- Waits for the next event.
--- @param name string
--- @return string
function M.next_event(name)
  coroutine.yield()
  return name
end

--- Waits.
function M.wait() coroutine.yield() end

return M
";
    let (fixed, output) = fix(source);
    let wanted = source
        .replace("--- @param", "--- @async\n--- @param")
        .replace("function M.wait", "--- @async\nfunction M.wait");
    assert_eq!(fixed, wanted);
    assert_eq!(output.stdout, "fixed 2 findings\n");
    assert_eq!(output.stderr, "0 errors, 0 warnings in 1 file\n");
}

/// Fixes `source` in a project that has a types module and reports casts which nothing proves.
fn fix_casts(source: &str) -> (Project, Output) {
    let project = Project::new(&[
        ("nvelope.json", r#"{ "name": "myplug", "diagnostics": { "unchecked-cast": "warning" } }"#),
        ("lua/myplug/types.build.lua", "return require('nvl.types').generate()\n"),
        ("lua/myplug/init.lua", source),
    ]);
    let output = project.nvl(&["check", "--fix"]);
    (project, output)
}

#[test]
fn turns_a_cast_that_nothing_proves_into_a_check() {
    let (project, output) = fix_casts("\
-- What the plugin does.
local M = {}

--- @alias myplug.Mode 'n'|'v'

--- @param raw unknown
--- @param mode unknown
--- @return string, myplug.Mode?
function M.name(raw, mode)
  local letter = 'a' .. (raw --[[@as string]])
  --- @cast mode myplug.Mode?
  return letter, mode
end

--- @param raw unknown
--- @return 'a'|'b'
function M.letter(raw) return raw --[[@as 'a'|'b']] end

return M
");
    assert_eq!(
        project.read("lua/myplug/init.lua"),
        "\
local types = require 'myplug.types'
-- What the plugin does.
local M = {}

--- @alias myplug.Mode 'n'|'v'

--- @param raw unknown
--- @param mode unknown
--- @return string, myplug.Mode?
function M.name(raw, mode)
  local letter = 'a' .. (types.check(raw, 'string'))
  types.check(mode, 'myplug.Mode?')
  return letter, mode
end

--- @param raw unknown
--- @return 'a'|'b'
function M.letter(raw) return types.check(raw, \"'a'|'b'\") end

return M
"
    );
    contains(&output.stdout, "fixed 3 findings");
    contains(&output.stderr, "0 errors, 0 warnings");
    assert_eq!(project.lua("return require('myplug').name('b', 'n')"), json!("ab"));
    let error = project.lua("return select(2, pcall(require('myplug').letter, 'c'))");
    contains(error.as_str().unwrap(), "expected 'a'|'b', got \"c\"");
    assert!(!project.nvl(&["check"]).stderr.contains("stale"));
}

#[test]
fn puts_the_types_module_below_the_first_requires_or_uses_the_name_that_it_has() {
    let body = "--- @param raw unknown\nreturn function(raw) return other, raw --[[@as string]] end\n";
    let fixed = |head: &str| {
        let (project, _) = fix_casts(&format!("{head}{body}"));
        project.write("lua/myplug/other.lua", "return 1\n");
        project.read("lua/myplug/init.lua")
    };
    contains(
        &fixed("local other = require 'myplug.other' -- One.\n"),
        "local other = require 'myplug.other' -- One.\nlocal types = require 'myplug.types'\n",
    );
    let named = fixed("local t = require 'myplug.types'\nlocal other = 1\n");
    contains(&named, "return other, t.check(raw, 'string') end");
    assert!(!named.contains("local types"), "{named}");
}

#[test]
fn keeps_a_cast_that_a_check_could_change_the_meaning_of() {
    let source = "\
--- @class myplug.Opts
--- @field name string

--- @param raw unknown
--- @param get fun(): unknown, integer
--- @param types integer
--- @param other unknown
return function(raw, get, types, other)
  --- @cast raw string
  (print)(raw, types)
  local opts = other --[[@as myplug.Opts]]
  local call = other --[[@as fun()]]
  print(opts, call)
  return get() --[[@as string]]
end
";
    let (project, output) = fix_casts(source);
    assert_eq!(project.read("lua/myplug/init.lua"), source);
    contains(&output.stderr, "0 errors, 4 warnings");
}

#[test]
fn leaves_the_type_of_a_parameter_to_the_author() {
    let source = "return function(n) return n / 2 end\n";
    let (fixed, output) = fix(source);
    assert_eq!(fixed, source);
    contains(&output.stdout, "missing-param-type: `n` has no type: the body uses it as `number`");
}
