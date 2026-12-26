--- The checker's types. Equal types are the same table, apart from functions
--- and shapes, which are told apart by where they were written.
local M = {}

--- @class nvelope.check.Pack
--- @field [integer] nvelope.check.Type
--- @field rest? nvelope.check.Type the type of each value after the listed ones

--- @class nvelope.check.Param
--- @field name string
--- @field type? nvelope.check.Type nil when nothing gives the parameter a type
--- @field optional? boolean
--- @field contextual? boolean whether the type comes from where the function is passed

--- @class nvelope.check.ShapeField
--- @field type nvelope.check.Type
--- @field optional? boolean
--- @field stated? boolean whether a comment gives the type
--- @field from? nvelope.check.Origin where code first gives a value its field

--- Where something is defined.
--- @class nvelope.check.Origin
--- @field path string
--- @field line integer
--- @field column integer in bytes, from 1

--- What every type has. Equal types have the same `id`.
--- @class nvelope.check.Common
--- @field id integer
--- @field coroutine? nvelope.check.Fn the body that a thread, or a function from `coroutine.wrap`, runs
--- @field writable? nvelope.check.Type what `Readonly` is around, on a type with that mark

--- `Readonly<T>`, before `T` is known.
--- @class nvelope.check.Readonly: nvelope.check.Common
--- @field k 'readonly'
--- @field writable nvelope.check.Type

--- A type that is only a name, such as `string`.
--- @class nvelope.check.Basic: nvelope.check.Common
--- @field k 'any'|'unknown'|'never'|'nil'|'boolean'|'number'|'integer'|'string'|'table'|'function'|'thread'|'userdata'|'lightuserdata'

--- @class nvelope.check.Literal: nvelope.check.Common
--- @field k 'literal'
--- @field value string|number|boolean

--- A type parameter.
--- @class nvelope.check.Var: nvelope.check.Common
--- @field k 'var'
--- @field name string
--- @field bound? nvelope.check.Type
--- @field variadic? boolean

--- @class nvelope.check.Array: nvelope.check.Common
--- @field k 'array'
--- @field item nvelope.check.Type

--- @class nvelope.check.Map: nvelope.check.Common
--- @field k 'map'
--- @field key nvelope.check.Type
--- @field val nvelope.check.Type

--- @class nvelope.check.Tuple: nvelope.check.Common
--- @field k 'tuple'
--- @field items nvelope.check.Pack

--- Several types in the place of one, for a variadic type parameter.
--- @class nvelope.check.Several: nvelope.check.Common
--- @field k 'pack'
--- @field items nvelope.check.Pack

--- What names a field of a table, or an item.
--- @alias nvelope.check.Key string|number|boolean

--- What the comments declare under one name.
--- @class nvelope.check.Decl
--- @field id integer
--- @field name string
--- @field params nvelope.check.Var[]

--- What an index field, such as `@field [string] T`, declares.
--- @class nvelope.check.Entry
--- @field key nvelope.check.Type
--- @field val nvelope.check.Type
--- @field optional? boolean

--- @class nvelope.check.Operator
--- @field operand? nvelope.check.Type
--- @field result nvelope.check.Type

--- @class nvelope.check.ClassDecl: nvelope.check.Decl
--- @field vars table<string, nvelope.check.Type> the type parameters in scope
--- @field declared table<nvelope.check.Key, nvelope.types.DocField> what `@field` declares
--- @field docs nvelope.types.DocClass[] every comment that declares a part of the class
--- @field sources string[] the sources whose code can add fields
--- @field member fun(name: nvelope.check.Key): nvelope.check.ShapeField? a field that the code assigns and no comment declares
--- @field members fun(): table<nvelope.check.Key, nvelope.check.ShapeField>
--- @field is_given fun(name: nvelope.check.Key): boolean whether the code assigns the field, declared or not
--- @field is_library? boolean whether Lua or Neovim declares it
--- @field cache table<nvelope.check.Key, nvelope.check.ShapeField> the declared fields that were read
--- @field called fun(): nvelope.check.Fn? what calling the class calls, from the `__call` of its metatable
--- @field field fun(name: nvelope.check.Key): nvelope.check.ShapeField?
--- @field parents fun(): nvelope.check.Type[]
--- @field index fun(): nvelope.check.Entry[]
--- @field call fun(): nvelope.check.Fn?
--- @field operators fun(name: string): nvelope.check.Operator[]

--- @class nvelope.check.AliasDecl: nvelope.check.Decl
--- @field pending? boolean whether it is still being read, so it cannot be opened
--- @field expand fun(args: nvelope.check.Type[]): nvelope.check.Type

--- @class nvelope.check.Class: nvelope.check.Common
--- @field k 'class'
--- @field decl nvelope.check.ClassDecl
--- @field args nvelope.check.Type[]

--- An alias that names itself.
--- @class nvelope.check.Ref: nvelope.check.Common
--- @field k 'ref'
--- @field decl nvelope.check.AliasDecl
--- @field args nvelope.check.Type[]

--- A global path that has members, such as `vim.api`.
--- @class nvelope.check.Namespace: nvelope.check.Common
--- @field k 'namespace'
--- @field path string

--- @class nvelope.check.Union: nvelope.check.Common
--- @field k 'union'
--- @field members nvelope.check.Type[]

--- @class nvelope.check.Intersection: nvelope.check.Common
--- @field k 'intersection'
--- @field members nvelope.check.Type[]

--- @class nvelope.check.Template: nvelope.check.Common
--- @field k 'template'
--- @field inner nvelope.check.Type

--- @class nvelope.check.Keyof: nvelope.check.Common
--- @field k 'keyof'
--- @field inner nvelope.check.Type

--- `T[K]`, before both are known.
--- @class nvelope.check.Access: nvelope.check.Common
--- @field k 'access'
--- @field inner nvelope.check.Type
--- @field key nvelope.check.Type

--- `{ [K in keyof T]: V }`
--- @class nvelope.check.Mapped: nvelope.check.Common
--- @field k 'mapped'
--- @field key nvelope.check.Var
--- @field keys nvelope.check.Type
--- @field val nvelope.check.Type

--- A table whose fields a source or a comment lists.
--- @class nvelope.check.Shape: nvelope.check.Common
--- @field k 'shape'
--- @field fields table<nvelope.check.Key, nvelope.check.ShapeField>
--- @field index { key: nvelope.check.Type, val: nvelope.check.Type }[]
--- @field open? boolean whether assignments may add fields
--- @field meta? nvelope.check.Type where missing fields are looked up
--- @field call? nvelope.check.Fn what calling the table calls
--- @field count? integer how many items without a key the constructor has
--- @field instance? nvelope.check.Type what a prototype table makes
--- @field made_in? nvelope.check.Frame
--- @field made_at? integer

--- What a function does, which its type does not say.
--- @class nvelope.check.Facts
--- @field operation? string what the checker computes for a call, such as `append`
--- @field shares_name? integer the position of the argument that names something for the whole session
--- @field runs_code? boolean whether it runs other code, which it does not name, before it returns
--- @field writes? integer[] the positions of the arguments whose table it may change: it changes the first one that a call gives

--- @class nvelope.check.Fn: nvelope.check.Common
--- @field k 'fn'
--- @field params nvelope.check.Param[]
--- @field vararg? nvelope.check.Type
--- @field after_vararg? integer how many of the last parameters come after `...`, as in `fun(...: T..., callback: fun())`
--- @field rets? nvelope.check.Pack[] the alternatives that it returns, or nil until its body is read
--- @field tparams? nvelope.check.Var[]
--- @field overloads? nvelope.check.Fn[]
--- @field facts? nvelope.check.Facts
--- @field is_library? boolean whether it is a function of Lua or Neovim
--- @field node? Body the body of a function that a source defines
--- @field file? nvelope.check.File
--- @field env? nvelope.check.State
--- @field outer_params? table<nvelope.check.Place, { given: table<integer, table<nvelope.check.Step, nvelope.check.Given>>, index: integer }> the parameters of the functions around it
--- @field method? boolean
--- @field async? boolean whether an annotation says that it may suspend the coroutine that calls it
--- @field state? string
--- @field stated? boolean whether a comment gives the function its type
--- @field contextual? nvelope.check.Fn the type that the place it is passed to gives it
--- @field given_packs? nvelope.check.Pack[] the arguments that each call from that place gives
--- @field unstated? boolean whether a function that is passed there may return anything
--- @field loose? boolean whether nothing says what its parameters are
--- @field wanted_rets? nvelope.check.Pack[]
--- @field visible? table<Binding, nvelope.check.BindingInfo> the variables that its body can use
--- @field names? table<string, Binding>
--- @field vars? table<string, nvelope.check.Type> the type parameters that its body can use
--- @field ran? 'aloud'|'quietly' how the body was last run
--- @field waits? boolean whether the body is still to be checked
--- @field name_of? Binding the variable that always holds the function
--- @field receiver? nvelope.check.Param the `self` of a table's `__call`
--- @field cast? { name: string, type: nvelope.check.Type } what a true result says about an argument

--- `k` says which kind a type is, so code tests it before it reads the fields
--- of that kind.
--- @alias nvelope.check.Type nvelope.check.Basic|nvelope.check.Readonly|nvelope.check.Literal|nvelope.check.Var|nvelope.check.Array|nvelope.check.Map|nvelope.check.Tuple|nvelope.check.Several|nvelope.check.Class|nvelope.check.Ref|nvelope.check.Namespace|nvelope.check.Union|nvelope.check.Intersection|nvelope.check.Template|nvelope.check.Keyof|nvelope.check.Access|nvelope.check.Mapped|nvelope.check.Shape|nvelope.check.Fn

--- How often something looked at what another file returns.
M.opened = 0

local next_id = 0
--- A type that nothing uses any more leaves the pool, or each edit would add to it.
local pool = setmetatable({}, { __mode = 'v' }) --[[@as table<string, nvelope.check.Type>]]

--- @param t table
--- @return nvelope.check.Type
function M.new(t)
  next_id = next_id + 1
  t.id = next_id
  return t
end

--- @param key string
--- @param t table
--- @return nvelope.check.Type
local function intern(key, t)
  local known = pool[key]
  if known then return known end
  pool[key] = M.new(t)
  return pool[key]
end

--- @param kind string
--- @return nvelope.check.Type
local function basic(kind) return intern(kind, { k = kind }) end

M.any = basic 'any'
M.unknown = basic 'unknown'
M.never = basic 'never'
M['nil'] = basic 'nil'
M.boolean = basic 'boolean'
M.number = basic 'number'
M.integer = basic 'integer'
M.string = basic 'string'
M.table = basic 'table'
M['function'] = basic 'function'
M.thread = basic 'thread'
M.userdata = basic 'userdata'
M.lightuserdata = basic 'lightuserdata'

--- These stay, because their order in a message is the order in which code first
--- names them.
local literals = {} --- @type table<string, nvelope.check.Type>

--- @param value string|number|boolean
--- @return nvelope.check.Type
function M.literal(value)
  local key = type(value) .. ':' .. tostring(value)
  literals[key] = literals[key] or M.new { k = 'literal', value = value }
  return literals[key]
end

-- What a failed `pcall` gives in place of a result.
M.failure = M.new { k = 'any' }

M['true'], M['false'] = M.literal(true), M.literal(false)
M.self = M.new { k = 'var', name = 'self' }

--- What tells one list of types from another.
--- @param list nvelope.check.Type[]
--- @return string
function M.ids(list)
  local out = {}
  for i, t in ipairs(list) do
    out[i] = t.id
  end
  return table.concat(out, ',')
end

--- @param item nvelope.check.Type
function M.array(item) return intern('arr:' .. item.id, { k = 'array', item = item }) end

--- @param key nvelope.check.Type
--- @param val nvelope.check.Type
function M.map(key, val)
  -- A table never holds nil, so reading a missing key is what gives nil.
  if val.k ~= 'ref' then val = M.non_nil(val) end
  return intern('map:' .. key.id .. ':' .. val.id, { k = 'map', key = key, val = val })
end

--- @param items nvelope.check.Pack
function M.tuple(items)
  local rest = items.rest and ':' .. items.rest.id or ''
  return intern('tup:' .. M.ids(items) .. rest, { k = 'tuple', items = items })
end

--- Several types in the place of one, for a variadic type parameter.
--- @param items nvelope.check.Pack
function M.pack(items)
  local rest = items.rest and ':' .. items.rest.id or ''
  return intern('pack:' .. M.ids(items) .. rest, { k = 'pack', items = items })
end

--- @param decl nvelope.check.ClassDecl
--- @param args nvelope.check.Type[]
--- @return nvelope.check.Class
function M.class(decl, args)
  local only = #args == 1 and args[1].k == 'pack' and args[1].items
  if only and #only == 1 and not only.rest then args = { only[1] } end
  local class =
    intern('cls:' .. decl.id .. ':' .. M.ids(args), { k = 'class', decl = decl, args = args })
  return class --[[@as nvelope.check.Class]]
end

--- An alias that names itself, read only when something looks inside it.
--- @param decl nvelope.check.AliasDecl
--- @param args nvelope.check.Type[]
function M.ref(decl, args)
  return intern('ref:' .. decl.id .. ':' .. M.ids(args), { k = 'ref', decl = decl, args = args })
end

--- @param path string
function M.namespace(path) return intern('ns:' .. path, { k = 'namespace', path = path }) end

--- What an alias stands for.
--- @param t nvelope.check.Type
--- @return nvelope.check.Type
function M.force(t)
  while t.k == 'ref' do
    t = t.decl.expand(t.args)
  end
  if t.k == 'readonly' and t.writable.k == 'ref' then return M.readonly(M.force(t.writable)) end
  return t
end

--- Whether `t` is an alias that is still being read, so it cannot be opened.
--- @param t nvelope.check.Type
--- @return boolean
local function is_pending(t)
  if t.k == 'readonly' then t = t.writable end
  return t.k == 'ref' and t.decl.pending == true
end

local TABLES = { array = true, map = true, tuple = true, class = true, shape = true, table = true }
local OPEN = { var = true, ref = true, access = true, mapped = true }

--- The type `t` with every table in it marked as one that cannot be written
--- through this name. The fields of a class or a shape get the mark when
--- something reads them, because such a type can contain itself.
--- @param t nvelope.check.Type
--- @param keep_vars? boolean whether a type parameter stays as it is
--- @return nvelope.check.Type
function M.readonly(t, keep_vars)
  if t.writable then return t end
  if not is_pending(t) then t = M.force(t) end
  if t.k == 'union' or t.k == 'intersection' then
    local members = {}
    for i, member in ipairs(t.members) do
      members[i] = M.readonly(member, keep_vars)
    end
    return t.k == 'union' and M.union(members) or M.intersection(members)
  end
  if t.k == 'var' and keep_vars then return t end
  if OPEN[t.k] then return intern('ro:' .. t.id, { k = 'readonly', writable = t }) end
  if not TABLES[t.k] then return t end
  local marked = {}
  for name, value in pairs(t --[[@as table<string, unknown>]]) do
    marked[name] = value
  end
  marked.writable = t
  --- @param inner nvelope.check.Type
  local function mark(inner)
    if inner.k ~= 'ref' then return M.readonly(inner, keep_vars) end
    return intern('ro:' .. inner.id, { k = 'readonly', writable = inner })
  end
  if t.k == 'array' then marked.item = mark(t.item) end
  if t.k == 'map' then marked.val = mark(t.val) end
  if t.k == 'tuple' then
    local items = { rest = t.items.rest and mark(t.items.rest) }
    for i, item in ipairs(t.items) do
      items[i] = mark(item)
    end
    marked.items = items
  end
  return intern((keep_vars and 'ro-vars:' or 'ro:') .. t.id, marked)
end

--- `t` without the mark of `M.readonly`.
--- @param t nvelope.check.Type
--- @return nvelope.check.Type
function M.writable(t)
  if t.writable then return t.writable end
  if t.k ~= 'union' and t.k ~= 'intersection' then return t end
  local members, changed = {}, false
  for i, member in ipairs(t.members) do
    members[i] = M.writable(member)
    changed = changed or members[i] ~= member
  end
  if not changed then return t end
  return t.k == 'union' and M.union(members) or M.intersection(members)
end

--- Whether a value of the type `t` may be a table that must not be written.
--- @param t nvelope.check.Type
--- @return boolean
function M.is_readonly(t) return M.writable(t) ~= t end

--- @param t nvelope.check.Type
--- @param out nvelope.check.Type[]
--- @param seen table<integer, true>
local function flatten(t, out, seen)
  if seen[t.id] then return end
  seen[t.id] = true
  local before = t
  if not is_pending(t) then t = M.force(t) end
  if t.k == 'union' then
    for _, member in ipairs(t.members or {}) do
      flatten(member, out, seen)
    end
  elseif t.k ~= 'never' and (t == before or not seen[t.id]) then
    seen[t.id] = true
    out[#out + 1] = t
  end
end

--- Literals disappear into their base type, and anything into `any`.
--- @param list nvelope.check.Type[]
--- @return nvelope.check.Type
function M.union(list)
  if #list == 1 then return list[1] end
  local flat = {}
  local seen = {}
  for _, t in ipairs(list) do
    flatten(t, flat, seen)
  end
  local has = {}
  for _, t in ipairs(flat) do
    has[t.k] = true
  end
  if has.any then
    -- `any` hides every other type, except that a value may be missing.
    if not has['nil'] then return M.any end
    return intern('uni:any?', { k = 'union', members = { M.any, M['nil'] } })
  end
  if has.unknown then return M.unknown end
  local both = seen[M['true'].id] and seen[M['false'].id]
  local out = {}
  local added_boolean = has.boolean
  for _, t in ipairs(flat) do
    local kind = type(t.value)
    local drop = t.k == 'literal'
      and (
        kind == 'string' and has.string
        or kind == 'number' and (has.number or has.integer and t.value % 1 == 0)
        or kind == 'boolean' and (has.boolean or both)
      )
    drop = drop or t.k == 'integer' and has.number
    if not drop then out[#out + 1] = t end
    if kind == 'boolean' and both and not added_boolean then
      added_boolean = true
      out[#out + 1] = M.boolean
    end
  end
  if #out == 0 then return M.never end
  if #out == 1 then return out[1] end
  table.sort(out, function(a, b) return a.id < b.id end)
  return intern('uni:' .. M.ids(out), { k = 'union', members = out })
end

--- @param list nvelope.check.Type[]
--- @return nvelope.check.Type
function M.intersection(list)
  if #list == 1 then return list[1] end
  return intern('int:' .. M.ids(list), { k = 'intersection', members = list })
end

--- @param t nvelope.check.Type
function M.optional(t) return M.union { t, M['nil'] } end

--- The alternatives of `t`, which is its own only one unless it is a union.
--- @param t nvelope.check.Type
--- @return nvelope.check.Type[]
function M.members(t)
  t = M.force(t)
  if t.k == 'never' then return {} end
  if t.k ~= 'union' then return { t } end
  for _, member in ipairs(t.members) do
    local alias = member.k == 'readonly' and member.writable or member
    if alias.k == 'ref' and not is_pending(alias) then return M.members(M.union(t.members)) end
  end
  return t.members
end

--- @param t nvelope.check.Type
--- @param keep fun(member: nvelope.check.Type): nvelope.check.Type|boolean?
--- @return nvelope.check.Type
function M.filter(t, keep)
  local out = {}
  for _, member in ipairs(M.members(t)) do
    local kept = keep(member)
    if kept == true then
      out[#out + 1] = member
    elseif kept then
      out[#out + 1] = kept
    end
  end
  return #out == 0 and M.never or M.union(out)
end

--- @param t nvelope.check.Type
--- @return boolean
function M.has_nil(t)
  for _, member in ipairs(M.members(t)) do
    if member.k == 'nil' then return true end
  end
  return false
end

--- @param t nvelope.check.Type
function M.non_nil(t)
  if not M.has_nil(t) then return t end
  return M.filter(t, function(member) return member.k ~= 'nil' end)
end

--- @param t nvelope.check.Type
function M.truthy(t)
  return M.filter(t, function(member)
    if member.k == 'nil' or member == M['false'] then return nil end
    return member.k == 'boolean' and M['true'] or true
  end)
end

--- @param t nvelope.check.Type
function M.falsy(t)
  return M.filter(t, function(member)
    if member.k == 'nil' or member == M['false'] then return true end
    if member.k == 'any' or member.k == 'unknown' then return true end
    return member.k == 'boolean' and M['false'] or nil
  end)
end

--- The type of a place that may later hold another value of the same kind.
--- @param t nvelope.check.Type
--- @return nvelope.check.Type
function M.widen(t)
  return M.filter(t, function(member)
    if member.k ~= 'literal' then return true end
    if type(member.value) == 'number' then
      return member.value % 1 == 0 and M.integer or M.number
    end
    return type(member.value) == 'string' and M.string or M.boolean
  end)
end

--- @param rets nvelope.check.Pack[]
--- @param i integer
--- @return nvelope.check.Type
function M.at(rets, i)
  local out = {}
  for _, pack in ipairs(rets) do
    local rest = pack.rest and (pack.rest.k == 'any' and M.any or M.optional(pack.rest))
    local t = pack[i] or rest or M['nil']
    -- An error can be any value, so until the code tests whether the call
    -- failed, it knows nothing about the value.
    out[#out + 1] = t == M.failure and #rets > 1 and M.unknown or t
  end
  return #out == 0 and M.never or M.union(out)
end

--- @param text string
--- @param t nvelope.check.Type
local function wrapped(text, t)
  if t.k == 'union' or t.k == 'intersection' or t.k == 'fn' then return '(' .. text .. ')' end
  return text
end

--- @param pack nvelope.check.Pack
--- @param depth integer
--- @return string
local function show_pack(pack, depth)
  local out = {}
  for i, t in ipairs(pack) do
    out[i] = M.show(t, depth)
  end
  if pack.rest then out[#out + 1] = M.show(pack.rest, depth) .. '...' end
  return table.concat(out, ', ')
end

--- Each parameter of a function as code, with `...` in its place.
--- @param fn nvelope.check.Fn
--- @param depth integer
--- @return string[]
function M.show_params(fn, depth)
  local params = {}
  for i, param in ipairs(fn.params) do
    local text = param.type and ': ' .. M.show(param.type, depth) or ''
    params[i] = param.name .. (param.optional and '?' or '') .. text
  end
  if fn.vararg then table.insert(params, #params + 1 - (fn.after_vararg or 0), '...') end
  return params
end

--- @param t nvelope.check.Type
--- @param depth? integer
--- @return string
function M.show(t, depth)
  depth = (depth or 0) + 1
  if depth > 4 then return '...' end
  local k = t.k
  if t.writable then return 'Readonly<' .. M.show(t.writable, depth - 1) .. '>' end
  if k == 'literal' then
    return type(t.value) == 'string' and "'" .. t.value .. "'" or tostring(t.value)
  elseif k == 'array' then
    return wrapped(M.show(t.item, depth), t.item) .. '[]'
  elseif k == 'map' then
    return ('table<%s, %s>'):format(M.show(t.key, depth), M.show(t.val, depth))
  elseif k == 'tuple' then
    return '[' .. show_pack(t.items, depth) .. ']'
  elseif k == 'pack' then
    return show_pack(t.items, depth)
  elseif k == 'class' or k == 'ref' then
    local args = #t.args > 0 and '<' .. show_pack(t.args --[[@as nvelope.check.Pack]], depth) .. '>'
      or ''
    return t.decl.name .. args
  elseif k == 'var' then
    return t.name .. (t.variadic and '...' or '')
  elseif k == 'namespace' then
    return t.path
  elseif k == 'union' then
    local out, optional = {}, false
    for _, member in ipairs(t.members) do
      if member.k == 'nil' then
        optional = true
      elseif #out < 6 then
        out[#out + 1] = wrapped(M.show(member, depth), member.k == 'fn' and member or M.any)
      elseif #out == 6 then
        out[#out + 1] = '...'
      end
    end
    local text = table.concat(out, '|')
    if not optional then return text end
    return (#out > 1 and '(' .. text .. ')' or text) .. '?'
  elseif k == 'intersection' then
    local out = {}
    for i, member in ipairs(t.members) do
      out[i] = wrapped(M.show(member, depth), member)
    end
    return table.concat(out, ' & ')
  elseif k == 'fn' then
    local overloads = not t.node and t.overloads or {}
    if #overloads > 0 then
      local calls = { M.show(M.new(vim.tbl_extend('force', t, { overloads = {} })), depth - 1) }
      for _, overload in ipairs(overloads) do
        calls[#calls + 1] = M.show(overload, depth - 1)
      end
      return table.concat(calls, '|')
    end
    local rets = t.rets and t.rets[1] and show_pack(t.rets[1], depth) or ''
    return ('%sfun(%s)%s'):format(
      t.async and 'async ' or '',
      table.concat(M.show_params(t, depth), ', '),
      rets ~= '' and ': ' .. rets or ''
    )
  elseif k == 'shape' then
    local out = {} --- @type string[]
    for name, field in pairs(t.fields) do
      out[#out + 1] = tostring(name)
        .. (field.optional and '?' or '')
        .. ': '
        .. M.show(field.type, depth)
    end
    table.sort(out)
    if #out > 5 then out = vim.list_extend(vim.list_slice(out, 1, 4), { '...' }) end
    for _, entry in ipairs(t.index or {}) do
      out[#out + 1] = ('[%s]: %s'):format(M.show(entry.key, depth), M.show(entry.val, depth))
    end
    return #out == 0 and '{}' or '{ ' .. table.concat(out, ', ') .. ' }'
  end
  return k
end

return M
