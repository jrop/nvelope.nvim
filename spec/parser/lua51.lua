local command = vim.fn.executable 'lua5.1' == 1 and 'lua5.1' or 'lua'
local version = vim.system({ command, '-v' }):wait()
assert(
  ((version.stdout or '') .. (version.stderr or '')):find('Lua 5.1', 1, true),
  command .. ' is not Lua 5.1: run `mise install`'
)
return command
