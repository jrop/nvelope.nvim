--- @class (exact) nvl.types
local M = {}

--- The source of the types module that the calling build script writes: a
--- checker for each class that a check through that module names. A script
--- returns its result:
---
--- ```lua
--- -- lua/<name>/types.build.lua
--- return require('nvl.types').generate()
--- ```
--- @return string
--- @diagnostic disable-next-line: unused-function
function M.generate() error 'nvl.types.generate runs only inside nvl build' end

return M
