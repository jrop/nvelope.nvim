local T = require 'nvelope.check.types'

--- How types relate: which values fit where, what a class holds, and what a
--- call's arguments say about its type parameters.
local M = {}

--- @alias nvelope.check.Subst table<nvelope.check.Var, nvelope.check.Type>

--------------------------------------------------------------------------------
-- Substitution
--------------------------------------------------------------------------------

--- @param pack nvelope.check.Pack
--- @param map nvelope.check.Subst
--- @return nvelope.check.Pack
function M.subst_pack(pack, map)
  local out = {}
  for _, item in ipairs(pack) do
    local new = M.subst(item, map)
    if new.k == 'pack' then
      for _, inner in ipairs(new.items) do
        out[#out + 1] = inner
      end
      out.rest = new.items.rest
    else
      out[#out + 1] = new
    end
  end
  if pack.rest then
    local rest = M.subst(pack.rest, map)
    if rest.k == 'pack' then
      for _, inner in ipairs(rest.items) do
        out[#out + 1] = inner
      end
      out.rest = rest.items.rest
    else
      out.rest = rest
    end
  end
  return out
end

--- The type variables that `t` holds, or false.
local closed = setmetatable({}, { __mode = 'k' }) --- @type table<nvelope.check.Type, boolean>

--- @param t nvelope.check.Type
--- @return boolean
local function has_vars(t)
  local known = closed[t]
  if known ~= nil then return not known end
  closed[t] = true
  local found = t.k == 'var' or t.k == 'mapped' or t.k == 'access' or t.k == 'keyof'
  --- @param list? nvelope.check.Pack
  local function look(list)
    for _, inner in ipairs(list or {}) do
      found = found or has_vars(inner)
    end
    if list and list.rest then found = found or has_vars(list.rest) end
  end
  if t.writable then found = found or has_vars(t.writable) end
  look(t.members)
  look(t.args)
  look(t.items)
  look { t.item }
  look { t.vararg }
  if t.key then look { t.key, t.val } end
  if t.k == 'fn' then
    for _, param in ipairs(t.params) do
      if param.type then found = found or has_vars(param.type) end
    end
    for _, pack in ipairs(t.rets or {}) do
      look(pack)
    end
    look(t.overloads)
  elseif t.k == 'shape' and not t.open then
    for _, field in pairs(t.fields) do
      found = found or has_vars(field.type)
    end
    for _, entry in ipairs(t.index or {}) do
      look { entry.key, entry.val }
    end
  end
  closed[t] = not found
  return found
end
M.has_vars = has_vars

--- @param t nvelope.check.Type
--- @param map nvelope.check.Subst
--- @return nvelope.check.Type
function M.subst(t, map)
  if not next(map) or not has_vars(t) then return t end
  if t.writable then return T.readonly(M.subst(t.writable, map)) end
  local k = t.k
  if k == 'var' then return map[t] or t end
  local function each(list)
    local out = {}
    for i, inner in ipairs(list) do
      out[i] = M.subst(inner, map)
    end
    return out
  end
  if k == 'union' then return T.union(each(t.members)) end
  if k == 'intersection' then return T.intersection(each(t.members)) end
  if k == 'array' then return T.array(M.subst(t.item, map)) end
  if k == 'map' then return T.map(M.subst(t.key, map), M.subst(t.val, map)) end
  if k == 'tuple' then return T.tuple(M.subst_pack(t.items, map)) end
  if k == 'pack' then return T.pack(M.subst_pack(t.items, map)) end
  if k == 'class' then return T.class(t.decl, each(t.args)) end
  if k == 'ref' then return T.ref(t.decl, each(t.args)) end
  if k == 'fn' then
    local params, rets = {}, nil
    local new = vim.tbl_extend('force', {}, t) --[[@as nvelope.check.Type]]
    for _, param in ipairs(t.params) do
      params[#params + 1] = {
        name = param.name,
        optional = param.optional,
        type = param.type and M.subst(param.type, map),
      }
    end
    if t.vararg then
      new.vararg = M.subst(t.vararg, map)
      if new.vararg.k == 'pack' then
        local before = #params - (t.after_vararg or 0)
        for i, inner in ipairs(new.vararg.items) do
          table.insert(params, before + i, { name = '_' .. i, type = inner })
        end
        new.vararg = new.vararg.items.rest
      end
    end
    if t.rets then
      rets = {}
      for i, pack in ipairs(t.rets) do
        rets[i] = M.subst_pack(pack, map)
      end
    end
    new.params, new.rets = params, rets
    new.overloads = t.overloads and each(t.overloads) --[[@as nvelope.check.Fn[]?]]
    return T.new(new)
  end
  if k == 'shape' then
    local fields, index = {}, {}
    for name, field in pairs(t.fields) do
      fields[name] =
        { type = M.subst(field.type, map), optional = field.optional, from = field.from }
    end
    for i, entry in ipairs(t.index or {}) do
      index[i] = { key = M.subst(entry.key, map), val = M.subst(entry.val, map) }
    end
    return T.new { k = 'shape', fields = fields, index = index }
  end
  if k == 'keyof' then
    local fields = M.fields(M.subst(t.inner, map))
    if not fields then return T.string end
    local out = {}
    for name in pairs(fields) do
      out[#out + 1] = T.literal(name)
    end
    return #out > 0 and T.union(out) or T.never
  end
  if k == 'access' then
    local object, key = M.subst(t.inner, map), M.subst(t.key, map)
    return M.member(object, key.k == 'literal' and key.value or key) or T.any
  end
  if k == 'mapped' then
    local source = t.keys.k == 'keyof' and M.subst(t.keys.inner, map) or nil
    local fields = source and M.fields(source)
    if not fields then
      if source and source.k == 'any' then return T.any end
      return T.map(T.string, M.subst(t.val, map))
    end
    local out = {}
    for name in pairs(fields) do
      local inner = {}
      for key, value in pairs(map) do
        inner[key] = value
      end
      inner[t.key] = T.literal(name)
      out[name] = { type = M.subst(t.val, inner) }
    end
    return T.new { k = 'shape', fields = out, index = {} }
  end
  return t
end

--------------------------------------------------------------------------------
-- Members
--------------------------------------------------------------------------------

--- @param t nvelope.check.Class
--- @return nvelope.check.Subst
local function class_map(t)
  local map = { [T.self] = t } --- @type nvelope.check.Subst
  for i, param in ipairs(t.decl.params) do
    if param.variadic then
      local rest = {}
      for j = i, #t.args do
        rest[#rest + 1] = t.args[j]
      end
      if #rest == 1 and rest[1].k == 'pack' then
        map[param] = rest[1]
      elseif #rest == 1 and rest[1].k == 'never' then
        map[param] = T.pack {}
      else
        map[param] = T.pack(rest)
      end
    else
      map[param] = t.args[i] or T.any
    end
  end
  return map
end
M.class_map = class_map

--- The parents of a class, with the arguments it gives them.
--- @param t nvelope.check.Class
--- @return nvelope.check.Type[]
function M.parents(t)
  local out = {}
  for i, parent in ipairs(t.decl.parents()) do
    out[i] = T.force(M.subst(parent, class_map(t)))
  end
  return out
end

--- Every field that a class or a shape declares by name, or nil for a type
--- that is neither.
--- @param t nvelope.check.Type
--- @param out? table<nvelope.check.Key, nvelope.check.ShapeField>
--- @return table<nvelope.check.Key, nvelope.check.ShapeField>?
function M.fields(t, out)
  t = T.force(t)
  out = out or {}
  if t.writable then
    local fields = M.fields(t.writable)
    for name, field in pairs(fields or {}) do
      out[name] = out[name]
        or { type = T.readonly(field.type), optional = field.optional, from = field.from }
    end
    return fields and out
  end
  if t.k == 'shape' then
    for name, field in pairs(t.fields) do
      out[name] = out[name] or field
    end
    return out
  end
  if t.k == 'intersection' then
    for _, member in ipairs(t.members) do
      M.fields(member, out)
    end
    return out
  end
  if t.k == 'tuple' then
    for i, item in ipairs(t.items) do
      out[i] = out[i] or { type = item }
    end
    return out
  end
  if t.k ~= 'class' then return nil end
  local map = class_map(t)
  for name in pairs(t.decl.declared) do
    if not out[name] then
      local field = assert(t.decl.field(name))
      out[name] = { type = M.subst(field.type, map), optional = field.optional }
    end
  end
  for _, parent in ipairs(M.parents(t)) do
    M.fields(parent, out)
  end
  return out
end

--- Adds the strings that a type of keys names, such as `'a'|'b'`.
--- @param key nvelope.check.Type
--- @param out table<string, true>
local function add_literals(key, out)
  for _, part in ipairs(T.members(key)) do
    if part.k == 'literal' and type(part.value) == 'string' then out[part.value] = true end
  end
end

--- @param entries nvelope.check.Entry[]
--- @param out table<string, true>
local function add_entries(entries, out)
  for _, entry in ipairs(entries) do
    add_literals(entry.key, out)
  end
end

--- @param fields table<nvelope.check.Key, unknown>
--- @param out table<string, true>
local function add_strings(fields, out)
  for name in pairs(fields) do
    if type(name) == 'string' then out[name] = true end
  end
end

--- A type that has members of its own.
--- @alias nvelope.check.Holder nvelope.check.Namespace|nvelope.check.Map|nvelope.check.Shape|nvelope.check.Class

--- The types that `M.member` looks into first for a member of `t`.
--- @param t nvelope.check.Type
--- @param out? nvelope.check.Holder[]
--- @return nvelope.check.Holder[]
local function holders(t, out)
  t = T.force(t)
  out = out or {}
  if t.writable then return holders(t.writable, out) end
  if t.k == 'union' or t.k == 'intersection' then
    for _, member in ipairs(t.members) do
      holders(member, out)
    end
  elseif t.k == 'string' or t.k == 'literal' and type(t.value) == 'string' then
    holders(T.namespace 'string', out)
  elseif t.k == 'var' and t.bound then
    holders(t.bound, out)
  elseif t.k == 'namespace' or t.k == 'map' or t.k == 'shape' or t.k == 'class' then
    out[#out + 1] = t
  end
  return out
end

--- The types that `M.member` looks into when `holder` itself lacks the member.
--- @param holder nvelope.check.Holder
--- @return nvelope.check.Type[]
local function fallbacks(holder)
  if holder.k == 'class' then return M.parents(holder) end
  return holder.k == 'shape' and holder.meta and { holder.meta } or {}
end

--- The names that `M.member` finds in a type, without those that only the type of
--- a key describes, such as each name in a `table<string, T>`.
--- @param t nvelope.check.Type
--- @param out? table<string, true>
--- @return table<string, true>
function M.names(t, out)
  out = out or {}
  for _, holder in ipairs(holders(t)) do
    if holder.k == 'namespace' then
      M.hooks.names(holder.path, out)
    elseif holder.k == 'map' then
      add_literals(holder.key, out)
    elseif holder.k == 'shape' then
      add_strings(holder.fields, out)
      add_strings(M.hooks.added(holder) or {}, out)
      add_entries(holder.index, out)
    else
      add_strings(holder.decl.declared, out)
      add_strings(holder.decl.members(), out)
      add_entries(holder.decl.index(), out)
    end
    for _, fallback in ipairs(fallbacks(holder)) do
      M.names(fallback, out)
    end
  end
  return out
end

--- Where a type itself defines a member, or nil when it lacks the member.
--- @param holder nvelope.check.Holder
--- @param name string
--- @return nvelope.check.Origin[]?
local function own_origins(holder, name)
  if holder.k == 'map' then return nil end
  if holder.k == 'namespace' then return M.hooks.origins(holder.path .. '.' .. name) end
  if holder.k == 'class' and holder.decl.declared[name] then
    return M.hooks.type_origins(holder.decl.name, name)
  end
  local field --- @type nvelope.check.ShapeField?
  if holder.k == 'class' then
    field = holder.decl.member(name)
  else
    field = holder.fields[name] or (M.hooks.added(holder) or {})[name]
  end
  return field and { field.from }
end

--- Where the member `name` of a type is defined.
--- @param t nvelope.check.Type
--- @param name string
--- @param out? nvelope.check.Origin[]
--- @return nvelope.check.Origin[]
function M.origins(t, name, out)
  out = out or {}
  for _, holder in ipairs(holders(t)) do
    local own = own_origins(holder, name)
    vim.list_extend(out, own or {})
    for _, fallback in ipairs(own and {} or fallbacks(holder)) do
      M.origins(fallback, name, out)
    end
  end
  return out
end

--- @param entries nvelope.check.Entry[]
--- @param key nvelope.check.Type
--- @return nvelope.check.Type?
--- @return boolean? optional
local function from_index(entries, key)
  local found, optional = {}, false
  for _, entry in ipairs(entries or {}) do
    if key.k == 'any' or key.k == 'unknown' or M.is_sub(key, entry.key) then
      found[#found + 1] = entry.val
      optional = optional or entry.optional or false
    end
  end
  return #found > 0 and T.union(found) or nil, optional
end

--- Set by the checker: the type of a namespace's or an open shape's member.
--- What relating types needs from the rest of the checker, which sets it.
--- @class nvelope.check.Hooks
--- @field namespace fun(path: string, key: nvelope.check.Key|nvelope.check.Type): nvelope.check.Type?, boolean?
--- @field added fun(shape: Readonly<nvelope.check.Shape>): table<nvelope.check.Key, nvelope.check.ShapeField>? the fields that the current file adds to a table of another file
--- @field origins fun(path: string): nvelope.check.Origin[] where a global path is defined
--- @field type_origins fun(name: string, field: string): nvelope.check.Origin[] where a comment declares a field of a class
--- @field names fun(path: string, out: table<string, true>) adds the names of a namespace's members
--- @field rets fun(fn: nvelope.check.Fn): nvelope.check.Pack[]
M.hooks = {} --[[@as nvelope.check.Hooks]]

--- The `[K]: V` entries that a class or a shape itself declares.
--- @param t nvelope.check.Type
--- @return { key: nvelope.check.Type, val: nvelope.check.Type, optional?: boolean }[]
function M.index_of(t)
  if t.k ~= 'shape' and t.k ~= 'class' then return {} end
  local entries = t.k == 'shape' and t.index or t.k == 'class' and t.decl.index() or {}
  if not t.writable then return entries end
  local out = {}
  for i, entry in ipairs(entries) do
    out[i] = { key = entry.key, val = T.readonly(entry.val), optional = entry.optional }
  end
  return out
end

--- A new table with what `t` holds. The tables inside are the same ones, so they
--- stay read-only.
--- @param t nvelope.check.Type
--- @return nvelope.check.Type
function M.shallow_copy(t)
  return T.filter(t, function(member)
    if not member.writable then return true end
    if member.k == 'array' then return T.array(member.item) end
    if member.k == 'map' then return T.map(member.key, member.val) end
    if member.k == 'tuple' then return T.tuple(member.items) end
    local fields = M.fields(member)
    return fields and T.new { k = 'shape', fields = fields, index = M.index_of(member) } or true
  end)
end

--- The type that reading `t[key]` gives, or nil when `t` has no such key. The
--- second result says that the key may be missing at runtime.
--- @param t nvelope.check.Type
--- @param key nvelope.check.Key|nvelope.check.Type a field's name, or the type of a computed key
--- @return nvelope.check.Type?
--- @return boolean? indexed
function M.member(t, key)
  t = T.force(t)
  if t.writable and t.k ~= 'array' and t.k ~= 'map' and t.k ~= 'tuple' then
    local got, indexed = M.member(t.writable, key)
    return got and T.readonly(got), indexed
  end
  local k = t.k
  if type(key) == 'table' and key.k == 'literal' then key = key.value end
  local computed = type(key) == 'table'
  if type(key) == 'table' and key.k == 'union' and (k == 'shape' or k == 'class') then
    local out, indexed, found = {}, false, false
    for _, part in ipairs(key.members) do
      local got, maybe = M.member(t, part)
      found = found or got ~= nil
      indexed = indexed or maybe or false
      out[#out + 1] = got or T['nil']
    end
    return found and T.union(out) or nil, indexed
  end
  local key_type = type(key) == 'table' and key or T.literal(key)
  if k == 'any' or k == 'table' or k == 'userdata' then return T.any end
  if k == 'union' then
    local out, indexed, found = {}, false, false
    for _, member in ipairs(t.members) do
      -- `nil` itself has no fields, and its reader is told so elsewhere.
      if member.k ~= 'nil' then
        local got, maybe = M.member(member, key)
        found = found or got ~= nil
        indexed = indexed or maybe or false
        out[#out + 1] = got or T['nil']
      end
    end
    if not found then return nil end
    return T.union(out), indexed
  end
  if k == 'intersection' then
    for _, member in ipairs(t.members) do
      local got, maybe = M.member(member, key)
      if got then return got, maybe end
    end
    return nil
  end
  if k == 'string' or k == 'literal' and type(t.value) == 'string' then
    return M.member(T.namespace 'string', key)
  end
  if k == 'namespace' then
    if computed then return M.hooks.namespace(t.path, key) or T.any end
    return M.hooks.namespace(t.path, key)
  end
  if k == 'array' then
    if M.is_sub(key_type, T.number) or key_type.k == 'any' then return t.item, true end
    return nil
  end
  if k == 'map' then
    if key_type.k == 'any' then return t.val, true end
    -- A map from a fixed set of names, such as `table<'a'|'b', T>`, has them all.
    local total = key_type.k == 'literal' or key_type.k == 'union'
    for _, part in ipairs(T.members(t.key)) do
      total = total and part.k == 'literal' and type(part.value) == 'string'
    end
    if M.is_sub(key_type, t.key) then return t.val, not total end
    if M.overlap(key_type, t.key) then return t.val, true end
    return nil
  end
  if k == 'tuple' then
    if type(key) == 'number' then
      local item = (t.items --[[@as nvelope.check.Type[] ]])[key]
      if item then return item end
      return t.items.rest, t.items.rest ~= nil
    end
    if computed and M.is_sub(key_type, T.number) then
      local all = { t.items.rest }
      for _, item in ipairs(t.items) do
        all[#all + 1] = item
      end
      return #all > 0 and T.union(all) or nil, true
    end
    return nil
  end
  if k == 'shape' then
    if type(key) ~= 'table' and t.fields[key] then
      local field = t.fields[key]
      return field.optional and T.optional(field.type) or field.type
    end
    if computed then
      local all = {}
      for name, field in pairs(t.fields) do
        if key_type.k == 'any' or M.is_sub(T.literal(name), key_type) then
          all[#all + 1] = field.type
        end
      end
      local indexed = from_index(t.index, key_type)
      if indexed then all[#all + 1] = indexed end
      if #all > 0 then return T.union(all), true end
      if t.open then return T.any end
      return nil
    end
    local added = t.open and M.hooks.added(t)
    local extra = added and added[key]
    if extra then return extra.type end
    local indexed = from_index(t.index, key_type)
    if indexed then return indexed, true end
    if t.meta then return M.member(t.meta, key) end
    return nil
  end
  if k == 'class' then
    local map = class_map(t)
    if type(key) ~= 'table' then
      local field = t.decl.field(key)
      if field then
        local got = M.subst(field.type, map)
        return field.optional and T.optional(got) or got
      end
    end
    local entries = {}
    for i, entry in ipairs(t.decl.index()) do
      entries[i] = {
        key = M.subst(entry.key, map),
        val = M.subst(entry.val, map),
        optional = entry.optional,
      }
    end
    for _, parent in ipairs(M.parents(t)) do
      local got, indexed = M.member(parent, key)
      if got and not indexed then return got end
    end
    -- `@field [string] T` promises a value for each key, as a metatable can.
    -- `@field [string]? T` does not.
    local got, maybe = from_index(entries, key_type)
    if got then return got, maybe end
    if computed and M.is_sub(key_type, T.number) then
      local items = {}
      for name in pairs(t.decl.declared) do
        if type(name) == 'number' then
          items[#items + 1] = M.subst(assert(t.decl.field(name)).type, map)
        end
      end
      if #items > 0 then return T.union(items), true end
    end
    if key_type.k == 'any' then return T.any end
    for _, parent in ipairs(M.parents(t)) do
      local inherited, indexed = M.member(parent, key)
      if inherited then return inherited, indexed end
    end
    return nil
  end
  if k == 'var' then return t.bound and M.member(t.bound, key) or nil end
  return nil
end

--------------------------------------------------------------------------------
-- Assignability
--------------------------------------------------------------------------------

local TABLES = { class = true, shape = true, array = true, map = true, tuple = true, table = true }
TABLES.namespace, TABLES.intersection = true, true

local known = {} --- @type table<integer, table<integer, boolean>>

--- Drops the answers of `M.is_sub`, which hold until a source changes.
function M.forget() known = {} end

--- @param a nvelope.check.Type
--- @param b nvelope.check.Type
--- @return boolean
local function fields_fit(a, b)
  for name, want in pairs(M.fields(b) or {}) do
    local got = M.member(a, name)
    if not got then
      if not want.optional and not T.has_nil(want.type) and want.type.k ~= 'any' then
        return false
      end
    else
      local wanted = want.optional and T.optional(want.type) or want.type
      if not M.is_sub(got, wanted) then return false end
    end
  end
  return true
end

--- @param a nvelope.check.Type
--- @param key nvelope.check.Type
--- @param val nvelope.check.Type
--- @return boolean
local function entries_fit(a, key, val)
  if a.k == 'array' then return M.is_sub(T.integer, key) and M.is_sub(a.item, val) end
  if a.k == 'map' then return M.is_sub(a.key, key) and M.is_sub(a.val, val) end
  if a.k == 'tuple' then
    if #a.items > 0 and not M.is_sub(T.integer, key) then return false end
    for _, item in ipairs(a.items) do
      if not M.is_sub(item, val) then return false end
    end
    return not a.items.rest or M.is_sub(a.items.rest, val)
  end
  if a.k ~= 'shape' and a.k ~= 'class' then return false end
  for name, field in pairs(M.fields(a) or {}) do
    if not M.is_sub(T.literal(name), key) then return false end
    if not M.is_sub(T.non_nil(field.type), val) then return false end
  end
  for _, entry in ipairs(M.index_of(a)) do
    if not (M.is_sub(entry.key, key) and M.is_sub(entry.val, val)) then return false end
  end
  return true
end

--- Which parameter of `wanted` says what a function with `count` parameters
--- gets as number `i`, or nil when `...` does.
--- @param wanted nvelope.check.Fn
--- @param count integer
--- @param i integer
--- @return integer?
local function param_at(wanted, count, i)
  local after = wanted.after_vararg or 0
  if after == 0 or i <= #wanted.params - after then return i end
  return i > count - after and i - count + #wanted.params or nil
end

--- @param a nvelope.check.Fn
--- @param b nvelope.check.Fn
--- @return boolean
local function functions_fit(a, b)
  for i, param in ipairs(a.params) do
    local at = param_at(b, #a.params, i)
    local given = at and b.params[at]
    local got = T['nil']
    if given then
      got = given.type or T.any
      if given.optional then got = T.optional(got) end
    elseif b.vararg then
      local is_open = b.vararg.k == 'unknown' or b.vararg.k == 'any'
      got = is_open and T.any or T.optional(b.vararg)
    end
    local want = param.type or T.any
    if param.optional then want = T.optional(want) end
    local fits = M.is_sub(got, want) or (a.method or b.method) and M.is_sub(want, got)
    if not fits then return false end
  end
  local wants = b.rets
  if not wants or #wants == 0 then return true end
  for _, pack in ipairs(M.hooks.rets(a)) do
    local ok = false
    for _, wanted in ipairs(wants) do
      local all = true
      for i, want in ipairs(wanted) do
        local got = pack[i] or pack.rest and T.optional(pack.rest) or T['nil']
        all = all and M.is_sub(got, want)
      end
      ok = ok or all
    end
    if not ok then return false end
  end
  return true
end

--- @param given nvelope.check.Type[]
--- @param wanted nvelope.check.Type[]
--- @return boolean
local function arguments_fit(given, wanted)
  for i, arg in ipairs(given) do
    if wanted[i] and not M.is_sub(arg, wanted[i]) then return false end
  end
  return true
end

--- Each way to call `fn`: its own signature, then its overloads.
--- @param fn nvelope.check.Fn
--- @return nvelope.check.Fn[]
function M.calls(fn) return vim.list_extend({ fn }, fn.overloads or {}) end

--- The calls that a function has to take to stand in the place of `fn`. The
--- overloads of a definition only say more about its own signature.
--- @param fn nvelope.check.Fn
--- @return nvelope.check.Fn[]
function M.required_calls(fn) return fn.node and { fn } or M.calls(fn) end

--- @param a nvelope.check.Type
--- @param b nvelope.check.Type
--- @return boolean
local function compute(a, b)
  if b.k == 'any' or b.k == 'unknown' or a.k == 'any' or a.k == 'never' then return true end
  if b == T.optional(T.any) then return true end
  if a.k == 'unknown' or b.k == 'never' then return false end
  if a.k == 'union' then
    for _, member in ipairs(a.members) do
      if not M.is_sub(member, b) then return false end
    end
    return true
  end
  if b.k == 'union' then
    for _, member in ipairs(b.members) do
      if M.is_sub(a, member) then return true end
    end
    if a.k == 'boolean' then return M.is_sub(T['true'], b) and M.is_sub(T['false'], b) end
    return false
  end
  if b.k == 'intersection' then
    for _, member in ipairs(b.members) do
      if not M.is_sub(a, member) then return false end
    end
    return true
  end
  if a.k == 'intersection' then
    for _, member in ipairs(a.members) do
      if M.is_sub(member, b) then return true end
    end
    return b.k == 'shape' and fields_fit(a, b)
  end
  if a.k == 'readonly' then
    local bound = a.writable.k == 'var' and a.writable.bound
    return bound and M.is_sub(T.readonly(bound), b) or false
  end
  if b.k == 'readonly' then return M.is_sub(a, b.writable) end
  if a.k == 'var' then return a.bound ~= nil and M.is_sub(a.bound, b) end
  if b.k == 'var' then return false end
  if a.k == 'literal' then
    if b.k == 'literal' then return false end
    if type(a.value) == 'number' then
      return b.k == 'number' or b.k == 'integer' and a.value % 1 == 0
    end
    return b.k == type(a.value)
  end
  if a.k == 'integer' then return b.k == 'number' end
  if a.k == 'lightuserdata' then return b.k == 'userdata' end
  if a.k == 'thread' then return b == T.thread end

  if b.k == 'function' then
    if a.k == 'fn' then return true end
    return M.call_of(a) ~= nil
  end
  if a.k == 'function' then return b.k == 'fn' end
  if b.k == 'fn' then
    local callee = a.k == 'fn' and a or M.call_of(a)
    if not callee then return false end
    if #(callee.tparams or {}) > 0 then return true end
    for _, want in ipairs(M.required_calls(b)) do
      local fits = false
      for _, call in ipairs(M.calls(callee)) do
        fits = fits or functions_fit(call, want)
      end
      if not fits then return false end
    end
    return true
  end
  if a.k == 'fn' then
    -- A class that lists only calls describes a function. One with fields is a
    -- table.
    local call = b.k == 'class' and not next(M.fields(b) or {}) and M.call_of(b)
    return call and M.is_sub(a, call) or false
  end

  if a.writable and not b.writable then return false end
  if b.k == 'table' then return TABLES[a.k] or false end
  if a.k == 'table' then return TABLES[b.k] or false end
  if not TABLES[a.k] or not TABLES[b.k] then return false end

  if b.k == 'class' then
    if a.k == 'class' then
      if a.decl == b.decl then
        return arguments_fit(
          a.args,
          b.writable and vim.tbl_map(function(arg) return T.readonly(arg) end, b.args) or b.args
        )
      end
      for _, parent in ipairs(M.parents(a)) do
        if M.is_sub(parent, b) then return true end
      end
      return false
    end
    if a.k == 'shape' or a.k == 'tuple' or a.k == 'map' or a.k == 'array' then
      for _, entry in ipairs(M.index_of(b)) do
        local map = class_map(b)
        if
          a.k ~= 'shape'
          and not entries_fit(a, M.subst(entry.key, map), M.subst(entry.val, map))
        then
          return false
        end
      end
      return fields_fit(a, b)
    end
    return false
  end
  if b.k == 'array' then
    if a.k == 'class' then
      local got = M.member(a, T.integer)
      return got ~= nil and M.is_sub(got, b.item)
    end
    return entries_fit(a, T.number, b.item)
  end
  if b.k == 'map' then return entries_fit(a, b.key, b.val) end
  if b.k == 'tuple' then
    for i, want in ipairs(b.items) do
      local got, indexed = M.member(a, i)
      if not got then
        if not T.has_nil(want) then return false end
      elseif not M.is_sub(indexed and T.optional(got) or got, want) then
        return false
      end
    end
    return true
  end
  if b.k == 'shape' then
    if not fields_fit(a, b) then return false end
    for _, entry in ipairs(M.index_of(b)) do
      if a.k == 'array' or a.k == 'map' then
        if not entries_fit(a, entry.key, entry.val) then return false end
      end
    end
    return true
  end
  return false
end

--- How many pairs deep a comparison goes. The arguments of a generic type that
--- names itself can grow at each step, so its pairs never repeat.
local MOST_PAIRS = 60
local pairs_open = 0

--- Whether every value of `a` is a value of `b`. A pair being compared counts
--- as fitting, so types that name themselves come to an end.
--- @param a nvelope.check.Type
--- @param b nvelope.check.Type
--- @return boolean
function M.is_sub(a, b)
  if a == b then return true end
  a, b = T.force(a), T.force(b)
  if a == b then return true end
  local row = known[a.id]
  if not row then
    row = {}
    known[a.id] = row
  end
  if row[b.id] ~= nil then return row[b.id] end
  if pairs_open >= MOST_PAIRS then return true end
  row[b.id] = true
  pairs_open = pairs_open + 1
  local opened = T.opened
  local result = compute(a, b)
  pairs_open = pairs_open - 1
  -- An open shape can still gain fields, so an answer about it may go stale.
  local changes = a.open or b.open or a.k == 'union' or b.k == 'union' or not result
  row[b.id] = result
  if changes and (a.open or b.open) or T.opened ~= opened then row[b.id] = nil end
  return result
end

--- Whether some value could be of both types.
--- @param a nvelope.check.Type
--- @param b nvelope.check.Type
--- @return boolean
function M.overlap(a, b)
  for _, left in ipairs(T.members(a)) do
    for _, right in ipairs(T.members(b)) do
      if left.k == 'unknown' or right.k == 'unknown' then return true end
      if left.k == 'var' or right.k == 'var' then return true end
      if left.k == 'readonly' or right.k == 'readonly' then return true end
      if M.is_sub(left, right) or M.is_sub(right, left) then return true end
      if TABLES[left.k] and TABLES[right.k] and (left.k ~= 'class' or right.k ~= 'class') then
        return true
      end
      if left.k == 'number' and right.k == 'integer' then return true end
    end
  end
  return false
end

--- What calling a value of `t` calls, or nil when it cannot be called.
--- @param t nvelope.check.Type
--- @return nvelope.check.Fn?
function M.call_of(t)
  t = T.force(t)
  if t.k == 'fn' then return t end
  if t.k == 'shape' then return t.call end
  if t.k == 'var' then return t.bound and M.call_of(t.bound) end
  if t.k == 'intersection' then
    local found = {}
    for _, member in ipairs(t.members) do
      found[#found + 1] = M.call_of(member)
    end
    local main = found[1]
    if not main or #found < 2 then return main end
    local first = {}
    for key, value in pairs(main --[[@as table<string, unknown>]]) do
      first[key] = value
    end
    first.overloads = vim.list_extend(vim.list_slice(found, 2), main.overloads or {})
    return T.new(first) --[[@as nvelope.check.Fn]]
  end
  if t.k == 'class' then
    local call = t.decl.call() or t.decl.called()
    if call then
      return M.subst(call, class_map(t)) --[[@as nvelope.check.Fn]]
    end
    for _, parent in ipairs(M.parents(t)) do
      local inherited = M.call_of(parent)
      if inherited then return inherited end
    end
  end
  return nil
end

--------------------------------------------------------------------------------
-- Inference
--------------------------------------------------------------------------------

--- @class nvelope.check.Solver
--- @field vars table<nvelope.check.Var, true>
--- @field found table<nvelope.check.Var, nvelope.check.Type[]>

--- @param solver nvelope.check.Solver
--- @param var nvelope.check.Var
--- @param t nvelope.check.Type
local function candidate(solver, var, t)
  solver.found[var] = solver.found[var] or {}
  table.insert(solver.found[var], t)
end

--- The types from the one at `start` on, as one type.
--- @param got nvelope.check.Pack
--- @param start integer
--- @return nvelope.check.Type
local function pack_from(got, start)
  if got[start] and got[start].k == 'pack' then return got[start] end
  local rest = vim.list_slice(got, start) --[[@as nvelope.check.Pack]]
  rest.rest = got.rest
  return T.pack(rest)
end

--- @param solver nvelope.check.Solver
--- @param want nvelope.check.Pack
--- @param got nvelope.check.Pack
--- @param depth? integer
function M.infer_pack(solver, want, got, depth)
  for i, item in ipairs(want) do
    if item.k == 'var' and item.variadic and solver.vars[item] then
      return candidate(solver, item, pack_from(got, i))
    end
    local given = got[i] or got.rest
    if given then M.infer(solver, item, given, depth) end
  end
  local others = want.rest
  if not others then return end
  if others.k == 'var' and others.variadic and solver.vars[others] then
    return candidate(solver, others, pack_from(got, #want + 1))
  end
  for j = #want + 1, #got do
    M.infer(solver, others, got[j], depth)
  end
  if got.rest then M.infer(solver, others, got.rest, depth) end
end

--- The way to call `callee` that fits in the place of `want`, whatever the
--- type parameters turn out to be.
--- @param callee nvelope.check.Fn
--- @param want nvelope.check.Type
--- @param solver nvelope.check.Solver
--- @return nvelope.check.Fn
local function call_for(callee, want, solver)
  local calls = M.calls(callee)
  if #calls == 1 then return callee end
  local open = {}
  for var in pairs(solver.vars) do
    open[var] = var.variadic and T.pack { rest = T.unknown } or T.any
  end
  local wanted = M.subst(want, open) --[[@as nvelope.check.Fn]]
  for _, call in ipairs(calls) do
    if functions_fit(call, wanted) then return call end
  end
  return callee
end

--- Records what `got` says about the type parameters that `want` holds.
--- @param solver nvelope.check.Solver
--- @param want nvelope.check.Type
--- @param got nvelope.check.Type
--- @param depth? integer
function M.infer(solver, want, got, depth)
  depth = (depth or 0) + 1
  if depth > 12 or not has_vars(want) then return end
  want, got = T.force(want), T.force(got)
  if want.k == 'readonly' then return M.infer(solver, want.writable, got, depth) end
  if want.k == 'var' then
    if solver.vars[want] then candidate(solver, want, got) end
    return
  end
  if want.k == 'union' then
    local vars, rest = {}, got
    for _, member in ipairs(want.members) do
      if member.k == 'var' then
        vars[#vars + 1] = member
      else
        rest = T.filter(rest, function(part) return not M.is_sub(part, member) end)
        M.infer(solver, member, got, depth)
      end
    end
    local structured = #want.members > #vars + (T.has_nil(want) and 1 or 0)
    for _, var in ipairs(vars) do
      if rest.k ~= 'never' and not (structured and solver.found[var]) then
        M.infer(solver, var, rest, depth)
      end
    end
    return
  end
  if want.k == 'intersection' then
    for _, member in ipairs(want.members) do
      M.infer(solver, member, got, depth)
    end
    return
  end
  if got.k == 'union' then
    for _, member in ipairs(got.members) do
      if member.k ~= 'nil' then M.infer(solver, want, member, depth) end
    end
    return
  end
  if got.k == 'any' or got.k == 'table' then
    for var in pairs(solver.vars) do
      if not solver.found[var] then
        if M.mentions(want, var) then candidate(solver, var, T.any) end
      end
    end
    return
  end
  if want.k == 'array' then
    local item = M.member(got, T.integer)
    if item then M.infer(solver, want.item, item, depth) end
  elseif want.k == 'map' then
    if got.k == 'array' then
      M.infer(solver, want.key, T.integer, depth)
      M.infer(solver, want.val, got.item, depth)
    elseif got.k == 'map' then
      M.infer(solver, want.key, got.key, depth)
      M.infer(solver, want.val, got.val, depth)
    else
      for name, field in pairs(M.fields(got) or {}) do
        M.infer(solver, want.key, T.widen(T.literal(name)), depth)
        M.infer(solver, want.val, T.non_nil(field.type), depth)
      end
      for _, entry in ipairs(M.index_of(got)) do
        M.infer(solver, want.key, entry.key, depth)
        M.infer(solver, want.val, entry.val, depth)
      end
    end
  elseif want.k == 'tuple' then
    if got.k == 'tuple' then M.infer_pack(solver, want.items, got.items, depth) end
  elseif want.k == 'class' and got.k == 'class' then
    if got.decl == want.decl then
      M.infer_pack(
        solver,
        want.args --[[@as nvelope.check.Pack]],
        (
          got.writable and vim.tbl_map(function(arg) return T.readonly(arg) end, got.args)
          or got.args
        ) --[[@as nvelope.check.Pack]],
        depth
      )
      return
    end
    for _, parent in ipairs(M.parents(got)) do
      M.infer(solver, want, parent, depth)
    end
  elseif want.k == 'fn' then
    local callee = M.call_of(got)
    if not callee then return end
    callee = call_for(callee, want, solver)
    local params = { rest = callee.vararg }
    for i, param in ipairs(callee.params) do
      params[i] = param.type or T.any
    end
    for _, call in ipairs(M.required_calls(want)) do
      local wanted, given = { rest = call.vararg }, { rest = params.rest }
      for i, param in ipairs(call.params) do
        wanted[i] = param.type or T.any
      end
      for i, param in ipairs(params) do
        local at = param_at(call, #params, i)
        if at and call.after_vararg and wanted[at] then
          M.infer(solver, wanted[at], param, depth)
        else
          given[#given + 1] = param
        end
      end
      if call.after_vararg then wanted = { rest = call.vararg } end
      M.infer_pack(solver, wanted, given, depth)
    end
    local wanted_rets = want.rets and want.rets[1]
    if wanted_rets then
      for _, pack in ipairs(M.hooks.rets(callee)) do
        M.infer_pack(solver, wanted_rets, pack, depth)
      end
    end
  elseif want.k == 'shape' or (want.k == 'class' and got.k == 'shape') then
    for name, field in pairs(M.fields(want) or {}) do
      local given = M.member(got, name)
      if given and field.optional then given = T.non_nil(given) end
      if given then M.infer(solver, field.type, given, depth) end
    end
    for _, entry in ipairs(M.index_of(want)) do
      M.infer(solver, T.map(entry.key, entry.val), got, depth)
    end
  elseif want.k == 'mapped' and want.keys.k == 'keyof' and want.keys.inner.k == 'var' then
    -- `{ [K in keyof S]: F<S[K]> }` is solved in reverse, one field at a time.
    local source, val = want.keys.inner, want.val
    local fields = M.fields(got)
    if not fields then return end
    local solved = {}
    for name, field in pairs(fields) do
      local probe = T.new { k = 'var', name = source.name } --[[@as nvelope.check.Var]]
      --- @type nvelope.check.Solver
      local inner = { vars = { [probe] = true }, found = {} }
      M.infer(inner, M.replace_access(val, source, probe), field.type, depth)
      local part = inner.found[probe] and T.union(inner.found[probe]) or T.unknown
      solved[name] = { type = T.non_nil(part), optional = T.has_nil(part) or nil }
    end
    candidate(solver, source, T.new { k = 'shape', fields = solved, index = {} })
  end
end

--- @param t nvelope.check.Type
--- @param var nvelope.check.Var
--- @return boolean
function M.mentions(t, var)
  local marker = T.literal 'nvelope: mentions'
  return M.subst(t, { [var] = marker }) ~= t
end

--- `t` with each `S[K]` replaced by `with`.
--- @param t nvelope.check.Type
--- @param object nvelope.check.Type
--- @param with nvelope.check.Type
--- @return nvelope.check.Type
function M.replace_access(t, object, with)
  if t.k == 'access' and t.inner == object then return with end
  if t.writable then return T.readonly(M.replace_access(t.writable, object, with)) end
  if t.k == 'class' then
    local args = {}
    for i, arg in ipairs(t.args) do
      args[i] = M.replace_access(arg, object, with)
    end
    return T.class(t.decl, args)
  end
  if t.k == 'array' then return T.array(M.replace_access(t.item, object, with)) end
  if t.k == 'union' then
    local members = {}
    for i, member in ipairs(t.members) do
      members[i] = M.replace_access(member, object, with)
    end
    return T.union(members)
  end
  return t
end

--- One pack that holds the values of each of `packs`.
--- @param packs nvelope.check.Type[]
--- @return nvelope.check.Type
local function joined(packs)
  if #packs == 1 then return packs[1] end
  local alternatives, rests, width = {}, {}, 0
  for i, pack in ipairs(packs) do
    local items = pack.k == 'pack' and pack.items or { pack }
    alternatives[i], width = items, math.max(width, #items)
    rests[#rests + 1] = items.rest
  end
  local out = { rest = #rests > 0 and T.union(rests) or nil }
  for i = 1, width do
    out[i] = T.at(alternatives, i)
  end
  return T.pack(out)
end

--- @param solver nvelope.check.Solver
--- @return nvelope.check.Subst
function M.solve(solver)
  local map = {}
  for var in pairs(solver.vars) do
    local found = solver.found[var]
    if found and var.variadic and assert(found[1]).k == 'pack' then
      map[var] = joined(found)
    elseif found then
      map[var] = T.union(found)
    end
  end
  return map
end

return M
