--- What only Neovim 0.13 says about its own library.
--- @diagnostic disable: missing-return, unused-local -- no function here has a body

--- @param feature string
--- @return 0|1
--- @overload fun(feature: 'nvim-0.5'|'nvim-0.5.0'|'nvim-0.6'|'nvim-0.6.0'|'nvim-0.7'|'nvim-0.7.0'|'nvim-0.8'|'nvim-0.8.0'|'nvim-0.9'|'nvim-0.9.0'|'nvim-0.10'|'nvim-0.10.0'|'nvim-0.11'|'nvim-0.11.0'|'nvim-0.12'|'nvim-0.12.0'|'nvim-0.13'|'nvim-0.13.0'): 1
--- @overload fun(feature: vim.release): 0
function vim.fn.has(feature) end
