local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local M = require 'nvelope.parser'
local check_coverage = require 'spec.parser.coverage'
local lua51 = require 'spec.parser.lua51'
if not lua51 then
  Test.pending 'compile (Lua 5.1 is not installed)'
  return
end

---@param source string
---@return string
local function compile(source)
  local compiled = M.compile(source)
  assert.equal(M.compile(compiled), compiled, 'the output still has syntax to lower')
  return compiled
end

local DESCRIBE_RESULTS = [[
local function describe(...)
  local lines = {}
  for i = 1, select('#', ...) do
    local value = select(i, ...)
    lines[i] = type(value) .. ' ' .. tostring(value)
  end
  return table.concat(lines, '\n')
end
]]

---Neovim gives every build LuaBitOp's `bit` module, which plain `lua5.1` lacks,
---so the Lua 5.1 run gets these stand-ins for the functions that compiled code calls.
local BIT_LIBRARY = [[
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
]]

---@param code string
---@return string
local function run_in_lua51(code)
  local harness = BIT_LIBRARY
    .. DESCRIBE_RESULTS
    .. "local chunk, message = loadstring(io.read '*a') "
    .. 'if not chunk then error(message, 0) end '
    .. 'io.write(describe(chunk()))'
  local result = vim.system({ lua51, '-e', harness }, { stdin = code }):wait()
  assert.equal(
    result.code,
    0,
    'Lua 5.1 failed:\n' .. (result.stderr or '') .. '\n--- output:\n' .. code
  )
  return result.stdout --[[@as string]]
end

---@type function
local describe_results = assert(loadstring(DESCRIBE_RESULTS .. 'return describe'))()

---@param source string
---@return unknown[]
local function run(source)
  local compiled = compile(source)
  local chunk = assert(loadstring(compiled))
  local results = { chunk() }
  assert.equal(run_in_lua51(compiled), describe_results(chunk()), 'Lua 5.1 gives other results')
  return results
end

describe('compile', function()
  it('returns the syntax tree of its output, and lowers a tree it is given', function()
    local source = 'x += 1\n'
    local out, chunk = M.compile(source, M.parse(source).ast)
    assert.equal(out, 'x = x + (1)\n')
    check_coverage(chunk, out)
  end)

  it('spells the alternate operator spellings the standard way', function()
    local source = 'return 1 && 2, nil || 3, 1 != 2, !nil, !(false)'
    assert.equal(compile(source), 'return 1 and 2, nil or 3, 1 ~= 2, not nil, not(false)')
    assert.deep_equal(run(source), { 2, 3, true, true, true })
  end)

  it('turns const into local and drops the underscores in numbers', function()
    local source = 'const x = 1_000; const function f() return x end; return f(), 0b101, 1_0.5'
    assert.equal(
      compile(source),
      'local x = 1000; local function f() return x end; return f(), 5, 10.5'
    )
    assert.deep_equal(run(source), { 1000, 5, 10.5 })
  end)

  it('turns the bitwise operators into calls to the bit library', function()
    local source = 'return 6 & 3, 6 | 3, 6 ~ 3, ~0, 1 << 4, 256 >> 4, -256 ~>> 4'
    assert.equal(
      compile(source),
      'return bit.band(6, 3), bit.bor(6, 3), bit.bxor(6, 3), bit.bnot(0), bit.lshift(1, 4), bit.rshift(256, 4), bit.arshift(-256, 4)'
    )
    assert.deep_equal(run(source), { 2, 7, 5, -1, 16, 16, -16 })
  end)

  it('expands compound assignments, evaluating an indexed target once', function()
    assert.equal(
      compile 'x += 3; b |= 1; t.n ..= "s"; t[k] *= 2',
      table.concat({
        'x = x + (3)',
        'b = bit.bor(b, 1)',
        'do local __nvl_object = t; __nvl_object.n = __nvl_object.n .. ("s") end',
        'do local __nvl_object, __nvl_key = t, k; '
          .. '__nvl_object[__nvl_key] = __nvl_object[__nvl_key] * (2) end',
      }, '; ')
    )
    local source = table.concat({
      'local x = 2; x += 3; x -= 1; x *= 2; x /= 4; x %= 3',
      'local s = "a"; s ..= "b"',
      'local b = 6; b |= 1; b &= 3; b ~= 1; b <<= 2; b >>= 1; b ~>>= 1',
      'local t = { n = 1, [2] = 10 }; t.n += 1; t[2] *= 2',
      'local calls = 0; local function key() calls += 1; return "n" end',
      't[key()] += 5',
      'return x, s, b, t.n, t[2], calls',
    }, '\n')
    assert.deep_equal(run(source), { 2, 'ab', 2, 7, 20, 1 })
  end)

  it('turns arrow functions into function expressions', function()
    local source = "return (x -> x * 2)(3), (|a, b| -> a + b)(1, 2), (|| -> 7)(), (|...| -> select('#', ...))(1, 2), (x -> do return x + 1 end)(1)"
    assert.equal(
      compile(source),
      "return (function(x) return x * 2 end)(3), (function(a, b) return a + b end)(1, 2), (function() return 7 end)(), (function(...) return select('#', ...) end)(1, 2), (function(x) return x + 1 end)(1)"
    )
    assert.deep_equal(run(source), { 6, 3, 7, 2, 2 })
  end)

  it(
    'turns a ternary into an and/or over one-item tables, so a false branch value survives',
    function()
      local source = 'local function pick(c) return c ? false : 2 end; return pick(true), pick(nil), 1 or nil ? "y" : "n"'
      assert.equal(
        compile(source),
        'local function pick(c) return ((c) and {false} or {2})[1] end; return pick(true), pick(nil), ((1 or nil) and {"y"} or {"n"})[1]'
      )
      assert.deep_equal(run(source), { false, 2, 'y' })
    end
  )

  it(
    'turns ?? into a closure that evaluates its left side once and its right side only when needed',
    function()
      assert.equal(
        compile 'return a ?? b',
        'return (function(__nvl_value) if __nvl_value == nil then return (b) end return __nvl_value end)(a)'
      )
      local source = table.concat({
        "local function f(...) local a = nil; return a ?? select('#', ...), false ?? 1, 0 ?? 1 end",
        'local calls = 0; local function g() calls = calls + 1 end',
        'local __nvl_value = 5; local r = __nvl_value ?? g()',
        'return r, calls, f(1, 2, 3)',
      }, '\n')
      assert.deep_equal(run(source), { 5, 0, 3, false, 0 })
    end
  )

  it('turns a ?. chain into a closure that stops at nil', function()
    assert.equal(
      compile 'return a?.b.c',
      'return (function(__nvl_value) if __nvl_value == nil then return nil end return __nvl_value.b.c end)(a)'
    )
    local source = table.concat({
      'local t = { a = { b = 1 }, f = function(x) return x end }',
      'local m = { v = 3 }; function m:get(n) return self.v + (n or 0) end',
      'local none = nil',
      'local results = {}',
      'local function add(...) for i = 1, select("#", ...) do results[#results + 1] = tostring((select(i, ...))) end end',
      'add(t?.a.b, none?.a.b, t?.f(5), none?.f(5), t.a?.["b"], none?.["x"], t?.f "s")',
      'add(m?.:get(1), none?.:get(), m:get?.(2), m:missing?.(), m:get?."1")',
      'local function va(...) return t?.f(...) end',
      'add(va(9))',
      'local y = 1',
      't?.f(y)',
      'return table.concat(results, ",")',
    }, '\n')
    assert.deep_equal(run(source), { '1,nil,5,nil,1,nil,s,4,nil,5,nil,4,9' })
  end)

  it('turns continue into a break out of a repeat ... until true around the loop body', function()
    assert.equal(compile 'while x do continue end', 'while x do repeat do break end until true end')
    assert.equal(
      compile 'while x do if a then continue end break end',
      'while x do local __nvl_break = false repeat if a then do break end end '
        .. 'do __nvl_break = true break end until true if __nvl_break then break end end'
    )
    local source = table.concat({
      'local out = {}',
      'for i = 1, 5 do if i % 2 == 0 then continue end local s = i * 10 out[#out + 1] = s end',
      'local j = 0',
      'while j < 9 do j = j + 1 if j == 2 then continue end if j == 4 then break end out[#out + 1] = -j end',
      'local k = 0',
      'repeat k = k + 1 if k == 1 then continue end out[#out + 1] = k * 100 until k >= 3',
      'for _, v in ipairs { 1, 2, 3 } do',
      '  for w = 1, 2 do if w == 1 then continue end out[#out + 1] = v * 1000 + w end',
      '  if v == 1 then continue end',
      '  local f = function() for _ = 1, 1 do break end return v end',
      '  if v == 3 then break end',
      '  out[#out + 1] = f()',
      'end',
      'return table.concat(out, ",")',
    }, '\n')
    assert.deep_equal(run(source), { '10,30,50,-1,-3,200,300,1002,2002,2,3002' })
  end)

  it(
    'raises on a continue in a repeat loop whose until condition reads a local of the loop body',
    function()
      assert.raises(
        function() M.compile 'repeat local done = f() if done then continue end until done' end,
        "cannot compile: 1:38: continue in a repeat loop whose until condition reads the body's local 'done'"
      )
    end
  )

  it(
    'raises on source with syntax errors, and on a continue with no loop around it in its function',
    function()
      assert.raises(function() M.compile 'local = 1' end, 'cannot compile: 1:7:')
      assert.raises(
        function() M.compile 'while x do local f = function() continue end end' end,
        'cannot compile: 1:33: continue outside a loop'
      )
    end
  )

  it(
    'wraps a lowered ?. call statement in do ... end, so it cannot continue the previous line',
    function()
      assert.equal(
        compile 'a?.b()',
        'do (function(__nvl_value) if __nvl_value == nil then return nil end return __nvl_value.b() end)(a) end'
      )
    end
  )

  it(
    'drops each semicolon that does not follow a statement, which Lua 5.1 rejects',
    function()
      assert.equal(compile ';;x = 1;; y = 2; do ; end return;;', 'x = 1; y = 2; do  end return;')
    end
  )

  it('skips an assignment through ?. when the base is nil, without evaluating the value', function()
    assert.equal(
      compile 'a?.b = 1',
      'do local __nvl_value = a; if __nvl_value ~= nil then __nvl_value.b = 1 end end'
    )
    local source = table.concat({
      'local calls = 0; local function v() calls = calls + 1; return 1 end',
      'local none = nil; local t = { b = {} }',
      'none?.b = v()',
      't?.b.c = v()',
      't?.["k"] = 2',
      'local n = { n = 1 }; n?.n += 1; none?.n += 1',
      'return calls, t.b.c, t.k, n.n',
    }, '\n')
    assert.deep_equal(run(source), { 1, 1, 2, 2 })
  end)

  it('raises on goto and labels, which Lua 5.1 does not have', function()
    assert.raises(
      function() M.compile 'do goto done end ::done::' end,
      'cannot compile: 1:4: Lua 5.1 has no goto'
    )
    assert.raises(
      function() M.compile 'local goto = 1 ::done::' end,
      'cannot compile: 1:16: Lua 5.1 has no labels'
    )
  end)

  it('writes binary literals and hex fractions as decimal numbers', function()
    local source = 'return 0b101, 0B1_1, 0x1.8, 0x1p4, 0x.8P1, 0xff, 0b' .. ('1'):rep(60)
    assert.equal(compile(source), 'return 5, 3, 1.5, 16, 1, 0xff, 1152921504606846976')
    assert.deep_equal(run(source), { 5, 3, 1.5, 16, 1, 255, 2 ^ 60 })
  end)

  it('raises on 64-bit integer and imaginary literals, which Lua 5.1 does not have', function()
    assert.raises(
      function() M.compile 'return 1LL' end,
      'cannot compile: 1:8: Lua 5.1 has no 64-bit integer literals'
    )
    assert.raises(
      function() M.compile 'return 2ull' end,
      'cannot compile: 1:8: Lua 5.1 has no 64-bit integer literals'
    )
    assert.raises(
      function() M.compile 'return 3i' end,
      'cannot compile: 1:8: Lua 5.1 has no imaginary number literals'
    )
  end)

  it('writes the escapes that only LuaJIT reads as decimal escapes', function()
    local source =
      'return "\\x41\\z\n     B", \'\\u{48}\\u{20AC}\\u{1F600}\', "\\\\x41\\\\z", [[\\x41]]'
    assert.equal(
      compile(source),
      'return "\\065B", \'\\072\\226\\130\\172\\240\\159\\152\\128\', "\\\\x41\\\\z", [[\\x41]]'
    )
    assert.deep_equal(run(source), { 'AB', 'H€😀', '\\x41\\z', '\\x41' })
  end)

  it(
    'raises the level of a long bracket that holds [[, and drops a BOM and line directives',
    function()
      local source = '\239\187\191# 1 "x.lua"\n--[[ [[ ]]\nreturn [[ [[ ]=]], [=[ [[ ]=]'
      assert.equal(compile(source), '\n--[=[ [[ ]=]\nreturn [==[ [[ ]=]==], [=[ [[ ]=]')
      assert.deep_equal(run(source), { ' [[ ]=', ' [[ ' })
    end
  )
end)
