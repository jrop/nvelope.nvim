local Lexer = require 'nvelope.parser.lexer'
local syntax = require 'nvelope.types.syntax'
local token_module = require 'nvelope.parser.token'

--- Reads the LuaCATS annotations of Lua sources, from their `---` comments and
--- their `--[[@as T]]` casts.
local M = {}

local TokenKind = token_module.TokenKind

--- @class nvelope.types.Field
--- @field key? string|number|boolean the field's name or literal key; nil for an index field
--- @field key_type? nvelope.types.Type the type of an index field's keys, such as `string` in `[string]`
--- @field type nvelope.types.Type
--- @field optional boolean
--- @field where string `<path>:<line>`

--- @class nvelope.types.Class
--- @field type_params nvelope.types.TypeParam[]
--- @field modifiers string[] such as `exact` in `---@class (exact) Name`
--- @field parents nvelope.types.Type[]
--- @field fields nvelope.types.Field[]
--- @field where string

--- @class nvelope.types.Alias
--- @field type_params nvelope.types.TypeParam[]
--- @field types nvelope.types.Type[] one per alternative
--- @field where string

--- @class nvelope.types.Source
--- @field path string below the source root, which errors name
--- @field src string

--- @class nvelope.types.ReadSource: nvelope.types.Source
--- @field types nvelope.types.Type[] every type that an annotation writes, in source order
--- @field type_params table<string, true> every type parameter that the source declares

--- @class nvelope.types.Index
--- @field classes table<string, nvelope.types.Class>
--- @field aliases table<string, nvelope.types.Alias>
--- @field sources nvelope.types.ReadSource[]

--- The types that a source can name without a declaration: LuaCATS's own, and
--- those of the standard library stubs that emmylua carries.
local BUILTIN = {}
for _, name in ipairs {
  'any',
  'bool',
  'boolean',
  'debuglib.DebugInfo',
  'ffi.VLA*',
  'ffi.VLS*',
  'ffi.cb*',
  'ffi.cdata*',
  'ffi.cdecl*',
  'ffi.ct*',
  'ffi.ctype*',
  'ffi.namespace*',
  'file',
  'file*',
  'function',
  'int',
  'integer',
  'lightuserdata',
  'metatable',
  'never',
  'nil',
  'number',
  'Readonly',
  'self',
  'string',
  'string.buffer',
  'table',
  'thread',
  'Trace',
  'type',
  'unknown',
  'userdata',
  'void',
} do
  BUILTIN[name] = true
end

local ACCESS = { private = true, protected = true, public = true, package = true }

--- Where the text that matches `pattern` at `pos` ends, or nil when none does.
--- @param src string
--- @param pattern string
--- @param pos integer
--- @return integer?
local function after(src, pattern, pos)
  local start, stop = src:find(pattern, pos)
  return start and stop and stop + 1
end

--- The comments that hold annotations, in source order.
--- @param src string
--- @return Token[]
local function annotation_comments(src)
  local lexer, comments = Lexer.new(src), {}
  repeat
    local token = lexer:next()
    for _, trivia in ipairs { token.leading, token.trailing } do
      for _, comment in ipairs(trivia) do
        if comment.text:match '^%-%-%-' or comment.text:match '^%-%-%[=*%[[ \t]*@' then
          comments[#comments + 1] = comment
        end
      end
    end
  until token.kind == TokenKind.EOF
  return comments
end

--- @class nvelope.types.Scanner
--- @field src string
--- @field source nvelope.types.ReadSource
--- @field index nvelope.types.Index
local Scanner = {}
Scanner.__index = Scanner

--- @param pos integer
--- @return nvelope.types.Type
--- @return integer next_pos
function Scanner:type(pos)
  local read, next_pos = syntax.parse(self.src, pos)
  table.insert(self.source.types, read)
  syntax.each(read, function(node)
    if node.kind == 'mapped' then
      self.source.type_params[node.name] = true
    elseif node.kind == 'function' then
      for _, param in ipairs(node.type_params) do
        self.source.type_params[param.name] = true
      end
    end
  end)
  return read, next_pos
end

--- The types from `pos` on, separated by commas. Each may have a name after
--- it, as in `@return string? name, integer count`.
--- @param pos integer
--- @return nvelope.types.Type[]
function Scanner:types(pos)
  local types = {}
  local next_pos = pos --- @type integer?
  while next_pos do
    types[#types + 1], pos = self:type(next_pos)
    next_pos = after(self.src, '^[ \t]*[%w_]*[ \t]*,[ \t]*', pos)
  end
  return types
end

--- @param pos integer
--- @return nvelope.types.TypeParam[]
--- @return integer next_pos
function Scanner:type_params(pos)
  local params, next_pos = syntax.type_params(self.src, pos)
  for _, param in ipairs(params) do
    self.source.type_params[param.name] = true
    if param.bound then table.insert(self.source.types, param.bound) end
  end
  return params, next_pos
end

--- A dotted name at `pos`, and its type parameters in angle brackets.
--- @param pos integer
--- @return string? name
--- @return nvelope.types.TypeParam[] type_params
--- @return integer next_pos
function Scanner:generic_name(pos)
  local name = self.src:match('^[%a_][%w_%.]*', pos)
  if not name then return nil, {}, pos end
  pos = pos + #name
  if self.src:sub(pos, pos) ~= '<' then return name, {}, pos end
  local params, close = self:type_params(pos + 1)
  return name, params, after(self.src, '^[ \t]*>', close) or close
end

--- A class declared again, here or in another file, adds to the first one.
--- @param pos integer
--- @param where string
--- @return nvelope.types.Class?
function Scanner:class(pos, where)
  local modifiers = self.src:match('^%b()', pos)
  local name, type_params, rest =
    self:generic_name(modifiers and after(self.src, '^%b()[ \t]*', pos) or pos)
  if not name then return nil end
  local colon = after(self.src, '^[ \t]*:[ \t]*', rest)
  local class = self.index.classes[name]
  if not class then
    class = { type_params = type_params, modifiers = {}, parents = {}, fields = {}, where = where }
    self.index.classes[name] = class
  end
  for modifier in (modifiers or ''):gmatch '[%a_]+' do
    table.insert(class.modifiers, modifier)
  end
  if #class.type_params == 0 then class.type_params = type_params end
  if colon then vim.list_extend(class.parents, self:types(colon)) end
  return class
end

--- @param pos integer
--- @param where string
--- @return nvelope.types.Field?
function Scanner:field(pos, where)
  if ACCESS[self.src:match('^%a+', pos)] then pos = after(self.src, '^%a+[ \t]+', pos) or pos end
  local name = self.src:match('^[%a_][%w_%.]*', pos)
  if name then
    pos = pos + #name
    local optional = self.src:sub(pos, pos) == '?'
    local type_pos = after(self.src, '^%??[ \t]*', pos) or pos
    return { key = name, optional = optional, type = self:type(type_pos), where = where }
  end
  if self.src:sub(pos, pos) ~= '[' then return nil end
  local key, close = self:type(pos + 1)
  local optional = self.src:match('^[ \t]*%]%?', close) ~= nil
  local type_pos = after(self.src, '^[ \t]*%]%??[ \t]*', close) or close
  local field = { optional = optional, type = self:type(type_pos), where = where }
  if key.kind == 'literal' then
    field.key = key.value
  else
    field.key_type = key
  end
  return field
end

--- The first declaration of an alias wins.
--- @param pos integer
--- @param where string
--- @return nvelope.types.Alias?
function Scanner:alias(pos, where)
  local name, type_params, rest = self:generic_name(pos)
  if not name then return nil end
  local alias = { type_params = type_params, types = {}, where = where }
  local type_pos = after(self.src, '^[ \t]*%f[^ \t\r\n]', rest)
  if type_pos then alias.types[1] = self:type(type_pos) end
  self.index.aliases[name] = self.index.aliases[name] or alias
  return alias
end

--- The tags whose types only need to be read, each with where they start.
--- @type table<string, fun(self: nvelope.types.Scanner, pos: integer)>
local TYPE_TAGS = {
  param = function(self, pos)
    local type_pos = after(self.src, '^[%w_%.]+%??[ \t]+%f[^ \t\r\n]', pos)
    if type_pos then self:type(type_pos) end
  end,
  cast = function(self, pos)
    local type_pos = after(self.src, '^[%w_%.]+[ \t]+', pos)
    while type_pos do
      local next_pos = after(self.src, '^[+-]%?', type_pos)
      if not next_pos then
        next_pos = select(2, self:type(after(self.src, '^[+-]', type_pos) or type_pos))
      end
      type_pos = after(self.src, '^[ \t]*,[ \t]*', next_pos)
    end
  end,
  operator = function(self, pos)
    local operand = after(self.src, '^%a+%(%f[^()]', pos)
    if operand then self:type(operand) end
    local result = after(self.src, '^%a+%b():[ \t]*', pos)
    if result then self:type(result) end
  end,
  type = Scanner.types,
  ['return'] = Scanner.types,
  overload = Scanner.type,
  as = Scanner.type,
  generic = Scanner.type_params,
}

--- A `@field` belongs to the class, and a `---|` line to the alias, that the
--- same run of comment lines declares.
function Scanner:scan()
  local class, alias = nil, nil --- @type nvelope.types.Class?, nvelope.types.Alias?
  local last_line = 0
  for _, comment in ipairs(annotation_comments(self.src)) do
    if comment.line ~= last_line + 1 then
      class, alias = nil, nil
    end
    last_line = comment.line
    local where = self.source.path .. ':' .. comment.line
    local body = after(self.src, '^%-%-[%-%[=]*[ \t]*', comment.start) or comment.start
    local tag = self.src:match('^@([%a_]+)', body)
    local pos = after(self.src, '^@[%a_]+[ \t]*', body) or body
    local alternative = after(self.src, '^|[>+]?[ \t]*', body)
    if tag == 'class' then
      class, alias = self:class(pos, where), nil
    elseif tag == 'alias' then
      class, alias = nil, self:alias(pos, where)
    elseif tag == 'field' and class then
      class.fields[#class.fields + 1] = self:field(pos, where)
    elseif TYPE_TAGS[tag] then
      TYPE_TAGS[tag](self, pos)
    elseif alternative and alias then
      alias.types[#alias.types + 1] = self:type(alternative)
    end
  end
end

--- @param sources nvelope.types.Source[]
--- @return nvelope.types.Index
function M.scan(sources)
  local sorted = vim.list_extend({}, sources)
  table.sort(sorted, function(a, b) return a.path < b.path end)
  local index = { classes = {}, aliases = {}, sources = {} } --- @type nvelope.types.Index
  for _, source in ipairs(sorted) do
    local read = { path = source.path, src = source.src, types = {}, type_params = {} }
    table.insert(index.sources, read)
    setmetatable({ src = source.src, source = read, index = index }, Scanner):scan()
  end
  return index
end

--- @class nvelope.types.AnnotationProblem
--- @field start integer where the type starts in its source
--- @field rule 'undefined-type'|'invalid-type'
--- @field message string

--- The types of `source` that cannot be read or that nothing declares. A type
--- parameter counts as declared in its whole source, not only in its scope.
--- @param source nvelope.types.ReadSource
--- @param declared table<string, any> by name
--- @return nvelope.types.AnnotationProblem[]
function M.problems(source, declared)
  local problems = {}
  local function report(node, rule, message)
    problems[#problems + 1] = { start = node.start, rule = rule, message = message }
  end
  syntax.each(source.types, function(node)
    if node.kind == 'invalid' then report(node, 'invalid-type', node.message) end
    if node.kind ~= 'name' then return end
    local name = node.name
    if BUILTIN[name] or declared[name] or source.type_params[name] then return end
    report(node, 'undefined-type', ("nothing declares the type '%s'"):format(name))
  end)
  table.sort(problems, function(a, b) return a.start < b.start end)
  return problems
end

return M
