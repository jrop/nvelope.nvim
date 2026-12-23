local Test = require 'nvelope.vendor.test'
local globals = require 'nvelope.check.globals'
local parser = require 'nvelope.parser'
local describe, it = Test.describe, Test.it
local assert = Test.assert

--- Neovim adds these to Lua's own library.
local FROM_NEOVIM = { lpeg = true }

describe('the declarations of the standard library', function()
  it('have every global of the running LuaJIT, and every field of its libraries', function()
    local fresh = vim.system({
      vim.v.progpath,
      '--clean',
      '-l',
      '-',
    }, {
      stdin = [[
          for name, value in pairs(_G) do
            print(name)
            local is_library = type(value) == 'table' and package.loaded[name] == value
            if is_library and name ~= '_G' and name ~= 'vim' then
              for field in pairs(value) do print(name .. '.' .. field) end
            end
          end
        ]],
      text = true,
    }):wait()
    assert.equal(fresh.code, 0, fresh.stderr)
    local listed = (fresh.stdout or '') .. (fresh.stderr or '')
    local missing = {}
    for path in listed:gmatch '[^\r\n]+' do
      local is_ours = FROM_NEOVIM[path:match '^[^.]+']
      if not is_ours and not globals.std[path] then missing[#missing + 1] = path end
    end
    assert.contains(listed, 'string.format')
    assert.deep_equal(missing, {})
  end)

  it('have no function that only a later Lua has', function() assert.is_nil(globals.std.rawlen) end)
end)

describe('the globals that a source defines', function()
  --- @param source string
  --- @return string[] sorted
  local function defined(source)
    local chunk = parser.parse(source).ast
    local found = vim.tbl_keys(globals.definitions(chunk, parser.scope(chunk)))
    table.sort(found)
    return found
  end

  it('include one in a block, and each target of an assignment', function()
    local source = 'do\n  function vim.a() end\n  if x then vim.b, vim.c = 1, 2 end\nend'
    assert.deep_equal(defined(source), { 'vim.a', 'vim.b', 'vim.c' })
  end)

  it('leave out text, a variable of the same name, and what a function does later', function()
    assert.deep_equal(defined 'local s = [[\nfunction vim.a() end\nvim.b = 1\n]]', {})
    assert.deep_equal(defined 'local vim = {}\nvim.a = 1\nfunction vim.b() end', {})
    assert.deep_equal(defined 'local function f() vim.a = 1 end', {})
  end)

  it('are all among the names that the lexer notes', function()
    local source =
      'function vim.a.b() end vim.c , t[1].d, vim --[[x]] . e = f(vim.g, 1), vim.h == 2'
    local _, definable = parser.Lexer.new(source):outline()
    assert.deep_equal(
      definable,
      { ['vim.a.b'] = true, ['vim.c'] = true, ['vim.e'] = true, ['vim.g'] = true }
    )
  end)
end)
