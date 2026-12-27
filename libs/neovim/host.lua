--- What `nvl test` does for each case in Neovim.
local drain = require('nvl.test.neovim').drain

--- @type nvl.test.Host
return {
  clock = function() return vim.uv.hrtime() / 1e9 end,

  cwd = function() return vim.uv.cwd() end,

  before_case = function() vim.v.errmsg = '' end,

  -- Neovim reports an error in an autocmd or a scheduled callback as a message, so the case
  -- does not see it. A pcall() that fails leaves `v:errmsg` alone.
  after_case = function()
    drain()
    if vim.v.errmsg == '' then return nil end
    return 'Neovim reported an error the case did not raise:\n' .. vim.v.errmsg
  end,
}
