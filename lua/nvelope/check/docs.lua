local syntax = require 'nvelope.types.syntax'

--- Reads the annotation comments of a source, and finds which line of code
--- each one is about.
local M = {}

--- @class nvelope.check.DocClass
--- @field name string
--- @field params nvelope.types.TypeParam[]
--- @field parents nvelope.types.Type[]
--- @field fields { key?: any, key_type?: nvelope.types.Type, optional: boolean, type: nvelope.types.Type }[]
--- @field overloads nvelope.types.Type[]
--- @field operators { name: string, operand?: nvelope.types.Type, result: nvelope.types.Type }[]

--- @class nvelope.check.DocReturn
--- @field type nvelope.types.Type
--- @field name? string

--- One run of comment lines.
--- @class nvelope.check.Doc
--- @field classes nvelope.check.DocClass[]
--- @field aliases { name: string, params: nvelope.types.TypeParam[], types: nvelope.types.Type[] }[]
--- @field enum? { name: string, keys: boolean }
--- @field generics nvelope.types.TypeParam[]
--- @field params table<string, { type: nvelope.types.Type, optional: boolean }>
--- @field returns nvelope.check.DocReturn[]
--- @field return_overloads nvelope.check.DocReturn[][]
--- @field return_cast? { name: string, type: nvelope.types.Type }
--- @field overloads nvelope.types.Type[]
--- @field types nvelope.types.Type[]
--- @field casts { name: string, sign: string, type?: nvelope.types.Type }[]
--- @field tparams? nvelope.check.Var[] the resolved `generics`
--- @field vars? table<string, nvelope.check.Type>
--- @field has_signature boolean whether a tag describes a function

--- @class nvelope.check.Block
--- @field src string
--- @field start integer
--- @field stop integer
--- @field line integer the line of the first comment
--- @field doc? nvelope.check.Doc

--- @class nvelope.check.SourceDocs
--- @field before table<integer, nvelope.check.Block> by the line below the block
--- @field trailing table<integer, nvelope.check.Block> by the line that the comment ends
--- @field blocks nvelope.check.Block[]
--- @field casts table<integer, nvelope.types.Type> `--[[@as T]]` by where the code before it stops
--- @field switches { line: integer, off: boolean, codes: table<string, true> }[]
--- @field disabled_at table<integer, table<string, true>> by line

--- @param src string
--- @param pattern string
--- @param pos integer
--- @return integer?
local function after(src, pattern, pos)
  local start, stop = src:find(pattern, pos)
  return start and stop and stop + 1
end

local ACCESS = { private = true, protected = true, public = true, package = true }

--- @class nvelope.check.BlockReader
--- @field src string
--- @field doc nvelope.check.Doc
--- @field class? nvelope.check.DocClass
--- @field alias? table
--- @field consumed integer where the last type that was read stops
local Reader = {}
Reader.__index = Reader

--- @param pos integer
--- @return nvelope.types.Type
--- @return integer next_pos
function Reader:type(pos)
  local read, next_pos = syntax.parse(self.src, pos)
  self.consumed = next_pos
  return read, next_pos
end

--- @param pos integer
--- @return nvelope.types.TypeParam[]
--- @return integer next_pos
function Reader:type_params(pos)
  local params, next_pos = syntax.type_params(self.src, pos)
  self.consumed = next_pos
  return params, next_pos
end

--- @param pos integer
--- @return nvelope.check.DocReturn[]
function Reader:list(pos)
  local out = {}
  local next_pos = pos --- @type integer?
  while next_pos do
    local read, stop = self:type(next_pos)
    local name = self.src:match('^[ \t]+([%a_][%w_]*)', stop)
      or self.src:match('^[ \t]*(%.%.%.)', stop)
    out[#out + 1] = { type = read, name = name }
    next_pos = after(self.src, '^[ \t]*[%w_]*[ \t]*,[ \t]*', stop)
  end
  return out
end

--- @param pos integer
--- @return string?
--- @return nvelope.types.TypeParam[]
--- @return integer
function Reader:generic_name(pos)
  pos = after(self.src, '^%b()[ \t]*', pos) or pos
  local name = self.src:match('^[%a_][%w_%.]*%*?', pos)
  if not name then return nil, {}, pos end
  pos = pos + #name
  if self.src:sub(pos, pos) ~= '<' then return name, {}, pos end
  local params, close = self:type_params(pos + 1)
  return name, params, after(self.src, '^[ \t]*>', close) or close
end

--- @param pos integer
function Reader:field(pos)
  local class = self.class
  if not class then return end
  local access = self.src:match('^%a+', pos)
  if ACCESS[access] then pos = after(self.src, '^%a+[ \t]+', pos) or pos end
  local name = self.src:match('^[%a_][%w_%.]*', pos)
  if name then
    pos = pos + #name
    local optional = self.src:sub(pos, pos) == '?'
    local read = self:type(after(self.src, '^%??[ \t]*', pos) or pos)
    table.insert(class.fields, { key = name, optional = optional, type = read })
    return
  end
  if self.src:sub(pos, pos) ~= '[' then return end
  local key, close = self:type(pos + 1)
  local optional = self.src:match('^[ \t]*%]%?', close) ~= nil
  local read = self:type(after(self.src, '^[ \t]*%]%??[ \t]*', close) or close)
  local literal = key.kind == 'literal' and key.value or nil
  table.insert(class.fields, {
    key = literal,
    key_type = literal == nil and key or nil,
    optional = optional,
    type = read,
  })
end

--- @param pos integer
function Reader:cast(pos)
  local name = self.src:match('^[%w_%.]+', pos)
  if not name then return end
  local type_pos = after(self.src, '^[%w_%.]+[ \t]+', pos)
  while type_pos do
    local sign, nilable = self.src:match('^([+-])(%??)', type_pos)
    local stop --- @type integer
    if nilable == '?' then
      table.insert(self.doc.casts, { name = name, sign = sign })
      stop = type_pos + 2
    else
      local read
      read, stop = self:type(type_pos + #(sign or ''))
      table.insert(self.doc.casts, { name = name, sign = sign or '', type = read })
    end
    type_pos = after(self.src, '^[ \t]*,[ \t]*', stop)
  end
end

--- @type table<string, fun(self: nvelope.check.BlockReader, pos: integer)>
local TAGS = {
  class = function(self, pos)
    local name, params, rest = self:generic_name(pos)
    if not name then return end
    local colon = after(self.src, '^[ \t]*:[ \t]*', rest)
    local parents = {}
    for i, parent in ipairs(colon and self:list(colon) or {}) do
      parents[i] = parent.type
    end
    self.alias = nil
    self.class = {
      name = name,
      params = params,
      parents = parents,
      fields = {},
      overloads = {},
      operators = {},
    }
    table.insert(self.doc.classes, self.class)
  end,
  alias = function(self, pos)
    local name, params, rest = self:generic_name(pos)
    if not name then return end
    self.class = nil
    local alias = { name = name, params = params, types = {} }
    self.alias = alias
    table.insert(self.doc.aliases, alias)
    local type_pos = after(self.src, '^[ \t]*%f[^ \t\r\n]', rest)
    if type_pos then alias.types[1] = self:type(type_pos) end
  end,
  enum = function(self, pos)
    local keys = self.src:match('^%(key%)', pos) ~= nil
    local name = self:generic_name(pos)
    if name then self.doc.enum = { name = name, keys = keys } end
  end,
  field = Reader.field,
  cast = Reader.cast,
  generic = function(self, pos) vim.list_extend(self.doc.generics, (self:type_params(pos))) end,
  param = function(self, pos)
    local name, mark = self.src:match('^([%w_%.]+)(%??)', pos)
    if not name then return end
    self.doc.has_signature = true
    local type_pos = after(self.src, '^[%w_%.]+%??[ \t]+%f[^ \t\r\n]', pos)
    if not type_pos then return end
    self.doc.params[name] = { type = self:type(type_pos), optional = mark == '?' }
  end,
  ['return'] = function(self, pos)
    self.doc.has_signature = true
    vim.list_extend(self.doc.returns, self:list(pos))
  end,
  return_overload = function(self, pos) table.insert(self.doc.return_overloads, self:list(pos)) end,
  return_cast = function(self, pos)
    local name = self.src:match('^[%w_]+', pos)
    local type_pos = after(self.src, '^[%w_]+[ \t]+', pos)
    if name and type_pos then self.doc.return_cast = { name = name, type = self:type(type_pos) } end
  end,
  overload = function(self, pos)
    local read = self:type(pos)
    table.insert(self.class and self.class.overloads or self.doc.overloads, read)
  end,
  operator = function(self, pos)
    local name = self.src:match('^%a+', pos)
    if not (name and self.class) then return end
    local operand = after(self.src, '^%a+%(%f[^()]', pos)
    local result = after(self.src, '^%a+%b():[ \t]*', pos)
      or after(self.src, '^%a+[ \t]*:[ \t]*', pos)
    if not result then return end
    table.insert(self.class.operators, {
      name = name,
      operand = operand and self:type(operand) or nil,
      result = self:type(result),
    })
  end,
  type = function(self, pos)
    for _, read in ipairs(self:list(pos)) do
      table.insert(self.doc.types, read.type)
    end
  end,
}

--- @param block nvelope.check.Block
--- @return nvelope.check.Doc
function M.parse(block)
  if block.doc then return block.doc end
  local doc = {
    classes = {},
    aliases = {},
    generics = {},
    params = {},
    returns = {},
    return_overloads = {},
    overloads = {},
    types = {},
    casts = {},
    has_signature = false,
  }
  block.doc = doc
  local src = block.src
  local self = setmetatable({ src = src, doc = doc, consumed = 0 }, Reader)
  local pos = block.start
  while pos <= block.stop do
    local line_end = src:find('\n', pos, true) or #src + 1
    if pos >= self.consumed then
      local tag, tag_end = src:match('^[ \t]*%-%-%-[ \t]*@([%a_]+)[ \t]*()', pos)
      if TAGS[tag] then
        TAGS[tag](self, tag_end)
      elseif self.alias then
        local alternative = after(src, '^[ \t]*%-%-%-[ \t]*|[>+]?[ \t]*', pos)
        if alternative then table.insert(self.alias.types, (self:type(alternative))) end
      end
    end
    pos = line_end + 1
  end
  return doc
end

--- @param list string
--- @return table<string, true>
local function codes(list)
  local out = {}
  for name in list:gmatch '[%a_][%w_-]*' do
    out[name] = true
  end
  return out
end

--- @param out nvelope.check.SourceDocs
--- @param line integer
--- @param text string
local function suppression(out, line, text)
  local action, list = text:match '@diagnostic[ \t]+([%a-]+)[ \t]*:?[ \t]*([%w_, \t-]*)'
  if not action then return end
  local named = codes(list or '')
  if not next(named) then named['*'] = true end
  if action == 'disable' then
    table.insert(out.switches, { line = line, off = true, codes = named })
  elseif action == 'enable' then
    table.insert(out.switches, { line = line, off = false, codes = named })
  elseif action == 'disable-next-line' or action == 'disable-line' then
    local at = action == 'disable-line' and line or line + 1
    out.disabled_at[at] = vim.tbl_extend('force', out.disabled_at[at] or {}, named)
  end
end

--- Whether comments turn off the findings called `code` on `line`.
--- @param docs nvelope.check.SourceDocs
--- @param line integer
--- @param code string
--- @return boolean
function M.is_disabled(docs, line, code)
  local at = docs.disabled_at[line]
  if at and (at['*'] or at[code]) then return true end
  local off = false
  for _, switch in ipairs(docs.switches) do
    if switch.line > line then break end
    if switch.codes['*'] or switch.codes[code] then off = switch.off end
  end
  return off
end

--- @param src string
--- @return nvelope.check.SourceDocs
function M.read(src)
  local out =
    { before = {}, trailing = {}, blocks = {}, casts = {}, switches = {}, disabled_at = {} }
  local line, pos = 1, 1
  local open --- @type nvelope.check.Block?
  local comment = 0 --- @type integer? the next annotation at or after `pos`
  while pos <= #src do
    local stop = (src:find('\n', pos, true) or #src + 1) - 1
    if src:find('^[ \t]*%-%-%-', pos) then
      if not open then
        open = { src = src, start = pos, stop = stop, line = line }
        out.blocks[#out.blocks + 1] = open
      end
      open.stop = stop
      if src:find('^[ \t]*%-%-%-[ \t]*@diagnostic', pos) then
        suppression(out, line, src:sub(pos, stop))
      end
    else
      -- A cast is about the code that follows, also after a blank line.
      local carried = open
        and src:find('^%s*$', pos) == nil
        and src:sub(pos, stop):find '%S' == nil
        and src:sub(open.start, open.stop):find '@cast' ~= nil
      if open and not carried then
        out.before[line] = open
        open = nil
      end
      if comment and comment < pos then comment = src:find('%-%-%-[ \t]*@', pos) end
      if comment and comment <= stop then
        out.trailing[line] = { src = src, start = comment, stop = stop, line = line }
        suppression(out, line, src:sub(comment, stop))
      end
    end
    pos = stop + 2
    line = line + 1
  end
  for start, type_pos in src:gmatch '()%-%-[%-%[=]*[ \t]*@as[ \t]+()' do
    local before = start - 1
    while src:find('^%s', before) do
      before = before - 1
    end
    out.casts[before] = (syntax.parse(src, type_pos))
  end
  return out
end

return M
