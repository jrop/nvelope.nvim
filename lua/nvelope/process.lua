--- Child processes that take over nvl's own stdin, stdout, and stderr.
local M = {}

--- @param cmd string
--- @param argv string[]
--- @param environment table<string, string> the whole environment
--- @return integer status as a shell reports it: 128 more than the signal that ended `cmd`
function M.run(cmd, argv, environment)
  local env = {}
  for name, value in pairs(environment) do
    env[#env + 1] = name .. '=' .. value
  end
  io.stdout:flush()
  local status
  --- @param code integer
  --- @param signal integer
  local function on_exit(code, signal) status = signal ~= 0 and 128 + signal or code end
  --- @type { close: fun(self: table) }?, integer|string
  local handle, err = vim.uv.spawn(cmd, { args = argv, stdio = { 0, 1, 2 }, env = env }, on_exit)
  if not handle then error(('nvl: cannot run %s: %s'):format(cmd, err), 0) end
  vim.wait(2 ^ 31 - 1, function() return status ~= nil end, 10)
  handle:close()
  return status --[[@as integer]]
end

return M
