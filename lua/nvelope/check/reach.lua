local Lexer = require 'nvelope.parser.lexer'
local T = require 'nvelope.check.types'
local TokenKind = require('nvelope.parser.token').TokenKind
local conventions = require 'nvelope.check.conventions'
local definitions = require 'nvelope.check.definitions'
local docs = require 'nvelope.types.docs'
local nodes = require 'nvelope.parser.nodes'
local relate = require 'nvelope.check.relate'
local requires = require 'nvelope.transform.requires'
local visit = require 'nvelope.parser.visit'

--- Finds what the code of a project can reach: from what its entry modules
--- return and what its top-level code does, through each variable and field that
--- the reached code reads. `nvl check` reports the functions that it does not
--- reach, and `nvelope.check.shake` removes the statements that it does not reach.
---
--- A read of `M.name`, where `M` is always the same table, reaches that table's
--- own field. Any other read reaches the functions that its type names. When the
--- type does not say which function it gives, the read reaches every function
--- with that name, so a gap in the types hides an unused function instead of
--- reporting a used one.
local M = {}

--- What reading one field can give, as the flow recorded it.
--- @class nvelope.check.FieldRead
--- @field bodies table<Node, true> the functions, by their bodies
--- @field loose boolean whether the type leaves open which function it is
--- @field blind? boolean whether neither the table nor the field is known
--- @field open? table<string, true> for a computed key, the fields it can name whose type leaves open which function they hold

--- A definition, with what the walk needs to know about it.
--- @class nvelope.check.Reachable: nvelope.check.Definition
--- @field class? nvelope.check.Class the class whose table holds the field
--- @field hidden boolean whether it is not meant for the project's users

--- How the code uses a table: `exact` when only as `M.name`, `typed` when also
--- as a metatable or by its methods, which the types follow, and `free` when a
--- value of it goes where nothing follows it, such as to a function.
--- @alias nvelope.check.TableUse 'exact'|'typed'|'free'

--- @param read nvelope.check.FieldRead
--- @param t nvelope.check.Type what the read gives
function M.record(read, t)
  for _, member in ipairs(T.members(T.force(t))) do
    member = T.writable(T.force(member))
    if member.k == 'fn' and member.node then
      read.bodies[member.node] = true
    elseif member.k == 'intersection' then
      for _, part in ipairs(member.members) do
        M.record(read, part)
      end
    elseif
      member.k == 'any'
      or member.k == 'unknown'
      or member.k == 'function'
      or member.k == 'fn'
      or member.k == 'var'
    then
      read.loose = true
    end
  end
end

--- Every field of `t` that code gave it or a comment declares.
--- @param t nvelope.check.Type
--- @return table<nvelope.check.Key, nvelope.check.ShapeField>
local function all_fields(t)
  local out = vim.tbl_extend('force', {}, relate.fields(t) or {})
  if t.k == 'shape' and t.meta then
    out = vim.tbl_extend('keep', out, all_fields(T.force(t.meta)))
  end
  if t.k ~= 'class' then return out end
  out = vim.tbl_extend('keep', out, t.decl.members)
  for _, parent in ipairs(relate.parents(t)) do
    out = vim.tbl_extend('keep', out, all_fields(parent))
  end
  return out
end

--- The kinds of type that say nothing about which table a value is.
--- @type table<string, true>
local OPAQUE = { any = true, unknown = true, table = true, var = true }

--- Records a read whose key only runs of the program know.
--- @param read nvelope.check.FieldRead
--- @param t nvelope.check.Type the table that is read
function M.record_all(read, t)
  for _, member in ipairs(T.members(T.force(t))) do
    member = T.writable(T.force(member))
    read.blind = read.blind or OPAQUE[member.k] ~= nil
    for name, field in pairs(all_fields(member)) do
      local one = { bodies = read.bodies, loose = false } --- @type nvelope.check.FieldRead
      M.record(one, field.type)
      if one.loose and type(name) == 'string' then
        read.open = read.open or {}
        read.open[name] = true
      end
      read.loose = read.loose or one.loose
    end
  end
end

--- The functions that users of the project can reach from what its entry
--- modules return: fields, methods, and those of each type that these give or
--- take.
--- @param exports nvelope.check.Type[]
--- @param definitions table<Node, nvelope.check.Reachable> those of functions, by body
--- @param by_name table<string, nvelope.check.Reachable[]>
--- @return nvelope.check.Reachable[]
local function public(exports, definitions, by_name)
  local found, seen, pending = {}, {}, vim.list_slice(exports)
  --- @param t nvelope.check.Type?
  local function add(t) pending[#pending + 1] = t end
  --- @param packs nvelope.check.Pack[]
  local function add_packs(packs)
    for _, pack in ipairs(packs) do
      vim.list_extend(pending, pack)
      add(pack.rest)
    end
  end
  --- @param t nvelope.check.Type a class or a shape
  local function add_fields(t)
    for name, field in pairs(all_fields(t)) do
      local definition = field.type.k == 'fn' and definitions[field.type.node]
      local hidden = definition and definition.hidden
        or type(name) == 'string' and name:sub(1, 1) == '_'
      if not hidden then add(field.type) end
      -- Neither a comment that declares the field nor a plain value names
      -- the statement that sets it.
      if not hidden and not (field.type.k == 'fn' and field.type.node) then
        for _, implementation in ipairs(by_name[name] or {}) do
          found[#found + 1] = implementation
        end
      end
    end
    for _, entry in ipairs(relate.index_of(t)) do
      add(entry.val)
    end
  end
  while #pending > 0 do
    local given = T.writable(assert(table.remove(pending)))
    local t = T.writable(T.force(given))
    -- The arguments of a generic type that names itself can grow without end.
    local key = given.k == 'ref' and given.decl or t.k == 'class' and t.decl or t
    if not seen[key] then
      seen[key] = true
      if given.k == 'ref' then vim.list_extend(pending, given.args) end
      if t.k == 'fn' then
        found[#found + 1] = definitions[t.node]
        for _, param in ipairs(t.params) do
          add(param.type)
        end
        add_packs(relate.hooks.rets(t))
      end
      if t.k == 'shape' or t.k == 'class' then add_fields(t) end
      if t.k == 'tuple' then add_packs { t.items } end
      vim.list_extend(pending, t.members or {})
      vim.list_extend(pending, t.args or {})
      add(t.call)
      add(t.item)
      add(t.val)
    end
  end
  return found
end

--- @param class nvelope.check.Class
--- @param ancestor nvelope.check.ClassDecl a class's declaration
--- @return boolean
local function extends(class, ancestor)
  for _, parent in ipairs(relate.parents(class)) do
    if parent.k == 'class' and (parent.decl == ancestor or extends(parent, ancestor)) then
      return true
    end
  end
  return false
end

--------------------------------------------------------------------------------
-- Tables
--------------------------------------------------------------------------------

--- @class nvelope.check.Tables
--- @field held_by table<Node|Binding, Binding> the table that a variable, or a `require` call, always gives, by the variable that its own module declares
--- @field use table<Binding, nvelope.check.TableUse>

--- @param node Node
--- @return Node? base the `M` of `M.name` and `M['name']`
local function base_of_field(node)
  if node.arguments or not node.left then return nil end
  if node.op == '.' or node.op == '?.' then return node.left end
  if node.op ~= '[' and node.op ~= '?.[' then return nil end
  return node.right.kind == 'StringExpr' and node.left or nil
end

--- The nodes of `file` that use a table without letting go of it, by how.
--- @param chunk Chunk
--- @param operations table<Node, string> `Flow.operations`
--- @return table<Node, nvelope.check.TableUse>
local function followed_uses(chunk, operations)
  local out = {} --- @type table<Node, nvelope.check.TableUse>
  local last = chunk.body.body[#chunk.body.body]
  if last and last.kind == 'ReturnStmt' and #last.values == 1 then out[last.values[1]] = 'exact' end
  visit(chunk, {
    OperatorExpr = function(node)
      local base = base_of_field(node)
      if base then out[base] = 'exact' end
      if node.op == ':' or node.op == '?.:' then out[assert(node.left)] = 'typed' end
      local arguments = operations[node] == 'setmetatable' and node.arguments
      local meta = arguments and arguments[2]
      if meta then out[meta] = 'typed' end
    end,
    AssignStmt = function(node)
      local target = node.targets[1]
      local value = node.values[1]
      local is_index = #node.targets == 1
        and target
        and target.kind == 'OperatorExpr'
        and target.op == '.'
        and target.right.name.text == '__index'
      if value and is_index then out[value] = 'typed' end
    end,
    TableField = function(node)
      local key = node.style == 'named' and node.key
      if key and key.name.text == '__index' then out[node.value] = 'typed' end
    end,
  })
  return out
end

--- @param program nvelope.check.Program
--- @param own nvelope.check.File[]
--- @param made table<Binding, true> the variables that always hold a table made where they are declared
--- @param is_entry fun(file: nvelope.check.File): boolean
--- @param operations table<Node, string> `Flow.operations`
--- @return nvelope.check.Tables
local function find_tables(program, own, made, is_entry, operations)
  local held_by, use = {}, {} --- @type table<Node|Binding, Binding>, table<Binding, nvelope.check.TableUse>
  local returned = {} --- @type table<string, Binding> by path
  local imported = {} --- @type table<Binding, true>
  for binding in pairs(made) do
    held_by[binding], use[binding] = binding, 'exact'
  end
  for _, file in ipairs(own) do
    local body = program:chunk(file).body.body
    local last = body[#body]
    local value = last and last.kind == 'ReturnStmt' and #last.values == 1 and last.values[1]
    local binding = value and file.scope.binding_of[value]
    if binding and made[binding] then
      returned[file.path] = binding
      imported[binding] = is_entry(file) or nil
    end
  end

  --- @param of Binding
  --- @param how nvelope.check.TableUse
  local function note(of, how)
    if use[of] ~= 'free' and how ~= 'exact' then use[of] = how end
  end
  local any_module = false
  for _, file in ipairs(own) do
    local chunk = program:chunk(file)
    local loaded = requires(chunk)
    local uses = followed_uses(chunk, operations)
    local loads = {} --- @type table<Node, Binding>
    for node, load in pairs(loaded.calls) do
      local path = load.module and program:find_module(load.module)
      local of = path and returned[path]
      any_module = any_module or not load.module
      if of then
        imported[of] = true
        if load.passed then note(of, 'free') end
        loads[node], held_by[node] = of, of
      end
    end
    visit(chunk, {
      LocalStmt = function(node)
        for i, name in ipairs(node.names) do
          local binding, value = assert(file.scope.binding_of[name]), node.values[i]
          local of = value and loads[value]
          if of and #binding.writes == 0 then
            held_by[binding], uses[value] = of, 'exact'
          end
        end
      end,
      NameExpr = function(name)
        local binding = file.scope.binding_of[name]
        local of = binding and held_by[binding]
        if of and name ~= binding.declaration then note(of, uses[name] or 'free') end
      end,
      leave = {
        OperatorExpr = function(node)
          if loads[node] then note(loads[node], uses[node] or 'free') end
        end,
      },
    })
  end
  for _, binding in pairs(returned) do
    if any_module or not imported[binding] then use[binding] = 'free' end
  end
  return { held_by = held_by, use = use }
end

--------------------------------------------------------------------------------
-- Reads
--------------------------------------------------------------------------------

--- The definitions of a project, by each way that code can name one.
--- @class nvelope.check.Index
--- @field list nvelope.check.Reachable[]
--- @field by_statement table<Statement, nvelope.check.Reachable>
--- @field by_body table<Node, nvelope.check.Reachable> those of functions in a field
--- @field by_name table<string, nvelope.check.Reachable[]> those of fields
--- @field by_binding table<Binding, nvelope.check.Reachable[]> those of variables
--- @field tables nvelope.check.Tables

--- The definitions that a read can give through its type.
--- @param read nvelope.check.FieldRead? nil when the flow never reached the read
--- @param name string? the field's name, when the code writes it out
--- @param index nvelope.check.Index
--- @return nvelope.check.Reachable[]
local function given_by(read, name, index)
  local out = {} --- @type nvelope.check.Reachable[]
  for body in pairs(read and read.bodies or {}) do
    out[#out + 1] = index.by_body[body]
  end
  local named = name and index.by_name[name] or {}
  for _, definition in ipairs(named) do
    local inherits = false
    for _, other in ipairs(named) do
      inherits = inherits
        or read ~= nil
          and other.body ~= nil
          and read.bodies[other.body] ~= nil
          and definition.class ~= nil
          and other.class ~= nil
          and extends(definition.class, other.class.decl)
    end
    local is_open = not read or read.loose or not definition.body
    local is_exact = index.tables.use[definition.table] == 'exact'
    if inherits or is_open and not is_exact then out[#out + 1] = definition end
  end
  return out
end

--- The fields that code in a string reads. Neovim runs such code later, as in
--- `<cmd>lua require('demo').run()<cr>`. A string holds code when it calls
--- `require` with a string.
--- @param text string
--- @return string[]
local function names_in_code(text)
  local tokens, lexer = {}, Lexer.new(text) --- @type Token[]
  while lexer:peek().kind ~= TokenKind.EOF do
    tokens[#tokens + 1] = lexer:next()
  end
  --- @param i integer
  --- @return string?
  local function name_at(i)
    local token = tokens[i]
    return token and token.kind == TokenKind.Name and token.text or nil
  end
  --- @param i integer
  --- @return TokenKind?
  local function kind_at(i) return tokens[i] and tokens[i].kind end

  local names, is_code = {}, false
  for i in ipairs(tokens) do
    if name_at(i) == 'require' then
      local argument = kind_at(i + 1) == TokenKind.LParen and kind_at(i + 2) or kind_at(i + 1)
      is_code = is_code or argument == TokenKind.String or argument == TokenKind.LongString
    end
    local reads_field = kind_at(i - 1) == TokenKind.Dot or kind_at(i - 1) == TokenKind.Colon
    if reads_field then names[#names + 1] = name_at(i) end
  end
  return is_code and names or {}
end

--- What one top-level statement can reach.
--- @param statement Statement
--- @param file nvelope.check.File
--- @param index nvelope.check.Index
--- @param reads table<Node, nvelope.check.FieldRead>
--- @return nvelope.check.Reachable[] reached
--- @return boolean blind whether it reads any field of a table that it does not know
local function reached_by(statement, file, index, reads)
  local out, blind = {}, false
  local assigned = {} --- @type table<Node, true>
  visit(statement, {
    FunctionStmt = function(node) assigned[node.target] = true end,
    AssignStmt = function(node)
      for _, target in ipairs(node.targets) do
        assigned[target] = true
      end
    end,
    NameExpr = function(name)
      vim.list_extend(out, index.by_binding[file.scope.binding_of[name]] or {})
    end,
    OperatorExpr = function(node)
      if assigned[node] then return end
      local read = reads[node]
      local _, name = definitions.field_of(node, file.scope)
      if not name then
        local computed = not node.arguments and (node.op == '[' or node.op == '?.[')
        blind = blind or (read and read.blind or computed and not read) == true
        vim.list_extend(out, given_by(read, nil, index))
        for open in pairs(read and read.open or {}) do
          vim.list_extend(out, given_by(read, open, index))
        end
        return
      end
      local held_by = index.tables.held_by
      local of = held_by[node.left] or held_by[file.scope.binding_of[node.left]]
      for _, definition in ipairs(of and index.by_name[name] or {}) do
        if definition.table == of then out[#out + 1] = definition end
      end
      if not of or index.tables.use[of] ~= 'exact' then
        vim.list_extend(out, given_by(read, name, index))
      end
    end,
    StringExpr = function(node)
      for _, name in ipairs(names_in_code(nodes.string_value(node) or '')) do
        vim.list_extend(out, index.by_name[name] or {})
      end
    end,
  })
  return out, blind
end

--------------------------------------------------------------------------------
-- Walk
--------------------------------------------------------------------------------

--- @param file nvelope.check.File
--- @param definition nvelope.check.Definition
--- @return nvelope.check.Reachable
local function reachable(file, definition)
  local out = definition --[[@as nvelope.check.Reachable]]
  local block = file.docs.before[definition.statement.line]
  out.class = out.table and assert(file.info[out.table]).class
  out.hidden = (out.name or ''):sub(1, 1) == '_' or block ~= nil and docs.parse(block).is_private
  return out
end

--- Whether Lua or Neovim uses the field without a read in the project: a
--- metamethod, or the `check` that `:checkhealth` calls.
--- @param definition nvelope.check.Reachable
--- @return boolean
local function is_called_by_name(definition)
  return (definition.name or ''):sub(1, 2) == '__'
    or conventions.is_called(definition.file.path, definition.name)
end

--- The definitions in `own` that nothing reaches.
--- @param program nvelope.check.Program
--- @param own nvelope.check.File[]
--- @param flow nvelope.check.Flow after it checked `own`
--- @param removes? boolean whether the caller removes what is not reached, so that a table that nothing follows keeps every field
--- @return nvelope.check.Reachable[] unreached
--- @return nvelope.check.Reachable[] exported what users of the project can reach
function M.unreached(program, own, flow, removes)
  --- @param file nvelope.check.File
  --- @return boolean
  local function is_entry(file) return conventions.is_entry(file.path:sub(#program.root + 2)) end
  own = vim.tbl_filter(function(file) return #file.errors == 0 end, own)

  local made = {} --- @type table<Binding, true>
  --- @type nvelope.check.Index
  local index = {
    list = {},
    by_statement = {},
    by_body = {},
    by_name = {},
    by_binding = {},
    tables = { held_by = {}, use = {} },
  }
  for _, file in ipairs(own) do
    local found, tables = definitions.find(program, file)
    made = vim.tbl_extend('force', made, tables)
    for _, definition in ipairs(found) do
      table.insert(index.list, reachable(file, definition))
    end
  end
  index.tables = find_tables(program, own, made, is_entry, flow.operations)

  --- Whether a walk that does not reach the definition proves that it is unused.
  --- @param definition nvelope.check.Reachable
  --- @param blind boolean
  --- @return boolean
  local function is_provable(definition, blind)
    if not definition.table then return true end
    local use = index.tables.use[definition.table]
    if use == 'exact' then return true end
    if not definition.body or not flow.followed[definition.node] then return false end
    return not removes or use == 'typed' and not blind
  end

  --- @generic K
  --- @param map table<K, nvelope.check.Reachable[]>
  --- @param key K
  --- @param definition nvelope.check.Reachable
  local function add(map, key, definition)
    map[key] = map[key] or {}
    table.insert(map[key], definition)
  end
  for _, definition in ipairs(index.list) do
    index.by_statement[definition.statement] = definition
    if definition.body then index.by_body[definition.body] = definition end
    if definition.name then add(index.by_name, definition.name, definition) end
    for _, binding in ipairs(definition.bindings) do
      add(index.by_binding, binding, definition)
    end
  end

  local pending, blind = {}, false --- @type nvelope.check.Reachable[], boolean
  local inside = {} --- @type table<nvelope.check.Reachable, nvelope.check.Reachable[]>
  for _, file in ipairs(own) do
    for _, statement in ipairs(program:chunk(file).body.body) do
      local definition = index.by_statement[statement]
      local reached, is_blind = reached_by(statement, file, index, flow.reads)
      blind = blind or is_blind
      if definition then
        inside[definition] = reached
      else
        vim.list_extend(pending, reached)
      end
    end
  end
  for _, definition in ipairs(index.list) do
    if not is_provable(definition, blind) or is_called_by_name(definition) then
      pending[#pending + 1] = definition
    end
  end

  local exports = {} --- @type nvelope.check.Type[]
  for _, file in ipairs(own) do
    local exported = is_entry(file) and file.exports and file.exports[1]
    if exported then exports[#exports + 1] = exported end
  end
  local exported = public(exports, index.by_body, index.by_name)
  vim.list_extend(pending, exported)

  local used = {} --- @type table<nvelope.check.Reachable, true>
  while #pending > 0 do
    local definition = assert(table.remove(pending))
    if not used[definition] then
      used[definition] = true
      vim.list_extend(pending, inside[definition] or {})
    end
  end
  local unreached = vim.tbl_filter(function(definition) return not used[definition] end, index.list)
  return unreached, exported
end

return M
