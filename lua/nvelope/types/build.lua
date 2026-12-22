--- Builds the checkers of an annotation index, each class or alias the first
--- time it is resolved, with the combinators of `t`, i.e.
--- `nvelope.types.code`, which writes the Lua code that makes them.
local M = {}

--- A checker, or the code that makes one, by the combinators of `t`.
--- @alias nvelope.types.Built any

--- The class or alias `name`, built, or nil when the index has none of that
--- name. It raises `{ invalid = message }` when the type cannot be checked.
--- @alias nvelope.types.Resolve fun(name: string): nvelope.types.Built?

--- A type that cannot be checked raises `{ invalid = message }`, where the
--- message starts with the `<path>:<line>` at fault.
--- @param t table the combinators
--- @param index nvelope.types.Index
--- @param refined table<string, true> the refined classes and aliases: a refined class is checked by its predicate alone
--- @return nvelope.types.Resolve resolve, table<string, nvelope.types.Built> built each class and alias resolved so far
function M.new(t, index, refined)
  local built, building = {}, {}
  --- @type nvelope.types.Resolve
  local resolve

  --- @param where string
  --- @param message string
  --- @return never
  local function fail(where, message) error({ invalid = where .. ': ' .. message }, 0) end

  --- A class or alias that a type names, which is built first so that its
  --- problems surface where it is named, or nil when the index has none.
  --- @param name string
  --- @return nvelope.types.Built?
  local function reference(name)
    if not building[name] and not resolve(name) then return nil end
    return t.ref(name)
  end

  --- @param read nvelope.types.Type
  --- @param where string
  --- @param context string such as `field 'mode' of my.Opts: `
  --- @return nvelope.types.Built
  local function type_of(read, where, context)
    --- @param message string
    --- @return never
    local function fail_here(message) return fail(where, context .. message) end
    --- @param part nvelope.types.Type
    --- @return nvelope.types.Built
    local function build(part) return type_of(part, where, context) end

    if read.kind == 'invalid' then fail_here(read.message) end
    if read.kind == 'literal' then return t.literal(read.value) end
    if read.kind == 'array' then return t.array(build(read.item)) end
    if read.kind == 'optional' then return t.optional(build(read.inner)) end
    if read.kind == 'union' then return t.union(unpack(vim.tbl_map(build, read.members))) end
    if read.kind == 'tuple' then
      local items = vim.tbl_map(build, read.items)
      return t.record(read.text, items, { exact = true })
    end
    if read.kind == 'table' then
      local fields, index_field = {}, {}
      for _, field in ipairs(read.fields) do
        local checker = build(field.type)
        if field.key_type then
          index_field = { key = build(field.key_type), value = checker }
        else
          fields[assert(field.key)] = field.optional and t.optional(checker) or checker
        end
      end
      return t.record(read.text, fields, index_field)
    end
    -- Only calling a function shows what it takes and returns.
    if read.kind == 'function' then return t.builtin 'function' end
    if read.kind ~= 'name' then
      fail_here(("cannot check '%s': %s types are not supported"):format(read.text, read.kind))
    end

    local named = read
    if named.name == 'Readonly' and named.args and #named.args == 1 then
      return build(named.args[1])
    end
    if named.args then
      if named.name ~= 'table' or #named.args ~= 2 then
        fail_here(("cannot check '%s': generic types are not supported"):format(read.text))
      end
      local key, value = unpack(vim.tbl_map(build, named.args))
      return t.record(read.text, {}, { key = key, value = value })
    end
    return t.builtin(named.name)
      or reference(named.name)
      or fail_here(("unknown type '%s'"):format(named.name))
  end

  --- Adds the fields of `class` and then of its parents to `fields`; a field
  --- the class declares hides a parent's field of that name.
  --- @param name string
  --- @param class nvelope.types.Class
  --- @param fields table<any, nvelope.types.Built>
  --- @param seen table<string, true>
  --- @return { key: nvelope.types.Built, value: nvelope.types.Built }? index the `[K]: V` field
  local function collect(name, class, fields, seen)
    seen[name] = true
    local index_field
    for _, field in ipairs(class.fields) do
      local label = field.key_type and '[' .. field.key_type.text .. ']' or tostring(field.key)
      local context = ("field '%s' of %s: "):format(label, name)
      local checker = type_of(field.type, field.where, context)
      if field.key_type then
        index_field = { key = type_of(field.key_type, field.where, context), value = checker }
      elseif fields[assert(field.key)] == nil then
        fields[assert(field.key)] = field.optional and t.optional(checker) or checker
      end
    end
    for _, parent in ipairs(class.parents) do
      local parent_class = index.classes[parent.text]
      if parent_class and not seen[parent.text] then
        index_field = index_field or collect(parent.text, parent_class, fields, seen)
      elseif not parent_class and not t.builtin(parent.text) then
        fail(class.where, ("parent '%s' of %s: unknown class"):format(parent.text, name))
      end
    end
    return index_field
  end

  --- @param name string
  --- @param class nvelope.types.Class
  local function class_checker(name, class)
    if #class.type_params > 0 then
      fail(class.where, name .. ' is generic, and generic classes cannot be checked')
    end
    for _, modifier in ipairs(class.modifiers) do
      if modifier ~= 'exact' then
        fail(
          class.where,
          ('%s (%s): only the (exact) modifier can be checked'):format(name, modifier)
        )
      end
    end
    local fields = {}
    local index_field = collect(name, class, fields, {}) or {}
    return t.record(name, fields, {
      exact = #class.modifiers > 0,
      key = index_field.key,
      value = index_field.value,
    })
  end

  --- @param name string
  --- @param alias nvelope.types.Alias
  local function alias_checker(name, alias)
    if #alias.type_params > 0 then
      fail(alias.where, name .. ' is generic, and generic aliases cannot be checked')
    end
    if #alias.types == 0 then fail(alias.where, ('alias %s: it has no type'):format(name)) end
    local members = {}
    for i, read in ipairs(alias.types) do
      members[i] = type_of(read, alias.where, ('alias %s: '):format(name))
    end
    return #members == 1 and members[1] or t.union(unpack(members))
  end

  function resolve(name)
    if built[name] then return built[name] end
    local class, alias = index.classes[name], index.aliases[name]
    if not class and not alias then return nil end
    if refined[name] and class then
      built[name] = t.refined(name)
      return built[name]
    end
    building[name] = true
    local ok, checker
    if class then
      ok, checker = pcall(class_checker, name, class)
    elseif alias then
      ok, checker = pcall(alias_checker, name, alias)
    end
    building[name] = nil
    if ok and refined[name] then checker = t.refined(name, checker) end
    if not ok then error(checker, 0) end
    built[name] = checker
    return checker
  end

  return resolve, built
end

return M
