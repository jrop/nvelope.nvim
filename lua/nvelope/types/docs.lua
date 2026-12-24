local Lexer = require 'nvelope.parser.lexer'
local syntax = require 'nvelope.types.syntax'

--- Reads the annotation comments of a source, and finds which line of code
--- each one is about. Everything that needs an annotation reads it from here:
--- the lexer finds the comments, so text in a string never counts as one.
local M = {}

--- One comment that holds an annotation, or a `---` line of text.
--- @class nvelope.types.Comment
--- @field start integer
--- @field stop integer
--- @field line integer
--- @field column integer
--- @field tag? string such as `param` in `--- @param x string`
--- @field pos integer where the text after the tag starts

--- @class nvelope.types.DocField
--- @field line integer
--- @field key? string|number|boolean the field's name or literal key; nil for an index field
--- @field key_type? nvelope.types.Type the type of an index field's keys, such as `string` in `[string]`
--- @field optional boolean
--- @field type nvelope.types.Type

--- @class nvelope.types.DocClass
--- @field name string
--- @field line integer
--- @field modifiers string[] such as `exact` in `---@class (exact) Name`
--- @field params nvelope.types.TypeParam[]
--- @field parents nvelope.types.Type[]
--- @field fields nvelope.types.DocField[]
--- @field overloads nvelope.types.Type[]
--- @field operators { name: string, operand?: nvelope.types.Type, result: nvelope.types.Type }[]

--- @class nvelope.types.DocReturn
--- @field type nvelope.types.Type
--- @field name? string

--- An example is `--- @cast x string, -nil`, which has two steps.
--- @class nvelope.types.DocCast
--- @field name string
--- @field start integer where its name starts
--- @field comment nvelope.types.Comment
--- @field steps { sign: string, type?: nvelope.types.Type }[]

--- One run of comment lines.
--- @class nvelope.types.DocAlias
--- @field name string
--- @field line integer
--- @field params nvelope.types.TypeParam[]
--- @field types nvelope.types.Type[] its alternatives

--- @class nvelope.types.Doc
--- @field classes nvelope.types.DocClass[]
--- @field aliases nvelope.types.DocAlias[]
--- @field enum? { name: string, keys: boolean }
--- @field generics nvelope.types.TypeParam[]
--- @field params table<string, { type: nvelope.types.Type, optional: boolean }>
--- @field returns nvelope.types.DocReturn[]
--- @field return_overloads nvelope.types.DocReturn[][]
--- @field return_cast? { name: string, type: nvelope.types.Type }
--- @field overloads nvelope.types.Type[]
--- @field types nvelope.types.Type[]
--- @field casts nvelope.types.DocCast[]
--- @field param_names { name: string, start: integer }[] in the order of the tags
--- @field tparams? nvelope.check.Var[] the resolved `generics`
--- @field vars? table<string, nvelope.check.Type>
--- @field has_signature boolean whether a tag describes a function
--- @field as? nvelope.types.Type
--- @field module? string
--- @field is_private boolean
--- @field is_async boolean whether the function may suspend the coroutine that calls it
--- @field intrinsic? { name: string, start: integer } what the checker computes in place of what the annotations say, such as `append`
--- @field shares_name? string the parameter that names something for the whole session, such as an augroup
--- @field runs_code? boolean whether the function runs other code, which it does not name, before it returns
--- @field writes? string[] the parameters whose table the function may change: it changes the first one that a call gives
--- @field written nvelope.types.Type[] every type in the comments, in source order
--- @field type_params nvelope.types.TypeParam[] every type parameter that a tag declares

--- @class nvelope.types.Block
--- @field src string
--- @field comments nvelope.types.Comment[]
--- @field start integer
--- @field stop integer
--- @field line integer the line of the first comment
--- @field doc? nvelope.types.Doc

--- A comment such as `--[[@as T]]`.
--- @class nvelope.types.InlineCast
--- @field type nvelope.types.Type
--- @field comment nvelope.types.Comment

--- @class nvelope.types.SourceDocs
--- @field lexer Lexer
--- @field comments nvelope.types.Comment[]
--- @field definable table<string, true> each dotted name that the source may define
--- @field blocks nvelope.types.Block[] in source order; a comment beside code is a block of its own
--- @field before table<integer, nvelope.types.Block> by the line below the block
--- @field trailing table<integer, nvelope.types.Block> by the line that the comment ends
--- @field casts table<integer, nvelope.types.InlineCast> by where the code before the comment stops

--- @param src string
--- @param pattern string
--- @param pos integer
--- @return integer?
local function after(src, pattern, pos)
  local start, stop = src:find(pattern, pos)
  return start and stop and stop + 1
end

local ACCESS = { private = true, protected = true, public = true, package = true }

--- The place of a byte, in the shape of a node that a finding can be about.
--- @param source nvelope.types.SourceDocs
--- @param offset integer
--- @return { start: integer, stop: integer, line: integer, column: integer }
function M.position(source, offset)
  local line, column = source.lexer:position(offset)
  return { start = offset, stop = offset, line = line, column = column }
end

--- The edit that removes a comment, with its line when nothing else is on it.
--- @param src string
--- @param comment { start: integer, stop: integer }
--- @return Edit
function M.without_comment(src, comment)
  local start, stop = comment.start, comment.stop
  while src:find('^[ \t]', start - 1) and start > 1 do
    start = start - 1
  end
  local owns_line = start == 1 or src:sub(start - 1, start - 1) == '\n'
  if owns_line and src:sub(stop + 1, stop + 1) == '\n' then stop = stop + 1 end
  return { start = start, stop = stop, text = '' }
end

--- @class nvelope.types.BlockReader
--- @field src string
--- @field doc nvelope.types.Doc
--- @field comment nvelope.types.Comment the one that is being read
--- @field class? nvelope.types.DocClass
--- @field alias? nvelope.types.DocAlias
--- @field consumed integer where the last type that was read stops
local Reader = {}
Reader.__index = Reader

--- @param pos integer
--- @return nvelope.types.Type
--- @return integer next_pos
function Reader:type(pos)
  local read, next_pos = syntax.parse(self.src, pos)
  self.consumed = next_pos
  table.insert(self.doc.written, read)
  return read, next_pos
end

--- @param pos integer
--- @return nvelope.types.TypeParam[]
--- @return integer next_pos
function Reader:type_params(pos)
  local params, next_pos = syntax.type_params(self.src, pos)
  self.consumed = next_pos
  for _, param in ipairs(params) do
    table.insert(self.doc.type_params, param)
    if param.bound then table.insert(self.doc.written, param.bound) end
  end
  return params, next_pos
end

--- @param pos integer
--- @return nvelope.types.DocReturn[]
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

--- The parents in `: A, B`, which follow the name of a class.
--- @param pos integer
--- @return nvelope.types.Type[]
function Reader:parents(pos)
  local colon = after(self.src, '^[ \t]*:[ \t]*', pos)
  local parents = {}
  for i, parent in ipairs(colon and self:list(colon) or {}) do
    parents[i] = parent.type
  end
  return parents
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
    table.insert(
      class.fields,
      { line = self.comment.line, key = name, optional = optional, type = read }
    )
    return
  end
  if self.src:sub(pos, pos) ~= '[' then return end
  local key, close = self:type(pos + 1)
  local optional = self.src:match('^[ \t]*%]%?', close) ~= nil
  local read = self:type(after(self.src, '^[ \t]*%]%??[ \t]*', close) or close)
  local literal = key.kind == 'literal' and key.value or nil
  table.insert(class.fields, {
    line = self.comment.line,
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
  local steps = {}
  table.insert(self.doc.casts, { name = name, start = pos, comment = self.comment, steps = steps })
  local type_pos = after(self.src, '^[%w_%.]+[ \t]+', pos)
  while type_pos do
    local sign, nilable = self.src:match('^([+-])(%??)', type_pos)
    local stop --- @type integer
    if nilable == '?' then
      table.insert(steps, { sign = sign })
      stop = type_pos + 2
    else
      local read
      read, stop = self:type(type_pos + #(sign or ''))
      table.insert(steps, { sign = sign or '', type = read })
    end
    type_pos = after(self.src, '^[ \t]*,[ \t]*', stop)
  end
end

--- @type table<string, fun(self: nvelope.types.BlockReader, pos: integer)>
local TAGS = {
  class = function(self, pos)
    local name, params, rest = self:generic_name(pos)
    if not name then return end
    local modifiers = {}
    for modifier in (self.src:match('^%b()', pos) or ''):gmatch '[%a_]+' do
      modifiers[#modifiers + 1] = modifier
    end
    self.alias = nil
    self.class = {
      name = name,
      line = self.comment.line,
      modifiers = modifiers,
      params = params,
      parents = self:parents(rest),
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
    local alias = { name = name, line = self.comment.line, params = params, types = {} }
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
    table.insert(self.doc.param_names, { name = name, start = pos })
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
    local operand_pos = after(self.src, '^%a+%(%f[^()]', pos)
    local result_pos = after(self.src, '^%a+%b():[ \t]*', pos)
      or after(self.src, '^%a+[ \t]*:[ \t]*', pos)
    if not name or not result_pos then return end
    local operand = operand_pos and self:type(operand_pos) or nil
    local operator = { name = name, operand = operand, result = self:type(result_pos) }
    if self.class then table.insert(self.class.operators, operator) end
  end,
  as = function(self, pos) self.doc.as = self:type(pos) end,
  module = function(self, pos) self.doc.module = self.src:match('^[\'"]([^\'"]+)', pos) end,
  private = function(self) self.doc.is_private = true end,
  intrinsic = function(self, pos)
    local name = self.src:match('^[%w_%.]+', pos)
    if name then self.doc.intrinsic = { name = name, start = pos } end
  end,
  shares_name = function(self, pos)
    local name = self.src:match('^[%w_]+', pos)
    if not name then return end
    self.doc.shares_name = name
    table.insert(self.doc.param_names, { name = name, start = pos })
  end,
  runs_code = function(self) self.doc.runs_code = true end,
  writes = function(self, pos)
    local next_pos = pos --- @type integer?
    while next_pos do
      local name = self.src:match('^[%w_]+', next_pos)
      if not name then return end
      self.doc.writes = self.doc.writes or {}
      table.insert(self.doc.writes, name)
      table.insert(self.doc.param_names, { name = name, start = next_pos })
      next_pos = after(self.src, '^[%w_]+[ \t]+or[ \t]+', next_pos)
    end
  end,
  async = function(self)
    self.doc.has_signature = true
    self.doc.is_async = true
  end,
  type = function(self, pos)
    for _, read in ipairs(self:list(pos)) do
      table.insert(self.doc.types, read.type)
    end
  end,
}

--- @param src string
--- @param comment nvelope.types.Comment
--- @return nvelope.types.BlockReader
local function reader(src, comment)
  --- @type nvelope.types.Doc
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
    param_names = {},
    has_signature = false,
    is_private = false,
    is_async = false,
    written = {},
    type_params = {},
  }
  return setmetatable({ src = src, doc = doc, comment = comment, consumed = 0 }, Reader)
end

--- @param block nvelope.types.Block
--- @return nvelope.types.Doc
function M.parse(block)
  if block.doc then return block.doc end
  local self = reader(block.src, assert(block.comments[1]))
  block.doc = self.doc
  for _, comment in ipairs(block.comments) do
    -- A type can continue on the lines below its tag.
    if comment.start >= self.consumed then
      self.comment = comment
      local read_tag = TAGS[comment.tag]
      if read_tag then
        read_tag(self, comment.pos)
      elseif self.alias then
        local alternative = after(self.src, '^|[>+]?[ \t]*', comment.pos)
        if alternative then table.insert(self.alias.types, (self:type(alternative))) end
      end
    end
  end
  return self.doc
end

local DECLARES = { class = true, alias = true, enum = true }

--- The types that comments declare, by name only, which is much less work than
--- to parse them.
--- @param src string
--- @param comments nvelope.types.Comment[]
--- @return { name: string, parents: nvelope.types.Type[] }[]
function M.declarations(src, comments)
  local out = {}
  for _, comment in ipairs(comments) do
    if DECLARES[comment.tag] then
      local self = reader(src, comment)
      local name, _, rest = self:generic_name(comment.pos)
      local parents = comment.tag == 'class' and self:parents(rest) or {}
      if name then out[#out + 1] = { name = name, parents = parents } end
    end
  end
  return out
end

--- Every type that a source writes, and the names of every type parameter that
--- it declares.
--- @param source nvelope.types.SourceDocs
--- @return nvelope.types.Type[] types, table<string, true> params
function M.written(source)
  local types, params = {}, {} --- @type nvelope.types.Type[], table<string, true>
  for _, block in ipairs(source.blocks) do
    local doc = M.parse(block)
    vim.list_extend(types, doc.written)
    for _, param in ipairs(doc.type_params) do
      params[param.name] = true
    end
  end
  syntax.each(types, function(node)
    if node.kind == 'mapped' then params[node.name] = true end
    for _, param in ipairs(node.kind == 'function' and node.type_params or {}) do
      params[param.name] = true
    end
  end)
  return types, params
end

--- @param src string
--- @param token Token
--- @return nvelope.types.Comment? comment nil when it is a plain comment
--- @return boolean is_line whether it is a `---` comment, not `--[[@…]]`
local function comment_of(src, token)
  local is_line = src:find('^%-%-%-', token.start) ~= nil
  local body = after(src, is_line and '^%-%-%-[ \t]*' or '^%-%-%[=*%[[ \t]*%f[@]', token.start)
  if not body then return nil, false end
  local tag, pos = src:match('^@([%a_]+)[ \t]*()', body)
  local comment = {
    start = token.start,
    stop = token.stop,
    line = token.line,
    column = token.column,
    tag = tag,
    pos = pos or body,
  }
  return comment, is_line
end

--- Whether only spaces are between two places of a source.
--- @param src string
--- @param from integer
--- @param to integer
--- @return boolean
local function is_blank(src, from, to) return src:sub(from, to):find '%S' == nil end

--- @param src string
--- @param comment nvelope.types.Comment
--- @return nvelope.types.Block
local function block_of(src, comment)
  return {
    src = src,
    comments = { comment },
    start = comment.start,
    stop = comment.stop,
    line = comment.line,
  }
end

--- Whether a comment line belongs to the block above it. A cast is about the
--- code that follows, also after a blank line.
--- @param block nvelope.types.Block
--- @param comment nvelope.types.Comment
--- @param has_cast boolean
--- @return boolean
local function continues(block, comment, has_cast)
  if not is_blank(block.src, block.stop + 1, comment.start - 1) then return false end
  return has_cast or comment.line == assert(block.comments[#block.comments]).line + 1
end

--- @param block nvelope.types.Block
--- @return boolean
local function casts_variable(block)
  for _, comment in ipairs(block.comments) do
    if comment.tag == 'cast' then return true end
  end
  return false
end

--- @param src string
--- @return nvelope.types.SourceDocs
function M.read(src)
  local lexer = Lexer.new(src)
  local comments, definable = lexer:outline()
  --- @type nvelope.types.SourceDocs
  local out = {
    lexer = lexer,
    comments = {},
    definable = definable,
    blocks = {},
    before = {},
    trailing = {},
    casts = {},
  }
  local lines = {} --- @type nvelope.types.Block[] the runs of comments that own their lines

  --- @param comment nvelope.types.Comment
  local function add_line(comment)
    table.insert(out.comments, comment)
    local above = lines[#lines]
    if above and continues(above, comment, casts_variable(above)) then
      table.insert(above.comments, comment)
      above.stop = comment.stop
      return
    end
    local block = block_of(src, comment)
    table.insert(lines, block)
    table.insert(out.blocks, block)
  end

  --- @param comment nvelope.types.Comment
  --- @param is_line boolean
  local function add_beside_code(comment, is_line)
    table.insert(out.comments, comment)
    local block = block_of(src, comment)
    table.insert(out.blocks, block)
    if is_line and comment.tag then out.trailing[comment.line] = block end
    local cast = comment.tag == 'as' and M.parse(block).as
    if not cast then return end
    local code = comment.start - 1
    while src:find('^%s', code) do
      code = code - 1
    end
    out.casts[code] = { type = cast, comment = comment }
  end

  for _, token in ipairs(comments) do
    local comment, is_line = comment_of(src, token)
    local owns_line = is_blank(src, token.start - token.column + 1, token.start - 1)
    if comment and is_line and owns_line then
      add_line(comment)
    elseif comment then
      add_beside_code(comment, is_line)
    end
  end
  for _, block in ipairs(lines) do
    local code = casts_variable(block) and src:find('%S', block.stop + 1)
    local below = assert(block.comments[#block.comments]).line + 1
    out.before[code and lexer:position(code) or below] = block
  end
  return out
end

return M
