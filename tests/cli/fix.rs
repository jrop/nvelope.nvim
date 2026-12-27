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
    assert_eq!(output.ok(), "fixed 2 findings\n0 errors, 0 warnings in 1 file\n");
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
         lua/myplug/init.lua:8:3: error: undefined-global: 'undefined_thing' is not a known global\n\
         1 error, 0 warnings in 1 file\n"
    );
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
    assert_eq!(output.stdout, "0 errors, 0 warnings in 1 file\n");
}

#[test]
fn does_not_edit_what_a_build_script_writes() {
    let output = "--- @param name string\nreturn function(name) return name --[[@as string]] end\n";
    let project =
        Project::new(&[("lua/myplug/made.build.lua", "return \"return 1\"\n"), ("lua/myplug/made.lua", output)]);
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
    assert_eq!(output.stdout, "fixed 2 findings\n0 errors, 0 warnings in 1 file\n");
}
