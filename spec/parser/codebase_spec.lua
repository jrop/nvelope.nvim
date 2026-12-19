local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local M = require 'nvelope.parser'

local ROOT = vim.fn.fnamemodify(assert(debug.getinfo(1, 'S')).source:sub(2), ':p:h:h:h')

---The project's own Lua files. The vendored test library is upstream code, so
---the project's rules do not apply to it.
---@return string[]
local function project_files()
  ---@type string[]
  local files = {}
  for _, dir in ipairs { 'lua', 'scripts', 'spec' } do
    for name, type in vim.fs.dir(vim.fs.joinpath(ROOT, dir), { depth = 10 }) do
      if type == 'file' and name:match '%.lua$' and not name:find('vendor/', 1, true) then
        files[#files + 1] = vim.fs.joinpath(dir, name)
      end
    end
  end
  table.sort(files)
  return files
end

describe('codebase rules', function()
  -- The parser supports `goto` and labels, but the project's own code never
  -- uses them. Parsing the project with itself checks the rule on the real
  -- syntax tree, so strings and comments that mention `goto` cannot trip it.
  it('uses no goto statements or labels', function()
    local files = project_files()
    assert.ok(#files > 0)
    ---@type string[]
    local found = {}
    for _, path in ipairs(files) do
      local file = assert(io.open(vim.fs.joinpath(ROOT, path), 'r'))
      local result = M.parse(file:read '*a')
      file:close()
      assert.equal(#result.errors, 0, path)
      for _, diagnostic in ipairs(M.lint(result.ast, { no_goto = M.rules.no_goto() })) do
        found[#found + 1] = ('%s:%d %s'):format(path, diagnostic.node.line, diagnostic.message)
      end
    end
    assert.deep_equal(found, {})
  end)

  -- Printing reproduces a source only when the tree holds every token exactly
  -- once, so the project's own files double as a large round-trip corpus.
  it('prints every project file back unchanged', function()
    for _, path in ipairs(project_files()) do
      local file = assert(io.open(vim.fs.joinpath(ROOT, path), 'r'))
      local source = file:read '*a'
      file:close()
      assert.equal(M.stringify(M.parse(source).ast), source, path)
    end
  end)
end)
