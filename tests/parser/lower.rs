use super::coverage::check_coverage;
use nvelope::parser::{Diagnostic, lower, parse, parse_syntax};
use std::io::Write;
use std::process::{Command, Stdio};

fn failure(Diagnostic { span, message }: Diagnostic) -> String {
    format!("{}:{}: {}", span.line, span.column, String::from_utf8_lossy(&message))
}

pub fn try_compile(source: &str) -> Result<String, String> {
    let tree = lower(parse_syntax(source.as_bytes())).map_err(failure)?;
    let compiled = String::from_utf8(tree.source.clone()).unwrap();
    let again = lower(tree).map_err(failure)?;
    assert_eq!(again.source, compiled.as_bytes(), "the output still has syntax to lower");
    Ok(compiled)
}

fn compile(source: &str) -> String {
    try_compile(source).unwrap()
}

/// Neovim gives every build LuaBitOp's `bit` module, which plain `lua5.1` lacks, so
/// the Lua 5.1 run gets these stand-ins for the functions that lowered code calls.
const BIT_LIBRARY: &str = "
local TWO_32 = 2 ^ 32
local function tobit(x)
  x = x % TWO_32
  if x >= 2 ^ 31 then return x - TWO_32 end
  return x
end
local function bitwise(keep)
  return function(a, b)
    a, b = a % TWO_32, b % TWO_32
    local result, place = 0, 1
    for _ = 1, 32 do
      local x, y = a % 2, b % 2
      if keep(x == 1, y == 1) then result = result + place end
      a, b, place = (a - x) / 2, (b - y) / 2, place * 2
    end
    return tobit(result)
  end
end
bit = {
  band = bitwise(function(x, y) return x and y end),
  bor = bitwise(function(x, y) return x or y end),
  bxor = bitwise(function(x, y) return x ~= y end),
  bnot = function(a) return tobit(-1 - a) end,
  lshift = function(a, n)
    for _ = 1, n % 32 do a = a * 2 % TWO_32 end
    return tobit(a)
  end,
  rshift = function(a, n) return tobit(math.floor(a % TWO_32 / 2 ^ (n % 32))) end,
  arshift = function(a, n) return math.floor(tobit(a) / 2 ^ (n % 32)) end,
}
";

const DESCRIBE_RESULTS: &str = "
local function describe(...)
  local lines = {}
  for i = 1, select('#', ...) do
    local value = select(i, ...)
    lines[i] = type(value) .. ' ' .. tostring(value)
  end
  return table.concat(lines, ', ')
end
";

/// Runs `script` in Lua 5.1 itself, which reads `stdin`. Nothing when this machine
/// has no Lua 5.1.
pub fn lua51(script: &str, stdin: &[u8]) -> Option<String> {
    let mut command = Command::new("lua5.1");
    command.args(["-e", script]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let Ok(mut child) = command.spawn() else {
        eprintln!("skipped a check, because lua5.1 is not installed");
        return None;
    };
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    let output = child.wait_with_output().unwrap();
    let failure = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "Lua 5.1 failed: {failure}\n{}", String::from_utf8_lossy(stdin));
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// What the lowered source returns, in LuaJIT and in Lua 5.1. LuaJIT also runs the source
/// itself, which has to return the same.
fn run(source: &str) -> String {
    let compiled = compile(source);
    let lua = mlua::Lua::new();
    let describe: mlua::Function = lua.load(format!("{DESCRIBE_RESULTS} return describe")).eval().unwrap();
    let results: mlua::MultiValue = lua.load(&compiled).eval().unwrap();
    let results: String = describe.call(results).unwrap();
    let native: mlua::MultiValue = lua.load(source).eval().unwrap();
    assert_eq!(describe.call::<String>(native).unwrap(), results, "LuaJIT's own syntax gives other results");
    let harness = format!(
        "{BIT_LIBRARY}{DESCRIBE_RESULTS} local chunk, message = loadstring(io.read '*a') \
         if not chunk then error(message, 0) end io.write(describe(chunk()))"
    );
    if let Some(theirs) = lua51(&harness, compiled.as_bytes()) {
        assert_eq!(theirs, results, "Lua 5.1 gives other results");
    }
    results
}

#[test]
fn returns_the_syntax_tree_of_its_output_and_lowers_a_tree_it_is_given() {
    let tree = lower(parse(b"x += 1\n")).unwrap();
    assert_eq!(tree.source, b"x = x + (1)\n");
    check_coverage(&tree);
}

#[test]
fn spells_the_alternate_operator_spellings_the_standard_way() {
    let source = "return 1 && 2, nil || 3, 1 != 2, !nil, !(false)";
    assert_eq!(compile(source), "return 1 and 2, nil or 3, 1 ~= 2, not nil, not(false)");
    assert_eq!(run(source), "number 2, number 3, boolean true, boolean true, boolean true");
}

#[test]
fn turns_const_into_local_and_drops_the_underscores_in_numbers() {
    let source = "const x = 1_000; const function f() return x end; return f(), 0b101, 1_0.5";
    let wanted = "local x = 1000; local function f() return x end; return f(), 5, 10.5";
    assert_eq!(compile(source), wanted);
    assert_eq!(run(source), "number 1000, number 5, number 10.5");
}

#[test]
fn turns_the_bitwise_operators_into_calls_to_the_bit_library() {
    let source = "return 6 & 3, 6 | 3, 6 ~ 3, ~0, 1 << 4, 256 >> 4, -256 ~>> 4";
    let wanted = "return bit.band(6, 3), bit.bor(6, 3), bit.bxor(6, 3), bit.bnot(0), bit.lshift(1, 4), \
        bit.rshift(256, 4), bit.arshift(-256, 4)";
    assert_eq!(compile(source), wanted);
    assert_eq!(run(source), "number 2, number 7, number 5, number -1, number 16, number 16, number -16");
}

#[test]
fn expands_compound_assignments_evaluating_an_indexed_target_once() {
    let wanted = "x = x + (3); b = bit.bor(b, 1); \
        do local __nvl_object = t; __nvl_object.n = __nvl_object.n .. (\"s\") end; \
        do local __nvl_object, __nvl_key = t, k; \
        __nvl_object[__nvl_key] = __nvl_object[__nvl_key] * (2) end";
    assert_eq!(compile("x += 3; b |= 1; t.n ..= \"s\"; t[k] *= 2"), wanted);
    let source = "local x = 2; x += 3; x -= 1; x *= 2; x /= 4; x %= 3
local s = \"a\"; s ..= \"b\"
local b = 6; b |= 1; b &= 3; b ~= 1; b <<= 2; b >>= 1; b ~>>= 1
local t = { n = 1, [2] = 10 }; t.n += 1; t[2] *= 2
local calls = 0; local function key() calls += 1; return \"n\" end
t[key()] += 5
return x, s, b, t.n, t[2], calls";
    assert_eq!(run(source), "number 2, string ab, number 2, number 7, number 20, number 1");
}

#[test]
fn turns_arrow_functions_into_function_expressions() {
    let source = "return (x -> x * 2)(3), (|a, b| -> a + b)(1, 2), (|| -> 7)(), \
        (|...| -> select('#', ...))(1, 2), (x -> do return x + 1 end)(1)";
    let wanted = "return (function(x) return x * 2 end)(3), (function(a, b) return a + b end)(1, 2), \
        (function() return 7 end)(), (function(...) return select('#', ...) end)(1, 2), \
        (function(x) return x + 1 end)(1)";
    assert_eq!(compile(source), wanted);
    assert_eq!(run(source), "number 6, number 3, number 7, number 2, number 2");
}

#[test]
fn turns_a_ternary_into_an_and_or_over_one_item_tables_so_a_false_branch_value_survives() {
    let source = "local function pick(c) return c ? false : 2 end; \
        return pick(true), pick(nil), 1 or nil ? \"y\" : \"n\"";
    let wanted = "local function pick(c) return ((c) and {false} or {2})[1] end; \
        return pick(true), pick(nil), ((1 or nil) and {\"y\"} or {\"n\"})[1]";
    assert_eq!(compile(source), wanted);
    assert_eq!(run(source), "boolean false, number 2, string y");
}

#[test]
fn turns_coalesce_into_a_closure_that_evaluates_its_left_side_once_and_its_right_side_only_when_needed() {
    let wanted = "return (function(__nvl_value) if __nvl_value == nil then return (b) end \
        return __nvl_value end)(a)";
    assert_eq!(compile("return a ?? b"), wanted);
    let source = "local function f(...) local a = nil; return a ?? select('#', ...), false ?? 1, 0 ?? 1 end
local calls = 0; local function g() calls = calls + 1 end
local __nvl_value = 5; local r = __nvl_value ?? g()
return r, calls, f(1, 2, 3)";
    assert_eq!(run(source), "number 5, number 0, number 3, boolean false, number 0");
}

#[test]
fn turns_a_default_for_a_local_into_an_and_or_when_the_default_is_known_to_be_true_or_false() {
    let source = "local a, b = nil, 1; return a ?? 80, a ?? { b }, a ?? false, a ?? b";
    let wanted = "local a, b = nil, 1; return (a == nil and 80 or a), (a == nil and { b } or a), \
        (a ~= nil and a), (function(__nvl_value) if __nvl_value == nil then return (b) end \
        return __nvl_value end)(a)";
    assert_eq!(compile(source), wanted);
    let source = "local none, no, five, t = nil, false, 5, {}
local function pick(v) return v ?? 'd', v ?? ('p'), v ?? true, v ?? false, v ?? no, v ?? none end
local out = {}
local function add(...) for i = 1, select('#', ...) do out[#out + 1] = tostring((select(i, ...))) end end
add(pick(none)) add(pick(no)) add(pick(five))
add((none ?? function() return 'f' end)(), (none ?? x -> x)(3), none ?? 1 + 1, none ?? no ?? 4, 1 + (none ?? 2))
add(five ?? x -> x, (none ?? (x -> x and nil))(3))
add(t.x?.y ?? 'far', t?.x ?? 'near', none ?? t?.x ?? 'last')
return table.concat(out, ' ')";
    let wanted = "string d p true false false nil false false false false false false 5 5 5 5 5 5 \
        f 3 2 false 3 5 nil far near last";
    assert_eq!(run(source), wanted);
}

#[test]
fn turns_a_nav_chain_into_a_closure_that_stops_at_nil() {
    let wanted = "return (function(__nvl_value) if __nvl_value == nil then return nil end \
        return __nvl_value.b.c end)(a)";
    assert_eq!(compile("return a?.b.c"), wanted);
    let source = "local t = { a = { b = 1 }, f = function(x) return x end }
local m = { v = 3 }; function m:get(n) return self.v + (n or 0) end
local none = nil
local results = {}
local function add(...) for i = 1, select(\"#\", ...) do results[#results + 1] = tostring((select(i, ...))) end end
add(t?.a.b, none?.a.b, t?.f(5), none?.f(5), t.a?.[\"b\"], none?.[\"x\"], t?.f \"s\")
add(m?.:get(1), none?.:get(), m:get?.(2), m:missing?.(), m:get?.\"1\")
local function va(...) return t?.f(...) end
add(va(9))
local y = 1
t?.f(y)
return table.concat(results, \",\")";
    assert_eq!(run(source), "string 1,nil,5,nil,1,nil,s,4,nil,5,nil,4,9");
}

#[test]
fn turns_a_chain_with_several_navs_and_its_default_into_one_closure() {
    let wanted = "local a = 1; return (function(__nvl_value) if __nvl_value ~= nil then __nvl_value = __nvl_value.b end \
        if __nvl_value ~= nil then __nvl_value = __nvl_value.c.d end \
        if __nvl_value == nil then return (80) end return __nvl_value end)(a)";
    assert_eq!(compile("local a = 1; return a?.b?.c.d ?? 80"), wanted);
    let wanted = "return (function(__nvl_value) if __nvl_value == nil then return nil end __nvl_value = __nvl_value.b \
        if __nvl_value == nil then return nil end return __nvl_value.c end)(a)";
    assert_eq!(compile("return a?.b?.c"), wanted);
    let source = "local t = { a = { b = { c = 1, no = false } }, f = function(...) return ... end }
function t:m(...) return self, ... end
local none, calls = nil, 0
local function get(v) calls = calls + 1 return v end
local out = {}
local function add(...) for i = 1, select('#', ...) do out[#out + 1] = tostring((select(i, ...))) end end
add(t?.a?.b?.c ?? 9, t?.a?.x?.c ?? 9, none?.a?.b?.c ?? 9, t.a?.b?.no ?? 9)
add(get(t)?.a?.[get('b')]?.c ?? get(8), get(none)?.a?.[get('b')]?.c ?? get(8), calls)
local function va(...) return t?.f?.(...) ?? select('#', ...), t?.x?.(...) ?? select('#', ...) end
add(va(7, 8))
add(t:m?.()?.a?.b?.c ?? 5, t:x?.()?.a ?? 5, t?.a?.b:x?.() ?? 5)
add((t?.x?.y ?? none?.z ?? t?.a?.b).c)
add(select('#', t?.f?.(1, 2)))
local a, b = t?.f?.(1, 2) add(a, b)
none?.f?.() t?.f?.()
return table.concat(out, ' ')";
    let wanted = "string 1 9 9 false 1 8 4 7 2 1 5 5 1 1 1 2";
    assert_eq!(run(source), wanted);
}

#[test]
fn reads_a_field_of_a_local_with_an_and() {
    let source = "local a = { b = { c = 1 } }; local c, d = a?.b.c; return c";
    let wanted = "local a = { b = { c = 1 } }; local c, d = ((a ~= nil or nil) and a.b.c); return c";
    assert_eq!(compile(source), wanted);
    assert_eq!(run(source), "number 1");
}

#[test]
fn navigates_from_a_local_as_luajit_does() {
    let source = "local none, no, t = nil, false, { b = { c = false }, f = function(...) return ... end }
local calls = 0; local function key() calls = calls + 1; return \"b\" end
local out = {}
local function add(...) for i = 1, select(\"#\", ...) do out[#out + 1] = tostring((select(i, ...))) end end
add(none?.b, none?.[key()], none?.b.c.d, none?.f(key()), calls)
add(t?.b?.c, t.x?.y, t?.x?.y, t?.[key()].c, calls)
add((pcall(function() return no?.b end)))
add((pcall(function() return t?.x.y end)))
if t?.b?.c then add(\"yes\") elseif t?.b then add(\"b\") end
while none?.b do add(\"never\") end
local swapped, other = { b = 1 }, { b = 2 }
local function swap() swapped = other; return \"b\" end
add(swapped?.[swap()])
local later = { b = 1 }
add(later?.[(function() later = other; return \"b\" end)()])
function t:own() return self?.b.c end
add(t:own())
add(select(\"#\", t?.f(1, 2)), select(\"#\", none?.f(1, 2)))
return table.concat(out, \" \")";
    let wanted = run(source);
    assert!(wanted.starts_with("string nil nil nil nil 0 false"), "{wanted}");
}

#[test]
fn gives_an_assignment_and_a_for_loop_each_value_of_a_call_after_a_nav_as_luajit_does() {
    let source = "local none, t = nil, { f = function(...) return ... end }
function t:m(...) return ... end
t.g = t
local function get() return t end
local out = {}
local function add(...) for i = 1, 3 do out[#out + 1] = tostring((select(i, ...))) end end
do local a, b, c = t?.f(1, 2, 3) add(a, b, c) end
local a, b, c = 0, t?.f(1, 2, 3) add(a, b, c)
a, b, c = t?.f(1, 2), 9 add(a, b, c)
a, b, c = none?.f(1, 2, 3) add(a, b, c)
a, b, c = get()?.f(1, 2, 3) add(a, b, c)
a, b, c = t.f?.(1, 2, 3) add(a, b, c)
a, b, c = get():m?.(1, 2, 3) add(a, b, c)
a, b, c = t?.g?.g.f(1, 2, 3) add(a, b, c)
a, b, c = t?.none?.f(1, 2, 3) add(a, b, c)
a, b, c = (t?.f(1, 2, 3)) add(a, b, c)
for x, y in t?.f(next, { k = 5 }) do add(x, y, 0) end
return table.concat(out, ' ')";
    let wanted = "string 1 2 3 0 1 2 1 9 nil nil nil nil 1 2 3 1 2 3 1 2 3 1 2 3 nil nil nil 1 nil nil k 5 0";
    assert_eq!(run(source), wanted);
}

#[test]
fn gives_one_value_for_a_call_after_a_nav_anywhere_else_as_luajit_does() {
    let source = "local t = { f = function(...) return ... end }; function t:m(...) return ... end
local function both() return t end
return select(\"#\", t?.f(1, 2)), select(\"#\", both()?.f(1, 2)), select(\"#\", both():m?.(1, 2))";
    assert_eq!(run(source), "number 1, number 1, number 1");
}

#[test]
fn turns_continue_into_a_break_out_of_a_repeat_until_true_around_the_loop_body() {
    let wanted = "while x do repeat do break end until true end";
    assert_eq!(compile("while x do continue end"), wanted);
    let wanted = "while x do local __nvl_break = false repeat if a then do break end end \
        do __nvl_break = true break end until true if __nvl_break then break end end";
    assert_eq!(compile("while x do if a then continue end break end"), wanted);
    let source = "local out = {}
for i = 1, 5 do if i % 2 == 0 then continue end local s = i * 10 out[#out + 1] = s end
local j = 0
while j < 9 do j = j + 1 if j == 2 then continue end if j == 4 then break end out[#out + 1] = -j end
local k = 0
repeat k = k + 1 if k == 1 then continue end out[#out + 1] = k * 100 until k >= 3
for _, v in ipairs { 1, 2, 3 } do
  for w = 1, 2 do if w == 1 then continue end out[#out + 1] = v * 1000 + w end
  if v == 1 then continue end
  local f = function() for _ = 1, 1 do break end return v end
  if v == 3 then break end
  out[#out + 1] = f()
end
return table.concat(out, \",\")";
    assert_eq!(run(source), "string 10,30,50,-1,-3,200,300,1002,2002,2,3002");
}

fn refusal(source: &str) -> String {
    try_compile(source).unwrap_err()
}

#[test]
fn raises_on_a_continue_in_a_repeat_loop_whose_until_condition_reads_a_local_of_the_loop_body() {
    let wanted = "1:38: continue in a repeat loop whose until condition reads the body's local 'done'";
    assert_eq!(refusal("repeat local done = f() if done then continue end until done"), wanted);
}

#[test]
fn raises_on_source_with_syntax_errors_and_on_a_continue_with_no_loop_around_it_in_its_function() {
    assert!(refusal("local = 1").starts_with("1:7:"));
    let outside = "while x do local f = function() continue end end";
    assert_eq!(refusal(outside), "1:33: continue outside a loop");
}

#[test]
fn wraps_a_lowered_nav_call_statement_in_do_end_so_it_cannot_continue_the_previous_line() {
    let wanted = "do (function(__nvl_value) if __nvl_value == nil then return nil end \
        return __nvl_value.b() end)(a) end";
    assert_eq!(compile("a?.b()"), wanted);
}

#[test]
fn drops_each_semicolon_that_does_not_follow_a_statement_which_lua_51_rejects() {
    let source = ";;x = 1;; y = 2; do ; end return;;";
    assert_eq!(compile(source), "x = 1; y = 2; do  end return;");
}

#[test]
fn skips_an_assignment_through_nav_when_the_base_is_nil_without_evaluating_the_value() {
    let wanted = "do local __nvl_value = a; if __nvl_value ~= nil then __nvl_value.b = 1 end end";
    assert_eq!(compile("a?.b = 1"), wanted);
    let source = "local calls = 0; local function v() calls = calls + 1; return 1 end
local none = nil; local t = { b = {} }
none?.b = v()
t?.b.c = v()
t?.[\"k\"] = 2
local n = { n = 1 }; n?.n += 1; none?.n += 1
return calls, t.b.c, t.k, n.n";
    assert_eq!(run(source), "number 1, number 1, number 2, number 2");
}

#[test]
fn raises_on_goto_and_labels_which_lua_51_does_not_have() {
    assert_eq!(refusal("do goto done end ::done::"), "1:4: Lua 5.1 has no goto");
    assert_eq!(refusal("local goto = 1 ::done::"), "1:16: Lua 5.1 has no labels");
}

#[test]
fn writes_binary_literals_and_hex_fractions_as_decimal_numbers() {
    let source = format!("return 0b101, 0B1_1, 0x1.8, 0x1p4, 0x.8P1, 0xff, 0b{}", "1".repeat(60));
    assert_eq!(compile(&source), "return 5, 3, 1.5, 16, 1, 0xff, 1152921504606846976");
    let wanted = "number 5, number 3, number 1.5, number 16, number 1, number 255, number 1.1529215046068e+18";
    assert_eq!(run(&source), wanted);
    assert_eq!(compile("return 0x1p-1074, 0x.1"), "return 4.9406564584124654e-324, 0.0625");
}

#[test]
fn raises_on_64_bit_integer_and_imaginary_literals_which_lua_51_does_not_have() {
    assert_eq!(refusal("return 1LL"), "1:8: Lua 5.1 has no 64-bit integer literals");
    assert_eq!(refusal("return 2ull"), "1:8: Lua 5.1 has no 64-bit integer literals");
    assert_eq!(refusal("return 3i"), "1:8: Lua 5.1 has no imaginary number literals");
}

#[test]
fn writes_the_escapes_that_only_luajit_reads_as_decimal_escapes() {
    let source = r#"return "\x41\z
     B", '\u{48}\u{20AC}\u{1F600}', "\\x41\\z", [[\x41]]"#;
    let wanted = r#"return "\065B", '\072\226\130\172\240\159\152\128', "\\x41\\z", [[\x41]]"#;
    assert_eq!(compile(source), wanted);
    assert_eq!(run(source), r"string AB, string H€😀, string \x41\z, string \x41");
}

#[test]
fn raises_the_level_of_a_long_bracket_that_holds_another_and_drops_a_bom_and_line_directives() {
    let source = "\u{FEFF}# 1 \"x.lua\"\n--[[ [[ ]]\nreturn [[ [[ ]=]], [=[ [[ ]=]";
    assert_eq!(compile(source), "\n--[=[ [[ ]=]\nreturn [==[ [[ ]=]==], [=[ [[ ]=]");
    assert_eq!(run(source), "string  [[ ]=, string  [[ ");
}
