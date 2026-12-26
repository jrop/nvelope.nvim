local TokenKind = require('nvelope.parser.token').TokenKind
local Signals = require 'nvelope.check.pull-signal'
local T = require 'nvelope.check.types'
local analyze = require 'nvelope.parser.scope'
local conventions = require 'nvelope.check.conventions'
local disable = require 'nvelope.check.disable'
local docs = require 'nvelope.types.docs'
local files = require 'nvelope.files'
local globals = require 'nvelope.check.globals'
local lint = require 'nvelope.check.lint'
local nodes = require 'nvelope.parser.nodes'
local parser = require 'nvelope.parser'
local relate = require 'nvelope.check.relate'
local syntax = require 'nvelope.types.syntax'
local visit = require 'nvelope.parser.visit'

--- @class nvelope.check.BindingInfo
--- @field id integer
--- @field is_global? boolean whether the variable always holds a global, or a field in one
--- @field declared? nvelope.check.Type
--- @field recorded? nvelope.check.Type every type that an assignment gives the variable
--- @field class? nvelope.check.Class the class whose table the variable holds
--- @field closure_writes boolean whether a nested function assigns the variable

--- A source as the parser reads it. Nothing in it changes.
--- @class nvelope.check.Tree
--- @field chunk Chunk
--- @field scope Scope
--- @field errors Diagnostic[] why the source does not parse
--- @field lint nvelope.Finding[] what the code rules report, for an own file
--- @field closure_writes table<Binding, true> the variables that a nested function assigns
--- @field writes_in table<Node, Binding[]> what each function and loop assigns
--- @field escapes table<Binding, true> the variables used other than by a call, or as its first argument
--- @field given_to table<Binding, CallExpr[]> the calls whose first argument is the variable

--- A source and what the check learned about it. It is made anew when its text
--- changes, or something that it used.
--- @class nvelope.check.File: nvelope.check.Tree
--- @field signal nvelope.check.Signal the signal that holds it
--- @field path string
--- @field src string
--- @field own boolean
--- @field docs nvelope.types.SourceDocs
--- @field disables nvelope.check.Disable[]
--- @field is_vendorable boolean whether other plugins can vendor the file
--- @field info table<Binding, nvelope.check.BindingInfo>
--- @field shapes table<Node, nvelope.check.Shape> the table that each constructor makes
--- @field exports? nvelope.check.Pack
--- @field state? 'running'|'ready'
--- @field is_checked? boolean whether `findings` is complete
--- @field findings nvelope.Finding[]
--- @field uses nvelope.check.Uses what the findings in the code use `disables` for
--- @field seen table<string, true> the findings that it has
--- @field reported integer[] where each finding starts, also those that a comment hides
--- @field names table<Node, nvelope.check.Type> what each name and each object before a `.` holds, for hover and completion
--- @field doc_vars table<nvelope.types.Doc, { list: nvelope.check.Var[], vars: table<string, nvelope.check.Type> }>
--- @field members table<nvelope.check.ClassDecl, table<nvelope.check.Key, nvelope.check.ShapeField>> the fields that its code gives a class
--- @field provided table<nvelope.check.ClassDecl, table<nvelope.check.Key, true>> the declared fields that its code assigns
--- @field called table<nvelope.check.ClassDecl, nvelope.check.Fn> what calling a class calls, from the `__call` of its metatable
--- @field added table<nvelope.check.Shape, table<nvelope.check.Key, nvelope.check.ShapeField>> the fields that its code gives a table of another file
--- @field passed table<Node, table<integer, nvelope.check.Type>> what calls give an untyped parameter
--- @field runs nvelope.check.Runs
--- @field operations table<Node, string> what each call does, when `@intrinsic` says it
--- @field coroutines table<Node, nvelope.check.Coroutine> by function body
--- @field covered table<Node, true> functions in a call that uses a variable that is `any`
--- @field trials table<Node, table<string, boolean>> what each trial of a function's body gave
--- @field reads table<Node, nvelope.check.FieldRead> what each field that the code reads can give
--- @field followed table<Node, true> the assignments to a field of a class or a shape

--- What the last run of each function and each loop found. A trial has its own.
--- @class nvelope.check.Runs
--- @field effects table<Node, nvelope.check.Effects> by function body
--- @field calls table<Node, nvelope.check.Calls> by function body
--- @field given table<Node, table<integer, table<nvelope.check.Step, nvelope.check.Given>>> by function body
--- @field loop_effects table<Node, nvelope.check.Effects>
--- @field loop_writes table<Node, table<Binding, nvelope.check.Type>> what each loop assigned to variables

--- Everything that a check can look up. Sources are read when something in
--- them is asked for, because Neovim's runtime is far larger than what one
--- project uses of it.
--- @class nvelope.check.Program
--- @field root string
--- @field runtime string
--- @field buffers table<string, string> the text to read in place of a file on disk, by path
--- @field is_sealed boolean whether `buffers` holds the whole project
--- @field signals nvelope.check.Signals
--- @field flow? nvelope.check.Flow what runs its sources
--- @field learn fun(file: nvelope.check.File) finds out what a source gives others
--- @field static fun(node: Node): nvelope.check.Type
local Program = {}
Program.__index = Program

local EMPTY = {}

local decl_id = 0

--- @return integer
local function new_id()
  decl_id = decl_id + 1
  return decl_id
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

--- What a source declares, which decides who has to read it.
--- @class nvelope.check.Declares
--- @field types string[]
--- @field extended string[] the classes that another class extends
--- @field paths string[] the global paths that it may define

--- @param path string
--- @return nvelope.check.Declares
function Program:index(path)
  local source = self:docs(path)
  local out = { types = {}, extended = {}, paths = {} } --- @type nvelope.check.Declares
  for _, declared in ipairs(docs.declarations(self:text(path), source.comments)) do
    table.insert(out.types, declared.name)
    syntax.each(declared.parents, function(node)
      if node.kind == 'name' then table.insert(out.extended, node.name) end
    end)
  end
  local std_paths = globals.std_paths[path]
  if not std_paths and not vim.startswith(path, self.runtime .. '/') then return out end
  for _, name in ipairs(std_paths or vim.tbl_keys(source.definable)) do
    if std_paths or globals.is_library(name) then table.insert(out.paths, name) end
  end
  table.sort(out.paths)
  return out
end

--- What every source declares.
--- @class nvelope.check.Catalog
--- @field names table<string, string[]> the sources that declare a type
--- @field paths table<string, string[]> the sources that may define a global path
--- @field children table<string, string[]> the paths one level below a global path that a source may define
--- @field extended table<string, true>

--- @return nvelope.check.Catalog
function Program:catalog()
  local out = { names = {}, paths = {}, children = {}, extended = {} } --- @type nvelope.check.Catalog
  local paths = vim.tbl_keys(globals.std_sources)
  table.sort(paths)
  for _, dir in ipairs { self.root, self.runtime } do
    vim.list_extend(paths, self.signals:get('listing', dir) --[[@as string[] ]])
  end
  for _, path in ipairs(paths) do
    local index = self.signals:get('index', path) --[[@as nvelope.check.Declares]]
    for _, name in ipairs(index.types) do
      add(out.names, name, path)
    end
    for _, name in ipairs(index.extended) do
      out.extended[name] = true
    end
    for _, name in ipairs(index.paths) do
      add(out.paths, name, path)
      local parent = name:match '^(.*)%.[^.]*$'
      while parent do
        add(out.children, parent, name)
        name, parent = parent, parent:match '^(.*)%.[^.]*$'
      end
    end
  end
  return out
end

--- What the signals holds. Every fact that a later edit may change is read from
--- here, so that what used it is computed again.
--- @param self nvelope.check.Program
--- @return table<string, nvelope.check.Rule>
local function rules(self)
  --- One entry of the catalog. Most edits change the catalog but not this.
  --- @param of string
  --- @return nvelope.check.Rule
  local function entry(of)
    return {
      same = vim.deep_equal,
      compute = function(key)
        local catalog =
          self.signals:get('catalog', '') --[[@as table<string, table<string, unknown>>]]
        return assert(catalog[of])[key] or false
      end,
    }
  end
  --- @type table<string, nvelope.check.Rule>
  return {
    text = {
      is_input = true,
      stamp = function(path)
        local held = self.buffers[path] or globals.std_sources[path]
        if held then return held end
        --- @type { mtime: { sec: integer, nsec: integer }, size: integer }?
        local stat = vim.uv.fs_stat(path)
        return stat and ('%d.%d:%d'):format(stat.mtime.sec, stat.mtime.nsec, stat.size)
      end,
      compute = function(path)
        return self.buffers[path] or globals.std_sources[path] or files.read(path) or false
      end,
    },
    exists = {
      is_input = true,
      compute = function(path) return self.buffers[path] ~= nil or vim.uv.fs_stat(path) ~= nil end,
    },
    listing = {
      is_input = true,
      same = vim.deep_equal,
      compute = function(dir)
        local found = {} --- @type table<string, true>
        for path in pairs(self.buffers) do
          if vim.startswith(path, dir .. '/') then found[path] = true end
        end
        if dir ~= self.root or not self.is_sealed then
          for _, rel in ipairs(files.lua_files(dir, function(name) return name ~= 'dist' end)) do
            found[vim.fs.joinpath(dir, rel)] = true
          end
        end
        local out = vim.tbl_keys(found)
        table.sort(out)
        return out
      end,
    },
    own = {
      is_input = true,
      same = vim.deep_equal,
      compute = function()
        local paths, is_own = self:find_own(), {} --- @type string[], table<string, true>
        for _, path in ipairs(paths) do
          is_own[path] = true
        end
        return { paths = paths, is_own = is_own }
      end,
    },
    is_vendorable = {
      is_input = true,
      compute = function() return conventions.is_vendorable(self.root) end,
    },
    docs = { compute = function(path) return docs.read(self:text(path)) end },
    index = { same = vim.deep_equal, compute = function(path) return self:index(path) end },
    catalog = { compute = function() return self:catalog() end },
    names = entry 'names',
    paths = entry 'paths',
    children = entry 'children',
    extended = entry 'extended',
    is_own = {
      same = rawequal,
      compute = function(path) return self:own().is_own[path] == true end,
    },
    tree = { compute = function(path) return self:parse(path) end },
    definitions = {
      compute = function(path)
        local tree = self:tree(path)
        return globals.definitions(tree.chunk, tree.scope)
      end,
    },
    has_members = {
      same = rawequal,
      compute = function(path) return self:find_members(path) end,
    },
    declaration = {
      -- The code around a declaration may change, and its place may.
      same = function(old, new)
        --- @cast old nvelope.check.Declaration
        --- @cast new nvelope.check.Declaration
        return old.text == new.text
      end,
      compute = function(key)
        local path, name = key:match '^(.*)\n(.*)$'
        return self:find_declaration(assert(path), assert(name))
      end,
    },
    enum = {
      same = rawequal,
      compute = function(key)
        local path, name = key:match '^(.*)\n(.*)$'
        return self:enum(assert(path), assert(name))
      end,
    },
    declared = { compute = function(name, signal) return self:read_declared(name, signal) end },
    global = { compute = function(path, signal) return self:find_global(path, signal) end },
    module = { compute = function(name) return self:load_module(name) end },
    file = { compute = function(path, signal) return self:make_file(path, signal) end },
  }
end

--- @param root string
--- @param sources? table<string, string> the whole project by path below `root`, when it is not on disk
--- @return nvelope.check.Program
local function open(root, sources)
  local self = setmetatable({
    root = root,
    runtime = vim.fs.joinpath(assert(vim.env.VIMRUNTIME), 'lua'),
    buffers = {},
    is_sealed = sources ~= nil,
  } --[[@as nvelope.check.Program]], Program)
  self.signals = Signals.new(rules(self))
  self:hold(sources or {})
  return self
end

--- Sets the texts to read in place of the files on disk, and finds out what
--- else changed there.
--- @param buffers table<string, string> by path below the root
function Program:hold(buffers)
  local held = {} --- @type table<string, string>
  for rel, src in pairs(buffers) do
    held[vim.fs.joinpath(self.root, rel)] = src
  end
  self:hold_paths(held)
end

--- Answers a question as if a source had another text.
--- @generic T
--- @param path string
--- @param text string
--- @param read fun(): T
--- @return T
function Program:with_text(path, text, read)
  local before = self.buffers
  self:hold_paths(vim.tbl_extend('force', before, { [path] = text }))
  local out = read()
  self:hold_paths(before)
  return out
end

--- @param buffers table<string, string> by path
function Program:hold_paths(buffers)
  self.buffers = buffers
  -- A cached answer does not say which signals it came from.
  if self.signals:refresh() then relate.forget() end
end

--- The project's own sources.
--- @return { paths: string[], is_own: table<string, true> }
function Program:own()
  return self.signals:get('own', '') --[[@as { paths: string[], is_own: table<string, true> }]]
end

--- @return string[] paths
function Program:find_own()
  local rels = self.is_sealed and vim.tbl_keys(self.buffers) or files.own_lua(self.root)
  if self.is_sealed then
    table.sort(rels)
    return rels
  end
  return vim.tbl_map(function(rel) return vim.fs.joinpath(self.root, rel) end, rels)
end

--------------------------------------------------------------------------------
-- Sources
--------------------------------------------------------------------------------

--- @param path string
--- @return string
function Program:text(path)
  return self.signals:get('text', path) --[[@as string|false]] or error('cannot read ' .. path)
end

--- @param path string
--- @return nvelope.types.SourceDocs
function Program:docs(path)
  return self.signals:get('docs', path) --[[@as nvelope.types.SourceDocs]]
end

--- @param path string
--- @return nvelope.check.Tree
function Program:tree(path)
  return self.signals:get('tree', path) --[[@as nvelope.check.Tree]]
end

--- @param path string
--- @return nvelope.check.File
function Program:file(path)
  return self.signals:get('file', path) --[[@as nvelope.check.File]]
end

--- @param path string
--- @param signal nvelope.check.Signal
--- @return nvelope.check.File
function Program:make_file(path, signal)
  local own = self.signals:get('is_own', path) --[[@as boolean]]
  local source, src, tree = self:docs(path), self:text(path), self:tree(path)
  local in_lua = own and vim.startswith(path, self.root .. '/lua/')
  local info = {} --- @type table<Binding, nvelope.check.BindingInfo>
  for i, binding in ipairs(tree.scope.bindings) do
    info[binding] = { id = i, closure_writes = tree.closure_writes[binding] == true }
  end
  --- @type nvelope.check.File
  local file = {
    chunk = tree.chunk,
    scope = tree.scope,
    errors = tree.errors,
    lint = tree.lint,
    closure_writes = tree.closure_writes,
    writes_in = tree.writes_in,
    escapes = tree.escapes,
    given_to = tree.given_to,
    signal = signal,
    path = path,
    src = src,
    own = own,
    docs = source,
    disables = own and disable.read(src, source.comments) or {},
    uses = {},
    is_vendorable = in_lua and self.signals:get('is_vendorable', '') --[[@as boolean]],
    info = info,
    shapes = {},
    findings = {},
    names = {},
    seen = {},
    reported = {},
    doc_vars = {},
    members = {},
    provided = {},
    called = {},
    added = {},
    passed = {},
    runs = { effects = {}, calls = {}, given = {}, loop_effects = {}, loop_writes = {} },
    operations = {},
    coroutines = {},
    covered = {},
    trials = {},
    reads = {},
    followed = {},
  }
  return file
end

--- @param file nvelope.check.Tree
local function find_writes(file)
  local chunk = file.chunk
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
  local call_of = {} --- @type table<Node, CallExpr> by the first argument
  local writes = {} --- @type { binding: Binding, owner: Node|false }[]
  visit(chunk, {
    FunctionBody = enter,
    ArrowFunctionExpr = enter,
    WhileStmt = enter,
    RepeatStmt = enter,
    NumericForStmt = enter,
    GenericForStmt = enter,
    OperatorExpr = function(node)
      if not node.arguments or not node.left then return end
      callees[node.left] = true
      local first = node.arguments[1]
      if first then call_of[first] = node end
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
      elseif bindings[node] and call_of[node] then
        local calls = file.given_to[bindings[node]] or {}
        file.given_to[bindings[node]] = calls
        calls[#calls + 1] = call_of[node]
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
  for _, write in ipairs(writes) do
    if write.owner ~= declared_in[write.binding] then file.closure_writes[write.binding] = true end
  end
end

--- The fields whose token a check reads, such as the text of a name.
--- @type table<string, boolean>
local READ = { close = true, end_token = true, name = true, token = true, vararg_token = true }

--- The part of a token that a check reads.
--- @param token { kind: TokenKind, text: string, start: integer, stop: integer, line: integer, column: integer }
--- @return Token
local function essence(token)
  local part = {
    kind = token.kind,
    text = token.text,
    start = token.start,
    stop = token.stop,
    line = token.line,
    column = token.column,
  }
  return part --[[@as Token]]
end

--- Stands for each token that no check reads, so the tree keeps its form.
local BLANK =
  essence { kind = TokenKind.Unexpected, text = '', start = 0, stop = 0, line = 0, column = 0 }

--- @type Token[]
local NONE = {}

--- Drops the spaces, comments, and punctuation that a parsed source keeps for
--- the formatter. They take more than half of the memory of its tree.
--- @param node Node
local function trim(node)
  local fields = node --[[@as table<string|integer, unknown>]]
  for key, value in pairs(fields) do
    if type(value) == 'table' then
      if value.leading then
        fields[key] = READ[key] and essence(value) or BLANK
      elseif key == 'op_tokens' or type(key) == 'string' and key:match 'separators$' then
        fields[key] = NONE
      else
        trim(value)
      end
    end
  end
end

--- @param path string
--- @return nvelope.check.Tree
function Program:parse(path)
  local parsed = parser.parse(self:text(path))
  --- @type nvelope.check.Tree
  local tree = {
    chunk = parsed.ast,
    scope = analyze(parsed.ast),
    errors = parsed.errors,
    lint = {},
    closure_writes = {},
    writes_in = {},
    escapes = {},
    given_to = {},
  }
  if self.signals:get('is_own', path) and #tree.errors == 0 then
    tree.lint = lint.code(path, tree.chunk)
  end
  find_writes(tree)
  trim(tree.chunk)
  return tree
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
  return BUILTIN[name] ~= nil or name == 'Readonly' or self:is_declared(name)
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
  local declared = self:declared(name, args)
  if declared then return declared end
  return self:has_members(name) and T.namespace(name) or T.any
end

--- The type that `name` declares, given its type arguments.
--- @param name string
--- @param args nvelope.check.Type[]
--- @return nvelope.check.Type?
function Program:declared(name, args)
  local found = self:declarations(name)
  local class = found.class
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
  local alias = found.alias
  if not alias then return nil end
  for i in ipairs(alias.params) do
    args[i] = args[i] or T.any
  end
  local ref = T.ref(alias, args)
  if alias.pending then return ref end
  return alias.expand(args)
end

--- The blocks of a source that declare one type.
--- @class nvelope.check.Declaration
--- @field blocks nvelope.types.Block[]
--- @field text string

--- @param path string
--- @param name string
--- @return nvelope.check.Declaration
function Program:find_declaration(path, name)
  local source, src = self:docs(path), self:text(path)
  local out, text = {}, {} --- @type nvelope.types.Block[], string[]
  for _, block in ipairs(source.blocks) do
    for _, declared in ipairs(docs.declarations(src, block.comments)) do
      if declared.name == name and out[#out] ~= block then
        out[#out + 1] = block
        for _, comment in ipairs(block.comments) do
          text[#text + 1] = src:sub(comment.start, comment.stop)
        end
      end
    end
  end
  return { blocks = out, text = table.concat(text, '\n') }
end

--- @param doc nvelope.types.Doc
--- @return boolean
local function has_facts(doc)
  return doc.intrinsic ~= nil or doc.shares_name ~= nil or doc.runs_code ~= nil or doc.writes ~= nil
end

--- Whether a definition only has tags about what the function does, such as
--- `@runs_code`. Another source then defines the function.
--- @param doc nvelope.types.Doc?
--- @return boolean
local function only_adds_facts(doc)
  return doc ~= nil and has_facts(doc) and not doc.has_signature and doc.types[1] == nil
end

--- The place of a word in a line of a source, or of the line when it lacks the word.
--- @param path string
--- @param line integer
--- @param word string
--- @return nvelope.check.Origin
function Program:word_origin(path, line, word)
  local text = vim.split(self:text(path), '\n')[line] or ''
  local at = text:find('%f[%w_]' .. vim.pesc(word) .. '%f[^%w_]')
  return { path = path, line = line, column = at or 1 }
end

--- The lines of a block that declare a type, or one of its fields.
--- @param src string
--- @param block nvelope.types.Block
--- @param name string
--- @param field? string
--- @return integer[]
local function declaring_lines(src, block, name, field)
  local out = {} --- @type integer[]
  if not field then
    for _, comment in ipairs(block.comments) do
      local declared = docs.declarations(src, { comment })[1]
      if declared and declared.name == name then out[#out + 1] = comment.line end
    end
    return out
  end
  for _, class in ipairs(docs.parse(block).classes) do
    for _, declared in ipairs(class.name == name and class.fields or EMPTY) do
      if declared.key == field then out[#out + 1] = declared.line end
    end
  end
  return out
end

--- Where comments declare a type, or one of its fields. It reads the sources again,
--- because a declaration that only moves stays the same for everything else.
--- @param name string
--- @param field? string
--- @return nvelope.check.Origin[]
function Program:type_origins(name, field)
  local out = {} --- @type nvelope.check.Origin[]
  for _, path in ipairs(self.signals:get('names', name) --[[@as string[]|false]] or EMPTY) do
    for _, block in ipairs(self:find_declaration(path, name).blocks) do
      for _, line in ipairs(declaring_lines(self:text(path), block, name, field)) do
        out[#out + 1] = self:word_origin(path, line, field or name)
      end
    end
  end
  return out
end

--- Where the sources of Lua and Neovim define a global path.
--- @param path string
--- @return nvelope.check.Origin[]
function Program:origins(path)
  local out = {} --- @type nvelope.check.Origin[]
  for _, source in ipairs(self:listed('paths', path)) do
    for _, definition in ipairs(self:definitions(source)[path] or EMPTY) do
      local line = definition.statement.line
      local block = self:docs(source).before[line]
      if not only_adds_facts(block and docs.parse(block)) then
        out[#out + 1] = self:word_origin(source, line, assert(path:match '[^.]+$'))
      end
    end
  end
  return #out > 0 and out or self:type_origins(path)
end

--- What a name stands for: a class, an alias, or nothing.
--- @class nvelope.check.Declared
--- @field class? nvelope.check.ClassDecl
--- @field alias? nvelope.check.AliasDecl

--- @param name string
--- @return nvelope.check.Declared
function Program:declarations(name)
  return self.signals:get('declared', name) --[[@as nvelope.check.Declared]]
end

--- Reads every declaration of `name`, so that each part of a class counts.
--- @param name string
--- @param signal nvelope.check.Signal
--- @return nvelope.check.Declared
function Program:read_declared(name, signal)
  local found = {} --- @type nvelope.check.Declared
  -- A declaration can name itself, so the value is there before it is complete.
  signal.value = found
  for _, path in ipairs(self.signals:get('names', name) --[[@as string[]|false]] or EMPTY) do
    local read =
      self.signals:get('declaration', path .. '\n' .. name) --[[@as nvelope.check.Declaration]]
    for _, block in ipairs(read.blocks) do
      self:declare(path, block, name, found, signal)
    end
  end
  return found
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

--- @param path string
--- @param block nvelope.types.Block
--- @param name string
--- @param found nvelope.check.Declared
--- @param signal nvelope.check.Signal
function Program:declare(path, block, name, found, signal)
  local doc = docs.parse(block)
  for _, class in ipairs(doc.classes) do
    if class.name == name then
      self:declare_class(path, class, class == doc.classes[#doc.classes], found, signal)
    end
  end
  for _, alias in ipairs(doc.aliases) do
    if alias.name == name and not found.alias then
      local params, vars = self:type_vars(alias.params)
      local body --- @type nvelope.check.Type?
      -- An alias that names itself has to come back to the same type, or a walk
      -- through its fields never ends.
      local expanded = {} --- @type table<string, nvelope.check.Type>
      --- @param args nvelope.check.Type[]
      --- @return nvelope.check.Type
      local function open_with(args)
        local decl = assert(found.alias)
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
        local key = T.ids(args)
        expanded[key] = expanded[key] or relate.subst(body, map)
        return expanded[key]
      end
      --- @param args nvelope.check.Type[]
      --- @return nvelope.check.Type
      local function expand(args)
        return expanded[T.ids(args)]
          or self.signals:within(signal, function() return open_with(args) end)
      end
      found.alias = { id = new_id(), name = name, params = params, pending = true, expand = expand }
      expand {}
    end
  end
  if not doc.enum or doc.enum.name ~= name or found.alias then return end
  local body = self.signals:get('enum', path .. '\n' .. name) --[[@as nvelope.check.Type]]
  found.alias = { id = new_id(), name = name, params = {}, expand = function() return body end }
end

--- The values, or the keys, of the table below an `@enum`.
--- @param path string
--- @param name string
--- @return nvelope.check.Type
function Program:enum(path, name)
  local members = {} --- @type nvelope.check.Type[]
  local block = assert(self:find_declaration(path, name).blocks[1])
  local enum = assert(docs.parse(block).enum)
  visit(self:tree(path).chunk, {
    TableExpr = function(node)
      if node.start < block.stop or #members > 0 then return end
      for _, field in ipairs(node.fields) do
        local value = field.value
        if enum.keys and field.style == 'named' then
          members[#members + 1] = T.literal(field.key.name.text)
        elseif not enum.keys then
          members[#members + 1] = self.static(value)
        end
      end
      return 'stop'
    end,
  })
  return #members > 0 and T.union(members) or T.any
end

--- @param path string
--- @param doc nvelope.types.DocClass
--- @param last boolean whether the block's code belongs to this class
--- @param found nvelope.check.Declared
--- @param signal nvelope.check.Signal
function Program:declare_class(path, doc, last, found, signal)
  local class = found.class
  if not class then
    local params, vars = self:type_vars(doc.params)
    local fields = {
      id = new_id(),
      name = doc.name,
      params = params,
      vars = vars,
      declared = {},
      docs = {},
      sources = {},
      cache = {},
    }
    class = fields --[[@as nvelope.check.ClassDecl]]
    found.class = class
    self:class_methods(class, signal)
  end
  table.insert(class.docs, doc)
  class.is_library = class.is_library
    or globals.std_sources[path] ~= nil
    or vim.startswith(path, self.runtime .. '/')
  if last then class.sources[#class.sources + 1] = path end
  for _, field in ipairs(doc.fields) do
    if field.key ~= nil and not class.declared[field.key] then class.declared[field.key] = field end
  end
end

--- @param class nvelope.check.ClassDecl
--- @param signal nvelope.check.Signal the one that holds the class, so what its comments name is read for it
function Program:class_methods(class, signal)
  --- @generic T
  --- @param fn fun(): T
  --- @return T
  local function read(fn) return self.signals:within(signal, fn) end

  --- Adds what the tags of a method such as `vim.SystemObj.wait` say.
  --- @param field nvelope.check.ShapeField
  --- @param name nvelope.check.Key
  local function add_facts(field, name)
    local t = field.type
    if t.k == 'fn' and not t.facts then
      t.facts = self:facts(class.name .. '.' .. tostring(name))
    end
  end

  --- @param name nvelope.check.Key
  function class.field(name)
    local cached = class.cache[name]
    if cached then return cached end
    local declared = class.declared[name]
    if not declared then return class.member(name) end
    return read(function()
      local field = { type = self:resolve(declared.type, class.vars), optional = declared.optional }
      add_facts(field, name)
      class.cache[name] = field
      return field
    end)
  end

  --- Calls `see` with each source whose code can say something about the class,
  --- until it returns a value.
  --- @generic T
  --- @param see fun(file: nvelope.check.File): T?
  --- @return T?
  local function first_of(see)
    for _, path in ipairs(class.sources) do
      local file = self:file(path)
      self.learn(file)
      local found = see(file)
      if found ~= nil then return found end
    end
    return nil
  end

  --- @param name nvelope.check.Key
  function class.member(name)
    --- @param file nvelope.check.File
    --- @return nvelope.check.ShapeField?
    local function given(file)
      local members = file.members[class]
      return members and members[name]
    end
    local member = first_of(given)
    if member then add_facts(member, name) end
    return member
  end

  function class.members()
    local out = {}
    first_of(function(file) out = vim.tbl_extend('keep', out, file.members[class] or {}) end)
    return out
  end

  --- @param name nvelope.check.Key
  function class.is_given(name)
    return class.member(name) ~= nil
      or first_of(function(file) return (file.provided[class] or EMPTY)[name] end) == true
  end

  function class.called()
    return first_of(function(file) return file.called[class] end)
  end

  local parents, index = nil, nil --- @type nvelope.check.Type[]?, nvelope.check.Entry[]?
  local call --- @type (nvelope.check.Fn|false)?
  function class.parents()
    if parents then return parents end
    -- A parent can name this class again, so the list is there before it is full.
    local found = {}
    parents = found
    read(function()
      for _, doc in ipairs(class.docs) do
        for _, parent in ipairs(doc.parents) do
          found[#found + 1] = self:resolve(parent, class.vars)
        end
      end
    end)
    return found
  end
  function class.index()
    if index then return index end
    local found = {}
    index = found
    read(function()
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
    end)
    return found
  end
  local function find_call()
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
    local fn = #found > 0 and relate.call_of(T.intersection(found)) or nil
    if fn and class.is_library then
      fn.is_library, fn.facts = true, self:facts(class.name)
    end
    return fn or false
  end
  function class.call()
    if call == nil then call = read(find_call) end
    return call or nil
  end
  --- @param name string
  local function find_operators(name)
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
  --- @param name string
  function class.operators(name)
    return read(function() return find_operators(name) end)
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
      out.rest = self:resolve(node, vars)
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
  local kind = node.kind
  if kind == 'name' then return self:named(node, vars) end
  if kind == 'literal' then return T.literal(node.value) end
  if kind == 'optional' then return T.optional(self:resolve(node.inner, vars)) end
  if kind == 'array' then return T.array(self:resolve(node.item, vars)) end
  if kind == 'variadic' then
    local inner = self:resolve(node.inner, vars)
    -- `R...` stands for several types, also when `@generic R` does not say so.
    if inner.k == 'var' then inner.variadic = true end
    return inner
  end
  if kind == 'template' then return T.new { k = 'template', inner = vars[node.name] or T.any } end
  if kind == 'union' or kind == 'intersection' then
    local members = {}
    for i, member in ipairs(node.members) do
      members[i] = self:resolve(member, vars)
    end
    return kind == 'union' and stated_union(members) or T.intersection(members)
  end
  if kind == 'tuple' then
    local list = {}
    for i, item in ipairs(node.items) do
      list[i] = { type = item }
    end
    return T.tuple(self:pack(list, vars))
  end
  if kind == 'table' then
    local fields, index = {}, {}
    for _, field in ipairs(node.fields) do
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
      T.new { k = 'keyof', inner = self:resolve(node.inner, vars) },
      { [T.self] = T.self }
    )
  end
  if kind == 'index' then
    local inner, key = self:resolve(node.object, vars), self:resolve(node.key, vars)
    local access = T.new { k = 'access', inner = inner, key = key }
    if relate.has_vars(inner) or relate.has_vars(key) then return access end
    return relate.subst(access, { [T.self] = T.self })
  end
  if kind == 'mapped' then
    local key = T.new { k = 'var', name = node.name }
    local inner = setmetatable({ [node.name] = key }, { __index = vars })
    local keys = node.keys
    local source = keys.kind == 'keyof'
      and T.new { k = 'keyof', inner = self:resolve(keys.inner, vars) }
      or self:resolve(keys, vars)
    return T.new { k = 'mapped', key = key, keys = source, val = self:resolve(node.value, inner) }
  end
  if kind == 'function' then return self:function_type(node, vars) end
  return T.any
end

--- @param node nvelope.types.Function
--- @param vars table<string, nvelope.check.Type>
--- @return nvelope.check.Type
function Program:function_type(node, vars)
  local tparams, inner = self:type_vars(node.type_params, vars)
  local params, vararg, after_vararg = {}, nil, nil
  for _, param in ipairs(node.params) do
    local read = param.type and self:resolve(param.type, inner) or T.any
    if param.name == '...' then
      vararg, after_vararg = read, 0
    else
      after_vararg = after_vararg and after_vararg + 1
      params[#params + 1] = { name = param.name, type = read, optional = param.optional or nil }
    end
  end
  return T.new {
    k = 'fn',
    tparams = tparams,
    params = params,
    vararg = vararg,
    after_vararg = after_vararg,
    rets = { self:pack(node.returns, inner) },
    unstated = #node.returns == 0 or nil,
    async = node.async,
  }
end

--- @param doc nvelope.types.Doc
--- @param params nvelope.check.Param[]
--- @return nvelope.check.Facts?
local function facts_of(doc, params)
  if not has_facts(doc) then return nil end
  local out = { operation = doc.intrinsic and doc.intrinsic.name, runs_code = doc.runs_code } --- @type nvelope.check.Facts
  for i, param in ipairs(params) do
    if param.name == doc.shares_name then out.shares_name = i end
  end
  for _, name in ipairs(doc.writes or EMPTY) do
    for i, param in ipairs(params) do
      if param.name == name then
        out.writes = out.writes or {}
        table.insert(out.writes, i)
      end
    end
  end
  return out
end

--- The type of a function that a source writes out, from its annotations.
--- @param file nvelope.check.File
--- @param body Body the parameters and the block
--- @param doc nvelope.types.Doc?
--- @param vars table<string, nvelope.check.Type>?
--- @param self_type nvelope.check.Type? for a method
--- @return nvelope.check.Fn
function Program:signature(file, body, doc, vars, self_type)
  local tparams = {} --- @type nvelope.check.Var[]
  local inner = vars or {}
  if doc and #doc.generics > 0 then
    -- Each time a function is evaluated, its type parameters are the same ones.
    local known = file.doc_vars[doc]
    if not known then
      local list, by_name = self:type_vars(doc.generics, vars)
      known = { list = list, vars = by_name }
      file.doc_vars[doc] = known
    end
    tparams, inner = known.list, known.vars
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
    if read.k == 'fn' then
      read.tparams = vim.list_extend(read.tparams or {}, tparams)
      read.async = read.async or doc and doc.is_async or nil
      if doc and #doc.return_overloads > 0 then read.rets = rets end
      overloads[#overloads + 1] = read
    end
  end
  local cast = doc and doc.return_cast
  local fn = T.new {
    k = 'fn',
    tparams = tparams,
    params = params,
    vararg = vararg,
    rets = rets,
    stated = rets ~= nil,
    async = doc and doc.is_async or nil,
    overloads = overloads,
    method = self_type ~= nil or nil,
    node = body,
    file = file,
    vars = inner,
    facts = doc and facts_of(doc, params) or nil,
    cast = cast and { name = cast.name, type = self:resolve(cast.type, inner) } or nil,
  }
  return fn --[[@as nvelope.check.Fn]]
end

--------------------------------------------------------------------------------
-- Globals and modules
--------------------------------------------------------------------------------

--- @param path string
--- @return table<string, nvelope.check.GlobalDefinition[]>
function Program:definitions(path)
  return self.signals:get(
    'definitions',
    path
  ) --[[@as table<string, nvelope.check.GlobalDefinition[]>]]
end

--- @param of 'paths'|'children'
--- @param path string
--- @return string[]
function Program:listed(of, path)
  return self.signals:get(of, path) --[[@as string[]|false]] or EMPTY
end

--- Whether a source defines something below a global path.
--- @param path string
--- @return boolean
function Program:has_members(path)
  return self.signals:get('has_members', path) --[[@as boolean]]
end

--- @param path string
--- @return boolean
function Program:find_members(path)
  for _, child in ipairs(self:listed('children', path)) do
    for _, source in ipairs(self:listed('paths', child)) do
      for _, definition in ipairs(self:definitions(source)[child] or EMPTY) do
        local block = self:docs(source).before[definition.statement.line]
        if not only_adds_facts(block and docs.parse(block)) then return true end
      end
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
  if statement.kind == 'FunctionStmt' then return self:signature(file, statement.body, doc) end
  if doc and doc.types[1] then return self:resolve(doc.types[1]) end
  local value = definition.value
  if not value then return nil end
  -- The comment above `M.get = memoize(function(…) … end)` is about `M.get`.
  for _, argument in ipairs(doc and doc.has_signature and value.arguments or EMPTY) do
    if argument.kind == 'FunctionExpr' then value = argument end
  end
  if value.kind == 'FunctionExpr' then return self:signature(file, value.body, doc) end
  local alias = nodes.dotted(value)
  if alias and alias ~= path and globals.is_library(alias) then return self:global(alias) end
  if value.kind == 'OperatorExpr' and value.arguments then
    local module = nodes.string_value(value.arguments[1])
    local loader = module and self:global(nodes.dotted(value.left) or '')
    if module and loader and loader.facts and loader.facts.operation == 'require' then
      return self:module(module)
    end
  end
  return nil
end

--- The type of a global path such as `vim.api.nvim_get_current_buf`, or nil
--- when nothing defines it. When several sources define it, the first definition
--- with an annotation gives the type. A definition with only tags about what the
--- function does, such as `@runs_code`, adds them, and does not define the path. A
--- path that is also the name of a class is a table.
--- @param path string
--- @return nvelope.check.Type?
function Program:global(path)
  local found = self.signals:get('global', path) --[[@as nvelope.check.Global]]
  return found.type
end

--- @class nvelope.check.Global
--- @field type? nvelope.check.Type
--- @field facts? nvelope.check.Facts what the tags of a definition without a type say

--- @param path string
--- @param signal nvelope.check.Signal
--- @return nvelope.check.Global
function Program:find_global(path, signal)
  local out = { type = T.any } --- @type nvelope.check.Global
  signal.value = out
  local found --- @type nvelope.check.Type?
  local is_defined = false
  local is_annotated = false
  for _, source in ipairs(self:listed('paths', path)) do
    local file = self:file(source)
    for _, definition in ipairs(self:definitions(source)[path] or EMPTY) do
      local doc = self:doc_at(file, definition.statement.line)
      local annotates = doc ~= nil and (doc.types[1] ~= nil or doc.has_signature)
      local adds_facts = only_adds_facts(doc)
      is_defined = is_defined or not adds_facts
      if adds_facts or not found or annotates and not is_annotated then
        local t = self:defined(file, path, definition)
        if adds_facts then
          out.facts = t and t.facts
          t = nil
        end
        if t then
          found, is_annotated = t, annotates
        end
      end
    end
    if is_annotated then break end
  end
  local is_table = self:is_declared(path) or self:has_members(path)
  if not found and is_table then found = T.namespace(path) end
  if not found and is_defined then found = T.any end
  if found and found.k == 'fn' then
    found.is_library = true
    found.facts = found.facts or out.facts
  end
  out.type = found
  if found then self:add_member_facts(path, found) end
  return out
end

--- The names of the globals that Lua and Neovim define.
--- @return string[]
function Program:globals()
  local catalog = self.signals:get('catalog', '') --[[@as nvelope.check.Catalog]]
  local found = {} --- @type table<string, true>
  for path in pairs(catalog.paths) do
    found[assert(path:match '^[^.]+')] = true
  end
  local out = vim.tbl_keys(found)
  table.sort(out)
  return out
end

--- @param name string
--- @return boolean
function Program:is_declared(name) return self.signals:get('names', name) ~= false end

--- Adds what the tags of `vim.uv.run` say to the field `run` of the module that
--- `vim.uv` holds.
--- @param path string
--- @param t nvelope.check.Type
function Program:add_member_facts(path, t)
  if t.k == 'namespace' then return end
  for _, child in ipairs(self:listed('children', path)) do
    local known = not self:global(child) and self:facts(child)
    local member = known and relate.member(t, child:sub(#path + 2))
    if member and member.k == 'fn' then member.facts = member.facts or known end
  end
end

--- What the tags of a global path say that its function does.
--- @param path string
--- @return nvelope.check.Facts?
function Program:facts(path)
  local found = self.signals:get('global', path) --[[@as nvelope.check.Global]]
  return found.facts
end

--- @param name string
--- @return string?
function Program:find_module(name)
  local rel = name:gsub('%.', '/')
  for _, base in ipairs { self.root .. '/lua/', self.root .. '/', self.runtime .. '/' } do
    for _, suffix in ipairs { '.lua', '/init.lua' } do
      local path = base .. rel .. suffix
      if self.signals:get('exists', path) then return path end
    end
  end
  return nil
end

--- What the file at `path` returns.
--- @param path string
--- @param shown string
--- @return nvelope.check.Type
function Program:returned(path, shown)
  return T.ref({
    id = new_id(),
    name = shown,
    params = {},
    expand = function() return self:exports(path) end,
  }, {})
end

--- What `dofile(name)` returns, or nil when the project has no such file.
--- @param name string
--- @return nvelope.check.Type?
function Program:script(name)
  local path = vim.fs.normalize(self.root .. '/' .. name)
  if not self.signals:get('exists', path) then return nil end
  return self:returned(path, ("dofile '%s'"):format(name))
end

--- What `require(name)` returns. Its source is read only when something looks
--- inside the result.
--- @param name string
--- @return nvelope.check.Type? nil when there is no such module
function Program:module(name)
  return self.signals:get('module', name) --[[@as nvelope.check.Type?]]
end

--- @param name string
--- @return nvelope.check.Type?
function Program:load_module(name)
  local result = self:global('package.loaded.' .. name)
  if not result then
    local path = self:find_module(name)
    if path then result = self:returned(path, ("require '%s'"):format(name)) end
  end
  return result
end

--- @param path string
--- @return nvelope.check.Type
function Program:exports(path)
  local file = self:file(path)
  self.learn(file)
  -- What this says depends on another file, so no cache may keep an answer.
  T.opened = T.opened + 1
  if file.state == 'running' and not file.exports then return T.any end
  return file.exports and file.exports[1] or T['nil']
end

return { open = open }
