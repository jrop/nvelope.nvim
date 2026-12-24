local Test = require 'nvelope.vendor.test'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

after_each(h.remove_created)

--- Runs `nvl check --fix` on a project that has only `source`.
--- @param source string
--- @return string fixed what the file holds after the run
--- @return string stdout
--- @return integer code
local function fix(source)
  local project = h.fixture { ['lua/myplug/init.lua'] = source }
  local proc = h.cli { '-C', project, 'check', '--fix' }
  return h.slurp(project .. '/lua/myplug/init.lua'), proc.stdout or '', proc.code
end

describe('check --fix', function()
  it('removes a cast to the type that the value has', function()
    local fixed, stdout, code = fix [==[
--- @param name string
return function(name)
  local key = name --[[@as string]]
  return key .. (name --[[@as string]]) -- a comment that stays
end
]==]
    assert.equal(
      fixed,
      [[
--- @param name string
return function(name)
  local key = name
  return key .. (name) -- a comment that stays
end
]]
    )
    assert.equal(stdout, 'fixed 2 findings\n0 errors, 0 warnings in 1 file\n')
    assert.equal(code, 0)
  end)

  it('drops an else after branches that all return', function()
    assert.equal(
      (fix [[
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
]]),
      [[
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
]]
    )
  end)

  it('leaves an else alone when its locals could reach the code below it', function()
    local source = [[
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
]]
    local fixed, stdout, code = fix(source)
    assert.equal(fixed, source)
    assert.contains(stdout, 'else-after-return')
    assert.equal(code, 0)
  end)

  it('leaves an else alone when an until condition could read its locals', function()
    local source = [[
local done = true
repeat
  if not done then
    return
  else
    local done = false
    print(done)
  end
until done
]]
    assert.equal((fix(source)), source)
  end)

  it('keeps the comments of a condition', function() assert.equal((fix [[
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
]]):gsub('%s+', ' '), '--- @param a unknown --- @param b unknown return function(a, b) if not a -- the first or not b' .. ' -- the second then return end -- both print(a) print(b) -- done end ') end)

  it('fixes what an earlier fix uncovers, and lists what is left', function()
    local fixed, stdout, code = fix [[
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
]]
    assert.equal(
      fixed,
      [[
--- @param a unknown
--- @param b unknown
return function(a, b)
  if not a then return end
  print(a)
  if not b then return end
  print(b)
  undefined_thing()
end
]]
    )
    assert.equal(
      stdout,
      'fixed 2 findings\n'
        .. "lua/myplug/init.lua:8:3: error: undefined-global: 'undefined_thing' is not a known global\n"
        .. '1 error, 0 warnings in 1 file\n'
    )
    assert.equal(code, 1)
  end)

  it('leaves findings that a comment turns off, and does not touch a file without a fix', function()
    local source = [==[
--- @param name string
return function(name)
      --- @diagnostic disable-next-line: redundant-cast
      return name --[[@as string]]
end
]==]
    local fixed, stdout = fix(source)
    assert.equal(fixed, source)
    assert.equal(stdout, '0 errors, 0 warnings in 1 file\n')
  end)

  it('does not edit what a build script writes', function()
    local output = [==[
--- @param name string
return function(name) return name --[[@as string]] end
]==]
    local project = h.fixture {
      ['lua/myplug/made.build.lua'] = 'return "return 1"\n',
      ['lua/myplug/made.lua'] = output,
    }
    local proc = h.cli { '-C', project, 'check', '--fix' }
    assert.equal(h.slurp(project .. '/lua/myplug/made.lua'), output)
    assert.contains(proc.stdout or '', 'redundant-cast')
  end)
end)
