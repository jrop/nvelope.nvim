--- Writes the classes and aliases of an annotation index as the source of a
--- registry's entries: one `nvelope.types.lib` combinator call per type, as
--- `['my.Opts'] = t.class('my.Opts', { name = t.string() })`.
local M = {}

--- @class nvelope.types.Failure
--- @field where? string `<path>:<line>` of the annotation at fault
--- @field message string

--- @param where? string
--- @param message string
--- @return never
local function fail(where, message) error({ where = where, message = message }, 0) end

--- @param failure nvelope.types.Failure
--- @return string
local function failure_text(failure)
  if failure.where then return failure.where .. ': ' .. failure.message end
  return failure.message
end

--- @param text string
--- @return string
local function quote(text)
  return "'" .. text:gsub("[\\'\n]", { ['\\'] = '\\\\', ["'"] = "\\'", ['\n'] = '\\n' }) .. "'"
end

local KEYWORDS = {
  ['and'] = true,
  ['break'] = true,
  ['do'] = true,
  ['else'] = true,
  ['elseif'] = true,
  ['end'] = true,
  ['false'] = true,
  ['for'] = true,
  ['function'] = true,
  ['goto'] = true,
  ['if'] = true,
  ['in'] = true,
  ['local'] = true,
  ['nil'] = true,
  ['not'] = true,
  ['or'] = true,
  ['repeat'] = true,
  ['return'] = true,
  ['then'] = true,
  ['true'] = true,
  ['until'] = true,
  ['while'] = true,
}

--- @param key string|number|boolean
--- @return string
local function key_code(key)
  if type(key) == 'string' and key:match '^[%a_][%w_]*$' and not KEYWORDS[key] then return key end
  if type(key) == 'string' then return '[' .. quote(key) .. ']' end
  return '[' .. tostring(key) .. ']'
end

--- @param value string|number|boolean
--- @return string
local function literal_code(value)
  if type(value) == 'string' then return 't.literal ' .. quote(value) end
  return ('t.literal(%s)'):format(tostring(value))
end

local BUILTINS = {
  any = 't.any()',
  unknown = 't.unknown()',
  ['nil'] = "t['nil']()",
  boolean = 't.boolean()',
  number = 't.number()',
  integer = 't.integer()',
  string = 't.string()',
  table = 't.table()',
  ['function'] = 't.fun()',
  thread = 't.thread()',
  userdata = 't.userdata()',
  lightuserdata = 't.lightuserdata()',
}

--- @param text string
--- @param pos integer
--- @return integer
local function skip(text, pos) return text:find('%S', pos) or #text + 1 end

--- @param text string
--- @param pos integer
--- @return (string|number|boolean)? value, string? source, integer pos
local function read_literal(text, pos)
  local quote_char = text:sub(pos, pos)
  if quote_char == '"' or quote_char == "'" then
    local stop = text:find(quote_char, pos + 1, true)
    if not stop then return nil, nil, pos end
    return text:sub(pos + 1, stop - 1), text:sub(pos, stop), stop + 1
  end
  local number = text:match('^%-?%d+%.?%d*', pos)
  if number then return tonumber(number), number, pos + #number end
  local word = text:match('^[%a_][%w_%.]*', pos)
  if word == 'true' or word == 'false' then return word == 'true', word, pos + #word end
  return nil, nil, pos
end

--- @param type_text string a field's type, which may end in a description
--- @return (string|number|boolean)? value the one value the type accepts, if it is a literal
local function literal_of(type_text)
  local value, source, pos = read_literal(type_text, skip(type_text, 1))
  if not source then return nil end
  local after = type_text:match('^%s*(.)', pos)
  if after == '|' or after == '?' or after == '[' then return nil end
  return value
end

--- The code of a union whose classes each declare one field as a different
--- literal, as `t.tagged('kind', { circle = ref 'my.Circle', ... })`, or nil.
--- @param classes table<string, nvelope.types.Class>
--- @param members string[] the code of each alternative
--- @return string?
local function tagged(classes, members)
  local variants = {}
  for _, member in ipairs(members) do
    local name = member:match "^ref '([%w_%.]+)'$"
    local class = name and classes[name]
    if not class then return nil end
    local literals = {}
    for _, field in ipairs(class.fields) do
      if field.key ~= nil then literals[field.key] = literal_of(field.type) end
    end
    variants[#variants + 1] = { code = member, literals = literals }
  end

  --- @param key string|number
  --- @return string?
  local function code_by(key)
    local seen, parts = {}, {}
    for _, variant in ipairs(variants) do
      local value = variant.literals[key]
      if value == nil or seen[value] then return nil end
      seen[value] = true
      parts[#parts + 1] = ('%s = %s'):format(key_code(value), variant.code)
    end
    table.sort(parts)
    local key_text = type(key) == 'string' and quote(key) or tostring(key)
    return ('t.tagged(%s, { %s })'):format(key_text, table.concat(parts, ', '))
  end

  local keys = vim.tbl_keys(variants[1].literals)
  table.sort(keys, function(a, b) return tostring(a) < tostring(b) end)
  for _, key in ipairs(keys) do
    local code = code_by(key)
    if code then return code end
  end
  return nil
end

--- @class nvelope.types.Reader
--- @field text string the whole type
--- @field pos integer
--- @field lookup fun(name: string, args?: string[], text?: string): string the code of a named type
--- @field classes table<string, nvelope.types.Class>
--- @field fail fun(message: string): never

--- @param r nvelope.types.Reader
--- @param message string
--- @return never
local function syntax_error(r, message)
  return r.fail(("cannot read type '%s': %s"):format(r.text, message))
end

--- @param r nvelope.types.Reader
--- @return string
local function char(r) return r.text:sub(r.pos, r.pos) end

--- @param r nvelope.types.Reader
local function skip_space(r) r.pos = skip(r.text, r.pos) end

--- @type fun(r: nvelope.types.Reader, first_only?: boolean): string
local read_union

--- @param r nvelope.types.Reader at `fun`
--- @return string
local function read_fun(r)
  local start = r.pos
  r.pos = r.pos + 3
  local depth = 0
  repeat
    local ch = char(r)
    if ch == '' then syntax_error(r, "expected ')' to close fun(") end
    if ch == '(' then depth = depth + 1 end
    if ch == ')' then depth = depth - 1 end
    r.pos = r.pos + 1
  until depth == 0
  local colon = skip(r.text, r.pos)
  if r.text:sub(colon, colon) == ':' then
    local returns = {
      text = r.text,
      pos = skip(r.text, colon + 1),
      lookup = function() return 't.any()' end,
      classes = {},
      fail = r.fail,
    }
    read_union(returns, true)
    r.pos = returns.pos
  end
  return ('t.fun(%s)'):format(quote((r.text:sub(start, r.pos - 1):gsub('%s+$', ''))))
end

--- @param r nvelope.types.Reader at `{`
--- @return string
local function read_shape(r)
  local fields, index = {}, nil
  r.pos = skip(r.text, r.pos + 1)
  while char(r) ~= '}' do
    local key, optional, key_type = nil, false, nil
    if char(r) == '[' then
      r.pos = skip(r.text, r.pos + 1)
      key_type = read_union(r)
      skip_space(r)
      if char(r) ~= ']' then syntax_error(r, "expected ']' after an index type") end
      r.pos = r.pos + 1
    else
      local name = r.text:match('^[%a_][%w_]*', r.pos)
      if not name then syntax_error(r, 'expected a field name') end
      key, r.pos = name, r.pos + #name
      if char(r) == '?' then
        optional, r.pos = true, r.pos + 1
      end
    end
    skip_space(r)
    if char(r) ~= ':' then syntax_error(r, "expected ':' after a field name") end
    r.pos = skip(r.text, r.pos + 1)
    local code = read_union(r)
    if key_type then
      index = key_type .. ', ' .. code
    else
      fields[#fields + 1] = ('%s = %s'):format(
        key_code(key --[[@as string]]),
        optional and 't.optional(' .. code .. ')' or code
      )
    end
    skip_space(r)
    if char(r) == ',' then r.pos = skip(r.text, r.pos + 1) end
    if char(r) == '' then syntax_error(r, "expected '}'") end
  end
  r.pos = r.pos + 1
  table.sort(fields)
  local shape = '{ ' .. table.concat(fields, ', ') .. ' }'
  if #fields == 0 then shape = '{}' end
  if index then return ('t.shape(%s, %s)'):format(shape, index) end
  return ('t.shape(%s)'):format(shape)
end

--- @param r nvelope.types.Reader
--- @param close string
--- @return string[]
local function read_list(r, close)
  local items = {}
  repeat
    skip_space(r)
    items[#items + 1] = read_union(r)
    skip_space(r)
    local ch = char(r)
    if ch ~= ',' and ch ~= close then syntax_error(r, ("expected ',' or '%s'"):format(close)) end
    r.pos = r.pos + 1
  until ch == close
  return items
end

--- @param r nvelope.types.Reader
--- @return string
local function read_primary(r)
  local ch = char(r)
  if ch == '(' then
    r.pos = skip(r.text, r.pos + 1)
    local inner = read_union(r)
    skip_space(r)
    if char(r) ~= ')' then syntax_error(r, "expected ')'") end
    r.pos = r.pos + 1
    return inner
  end
  local value, source, after = read_literal(r.text, r.pos)
  if source then
    r.pos = after
    return literal_code(value --[[@as string|number|boolean]])
  end
  if ch == '"' or ch == "'" then syntax_error(r, 'expected ' .. ch .. ' to close a string') end
  if ch == '{' then return read_shape(r) end
  if ch == '[' then
    r.pos = r.pos + 1
    return ('t.tuple(%s)'):format(table.concat(read_list(r, ']'), ', '))
  end
  local start = r.pos
  local name = r.text:match('^[%a_][%w_%.]*', start)
  if not name then syntax_error(r, 'expected a type') end
  if name == 'fun' and r.text:sub(start + 3, start + 3) == '(' then return read_fun(r) end
  r.pos = start + #name
  if char(r) ~= '<' then return r.lookup(name) end
  r.pos = r.pos + 1
  local args = read_list(r, '>')
  return r.lookup(name, args, r.text:sub(start, r.pos - 1))
end

--- @param r nvelope.types.Reader
--- @return string
local function read_postfix(r)
  local code = read_primary(r)
  while true do
    if r.text:sub(r.pos, r.pos + 1) == '[]' then
      code, r.pos = ('t.array(%s)'):format(code), r.pos + 2
    elseif char(r) == '?' then
      code, r.pos = ('t.optional(%s)'):format(code), r.pos + 1
    else
      return code
    end
  end
end

--- @param classes table<string, nvelope.types.Class>
--- @param members string[]
--- @return string
local function union_code(classes, members)
  if #members == 1 then return members[1] end
  return tagged(classes, members) or ('t.union(%s)'):format(table.concat(members, ', '))
end

function read_union(r, first_only)
  local members = { read_postfix(r) }
  while not first_only do
    local bar = skip(r.text, r.pos)
    if r.text:sub(bar, bar) ~= '|' then break end
    r.pos = skip(r.text, bar + 1)
    if r.pos > #r.text then syntax_error(r, "expected a type after '|'") end
    members[#members + 1] = read_postfix(r)
  end
  return union_code(r.classes, members)
end

--- @class nvelope.types.Generator
--- @field index nvelope.types.Index
--- @field refs table<string, true> the classes and aliases the entry being written names

--- @param g nvelope.types.Generator
--- @param text string a type, which may end in a description
--- @param where string
--- @param prefix string such as `field 'mode' of my.Opts: `
--- @return string
local function type_code(g, text, where, prefix)
  --- @param message string
  --- @return never
  local function fail_here(message) return fail(where, prefix .. message) end

  --- @param name string
  --- @param args? string[]
  --- @param written? string
  --- @return string
  local function lookup(name, args, written)
    if args then
      if name == 'table' and #args == 2 then return ('t.table(%s, %s)'):format(args[1], args[2]) end
      fail_here(("cannot check '%s': generic types are not supported"):format(written))
    end
    if BUILTINS[name] then return BUILTINS[name] end
    if g.index.classes[name] or g.index.aliases[name] or g.index.enums[name] then
      g.refs[name] = true
      return ('ref %s'):format(quote(name))
    end
    error({ where = where, message = prefix .. ("unknown type '%s'"):format(name) }, 0)
  end

  return read_union {
    text = text,
    pos = skip(text, 1),
    lookup = lookup,
    classes = g.index.classes,
    fail = fail_here,
  }
end

--- @param g nvelope.types.Generator
--- @param name string
--- @param class nvelope.types.Class
--- @param seen table<string, true>
--- @param fields table<any, string> the code of each field, by key
--- @return string? index the code of the key and value types of a `[K]: V` field
local function collect_fields(g, name, class, seen, fields)
  seen[name] = true
  local index
  for _, field in ipairs(class.fields) do
    local prefix = ("field '%s' of %s: "):format(field.key or '[' .. field.key_type .. ']', name)
    local code = type_code(g, field.type, field.where, prefix)
    if field.key_type then
      index = ('key = %s, value = %s'):format(
        type_code(g, field.key_type, field.where, prefix),
        code
      )
    elseif fields[field.key] == nil then
      fields[field.key] = field.optional and ('t.optional(%s)'):format(code) or code
    end
  end
  for _, parent in ipairs(class.parents) do
    local parent_class = g.index.classes[parent]
    if not seen[parent] and parent_class then
      index = collect_fields(g, parent, parent_class, seen, fields) or index
    elseif not parent_class and not BUILTINS[parent] then
      fail(class.where, ("parent '%s' of %s: unknown class"):format(parent, name))
    end
  end
  return index
end

--- @param g nvelope.types.Generator
--- @param name string
--- @param class nvelope.types.Class
--- @return string
local function class_code(g, name, class)
  if class.generic then
    fail(class.where, name .. ' is generic, and generic classes cannot be checked')
  end
  local options = {}
  for _, modifier in ipairs(class.modifiers) do
    if modifier ~= 'exact' then
      fail(
        class.where,
        ('%s (%s): only the (exact) modifier can be checked'):format(name, modifier)
      )
    end
    options[1] = 'exact = true'
  end
  local fields = {}
  local index = collect_fields(g, name, class, {}, fields)
  if index then options[#options + 1] = index end
  local keys = vim.tbl_keys(fields)
  table.sort(keys, function(a, b) return tostring(a) < tostring(b) end)
  local lines = {}
  for _, key in ipairs(keys) do
    lines[#lines + 1] = ('      %s = %s,'):format(key_code(key), fields[key])
  end
  local body = #lines == 0 and '{}' or '{\n' .. table.concat(lines, '\n') .. '\n    }'
  local tail = #options == 0 and '' or ', { ' .. table.concat(options, ', ') .. ' }'
  return ('t.class(%s, %s%s)'):format(quote(name), body, tail)
end

--- @param g nvelope.types.Generator
--- @param name string
--- @param alias nvelope.types.Alias
--- @return string
local function alias_code(g, name, alias)
  local prefix = ('alias %s: '):format(name)
  if alias.generic then
    fail(alias.where, name .. ' is generic, and generic aliases cannot be checked')
  end
  if #alias.types == 0 then fail(alias.where, prefix .. 'it has no type') end
  local members = {}
  for i, text in ipairs(alias.types) do
    members[i] = type_code(g, text, alias.where, prefix)
  end
  return ('t.alias(%s, %s)'):format(quote(name), union_code(g.index.classes, members))
end

--- @param index nvelope.types.Index
--- @param name string
--- @return string? code, string? problem, table<string, true> refs
local function entry(index, name)
  local g = { index = index, refs = {} }
  local ok, result = pcall(function()
    if index.classes[name] then return class_code(g, name, index.classes[name]) end
    if index.aliases[name] then return alias_code(g, name, index.aliases[name]) end
    local enum = index.enums[name]
    if not enum.values then fail(enum.where, name .. ': ' .. enum.problem) end
    local members = {}
    for i, value in ipairs(enum.values) do
      members[i] = literal_code(value)
    end
    return ('t.alias(%s, %s)'):format(quote(name), union_code(index.classes, members))
  end)
  if ok then return result, nil, g.refs end
  if type(result) ~= 'table' then error(result, 0) end
  return nil, failure_text(result), g.refs
end

--- The source of a table of the entries `names` reach, each `['<name>'] =
--- <code>`, and why each name in `names` cannot be checked. An entry that
--- cannot be written is `t.invalid(<why>)`. Without `names`, every class,
--- alias, and enum.
--- @param index nvelope.types.Index
--- @param names? string[]
--- @return string source, table<string, string> problems
function M.source(index, names)
  if not names then
    names = vim.tbl_keys(index.classes)
    vim.list_extend(names, vim.tbl_keys(index.aliases))
    for name in pairs(index.enums) do
      if not index.classes[name] and not index.aliases[name] then names[#names + 1] = name end
    end
  end
  local codes, own, refs, problems = {}, {}, {}, {}
  local pending = vim.list_extend({}, names)
  while #pending > 0 do
    local name = table.remove(pending)
    if refs[name] == nil and (index.classes[name] or index.aliases[name] or index.enums[name]) then
      codes[name], own[name], refs[name] = entry(index, name)
      vim.list_extend(pending, vim.tbl_keys(refs[name]))
    end
  end

  --- @param name string
  --- @param seen table<string, true>
  --- @return string?
  local function problem(name, seen)
    if own[name] or seen[name] then return own[name] end
    seen[name] = true
    local used_names = vim.tbl_keys(refs[name])
    table.sort(used_names)
    for _, used in ipairs(used_names) do
      local found = problem(used, seen)
      if found then return found end
    end
    return nil
  end

  for _, name in ipairs(names) do
    if refs[name] then
      problems[name] = problem(name, {})
    else
      problems[name] = ("unknown class or alias '%s'"):format(name)
    end
  end
  local reached = vim.tbl_keys(refs)
  table.sort(reached)
  local lines = {}
  for _, name in ipairs(reached) do
    local code = codes[name] or ('t.invalid(%s)'):format(quote(own[name]))
    lines[#lines + 1] = ('    [%s] = %s,'):format(quote(name), code)
  end
  return '{\n' .. table.concat(lines, '\n') .. '\n  }', problems
end

--- Every entry of `index`, made with the combinators of `t`.
--- @param t table the `nvelope.types.lib` module
--- @param ref nvelope.types.Ref
--- @param index nvelope.types.Index
--- @return table<string, nvelope.types.Checker>
function M.entries(t, ref, index)
  local source = M.source(index)
  local chunk = assert(loadstring('local t, ref = ...\nreturn ' .. source, '=types'))
  return chunk(t, ref)
end

return M
