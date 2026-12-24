--- How Neovim uses a plugin where no type can say it: by the names of its files
--- and fields, and through code in strings.
local M = {}

--- Whether other plugins can vendor the project. A user installs a project with
--- a `plugin/` folder, so only one copy of it runs.
--- @param root string
--- @return boolean
function M.is_vendorable(root) return vim.fn.isdirectory(vim.fs.joinpath(root, 'plugin')) == 0 end

--- Whether `require` finds the file under a name without a dot.
--- @param rel string a path below the root of the project
--- @return boolean
function M.is_entry(rel)
  return (rel:match '^lua/[^/]+%.lua$' or rel:match '^lua/[^/]+/init%.lua$') ~= nil
end

--- Whether Neovim calls the field without a read in the project. An example is
--- the `check` of a `health.lua`, which `:checkhealth` calls.
--- @param path string
--- @param name string?
--- @return boolean
function M.is_called(path, name)
  local is_health = path:match '/health%.lua$' or path:match '/health/init%.lua$'
  return name == 'check' and is_health ~= nil
end

return M
