-- The checkers of the classes in lua/nvelope/dto.lua. The file is committed,
-- because `nvl build` itself reads the manifest through it.
local annotations = require 'nvelope.types.annotations'
local generate = require 'nvelope.types.generate'

local path = 'lua/nvelope/dto.lua'
local src = assert(io.open(path, 'rb')):read '*a'
local entries, problems = generate.source(annotations.scan { { path = path, src = src } })
local names = vim.tbl_keys(problems)
table.sort(names)
for _, name in ipairs(names) do
  error(problems[name], 0)
end

return table.concat({
  "local t = require 'nvelope.types.lib'",
  '',
  "return t.registry('nvelope.dto.checks', function(ref)",
  '  return ' .. entries,
  'end)',
  '',
}, '\n')
