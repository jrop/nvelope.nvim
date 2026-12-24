--- What the sources of Neovim do not say about its own library. A function
--- with only tags such as `@runs_code` here gets its type from Neovim, and does
--- not exist when Neovim does not have it.
return [==[
--- Neovim says `any`, but nothing is known about a decoded value until code tests it.
--- @param str string
--- @param opts? { luanil?: { object?: boolean, array?: boolean }, skip_whitespace?: boolean }
--- @return unknown
function vim.json.decode(str, opts) end

--- Neovim does not say that the keys and values are those of the argument.
--- @generic K, V
--- @param map table<K, V>
--- @return fun(map: table<K, V>, key?: K): K, V
--- @return table<K, V>
function vim.spairs(map) end

--- Neovim's own files say the types of some variables, and any other name can be
--- a variable too.
--- @class vim.g
--- @field [any] any

--- @class vim.b
--- @field [any] any

--- @class vim.w
--- @field [any] any

--- @class vim.t
--- @field [any] any

package.loaded['luv'] = vim.uv

--- Vim script can call each function of `vim.api` too. A project declares the
--- functions that Vim script or a plugin defines, as fields of this class.
--- @class vim.fn: vim.api

--- @class vim.cmd
--- @field [string] fun(...: string|number|table)
--- @overload fun(command: string|vim.api.keyset.cmd)
--- @type vim.cmd
vim.cmd = nil
--- @runs_code
function vim.cmd(...) end

--- @intrinsic deep_copy
function vim.deepcopy(...) end
--- @intrinsic deep_copy
function vim.fn.deepcopy(...) end
--- @intrinsic shallow_copy
function vim.fn.copy(...) end
--- @intrinsic shallow_copy
function vim.tbl_deep_extend(...) end
--- @intrinsic shallow_copy
function vim.tbl_extend(...) end
--- @intrinsic is_empty
function vim.tbl_isempty(...) end
--- @intrinsic append_all
--- @writes dst
function vim.list_extend(dst, ...) end

--- @shares_name name
function vim.api.nvim_create_augroup(name, ...) end
--- @shares_name name
function vim.api.nvim_create_namespace(name) end

--- @runs_code
function vim.SystemObj.wait(...) end
--- @runs_code
function vim.api.nvim_cmd(cmd, opts) end
--- @runs_code
function vim.api.nvim_command(command) end
--- @runs_code
function vim.api.nvim_exec2(src, opts) end
--- @runs_code
function vim.api.nvim_exec_autocmds(event, opts) end
--- @runs_code
function vim.api.nvim_feedkeys(keys, mode, escape_ks) end
--- @runs_code
function vim.api.nvim_input(keys) end
--- @runs_code
function vim.fn.confirm(...) end
--- @runs_code
function vim.fn.execute(command, silent) end
--- @runs_code
function vim.fn.feedkeys(string, mode) end
--- @runs_code
function vim.fn.getchar(...) end
--- @runs_code
function vim.fn.getcharstr(...) end
--- @runs_code
function vim.fn.input(...) end
--- @runs_code
function vim.fn.jobwait(jobs, timeout) end
--- @runs_code
function vim.fn.wait(timeout, condition, interval) end
--- @runs_code
function vim.lsp.buf_request_sync(...) end
--- @runs_code
function vim.uv.run(mode) end
--- @runs_code
function vim.wait(...) end
]==]
