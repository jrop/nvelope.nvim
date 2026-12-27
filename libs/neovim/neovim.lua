--- What the sources of Neovim do not say about its own library. A function
--- with only tags such as `@runs_code` here gets its type from Neovim, and does
--- not exist when Neovim does not have it.
--- @diagnostic disable: assign-type-mismatch, missing-return, unused-local, explicit-any -- no function here has a body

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
--- a variable too. Code cannot know what a user's configuration puts in it.
--- @class vim.var_accessor
--- @field [string] unknown

--- @class vim.g
--- @field colors_name? string
--- @field [string] unknown

--- @class vim.b
--- @field changedtick integer
--- @field [string] unknown
--- @field [integer] vim.b

--- @class vim.w
--- @field [string] unknown
--- @field [integer] vim.w

--- @class vim.t
--- @field [string] unknown
--- @field [integer] vim.t

--- Neovim does not say that `relative` is empty when the window does not float.
--- `nvim_win_get_config` returns the first class before 0.12, and the second one since.
--- @class vim.api.keyset.win_config
--- @field relative? ''|'cursor'|'editor'|'laststatus'|'mouse'|'tabline'|'win'
--- @class vim.api.keyset.win_config_ret
--- @field relative ''|'cursor'|'editor'|'laststatus'|'mouse'|'tabline'|'win'

package.loaded['luv'] = vim.uv

--- Each option has a global value, but Neovim names only those without a value of their own
--- for each buffer or window.
--- @class vim.go: vim.o

--- These have the names of the options. A read gives a `vim.Option`, but a write takes the value
--- of the option, and one type cannot say both.
--- @alias vim.opt_accessor { [K in keyof vim.o]: any }
--- @type vim.opt_accessor
vim.opt = nil
--- @type vim.opt_accessor
vim.opt_local = nil
--- @type vim.opt_accessor
vim.opt_global = nil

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
--- Neovim does not say that these need two tables.
--- @intrinsic deep_merge
--- @param behavior 'error'|'keep'|'force'|fun(key: any, previous: any, value: any): any
--- @generic T: table, U: table
--- @param first T
--- @param second U
--- @return T|U
--- @overload fun(behavior: 'error'|'keep'|'force'|fun(key: any, previous: any, value: any): any, first: table, second: table, third: table, ...: table): table
function vim.tbl_deep_extend(behavior, first, second) end
--- @intrinsic merge
--- @param behavior 'error'|'keep'|'force'|fun(key: any, previous: any, value: any): any
--- @param first table
--- @param second table
--- @param ... table
--- @return table
function vim.tbl_extend(behavior, first, second, ...) end
--- Neovim says `any`, but the keys say which field it is.
--- @generic T: table, K
--- @param o T
--- @param key K
--- @return T[K]?
--- @overload fun<T: table, K, L>(o: T, first: K, second: L): T[K][L]?
--- @overload fun<T: table, K, L, M>(o: T, first: K, second: L, third: M): T[K][L][M]?
--- @overload fun<T: table, K, L, M, N>(o: T, first: K, second: L, third: M, fourth: N): T[K][L][M][N]?
--- @overload fun(o: table, ...: any): unknown
function vim.tbl_get(o, key) end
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
