-- In this folder, Neovim checks Lua with the `nvl lsp` of the checkout: the newest
-- of its release and debug builds.
-- `vim.o.exrc` makes Neovim read this file, and `:trust` allows it.

-- A config may enable these servers after it reads this file, so
-- `vim.lsp.enable(name, false)` would come too early.
for _, name in ipairs { 'emmylua_ls', 'lua_ls' } do
  vim.lsp.config(name, { filetypes = {} })
end

local root = vim.fs.dirname(vim.fs.normalize(assert(debug.getinfo(1, 'S')).source:sub(2)))

local nvl, newest = root .. '/target/release/nvl', 0
for _, profile in ipairs { 'release', 'debug' } do
  local path = root .. '/target/' .. profile .. '/nvl'
  local stat = vim.uv.fs_stat(path)
  if stat and stat.mtime.sec > newest then
    nvl, newest = path, stat.mtime.sec
  end
end

vim.lsp.config('nvl', {
  cmd = { nvl, 'lsp' },
  filetypes = { 'lua' },
  root_dir = root,
})
vim.lsp.enable 'nvl'
