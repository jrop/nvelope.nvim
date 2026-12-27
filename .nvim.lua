-- In this folder, Neovim checks Lua with the `nvl lsp` of the checkout,
-- which `cargo build --release` makes.
-- `vim.o.exrc` makes Neovim read this file, and `:trust` allows it.

-- A config may enable these servers after it reads this file, so
-- `vim.lsp.enable(name, false)` would come too early.
for _, name in ipairs { 'emmylua_ls', 'lua_ls' } do
  vim.lsp.config(name, { filetypes = {} })
end

local root = vim.fs.dirname(vim.fs.normalize(assert(debug.getinfo(1, 'S')).source:sub(2)))

vim.lsp.config('nvl', {
  cmd = { root .. '/target/release/nvl', 'lsp' },
  filetypes = { 'lua' },
  root_dir = root,
})
vim.lsp.enable 'nvl'
