--- What the sources of Neovim do not say about its own library. A function
--- with only tags such as `@runs_code` here gets its type from Neovim, and does
--- not exist when Neovim does not have it.
--- @diagnostic disable: assign-type-mismatch, missing-return, unused-function, unused-local, explicit-any, bare-type -- no function here has a body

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
--- @diagnostic disable-next-line: duplicate-type
--- @field relative? ''|'cursor'|'editor'|'laststatus'|'mouse'|'tabline'|'win'
--- @class vim.api.keyset.win_config_ret
--- @diagnostic disable-next-line: duplicate-type
--- @field relative ''|'cursor'|'editor'|'laststatus'|'mouse'|'tabline'|'win'

package.loaded['luv'] = vim.uv

--- Each option has a global value, but Neovim names only those without a value of their own
--- for each buffer or window.
--- @class vim.go: vim.o

--- These have the names of the options. A read gives a `vim.Option`, but a write takes the value
--- of the option, or a table for an option that holds a list or a map.
--- @class vim.opt_writer
--- @operator newindex: { [K in keyof vim.o]: vim.o[K]|table }
--- @alias vim.opt_accessor { [K in keyof vim.o]: vim.Option } & vim.opt_writer
--- @type vim.opt_accessor
vim.opt = nil
--- @type vim.opt_accessor
vim.opt_local = nil
--- @type vim.opt_accessor
vim.opt_global = nil
--- @class vim.Option
--- @operator add: vim.Option
--- @operator sub: vim.Option
--- @operator pow: vim.Option

--- Neovim says `string` for the name and `any` for the value.
--- @generic K: keyof vim.o
--- @param name K
--- @param opts vim.api.keyset.option
--- @return vim.o[K]
function vim.api.nvim_get_option_value(name, opts) end
--- @generic K: keyof vim.o
--- @param name K
--- @param value vim.o[K]?
--- @param opts vim.api.keyset.option
function vim.api.nvim_set_option_value(name, value, opts) end

--- Neovim says `any`, but these return what the function returns.
--- @generic R
--- @param buf integer
--- @param fn fun(): R...
--- @return R...
function vim.api.nvim_buf_call(buf, fn) end
--- @generic R
--- @param win integer
--- @param fn fun(): R...
--- @return R...
function vim.api.nvim_win_call(win, fn) end

--- Neovim says `any`, but only the pattern says what a match gives.
--- @param pattern vim.lpeg.Pattern|string|integer|boolean|table|function
--- @param subject string
--- @param init? integer
--- @param ... unknown
--- @return unknown ...
function vim.lpeg.match(pattern, subject, init, ...) end
--- @class vim.lpeg.Pattern
--- @field match fun(self: vim.lpeg.Pattern, subject: string, init?: integer, ...: unknown): unknown...

--- @intrinsic validate
function vim.validate(...) end

--- Neovim makes each field optional, but a new window needs more, by its kind. A variable of the
--- type `vim.api.keyset.win_config` does not say its kind.
--- @alias vim.new_window vim.new_window.Float|vim.new_window.AtText|vim.new_window.External|vim.new_window.Split
--- @class vim.new_window.Float: vim.api.keyset.win_config
--- @field relative 'cursor'|'editor'|'laststatus'|'mouse'|'tabline'|'win'
--- @field width integer
--- @field height integer
--- @field row number
--- @field col number
--- @class vim.new_window.AtText: vim.api.keyset.win_config
--- @field relative 'win'
--- @field width integer
--- @field height integer
--- @field bufpos integer[]
--- @class vim.new_window.External: vim.api.keyset.win_config
--- @field external true
--- @field width integer
--- @field height integer
--- @class vim.new_window.Split: vim.api.keyset.win_config
--- @field relative? ''
--- @field external? false

--- @param buf integer
--- @param enter boolean
--- @param config vim.new_window
--- @return integer
--- @overload fun(buf: integer, enter: boolean, config: vim.api.keyset.win_config): integer
function vim.api.nvim_open_win(buf, enter, config) end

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
--- Neovim does not say that both lists hold the same.
--- @intrinsic append_all
--- @writes dst
--- @generic T, L
--- @param dst T[] & L
--- @param src T[]
--- @param start? integer
--- @param finish? integer
--- @return L
function vim.list_extend(dst, src, start, finish) end

--- Neovim leaves out that the list is empty for a mark that does not exist.
--- @param buf integer
--- @param ns_id integer
--- @param id integer
--- @param opts vim.api.keyset.get_extmark
--- @return [integer, integer, vim.api.keyset.extmark_details?]|[]
function vim.api.nvim_buf_get_extmark_by_id(buf, ns_id, id, opts) end

--- Neovim says `any`, but this returns its arguments.
--- @generic T
--- @param ... T...
--- @return T...
function vim.print(...) end

--- Neovim leaves out that this returns something.
--- @return boolean
function vim.in_fast_event() end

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

--- The help of Neovim says what these functions return, but their types say `any` or `table`.
--- @return { version: { major: integer, minor: integer, patch: integer, prerelease: boolean, api_level: integer, api_compatible: integer, api_prerelease: boolean }, functions: table<string, unknown>[], ui_events: table<string, unknown>[], ui_options: string[], types: table<string, { id: integer, prefix: string }>, error_types: table<string, { id: integer }> }
function vim.fn.api_info() end
--- @param blob any
--- @return integer[]
function vim.fn.blob2list(blob) end
--- @overload fun(list: integer[]): 0|-1
--- @param lnum integer|string
--- @param col? integer
--- @param off? integer
--- @return 0|-1
function vim.fn.cursor(lnum, col, off) end
--- @param buf integer|string
--- @param first integer|string
--- @param last? integer|string
--- @return 0|1
function vim.fn.deletebufline(buf, first, last) end
--- @param lnum integer|string
--- @param col integer
--- @return integer
function vim.fn.diff_hlID(lnum, col) end
--- @return table<string, string>
function vim.fn.environ() end
--- @return 0|1
function vim.fn.eventhandler() end
--- @param expr number
--- @return number
function vim.fn.exp(expr) end
--- @param string string
--- @param options? table
--- @return string
function vim.fn.expandcmd(string, options) end
--- @param expr number
--- @return integer
function vim.fn.float2nr(expr) end
--- @param expr number
--- @return number
function vim.fn.floor(expr) end
--- @param expr1 number
--- @param expr2 number
--- @return number
function vim.fn.fmod(expr1, expr2) end
--- @return [integer, integer, integer][]
function vim.fn.getcellwidths() end
--- @param buf? integer|string
--- @return [{ col: integer, coladd: integer, lnum: integer }[], integer]|[]
function vim.fn.getchangelist(buf) end
--- @param winid? integer
--- @return [integer, integer, integer, integer, integer]
function vim.fn.getcursorcharpos(winid) end
--- @param regname? string
--- @return { regcontents?: string[], regtype?: string, isunnamed?: boolean, points_to?: string }
function vim.fn.getreginfo(regname) end
--- @param tabnr? integer
--- @return { tabnr: integer, variables: table<string, unknown>, windows: integer[] }[]
function vim.fn.gettabinfo(tabnr) end
--- @param timeout? integer
--- @return [integer, integer]
function vim.fn.getwinpos(timeout) end
--- @param textlist string[]
--- @return integer
function vim.fn.inputlist(textlist) end
--- @return integer
function vim.fn.last_buffer_nr() end
--- @param name string
--- @param mode? string
--- @param abbr? boolean
--- @return string
function vim.fn.mapcheck(name, mode, abbr) end
--- @param id integer
--- @param win? integer
--- @return 0|-1
function vim.fn.matchdelete(id, win) end
--- @param expr? any
--- @return string
function vim.fn.mode(expr) end
--- @param buf integer|string
--- @return string
function vim.fn.prompt_getinput(buf) end
--- @param buf integer|string
--- @return string
function vim.fn.prompt_getprompt(buf) end
--- @return integer
function vim.fn.pumvisible() end
--- @param expr? number
--- @return integer
function vim.fn.rand(expr) end
--- @param expr integer
--- @param max? integer
--- @param stride? integer
--- @return integer[]
function vim.fn.range(expr, max, stride) end
--- @param fname string
--- @param offset? integer
--- @param size? integer
--- @return string
function vim.fn.readblob(fname, offset, size) end
--- @param directory string
--- @param expr? integer|string|fun(name: string): integer
--- @return string[]
function vim.fn.readdir(directory, expr) end
--- @return string
function vim.fn.reg_executing() end
--- @return string
function vim.fn.reg_recorded() end
--- @return string
function vim.fn.reg_recording() end
--- @param name string
--- @param global? boolean
--- @param thisblock? boolean
--- @return integer
function vim.fn.searchdecl(name, global, thisblock) end
--- @param pos integer
--- @return 0|1
function vim.fn.setcmdpos(pos) end
--- @overload fun(list: integer[]): 0|-1
--- @param lnum integer|string
--- @param col? integer
--- @param off? integer
--- @return 0|-1
function vim.fn.setcursorcharpos(lnum, col, off) end
--- @param fname string
--- @param mode string
--- @return integer
function vim.fn.setfperm(fname, mode) end
--- @param nr integer
--- @param list vim.quickfix.entry[]
--- @param action? string
--- @param what? vim.fn.setqflist.what
--- @return 0|-1
function vim.fn.setloclist(nr, list, action, what) end
--- @param list vim.fn.getmatches.ret.item[]
--- @param win? integer
--- @return 0|-1
function vim.fn.setmatches(list, win) end
--- @param expr string
--- @param list integer[]
--- @return 0|-1
function vim.fn.setpos(expr, list) end
--- @param regname string
--- @param value any
--- @param options? string
--- @return integer
function vim.fn.setreg(regname, value, options) end
--- @param nr integer
--- @param dict any
--- @param action? string
--- @return 0|-1
function vim.fn.settagstack(nr, dict, action) end
--- @param expr number
--- @return number
function vim.fn.sinh(expr) end
--- @param mode string
--- @param address string
--- @param opts? table
--- @return integer
function vim.fn.sockconnect(mode, address, opts) end
--- @param sentence? string
--- @return [string, string]
function vim.fn.spellbadword(sentence) end
--- @param expr number
--- @return number
function vim.fn.sqrt(expr) end
--- @param what? string
--- @return string
function vim.fn.state(what) end
--- @param opts table
--- @return integer
function vim.fn.stdioopen(opts) end
--- @param string string
--- @param quoted? boolean
--- @return number
function vim.fn.str2float(string, quoted) end
--- @param string string
--- @param utf8? boolean
--- @return integer[]
function vim.fn.str2list(string, utf8) end
--- @param string string
--- @param base? integer
--- @return integer
function vim.fn.str2nr(string, base) end
--- @param time number
--- @param callback string|fun(timer: integer)
--- @param options? table
--- @return integer
function vim.fn.timer_start(time, callback, options) end
--- @return integer
function vim.fn.wildmenumode() end
--- @param id integer
--- @param command string
--- @param silent? boolean
--- @return string
function vim.fn.win_execute(id, command, silent) end
--- @param expr integer
--- @return [integer, integer]
function vim.fn.win_id2tabwin(expr) end
--- @param nr integer
--- @param offset integer
--- @return 0|1
function vim.fn.win_move_separator(nr, offset) end
--- @param nr integer
--- @param offset integer
--- @return 0|1
function vim.fn.win_move_statusline(nr, offset) end
--- @param nr integer
--- @return [integer, integer]
function vim.fn.win_screenpos(nr) end
--- @param nr integer
--- @param target integer
--- @param options? table
--- @return integer
function vim.fn.win_splitmove(nr, target, options) end
--- @return table<string, integer>
function vim.fn.wordcount() end
--- @param data string[]
--- @param fname string
--- @param flags? string
--- @return 0|-1
function vim.fn.writefile(data, fname, flags) end
--- @param expr string
--- @param nosuf? boolean|0|1
--- @param list? false|0
--- @param alllinks? boolean|0|1
--- @return string
--- @overload fun(expr: string, nosuf: boolean|0|1, list: true|1, alllinks?: boolean|0|1): string[]
--- @overload fun(expr: string, nosuf: boolean, list: boolean, alllinks?: boolean): string|string[]
function vim.fn.glob(expr, nosuf, list, alllinks) end
--- @param path string
--- @param expr string
--- @param nosuf? boolean|0|1
--- @param list? false|0
--- @param allinks? boolean|0|1
--- @return string
--- @overload fun(path: string, expr: string, nosuf: boolean|0|1, list: true|1, allinks?: boolean|0|1): string[]
--- @overload fun(path: string, expr: string, nosuf: boolean, list: boolean, allinks?: boolean): string|string[]
function vim.fn.globpath(path, expr, nosuf, list, allinks) end
--- @generic T
--- @param list T[]
--- @param str string
--- @param dict? table
--- @return T[]
function vim.fn.matchfuzzy(list, str, dict) end
--- @generic T
--- @param list T[]
--- @param str string
--- @param dict? table
--- @return [T[], integer[][], integer[]]
function vim.fn.matchfuzzypos(list, str, dict) end
--- @param expr string
--- @param pat string
--- @param start? integer
--- @param count? integer
--- @return [string, integer, integer]
--- @overload fun(expr: string[], pat: string, start?: integer, count?: integer): [string, integer, integer, integer]
function vim.fn.matchstrpos(expr, pat, start, count) end
--- @param arg integer
--- @return integer[]|0
--- @overload fun(): integer[]
function vim.fn.tabpagebuflist(arg) end

--- Neovim says that `func` returns a `vim.async.Closable?`, but it ignores each result that
--- it cannot close. An example is `await(2, vim.uv.fs_stat, path)` in its documentation.
--- @class vim.async._core
local core = {}
--- @async
--- @generic T, R
--- @param func fun(callback: fun(...: R...)): any
--- @return R...
--- @overload async fun(argc: integer, func: (fun(...: T..., callback: fun(...: R...)): any), ...: T...): R...
--- @overload async fun(task: vim.async.Task<R>): R...
function core.await(func) end
--- @async
--- @generic T, R
--- @param func fun(callback: fun(...: R...)): any
--- @return_overload true, R...
--- @return_overload false, unknown
--- @overload async fun(argc: integer, func: (fun(...: T..., callback: fun(...: R...)): any), ...: T...): boolean, R...
--- @overload async fun(task: vim.async.Task<R>): boolean, R...
function core.pawait(func) end
--- @class vim.async
local async = {}
--- @generic T, R
--- @param argc integer
--- @param func fun(...: T..., callback: fun(...: R...)): any
--- @return async fun(...: T...): R...
function async.wrap(argc, func) end

--- The minor versions of Neovim, as `vim.fn.has` takes them, with some that do not exist yet.
--- Each `neovim-<version>.lua` says which of them that version has.
--- @alias vim.release
---| 'nvim-0.5'|'nvim-0.5.0'
---| 'nvim-0.6'|'nvim-0.6.0'
---| 'nvim-0.7'|'nvim-0.7.0'
---| 'nvim-0.8'|'nvim-0.8.0'
---| 'nvim-0.9'|'nvim-0.9.0'
---| 'nvim-0.10'|'nvim-0.10.0'
---| 'nvim-0.11'|'nvim-0.11.0'
---| 'nvim-0.12'|'nvim-0.12.0'
---| 'nvim-0.13'|'nvim-0.13.0'
---| 'nvim-0.14'|'nvim-0.14.0'
---| 'nvim-0.15'|'nvim-0.15.0'
---| 'nvim-0.16'|'nvim-0.16.0'
---| 'nvim-0.17'|'nvim-0.17.0'
---| 'nvim-0.18'|'nvim-0.18.0'
---| 'nvim-0.19'|'nvim-0.19.0'
---| 'nvim-0.20'|'nvim-0.20.0'
---| 'nvim-0.21'|'nvim-0.21.0'
---| 'nvim-0.22'|'nvim-0.22.0'
---| 'nvim-0.23'|'nvim-0.23.0'
---| 'nvim-0.24'|'nvim-0.24.0'
---| 'nvim-0.25'|'nvim-0.25.0'
---| 'nvim-0.26'|'nvim-0.26.0'
---| 'nvim-0.27'|'nvim-0.27.0'
---| 'nvim-0.28'|'nvim-0.28.0'
---| 'nvim-0.29'|'nvim-0.29.0'
---| 'nvim-0.30'|'nvim-0.30.0'
