--- Reads the LuaCATS classes, aliases, and enums that Lua sources declare.
local M = {}

--- @class nvelope.types.Field
--- @field key? string|number the field's name or literal key; nil for an index field
--- @field key_type? string the key type of an index field, such as `string` in `[string]`
--- @field type string the text from the field's type on, which may end in a description
--- @field optional boolean
--- @field where string `<path>:<line>`

--- @class nvelope.types.Class
--- @field generic boolean
--- @field modifiers string[] such as `exact` in `---@class (exact) Name`
--- @field parents string[]
--- @field fields nvelope.types.Field[]
--- @field where string

--- @class nvelope.types.Alias
--- @field generic boolean
--- @field types string[] one text per alternative, each of which may end in a description
--- @field where string

--- @class nvelope.types.Enum
--- @field values? (string|number|boolean)[] what the enum accepts, in source order
--- @field problem? string why the values cannot be read
--- @field where string

--- @class nvelope.types.Index
--- @field classes table<string, nvelope.types.Class>
--- @field aliases table<string, nvelope.types.Alias>
--- @field enums table<string, nvelope.types.Enum>

--- @class nvelope.types.Source
--- @field path string below the source root, which errors name
--- @field src string

local ACCESS = { private = true, protected = true, public = true, package = true }

--- @param src string
--- @param pos integer
--- @return integer?
local function past_long_bracket(src, pos)
  local level = src:match('^%[(=*)%[', pos)
  if not level then return nil end
  local _, stop = src:find(']' .. level .. ']', pos + #level + 2, true)
  return (stop or #src) + 1
end

--- @param src string
--- @param quote string
--- @param pos integer just past the opening quote
--- @return integer
local function past_string(src, quote, pos)
  local stop_chars = '[\\' .. quote .. '\n]'
  while true do
    local at = src:find(stop_chars, pos)
    if not at then return #src + 1 end
    if src:sub(at, at) ~= '\\' then return at + 1 end
    pos = at + 2
  end
end

--- @class nvelope.types.Comment
--- @field line integer
--- @field text string after the `--`
--- @field stop integer the position of the newline that ends it

--- @param src string
--- @return nvelope.types.Comment[]
local function leading_line_comments(src)
  local found = {}
  local pos, line, counted = 1, 1, 1
  while true do
    local at = src:find('[%-\'"%[]', pos)
    if not at then return found end
    local ch = src:sub(at, at)
    if ch == '[' then
      pos = past_long_bracket(src, at) or at + 1
    elseif ch ~= '-' then
      pos = past_string(src, ch, at + 1)
    elseif src:sub(at + 1, at + 1) ~= '-' then
      pos = at + 1
    else
      local block_end = past_long_bracket(src, at + 2)
      if block_end then
        pos = block_end
      else
        local eol = src:find('\n', at, true) or #src + 1
        local _, newlines = src:sub(counted, at):gsub('\n', '')
        line, counted = line + newlines, at + 1
        local line_start = at
        while line_start > 1 and src:sub(line_start - 1, line_start - 1) ~= '\n' do
          line_start = line_start - 1
        end
        if src:sub(line_start, at - 1):match '^%s*$' then
          found[#found + 1] = { line = line, text = src:sub(at + 2, eol - 1), stop = eol }
        end
        pos = eol
      end
    end
  end
end

--- @param text string
--- @return string? name, string rest
local function read_name(text)
  local name, rest = text:match '^([%a_][%w_%.]*)(.*)$'
  return name, rest or text
end

--- @param text string
--- @param open '['|'<'
--- @param close ']'|'>'
--- @return string? inner, string rest
local function balanced(text, open, close)
  local depth = 0
  for i = 1, #text do
    local ch = text:sub(i, i)
    if ch == open then
      depth = depth + 1
    elseif ch == close then
      depth = depth - 1
      if depth == 0 then return text:sub(2, i - 1), text:sub(i + 1) end
    end
  end
  return nil, text
end

--- @param src string
--- @param pos integer
--- @return integer the position of the first token at or after `pos`
local function skip_space(src, pos)
  while true do
    pos = src:find('%S', pos) or #src + 1
    if src:sub(pos, pos + 1) ~= '--' then return pos end
    pos = past_long_bracket(src, pos + 2) or (src:find('\n', pos, true) or #src) + 1
  end
end

--- @param src string
--- @param pos integer
--- @return (string|number|boolean)? value, integer pos past the literal
local function read_literal(src, pos)
  local quote = src:sub(pos, pos)
  --- @type integer?
  local stop
  if quote == '"' or quote == "'" then
    stop = past_string(src, quote, pos + 1)
  elseif src:match('^%[=*%[', pos) then
    stop = past_long_bracket(src, pos)
  else
    local word = src:match('^%-?%s*[%w_%.]+', pos)
    if not word then return nil, pos end
    stop = pos + #word
  end
  local chunk = stop and loadstring('return ' .. src:sub(pos, stop - 1))
  if not stop or not chunk then return nil, pos end
  setfenv(chunk, {})
  local ok, value = pcall(chunk)
  local kind = type(value)
  if not ok or (kind ~= 'string' and kind ~= 'number' and kind ~= 'boolean') then
    return nil, pos
  end
  return value, stop
end

--- The values, or with `(key)` the keys, of the table that the statement at
--- `pos` assigns, such as `local Mode = { N = 'n', V = 'v' }`.
--- @param src string
--- @param pos integer
--- @param keys boolean
--- @return (string|number|boolean)[]? values, string? problem
local function read_enum(src, pos, keys)
  pos = skip_space(src, pos)
  local _, open = src:find('^local%s+[%a_][%w_]*%s*=%s*{', pos)
  if not open then
    _, open = src:find('^[%a_][%w_%.]*%s*=%s*{', pos)
  end
  if not open then return nil, 'it is not followed by the assignment of a table' end
  local values, index = {}, 0
  pos = skip_space(src, open + 1)
  while src:sub(pos, pos) ~= '}' do
    local key, value
    local _, name_end, name = src:find('^([%a_][%w_]*)%s*=', pos)
    if name_end and src:sub(name_end + 1, name_end + 1) ~= '=' then
      key, pos = name, name_end + 1
    elseif src:sub(pos, pos) == '[' then
      key, pos = read_literal(src, skip_space(src, pos + 1))
      local _, key_end = src:find('^%]%s*=', skip_space(src, pos))
      if key == nil or not key_end then return nil, 'a key of its table is not a literal' end
      pos = key_end + 1
    else
      index = index + 1
      key = index
    end
    value, pos = read_literal(src, skip_space(src, pos))
    if value == nil then
      return nil, ("the value of '%s' is not a literal"):format(tostring(key))
    end
    values[#values + 1] = keys and key or value
    pos = skip_space(src, pos)
    local separator = src:sub(pos, pos)
    if separator == ',' or separator == ';' then
      pos = skip_space(src, pos + 1)
    elseif separator ~= '}' then
      return nil, "its table is not a list of 'key = literal' fields"
    end
  end
  if #values == 0 then return nil, 'its table is empty' end
  return values
end

--- @param text string after `@field`
--- @param where string
--- @return nvelope.types.Field?
local function read_field(text, where)
  local word, after = text:match '^(%a+)%s+(.*)$'
  if word and ACCESS[word] and after then text = after end
  --- @type nvelope.types.Field
  local field = { type = '', optional = false, where = where }
  local quoted_key, quoted_rest = text:match '^%[%s*"([^"]*)"%s*%](.*)$'
  if not quoted_key then
    quoted_key, quoted_rest = text:match "^%[%s*'([^']*)'%s*%](.*)$"
  end
  local number_key, number_rest = text:match '^%[%s*(%-?%d+)%s*%](.*)$'
  local rest = ''
  if quoted_key then
    field.key, rest = quoted_key, quoted_rest or ''
  elseif number_key then
    field.key, rest = tonumber(number_key), number_rest or ''
  elseif text:sub(1, 1) == '[' then
    local inner, after_key = balanced(text, '[', ']')
    if not inner then return nil end
    field.key_type, rest = inner, after_key
  else
    local name, after_name = read_name(text)
    if not name then return nil end
    field.key, rest = name, after_name
    if rest:sub(1, 1) == '?' then
      field.optional, rest = true, rest:sub(2)
    end
  end
  field.type = rest:match '^%s*(.-)%s*$' or ''
  return field
end

--- @param text string after `@class`
--- @param where string
--- @return string? name, nvelope.types.Class class
local function read_class(text, where)
  local class = { generic = false, modifiers = {}, parents = {}, fields = {}, where = where }
  local modifiers, after = text:match '^%(([^)]*)%)%s*(.*)$'
  if modifiers then
    for modifier in modifiers:gmatch '[%a_]+' do
      class.modifiers[#class.modifiers + 1] = modifier
    end
    text = after or text
  end
  local name, rest = read_name(text)
  if rest:sub(1, 1) == '<' then
    class.generic = true
    rest = select(2, balanced(rest, '<', '>'))
  end
  local parents = rest:match '^%s*:%s*(.*)$'
  while parents do
    local parent, after_parent = read_name(parents)
    if not parent then break end
    if after_parent:sub(1, 1) == '<' then
      local args
      args, after_parent = balanced(after_parent, '<', '>')
      parent = parent .. '<' .. (args or '') .. '>'
    end
    class.parents[#class.parents + 1] = parent
    parents = after_parent:match '^%s*,%s*(.*)$'
  end
  return name, class
end

--- @param index nvelope.types.Index
--- @param name string
--- @param class nvelope.types.Class
--- @return nvelope.types.Class
local function merge_class(index, name, class)
  local known = index.classes[name]
  if not known then
    index.classes[name] = class
    return class
  end
  known.generic = known.generic or class.generic
  vim.list_extend(known.modifiers, class.modifiers)
  vim.list_extend(known.parents, class.parents)
  return known
end

--- Fields belong to the class
--- above them in the same run of comment lines, and `---|` lines to the alias.
--- @param index nvelope.types.Index
--- @param source nvelope.types.Source
local function scan_source(index, source)
  local class, alias
  local previous = 0
  for _, comment in ipairs(leading_line_comments(source.src)) do
    if comment.line ~= previous then
      class, alias = nil, nil
    end
    previous = comment.line + 1
    local where = source.path .. ':' .. comment.line
    local body = comment.text:match '^%-%s*(.*)$'
    if not body then
      class, alias = nil, nil
    elseif body:match '^@class%s' then
      local name, read = read_class(body:match '^@class%s+(.*)$' or '', where)
      class = name and merge_class(index, name, read) or nil
      alias = nil
    elseif body:match '^@field%s' then
      local field = class and read_field(body:match '^@field%s+(.*)$' or '', where)
      if class and field then class.fields[#class.fields + 1] = field end
    elseif body:match '^@alias%s' then
      local name, rest = read_name(body:match '^@alias%s+(.*)$' or '')
      class, alias = nil, nil
      if name and not index.aliases[name] then
        local generic = rest:sub(1, 1) == '<'
        if generic then rest = select(2, balanced(rest, '<', '>')) end
        local first = rest:match '^%s*(.-)%s*$'
        alias = { generic = generic, types = first ~= '' and { first } or {}, where = where }
        index.aliases[name] = alias
      end
    elseif body:match '^|' then
      if alias then alias.types[#alias.types + 1] = body:match '^|[>+]?%s*(.-)%s*$' end
    elseif body:match '^@enum%s' then
      local rest = body:match '^@enum%s+(.*)$' or ''
      local keys = rest:match '^%(key%)%s*' ~= nil
      local name = read_name(rest:gsub('^%(key%)%s*', ''))
      if name and not index.enums[name] then
        local values, problem = read_enum(source.src, comment.stop, keys)
        index.enums[name] = { values = values, problem = problem, where = where }
      end
      class, alias = nil, nil
    end
  end
end

--- The annotations of `sources`, read in path order, so the first declaration
--- of an alias or enum wins wherever the sources come from.
--- @param sources nvelope.types.Source[]
--- @return nvelope.types.Index
function M.scan(sources)
  local sorted = {}
  for i, source in ipairs(sources) do
    sorted[i] = source
  end
  table.sort(sorted, function(a, b) return a.path < b.path end)
  local index = { classes = {}, aliases = {}, enums = {} }
  for _, source in ipairs(sorted) do
    scan_source(index, source)
  end
  return index
end

--- The annotations of every Lua file under `root`, except the generated
--- development modules in `<name>/vendor/nvl/`.
--- @param root string
--- @return nvelope.types.Index
function M.scan_tree(root)
  local sources = {}
  for rel, kind in vim.fs.dir(root, { depth = 100 }) do
    if kind == 'file' and rel:sub(-4) == '.lua' and not rel:match '^[^/]+/vendor/nvl/' then
      local file = io.open(root .. '/' .. rel, 'rb')
      if file then
        sources[#sources + 1] = { path = rel, src = file:read '*a' }
        file:close()
      end
    end
  end
  return M.scan(sources)
end

return M
