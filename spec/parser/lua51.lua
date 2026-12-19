---@return string|false
local function find()
  for _, command in ipairs { 'lua5.1', 'lua' } do
    if vim.fn.executable(command) == 1 then
      local version = vim.system({ command, '-v' }):wait()
      if ((version.stdout or '') .. (version.stderr or '')):find('Lua 5.1', 1, true) then
        return command
      end
    end
  end
  return false
end

return find()
