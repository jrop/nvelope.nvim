--- The annotations of LuaJIT's own library, which Neovim does not ship.
--- @diagnostic disable: assign-type-mismatch, missing-return, unused-local, unused-function, explicit-any, bare-type -- no function here has a body

--- @class file*
local file = {}
function file:close() end
function file:flush() end
--- @param ... string|number
--- @return fun(): string?
function file:lines(...) end
--- @param format? string|number
--- @return string?
--- @overload fun(self: file*, format: '*n'): number?
--- @overload fun(self: file*, format: '*a'|'a'): string
function file:read(format) end
--- @param whence? 'set'|'cur'|'end'
--- @param offset? integer
--- @return integer? position
--- @return string? err
--- @return integer? code
--- @return_overload integer
--- @return_overload nil, string, integer
function file:seek(whence, offset) end
--- @param mode 'no'|'full'|'line'
--- @param size? integer
function file:setvbuf(mode, size) end
--- @param ... string|number
--- @return file*? file
--- @return string? err
--- @return integer? code
--- @return_overload file*
--- @return_overload nil, string, integer
function file:write(...) end

--- @class debuglib.DebugInfo
--- @field name? string
--- @field namewhat string
--- @field source string
--- @field short_src string
--- @field linedefined integer
--- @field lastlinedefined integer
--- @field what string
--- @field currentline integer
--- @field nups integer
--- @field func function
--- @field activelines table<integer, boolean>

--- @class string.buffer
local buffer = {}
--- @param ... string|number
--- @return string.buffer
function buffer:put(...) end
--- @param format string
--- @param ... any
--- @return string.buffer
function buffer:putf(format, ...) end
--- @param size? integer
--- @return string
function buffer:get(size) end
--- @return string
function buffer:tostring() end
--- @return string.buffer
function buffer:reset() end

--- @alias file file*
--- @alias type 'nil'|'number'|'string'|'boolean'|'table'|'function'|'thread'|'userdata'|'cdata'
--- @alias Trace any
--- @alias ffi.VLA* any
--- @alias ffi.VLS* any
--- @alias ffi.cb* any
--- @alias ffi.cdata* any
--- @alias ffi.cdecl* any
--- @alias ffi.ct* any
--- @alias ffi.ctype* any
--- @alias ffi.namespace* any

--- @type table<integer, string>
arg = {}
--- @type string
_VERSION = ''
--- @class _G
--- @field [string] unknown
_G = {}
--- @intrinsic assert
--- @generic T
--- @param value T
--- @param message? any
--- @param ... any
--- @return T
function assert(value, message, ...) end
--- @param option? string
--- @param value? number
--- @return any
function collectgarbage(option, value) end
--- @intrinsic dofile
--- @runs_code
--- @param path? string
--- @return any ...
function dofile(path) end
--- @param message any
--- @param level? integer
--- @return never
function error(message, level) end
--- @param target? function|integer
--- @return table
function getfenv(target) end
--- @intrinsic getmetatable
--- @param value string
--- @return table
--- @overload fun(value: any): table?
function getmetatable(value) end
--- @intrinsic ipairs
--- @generic T
--- @param list T[]
--- @return fun(list: T[], i?: integer): integer, T
--- @return T[]
--- @return integer
function ipairs(list) end
--- @param chunk string|fun(): string?
--- @param name? string
--- @param mode? string
--- @param env? table
--- @return function? chunk
--- @return string? err
--- @return_overload function
--- @return_overload nil, string
function load(chunk, name, mode, env) end
--- @param path? string
--- @param mode? string
--- @param env? table
--- @return function? chunk
--- @return string? err
--- @return_overload function
--- @return_overload nil, string
function loadfile(path, mode, env) end
--- @param source string
--- @param name? string
--- @return function? chunk
--- @return string? err
--- @return_overload function
--- @return_overload nil, string
function loadstring(source, name) end
--- @intrinsic next
--- @generic K, V
--- @param map table<K, V>
--- @param key? any
--- @return K?
--- @return V?
function next(map, key) end
--- @intrinsic pairs
--- @generic K, V
--- @param map table<K, V>
--- @return fun(map: table<K, V>, key?: K): K, V
--- @return table<K, V>
--- @return nil
function pairs(map) end
--- @intrinsic pcall
--- @generic R...
--- @param fn fun(...: any): R...
--- @param ... any
--- @return boolean
--- @return R...
function pcall(fn, ...) end
--- @param ... any
function print(...) end
--- @param a any
--- @param b any
--- @return boolean
function rawequal(a, b) end
--- @generic T: table, K
--- @param value T
--- @param key K
--- @return T[K]?
function rawget(value, key) end
--- @intrinsic rawset
--- @writes value
--- @generic T: table, K
--- @param value T
--- @param key K
--- @param item T[K]?
--- @return T
function rawset(value, key, item) end
--- @intrinsic require
--- @param name string
--- @return any
function require(name) end
--- @intrinsic select
--- @param first integer|'#'
--- @param ... any
--- @return any ...
function select(first, ...) end
--- @param target function|integer
--- @param env table
--- @return function
function setfenv(target, env) end
--- @intrinsic setmetatable
--- @generic T: table
--- @param value T
--- @param meta table?
--- @return T
function setmetatable(value, meta) end
--- @overload fun(value: any, base: integer): integer?
--- @param value any
--- @return number?
function tonumber(value) end
--- @param value any
--- @return string
function tostring(value) end
--- @intrinsic type
--- @param value any
--- @return 'nil'|'number'|'string'|'boolean'|'table'|'function'|'thread'|'userdata'|'cdata'|'proto'
function type(value) end
--- @intrinsic unpack
--- @generic T
--- @param list T[]
--- @param from? integer
--- @param to? integer
--- @return T ...
function unpack(list, from, to) end
--- @intrinsic xpcall
--- @generic R...
--- @param fn fun(...: any): R...
--- @param handler fun(err: any): any
--- @param ... any
--- @return boolean
--- @return R...
function xpcall(fn, handler, ...) end
--- @return integer kibibytes
function gcinfo() end
--- @param name string
--- @param ... fun(module: table)
function module(name, ...) end
--- @param meta? boolean|userdata
--- @return userdata
function newproxy(meta) end

string = {}
--- @overload fun(s: string|number, from: integer, to: integer): integer?...
--- @param s string|number
--- @param from? integer
--- @return integer?
function string.byte(s, from) end
--- @param ... integer
--- @return string
function string.char(...) end
--- @intrinsic string.dump
--- @param fn function
--- @param strip? boolean|string
--- @return string
function string.dump(fn, strip) end
--- @intrinsic string.find
--- @param s string|number
--- @param pattern string|number
--- @param from? integer
--- @param plain? boolean
--- @return integer? start
--- @return integer? stop
--- @return any ...
--- @return_overload integer, integer, any...
--- @return_overload nil, nil
function string.find(s, pattern, from, plain) end
--- @intrinsic string.format
--- @param format string|number
--- @param ... any
--- @return string
function string.format(format, ...) end
--- @intrinsic string.gmatch
--- @param s string|number
--- @param pattern string|number
--- @return fun(): string, string...
function string.gmatch(s, pattern) end
--- @param s string|number
--- @param pattern string|number
--- @param replacement string|number|table|fun(capture: string, ...: string): string|number|false|nil
--- @param limit? integer
--- @return string
--- @return integer count
function string.gsub(s, pattern, replacement, limit) end
--- @param s string|number
--- @return integer
function string.len(s) end
--- @param s string|number
--- @return string
function string.lower(s) end
--- @intrinsic string.match
--- @param s string|number
--- @param pattern string|number
--- @param from? integer
--- @return string? ...
function string.match(s, pattern, from) end
--- @param s string|number
--- @param count integer
--- @param separator? string
--- @return string
function string.rep(s, count, separator) end
--- @param s string|number
--- @return string
function string.reverse(s) end
--- @param s string|number
--- @param from integer
--- @param to? integer
--- @return string
function string.sub(s, from, to) end
--- @param s string|number
--- @return string
function string.upper(s) end

table = {}
--- @param narray? integer
--- @param nhash? integer
--- @return table
table.new = function(narray, nhash) end
--- @writes value
--- @param value table
table.clear = function(value) end
--- @param map table
--- @param fn fun(key: any, value: any): any
--- @return any
function table.foreach(map, fn) end
--- @param list any[]
--- @param fn fun(index: integer, value: any): any
--- @return any
function table.foreachi(list, fn) end
--- @param list any[]
--- @return integer
function table.getn(list) end
--- @writes target or list
--- @generic T
--- @param list Readonly<T[]>
--- @param from integer
--- @param to integer
--- @param at integer
--- @param target T[]
--- @return T[]
--- @overload fun<T>(list: T[], from: integer, to: integer, at: integer): T[]
function table.move(list, from, to, at, target) end
--- @param list (string|number)[]
--- @param separator? string|number
--- @param from? integer
--- @param to? integer
--- @return string
function table.concat(list, separator, from, to) end
--- @intrinsic append
--- @writes list
--- @generic T
--- @param list T[]
--- @param position integer
--- @param value T
--- @overload fun<T>(list: T[], value: T)
function table.insert(list, position, value) end
--- @param list table
--- @return integer
function table.maxn(list) end
--- @writes list
--- @generic T
--- @param list T[]
--- @param position? integer
--- @return T?
function table.remove(list, position) end
--- @intrinsic sort
--- @writes list
--- @generic T
--- @param list T[]
--- @param before? fun(a: T, b: T): boolean
function table.sort(list, before) end

io = {}
--- @type file*
io.stdin = nil
function io.flush() end
--- @type file*
io.stdout = nil
--- @type file*
io.stderr = nil
--- @param file? file*
function io.close(file) end
--- @param path? string|file*
--- @return file*
function io.input(path) end
--- @param path? string
--- @param ... string|number
--- @return fun(): string?
function io.lines(path, ...) end
--- @param path string
--- @param mode? string
--- @return file*? file
--- @return string? err
--- @return integer? code
--- @return_overload file*
--- @return_overload nil, string, integer
function io.open(path, mode) end
--- @param path? string|file*
--- @return file*
function io.output(path) end
--- @param command string
--- @param mode? string
--- @return file*? file
--- @return string? err
--- @return_overload file*
--- @return_overload nil, string
function io.popen(command, mode) end
--- @param format? string|number
--- @return string?
--- @overload fun(format: '*n'): number?
--- @overload fun(format: '*a'): string
function io.read(format) end
--- @return file*
function io.tmpfile() end
--- @param value any
--- @return 'file'|'closed file'|nil
function io.type(value) end
--- @param ... string|number
--- @return file*
function io.write(...) end

os = {}
--- @return number
function os.clock() end
--- @param format? string
--- @param time? number
--- @return string
--- @overload fun(format: '*t'|'!*t', time?: number): { year: integer, month: integer, day: integer, hour: integer, min: integer, sec: integer, wday: integer, yday: integer, isdst: boolean }
function os.date(format, time) end
--- @param a number
--- @param b number
--- @return number
function os.difftime(a, b) end
--- @param command? string
--- @return integer
function os.execute(command) end
--- @param code? integer|boolean
--- @param close? boolean
--- @return never
function os.exit(code, close) end
--- @param name string
--- @return string?
function os.getenv(name) end
--- @param path string
--- @return boolean? ok
--- @return string? err
--- @return integer? code
--- @return_overload true
--- @return_overload nil, string, integer
function os.remove(path) end
--- @param from string
--- @param to string
--- @return boolean? ok
--- @return string? err
--- @return integer? code
--- @return_overload true
--- @return_overload nil, string, integer
function os.rename(from, to) end
--- @param locale? string
--- @param category? string
--- @return string?
function os.setlocale(locale, category) end
--- @param at? { year: integer|string, month: integer|string, day: integer|string, hour?: integer|string, min?: integer|string, sec?: integer|string, isdst?: boolean }
--- @return integer
function os.time(at) end
--- @return string
function os.tmpname() end

math = {}
--- @type number
math.huge = 0
--- @type number
math.pi = 0
--- @generic N: number
--- @param x N
--- @return N
function math.abs(x) end
--- @param x number
--- @return number
function math.acos(x) end
--- @param x number
--- @return number
function math.asin(x) end
--- @param x number
--- @return number
function math.atan(x) end
--- @param y number
--- @param x number
--- @return number
function math.atan2(y, x) end
--- @param x number
--- @return integer
function math.ceil(x) end
--- @param x number
--- @return number
function math.cos(x) end
--- @param x number
--- @return number
function math.deg(x) end
--- @param x number
--- @return number
function math.exp(x) end
--- @param x number
--- @return integer
function math.floor(x) end
--- @param x number
--- @param y number
--- @return number
function math.fmod(x, y) end
--- @param x number
--- @return number, integer
function math.frexp(x) end
--- @param x number
--- @param exponent integer
--- @return number
function math.ldexp(x, exponent) end
--- @param x number
--- @param base? number
--- @return number
function math.log(x, base) end
--- @param x number
--- @return number
function math.log10(x) end
--- @generic N: number
--- @param x N
--- @param ... N
--- @return N
function math.max(x, ...) end
--- @generic N: number
--- @param x N
--- @param ... N
--- @return N
function math.min(x, ...) end
--- @param x number
--- @return number, number
function math.modf(x) end
--- @param x number
--- @param y number
--- @return number
function math.pow(x, y) end
--- @param x number
--- @return number
function math.rad(x) end
--- @param from integer
--- @param to? integer
--- @return integer
--- @overload fun(): number
function math.random(from, to) end
--- @param seed number
function math.randomseed(seed) end
--- @param x number
--- @return number
function math.sin(x) end
--- @param x number
--- @return number
function math.sqrt(x) end
--- @param x number
--- @return number
function math.tan(x) end
--- @param x number
--- @return number
function math.sinh(x) end
--- @param x number
--- @return number
function math.cosh(x) end
--- @param x number
--- @return number
function math.tanh(x) end

debug = {}
--- @param thread? thread
--- @return function? hook
--- @return string? mask
--- @return integer? count
function debug.gethook(thread) end
--- @param target integer|function
--- @param what? string
--- @return debuglib.DebugInfo?
function debug.getinfo(target, what) end
--- @param level integer
--- @param index integer
--- @return string? name
--- @return any value
function debug.getlocal(level, index) end
--- @param value any
--- @return table?
function debug.getmetatable(value) end
--- @param fn function
--- @param index integer
--- @return string? name
--- @return any value
function debug.getupvalue(fn, index) end
--- @param hook? function
--- @param mask? string
--- @param count? integer
function debug.sethook(hook, mask, count) end
--- @param fn function
--- @param index integer
--- @param value any
--- @return string?
function debug.setupvalue(fn, index, value) end
--- @param message? any
--- @param level? integer
--- @return string
function debug.traceback(message, level) end
function debug.debug() end
--- @param value any
--- @return table
function debug.getfenv(value) end
--- @return table
function debug.getregistry() end
--- @generic T
--- @param value T
--- @param env table
--- @return T
function debug.setfenv(value, env) end
--- @param level integer
--- @param index integer
--- @param value any
--- @return string? name
function debug.setlocal(level, index, value) end
--- @generic T
--- @param value T
--- @param meta table?
--- @return T
function debug.setmetatable(value, meta) end
--- @param fn function
--- @param index integer
--- @return lightuserdata?
function debug.upvalueid(fn, index) end
--- @param fn function
--- @param index integer
--- @param other function
--- @param other_index integer
function debug.upvaluejoin(fn, index, other, other_index) end

coroutine = {}
--- @intrinsic coroutine.create
--- @param fn function
--- @return thread
function coroutine.create(fn) end
--- @return boolean
function coroutine.isyieldable() end
--- @intrinsic coroutine.resume
--- @runs_code
--- @param thread thread
--- @param ... any
--- @return boolean
--- @return unknown ...
function coroutine.resume(thread, ...) end
--- @intrinsic coroutine.running
--- @return thread?
--- @return boolean? is_main only from a LuaJIT with the features of Lua 5.2
function coroutine.running() end
--- @intrinsic coroutine.status
--- @param thread thread
--- @return 'running'|'suspended'|'normal'|'dead'
function coroutine.status(thread) end
--- @intrinsic coroutine.wrap
--- @param fn function
--- @return function
function coroutine.wrap(fn) end
--- @intrinsic coroutine.yield
--- @async
--- @param ... any
--- @return unknown ...
function coroutine.yield(...) end

--- Only the C declaration says what a value of C is, so each one is `any`.
--- @class ffi
--- @field C any
--- @field os 'Windows'|'Linux'|'OSX'|'BSD'|'POSIX'|'Other'
--- @field arch string
local ffi = {}
--- @param def string
--- @param ... any
function ffi.cdef(def, ...) end
--- @param name string
--- @param global? boolean
--- @return any
function ffi.load(name, global) end
--- @param ct any
--- @param ... any
--- @return any
function ffi.new(ct, ...) end
--- @param ct any
--- @param ... any
--- @return any
function ffi.typeof(ct, ...) end
--- @param ct any
--- @param init any
--- @return any
function ffi.cast(ct, init) end
--- @param ct any
--- @param metatable table
--- @return any
function ffi.metatype(ct, metatable) end
--- @generic T
--- @param cdata T
--- @param finalizer any
--- @return T
function ffi.gc(cdata, finalizer) end
--- @param ct any
--- @param count? integer
--- @return integer
function ffi.sizeof(ct, count) end
--- @param ct any
--- @return integer
function ffi.alignof(ct) end
--- @param ct any
--- @param field string
--- @return integer offset
--- @return integer? position
--- @return integer? size
function ffi.offsetof(ct, field) end
--- @param ct any
--- @param value any
--- @return boolean
function ffi.istype(ct, value) end
--- @param new? integer
--- @return integer
function ffi.errno(new) end
--- @param pointer any
--- @param length? integer
--- @return string
function ffi.string(pointer, length) end
--- @param to any
--- @param from any
--- @param length? integer
function ffi.copy(to, from, length) end
--- @param to any
--- @param length integer
--- @param value? integer
function ffi.fill(to, length, value) end
--- @param param string
--- @return boolean
function ffi.abi(param) end

package = {}
--- @type table<string, any>
package.loaded = {}
package.loaded['_G'] = _G
package.loaded['bit'] = bit
package.loaded['coroutine'] = coroutine
package.loaded['debug'] = debug
package.loaded['io'] = io
package.loaded['jit'] = jit
package.loaded['math'] = math
package.loaded['os'] = os
package.loaded['package'] = package
package.loaded['string'] = string
package.loaded['table'] = table
--- @type ffi
package.loaded['ffi'] = nil
--- @type any
package.loaded['jit.opt'] = nil
--- @type any
package.loaded['jit.profile'] = nil
--- @type any
package.loaded['jit.util'] = nil
--- @type any
package.loaded['string.buffer'] = nil
--- @type any
package.loaded['table.clear'] = nil
--- @type any
package.loaded['table.new'] = nil
--- @type table<string, function>
package.preload = {}
--- @type function[]
package.loaders = {}
--- @type string
package.path = ''
--- @type string
package.cpath = ''
--- @type string
package.config = ''
--- @param module table
function package.seeall(module) end
--- @param path string
--- @param name string
--- @return function? loader
--- @return string? err
--- @return string? where
--- @return_overload function
--- @return_overload nil, string, string
function package.loadlib(path, name) end
--- @param name string
--- @param path string
--- @return string? path
--- @return string? err
--- @return_overload string
--- @return_overload nil, string
function package.searchpath(name, path) end

bit = {}
--- @param x integer
--- @param ... integer
--- @return integer
function bit.band(x, ...) end
--- @param x integer
--- @param ... integer
--- @return integer
function bit.bor(x, ...) end
--- @param x integer
--- @param ... integer
--- @return integer
function bit.bxor(x, ...) end
--- @param x integer
--- @return integer
function bit.bnot(x) end
--- @param x integer
--- @return integer
function bit.bswap(x) end
--- @param x integer
--- @return integer
function bit.tobit(x) end
--- @param x integer
--- @param digits? integer
--- @return string
function bit.tohex(x, digits) end
--- @param x integer
--- @param n integer
--- @return integer
function bit.lshift(x, n) end
--- @param x integer
--- @param n integer
--- @return integer
function bit.rshift(x, n) end
--- @param x integer
--- @param n integer
--- @return integer
function bit.arshift(x, n) end
--- @param x integer
--- @param n integer
--- @return integer
function bit.rol(x, n) end
--- @param x integer
--- @param n integer
--- @return integer
function bit.ror(x, n) end

jit = {}
--- @type string
jit.version = ''
--- @type integer
jit.version_num = 0
--- @type string
jit.os = ''
--- @type string
jit.arch = ''
--- @param fn? function|boolean
--- @param recursive? boolean
function jit.on(fn, recursive) end
--- @param fn? function|boolean
--- @param recursive? boolean
function jit.off(fn, recursive) end
--- @param fn? function|boolean
--- @param recursive? boolean
function jit.flush(fn, recursive) end
--- @return boolean
--- @return string ...
function jit.status() end
--- @param fn? function
--- @param event? string
function jit.attach(fn, event) end
--- @param what? string
--- @return integer
function jit.security(what) end
--- @type any
jit.opt = nil
--- @type any
jit.util = nil
