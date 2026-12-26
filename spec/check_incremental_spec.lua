local Test = require 'nvelope.vendor.test'
local check = require 'nvelope.check'
local files = require 'nvelope.files'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

after_each(h.remove_created)

--- @param findings nvelope.Finding[]
--- @return string[]
local function brief(findings)
  return vim.tbl_map(
    function(finding) return ('%s:%d %s'):format(finding.path, finding.line, finding.code) end,
    findings
  )
end

--- Checks a project, then changes it step by step, and checks it again after each
--- step with what it knows from before. Each time, a new check has to agree.
--- @param project table<string, string>
--- @param steps { [1]: table<string, string|false>, [2]: string[] }[] the files that change, `false` for one that goes away, and the findings after that
local function expect_steps(project, steps)
  local root = h.fixture(project)
  local program = check.open(root)
  check.recheck(program)
  for i, step in ipairs(steps) do
    for path, text in pairs(step[1]) do
      local full = root .. '/' .. path
      if text then
        vim.fn.mkdir(vim.fs.dirname(full), 'p')
        files.write(full, text)
      else
        assert.equal(vim.fn.delete(full), 0)
      end
    end
    program:hold {}
    local found = brief((check.recheck(program)))
    assert.deep_equal(brief((check.check(root))), step[2], 'a new check, step ' .. i)
    assert.deep_equal(found, step[2], 'step ' .. i)
  end
end

local UTIL = [[
local M = {}
--- @param text string
--- @return integer
function M.size(text) return #text end
return M
]]
local MAIN = "local util = require 'demo.util'\nreturn util.size('a') + 1\n"

describe('check: after an edit', function()
  it('checks the files that use what changed', function()
    expect_steps({ ['lua/demo/init.lua'] = MAIN, ['lua/demo/util.lua'] = UTIL }, {
      {
        { ['lua/demo/util.lua'] = (UTIL:gsub('text string', 'text integer[]')) },
        { 'lua/demo/init.lua:2 param-type-mismatch' },
      },
      { { ['lua/demo/util.lua'] = UTIL }, {} },
      {
        { ['lua/demo/util.lua'] = (UTIL:gsub('M%.size', 'M.length')) },
        { 'lua/demo/init.lua:2 undefined-field', 'lua/demo/util.lua:4 unused-function' },
      },
    })
  end)

  it('notices a file that comes or goes', function()
    expect_steps({ ['lua/demo/init.lua'] = MAIN }, {
      { { ['lua/demo/util.lua'] = UTIL }, {} },
      { { ['lua/demo/util.lua'] = false }, { 'lua/demo/init.lua:1 unresolved-require' } },
      { { ['lua/demo/util/init.lua'] = UTIL }, {} },
    })
  end)

  it('follows a class to another file', function()
    local class = '--- @class demo.Box\n--- @field name string\n'
    local use = '--- @param box demo.Box\nreturn function(box) return box.name:upper() end\n'
    expect_steps({ ['lua/demo/init.lua'] = use, ['lua/demo/a.lua'] = class .. 'return {}\n' }, {
      {
        { ['lua/demo/a.lua'] = 'return {}\n' },
        { 'lua/demo/init.lua:1 undefined-type' },
      },
      { { ['lua/demo/b.lua'] = class .. 'return {}\n' }, {} },
      {
        { ['lua/demo/b.lua'] = (class:gsub('string', 'string?')) .. 'return {}\n' },
        { 'lua/demo/init.lua:2 need-check-nil' },
      },
    })
  end)

  it('drops a field that the code of a class no longer gives it', function()
    local class = '--- @class demo.Box\nlocal Box = {}\nBox.__index = Box\nBox.size = 1\n'
      .. 'function Box.new() return setmetatable({}, Box) end\nreturn Box\n'
    local use = "local Box = require 'demo.box'\nreturn Box.new().size + 1\n"
    expect_steps({ ['lua/demo/init.lua'] = use, ['lua/demo/box.lua'] = class }, {
      {
        { ['lua/demo/box.lua'] = (class:gsub('Box%.size = 1\n', '')) },
        { 'lua/demo/init.lua:2 undefined-field' },
      },
      { { ['lua/demo/box.lua'] = class }, {} },
    })
  end)

  it('checks files that require each other', function()
    local a = 'local M = {}\nfunction M.one() return 1 end\n'
      .. "function M.two() return require('demo.b').two() + 1 end\nreturn M\n"
    local b = "local M = {}\nfunction M.two() return require('demo.a').one() + 1 end\nreturn M\n"
    local entry = "local a = require 'demo.a'\nreturn a.two() + 1\n"
    expect_steps(
      { ['lua/demo/init.lua'] = entry, ['lua/demo/a.lua'] = a, ['lua/demo/b.lua'] = b },
      {
        {
          { ['lua/demo/a.lua'] = (a:gsub('return 1 end', "return 'x' end")) },
          { 'lua/demo/b.lua:2 operand-type-mismatch' },
        },
        { { ['lua/demo/a.lua'] = a }, {} },
        {
          { ['lua/demo/b.lua'] = (b:gsub('%.one%(%) %+ 1', '.one() == 1')) },
          { 'lua/demo/a.lua:3 operand-type-mismatch' },
        },
      }
    )
  end)

  it('keeps a table as its own file makes it', function()
    local config = 'return { size = 1 }\n'
    local writes =
      "local config = require 'demo.config'\nconfig.extra = 1\nreturn config.extra + 1\n"
    local reads = "local config = require 'demo.config'\nreturn config.extra\n"
    expect_steps({
      ['lua/demo/init.lua'] = "return { require 'demo.m', require 'demo.a', require 'demo.z' }\n",
      ['lua/demo/config.lua'] = config,
      ['lua/demo/a.lua'] = reads,
      ['lua/demo/m.lua'] = 'return 1\n',
      ['lua/demo/z.lua'] = reads,
    }, {
      {
        { ['lua/demo/m.lua'] = writes },
        { 'lua/demo/a.lua:2 undefined-field', 'lua/demo/z.lua:2 undefined-field' },
      },
      { { ['lua/demo/config.lua'] = 'return { size = 1, extra = 2 }\n' }, {} },
      {
        { ['lua/demo/config.lua'] = config, ['lua/demo/m.lua'] = 'return 1\n' },
        { 'lua/demo/a.lua:2 undefined-field', 'lua/demo/z.lua:2 undefined-field' },
      },
    })
  end)

  it('says again which comments hide nothing', function()
    local hides =
      "--- @diagnostic disable-next-line: undefined-field\nreturn (require 'demo.util').nope\n"
    expect_steps({ ['lua/demo/init.lua'] = hides, ['lua/demo/util.lua'] = 'return { a = 1 }\n' }, {
      {
        { ['lua/demo/util.lua'] = 'return { a = 1, nope = 2 }\n' },
        { 'lua/demo/init.lua:1 unused-disable' },
      },
      { { ['lua/demo/util.lua'] = 'return { a = 1 }\n' }, {} },
    })
  end)
end)
