local T = require 'nvelope.check.types'
local analyze = require 'nvelope.parser.scope'
local disable = require 'nvelope.check.disable'
local docs = require 'nvelope.types.docs'
local files = require 'nvelope.files'
local globals = require 'nvelope.check.globals'
local lint = require 'nvelope.check.lint'
local nodes = require 'nvelope.parser.nodes'
local parser = require 'nvelope.parser'
local relate = require 'nvelope.check.relate'
local std = require 'nvelope.check.std'
local syntax = require 'nvelope.types.syntax'
local visit = require 'nvelope.parser.visit'

--- @class nvelope.check.BindingInfo
--- @field id integer
--- @field declared? nvelope.check.Type
--- @field recorded? nvelope.check.Type every type that an assignment gives the variable
--- @field class? nvelope.check.Class the class whose table the variable holds
--- @field closure_writes boolean whether a nested function assigns the variable

--- @class nvelope.check.File
--- @field path string
--- @field src string
--- @field own boolean
--- @field docs nvelope.types.SourceDocs
--- @field disables? nvelope.check.Disable[] for an own file
--- @field chunk any the parsed source, which `Program:chunk` reads
--- @field scope any its variables
--- @field errors { line: integer, column: integer, message: string }[] why the source does not parse
--- @field info table<Binding, nvelope.check.BindingInfo>
--- @field shapes table<Node, nvelope.check.Shape> the table that each constructor makes
--- @field globals? table<string, nvelope.check.GlobalDefinition[]>
--- @field writes_in table<Node, Binding[]> what each function and loop assigns
--- @field exports? nvelope.check.Pack
--- @field state? 'running'|'ready'
--- @field escapes table<Binding, true> the variables used other than by a call
--- @field declaring? table<string, nvelope.types.Block[]>
--- @field lint? nvelope.Finding[] what the code rules report, for an own file
--- @field passed table<Node, table<integer, nvelope.check.Type>> what calls give an untyped parameter

--- Everything that a check can look up. Sources are read when something in
--- them is asked for, because Neovim's runtime is far larger than what one
--- project uses of it.
--- @class nvelope.check.Program
--- @field root string
--- @field runtime string
--- @field sources table<string, string> the sources that are not on disk, by path
--- @field is_library boolean whether other plugins can vendor its `lua/`
--- @field files table<string, nvelope.check.File>
--- @field names table<string, string[]> the sources that declare a type
--- @field loaded table<string, true> the types whose declarations it has read
--- @field paths table<string, string[]> the sources that may define a global path
--- @field children table<string, string[]> the paths one level below a global path that a source may define
--- @field extended table<string, true> the classes that another class extends
--- @field classes table<string, any>
--- @field aliases table<string, any>
--- @field modules table<string, nvelope.check.Type|false>
--- @field run fun(file: nvelope.check.File) evaluates the top level of a source
--- @field static fun(node: Node): nvelope.check.Type
--- @field global_types table<string, nvelope.check.Type|false>
local Program = {}
Program.__index = Program

local STD = '<std>'
local EMPTY = {}

local decl_id = 0

--- @param fields table
local function declaration(fields)
  decl_id = decl_id + 1
  fields.id = decl_id
  return fields
end

--- @param map table<string, string[]>
--- @param key string
--- @param path string
local function add(map, key, path)
  local list = map[key]
  if not list then
    map[key] = { path }
  elseif list[#list] ~= path then
    list[#list + 1] = path
  end
end

--- @param path string
--- @param src string
function Program:index(path, src)
  local source = docs.read(src)
  for _, declared in ipairs(docs.declarations(src, source.comments)) do
    add(self.names, declared.name, path)
    syntax.each(declared.parents, function(node)
      if node.kind == 'name' then self.extended[node.name] = true end
    end)
  end
  local is_std = path == STD
  if not is_std and not vim.startswith(path, self.runtime .. '/vim/') then return end
  for name in pairs(is_std and globals.std or source.definable) do
    if is_std or name:sub(1, 4) == 'vim.' then
      add(self.paths, name, path)
      local parent = name:match '^(.*)%.[^.]*$'
      while parent do
        add(self.children, parent, name)
        name, parent = parent, parent:match '^(.*)%.[^.]*$'
      end
    end
  end
end

--- @param root string
--- @param sources? table<string, string> the whole project by path below `root`, when it is not on disk
--- @return nvelope.check.Program
local function open(root, sources)
  local self = setmetatable({
    root = root,
    runtime = vim.fs.joinpath(assert(vim.env.VIMRUNTIME), 'lua'),
    -- A project with a `plugin/` folder is installed by a user, so one copy of it runs.
    is_library = vim.fn.isdirectory(vim.fs.joinpath(root, 'plugin')) == 0,
    sources = { [STD] = std },
    files = {},
    names = {},
    loaded = {},
    paths = {},
    children = {},
    extended = {},
    classes = {},
    aliases = {},
    modules = {},
    global_types = {},
  } --[[@as nvelope.check.Program]], Program)
  for rel, src in pairs(sources or {}) do
    self.sources[vim.fs.joinpath(root, rel)] = src
  end
  for path, src in pairs(self.sources) do
    self:index(path, src)
  end
  for _, dir in ipairs(sources and { self.runtime } or { root, self.runtime }) do
    for _, rel in ipairs(files.lua_files(dir, function(name) return name ~= 'dist' end)) do
      local path = vim.fs.joinpath(dir, rel)
      self:index(path, assert(files.read(path)))
    end
  end
  return self
end

--------------------------------------------------------------------------------
-- Sources
--------------------------------------------------------------------------------

--- @param path string
--- @return nvelope.check.File
function Program:file(path)
  local known = self.files[path]
  if known then return known end
  local src = self.sources[path] or assert(files.read(path))
  --- @type nvelope.check.File
  local file = {
    path = path,
    src = src,
    own = false,
    docs = docs.read(src),
    errors = {},
    info = {},
    shapes = {},
    writes_in = {},
    escapes = {},
    passed = {},
  }
  self.files[path] = file
  return file
end

--- @param file nvelope.check.File
local function find_writes(file)
  local open_bodies = {} --- @type Node[]
  local bindings = file.scope.binding_of
  local declared_in = {} --- @type table<Binding, Node|false>
  local is_write = {}
  for _, binding in ipairs(file.scope.bindings) do
    for _, node in ipairs(binding.writes) do
      is_write[node] = binding
    end
  end
  --- @param node Node
  local function enter(node)
    open_bodies[#open_bodies + 1] = node
    file.writes_in[node] = {}
  end
  local function leave() table.remove(open_bodies) end
  local function owner()
    for i = #open_bodies, 1, -1 do
      local kind = open_bodies[i].kind
      if kind == 'FunctionBody' or kind == 'ArrowFunctionExpr' then return open_bodies[i] end
    end
    return false
  end
  local callees = {} --- @type table<Node, true>
  local writes = {} --- @type { binding: Binding, owner: Node|false }[]
  visit(file.chunk, {
    FunctionBody = enter,
    ArrowFunctionExpr = enter,
    WhileStmt = enter,
    RepeatStmt = enter,
    NumericForStmt = enter,
    GenericForStmt = enter,
    OperatorExpr = function(node)
      if node.arguments and node.left then callees[node.left] = true end
    end,
    NameExpr = function(node)
      local binding = is_write[node]
      if binding then
        writes[#writes + 1] = { binding = binding, owner = owner() }
        for _, body in ipairs(open_bodies) do
          table.insert(assert(file.writes_in[body]), binding)
        end
      elseif bindings[node] and bindings[node].declaration == node then
        declared_in[bindings[node]] = owner()
      elseif bindings[node] and not callees[node] then
        file.escapes[bindings[node]] = true
      end
    end,
    leave = {
      FunctionBody = leave,
      ArrowFunctionExpr = leave,
      WhileStmt = leave,
      RepeatStmt = leave,
      NumericForStmt = leave,
      GenericForStmt = leave,
    },
  })
  for i, binding in ipairs(file.scope.bindings) do
    file.info[binding] = { id = i, closure_writes = false }
  end
  for _, write in ipairs(writes) do
    if write.owner ~= declared_in[write.binding] then
      assert(file.info[write.binding]).closure_writes = true
    end
  end
end

--- The fields whose token a check reads, such as the text of a name.
--- @type table<any, boolean>
local READ = { end_token = true, name = true, token = true, vararg_token = true }

--- Stands for each token that no check reads, so the tree keeps its form.
local BLANK = { kind = 'blank', text = '', start = 0, stop = 0, line = 0, column = 0 }

--- @type Token[]
local NONE = {}

--- The part of a token that a check reads.
--- @param token Token
local function essence(token)
  return {
    kind = token.kind,
    text = token.text,
    start = token.start,
    stop = token.stop,
    line = token.line,
    column = token.column,
  }
end

--- Drops the spaces, comments, and punctuation that a parsed source keeps for
--- the formatter. They take more than half of the memory of its tree.
--- @param node table<any, any>
local function trim(node)
  for key, value in pairs(node) do
    if type(value) == 'table' then
      if value.leading then
        node[key] = READ[key] and essence(value) or BLANK
      elseif key == 'op_tokens' or type(key) == 'string' and key:match 'separators$' then
        node[key] = NONE
      else
        trim(value)
      end
    end
  end
end

--- @param file nvelope.check.File
--- @return Chunk
function Program:chunk(file)
  if not file.chunk then
    local parsed = parser.parse(file.src)
    file.chunk, file.errors = parsed.ast, parsed.errors
    if file.own and #file.errors == 0 then
      local in_lua = vim.startswith(file.path, self.root .. '/lua/')
      file.lint = lint.code(file.path, file.chunk, self.is_library and in_lua)
    end
    file.scope = analyze(file.chunk)
    find_writes(file)
    trim(file.chunk)
  end
  return file.chunk
end

--- The comments of an own file that turn findings off.
--- @param file nvelope.check.File
--- @return nvelope.check.Disable[]
function Program:disables(file)
  file.disables = file.disables or disable.read(file.src, file.docs.comments)
  return file.disables
end

--- The annotation block about the statement that starts on `line`.
--- @param file nvelope.check.File
--- @param line integer
--- @return nvelope.types.Doc?
function Program:doc_at(file, line)
  local block = file.docs.before[line]
  return block and docs.parse(block) or nil
end

--------------------------------------------------------------------------------
-- Declared types
--------------------------------------------------------------------------------

--- @class nvelope.check.TypeScope
--- @field vars table<string, nvelope.check.Type>

--- @param params nvelope.types.TypeParam[]
--- @param outer table<string, nvelope.check.Type>?
--- @return nvelope.check.Var[]
--- @return table<string, nvelope.check.Type>
function Program:type_vars(params, outer)
  local vars = setmetatable({}, { __index = outer }) --[[@as table<string, nvelope.check.Type>]]
  local list = {}
  for i, param in ipairs(params) do
    local var =
      T.new { k = 'var', name = param.name, variadic = param.variadic } --[[@as nvelope.check.Var]]
    vars[param.name], list[i] = var, var
  end
  for i, param in ipairs(params) do
    local var = list[i]
    if var and param.bound then var.bound = self:resolve(param.bound, vars) end
  end
  return list, vars
end

local BUILTIN = {
  any = T.any,
  unknown = T.unknown,
  never = T.never,
  void = T['nil'],
  ['nil'] = T['nil'],
  boolean = T.boolean,
  bool = T.boolean,
  number = T.number,
  integer = T.integer,
  int = T.integer,
  string = T.string,
  table = T.table,
  metatable = T.table,
  ['function'] = T['function'],
  thread = T.thread,
  userdata = T.userdata,
  lightuserdata = T.lightuserdata,
  self = T.self,
}

--- Whether a type name means something in any source.
--- @param name string
--- @return boolean
function Program:is_type(name)
  return BUILTIN[name] ~= nil or name == 'Readonly' or self.names[name] ~= nil
end

--- @param node nvelope.types.Name
--- @param vars table<string, nvelope.check.Type>
--- @return nvelope.check.Type
function Program:named(node, vars)
  local name = node.name
  if vars[name] then return vars[name] end
  local args = {}
  for i, arg in ipairs(node.args or EMPTY) do
    args[i] = self:resolve(arg, vars)
  end
  if name == 'table' and #args > 0 then return T.map(args[1], args[2] or T.any) end
  if name == 'Readonly' and args[1] then return T.readonly(args[1]) end
  if name == 'self' then return T.self end
  if BUILTIN[name] then return BUILTIN[name] end
  return self:declared(name, args) or T.any
end

--- The type that `name` declares, given its type arguments.
--- @param name string
--- @param args nvelope.check.Type[]
--- @return nvelope.check.Type?
function Program:declared(name, args)
  self:load(name)
  local class = self.classes[name]
  if class then
    local full = {}
    for i, param in ipairs(class.params) do
      if param.variadic then
        for j = i, #args do
          full[j] = args[j]
        end
      else
        full[i] = args[i] or T.any
      end
    end
    return T.class(class, full)
  end
  local alias = self.aliases[name]
  if not alias then return nil end
  for i in ipairs(alias.params) do
    args[i] = args[i] or T.any
  end
  local ref = T.ref(alias, args)
  if alias.pending then return ref end
  return alias.expand(args)
end

--- The blocks of a source that declare types, by the types' names.
--- @param file nvelope.check.File
--- @return table<string, nvelope.types.Block[]>
function Program:declaring(file)
  if file.declaring then return file.declaring end
  local out = {} --- @type table<string, nvelope.types.Block[]>
  file.declaring = out
  for _, block in ipairs(file.docs.blocks) do
    for _, declared in ipairs(docs.declarations(file.src, block.comments)) do
      local found = out[declared.name] or {}
      out[declared.name] = found
      if found[#found] ~= block then table.insert(found, block) end
    end
  end
  return out
end

--- Reads every declaration of `name`, so that each part of a class counts.
--- @param name string
function Program:load(name)
  if self.loaded[name] then return end
  self.loaded[name] = true
  for _, path in ipairs(self.names[name] or EMPTY) do
    local file = self:file(path)
    for _, block in ipairs(self:declaring(file)[name] or EMPTY) do
      self:declare(file, block, name)
    end
  end
end

--- @param a nvelope.check.Fn
--- @param b nvelope.check.Fn
--- @return boolean
local function same_returns(a, b)
  return vim.deep_equal(
    vim.tbl_map(T.tuple, a.rets or EMPTY),
    vim.tbl_map(T.tuple, b.rets or EMPTY)
  )
end

--- The union that an annotation writes. Its functions with the same returns are
--- one function that takes each of the calls, because code that has only the
--- union could not call it otherwise.
--- @param members nvelope.check.Type[]
--- @return nvelope.check.Type
local function stated_union(members)
  local fns = {} --- @type nvelope.check.Fn[]
  local rest = {} --- @type nvelope.check.Type[]
  for _, member in ipairs(T.members(T.union(members))) do
    if member.k == 'fn' then
      fns[#fns + 1] = member
    else
      rest[#rest + 1] = member
    end
  end
  local first = fns[1]
  if not first then return T.union(members) end
  for _, fn in ipairs(fns) do
    if not same_returns(first, fn) then return T.union(members) end
  end
  rest[#rest + 1] = relate.call_of(T.intersection(fns))
  return T.union(rest)
end

--- @param file nvelope.check.File
--- @param block nvelope.types.Block
--- @param name string
function Program:declare(file, block, name)
  local doc = docs.parse(block)
  for _, class in ipairs(doc.classes) do
    if class.name == name then
      self:declare_class(file, block, class, class == doc.classes[#doc.classes])
    end
  end
  for _, alias in ipairs(doc.aliases) do
    if alias.name == name and not self.aliases[name] then
      local params, vars = self:type_vars(alias.params)
      local body --- @type nvelope.check.Type?
      local decl = declaration { name = name, params = params, pending = true }
      decl.expand = function(args)
        if not body then
          decl.pending = true
          local members = {}
          for i, read in ipairs(alias.types) do
            members[i] = self:resolve(read, vars)
          end
          body = #members > 0 and stated_union(members) or T.any
          decl.pending = false
        end
        local map = {}
        for i, param in ipairs(params) do
          map[param] = args[i] or T.any
        end
        return relate.subst(body, map)
      end
      self.aliases[name] = decl
      decl.expand {}
    end
  end
  if doc.enum and doc.enum.name == name and not self.aliases[name] then
    self:declare_enum(file, block, doc.enum)
  end
end

--- @param file nvelope.check.File
--- @param block nvelope.types.Block
--- @param enum { name: string, keys: boolean }
function Program:declare_enum(file, block, enum)
  local members = {}
  visit(self:chunk(file), {
    TableExpr = function(node)
      if node.start < block.stop or #members > 0 then return end
      for _, field in ipairs(node.fields) do
        local value = field.value
        if enum.keys and field.style == 'named' then
          members[#members + 1] = T.literal((field --[[@as any]]).key.name.text)
        elseif not enum.keys then
          members[#members + 1] = self.static(value)
        end
      end
      return 'stop'
    end,
  })
  local body = #members > 0 and T.union(members) or T.any
  self.aliases[enum.name] =
    declaration { name = enum.name, params = {}, expand = function() return body end }
end

--- @param file nvelope.check.File
--- @param block nvelope.types.Block
--- @param doc nvelope.types.DocClass
--- @param last boolean whether the block's code belongs to this class
function Program:declare_class(file, block, doc, last)
  local class = self.classes[doc.name]
  if not class then
    local params, vars = self:type_vars(doc.params)
    class = declaration {
      name = doc.name,
      params = params,
      vars = vars,
      declared = {},
      docs = {},
      sources = {},
      members = {},
      provided = {},
      cache = {},
    }
    self:class_methods(class)
    self.classes[doc.name] = class
  end
  table.insert(class.docs, doc)
  if last then class.sources[#class.sources + 1] = { file = file, line = block.line } end
  for _, field in ipairs(doc.fields) do
    if field.key ~= nil and not class.declared[field.key] then class.declared[field.key] = field end
  end
end

--- @param class table
function Program:class_methods(class)
  --- @param name any
  function class.field(name)
    local cached = class.cache[name]
    if cached then return cached end
    local declared = class.declared[name]
    if declared then
      local field = { type = self:resolve(declared.type, class.vars), optional = declared.optional }
      class.cache[name] = field
      return field
    end
    if class.members[name] then return class.members[name] end
    for _, source in ipairs(class.sources) do
      if not source.file.state then self.run(source.file) end
    end
    return class.members[name]
  end

  local parents, index, call
  function class.parents()
    if parents then return parents end
    -- A parent can name this class again, so the list is there before it is full.
    local found = {}
    parents = found
    for _, doc in ipairs(class.docs) do
      for _, parent in ipairs(doc.parents) do
        found[#found + 1] = self:resolve(parent, class.vars)
      end
    end
    return found
  end
  function class.index()
    if index then return index end
    local found = {}
    index = found
    for _, doc in ipairs(class.docs) do
      for _, field in ipairs(doc.fields) do
        if field.key_type then
          found[#found + 1] = {
            key = self:resolve(field.key_type, class.vars),
            val = self:resolve(field.type, class.vars),
            optional = field.optional,
          }
        end
      end
    end
    return found
  end
  function class.call()
    if call ~= nil then return call or nil end
    local found = {}
    for _, doc in ipairs(class.docs) do
      for _, overload in ipairs(doc.overloads) do
        found[#found + 1] = self:resolve(overload, class.vars)
      end
      for _, operator in ipairs(doc.operators) do
        if operator.name == 'call' then
          local result = self:resolve(operator.result, class.vars)
          found[#found + 1] = result.k == 'fn' and result
            or T.new { k = 'fn', params = {}, vararg = T.any, rets = { { result } } }
        end
      end
    end
    call = #found > 0 and relate.call_of(T.intersection(found)) or false
    return call or nil
  end
  --- @param name string
  function class.operators(name)
    local out = {}
    for _, doc in ipairs(class.docs) do
      for _, operator in ipairs(doc.operators) do
        if operator.name == name then
          out[#out + 1] = {
            operand = operator.operand and self:resolve(operator.operand, class.vars),
            result = self:resolve(operator.result, class.vars),
          }
        end
      end
    end
    return out
  end
end

--- @param list { type: nvelope.types.Type, name?: string }[]
--- @param vars table<string, nvelope.check.Type>
--- @return nvelope.check.Pack
function Program:pack(list, vars)
  local out = {}
  for _, item in ipairs(list) do
    local node = item.type
    if node.kind == 'variadic' then
      out.rest = self:resolve(node.inner, vars)
    elseif item.name == '...' then
      out.rest = self:resolve(node, vars)
    else
      out[#out + 1] = self:resolve(node, vars)
    end
  end
  return out
end

--- @param node nvelope.types.Type?
--- @param vars table<string, nvelope.check.Type>?
--- @return nvelope.check.Type
function Program:resolve(node, vars)
  vars = vars or EMPTY
  if not node then return T.any end
  local n = node --[[@as any]]
  local kind = n.kind
  if kind == 'name' then return self:named(n, vars) end
  if kind == 'literal' then return T.literal(n.value) end
  if kind == 'optional' then return T.optional(self:resolve(n.inner, vars)) end
  if kind == 'array' then return T.array(self:resolve(n.item, vars)) end
  if kind == 'variadic' then return self:resolve(n.inner, vars) end
  if kind == 'template' then return T.new { k = 'template', inner = vars[n.name] or T.any } end
  if kind == 'union' or kind == 'intersection' then
    local members = {}
    for i, member in ipairs(n.members) do
      members[i] = self:resolve(member, vars)
    end
    return kind == 'union' and stated_union(members) or T.intersection(members)
  end
  if kind == 'tuple' then
    local list = {}
    for i, item in ipairs(n.items) do
      list[i] = { type = item }
    end
    return T.tuple(self:pack(list, vars))
  end
  if kind == 'table' then
    local fields, index = {}, {}
    for _, field in ipairs(n.fields) do
      local read = self:resolve(field.type, vars)
      if field.key ~= nil then
        fields[field.key] = { type = read, optional = field.optional or nil }
      else
        index[#index + 1] = { key = self:resolve(field.key_type, vars), val = read }
      end
    end
    if not next(fields) and #index == 1 then return T.map(index[1].key, index[1].val) end
    return T.new { k = 'shape', fields = fields, index = index }
  end
  if kind == 'keyof' then
    return relate.subst(
      T.new { k = 'keyof', inner = self:resolve(n.inner, vars) },
      { [T.self] = T.self }
    )
  end
  if kind == 'index' then
    local inner, key = self:resolve(n.object, vars), self:resolve(n.key, vars)
    local access = T.new { k = 'access', inner = inner, key = key }
    if relate.has_vars(inner) or relate.has_vars(key) then return access end
    return relate.subst(access, { [T.self] = T.self })
  end
  if kind == 'mapped' then
    local key = T.new { k = 'var', name = n.name }
    local inner = setmetatable({ [n.name] = key }, { __index = vars })
    local keys = n.keys
    local source = keys.kind == 'keyof'
      and T.new { k = 'keyof', inner = self:resolve(keys.inner, vars) }
      or self:resolve(keys, vars)
    return T.new { k = 'mapped', key = key, keys = source, val = self:resolve(n.value, inner) }
  end
  if kind == 'function' then return self:function_type(n, vars) end
  return T.any
end

--- @param node nvelope.types.Function
--- @param vars table<string, nvelope.check.Type>
--- @return nvelope.check.Type
function Program:function_type(node, vars)
  local tparams, inner = self:type_vars(node.type_params, vars)
  local params, vararg = {}, nil
  for _, param in ipairs(node.params) do
    local read = param.type and self:resolve(param.type, inner) or T.any
    if param.name == '...' then
      vararg = read
    else
      params[#params + 1] = { name = param.name, type = read, optional = param.optional or nil }
    end
  end
  return T.new {
    k = 'fn',
    tparams = tparams,
    params = params,
    vararg = vararg,
    rets = { self:pack(node.returns, inner) },
    unstated = #node.returns == 0 or nil,
  }
end

--- The type of a function that a source writes out, from its annotations.
--- @param file nvelope.check.File
--- @param body any the parameters and the block
--- @param doc nvelope.types.Doc?
--- @param vars table<string, nvelope.check.Type>?
--- @param self_type nvelope.check.Type? for a method
--- @return nvelope.check.Fn
function Program:signature(file, body, doc, vars, self_type)
  local tparams = {} --- @type nvelope.check.Var[]
  local inner = vars or {}
  if doc and #doc.generics > 0 then
    -- Each time a function is evaluated, its type parameters are the same ones.
    if not doc.vars then
      doc.tparams, doc.vars = self:type_vars(doc.generics, vars)
    end
    tparams, inner = doc.tparams or {}, doc.vars or {}
  end
  local params = {}
  if self_type then params[1] = { name = 'self', type = self_type } end
  for _, name in ipairs(body.params) do
    local text = name.name.text
    local given = doc and doc.params[text]
    params[#params + 1] = {
      name = text,
      type = given and self:resolve(given.type, inner) or nil,
      optional = given and given.optional or nil,
    }
  end
  local rest = doc and doc.params['...']
  local vararg = body.vararg_token and (rest and self:resolve(rest.type, inner) or T.any) or nil
  local rets --- @type nvelope.check.Pack[]?
  if doc and #doc.return_overloads > 0 then
    rets = {}
    for i, list in ipairs(doc.return_overloads) do
      rets[i] = self:pack(list, inner)
    end
  elseif doc and #doc.returns > 0 then
    rets = { self:pack(doc.returns, inner) }
  end
  local overloads = {}
  for _, overload in ipairs(doc and doc.overloads or EMPTY) do
    local read = self:resolve(overload, inner)
    if read.k == 'fn' then overloads[#overloads + 1] = read end
  end
  local cast = doc and doc.return_cast
  local fn = T.new {
    k = 'fn',
    tparams = tparams,
    params = params,
    vararg = vararg,
    rets = rets,
    stated = rets ~= nil,
    overloads = overloads,
    method = self_type ~= nil or nil,
    node = body,
    file = file,
    vars = inner,
    cast = cast and { name = cast.name, type = self:resolve(cast.type, inner) } or nil,
  }
  return fn --[[@as nvelope.check.Fn]]
end

--------------------------------------------------------------------------------
-- Globals and modules
--------------------------------------------------------------------------------

--- @param file nvelope.check.File
--- @return table<string, nvelope.check.GlobalDefinition[]>
function Program:definitions(file)
  if not file.globals then file.globals = globals.definitions(self:chunk(file), file.scope) end
  return file.globals
end

--- Whether a source defines something below a global path.
--- @param path string
--- @return boolean
function Program:has_members(path)
  for _, child in ipairs(self.children[path] or EMPTY) do
    for _, source in ipairs(self.paths[child] or EMPTY) do
      if self:definitions(self:file(source))[child] then return true end
    end
    if self:has_members(child) then return true end
  end
  return false
end

--- @param file nvelope.check.File
--- @param path string
--- @param definition nvelope.check.GlobalDefinition
--- @return nvelope.check.Type?
function Program:defined(file, path, definition)
  local statement = definition.statement
  local doc = self:doc_at(file, statement.line)
  if statement.kind == 'FunctionStmt' then
    local signature = self:signature(file, statement.body, doc)
    signature.qual = path
    return signature
  end
  if doc and doc.types[1] then return self:resolve(doc.types[1]) end
  local value = definition.value
  if not value then return nil end
  -- The comment above `M.get = memoize(function(…) … end)` is about `M.get`.
  for _, argument in ipairs(doc and doc.has_signature and value.arguments or EMPTY) do
    if argument.kind == 'FunctionExpr' then value = argument end
  end
  if value.kind == 'FunctionExpr' then
    local signature = self:signature(file, value.body, doc)
    signature.qual = path
    return signature
  end
  local alias = nodes.dotted(value)
  if alias and alias ~= path and (alias:sub(1, 4) == 'vim.' or file.path == STD) then
    return self:global(alias)
  end
  if value.kind == 'OperatorExpr' and value.arguments then
    local module = nodes.string_value(value.arguments[1])
    if module and nodes.dotted(value.left) == 'require' then return self:module(module) end
  end
  return nil
end

--- The type of a function of `vim.fn` that no source of Neovim declares: one of
--- `vim.api`, which Vim script can call too, or one that a user can define. Vim
--- makes the name of such a function start with a capital or hold a `#` or `:`.
--- @param name string
--- @return nvelope.check.Type?
function Program:vim_function(name)
  if name:find '^%u' or name:find '[#:]' then return T.any end
  return self:global('vim.api.' .. name)
end

--- The type of a global path such as `vim.api.nvim_get_current_buf`, or nil
--- when nothing defines it.
--- @param path string
--- @return nvelope.check.Type?
function Program:global(path)
  local known = self.global_types[path]
  if known ~= nil then return known or nil end
  self.global_types[path] = T.any
  local found --- @type nvelope.check.Type?
  local is_defined = false
  local sources = self.paths[path] or EMPTY
  for pass = 1, 2 do
    for _, source in ipairs(sources) do
      local meta = source == STD or vim.startswith(source, self.runtime .. '/vim/_meta')
      if not found and meta == (pass == 1) then
        local file = self:file(source)
        for _, definition in ipairs(self:definitions(file)[path] or EMPTY) do
          is_defined = true
          found = found or self:defined(file, path, definition)
        end
      end
    end
  end
  if not found and self:has_members(path) then found = T.namespace(path) end
  if not found and is_defined then found = T.any end
  if not found then
    local parent = path:match '^(.*)%.[^.]*$'
    if parent == 'vim.cmd' then found = T.any end
    if parent == 'vim.fn' then found = self:vim_function(path:sub(#'vim.fn.' + 1)) end
  end
  self.global_types[path] = found or false
  return found
end

--- @param name string
--- @return string?
function Program:find_module(name)
  local rel = name:gsub('%.', '/')
  for _, base in ipairs { self.root .. '/lua/', self.root .. '/', self.runtime .. '/' } do
    for _, suffix in ipairs { '.lua', '/init.lua' } do
      local path = base .. rel .. suffix
      if self.sources[path] or vim.uv.fs_stat(path) then return path end
    end
  end
  return nil
end

--- The modules of LuaJIT that have no source and no types.
local BUILT_IN = {
  ffi = true,
  ['jit.opt'] = true,
  ['jit.profile'] = true,
  ['jit.util'] = true,
  ['string.buffer'] = true,
  ['table.clear'] = true,
  ['table.new'] = true,
}

--- What `require(name)` returns. Its source is read only when something looks
--- inside the result.
--- @param name string
--- @return nvelope.check.Type? nil when there is no such module
function Program:module(name)
  local known = self.modules[name]
  if known then return known end
  local result --- @type nvelope.check.Type?
  if BUILT_IN[name] then
    result = T.any
  elseif name == 'bit' or name == 'jit' then
    result = T.namespace(name)
  elseif name == 'luv' then
    result = self:global 'vim.uv' or T.any
  else
    local path = self:find_module(name)
    if path then
      result = T.ref(
        declaration {
          name = ("require '%s'"):format(name),
          params = {},
          expand = function() return self:exports(path) end,
        },
        {}
      )
    end
  end
  self.modules[name] = result
  return result
end

--- @param path string
--- @return nvelope.check.Type
function Program:exports(path)
  local file = self:file(path)
  if not file.state then self.run(file) end
  if file.state == 'running' and not file.exports then return T.any end
  return file.exports and file.exports[1] or T['nil']
end

return { open = open }
