local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local Lexer = require 'nvelope.parser.lexer'
local parser = require 'nvelope.parser'
local pretty = parser.pretty

--- @param lines string[]
--- @return string
local function text(lines) return table.concat(lines, '\n') .. '\n' end

--- The comments of `source`, sorted, because a new layout may move one past another.
--- @param source string
--- @return string[]
local function comments(source)
  local lexer, out = Lexer.new(source), {}
  repeat
    local token = lexer:next()
    for _, trivia in ipairs(vim.list_extend(vim.list_slice(token.leading), token.trailing)) do
      local kind = trivia.kind --[[@as string]]
      if kind:find 'Comment' then out[#out + 1] = vim.trim(trivia.text) end
    end
  until token.kind == 'EOF'
  table.sort(out)
  return out
end

local SEED = math.floor(tonumber(os.getenv 'FUZZ_SEED') or 1)
local LAYOUTS = 1500

--- Statements whose tokens need care, and which the project's source lacks.
local TRICKY = {
  't[ [[x]] ] = f[ [==[y]==] ]',
  'x = - -y - -(-z)',
  "s = ('a'):rep(2) .. (1)..2",
  "f 'a' { 1 } [[b]]",
  'x = (f()), (...)',
  'x = 2 ^ -3 ^ (4 ^ 5), (2 ^ 3) ^ 4, not (a == b)',
}

--- @return string[]
local function statements()
  local out = vim.list_slice(TRICKY)
  for _, path in ipairs(vim.fn.glob('lua/nvelope/parser/*.lua', false, true) --[[@as string[] ]]) do
    local source = table.concat(vim.fn.readfile(path, 'b'), '\n')
    parser.visit(parser.parse(source).ast, {
      Node = function(node)
        local is_short = node.stop - node.start < 1500
        if is_short and node.kind:find 'Stmt$' then
          out[#out + 1] = source:sub(node.start, node.stop)
        end
      end,
    })
  end
  return out
end

local GAPS = { ' ', '  ', '\n', '\n\n\n', '\n    ' }

--- `source` with other spaces, line breaks and comments between its tokens.
--- @param source string
--- @return string
local function scramble(source)
  local lexer, out = Lexer.new(source), {}
  local comment_rate = math.random() * 0.15
  local token = lexer:next()
  while token.kind ~= 'EOF' do
    local dice = math.random()
    local gap = ' '
    if dice < comment_rate / 2 then
      gap = (' --[[c%d]] '):format(#out)
    elseif dice < comment_rate then
      gap = (' -- c%d\n'):format(#out)
    elseif dice < 0.4 then
      gap = assert(GAPS[math.random(#GAPS)])
    end
    out[#out + 1] = token.text .. gap
    token = lexer:next()
  end
  return table.concat(out)
end

local LONG = ('x'):rep(60)
local FIT = ('y'):rep(30)

describe('pretty', function()
  it('normalizes the spaces, quotes and call parentheses of a statement', function()
    assert.equal(pretty 'local   a,b=f("x"),g({1})', "local a, b = f 'x', g { 1 }\n")
    assert.equal(pretty [[x = "it's"]], [[x = "it's"]] .. '\n')
    assert.equal(pretty [[x = 'a\'b"c\"d']], [[x = 'a\'b"c"d']] .. '\n')
  end)

  it('keeps the parentheses that a following index or call needs', function()
    assert.equal(pretty 'x = f("a").b', "x = f('a').b\n")
    assert.equal(pretty 'x = f "a" (b)', "x = f('a')(b)\n")
  end)

  it('breaks a table that does not fit, and joins one that does', function()
    assert.equal(pretty '\nt = { a = 1,\n b = 2 }', 't = { a = 1, b = 2 }\n')
    assert.equal(
      pretty(('return { %s, { 1, 2 }, %s }'):format(LONG, FIT)),
      text { 'return {', '  ' .. LONG .. ',', '  { 1, 2 },', '  ' .. FIT .. ',', '}' }
    )
  end)

  it(
    'keeps a table open that the user opened on a line of its own',
    function() assert.equal(pretty 't = {\na, b }', text { 't = {', '  a,', '  b,', '}' }) end
  )

  it('puts a short body on one line, and any other on lines of its own', function()
    assert.equal(pretty 'if a then\nreturn\nend', 'if a then return end\n')
    assert.equal(pretty 'local function f(a)\nreturn a\nend', 'local function f(a) return a end\n')
    assert.equal(
      pretty 'function m:f() a() b() end',
      text { 'function m:f()', '  a()', '  b()', 'end' }
    )
  end)

  it(
    'keeps the arguments around a function or table that spans lines',
    function()
      assert.equal(
        pretty 'it("x", function() a() b() end)',
        text { "it('x', function()", '  a()', '  b()', 'end)' }
      )
    end
  )

  it(
    'puts each argument on its own line when they do not fit',
    function()
      assert.equal(
        pretty(('f(%s, %s, 1)'):format(LONG, FIT .. FIT)),
        text { 'f(', '  ' .. LONG .. ',', '  ' .. FIT .. FIT .. ',', '  1', ')' }
      )
    end
  )

  it('breaks an operator chain before its loosest operators', function()
    assert.equal(
      pretty(('return a and %s or b and %s'):format(LONG, FIT)),
      text { 'return a and ' .. LONG, '  or b and ' .. FIT }
    )
    assert.equal(
      pretty(('if %s and %s then a() b() end'):format(LONG, FIT .. FIT)),
      text { 'if', '  ' .. LONG, '  and ' .. FIT .. FIT, 'then', '  a()', '  b()', 'end' }
    )
  end)

  it('puts a value on the line after its = when it fits there', function()
    assert.equal(
      pretty(('local %s = f(%s)'):format(FIT, LONG:sub(3))),
      text { 'local ' .. FIT .. ' = f(' .. LONG:sub(3) .. ')' }
    )
    assert.equal(
      pretty(('local %s = f(%s)'):format(FIT, LONG:sub(2))),
      text { 'local ' .. FIT .. ' =', '  f(' .. LONG:sub(2) .. ')' }
    )
  end)

  it(
    'puts each call of a chain that does not fit on its own line',
    function()
      assert.equal(
        pretty(('local r = vim.system({ %s }, { %s }):wait()'):format(FIT, FIT .. 'yy')),
        text { 'local r = vim', '  .system({ ' .. FIT .. ' }, { ' .. FIT .. 'yy })', '  :wait()' }
      )
    end
  )

  it(
    'keeps at most one blank line, and none at the edges of a block',
    function()
      assert.equal(
        pretty '\n\ndo\n\na()\n\n\n\nb()\n\nend\n\n',
        text { 'do', '  a()', '', '  b()', 'end' }
      )
    end
  )

  it('keeps each comment beside the code it is written beside', function()
    local source = text {
      '-- above',
      'local t = { -- opened',
      '  a, -- first',
      '  -- between',
      '  b, -- last',
      '  -- inside',
      '}',
      'x = tonumber(y) --[[@as integer]]',
      '',
      '-- end of file',
    }
    assert.equal(pretty(source), source)
  end)

  it('keeps a comment between any two tokens', function()
    local source = table.concat({
      'local a, b = { 1; 2, k = v, [i] = 3, }, x and y or z;',
      'local function f(p, ...) return p.q[1], ... end',
      'if a then g { 1 } elseif b then h(1, function() end) else x = -y end',
      'for i = 1, 10, 2 do t.u = (a + b) * c break end',
      'repeat m:n(1, 2):o() until not a',
    }, '\n')
    for _, comment in ipairs { ' --[[ c ]] ', ' -- c\n', '\n-- c\n' } do
      local lexer, commented, count = Lexer.new(source), {}, 0
      while lexer:peek().kind ~= 'EOF' do
        commented[#commented + 1] = lexer:next().text
        -- Lua 5.1 allows no line break before the parenthesis of a call.
        local before_call = lexer:peek().kind == 'LParen' and comment:find '\n'
        commented[#commented + 1] = before_call and ' ' or comment
        count = count + (before_call and 0 or 1)
      end
      local input = table.concat(commented)
      local printed = pretty(input)
      assert.equal(#comments(printed), count, printed)
      local before, after = assert(loadstring(input, 'x')), assert(loadstring(printed, 'x'))
      assert.equal(string.dump(after, true), string.dump(before, true), printed)
    end
  end)

  it('drops semicolons, except one that separates a statement from a parenthesis', function()
    assert.equal(pretty 'a();b(); -- c', text { 'a()', 'b() -- c' })
    assert.equal(pretty 'a = b; -- c\n;(f)()', text { 'a = b; -- c', '(f)()' })
  end)

  it('sorts each run of top-level requires, and keeps the comment above it', function()
    assert.equal(
      pretty 'local b = require "b" -- b\nlocal a = require "a"\n\n-- note\nlocal d = require "d"\nlocal C = require "c"',
      text {
        "local a = require 'a'",
        "local b = require 'b' -- b",
        '',
        '-- note',
        "local C = require 'c'",
        "local d = require 'd'",
      }
    )
  end)

  it('leaves a statement alone after stylua: ignore', function()
    local source = text { '-- stylua: ignore', 'local t = { 1,2,', '   3 } -- c', 'local u = 1' }
    assert.equal(pretty(source), source)
  end)

  it('formats the LuaJIT extensions', function()
    local source = text {
      'const f = |a, b| -> a ?? b',
      'x += a?.b?.[1] ? -1 : - -2',
      'for _, v in pairs(t) do',
      '  if !v then continue end',
      '  a:m?.(v)',
      'end',
    }
    assert.equal(pretty(source), source)
  end)

  it('gives an empty file for an empty chunk, and keeps a shebang', function()
    assert.equal(pretty ' \n\n', '')
    assert.equal(pretty '#!/bin/lua\n\n\n\nx()', text { '#!/bin/lua', '', 'x()' })
  end)

  it('raises the position of a syntax error', function()
    local err = assert.raises(function() pretty 'a()\nlocal = 1' end)
    assert.matches(tostring(err), '^2:7: ')
  end)

  it(
    'keeps the program and every comment, whatever the layout (FUZZ_SEED=' .. SEED .. ')',
    function()
      math.randomseed(SEED)
      local sources = statements()
      local checked = 0
      for _ = 1, LAYOUTS do
        local source = scramble(assert(sources[math.random(#sources)]))
        local before = loadstring(source, 'x')
        if before and #parser.parse(source).errors == 0 then
          checked = checked + 1
          local ok, printed = pcall(pretty, source)
          assert.ok(ok, ('raised %s on:\n%s'):format(tostring(printed), source))
          --- @cast printed string
          local after = loadstring(printed, 'x')
          assert.ok(after, ('the output does not load:\n%s\n--- of:\n%s'):format(printed, source))
          assert.ok(
            string.dump(assert(after), true) == string.dump(before, true),
            ('another program:\n%s\n--- of:\n%s'):format(printed, source)
          )
          assert.deep_equal(comments(printed), comments(source), 'comments of:\n' .. source)
        end
      end
      assert.ok(checked > LAYOUTS / 2, 'most layouts are not valid Lua')
    end
  )
end)
