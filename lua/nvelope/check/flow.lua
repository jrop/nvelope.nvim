local Place = require 'nvelope.check.place'
local State = require 'nvelope.check.state'
local T = require 'nvelope.check.types'
local disable = require 'nvelope.check.disable'
local docs = require 'nvelope.types.docs'
local globals = require 'nvelope.check.globals'
local lua_format = require 'nvelope.check.lua_format'
local lua_pattern = require 'nvelope.check.lua_pattern'
local new_finding = require 'nvelope.finding'
local nodes = require 'nvelope.parser.nodes'
local reach = require 'nvelope.check.reach'
local relate = require 'nvelope.check.relate'

local constant, strip = nodes.constant, nodes.strip
local IMPLICIT_ANY =
  'nothing checks `%s`, because its value is `any`: write its real type, or `unknown`'

local NIL, ANY, UNKNOWN, NEVER = T['nil'], T.any, T.unknown, T.never
local EMPTY = {}
local NO_FACTS = {} --- @type nvelope.check.Facts

--- @class nvelope.check.Effects what running a function may change
--- @field fields table<nvelope.check.Step, nvelope.check.Type> by the step that leads to them
--- @field calls table<nvelope.check.Fn, true> the functions it calls
--- @field unknown boolean whether it calls code that nothing describes
--- @field shrinks? boolean whether it removes items from a list

--- @class nvelope.check.Call one function that a body calls, or gives to the function that it calls
--- @field callee nvelope.check.Fn
--- @field callback? nvelope.check.Fn
--- @field index? integer which argument the callback is

--- @class nvelope.check.Calls what a body runs before it goes on
--- @field list nvelope.check.Call[]
--- @field params table<integer, true> the parameters that it calls itself
--- @field yields nvelope.check.Pack[] what it gives `coroutine.yield`

--- A coroutine that only one variable holds, so every value that something sends
--- it is known.
--- @class nvelope.check.Coroutine
--- @field maker nvelope.check.Frame
--- @field is_started boolean
--- @field first? nvelope.check.Pack what the first call sends, which the parameters of the body get instead of a `yield`
--- @field is_shared boolean whether another function than its maker resumes it, so the first call may not be the first one
--- @field sent nvelope.check.Pack[]

--- @class nvelope.check.Handoff a function in a place whose type is a function that cannot suspend
--- @field node Node
--- @field fn nvelope.check.Fn
--- @field want nvelope.check.Fn
--- @field callee? nvelope.check.Fn the function whose argument it is
--- @field index? integer which argument it is

--- @class nvelope.check.Given what a function puts in a table that a parameter holds
--- @field key nvelope.check.Type
--- @field val nvelope.check.Type

--- @class nvelope.check.Frame one run of a function's body
--- @field body? Body nil for the top level of a file
--- @field file nvelope.check.File
--- @field state nvelope.check.State
--- @field vars? table<string, nvelope.check.Type> the type parameters in scope
--- @field names table<string, Binding>
--- @field visible table<Binding, nvelope.check.BindingInfo>
--- @field want? nvelope.check.Pack[]
--- @field found nvelope.check.Pack[]
--- @field vararg? nvelope.check.Type
--- @field effects nvelope.check.Effects
--- @field calls nvelope.check.Calls
--- @field handoffs nvelope.check.Handoff[]
--- @field pending nvelope.check.Fn[] the functions whose bodies are still to check
--- @field depth integer how many branches and loops enclose this point
--- @field breaks nvelope.check.State[]
--- @field loops Node[]
--- @field params table<nvelope.check.Place, { given: table<integer, table<nvelope.check.Step, nvelope.check.Given>>, index: integer }> which parameter each place is, also of the functions around this one
--- @field given table<integer, table<nvelope.check.Step, nvelope.check.Given>> by parameter, then by field name

--- One run of a body that shows whether it can take a read-only argument. It
--- leaves nothing behind that a normal run would read.
--- @class nvelope.check.Trial
--- @field file nvelope.check.File
--- @field body Node
--- @field outside table<Binding, nvelope.check.BindingInfo> the variables that the body gets from around it
--- @field quiet integer
--- @field first_id integer every type made before the run has a lower `id`
--- @field errors table<string, true>

--- @class nvelope.check.Flow
--- @field program nvelope.check.Program
--- @field quiet integer above 0 while nothing may be reported
--- @field nesting integer how many function bodies are being run inside each other
--- @field recording? boolean whether the bodies of new functions are to be checked
--- @field file nvelope.check.File
--- @field frame nvelope.check.Frame
--- @field assigning table<Binding, true> the variables that the current statement assigns
--- @field trial? nvelope.check.Trial
--- @field lenient? boolean whether missing fields are not reported
local Flow = {}
Flow.__index = Flow

--- @alias nvelope.check.Read fun(self: nvelope.check.Flow, node: Expression, want: nvelope.check.Type?): nvelope.check.Type
--- @alias nvelope.check.Run fun(self: nvelope.check.Flow, node: Statement)
--- @alias nvelope.check.Special fun(self: nvelope.check.Flow, node: CallExpr, want: nvelope.check.Type?): nvelope.check.Pack[]?

--- What reads each kind of expression.
--- @class nvelope.check.Expressions
--- @field NilExpr fun(self: nvelope.check.Flow, node: NilExpr, want?: nvelope.check.Type): nvelope.check.Type
--- @field StringExpr fun(self: nvelope.check.Flow, node: StringExpr, want?: nvelope.check.Type): nvelope.check.Type
--- @field NumberExpr fun(self: nvelope.check.Flow, node: NumberExpr, want?: nvelope.check.Type): nvelope.check.Type
--- @field BooleanExpr fun(self: nvelope.check.Flow, node: BooleanExpr, want?: nvelope.check.Type): nvelope.check.Type
--- @field VarargExpr fun(self: nvelope.check.Flow, node: VarargExpr, want?: nvelope.check.Type): nvelope.check.Type
--- @field ParenExpr fun(self: nvelope.check.Flow, node: ParenExpr, want?: nvelope.check.Type): nvelope.check.Type
--- @field NameExpr fun(self: nvelope.check.Flow, node: NameExpr, want?: nvelope.check.Type): nvelope.check.Type
--- @field ConditionalExpr fun(self: nvelope.check.Flow, node: ConditionalExpr, want?: nvelope.check.Type): nvelope.check.Type
--- @field OperatorExpr fun(self: nvelope.check.Flow, node: OperatorExpr, want?: nvelope.check.Type): nvelope.check.Type
--- @field TableExpr fun(self: nvelope.check.Flow, node: TableExpr, want?: nvelope.check.Type): nvelope.check.Type
--- @field FunctionExpr fun(self: nvelope.check.Flow, node: FunctionExpr, want?: nvelope.check.Type): nvelope.check.Type
--- @field ArrowFunctionExpr fun(self: nvelope.check.Flow, node: ArrowFunctionExpr, want?: nvelope.check.Type): nvelope.check.Type
local expressions = {}

--- What runs each kind of statement.
--- @class nvelope.check.Statements
--- @field LocalStmt fun(self: nvelope.check.Flow, node: LocalStmt)
--- @field LocalFunctionStmt fun(self: nvelope.check.Flow, node: LocalFunctionStmt)
--- @field FunctionStmt fun(self: nvelope.check.Flow, node: FunctionStmt)
--- @field AssignStmt fun(self: nvelope.check.Flow, node: AssignStmt)
--- @field CompoundAssignStmt fun(self: nvelope.check.Flow, node: CompoundAssignStmt)
--- @field CallStmt fun(self: nvelope.check.Flow, node: CallStmt)
--- @field DoStmt fun(self: nvelope.check.Flow, node: DoStmt)
--- @field IfStmt fun(self: nvelope.check.Flow, node: IfStmt)
--- @field WhileStmt fun(self: nvelope.check.Flow, node: WhileStmt)
--- @field RepeatStmt fun(self: nvelope.check.Flow, node: RepeatStmt)
--- @field NumericForStmt fun(self: nvelope.check.Flow, node: NumericForStmt)
--- @field GenericForStmt fun(self: nvelope.check.Flow, node: GenericForStmt)
--- @field ReturnStmt fun(self: nvelope.check.Flow, node: ReturnStmt)
--- @field BreakStmt fun(self: nvelope.check.Flow, node: BreakStmt)
--- @field ContinueStmt fun(self: nvelope.check.Flow, node: ContinueStmt)
--- @field GotoStmt fun(self: nvelope.check.Flow, node: GotoStmt)
local statements = {}

--------------------------------------------------------------------------------
-- Reporting
--------------------------------------------------------------------------------

--- Keeps what a name holds, and what code looks into, for hover and completion.
--- @param node Node
--- @param t nvelope.check.Type
function Flow:see(node, t)
  local names = self.file.names
  if self.quiet == 0 then names[node] = t end
end

--- @param node Readonly<nvelope.finding.Place>
--- @param code string
--- @param message string
--- @param ... string|integer what fills `message`
--- @return nvelope.Finding? finding nil when it is not reported
function Flow:report(node, code, message, ...)
  if not self.file.own or self.frame.state.dead then return end
  local comments = self.file.disables
  if self.quiet > 0 then
    if not disable.find(comments, node.line, code) then self:note(node, code) end
    return
  end
  table.insert(self.file.reported, node.start)
  if disable.hides(comments, node.line, code, self.file.uses) then return end
  self:note(node, code)
  local key = node.start .. ':' .. code
  if self.file.seen[key] then return end
  self.file.seen[key] = true
  local finding = new_finding(self.file.path, node, code, message:format(...))
  table.insert(self.file.findings, finding)
  return finding
end

--- Notes an error in the body that a trial runs. The bodies that it calls count
--- in trials of their own.
--- @param node Readonly<nvelope.finding.Place>
--- @param code string
function Flow:note(node, code)
  local trial = self.trial
  if not trial or self.quiet ~= trial.quiet or self.file ~= trial.file then return end
  if node.start < trial.body.start or node.stop > trial.body.stop then return end
  trial.errors[node.start .. ':' .. code] = true
end

--- @generic T
--- @param fn fun(): T
--- @return T
function Flow:quietly(fn)
  self.quiet = self.quiet + 1
  local result = fn()
  self.quiet = self.quiet - 1
  return result
end

--------------------------------------------------------------------------------
-- Places
--------------------------------------------------------------------------------

--- @param name Node
--- @return Binding?
function Flow:binding(name) return self.file.scope.binding_of[name] end

--- The variable that `name` declares.
--- @param name Node
--- @return Binding
function Flow:declared(name) return assert(self:binding(name)) end

--- @param binding Binding
--- @return nvelope.check.BindingInfo
function Flow:info(binding) return assert(self.file.info[binding]) end

--- @param binding Binding
--- @return nvelope.check.Place
function Flow:root(binding) return Place.variable(self:info(binding).id) end

--- The place that `node` reads, or nil when it is not one, such as a call.
--- @param node Node
--- @return nvelope.check.Place?
function Flow:place(node)
  node = strip(node)
  if node.kind == 'NameExpr' then
    local binding = self:binding(node)
    return binding and self:root(binding) or Place.global(node.name.text)
  end
  if not nodes.is_index(node) then return nil end
  local base = self:place(node.left)
  if not base then return nil end
  if node.op == '.' or node.op == '?.' then return Place.field(base, node.right.name.text) end
  return node.op == '[' and self:item_place(base, node.right) or nil
end

--- The place `base[key]`.
--- @param base nvelope.check.Place
--- @param key Expression
--- @return nvelope.check.Place?
function Flow:item_place(base, key)
  key = strip(key)
  local value = constant(key)
  if value ~= nil then return Place.field(base, value) end
  if key.kind == 'OperatorExpr' and key.op == '#' and self:place(key.right) == base then
    return Place.last(base)
  end
  local offset = key.kind == 'OperatorExpr'
    and (key.op == '+' or key.op == '-')
    and key.left
    and constant(key.right)
  if type(offset) == 'number' then
    local from = self:place(assert(key.left))
    return from and Place.item(base, Place.offset(from, key.op == '+' and offset or -offset))
  end
  local inner = self:place(key)
  return inner and Place.item(base, inner)
end

--- What a variable may hold when nothing more is known.
--- @param binding Binding
--- @return nvelope.check.Type
function Flow:binding_type(binding)
  local info = self:info(binding)
  return info.declared or info.recorded or ANY
end

--- @param binding Binding
--- @param t nvelope.check.Type
function Flow:record(binding, t)
  local info = self:info(binding)
  if info.declared then return end
  if #binding.writes > 0 then t = T.widen(t) end
  if not info.recorded or info.recorded == t then
    info.recorded = t
    return
  end
  info.recorded = T.union { info.recorded, t }
end

--- @param place nvelope.check.Place
--- @param t nvelope.check.Type
function Flow:know(place, t) self.frame.state.facts[place] = t end

--------------------------------------------------------------------------------
-- Narrowing
--------------------------------------------------------------------------------

local KINDS = {
  string = { string = true },
  number = { number = true, integer = true },
  boolean = { boolean = true },
  ['nil'] = { ['nil'] = true },
  ['function'] = { fn = true, ['function'] = true },
  thread = { thread = true },
  userdata = { userdata = true, lightuserdata = true },
  table = {
    table = true,
    array = true,
    map = true,
    tuple = true,
    shape = true,
    class = true,
    namespace = true,
  },
}

--- @param t nvelope.check.Type
--- @param name string a name that `type` returns
--- @return boolean
local function is_kind(t, name)
  local kinds = KINDS[name]
  if not kinds then return false end
  if t.k == 'literal' then return type(t.value) == name end
  if t.k == 'intersection' then return name == 'table' end
  if t.k == 'class' and name == 'userdata' then
    for _, parent in ipairs(relate.parents(t)) do
      if is_kind(parent, name) then return true end
    end
  end
  return kinds[t.k] or false
end

--- @param t nvelope.check.Type
--- @param name string
--- @param yes boolean
--- @return nvelope.check.Type
local function by_kind(t, name, yes)
  return T.filter(t, function(member)
    if member.k == 'any' or member.k == 'unknown' then
      if not yes then return true end
      return name ~= 'cdata' and (T --[[@as table<string, nvelope.check.Type>]])[name] or ANY
    end
    if member.k == 'var' then
      if not yes then return true end
      return member.bound == nil or by_kind(member.bound, name, true).k ~= 'never'
    end
    return is_kind(member, name) == yes
  end)
end

--- The members of `t` that may be equal to `other`, or that may differ from it.
--- @param t nvelope.check.Type
--- @param other nvelope.check.Type
--- @param yes boolean
--- @return nvelope.check.Type
local function by_equality(t, other, yes)
  if not yes then
    if other.k ~= 'literal' and other.k ~= 'nil' then return t end
    return T.filter(t, function(member)
      if member == other then return false end
      if member.k == 'boolean' and type(other.value) == 'boolean' then
        return T.literal(not other.value)
      end
      return true
    end)
  end
  if other.k == 'any' or other.k == 'unknown' then return t end
  local kept = T.filter(t, function(member)
    if member.k == 'any' or member.k == 'unknown' or member.k == 'var' then return other end
    if relate.is_sub(other, member) then return other end
    return relate.overlap(member, other)
  end)
  return kept
end

--- @param place nvelope.check.Place
--- @param node Expression
--- @param t nvelope.check.Type
--- @param may_be_absent? boolean whether the place can be empty in spite of its type
function Flow:refine(place, node, t, may_be_absent)
  local state = self.frame.state
  if t.k == 'never' then
    -- No value is left, as after a branch for each tag of a union. The first
    -- pass does not know every type yet, so it goes on.
    state.facts[place] = NEVER
    if self.quiet == 0 and not may_be_absent then state.dead = true end
    return
  end
  state.facts[place] = t
  local group = state.groups[place]
  if group then self:refine_group(place, group, t) end
  node = strip(node)
  if node.kind ~= 'OperatorExpr' or not nodes.is_index(node) then return end
  local key = self:key_of(node)
  local list = type(key) == 'number' and key >= 1 and not T.has_nil(t) and self:place(node.left)
  local parent = list and self:look(node.left)
  if parent and parent.k == 'array' then self:know(Place.last(list), parent.item) end
  self:refine_parent(node.left, function(member)
    local field, indexed = relate.member(member, key)
    if not field then return T.has_nil(t) or member.k == 'any' or member.k == 'unknown' end
    return relate.overlap(indexed and T.optional(field) or field, t)
  end)
end

--- Keeps the alternatives of a union whose field can have the type that a test
--- found, such as the member whose `kind` is `'leaf'`.
--- @param node Expression the union
--- @param keep fun(member: nvelope.check.Type): boolean
function Flow:refine_parent(node, keep)
  local place = self:place(node)
  if not place then return end
  local t = self:look(node)
  if #T.members(t) < 2 then return end
  local kept = T.filter(t, keep)
  if kept == t then return end
  self:refine(place, node, kept)
end

--- @param place nvelope.check.Place
--- @param group nvelope.check.Group
--- @param t nvelope.check.Type
function Flow:refine_group(place, group, t)
  local slot = 0
  for i, other in pairs(group.places) do
    if other == place then slot = i end
  end
  local packs = {}
  for _, pack in ipairs(group.packs) do
    if relate.overlap(T.at({ pack }, slot), t) then packs[#packs + 1] = pack end
  end
  if #packs == 0 or #packs == #group.packs then return end
  local rest = { places = group.places, packs = packs }
  local state = self.frame.state
  for i, other in pairs(group.places) do
    if state.groups[other] == group then
      state.groups[other] = rest
      if other ~= place then
        local now = T.at(packs, i)
        local known = state.facts[other]
        state.facts[other] = known
          and known.k ~= 'unknown'
          and T.filter(known, function(member) return relate.overlap(member, now) end)
          or now
      end
    end
  end
end

--- The type of a place without evaluating it again. What is known stays the same:
--- an evaluation that finds a nil also marks it as reported, so it would hide the
--- error from the evaluation that reports.
--- @param node Expression
--- @return nvelope.check.Type
function Flow:look(node)
  local before = self.frame.state
  self.frame.state = before:copy()
  local t = self:quietly(function() return self:expr(node) end)
  self.frame.state = before
  return t
end

--- @param node IndexExpr
--- @return nvelope.check.Key|nvelope.check.Type key a name, a value, or a type
function Flow:key_of(node)
  if node.op == '.' or node.op == '?.' or node.op == ':' or node.op == '?.:' then
    return node.right.name.text
  end
  local value = constant(node.right)
  if value ~= nil then return value end
  return self:look(node.right)
end

--- Whether `node` is a global, or a field in one, under any name. An example is
--- `api.nvim_echo` after `local api = vim.api`.
--- @param node Expression
--- @return boolean
function Flow:is_global(node)
  node = strip(node)
  while node.kind == 'OperatorExpr' and node.left and not node.arguments do
    node = strip(node.left)
  end
  if node.kind ~= 'NameExpr' then return false end
  local binding = self:binding(node)
  return not binding or self:info(binding).is_global == true
end

--- Whether an older Neovim may lack the value of `node`, which the types of
--- this one always have. Examples are a function and a field of `vim`.
--- @param node Expression
--- @param t nvelope.check.Type
--- @return boolean
function Flow:may_be_absent(node, t)
  return t.k == 'fn' or strip(node).kind == 'OperatorExpr' and self:is_global(node)
end

--- @param node Expression
--- @param keep fun(t: nvelope.check.Type): nvelope.check.Type
--- @param presence? boolean whether the test asks if there is a value
function Flow:narrow_place(node, keep, presence)
  local place = self:place(node)
  if not place then return end
  local t = self:look(node)
  self:refine(place, node, keep(t), presence and self:may_be_absent(node, t))
end

--- The operation of the library function that `callee` holds, whatever the
--- source calls it. An example is `type` for `kind_of`, after
--- `local kind_of = type`.
--- @param callee Expression
--- @return string?
function Flow:operation(callee)
  if not self:place(callee) then return nil end
  local known = self:look(callee).facts
  return known and known.operation
end

--- `node`'s call of a function that does `operation`, or nil.
--- @param node Expression
--- @param operation string
--- @return Expression[]? arguments
function Flow:call_to(node, operation)
  node = strip(node)
  if node.kind ~= 'OperatorExpr' or not node.arguments or not node.left then return nil end
  return self:operation(node.left) == operation and node.arguments or nil
end

--- The expression that a variable was given, when it still means the same.
--- @param node Expression
--- @return Expression
function Flow:meaning(node)
  node = strip(node)
  if node.kind ~= 'NameExpr' then return node end
  local place = self:place(node)
  local cond = place and self.frame.state.conds[place]
  return cond and strip(cond.node) or node
end

--- @param left Expression
--- @param right Expression
--- @param yes boolean
function Flow:narrow_equal(left, right, yes)
  local meaning = self:meaning(left)
  local typed = self:call_to(meaning, 'type')
  local name = constant(right)
  if typed and typed[1] and type(name) == 'string' then
    self:narrow_place(typed[1], function(t) return by_kind(t, name, yes) end)
    if meaning ~= left then
      self:narrow_place(left, function(t) return by_equality(t, T.literal(name), yes) end)
    end
    return
  end
  local first = self:call_to(meaning, 'next')
  if first and first[1] and right.kind == 'NilExpr' then
    if not yes then self:has_items(first[1]) end
    return
  end
  local meta = self:call_to(meaning, 'getmetatable')
  local other = self:look(right)
  if meta and meta[1] and yes and (other.k == 'class' or other.instance) then
    self:narrow_place(meta[1], function() return other.instance or other end)
    return
  end
  self:narrow_place(left, function(t)
    local kept = by_equality(t, other, yes)
    -- Code that this source does not show may assign a field of an
    -- unannotated table, so its value can be a new one.
    local target = strip(left)
    local base = target.kind == 'OperatorExpr'
      and target.left
      and kept.k == 'never'
      and self:look(target.left)
    return base and base.open and other or kept
  end, other.k == 'nil')
  if meaning ~= strip(left) then
    self:narrow_place(meaning, function(t) return by_equality(t, other, yes) end, other.k == 'nil')
  end
end

--- `#list` compared with a number, or an index compared with `#list`.
--- @param node BinaryExpr
--- @param yes boolean
function Flow:narrow_length(node, yes)
  local op, left, right = node.op, strip(node.left), strip(node.right)
  local function measures(side)
    local meaning = self:meaning(side)
    return meaning.kind == 'OperatorExpr' and meaning.op == '#'
  end
  local flipped =
    { ['<'] = '>', ['<='] = '>=', ['>'] = '<', ['>='] = '<=', ['=='] = '==', ['~='] = '~=' }
  if not measures(left) then
    op, left, right = flipped[op], right, left
  end
  if not measures(left) then return end
  local count_place = left.kind == 'NameExpr' and self:place(left)
  left = self:meaning(left)
  if left.kind ~= 'OperatorExpr' or not left.right then return end
  if not yes then op = nodes.OPPOSITE[op] end
  local list = self:place(left.right)
  if not list then return end
  local measured = T.non_nil(self:look(left.right))
  -- An index within a string gives a byte.
  local item = measured.k == 'string' and T.integer or relate.member(measured, T.integer)
  if not item or item.k == 'any' then return end
  local count = constant(right)
  if type(count) == 'number' then
    local least = op == '>' and count + 1 or (op == '>=' or op == '==') and count or 0
    if op == '~=' and count == 0 then least = 1 end
    for i = 1, math.min(least, 8) do
      self:know(Place.field(list, i), item)
    end
    if least >= 1 then self:know(Place.last(list), item) end
    if least >= 1 and count_place then self:know(Place.item(list, count_place), item) end
    return
  end
  local index = self:place(right)
  if index and (op == '>=' or op == '>') then self:know(Place.item(list, index), item) end
end

--- Records what holds when `node` is truthy, or when it is not.
--- @param node Expression
--- @param yes boolean
function Flow:narrow(node, yes)
  node = strip(node)
  local state = self.frame.state
  if state.dead then return end
  if node.kind == 'NameExpr' then
    self:narrow_place(node, yes and T.truthy or T.falsy, true)
    local meaning = self:meaning(node)
    if meaning ~= node then self:narrow(meaning, yes) end
    return
  end
  if node.kind == 'BooleanExpr' or node.kind == 'NilExpr' then
    local value = node.kind == 'BooleanExpr' and node.token.text == 'true'
    if value ~= yes then state.dead = true end
    return
  end
  if node.kind ~= 'OperatorExpr' then return end
  if node.arguments then return self:narrow_call(node, yes) end
  local op = node.op
  if op == 'not' then return self:narrow(node.right, not yes) end
  if op == 'and' or op == 'or' then
    if (op == 'and') == yes then
      self:narrow(node.left, yes)
      self:narrow(node.right, yes)
      return
    end
    local before = state:copy()
    self:narrow(node.left, yes)
    local first = self.frame.state
    self.frame.state = before
    self:narrow(node.left, not yes)
    self:narrow(node.right, yes)
    self.frame.state = State.join(first, self.frame.state)
    return
  end
  if op == '==' or op == '~=' then
    local equal = (op == '==') == yes
    self:narrow_equal(node.left, node.right, equal)
    self:narrow_equal(node.right, node.left, equal)
    self:narrow_length(node, yes)
    return
  end
  if op == '<' or op == '<=' or op == '>' or op == '>=' then
    return self:narrow_length(node, yes)
  end
  if self:place(node) then self:narrow_place(node, yes and T.truthy or T.falsy, true) end
  -- `map[key]` is nil for a nil key, so a value means that there is a key.
  if yes and op == '[' and constant(node.right) == nil and self:place(node.right) then
    self:narrow_place(node.right, T.non_nil)
  end
end

--- @param node CallExpr
--- @param yes boolean
function Flow:narrow_call(node, yes)
  local asserted = self:call_to(node, 'assert')
  if asserted and asserted[1] then return self:narrow(asserted[1], yes) end
  local callee = self:look(node.left)
  local cast = callee.k == 'fn' and callee.cast or nil
  local index
  for i, param in ipairs(callee.k == 'fn' and callee.params or EMPTY) do
    if cast and param.name == cast.name then index = i end
  end
  local argument = index and node.arguments[index]
  if cast and argument then
    self:narrow_place(argument, function(t)
      if not yes then
        return T.filter(
          t,
          function(member) return member.k ~= 'nil' or not T.has_nil(cast.type) end
        )
      end
      return cast.type
    end)
    return
  end
  local operation = (callee.facts or NO_FACTS).operation
  local has_items = operation == 'next' and yes or operation == 'is_empty' and not yes
  if has_items and node.arguments[1] then self:has_items(node.arguments[1]) end
end

--- @param node Expression a list that is not empty
function Flow:has_items(node)
  local list = self:place(node)
  local t = self:look(node)
  if not list or t.k ~= 'array' then return end
  self:know(Place.field(list, 1), t.item)
  self:know(Place.last(list), t.item)
end

--------------------------------------------------------------------------------
-- Expressions
--------------------------------------------------------------------------------

--- @param node Expression
--- @param from nvelope.check.Type
--- @param to nvelope.check.Type
--- @param comment nvelope.types.Comment
function Flow:check_cast(node, from, to, comment)
  if from == to then
    local finding =
      self:report(node, 'redundant-cast', 'the value already has the type `%s`', T.show(to))
    if finding then finding.fix = { { start = comment.start, stop = comment.stop, text = ' ' } } end
    return
  end
  if relate.is_sub(from, to) or relate.is_sub(to, from) then return end
  if relate.is_sub(T.non_nil(from), to) or relate.is_sub(T.non_nil(to), from) then return end
  -- Later code may still fill in a table whose type nothing states.
  if from.k == 'shape' and from.open and relate.overlap(from, to) then return end
  self:report(node, 'cast-type-mismatch', 'cannot cast `%s` to `%s`', T.show(from), T.show(to))
end

--- The kinds and the operators of an expression that names a value.
--- @type table<string, true>
local NAMES = {
  NameExpr = true,
  ['.'] = true,
  ['?.'] = true,
  ['['] = true,
  ['?.['] = true,
}

--- @param node Expression
--- @param want? nvelope.check.Type
--- @return nvelope.check.Type
function Flow:expr(node, want)
  local cast = self.file.docs.casts[node.stop]
  local to = cast and node.op ~= 'and' and node.op ~= 'or' and self:cast_target(node, cast.type)
  if to then want = nil end
  local read = expressions[node.kind] --[[@as nvelope.check.Read]]
  local result = T.force(read(self, node, want))
  if NAMES[node.kind] or NAMES[node.op] and node.left then self:see(node, to or result) end
  if not cast or not to then return result end
  self:check_cast(node, result, to, cast.comment)
  return to
end

local BINARY = {}
for op in ('or and ?? == ~= < <= > >= | ~ & << >> ~>> .. + - * / % ^'):gmatch '%S+' do
  BINARY[op] = true
end

--- A cast is about the last operand before it, so an operator is skipped here
--- and its operand takes the cast.
--- @param node Expression
--- @param cast nvelope.types.Type
--- @return nvelope.check.Type?
function Flow:cast_target(node, cast)
  if node.kind == 'OperatorExpr' and not node.arguments then
    if BINARY[node.op] or not node.left then return nil end
  end
  if node.kind == 'ConditionalExpr' then return nil end
  return self.program:resolve(cast, self.frame.vars)
end

--- Every value that an expression gives, as alternatives.
--- @param node Expression
--- @param want? nvelope.check.Type
--- @return nvelope.check.Pack[]
function Flow:multi(node, want)
  local cast = self.file.docs.casts[node.stop]
  if node.kind == 'OperatorExpr' and node.arguments then
    local call = node
    local packs = self:call(call, want)
    if not cast then return packs end
    -- A cast says what the first value is, which rules out some alternatives.
    local to = self.program:resolve(cast.type, self.frame.vars)
    self:check_cast(node, T.at(packs, 1), to, cast.comment)
    local out = {}
    for _, pack in ipairs(packs) do
      local first = pack[1] or pack.rest or NIL
      if relate.overlap(first, to) then
        local kept = { to, rest = pack.rest }
        for i = 2, #pack do
          kept[i] = pack[i]
        end
        out[#out + 1] = kept
      end
    end
    return #out > 0 and out or { { to } }
  end
  if cast then return { { self:expr(node, want) } } end
  if node.kind == 'VarargExpr' then return { { rest = self.frame.vararg or ANY } } end
  return { { self:expr(node, want) } }
end

--- @param nodes Expression[]
--- @param wants? fun(i: integer): nvelope.check.Type?
--- @return nvelope.check.Pack[]
function Flow:values(nodes, wants)
  local first = {}
  for i = 1, #nodes - 1 do
    first[i] = self:expr(nodes[i], wants and wants(i))
  end
  if #nodes == 0 then return { {} } end
  local out = {}
  for i, last in ipairs(self:multi(nodes[#nodes], wants and wants(#nodes))) do
    local pack = { rest = last.rest }
    for j, t in ipairs(first) do
      pack[j] = t
    end
    for j, t in ipairs(last) do
      pack[#first + j] = t
    end
    out[i] = pack
  end
  return out
end

function expressions.NilExpr() return NIL end
function expressions.StringExpr(_, node) return T.literal(constant(node) or '') end
function expressions.NumberExpr(_, node)
  local value = constant(node)
  return value and T.literal(value) or ANY
end
function expressions.BooleanExpr(_, node) return T.literal(node.token.text == 'true') end
function expressions.VarargExpr(self)
  return self.frame.vararg and T.optional(self.frame.vararg) or ANY
end
function expressions.ParenExpr(self, node, want) return self:expr(node.expression, want) end

function expressions.NameExpr(self, node)
  local binding = self:binding(node)
  if not binding then
    return self.frame.state.facts[Place.global(node.name.text)]
      or self.program:global(node.name.text)
      or ANY
  end
  local fact = self.frame.state.facts[self:root(binding)]
  if fact then return fact end
  return self:binding_type(binding)
end

function expressions.ConditionalExpr(self, node, want)
  self:expr(node.condition)
  local before = self.frame.state:copy()
  self:narrow(node.condition, true)
  local yes = self:expr(node.consequent, want)
  local after = self.frame.state
  self.frame.state = before
  self:narrow(node.condition, false)
  local no = self:expr(node.alternate, want)
  self.frame.state = State.join(after, self.frame.state)
  return T.union { yes, no }
end

--- @param node Expression
--- @param t nvelope.check.Type
--- @param what string
--- @return nvelope.check.Type the type without nil
function Flow:need(node, t, what)
  if t.k == 'unknown' then
    self:report(node, 'need-check-unknown', 'cannot %s a value of type `unknown`', what)
    self:forgive(node)
    return ANY
  end
  if not T.has_nil(t) then return t end
  self:report(node, 'need-check-nil', '`%s` may be nil', self:text(node))
  local rest = T.non_nil(t)
  local place = self:place(node)
  if place then self:know(place, rest) end
  return rest.k == 'never' and ANY or rest
end

--- Reports an untyped variable once, not at each use.
--- @param node Node
function Flow:forgive(node)
  local place = self:place(node)
  if place then self:know(place, ANY) end
end

--- @param node Expression
--- @return string
function Flow:text(node)
  local text = self.file.src:sub(node.start, node.stop):gsub('%s+', ' ')
  return #text > 48 and text:sub(1, 20) .. '...' .. text:sub(-24) or text
end

--- @param node Expression
--- @param t nvelope.check.Type
--- @param key nvelope.check.Key|nvelope.check.Type
--- @return nvelope.check.Type
function Flow:member(node, t, key)
  if t.k == 'never' or t.k == 'any' then return t end
  local found, indexed = relate.member(t, key)
  if not found then
    if t.k == 'shape' and type(key) == 'table' then return ANY end
    self:report(node, 'undefined-field', '`%s` has no field `%s`', T.show(t), self:key_text(key))
    return ANY
  end
  if indexed and found.k ~= 'any' then return T.optional(found) end
  return found
end

--- @param node Node
--- @return nvelope.check.FieldRead
function Flow:read_at(node)
  local known = self.file.reads[node]
  if known then return known end
  local read = { bodies = {}, loose = false } --- @type nvelope.check.FieldRead
  self.file.reads[node] = read
  return read
end

--- @param key nvelope.check.Key|nvelope.check.Type
--- @return string
function Flow:key_text(key)
  return type(key) == 'table' and '[' .. T.show(key) .. ']' or tostring(key)
end

--- @param node IndexExpr
--- @return nvelope.check.Type
function Flow:index(node)
  local base = self:expr(node.left)
  self:see(node.left, base)
  local optional = (node.op == '?.' or node.op == '?.[') and T.has_nil(base)
  if optional then
    base = T.non_nil(base)
  else
    base = self:need(node.left, base, 'index')
  end
  local key --- @type nvelope.check.Key|nvelope.check.Type
  local nil_key = false
  if node.op == '[' or node.op == '?.[' then
    local value = constant(node.right)
    if value ~= nil then
      key = value
    else
      local read = self:expr(node.right)
      if read.k == 'unknown' then read = ANY end
      -- Reading with a nil key is allowed, and gives nil.
      nil_key = T.has_nil(read)
      read = T.non_nil(read)
      key = read.k == 'never' and ANY or read
    end
  else
    key = node.right.name.text
  end
  local place = self:place(node)
  local fact = place and self.frame.state.facts[place]
  local result = fact or self:member(node, base, key)
  if type(key) == 'table' and key.k ~= 'literal' then
    reach.record_all(self:read_at(node), base)
  else
    reach.record(self:read_at(node), result)
  end
  return (optional or nil_key and not fact) and T.optional(result) or result
end

local ARITHMETIC = {
  ['+'] = 'add',
  ['-'] = 'sub',
  ['*'] = 'mul',
  ['/'] = 'div',
  ['%'] = 'mod',
  ['^'] = 'pow',
}
local BITS =
  { ['|'] = true, ['~'] = true, ['&'] = true, ['<<'] = true, ['>>'] = true, ['~>>'] = true }

--- @param t nvelope.check.Type
--- @param operator string
--- @return nvelope.check.Type?
local function overloaded(t, operator)
  for _, member in ipairs(T.members(t)) do
    if member.k == 'class' then
      local found = member.decl.operators(operator)[1]
      if found then return relate.subst(found.result, relate.class_map(member)) end
      local method = member.decl.field('__' .. operator)
      if method and method.type.k == 'fn' then return T.at(relate.hooks.rets(method.type), 1) end
    end
  end
  return nil
end

--- @param node Expression
--- @param t nvelope.check.Type
--- @param wanted nvelope.check.Type
--- @param what string
--- @return nvelope.check.Type
function Flow:operand(node, t, wanted, what)
  if t.k == 'any' or t.k == 'never' then return t end
  t = self:need(node, t, what)
  if not relate.is_sub(t, wanted) then
    self:report(node, 'operand-type-mismatch', 'cannot %s a value of type `%s`', what, T.show(t))
    return ANY
  end
  return t
end

--- @param op string
--- @param a nvelope.check.Key
--- @param b nvelope.check.Key
--- @return number?
local function fold(op, a, b)
  if type(a) ~= 'number' or type(b) ~= 'number' then return nil end
  local value
  if op == '+' then
    value = a + b
  elseif op == '-' then
    value = a - b
  elseif op == '*' then
    value = a * b
  elseif op == '/' then
    value = a / b
  elseif op == '%' then
    value = a % b
  elseif op == '^' then
    value = a ^ b
  end
  if value ~= value or value == math.huge or value == -math.huge then return nil end
  return value
end

--- @param node BinaryExpr
--- @return nvelope.check.Type
function Flow:arithmetic(node)
  local left, right = self:expr(node.left), self:expr(node.right)
  local operator = ARITHMETIC[node.op]
  if operator then
    local custom = overloaded(left, operator) or overloaded(right, operator)
    if custom then return custom end
  end
  left = self:operand(node.left, left, T.number, 'do arithmetic on')
  right = self:operand(node.right, right, T.number, 'do arithmetic on')
  if BITS[node.op] then return T.integer end
  if left.k == 'any' or right.k == 'any' then
    return (left.k == 'number' or right.k == 'number') and T.number or ANY
  end
  local folded = left.k == 'literal'
    and right.k == 'literal'
    and fold(node.op, left.value, right.value)
  if folded then return T.literal(folded) end
  local whole = relate.is_sub(left, T.integer) and relate.is_sub(right, T.integer)
  whole = whole and node.op ~= '/' and node.op ~= '^'
  return whole and T.integer or T.number
end

--- What `{}` is when nothing says what it stands for.
local NO_FIELDS = T.new { k = 'shape', fields = {}, index = {} }
local TEXT = T.union { T.string, T.number }

--- Whether `{}` has every field that one of the alternatives needs.
--- @param t nvelope.check.Type
--- @return boolean
function Flow:fits_empty(t)
  for _, member in ipairs(T.members(t)) do
    if relate.is_sub(NO_FIELDS, member) then return true end
  end
  return false
end

--- @param node BinaryExpr
--- @param want? nvelope.check.Type
--- @return nvelope.check.Type
function Flow:logical(node, want)
  local left = self:expr(node.left, node.op ~= 'and' and want or nil)
  local before = self.frame.state:copy()
  if node.op == '??' then
    self:narrow_place(node.left, function() return NIL end)
  else
    self:narrow(node.left, node.op == 'and')
  end
  local skipped = self.frame.state.dead
  local wanted = want
  if not wanted and node.op ~= 'and' then
    wanted = T.filter(left, function(member) return member.k ~= 'nil' and not member.open end)
    if wanted.k == 'never' then wanted = nil end
    -- The `{}` in `(value or {}).name` only stands for a missing value.
    local fallback = strip(node.right)
    local empty = fallback.kind == 'TableExpr' and #fallback.fields == 0
    if wanted and empty and not self:fits_empty(wanted) then wanted = nil end
  end
  local right = self:expr(node.right, wanted)
  local after = self.frame.state
  if skipped then
    self.frame.state = before
  else
    -- An operand that never returns, as in `x or error()`, leaves only the
    -- paths where the first operand decided.
    if right.k == 'never' then
      after.dead = true
      self.frame.state = before
      self:narrow(node.left, node.op ~= 'and')
    else
      self.frame.state = State.join(before, after)
    end
  end
  if node.op == 'and' then
    if left.k == 'any' then return T.union { NIL, T['false'], right } end
    return T.union { T.falsy(left), right }
  end
  if node.op == '??' then return T.union { T.non_nil(left), right } end
  if left.k == 'unknown' then return UNKNOWN end
  return T.union { T.truthy(left), right }
end

function expressions.OperatorExpr(self, node, want)
  local op = node.op
  if node.arguments then return T.at(self:call(node, want), 1) end
  if not node.left then
    local value = self:expr(node.right)
    if op == 'not' then
      if T.truthy(value).k == 'never' then return T['true'] end
      return T.falsy(value).k == 'never' and T['false'] or T.boolean
    end
    if op == '#' then
      value = self:need(node.right, value, 'take the length of')
      local fits = relate.is_sub(value, T.string) or relate.is_sub(T.writable(value), T.table)
      if not fits and value.k ~= 'any' and value.k ~= 'var' then
        self:report(
          node.right,
          'operand-type-mismatch',
          'cannot take the length of `%s`',
          T.show(value)
        )
      end
      return T.integer
    end
    local custom = overloaded(value, 'unm')
    if custom then return custom end
    value = self:operand(node.right, value, T.number, 'negate')
    if value.k == 'literal' and type(value.value) == 'number' and op == '-' then
      return T.literal(-value.value)
    end
    return value.k == 'any' and ANY or relate.is_sub(value, T.integer) and T.integer or T.number
  end
  if op == 'and' or op == 'or' or op == '??' then return self:logical(node, want) end
  if op == '==' or op == '~=' then
    self:expr(node.left)
    self:expr(node.right)
    return T.boolean
  end
  if op == '..' then
    local parts = {}
    local last = node --- @type Expression
    while last.kind == 'OperatorExpr' and last.op == '..' and not last.arguments do
      parts[#parts + 1] = last.left
      last = last.right
    end
    parts[#parts + 1] = last
    for _, part in ipairs(parts) do
      local t = self:expr(part)
      if not overloaded(t, 'concat') then self:operand(part, t, TEXT, 'concatenate') end
    end
    return T.string
  end
  if op == '<' or op == '<=' or op == '>' or op == '>=' then
    local left, right = self:expr(node.left), self:expr(node.right)
    if overloaded(left, 'lt') or overloaded(left, 'le') then return T.boolean end
    if left.k == 'class' or right.k == 'class' then return T.boolean end
    self:operand(node.left, left, TEXT, 'compare')
    self:operand(node.right, right, TEXT, 'compare')
    return T.boolean
  end
  if ARITHMETIC[op] or BITS[op] then
    return self:arithmetic(node --[[@as BinaryExpr]])
  end
  return self:index(node --[[@as IndexExpr]])
end

--------------------------------------------------------------------------------
-- Tables
--------------------------------------------------------------------------------

--- The one name that a table field can have, or nil.
--- @param field TableField
--- @return nvelope.check.Key?
function Flow:field_name(field)
  if field.style == 'named' then return field.key.name.text end
  if field.style ~= 'indexed' then return nil end
  local name = constant(field.key)
  if name ~= nil then return name end
  local key = self:look(field.key)
  return key.k == 'literal' and key.value or nil
end

--- Which alternative of `want` a table constructor builds. Its literal fields,
--- such as `kind = 'leaf'`, tell most of them apart.
--- @param node TableExpr
--- @param want nvelope.check.Type?
--- @return nvelope.check.Type?
--- @return boolean? several
function Flow:wanted_table(node, want)
  local options = {}
  for _, member in ipairs(want and T.members(want) or EMPTY) do
    local k = member.k
    local closed = k == 'shape' and not member.open
    if
      closed
      or k == 'array'
      or k == 'map'
      or k == 'tuple'
      or k == 'class'
      or k == 'intersection'
    then
      options[#options + 1] = member
    end
  end
  local names, positional = {}, false
  for _, field in ipairs(node.fields) do
    local name = self:field_name(field)
    if name ~= nil then names[name] = field.value end
    positional = positional or field.style == 'positional'
  end
  if #options < 2 then
    local only = options[1]
    if only and positional and not relate.member(only, 1) then return nil end
    return only
  end
  local fitting = vim.tbl_filter(function(option)
    if positional and not relate.member(option, 1) then return false end
    for name, value in pairs(names) do
      local got = relate.member(option, name)
      if not got then return false end
      local literal = constant(value)
      if literal ~= nil and not relate.is_sub(T.literal(literal), got) then return false end
    end
    for name, wanted in pairs(relate.fields(option) or EMPTY) do
      local optional = wanted.optional or T.has_nil(wanted.type) or wanted.type.k == 'fn'
      if not optional and wanted.type.k == 'literal' and names[name] == nil then return false end
    end
    return true
  end, options)
  if #fitting == 1 then return fitting[1] end
  return nil, true
end

--- @param node TableExpr
--- @param field TableField
--- @param want nvelope.check.Type?
--- @return nvelope.check.Type
--- @return boolean? stated whether a comment gives the type
function Flow:field_value(node, field, want)
  local doc = field.line ~= node.line and self.program:doc_at(self.file, field.line) or nil
  if field.value.kind == 'FunctionExpr' and doc and doc.has_signature then
    return self:closure(field.value, field.value.body, doc), true
  end
  local after = self.file.docs.trailing[field.end_line]
  local trailing = after and after.start >= field.stop and after or nil
  local beside = trailing and docs.parse(trailing)
  if beside and beside.module then return self.program:module(beside.module) or ANY end
  local declared = doc and doc.types[1] or beside and beside.types[1]
  if declared and field.line ~= node.line then
    local t = self.program:resolve(declared, self.frame.vars)
    local got = self:expr(field.value, t)
    self:fit(field.value, got, t, 'assign-type-mismatch')
    return t, true
  end
  return self:expr(field.value, want)
end

--- @param self nvelope.check.Flow
--- @param node TableExpr
--- @param want? nvelope.check.Type
function expressions.TableExpr(self, node, want)
  local target = self:wanted_table(node, want)
  if target then return self:build(node, target) end
  return self:shape(node)
end

--- Adds every value of a constructor's last item, which may be a call that
--- returns several.
--- @param shape nvelope.check.Shape
--- @param position integer how many items come before it
--- @param packs nvelope.check.Pack[]
function Flow:add_last(shape, position, packs)
  for _, pack in ipairs(packs) do
    for j, t in ipairs(pack) do
      if #packs == 1 and t.k ~= 'nil' then
        self:add_field(shape, position + j, T.widen(t), true)
      else
        self:add_entry(shape, T.integer, t)
      end
    end
    if pack.rest then self:add_entry(shape, T.integer, pack.rest) end
  end
end

--- The table that an unannotated constructor makes. Later assignments may
--- give it more fields.
--- @param node TableExpr
--- @return nvelope.check.Shape
function Flow:shape(node)
  local shape = self.file.shapes[node]
  if not shape then
    shape =
      T.new { k = 'shape', fields = {}, index = {}, open = true } --[[@as nvelope.check.Shape]]
    self.file.shapes[node] = shape
  end
  shape.made_at = self.frame.depth
  shape.made_in = self.frame
  self:see(node, shape)
  local position = 0
  for i, field in ipairs(node.fields) do
    if field.style == 'positional' then
      if i == #node.fields then
        self:add_last(shape, position, self:multi(field.value))
      else
        self:add_field(shape, position + 1, T.widen(self:field_value(node, field)), true)
      end
      position = position + 1
    else
      local name = self:field_name(field)
      local t, stated = self:field_value(node, field)
      if field.style == 'named' then self:see(field.key, t) end
      if name ~= nil then
        self:add_field(shape, name, t, true, stated, field.key)
      else
        self:add_entry(shape, T.widen(self:expr(field.key)), T.widen(t))
      end
    end
  end
  if position > 0 then shape.count = position end
  return shape
end

--- Whether another file made the table. What this file adds to it is for this
--- file only: the others see the table as its own file makes it, so what they see
--- does not depend on which file runs first.
--- @param shape nvelope.check.Shape
--- @return boolean
function Flow:is_foreign(shape) return shape.made_in ~= nil and shape.made_in.file ~= self.file end

--- @param shape nvelope.check.Shape
--- @param key nvelope.check.Type
--- @param val nvelope.check.Type
function Flow:add_entry(shape, key, val)
  if self:is_outside(shape) then return self:note_kept(relate.member(shape, key), val) end
  if self:is_foreign(shape) then return end
  if val.k == 'nil' or val.k == 'never' then return end
  key, val = T.non_nil(T.widen(key)), T.non_nil(val)
  if val.k == 'literal' and type(val.value) == 'number' then val = T.widen(val) end
  local entry = shape.index[1]
  if not entry then
    shape.index[1] = { key = key, val = val }
    return
  end
  if entry.val.k == 'any' and val.k ~= 'any' and self.quiet == 0 then return end
  entry.key = T.union { entry.key, key }
  entry.val = T.union { entry.val, val }
end

--- @param node Node
--- @return nvelope.check.Origin
function Flow:origin(node)
  return { path = self.file.path, line = node.line, column = node.column }
end

--- @param shape nvelope.check.Shape
--- @param name nvelope.check.Key
--- @param t nvelope.check.Type
--- @param certain boolean whether every use of the table has the field
--- @param stated? boolean whether a comment gives the type
--- @param at? Node the name in the code that adds it
function Flow:add_field(shape, name, t, certain, stated, at)
  if self:is_outside(shape) then return self:note_kept(relate.member(shape, name), t) end
  if self:is_foreign(shape) then
    local added = self.file.added[shape] or {}
    self.file.added[shape] = added
    local known = added[name]
    added[name] = {
      type = known and T.union { known.type, t } or t,
      from = known and known.from or at and self:origin(at),
    }
    return
  end
  local known = shape.fields[name]
  local widens = not stated and t.k == 'literal' and type(t.value) ~= 'string'
  local kept = widens and T.widen(t) or t
  if not known then
    shape.fields[name] = {
      type = kept,
      optional = not certain or nil,
      stated = stated,
      from = at and self:origin(at),
    }
    return
  end
  known.stated = known.stated or stated
  if certain then known.optional = nil end
  if known.type ~= kept then
    if known.type.k == 'fn' and kept.k == 'fn' and known.type.node == kept.node then
      known.type = kept
    else
      known.type = T.union { known.type, kept }
    end
  end
end

--- Checks a constructor against the type that its place wants.
--- @param node TableExpr
--- @param target nvelope.check.Type
--- @return nvelope.check.Type
function Flow:build(node, target)
  self:see(node, target)
  local given, position = {}, 0
  local extensible = target.k == 'class' and self.program.signals:get('extended', target.decl.name)
  for _, field in pairs(relate.fields(target) or EMPTY) do
    local params = field.type.k == 'fn' and field.type.params
    -- Its own methods may use fields that its type does not tell others about.
    if params and params[1] and params[1].name == 'self' and target.k == 'shape' then
      extensible = true
    end
  end
  for i, field in ipairs(node.fields) do
    local key = self:field_name(field)
    if field.style == 'positional' then
      position = position + 1
      key = position
    end
    local read = key --- @type (nvelope.check.Key|nvelope.check.Type)?
    if read == nil then
      local at = assert(field.key)
      local key_type = self:expr(at)
      read = T.has_nil(key_type) and self:need(at, key_type, 'index with') or key_type
    end
    local wanted, indexed = relate.member(target, read)
    if field.style == 'positional' and i == #node.fields then
      for _, pack in ipairs(self:multi(field.value, wanted)) do
        local t = pack[1] or pack.rest or NIL
        if wanted then self:fit(field.value, t, T.optional(wanted), 'assign-type-mismatch') end
      end
    else
      local t = self:field_value(node, field, wanted)
      if field.style == 'named' then self:see(field.key, t) end
      if wanted then
        local allowed = indexed and T.optional(wanted) or wanted
        self:fit(field.value, t, allowed, 'assign-type-mismatch')
      elseif not extensible then
        self:report(
          field,
          'inject-field',
          '`%s` has no field `%s`',
          T.show(target),
          self:key_text(read)
        )
      end
    end
    if key ~= nil then given[key] = true end
  end
  local missing = {}
  for name, wanted in pairs(relate.fields(target) or EMPTY) do
    local optional = wanted.optional or T.has_nil(wanted.type) or wanted.type.k == 'any'
    local static = target.k == 'class' and target.decl.is_given(name)
    if not optional and not given[name] and not static then
      missing[#missing + 1] = tostring(name)
    end
  end
  local computed = target.k == 'class' and target.decl.member '__index'
  if computed and computed.type.k == 'fn' then return target end
  if #missing > 0 and not self.lenient then
    table.sort(missing)
    self:report(
      node,
      'missing-fields',
      '`%s` needs `%s`',
      T.show(target),
      table.concat(missing, '`, `')
    )
  end
  return target
end

--- The function type that `want` gives a function, when every function type in
--- it says that the function does not suspend.
--- @param want nvelope.check.Type
--- @return nvelope.check.Fn?
local function only_plain_function(want)
  local plain --- @type nvelope.check.Fn?
  for _, member in ipairs(T.members(want)) do
    if member.k ~= 'fn' and member.k ~= 'nil' and relate.is_sub(T['function'], member) then
      return nil
    end
    if member.k == 'fn' then
      -- A type that the checker found itself promises nothing.
      if member.async or member.node then return nil end
      plain = member
    end
  end
  return plain
end

--- @param node Node
--- @param got nvelope.check.Type
--- @param want nvelope.check.Type
--- @param code string
--- @param callee? nvelope.check.Fn the function whose argument `node` is
--- @param index? integer which argument it is
--- @return boolean
function Flow:fit(node, got, want, code, callee, index)
  if relate.is_sub(got, want) then
    local plain = got.k == 'fn' and only_plain_function(want)
    if plain and not self.frame.state.dead then
      table.insert(
        self.frame.handoffs,
        { node = node, fn = got, want = plain, callee = callee, index = index }
      )
    end
    return true
  end
  self:report(node, code, 'expected `%s` but found `%s`', T.show(want), T.show(got))
  if got.k == 'unknown' then self:forgive(node) end
  return false
end

--------------------------------------------------------------------------------
-- Functions
--------------------------------------------------------------------------------

--- The facts that still hold when a function made here runs later: those about
--- variables that nothing assigns from now on.
--- @param node FunctionExpr|ArrowFunctionExpr|FunctionStmt|LocalFunctionStmt
--- @return nvelope.check.State
function Flow:captured(node)
  local out = State.new()
  local state = self.frame.state
  local loop = self.frame.loops[1]
  for binding, info in pairs(self.frame.visible) do
    local place = Place.variable(info.id)
    local settled = not info.closure_writes and not self.assigning[binding]
    for _, write in ipairs(binding.writes) do
      if write.start > node.start or loop and write.start > loop.start then settled = false end
    end
    if settled then
      out.facts[place] = state.facts[place]
      out.conds[place] = state.conds[place]
    end
  end
  for place, cond in pairs(out.conds) do
    for _, use in ipairs(cond.uses) do
      if not out.facts[use] then
        out.conds[place] = nil
        break
      end
    end
  end
  for place, group in pairs(state.groups) do
    local settled = true
    for _, other in pairs(group.places) do
      settled = settled and out.facts[other] ~= nil
    end
    if settled then out.groups[place] = group end
  end
  return out
end

--- Reports each `@param` whose name the function does not have.
--- @param body Body
--- @param doc nvelope.types.Doc
--- @param is_method boolean
function Flow:check_param_names(body, doc, is_method)
  local known = { self = is_method, ['...'] = body.vararg_token ~= nil }
  for _, param in ipairs(body.params) do
    known[param.name.text] = true
  end
  for _, tag in ipairs(doc.param_names) do
    -- `opts.wide` describes a field of the parameter `opts`.
    local name = tag.name == '...' and tag.name or tag.name:match '^[^.]*'
    if name and not known[name] then
      known[name] = true
      local node = docs.position(self.file.docs, tag.start)
      self:report(node, 'undefined-doc-param', 'the function has no parameter `%s`', name)
    end
  end
end

--- The arguments that a function with `count` parameters gets in the place of
--- `fn`, for each call.
--- @param fn nvelope.check.Fn
--- @param count integer
--- @return nvelope.check.Pack[]
local function given_packs(fn, count)
  local packs = {}
  for i, call in ipairs(relate.required_calls(fn)) do
    local pack = {}
    for j = 1, count do
      local param = call.params[j]
      local t = param and (param.type or ANY) or NIL
      if param and param.optional then t = T.optional(t) end
      if not param and call.vararg then t = T.optional(call.vararg) end
      pack[j] = t
    end
    packs[i] = pack
  end
  return packs
end

--- @param node FunctionExpr|ArrowFunctionExpr|FunctionStmt|LocalFunctionStmt
--- @param body Body
--- @param doc nvelope.types.Doc?
--- @param want nvelope.check.Type?
--- @param self_type nvelope.check.Type?
--- @param vars table<string, nvelope.check.Type>?
--- @param class_params? nvelope.check.Var[] those of the class that a static function belongs to
--- @return nvelope.check.Fn
function Flow:closure(node, body, doc, want, self_type, vars, class_params)
  local fn = self.program:signature(self.file, body, doc, vars or self.frame.vars, self_type)
  if doc then self:check_param_names(body, doc, self_type ~= nil) end
  local intrinsic = doc and doc.intrinsic
  if intrinsic and not globals.intrinsics[intrinsic.name] then
    local tag = docs.position(self.file.docs, intrinsic.start)
    self:report(tag, 'unknown-intrinsic', 'there is no intrinsic `%s`', intrinsic.name)
  end
  -- A static function of a generic class, such as `Ctx.new`, solves the
  -- class's type parameters at each call.
  if class_params then
    fn.tparams = vim.list_extend(vim.list_slice(class_params), fn.tparams or {})
  end
  fn.env = self:captured(node)
  fn.names = self.frame.names
  fn.outer_params = self.frame.params
  fn.visible = self.frame.visible
  local wanted
  for _, member in ipairs(want and T.members(want) or EMPTY) do
    wanted = wanted or relate.call_of(member)
  end
  fn.loose = want ~= nil and want.k == 'any' or nil
  if wanted then
    local packs = given_packs(wanted, #fn.params)
    for i, param in ipairs(fn.params) do
      if not param.type then
        param.type = T.at(packs, i)
        param.contextual = true
      end
    end
    fn.given_packs = packs
    if wanted.rets and not fn.rets and not wanted.unstated then
      local open = false
      for _, pack in ipairs(wanted.rets) do
        for _, t in ipairs(pack) do
          open = open or relate.has_vars(t)
        end
        open = open or pack.rest ~= nil
      end
      if not open and #wanted.rets == 1 then fn.wanted_rets = wanted.rets end
    end
    fn.contextual = wanted
  end
  fn.waits = self.recording
  table.insert(self.frame.pending, fn)
  return fn
end

function expressions.FunctionExpr(self, node, want)
  -- The comment above a line is about the first function on it.
  local before = self.file.src:sub(math.max(1, node.start - node.column + 1), node.start - 1)
  local first = not before:find '%f[%w_]function%f[^%w_]'
  local doc = first and self.program:doc_at(self.file, node.line)
  return self:closure(node, node.body, doc and doc.has_signature and doc or nil, want)
end

function expressions.ArrowFunctionExpr(self, node, want)
  return self:closure(node, node, nil, want)
end

--- What a function returns. A function without a `@return` is read when
--- something first asks.
--- @param fn nvelope.check.Fn
--- @return nvelope.check.Pack[]
function Flow:returns(fn)
  if fn.rets then return fn.rets end
  if fn.wanted_rets then return fn.wanted_rets end
  if fn.coroutine then return self:resumed(fn.coroutine) end
  if not fn.node or fn.state == 'running' then return { { rest = ANY } } end
  -- A function that waits for its check gets it now, so it runs only once.
  self:run_body(fn, not fn.waits)
  return fn.rets --[[@as nvelope.check.Pack[] ]]
end

--- @param fn nvelope.check.Fn
--- @param quiet boolean
function Flow:run_body(fn, quiet)
  if self.nesting > 60 then
    fn.rets = fn.rets or { { rest = ANY } }
    return
  end
  local signals = self.program.signals
  local reader = signals.reader
  signals.reader = assert(fn.file).signal
  self.nesting = self.nesting + 1
  fn.ran = not quiet and self.quiet == 0 and 'aloud' or fn.ran or 'quietly'
  local file, frame, running = self.file, self.frame, fn.state
  fn.state = 'running'
  local source = assert(fn.file)
  self.file = source
  if quiet then self.quiet = self.quiet + 1 end
  local effects = { fields = {}, calls = {}, unknown = false }
  local node = assert(fn.node)
  source.runs.effects[node] = effects
  local calls = { list = {}, params = {}, yields = {} }
  source.runs.calls[node] = calls
  local given = {} --- @type table<integer, table<nvelope.check.Step, nvelope.check.Given>>
  source.runs.given[node] = given
  self.frame = {
    body = node,
    params = setmetatable({}, { __index = fn.outer_params }),
    given = given,
    file = source,
    state = fn.env and fn.env:copy() or State.new(),
    vars = fn.vars,
    names = setmetatable({}, { __index = fn.names }) --[[@as table<string, Binding>]],
    visible = setmetatable(
      {},
      { __index = fn.visible }
    ) --[[@as table<Binding, nvelope.check.BindingInfo>]],
    want = fn.stated and fn.rets or fn.wanted_rets,
    found = {},
    vararg = fn.vararg,
    effects = effects,
    calls = calls,
    handoffs = {},
    pending = {},
    depth = 0,
    breaks = {},
    loops = {},
  }
  for binding, info in pairs(fn.visible or EMPTY) do
    self.frame.visible[binding] = info
  end
  self:bind_params(fn)
  local body = node.body
  if body.kind ~= 'Block' then
    self.frame.found[1] = self:values({ body })[1]
    self.frame.state.dead = true
  else
    self:block(body)
  end
  local found = self.frame.found
  if not self.frame.state.dead then
    self:check_end(fn)
    found[#found + 1] = {}
  end
  if not fn.rets then
    if #found == 0 then found[1] = { NEVER } end
    fn.rets = self:tidy(found)
  end
  self:drain(quiet)
  self.file, self.frame = file, frame
  fn.state = running
  if quiet then self.quiet = self.quiet - 1 end
  self.nesting = self.nesting - 1
  signals.reader = reader
end

--- @param packs nvelope.check.Pack[]
--- @return nvelope.check.Pack[]
function Flow:tidy(packs)
  local seen, out = {}, {}
  for _, pack in ipairs(packs) do
    local key = {}
    for i, t in ipairs(pack) do
      key[i] = t.id
    end
    local text = table.concat(key, ',') .. (pack.rest and '+' .. pack.rest.id or '')
    if not seen[text] then
      seen[text] = true
      out[#out + 1] = pack
    end
  end
  if #out <= 8 then return out end
  local width = 0
  for _, pack in ipairs(out) do
    width = math.max(width, #pack)
  end
  local one = {}
  for i = 1, width do
    one[i] = T.at(out, i)
  end
  return { one }
end

--- @param fn nvelope.check.Fn
function Flow:bind_params(fn)
  local offset = 0
  local params = fn.params
  if fn.receiver then params = vim.list_extend({ fn.receiver }, params) end
  local self_binding = self.file.scope.self_of[fn.node]
  if self_binding then
    offset = fn.method and 1 or 0
    self:declare(self_binding, fn.method and params[1] and params[1].type or ANY, false)
    if fn.method then
      self.frame.params[self:root(self_binding)] = { given = self.frame.given, index = 1 }
    end
  end
  local places = {}
  for i, name in ipairs(assert(fn.node).params) do
    local param = params[i + offset] or { name = name.name.text }
    local binding = self:binding(name)
    if binding and param.contextual then places[i + offset] = self:root(binding) end
    if binding then
      local t = param.type
      local info = self:info(binding)
      if t then
        if param.optional then t = T.optional(t) end
        if not param.contextual then info.declared = t end
        self:declare(binding, t, false)
        if param.contextual then self:record(binding, t) end
      else
        t = self:untyped(fn, i + offset, name)
        self:declare(binding, t, false)
        self:record(binding, t)
      end
      self.frame.params[self:root(binding)] =
        { given = self.frame.given, index = i + offset - (fn.receiver and 1 or 0) }
    end
  end
  self:link(places, fn.given_packs or EMPTY)
end

--- Lets a test of one place say something about the others.
--- @param places nvelope.check.Place[]
--- @param packs nvelope.check.Pack[] the values that the places can hold together
function Flow:link(places, packs)
  if #packs < 2 then return end
  local group = { places = places, packs = packs }
  for _, place in pairs(places) do
    self.frame.state.groups[place] = group
  end
end

--- The type of a parameter that no annotation or caller's signature gives. A
--- local function that is only ever called has the types that its calls pass.
--- @param fn nvelope.check.Fn
--- @param i integer
--- @param name NameExpr
--- @return nvelope.check.Type
function Flow:untyped(fn, i, name)
  local passed = self.file.passed[fn.node]
  if fn.name_of and not self:escapes(fn.name_of) then return passed and passed[i] or ANY end
  local binding = self:binding(name)
  local used = binding and #binding.reads > 0
  if used and not fn.contextual and not fn.loose then
    self:report(name, 'missing-param-type', '`%s` has no type', name.name.text)
  elseif binding and fn.loose and not self.file.covered[fn.node] then
    self:check_implicit(binding, ANY, name)
  end
  return ANY
end

--- @param fn nvelope.check.Fn
function Flow:check_end(fn)
  local want = self.frame.want
  if not want or #want == 0 then return end
  for _, pack in ipairs(want) do
    if not pack[1] or T.has_nil(pack[1]) or pack[1].k == 'any' or pack[1].k == 'unknown' then
      return
    end
  end
  local node = assert(fn.node)
  local at = node.end_token or node
  self:report(at, 'missing-return', 'the function can end without a return value')
end

--- Checks the bodies of the functions that the current body makes. They come
--- last, because they see every variable that the body assigns.
--- @param quiet boolean
function Flow:drain(quiet)
  if quiet and not self.recording then return end
  local pending = self.frame.pending
  self.frame.pending = {}
  for _, fn in ipairs(pending) do
    local checked = fn.ran == 'aloud' or fn.ran and self.quiet > 0
    if fn.state ~= 'running' and not checked then self:run_body(fn, false) end
  end
  -- The end of the body is not reachable after a `return`, but the handoffs were.
  self.frame.state.dead = false
  for _, handoff in ipairs(self.frame.handoffs) do
    local calls = handoff.callee and self:calls_of(handoff.callee)
    local runs_inside = calls and calls.params[handoff.index]
    if not runs_inside and self:suspends(handoff.fn) then
      self:report(
        handoff.node,
        'not-yieldable',
        'this function may suspend its coroutine, but `%s` may not',
        T.show(handoff.want)
      )
    end
  end
end

--------------------------------------------------------------------------------
-- Calls
--------------------------------------------------------------------------------

--- @param node Expression
--- @return boolean
local function is_function(node)
  local kind = strip(node).kind
  return kind == 'FunctionExpr' or kind == 'ArrowFunctionExpr'
end

--- What the body of `fn` calls, or nil when nothing can run it now.
--- @param fn nvelope.check.Fn
--- @return nvelope.check.Calls?
function Flow:calls_of(fn)
  if not fn.node then return nil end
  local file = assert(fn.file)
  if not file.runs.calls[fn.node] and fn.state ~= 'running' and self.nesting < 20 then
    self:run_body(fn, not fn.waits)
  end
  return file.runs.calls[fn.node]
end

--- Whether calling `fn` may suspend the coroutine that calls it. In the
--- project's own code, the body says so as well as a comment.
--- @param fn nvelope.check.Fn
--- @param seen? table<Node, true>
--- @return boolean
function Flow:suspends(fn, seen)
  if fn.async then return true end
  local file = fn.file
  if not file or not file.own then return false end
  self:calls_of(fn)
  return self:body_suspends(file, assert(fn.node), seen)
end

--- @param file nvelope.check.File the one that has the body
--- @param body Node
--- @param seen? table<Node, true>
--- @return boolean
function Flow:body_suspends(file, body, seen)
  seen = seen or {}
  if seen[body] then return false end
  seen[body] = true
  local calls = file.runs.calls[body]
  for _, call in ipairs(calls and calls.list or EMPTY) do
    if self:call_suspends(call, seen) then return true end
  end
  return false
end

--- A callback suspends its caller only when the function that gets it calls it
--- before it returns.
--- @param call nvelope.check.Call
--- @param seen? table<Node, true>
--- @return boolean
function Flow:call_suspends(call, seen)
  local callback = call.callback
  if not callback then return self:suspends(call.callee, seen) end
  local calls = self:calls_of(call.callee)
  return calls ~= nil and calls.params[call.index] ~= nil and self:suspends(callback, seen)
end

--- Adds what calling `fn` passes to `coroutine.yield` to `out`.
--- @param fn nvelope.check.Fn
--- @param seen table<Node, true>
--- @param out nvelope.check.Pack[]
function Flow:add_yields(fn, seen, out)
  if fn.facts and fn.facts.operation == 'coroutine.yield' then return end
  if not fn.file or not fn.file.own then
    if fn.async then out[#out + 1] = { rest = UNKNOWN } end
    return
  end
  local node = assert(fn.node)
  if seen[node] then return end
  seen[node] = true
  local calls = self:calls_of(fn)
  if not calls then return end
  vim.list_extend(out, calls.yields)
  for _, call in ipairs(calls.list) do
    if self:call_suspends(call) then self:add_yields(call.callback or call.callee, seen, out) end
  end
end

--- What a coroutine gives each time that something resumes it: what its body
--- yields, and at the end what it returns.
--- @param body nvelope.check.Fn
--- @return nvelope.check.Pack[]
function Flow:resumed(body)
  local out = {} --- @type nvelope.check.Pack[]
  self:add_yields(body, {}, out)
  for _, pack in ipairs(self:returns(body)) do
    if not pack[1] or pack[1].k ~= 'never' then out[#out + 1] = pack end
  end
  return self:tidy(out)
end

--- Records the values that a call sends to a coroutine.
--- @param body nvelope.check.Fn
--- @param sent nvelope.check.Type[]
function Flow:send(body, sent)
  local coroutine = body.file and body.file.coroutines[body.node]
  if not coroutine then return end
  local pack = vim.tbl_map(T.widen, sent) --[[@as nvelope.check.Pack]]
  local is_maker = coroutine.maker == self.frame
  coroutine.is_shared = coroutine.is_shared or not is_maker
  if is_maker and self.frame.depth == 0 and not coroutine.is_started then
    coroutine.first = pack
  else
    table.insert(coroutine.sent, pack)
  end
  coroutine.is_started = true
end

--- What `coroutine.yield` gives in the body that runs now, or nil when code that
--- the checker does not follow may resume it.
--- @return nvelope.check.Pack[]?
function Flow:received()
  local coroutine = self.file.coroutines[self.frame.body]
  if not coroutine then return nil end
  local out = vim.list_slice(coroutine.sent)
  if coroutine.is_shared then out[#out + 1] = coroutine.first end
  return #out > 0 and self:tidy(out) or nil
end

--- Whether other code can get what a variable holds. A call of it cannot, and
--- neither can a function that only resumes a thread or reads its status.
--- @param binding Binding
--- @return boolean
function Flow:escapes(binding)
  for _, call in ipairs(self.file.given_to[binding] or EMPTY) do
    local operation = self:operation(call.left)
    if operation ~= 'coroutine.resume' and operation ~= 'coroutine.status' then return true end
  end
  return self.file.escapes[binding] == true
end

--- Follows the coroutine that a new variable holds, when nothing else can.
--- @param binding Binding
--- @param value Expression
--- @param t nvelope.check.Type
function Flow:follow_coroutine(binding, value, t)
  local body = t.coroutine
  local made = body and strip(value).arguments
  if not made or not made[1] or not is_function(made[1]) then return end
  if #binding.writes > 0 or self:escapes(binding) then return end
  local node = assert(body.node)
  local coroutines = assert(body.file).coroutines
  local known = coroutines[node]
  coroutines[node] = {
    maker = self.frame,
    is_started = false,
    is_shared = known ~= nil and known.is_shared,
    sent = known and known.sent or {},
  }
end

--- Adds what calling `fn` may change to `out`.
--- @param fn nvelope.check.Type?
--- @param seen table<Node, true>
--- @param out nvelope.check.Effects
function Flow:effects_of(fn, seen, out)
  if not fn or fn.k ~= 'fn' then
    out.unknown = true
    return out
  end
  if fn.facts and fn.facts.runs_code then out.unknown = true end
  if fn.is_library or fn.file and not fn.file.own then return out end
  if not fn.node then
    out.unknown = true
    return out
  end
  if seen[fn.node] then return out end
  seen[fn.node] = true
  local runs = assert(fn.file).runs
  local effects = runs.effects[fn.node]
  if not effects then
    if fn.state ~= 'running' and self.nesting < 20 then self:run_body(fn, not fn.waits) end
    effects = runs.effects[fn.node]
  end
  if not effects then return out end
  out.unknown = out.unknown or effects.unknown
  out.shrinks = out.shrinks or effects.shrinks
  for name, t in pairs(effects.fields) do
    out.fields[name] = out.fields[name] and T.union { out.fields[name], t } or t
  end
  for callee in pairs(effects.calls) do
    if out.unknown then break end
    self:effects_of(callee, seen, out)
  end
  return out
end

--- Whether any of the calls after the first `skipped` suspends the coroutine.
--- @param calls nvelope.check.Call[]
--- @param skipped integer
--- @return boolean
function Flow:any_suspends(calls, skipped)
  for i = skipped + 1, #calls do
    if self:call_suspends(assert(calls[i])) then return true end
  end
  return false
end

--- Forgets what a call may have changed.
--- @param fn nvelope.check.Fn?
--- @param arguments nvelope.check.Type[]
function Flow:after_call(fn, arguments)
  local effects, calls = self.frame.effects, self.frame.calls.list
  local before = #calls
  if fn then calls[before + 1] = { callee = fn } end
  local callees = { fn or ANY }
  for i, t in ipairs(arguments) do
    if t.k == 'fn' and t.node then
      callees[#callees + 1] = t
      if fn then calls[#calls + 1] = { callee = fn, callback = t, index = i } end
    end
  end
  for _, callee in ipairs(callees) do
    if callee.k ~= 'fn' or not callee.node and not callee.is_library then
      effects.unknown = true
    elseif not callee.is_library or callee.facts and callee.facts.runs_code then
      effects.calls[callee] = true
    end
  end
  local state = self.frame.state
  local has_fields, has_captured = false, false
  for place in pairs(state.facts) do
    has_fields = has_fields or Place.step(place) ~= nil
  end
  for _, info in pairs(self.frame.visible) do
    if info.closure_writes and state.facts[Place.variable(info.id)] then has_captured = true end
  end
  if not has_fields and not has_captured then return end
  --- @type nvelope.check.Effects
  local total = { fields = {}, calls = {}, unknown = false }
  local seen = {}
  for _, callee in ipairs(callees) do
    self:effects_of(callee, seen, total)
  end
  total.unknown = total.unknown or self:any_suspends(calls, before)
  if has_fields then
    state:forget_fields(not total.unknown and total.fields or nil, relate.is_sub)
    if total.shrinks then state:forget_items() end
  end
  if not has_captured then return end
  for binding, info in pairs(self.frame.visible) do
    local place = Place.variable(info.id)
    if info.closure_writes and state.facts[place] then
      local touched = total.unknown
      for body in pairs(seen) do
        for _, written in ipairs(self.file.writes_in[body] or EMPTY) do
          touched = touched or written == binding
        end
      end
      if touched then
        state:forget(place, true)
        state.facts[place] = self:binding_type(binding)
      end
    end
  end
end

--- @class nvelope.check.Argument
--- @field node Expression
--- @field type? nvelope.check.Type nil for a literal that waits for its parameter's type

--- Whether an argument has a literal that the parameter's type gives its type.
--- @param node Expression
--- @return boolean
local function waits(node)
  node = strip(node)
  if node.kind == 'OperatorExpr' and (node.op == 'and' or node.op == 'or') then
    return waits(node.right) or node.op == 'or' and waits(node.left)
  end
  return is_function(node) or node.kind == 'TableExpr'
end

--- @param node CallExpr
--- @return nvelope.check.Argument[]
--- @return nvelope.check.Type? rest the type of any further arguments
--- @return integer optional how many of the last arguments a call may leave out
function Flow:arguments(node)
  local out, rest = {}, nil
  local list = node.arguments
  local certain = #list
  for i, argument in ipairs(list) do
    if waits(argument) and not self.file.docs.casts[argument.stop] then
      out[i] = { node = argument }
    elseif i < #list then
      out[i] = { node = argument, type = self:expr(argument) }
    else
      local packs = self:multi(argument)
      local least, most = math.huge, 1
      for _, pack in ipairs(packs) do
        least, most = math.min(least, #pack), math.max(most, #pack)
        rest = pack.rest or rest
      end
      local certain_value = argument.kind ~= 'VarargExpr' and not rest
      for j = 1, most do
        if #packs == 1 and least == 0 and rest then break end
        out[i + j - 1] = { node = argument, type = T.at(packs, j) }
      end
      certain = certain_value and #list or i - 1 + math.max(0, least) --[[@as integer]]
    end
  end
  return out, rest, certain
end

--- @param fn nvelope.check.Fn
--- @param arguments nvelope.check.Argument[]
--- @param rest nvelope.check.Type?
--- @return boolean
function Flow:accepts(fn, arguments, rest)
  if #arguments > #fn.params and not fn.vararg then return false end
  local solver = self:solver(fn)
  for i, param in ipairs(fn.params) do
    local argument = arguments[i]
    local want = param.type or ANY
    if param.optional then want = T.optional(want) end
    if want.k == 'template' then want = T.string end
    if not argument then
      if not rest and not T.has_nil(want) and want.k ~= 'any' then return false end
    else
      local got = argument.type and T.writable(argument.type)
      if not got then
        got = strip(argument.node).kind == 'TableExpr' and T.table or T['function']
      end
      if solver then
        relate.infer(solver, want, got)
        want = relate.subst(want, relate.solve(solver))
      end
      if relate.has_vars(want) then
        if want.k ~= 'var' and got.k ~= 'any' and not relate.overlap(got, want) then
          return false
        end
      elseif not relate.is_sub(got, want) then
        if not (got.k == 'table' and relate.is_sub(T.table, T.non_nil(want))) then return false end
      end
      if got.k == 'table' and not argument.type then
        local constructor = strip(argument.node) --[[@as TableExpr]]
        local target, several = self:wanted_table(constructor, want)
        if
          not target
          and not several
          and want.k ~= 'any'
          and want.k ~= 'table'
          and not relate.is_sub(T.table, want)
        then
          return false
        end
      end
    end
  end
  return true
end

--- @param fn nvelope.check.Fn
--- @return nvelope.check.Solver?
function Flow:solver(fn)
  if not fn.tparams or #fn.tparams == 0 then return nil end
  local vars = {}
  for _, var in ipairs(fn.tparams) do
    vars[var] = true
  end
  return { vars = vars, found = {} }
end

--- @param fn nvelope.check.Fn
--- @param arguments nvelope.check.Argument[]
--- @param rest nvelope.check.Type?
--- @return nvelope.check.Fn
function Flow:choose(fn, arguments, rest)
  local overloads = fn.overloads
  if not overloads or #overloads == 0 then return fn end
  -- `names or {}` has to have a type before it can say which overload fits.
  for _, argument in ipairs(arguments) do
    if not argument.type and strip(argument.node).kind == 'OperatorExpr' then
      argument.type = self:expr(argument.node)
    end
  end
  -- An overload for one literal, such as `format: '*a'`, says more than the rest.
  for _, overload in ipairs(overloads) do
    local literal = false
    for _, param in ipairs(overload.params) do
      for _, member in ipairs(param.type and T.members(param.type) or EMPTY) do
        literal = literal or member.k == 'literal'
      end
    end
    if literal and self:accepts(overload, arguments, rest) then return overload end
  end
  -- A definition that takes `...` alone leaves it to its overloads to say more.
  local says_nothing = #fn.params == 0 and fn.vararg == ANY
  if not says_nothing and self:accepts(fn, arguments, rest) then return fn end
  for _, overload in ipairs(overloads) do
    if self:accepts(overload, arguments, rest) then return overload end
  end
  for _, overload in ipairs(overloads) do
    if #overload.params == #arguments and #fn.params ~= #arguments then return overload end
  end
  return fn
end

-- What these return is a new table, so it is no longer read-only. Only a deep
-- copy has new tables inside it too.
local COPIES = {
  deep_copy = T.writable,
  shallow_copy = relate.shallow_copy,
}

--- @param fn nvelope.check.Fn
--- @param arguments nvelope.check.Argument[]
--- @param want nvelope.check.Type?
--- @return nvelope.check.Pack[]
function Flow:apply(fn, arguments, want)
  local solver = self:solver(fn)
  local several = solver and fn.vararg and solver.vars[fn.vararg] and fn.vararg.variadic
  local wants, checks = {}, {}
  local function wanted(i)
    local param = fn.params[i]
    if not param then return not several and fn.vararg or nil end
    local t = param.type or ANY
    return param.optional and T.optional(t) or t
  end
  for i = 1, #arguments do
    wants[i] = wanted(i)
  end
  --- @param i integer
  --- @param t nvelope.check.Type
  local function infer(i, t)
    local target = wants[i]
    if not solver or not target then return end
    if target.k == 'template' then
      local name = t.k == 'literal' and t.value
      local class = type(name) == 'string' and self.program:declared(name, {})
      if class then relate.infer(solver, target.inner, class) end
    else
      relate.infer(solver, target, t)
    end
  end
  for i, argument in ipairs(arguments) do
    if argument.type then infer(i, argument.type) end
  end
  if solver and several and not solver.found[fn.vararg] then
    local given = {}
    for i = #fn.params + 1, #arguments do
      given[#given + 1] = T.widen(arguments[i].type or ANY)
    end
    relate.infer_pack(solver, { fn.vararg }, given)
  end
  --- @param i integer
  --- @param argument nvelope.check.Argument
  local function read(i, argument)
    local target = wants[i]
    if target and solver then
      local solved = relate.solve(solver)
      for var in pairs(is_function(argument.node) and solver.vars or EMPTY) do
        -- The function can take any number of values that nothing describes yet.
        if var.variadic and not solved[var] then solved[var] = T.pack { rest = UNKNOWN } end
      end
      target = relate.subst(target, solved)
    end
    local literal = strip(argument.node)
    local open = target and relate.has_vars(target)
    local got
    if literal.kind == 'TableExpr' and open then
      got = self:shape(literal)
    else
      got =
        self:expr(argument.node, not (open and literal.kind == 'OperatorExpr') and target or nil)
    end
    argument.type = got
    checks[i] = literal.kind == 'TableExpr' and not open and target and relate.is_sub(got, target)
    infer(i, got)
  end
  -- The other arguments say what a function's parameters are, as in
  -- `vim.tbl_map(function(name) ... end, { 'a', 'b' })`.
  for i, argument in ipairs(arguments) do
    if not argument.type and not is_function(argument.node) then read(i, argument) end
  end
  for i, argument in ipairs(arguments) do
    if not argument.type then read(i, argument) end
  end
  local map = solver and relate.solve(solver) or {}
  -- Only what the arguments leave open comes from the place of the result.
  local from_result = want and self:solver(fn)
  if from_result then
    for _, pack in ipairs(fn.rets or EMPTY) do
      if want and pack[1] then relate.infer(from_result, pack[1], want) end
    end
    for var, t in pairs(relate.solve(from_result)) do
      map[var] = map[var] or t
    end
  end
  for var in pairs(solver and solver.vars or EMPTY) do
    local solved, bound = map[var], var.bound
    if not solved then
      map[var] = var.variadic and T.pack { rest = UNKNOWN } or bound or UNKNOWN
    elseif bound and not relate.is_sub(solved, bound) then
      -- The argument that breaks the bound is what gets reported.
      local rest_type = T.non_nil(solved)
      map[var] = relate.is_sub(rest_type, bound) and T.widen(rest_type) or bound
    elseif not var.variadic then
      map[var] = self:settle(var, solved, fn)
    end
  end
  local extra = several and map[fn.vararg]
  if extra and extra.k == 'pack' then
    for i = #fn.params + 1, #arguments do
      wants[i] = extra.items[i - #fn.params] or extra.items.rest
    end
  end
  for i, argument in ipairs(arguments) do
    local target = wants[i]
    -- A table that is still being filled takes any item.
    local list = arguments[1] and arguments[1].type
    local filled = fn.facts and fn.facts.operation == 'append' and list and list.open
    if target and target.k ~= 'template' and not checks[i] and not filled then
      target = relate.subst(target, map)
      local got = argument.type or ANY
      -- What the function does with the table says whether it takes a read-only
      -- one. Without a body, only its type can say so.
      local fits = self:fit(argument.node, T.writable(got), target, 'param-type-mismatch', fn, i)
      local may_write = not fn.node
        and not fn.is_library
        and not relate.is_sub(T.readonly(got), target)
      if fits and may_write then self:change(argument) end
      -- Lua's and Neovim's own functions only read such a table.
      if not fn.is_library then self:fill(argument.type, target) end
    end
  end
  local rets = self:returns(fn)
  if not next(map) then return rets end
  local copy = fn.facts and COPIES[fn.facts.operation]
  if copy then
    for var, t in pairs(map) do
      map[var] = copy(t)
    end
  end
  local out = {}
  for i, pack in ipairs(rets) do
    out[i] = relate.subst_pack(pack, map)
  end
  return out
end

--- Gives an empty table the items that a function may put in it.
--- @param given? nvelope.check.Type
--- @param wanted nvelope.check.Type
function Flow:fill(given, wanted)
  if not given or not given.open or next(given.fields) then return end
  for _, member in ipairs(T.members(wanted)) do
    if member.k == 'array' then self:add_entry(given, T.integer, member.item) end
    if member.k == 'map' then self:add_entry(given, member.key, member.val) end
  end
end

--- A literal argument stands for its base type in a list or table that the
--- call returns, because later code may put other values there.
--- @param var nvelope.check.Var
--- @param t nvelope.check.Type
--- @param fn nvelope.check.Fn
--- @return nvelope.check.Type
function Flow:settle(var, t, fn)
  if var.bound and var.bound.k == 'number' then return T.widen(t) end
  for _, pack in ipairs(fn.rets or EMPTY) do
    for _, ret in ipairs(pack) do
      local held = ret ~= var and T.non_nil(ret) ~= var and ret.k ~= 'fn'
      if held and relate.mentions(ret, var) then return T.widen(t) end
    end
  end
  return t
end

--- @param node CallExpr
--- @param fn nvelope.check.Fn
--- @param arguments nvelope.check.Argument[]
--- @param rest nvelope.check.Type?
--- @param certain integer
--- @param method integer
function Flow:check_count(node, fn, arguments, rest, certain, method)
  if #arguments > #fn.params and not fn.vararg then
    if fn.contextual then return end
    local extra = arguments[#fn.params + 1] --[[@as nvelope.check.Argument]]
    -- A field declared as `fun()` may still be called with `:`.
    local only_self = method == 1 and not fn.method and #arguments == #fn.params + 1
    if not only_self and #fn.params + 1 <= certain + method then
      self:report(
        extra.node,
        'redundant-parameter',
        'expected %d arguments but found %d',
        #fn.params - method,
        #arguments - method
      )
    end
    return
  end
  if rest then return end
  for i = #arguments + 1, #fn.params do
    local param = fn.params[i]
    local t = param.type
    if not param.optional and t and not T.has_nil(t) and t.k ~= 'any' and t.k ~= 'unknown' then
      self:report(node, 'missing-parameter', 'missing the argument `%s`', param.name)
      return
    end
  end
end

--- @param node CallExpr
--- @param want? nvelope.check.Type
--- @return nvelope.check.Pack[]
function Flow:call(node, want)
  local callee_node = node.left
  local operation = self:operation(callee_node)
  self.file.operations[node] = operation
  local special = self.special[operation]
  local result = special and special(self, node, want)
  if result then
    self:expr(callee_node) -- Hover shows the function too.
    return result
  end
  local receiver, callee
  local receiver_node = callee_node
  local optional = false
  if callee_node.kind == 'OperatorExpr' and (callee_node.op == ':' or callee_node.op == '?.:') then
    receiver_node = callee_node.left
    receiver = self:expr(receiver_node)
    self:see(receiver_node, receiver)
    if callee_node.op == '?.:' then
      optional = T.has_nil(receiver)
      receiver = T.non_nil(receiver)
    else
      receiver = self:need(callee_node.left, receiver, 'call a method of')
    end
    callee = self:member(callee_node, receiver, callee_node.right.name.text)
    reach.record(self:read_at(callee_node), callee)
    self:see(callee_node, callee)
  else
    callee = self:expr(callee_node)
    self:see(callee_node, callee)
  end
  if node.op == '?.(' then
    optional = optional or T.has_nil(callee)
    callee = T.non_nil(callee)
  elseif callee.k ~= 'any' then
    callee = self:need(callee_node, callee, 'call')
  end
  if self:comes_from_any(node) then
    for _, argument in ipairs(node.arguments) do
      local given = strip(argument)
      if given.kind == 'FunctionExpr' then self.file.covered[given.body] = true end
    end
  end
  local arguments, rest, certain = self:arguments(node)
  if receiver then table.insert(arguments, 1, { node = receiver_node, type = receiver }) end
  local results = {}
  for _, given in ipairs(self:combinations(callee, arguments)) do
    local found = self:invoke(node, callee, given, rest, certain, receiver and 1 or 0, want)
    vim.list_extend(results, found)
  end
  if not optional then return results end
  local out = { { NIL } }
  vim.list_extend(out, results)
  return out
end

--- The arguments of each call that `arguments` can make. Variables that one
--- callback got together, such as an error and a result, fit an overload only in
--- the combinations that exist.
--- @param callee nvelope.check.Type
--- @param arguments nvelope.check.Argument[]
--- @return nvelope.check.Argument[][]
function Flow:combinations(callee, arguments)
  local fn = relate.call_of(callee)
  if not fn or #relate.calls(fn) < 2 then return { arguments } end
  local group --- @type nvelope.check.Group?
  local slots = {} --- @type table<integer, integer>
  for i, argument in ipairs(arguments) do
    local place = argument.type and self:place(argument.node)
    local found = place and self.frame.state.groups[place]
    group = group or found
    for slot, other in pairs(found and found == group and group.places or EMPTY) do
      if other == place then slots[i] = slot end
    end
  end
  if not group or vim.tbl_count(slots) < 2 then return { arguments } end
  local out = {}
  for i, pack in ipairs(group.packs) do
    local given = {}
    for j, argument in ipairs(arguments) do
      local t = slots[j] and T.at({ pack }, slots[j]) or argument.type
      given[j] = { node = argument.node, type = t }
    end
    -- A nil at the end is the same as no argument.
    for j = #given, 1, -1 do
      if not slots[j] or given[j].type ~= NIL then break end
      given[j] = nil
    end
    out[i] = given
  end
  return out
end

--- @param node CallExpr
--- @param callee nvelope.check.Type
--- @param arguments nvelope.check.Argument[]
--- @param rest nvelope.check.Type?
--- @param certain integer
--- @param method integer
--- @param want nvelope.check.Type?
--- @return nvelope.check.Pack[]
function Flow:invoke(node, callee, arguments, rest, certain, method, want)
  local place = self:place(node.left)
  local param = place and self.frame.params[place]
  if param and param.given == self.frame.given then self.frame.calls.params[param.index] = true end
  local options = T.members(callee)
  local results = {}
  for index, option in ipairs(options) do
    local fn = relate.call_of(option)
    if not fn then
      local loose = option.k == 'any'
        or option.k == 'function'
        or option.k == 'never'
        or option.k == 'table'
      if not loose then
        self:report(
          node.left,
          'call-non-callable',
          'cannot call a value of type `%s`',
          T.show(option)
        )
      end
      self:finish_arguments(arguments)
      results[#results + 1] = { rest = ANY }
      self:after_call(nil, self:types_of(arguments))
    else
      local base = fn
      fn = self:choose(fn, arguments, rest)
      fn.is_library, fn.facts = base.is_library, base.facts
      if fn.name_of and not self.trial then self:pass(fn, arguments) end
      self:check_count(node, fn, arguments, rest, certain, method)
      self:check_shared_name(fn, arguments)
      local copies = arguments
      if index < #options then
        copies = {}
        for i, argument in ipairs(arguments) do
          copies[i] = { node = argument.node, type = argument.type }
        end
      end
      local found = self:apply(fn, copies, want)
      found = self:matched(fn, copies) or found
      vim.list_extend(results, found)
      -- An overload says only the types. The definition's body says the rest.
      self:after_call(base.node and base or fn, self:types_of(copies))
      self:special_after(fn, copies)
      self:receive(fn, copies)
      if fn.facts and fn.facts.operation == 'string.format' then
        self:check_format(node, copies, rest, certain + method)
      end
    end
  end
  if #results == 0 then return { { rest = ANY } } end
  local ends = true
  for _, pack in ipairs(results) do
    ends = ends and pack[1] ~= nil and pack[1].k == 'never'
  end
  if ends and #options == 1 then self.frame.state.dead = true end
  return results
end

--- Records what a call gives the untyped parameters of a local function.
--- @param fn nvelope.check.Fn
--- @param arguments nvelope.check.Argument[]
function Flow:pass(fn, arguments)
  local file = assert(fn.file)
  local node = assert(fn.node)
  local passed = file.passed[node]
  if not passed then
    passed = {}
    file.passed[node] = passed
  end
  for i, param in ipairs(fn.params) do
    if not param.type then
      local argument = arguments[i]
      local t = argument and (argument.type or ANY) or NIL
      passed[i] = passed[i] and T.union { passed[i], t } or t
    end
  end
end

--- @param arguments nvelope.check.Argument[]
function Flow:finish_arguments(arguments)
  for _, argument in ipairs(arguments) do
    argument.type = argument.type or self:expr(argument.node, ANY)
  end
end

--- @param arguments nvelope.check.Argument[]
--- @return nvelope.check.Type[]
function Flow:types_of(arguments)
  local out = {}
  for i, argument in ipairs(arguments) do
    out[i] = argument.type or ANY
  end
  return out
end

local MATCHERS = { ['string.match'] = true, ['string.gmatch'] = true, ['string.find'] = true }

--- What a string function returns, when its arguments say more than its
--- signature does. An example is `s:match '(%a+)()'`, which gives a string and
--- an integer, or nothing.
--- @param fn nvelope.check.Fn
--- @param arguments nvelope.check.Argument[]
--- @return nvelope.check.Pack[]?
function Flow:matched(fn, arguments)
  local operation = fn.facts and fn.facts.operation
  if operation == 'string.byte' and #arguments <= 2 and arguments[1] then
    local text = self:place(arguments[1].node)
    local at = arguments[2] and arguments[2].node
    local byte = text and (at and self:item_place(text, at) or not at and Place.field(text, 1))
    local known = byte and self.frame.state.facts[byte]
    return known and { { T.integer } } or { { T.optional(T.integer) } }
  end
  local list = arguments[1] and arguments[1].type
  if operation == 'coroutine.yield' then
    table.insert(self.frame.calls.yields, self:types_of(arguments))
    return self:received()
  end
  -- The body can give its own thread to any other code, which can then resume it.
  local own_coroutine = operation == 'coroutine.running' and self.file.coroutines[self.frame.body]
  if own_coroutine then table.insert(own_coroutine.sent, { rest = UNKNOWN }) end
  if fn.coroutine then self:send(fn.coroutine, self:types_of(arguments)) end
  if operation == 'coroutine.wrap' and list and list.k == 'fn' then
    return { { T.new { k = 'fn', params = {}, vararg = ANY, coroutine = list } } }
  end
  if operation == 'coroutine.create' and list and list.k == 'fn' then
    return { { T.new { k = 'thread', coroutine = list } } }
  end
  local resumes = operation == 'coroutine.resume' and list and list.coroutine
  if resumes then
    self:send(resumes, vim.list_slice(self:types_of(arguments), 2))
    local out = { { T['false'], T.failure } } --- @type nvelope.check.Pack[]
    for _, pack in ipairs(self:resumed(resumes)) do
      out[#out + 1] = vim.list_extend({ T['true'], rest = pack.rest }, pack)
    end
    return out
  end
  if operation == 'unpack' and #arguments == 1 and list then
    if list.k == 'tuple' then return { list.items } end
    local fields = list.k == 'shape' and relate.fields(list) or EMPTY
    if #fields == 0 or relate.index_of(list)[1] then return nil end
    local pack = {}
    for i, field in ipairs(fields) do
      pack[i] = field.type
    end
    return { pack }
  end
  if not MATCHERS[operation] then return nil end
  local pattern = arguments[2] and arguments[2].type
  if not pattern or pattern.k ~= 'literal' or type(pattern.value) ~= 'string' then return nil end
  local plain = arguments[4] and arguments[4].type == T['true']
  local info = lua_pattern.read(plain and 'x' or pattern.value)
  local hit = {}
  if operation == 'string.find' then hit = { T.integer, T.integer } end
  for _, kind in ipairs(info.captures) do
    hit[#hit + 1] = T[kind]
  end
  if #hit == 0 then hit[1] = T.string end
  if operation == 'string.gmatch' then
    return { { T.new { k = 'fn', params = {}, rets = { hit } } } }
  end
  if info.always and not arguments[3] then return { hit } end
  return { hit, { NIL } }
end

--- What some library functions do to their arguments.
--- @param fn nvelope.check.Fn
--- @param arguments nvelope.check.Argument[]
function Flow:special_after(fn, arguments)
  local known = fn.facts or NO_FACTS
  local written --- @type nvelope.check.Argument?
  for _, position in ipairs(known.writes or EMPTY) do
    written = written or arguments[position]
  end
  if not written or not written.type then return end
  self:change(written)
  local operation = known.operation
  local appends = operation == 'append' and #arguments < 3 or operation == 'append_all'
  if not appends then
    self.frame.state:forget_items(self:place(written.node))
    self.frame.effects.shrinks = true
  end
  local last = arguments[#arguments]
  local added = last ~= written and last and last.type
  if not added then return end
  if operation == 'append' then
    self:put(written, Place.ITEM, { key = T.integer, val = added })
    local list = #arguments == 2 and self:place(written.node)
    if list and added.k ~= 'any' then self:know(Place.last(list), added) end
  end
  local item = operation == 'append_all' and relate.member(added, T.integer)
  if item then self:put(written, Place.ITEM, { key = T.integer, val = T.non_nil(item) }) end
end

--- What the current function puts in the table of one of its parameters, or nil
--- for another table. An empty result says that the function writes the table.
--- @param node Expression the table
--- @return table<nvelope.check.Step, nvelope.check.Given>?
function Flow:given_to(node)
  local place = self:place(node)
  local param = place and self.frame.params[place]
  if not param then return nil end
  local fields = param.given[param.index] or {}
  param.given[param.index] = fields
  return fields
end

--- Reports a call that can write the table of an argument.
--- @param argument nvelope.check.Argument
function Flow:change(argument)
  local t = argument.type or ANY
  if not T.is_readonly(t) then return end
  self:report(argument.node, 'param-type-mismatch', 'the function can change this `%s`', T.show(t))
end

--- Records what the current function puts in the table of one of its parameters.
--- @param node Expression the table
--- @param name nvelope.check.Step
--- @param given nvelope.check.Given
function Flow:give(node, name, given)
  local fields = self:given_to(node)
  if not fields or given.val.k == 'any' then return end
  local known = fields[name]
  fields[name] = known
    and { key = T.union { known.key, given.key }, val = T.union { known.val, given.val } }
    or given
end

--- What code may put in a table of the type `want`, by field name.
--- @param want nvelope.check.Type
--- @return table<nvelope.check.Step, nvelope.check.Given>
local function writes_of(want)
  local out = {} --- @type table<nvelope.check.Step, nvelope.check.Given>
  if want.writable then return out end
  if want.k == 'array' then
    out[Place.ITEM] = { key = T.integer, val = want.item }
  elseif want.k == 'map' then
    out[Place.ITEM] = { key = want.key, val = want.val }
  elseif want.k == 'shape' or want.k == 'class' then
    for name, field in pairs(relate.fields(want) or EMPTY) do
      if type(name) == 'string' then out[name] = { key = T.literal(name), val = field.type } end
    end
  end
  for name, given in pairs(out) do
    local val = given.val
    if val.k == 'any' or val.k == 'unknown' or relate.has_vars(val) then out[name] = nil end
  end
  return out
end

--- What a function with a parameter of the type `want` may put in an argument
--- of the type `got`. Of several alternatives, the one that `got` allows counts.
--- @param want nvelope.check.Type
--- @param got nvelope.check.Type
--- @return table<nvelope.check.Step, nvelope.check.Given>
local function allowed_writes(want, got)
  local first --- @type table<nvelope.check.Step, nvelope.check.Given>?
  got = T.non_nil(got)
  for _, alternative in ipairs(T.members(want)) do
    if alternative.k ~= 'nil' and relate.is_sub(got, alternative) then
      local writes, fits = writes_of(alternative), true
      for name, given in pairs(writes) do
        local held = relate.member(got, name == Place.ITEM and given.key or name)
        fits = fits and (not held or relate.is_sub(given.val, T.optional(held)))
      end
      if fits then return writes end
      first = first or writes
    end
  end
  return first or {}
end

--- What a call puts in its arguments. A `string[]` fits a parameter of the type
--- `(string|integer)[]`, but a function that adds an integer would leave the
--- caller with a list that is not a `string[]`. So a declared type is an error,
--- and a table without one gets the wider type.
--- @param fn nvelope.check.Fn
--- @param arguments nvelope.check.Argument[]
function Flow:receive(fn, arguments)
  if not fn.node and not fn.is_library then return self:receive_allowed(fn, arguments) end
  if not fn.node or not fn.file or not fn.file.own then return end
  for i, argument in ipairs(arguments) do
    if
      T.is_readonly(argument.type or ANY)
      and not self:leaves_alone(fn, i, argument.type or ANY)
    then
      self:change(argument)
    end
  end
  self:effects_of(fn, {}, { fields = {}, calls = {}, unknown = false })
  for i, fields in pairs(fn.file and fn.file.runs.given[fn.node] or EMPTY) do
    local argument = arguments[i]
    if argument and argument.type and not (fn.method and i == 1) then
      for name, given in pairs(fields) do
        if not relate.has_vars(given.val) then self:put(argument, name, given) end
      end
    end
  end
end

--- A table that starts as `below` and leaves it as it is.
--- @generic T
--- @param below table<Node, T>
--- @return table<Node, T>
local function layer(below) return setmetatable({}, { __index = below }) end

--- Runs the body of `fn` with parameter `i` as `t`, and returns its errors.
--- @param fn nvelope.check.Fn
--- @param i integer
--- @param t nvelope.check.Type?
--- @return table<string, true> errors
--- @return nvelope.check.Pack[] rets
function Flow:try(fn, i, t)
  local copy = {}
  for name, value in pairs(fn --[[@as table<string, unknown>]]) do
    copy[name] = value
  end
  copy.params = vim.list_slice(fn.params)
  copy.params[i] = vim.tbl_extend('force', assert(copy.params[i]), { type = t })
  copy.rets = fn.stated and fn.rets or nil
  copy.state = nil
  local tried = T.new(copy) --[[@as nvelope.check.Fn]]
  local file = assert(fn.file)
  local errors = {} --- @type table<string, true>
  local trial, recording = self.trial, self.recording
  local info, shapes, runs = file.info, file.shapes, file.runs
  file.runs = {
    effects = layer(runs.effects),
    calls = layer(runs.calls),
    given = layer(runs.given),
    loop_effects = layer(runs.loop_effects),
    loop_writes = layer(runs.loop_writes),
  }
  file.shapes = {}
  file.info = setmetatable({}, {
    --- @param copies table<Binding, nvelope.check.BindingInfo>
    --- @param binding Binding
    __index = function(copies, binding)
      local known = info[binding]
      if not known then return nil end
      copies[binding] = vim.tbl_extend('force', {}, known)
      return copies[binding]
    end,
  })
  self.trial = {
    file = file,
    body = assert(fn.node),
    outside = fn.visible or {},
    quiet = self.quiet + 1,
    first_id = tried.id,
    errors = errors,
  }
  self.recording = true
  self:run_body(tried, true)
  file.info, file.shapes, file.runs = info, shapes, runs
  self.trial, self.recording = trial, recording
  return errors, tried.rets or {}
end

--- Whether `fn` only reads its argument `i`, which has the read-only type `got`.
--- That is so when its body has no new errors with a read-only parameter.
--- @param fn nvelope.check.Fn
--- @param i integer
--- @param got nvelope.check.Type
--- @return boolean
function Flow:leaves_alone(fn, i, got)
  local param = fn.params[i]
  -- Calls say what an untyped parameter is, so its body is checked with that.
  if not param or not param.type and not self.trial then return true end
  local from = param.type or got
  local to = T.readonly(from, true)
  if param.type and from == to then return true end
  local node = assert(fn.node)
  local trials = assert(fn.file).trials
  local known = trials[node] or {}
  trials[node] = known
  local key = i .. ':' .. from.id
  if known[key] ~= nil then return known[key] end
  -- A function that calls itself is judged by the rest of its body.
  known[key] = true
  local rets = self:returns(fn)
  local errors, given = self:try(fn, i, to)
  local alone = true
  for position = 1, fn.stated and 0 or math.max(1, #(rets[1] or EMPTY)) do
    alone = alone and relate.is_sub(T.at(given, position), T.at(rets, position))
  end
  if alone and next(errors) then
    local usual = self:try(fn, i, T.writable(from))
    for place in pairs(errors) do
      alone = alone and usual[place] ~= nil
    end
  end
  known[key] = alone
  return alone
end

--- Whether a trial met a table that exists outside it.
--- @param shape nvelope.check.Shape
--- @return boolean
function Flow:is_outside(shape) return self.trial ~= nil and shape.id < self.trial.first_id end

--- Notes that the body of a trial keeps a value in a place that outlives the
--- call and holds the type `known`.
--- @param known nvelope.check.Type?
--- @param got nvelope.check.Type
function Flow:note_kept(known, got)
  local trial = self.trial
  if not trial or self.quiet ~= trial.quiet then return end
  if not relate.is_sub(got, known or ANY) then trial.errors.kept = true end
end

--- What a function whose type is all that is known may put in its arguments:
--- everything that its parameters allow.
--- @param fn nvelope.check.Fn
--- @param arguments nvelope.check.Argument[]
function Flow:receive_allowed(fn, arguments)
  for i, param in ipairs(fn.params) do
    local argument = arguments[i]
    if argument and param.type then
      for name, given in pairs(allowed_writes(param.type, argument.type or ANY)) do
        self:put(argument, name, given)
      end
    end
  end
end

--- @param shape nvelope.check.Shape
--- @param name nvelope.check.Step
--- @param given nvelope.check.Given
function Flow:widen(shape, name, given)
  if self:is_outside(shape) then return end
  if name ~= Place.ITEM then
    if shape.fields[name] then self:add_field(shape, name, given.val, false) end
    return
  end
  self:add_entry(shape, given.key, given.val)
  if not relate.is_sub(T.integer, given.key) then return end
  for key, field in pairs(shape.fields) do
    if type(key) == 'number' then field.type = T.union { field.type, given.val } end
  end
end

--- @param argument nvelope.check.Argument
--- @param name nvelope.check.Step
--- @param given nvelope.check.Given
function Flow:put(argument, name, given)
  self:give(argument.node, name, given)
  for _, member in ipairs(T.members(argument.type or ANY)) do
    if member.k == 'shape' and member.open then
      self:widen(member, name, given)
    elseif member.k ~= 'any' and member.k ~= 'nil' and not member.writable then
      local wanted = relate.member(member, name == Place.ITEM and given.key or name)
      if wanted and not relate.is_sub(given.val, T.optional(wanted)) then
        self:report(
          argument.node,
          'param-type-mismatch',
          'the function can put `%s` in this `%s`',
          T.show(given.val),
          T.show(member)
        )
      end
    end
  end
end

local FORMAT_TYPES = { any = UNKNOWN, text = T.union { T.string, T.number }, number = T.number }

--- @param node CallExpr
--- @param arguments nvelope.check.Argument[] the format, then its values
--- @param rest nvelope.check.Type?
--- @param certain integer how many arguments the call has for certain
function Flow:check_format(node, arguments, rest, certain)
  local format = arguments[1] and arguments[1].type
  if not format or format.k ~= 'literal' or type(format.value) ~= 'string' then return end
  local kinds, problem = lua_format.read(format.value)
  if not kinds then
    self:report(node, 'invalid-format', '`%s` is not a valid conversion', assert(problem))
    return
  end
  for i, kind in ipairs(kinds) do
    local argument = arguments[i + 1]
    if argument then
      self:fit(argument.node, argument.type or ANY, FORMAT_TYPES[kind], 'param-type-mismatch')
    elseif not rest then
      self:report(node, 'missing-parameter', 'the format has %d values, not %d', #kinds, i - 1)
      return
    end
  end
  local extra = arguments[#kinds + 2]
  if extra and #kinds + 2 <= certain then
    self:report(extra.node, 'redundant-parameter', 'the format has only %d values', #kinds)
  end
end

--- Reports a fixed name that every vendored copy of the file gives to the same
--- thing. An empty name makes a new thing at each call.
--- @param fn nvelope.check.Fn
--- @param arguments nvelope.check.Argument[]
function Flow:check_shared_name(fn, arguments)
  local name = fn.facts and arguments[fn.facts.shares_name]
  if not name or not self.file.is_vendorable then return end
  local t = name.type
  if not t or t.k ~= 'literal' or type(t.value) ~= 'string' or t.value == '' then return end
  self:report(
    name.node,
    'shared-name',
    'every copy of this module shares this name; give each copy its own'
  )
end

--- @type table<string, nvelope.check.Special>
Flow.special = {}
local special = Flow.special

function special.assert(self, node)
  local first = node.arguments[1]
  if not first or #node.arguments > 1 and node.arguments[2].kind == 'VarargExpr' then return nil end
  local packs = self:multi(first)
  for i = 2, #node.arguments do
    local before = self.frame.state:copy()
    self:narrow(first, false)
    self:expr(assert(node.arguments[i]))
    self.frame.state = before
  end
  self:narrow(first, true)
  local out = {}
  for _, pack in ipairs(packs) do
    local value = T.truthy(pack[1] or pack.rest or NIL)
    if value.k ~= 'never' then
      local kept = { value, rest = pack.rest }
      for i = 2, #pack do
        kept[i] = pack[i]
      end
      out[#out + 1] = kept
    end
  end
  if #out == 0 then
    self.frame.state.dead = true
    return { { NEVER } }
  end
  return out
end

function special.require(self, node)
  local first = node.arguments[1]
  local name = first and constant(first)
  if not first or type(name) ~= 'string' then return nil end
  local module = self.program:module(name)
  if not module then
    self:report(first, 'unresolved-require', 'cannot find the module `%s`', name)
  end
  return { { module or ANY } }
end

--- A path is relative to the root of the project, which is where a plugin's
--- scripts and specs run.
--- @param self nvelope.check.Flow
--- @param node CallExpr
--- @return nvelope.check.Pack[]?
function special.dofile(self, node)
  local first = node.arguments[1]
  local path = first and constant(first)
  local module = type(path) == 'string' and self.program:script(path)
  return module and { { module } } or nil
end

function special.select(self, node)
  local first = node.arguments[1]
  local index = first and constant(first)
  if index == '#' then return { { T.integer } } end
  if type(index) ~= 'number' or index < 1 then return nil end
  local rest = {}
  for i = 2, #node.arguments do
    rest[#rest + 1] = node.arguments[i]
  end
  local out = {}
  for i, pack in ipairs(self:values(rest)) do
    out[i] = { rest = pack.rest }
    vim.list_extend(out[i], pack, index --[[@as integer]])
  end
  return out
end

--- @param self nvelope.check.Flow
--- @param node CallExpr
--- @param offset integer how many arguments come before those of the function that it calls
--- @return nvelope.check.Pack[]?
local function protected(self, node, offset)
  local target = node.arguments[1]
  if not target then return nil end
  if offset == 2 and node.arguments[2] then
    self:expr(
      node.arguments[2],
      T.new {
        k = 'fn',
        params = { { name = 'err', type = ANY } },
        rets = { { ANY } },
        unstated = true,
      }
    )
  end
  local callee = self:expr(target)
  local before = self.frame.state:copy()
  local fn = T.non_nil(callee)
  local list = {}
  for i = offset + 1, #node.arguments do
    list[#list + 1] = node.arguments[i]
  end
  --- @type CallExpr
  local call = {
    kind = 'OperatorExpr',
    line = node.line,
    column = node.column,
    end_line = node.end_line,
    end_column = node.end_column,
    start = node.start,
    stop = node.stop,
    op_tokens = {},
    left = target,
    arguments = list,
    arguments_separators = {},
  }
  local arguments, rest, certain = self:arguments(call)
  local results = self:invoke(call, fn, arguments, rest, certain, 0)
  self.frame.state.dead = false
  self.frame.state = State.join(before, self.frame.state)
  local out = { { T['false'], T.failure } } --- @type nvelope.check.Pack[]
  for _, pack in ipairs(results) do
    if not (pack[1] and pack[1].k == 'never') then
      local good = { T['true'], rest = pack.rest }
      for i, t in ipairs(pack) do
        good[i + 1] = t
      end
      out[#out + 1] = good
    end
  end
  return out
end
function special.pcall(self, node) return protected(self, node, 1) end
function special.xpcall(self, node) return protected(self, node, 2) end

--- @param meta nvelope.check.Type
--- @return nvelope.check.Type? instance what a table with this metatable is
local function instance_of(meta)
  if meta.k == 'class' then return meta end
  return nil
end

--- What calling a table calls: its `__call` without the first parameter.
--- @param fn nvelope.check.Fn
--- @return nvelope.check.Fn
local function without_self(fn)
  local out = vim.tbl_extend('force', {}, fn) --[[@as nvelope.check.Fn]]
  out.params = vim.list_slice(fn.params, 2)
  out.receiver = fn.params[1]
  if #fn.params == 0 then out.vararg = ANY end
  T.new(out)
  return out
end

function special.setmetatable(self, node)
  local target, meta_node = node.arguments[1], node.arguments[2]
  if not target or not meta_node then return nil end
  local meta = self:expr(meta_node)
  local class = instance_of(meta)
  if class then
    local literal = strip(target)
    if literal.kind == 'TableExpr' and not self.file.docs.casts[literal.stop] then
      self.lenient = #literal.fields == 0
      self:build(literal, class)
      self.lenient = false
    else
      self:expr(target)
    end
    return { { class } }
  end
  local value = self:expr(target)
  local call = meta.k == 'shape' and meta.fields.__call
  if value.k == 'class' and call and call.type.k == 'fn' then
    self.file.called[value.decl] = without_self(call.type)
  end
  if value.k ~= 'shape' or not value.open or meta.k ~= 'shape' then return { { value } } end
  local index = meta.fields.__index
  if index then
    local where = T.force(index.type)
    if where.k == 'fn' then
      value.meta = ANY
    elseif where ~= value then
      value.meta = where
    end
  end
  if call and call.type.k == 'fn' then value.call = without_self(call.type) end
  meta.instance = value
  return { { value } }
end

--- @param self nvelope.check.Flow
--- @param node CallExpr
--- @return nvelope.check.Pack[]?
function special.pairs(self, node)
  local target = node.arguments[1]
  if not target then return nil end
  local t = self:need(target, self:expr(target), 'iterate over')
  reach.record_all(self:read_at(node), t)
  local keys, vals = {}, {}
  for _, member in ipairs(T.members(t)) do
    local k = member.k
    if k == 'map' then
      keys[#keys + 1], vals[#vals + 1] = member.key, member.val
    elseif k == 'array' then
      keys[#keys + 1], vals[#vals + 1] = T.integer, member.item
    elseif k == 'tuple' then
      keys[#keys + 1], vals[#vals + 1] = T.integer, relate.member(member, T.integer) or ANY
    elseif k == 'shape' or k == 'class' or k == 'intersection' then
      local index = relate.index_of(member)
      local fields = relate.fields(member)
      for name, field in pairs(fields or EMPTY) do
        keys[#keys + 1], vals[#vals + 1] = T.literal(name), field.type
      end
      for _, entry in ipairs(index) do
        keys[#keys + 1], vals[#vals + 1] = entry.key, entry.val
      end
      if k == 'class' then
        keys[#keys + 1], vals[#vals + 1] = T.string, ANY
      end
    else
      if k ~= 'any' and k ~= 'table' and k ~= 'never' and k ~= 'namespace' and k ~= 'var' then
        self:report(
          target,
          'param-type-mismatch',
          'expected `table` but found `%s`',
          T.show(member)
        )
      end
      keys[#keys + 1], vals[#vals + 1] = ANY, ANY
    end
  end
  local key = #keys > 0 and T.union(keys) or ANY
  local val = #vals > 0 and T.non_nil(T.union(vals)) or ANY
  return {
    {
      T.new {
        k = 'fn',
        params = {},
        vararg = ANY,
        rets = { { key, val } },
        facts = { operation = 'next' },
        is_library = true,
      },
    },
  }
end

--- The items of a list that is written in place, such as `{ 'a', 'b' }`. No
--- other code can reach the list, so `'a'` stays `'a'` and is not a `string`.
--- @param node Expression
--- @return nvelope.check.Type? list nil when the values do not each give one item
function Flow:list_in_place(node)
  node = strip(node)
  if node.kind ~= 'TableExpr' or #node.fields == 0 then return nil end
  for _, field in ipairs(node.fields) do
    if field.style ~= 'positional' then return nil end
  end
  local last = strip(assert(node.fields[#node.fields]).value)
  if last.kind == 'VarargExpr' or last.kind == 'OperatorExpr' and last.arguments then return nil end
  local items = {} --- @type nvelope.check.Type[]
  for i, field in ipairs(node.fields) do
    items[i] = self:field_value(node, field)
  end
  return T.array(T.union(items))
end

function special.ipairs(self, node)
  local target = node.arguments[1]
  if not target then return nil end
  local t = self:need(target, self:list_in_place(target) or self:expr(target), 'iterate over')
  local item
  if t.k ~= 'any' and t.k ~= 'never' then
    -- In `ipairs(names or EMPTY)`, the empty table adds no item.
    local filled = T.filter(
      t,
      function(member)
        return member.k ~= 'shape' or next(member.fields) ~= nil or #member.index > 0
      end
    )
    item = relate.member(filled.k == 'never' and t or filled, T.integer)
    if not item and not (t.k == 'shape' and t.open) then
      self:report(target, 'param-type-mismatch', 'expected a list but found `%s`', T.show(t))
    end
  end
  item = item and T.non_nil(item) or ANY
  return {
    {
      T.new {
        k = 'fn',
        params = {},
        vararg = ANY,
        rets = { { T.integer, item } },
        is_library = true,
      },
    },
  }
end

--------------------------------------------------------------------------------
-- Assignments
--------------------------------------------------------------------------------

--- Makes a variable known, with the type it starts with.
--- @param binding Binding
--- @param t nvelope.check.Type
--- @param record boolean
function Flow:declare(binding, t, record)
  local info = self:info(binding)
  self.frame.names[binding.name] = binding
  self.frame.visible[binding] = info
  local place = Place.variable(info.id)
  self.frame.state:forget(place, true)
  self:know(place, t)
  if binding.declaration then self:see(binding.declaration, info.declared or t) end
  if record then self:record(binding, t) end
end

--- Whether `node` reads from a variable that is `any`. The report about that
--- variable also covers what comes out of it.
--- @param node Expression
--- @return boolean
function Flow:comes_from_any(node)
  node = strip(node)
  if node.kind == 'NameExpr' then
    local binding = self:binding(node)
    if not binding then return false end
    local known = self.frame.state.facts[self:root(binding)] or self:binding_type(binding)
    return known.k == 'any'
  end
  if node.kind ~= 'OperatorExpr' then return false end
  if node.left and self:comes_from_any(node.left) then return true end
  if node.right and not nodes.is_index(node) and self:comes_from_any(node.right) then
    return true
  end
  for _, argument in ipairs(node.arguments or EMPTY) do
    if self:comes_from_any(argument) then return true end
  end
  return false
end

--- Whether a finding is about `node`, or a cast in the source gives its type.
--- @param node Node
--- @return boolean
function Flow:is_reported(node)
  if self.file.docs.casts[node.stop] then return true end
  for _, start in ipairs(self.file.reported) do
    if start >= node.start and start <= node.stop then return true end
  end
  return false
end

--- Reports a variable that is `any` although no annotation says so.
--- @param binding Binding
--- @param t nvelope.check.Type
--- @param name NameExpr where the variable gets the value
--- @param value? Expression
function Flow:check_implicit(binding, t, name, value)
  if t.k ~= 'any' or self.quiet > 0 or #binding.reads == 0 then return end
  if self:info(binding).declared then return end
  if value and (self:comes_from_any(value) or self:is_reported(value)) then return end
  self:report(name, 'implicit-any', IMPLICIT_ANY, binding.name)
end

--- Whether a type is `any`, or a list, a map, or a union that holds `any`.
--- @param t nvelope.check.Type
--- @return boolean
local function holds_any(t)
  if t.k == 'any' then return true end
  for _, inner in pairs { t.item, t.key, t.val } do
    if holds_any(inner) then return true end
  end
  for _, list in pairs { t.items, t.args, t.members } do
    if vim.iter(list):any(holds_any) then return true end
  end
  return false
end

--- What a place with a declared type holds after an assignment.
--- @param got nvelope.check.Type
--- @param declared nvelope.check.Type
--- @return nvelope.check.Type
local function assigned(got, declared)
  if got.k == 'any' or got.k == 'unknown' then return declared end
  local is_known = got.k ~= 'table' and got.k ~= 'shape' and not holds_any(got)
  if is_known and relate.is_sub(got, declared) then
    local open = T.filter(declared, function(member) return not member.writable end)
    return relate.is_sub(got, open) and got or T.readonly(got)
  end
  return T.has_nil(got) and declared or T.non_nil(declared)
end

--- Whether a comment gives the type of a field, so that an assignment must fit
--- that type instead of adding to it.
--- @param shape nvelope.check.Shape
--- @param key nvelope.check.Key|nvelope.check.Type
--- @return boolean
local function states(shape, key)
  local field = type(key) ~= 'table' and shape.fields[key]
  return field and field.stated or false
end

--- @param node Expression
--- @return nvelope.check.Type?
function Flow:wanted(node)
  node = strip(node)
  if node.kind == 'NameExpr' then
    local binding = self:binding(node)
    return binding and self:info(binding).declared or nil
  end
  if node.kind ~= 'OperatorExpr' or not nodes.is_index(node) then return nil end
  local base = T.non_nil(self:look(node.left))
  if base.k == 'any' or base.k == 'never' or base.k == 'unknown' then return nil end
  local key = self:key_of(node)
  if base.k == 'shape' and base.open and not states(base, key) then return nil end
  local found, indexed = relate.member(base, type(key) == 'table' and T.non_nil(key) or key)
  return found and indexed and T.optional(found) or found
end

--- @param node Expression
--- @param got nvelope.check.Type
--- @param value Node?
--- @param stated? boolean whether a comment gives the type `got`
function Flow:assign(node, got, value, stated)
  node = strip(node)
  self:see(node, got)
  if node.kind == 'NameExpr' then
    local binding = self:binding(node)
    if not binding then return end
    local info = self:info(binding)
    local place = Place.variable(info.id)
    local declared = info.declared
    if declared then
      self:fit(value or node, got, declared, 'assign-type-mismatch')
      got = assigned(got, declared)
    elseif self.trial and self.trial.outside[binding] then
      self:note_kept(info.recorded, got)
    end
    self:check_implicit(binding, got, node, value --[[@as Expression?]])
    self.frame.state:forget(place, true)
    self:know(place, got)
    self:record(binding, got)
    for _, loop in ipairs(self.frame.loops) do
      local given = assert(self.file.runs.loop_writes[loop])
      given[binding] = given[binding] and T.union { given[binding], got } or got
    end
    return
  end
  if node.kind ~= 'OperatorExpr' or not nodes.is_index(node) then return end
  self:assign_field(node, got, value, stated)
end

--- @param node IndexExpr
--- @param got nvelope.check.Type
--- @param value Node?
--- @param stated? boolean whether a comment gives the type `got`
function Flow:assign_field(node, got, value, stated)
  local base = self:need(node.left, self:expr(node.left), 'index')
  self:see(node.left, base)
  local key = self:key_of(node)
  if type(key) == 'table' then key = self:need(node.right, self:expr(node.right), 'index with') end
  local place = self:place(node)
  local name = type(key) == 'string' and key or nil
  if name and self.file.is_vendorable and base.k == 'namespace' and base.path == '_G' then
    self:report(
      node,
      'shared-name',
      'every copy of this module writes this global; give each copy its own name'
    )
  end
  local now = got
  if base.k == 'class' or base.k == 'shape' then self.file.followed[node] = true end
  if T.is_readonly(base) then
    self:report(node, 'readonly', 'cannot write to this `%s`', T.show(base))
    return
  end
  if base.k == 'shape' and base.open and not states(base, key) then
    if type(key) == 'table' then
      self:add_entry(base, key, got)
    elseif type(key) == 'number' then
      self:add_entry(base, T.integer, got)
    else
      local certain = base.made_in == self.frame and base.made_at == self.frame.depth
      self:add_field(base, key, got, certain, stated, node.right)
    end
  elseif base.k ~= 'any' and base.k ~= 'never' and base.k ~= 'table' then
    now = self:assign_declared(node, base, key, got, value, stated)
  end
  local written = name or Place.ITEM
  self:give(node.left, written, {
    key = type(key) == 'table' and key or type(key) == 'number' and T.integer or T.literal(key),
    val = got,
  })
  local fields = self.frame.effects.fields
  fields[written] = fields[written] and T.union { fields[written], now } or now
  local state = self.frame.state
  if place then state:forget(place, true) end
  -- Another path may reach the same table, so a fact about a field with this
  -- name holds only when the new value agrees with it.
  state:forget_fields(
    { [written] = now } --[[@as table<nvelope.check.Step, nvelope.check.Type>]],
    relate.is_sub
  )
  if place and (now.k ~= 'any' or value) then self:know(place, now) end
  local appends = type(key) == 'table' and strip(node.right).kind == 'OperatorExpr'
  local list = appends and self:place(node.left)
  if list then self:know(Place.last(list), now) end
end

--- @param node IndexExpr
--- @param base nvelope.check.Type
--- @param key nvelope.check.Key|nvelope.check.Type
--- @param got nvelope.check.Type
--- @param value Node?
--- @param stated? boolean whether a comment gives the type `got`
--- @return nvelope.check.Type
function Flow:assign_declared(node, base, key, got, value, stated)
  local own = strip(node.left)
  local binding = own.kind == 'NameExpr' and self:binding(own)
  -- A cast may have made the variable more than the class, such as callable.
  local class = binding and self:info(binding).class
  if class and base.k ~= 'any' and type(key) ~= 'table' then
    local declared = class.decl.declared[key]
    self:provide(class.decl, key)
    if not declared and self.trial then
      local known = class.decl.member(key)
      self:note_kept(known and known.type, got)
      return got
    end
    if not declared then
      self:add_member(class.decl, key, got, stated, node.right)
      return got
    end
  end
  local declared, indexed = relate.member(base, key)
  if not declared then
    if base.k == 'namespace' or base.k == 'var' then return got end
    self:report(node, 'inject-field', '`%s` has no field `%s`', T.show(base), self:key_text(key))
    return got
  end
  if got.k == 'nil' and (base.k == 'array' or base.k == 'tuple') and indexed then
    local last = strip(node.right)
    local at_end = last.kind == 'OperatorExpr' and last.op == '#'
    if not at_end then
      self:report(
        node,
        'assign-type-mismatch',
        'a nil inside a list ends it early; use table.remove'
      )
    end
    return NIL
  end
  local allowed = indexed and T.optional(declared) or declared
  self:fit(value or node, got, allowed, 'assign-type-mismatch')
  return assigned(got, allowed)
end

--------------------------------------------------------------------------------
-- Statements
--------------------------------------------------------------------------------

--- @param block Block
function Flow:block(block)
  local names = self.frame.names
  self.frame.names = setmetatable({}, { __index = names })
  local has_ended = false
  for _, statement in ipairs(block.body) do
    -- Neovim's stubs start with an error(), so that nobody requires them.
    if self.frame.state.dead and not self.file.own and #self.frame.found == 0 then
      self.frame.state.dead = false
    end
    if self.frame.state.dead then
      -- Someone may still write the rest of a file that does not parse, such as a
      -- line below a `return`.
      if #self.file.errors == 0 then break end
      self.frame.state.dead, has_ended = false, true
    end
    self:apply_casts(statement)
    local run = statements[statement.kind] --[[@as nvelope.check.Run?]]
    if run then run(self, statement) end
  end
  if has_ended then self.frame.state.dead = true end
  self.frame.names = names
end

--- @param cast nvelope.types.DocCast
--- @param t nvelope.check.Type
function Flow:report_cast(cast, t)
  local node = docs.position(self.file.docs, cast.start)
  local finding =
    self:report(node, 'redundant-cast', '`%s` already has the type `%s`', cast.name, T.show(t))
  if not finding then return end
  finding.fix = { docs.without_comment(self.file.src, cast.comment) }
end

--- @param statement Statement
function Flow:apply_casts(statement)
  -- In `if done then return x end`, the `return` is on the line of the `if`,
  -- which has applied the casts above it.
  local before = self.file.src:sub(statement.start - statement.column + 1, statement.start - 1)
  if before:find '%S' then return end
  local doc = self.program:doc_at(self.file, statement.line)
  for _, cast in ipairs(doc and doc.casts or EMPTY) do
    local names = vim.split(cast.name, '.', { plain = true })
    local binding = self.frame.names[assert(names[1])]
    if binding then
      local place = self:root(binding)
      for i = 2, #names do
        place = Place.field(place, assert(names[i]))
      end
      local current = self.frame.state.facts[place]
        or #names == 1 and self:binding_type(binding)
        or ANY
      local result = current
      for _, step in ipairs(cast.steps) do
        local t = step.type and self.program:resolve(step.type, self.frame.vars) or NIL
        if step.sign == '+' then
          result = T.union { result, t }
        elseif step.sign == '-' then
          result = T.filter(result, function(member) return not relate.is_sub(member, t) end)
        else
          result = t
        end
      end
      if result == current then self:report_cast(cast, current) end
      self:know(place, result)
    end
  end
end

--- The annotations about a statement, above it or after it on its last line.
--- @param statement Statement
--- @return nvelope.types.Doc?
function Flow:doc_for(statement)
  local doc = self.program:doc_at(self.file, statement.line)
  if doc and (#doc.types > 0 or #doc.classes > 0 or doc.has_signature or doc.enum) then
    return doc
  end
  local trailing = self.file.docs.trailing[statement.end_line]
  if trailing and trailing.start > statement.stop then
    local read = docs.parse(trailing)
    if #read.types > 0 then return read end
  end
  return doc
end

--- @param doc nvelope.types.Doc?
--- @param statement Statement
--- @return nvelope.check.Class?
function Flow:class_for(doc, statement)
  local class = doc and doc.classes[#doc.classes]
  local values = (statement.kind == 'LocalStmt' or statement.kind == 'AssignStmt')
    and statement.values
  local value = values and values[1]
  -- A class comment above a `require` is about the file, not the variable.
  if not class or value and self:call_to(value, 'require') then return nil end
  local decl = self.program:declarations(class.name).class
  return decl and T.class(decl, decl.params) or nil
end

--- Records that the code of the current file assigns a field of a class.
--- @param decl nvelope.check.ClassDecl
--- @param name nvelope.check.Key
function Flow:provide(decl, name)
  local provided = self.file.provided[decl] or {}
  self.file.provided[decl] = provided
  provided[name] = true
end

--- Adds a field that no comment declares.
--- @param decl nvelope.check.ClassDecl
--- @param name nvelope.check.Key
--- @param t nvelope.check.Type
--- @param stated? boolean whether a comment gives the type
--- @param at Node? the name in the code that adds it
function Flow:add_member(decl, name, t, stated, at)
  local members = self.file.members[decl] or {}
  self.file.members[decl] = members
  members[name] = {
    type = not stated and t.k == 'literal' and T.widen(t) or t,
    from = at and self:origin(at),
  }
end

--- @param class nvelope.check.Class
--- @param value Expression?
function Flow:define_class(class, value)
  if not value then return end
  value = strip(value)
  local arguments = self:call_to(value, 'setmetatable')
  local target = arguments and arguments[1]
  if arguments and target then
    if arguments[2] then self:expr(arguments[2]) end
    value = strip(target)
  end
  if value.kind ~= 'TableExpr' then
    self:expr(value)
    return
  end
  self:see(value, class)
  for _, field in ipairs(value.fields) do
    local name = self:field_name(field)
    local wanted = name ~= nil and class.decl.declared[name] and relate.member(class, name) or nil
    local t, stated = self:field_value(value, field, wanted)
    if field.style == 'named' then self:see(field.key, t) end
    if name ~= nil then self:provide(class.decl, name) end
    if wanted then
      self:fit(field.value, t, wanted, 'assign-type-mismatch')
    elseif name ~= nil then
      self:add_member(class.decl, name, t, stated, field.key)
    end
  end
end

function statements.LocalStmt(self, node)
  local doc = self:doc_for(node)
  local class = self:class_for(doc, node)
  if class and doc and #doc.types == 0 then
    local binding = self:declared(assert(node.names[1]))
    self:define_class_early(binding, class)
    self:define_class(class, node.values[1])
    self:declare(binding, class, true)
    return
  end
  local declared = {}
  for i, read in ipairs(doc and doc.types or EMPTY) do
    declared[i] = self.program:resolve(read, self.frame.vars)
  end
  local single = #node.values == 1 and node.values[1]
  local packs
  if single and single.kind == 'FunctionExpr' and doc and doc.has_signature then
    packs = { { self:closure(single, single.body, doc) } }
  else
    packs = self:values(node.values, function(i) return declared[i] end)
  end
  local places = {}
  for i, name in ipairs(node.names) do
    local binding = self:binding(name)
    local t = T.at(packs, i)
    if #node.values == 0 then t = NIL end
    if binding then
      local wanted = declared[i]
      if wanted then
        self:info(binding).declared = wanted
        -- A variable without a value is one that later code fills in.
        if #node.values > 0 then
          self:fit(
            assert(node.values[math.min(i, #node.values)]),
            t,
            wanted,
            'assign-type-mismatch'
          )
          t = assigned(t, wanted)
        elseif not T.has_nil(wanted) then
          t = wanted
        end
      end
      -- After `ok` in `local ok, value = pcall(fn)` is tested, `value` has the
      -- type that belongs to that result, so one known type is enough.
      local is_known = vim.iter(packs):any(function(pack) return T.at({ pack }, i).k ~= 'any' end)
      if not is_known then
        self:check_implicit(binding, t, name, node.values[math.min(i, #node.values)])
      end
      local value = node.values[i]
      self:info(binding).is_global = #binding.writes == 0 and value ~= nil and self:is_global(value)
      self:declare(binding, t, true)
      places[i] = self:root(binding)
      if single and i == 1 then self:follow_coroutine(binding, single, t) end
    end
  end
  self:remember(node, packs, places)
end

--- @param binding Binding
--- @param class nvelope.check.Class
function Flow:define_class_early(binding, class)
  local info = self:info(binding)
  info.class, info.declared = class, class
end

--- Keeps what the new variables say about each other and about other places.
--- @param node LocalStmt
--- @param packs nvelope.check.Pack[]
--- @param places nvelope.check.Place[]
function Flow:remember(node, packs, places)
  local state = self.frame.state
  if #packs > 1 and #node.names > 1 then
    if #node.values > 1 then return end
    self:link(places, packs)
  end
  local place = places[1]
  local only = #node.values == 1 and node.values[1]
  if #node.names ~= 1 or not only or not place then return end
  local value = strip(only)
  if value.kind ~= 'OperatorExpr' then return end
  local list = value.op == '#' and self:place(value.right)
  local last = list and state.facts[Place.last(list)]
  if last then self:know(Place.item(list, place), last) end
  local typed = self:call_to(value, 'type')
  if value.arguments and not typed then return end
  local uses = {}
  self:places_in(value, uses)
  if #uses > 0 then state.conds[place] = { node = value, uses = uses } end
end

--- @param node Expression
--- @param out nvelope.check.Place[]
function Flow:places_in(node, out)
  node = strip(node)
  local place = self:place(node)
  if place then
    out[#out + 1] = place
    return
  end
  if node.kind ~= 'OperatorExpr' then return end
  if node.left then self:places_in(node.left, out) end
  if node.right and node.right.kind then self:places_in(node.right, out) end
  for _, argument in ipairs(node.arguments or EMPTY) do
    self:places_in(argument, out)
  end
end

function statements.LocalFunctionStmt(self, node)
  local doc = self.program:doc_at(self.file, node.line)
  local binding = self:declared(node.name)
  self:declare(binding, ANY, false)
  local fn = self:closure(node, node.body, doc)
  -- The body can call the function itself.
  local place = self:root(binding)
  assert(fn.env).facts[place] = fn
  if #binding.writes == 0 then fn.name_of = binding end
  self:know(place, fn)
  self:see(node.name, fn)
  if #binding.writes == 0 then
    self:info(binding).recorded = fn
  else
    self:record(binding, fn)
  end
end

--- The type that a comment, not an assignment, gives a field of `base`.
--- @param base nvelope.check.Type
--- @param name string
--- @return nvelope.check.Type?
function Flow:declared_field(base, name)
  local declared = base.k == 'map' or base.k == 'class' and base.decl.declared[name]
  return declared and relate.member(base, name) or nil
end

function statements.FunctionStmt(self, node)
  local doc = self.program:doc_at(self.file, node.line)
  local target = node.target
  local self_type, vars, class_params, want
  if target.kind == 'NameExpr' then
    want = self:wanted(target)
  else
    local base = self:look(target.left)
    if node.is_method then
      self_type = base.k == 'shape' and base.instance or base
    else
      want = self:declared_field(base, target.right.name.text)
    end
    local class = base.k == 'class' and base.decl
    if class then vars = setmetatable({}, { __index = class.vars }) end
    if class and not node.is_method then class_params = class.params end
    if vars and self.frame.vars then
      for name, var in pairs(self.frame.vars) do
        vars[name] = vars[name] or var
      end
    end
  end
  local fn = self:closure(node, node.body, doc, want, self_type, vars, class_params)
  self:assign(target, fn, node, doc and doc.has_signature)
end

--- Runs `read`, which evaluates what the statement assigns. A function in it
--- runs after the assignment, as in `id = on_event(function() stop(id) end)`.
--- @param targets Expression[]
--- @param read fun(): nvelope.check.Pack[]
--- @return nvelope.check.Pack[]
function Flow:while_assigning(targets, read)
  local before = self.assigning
  self.assigning = setmetatable({}, { __index = before })
  for _, target in ipairs(targets) do
    local binding = target.kind == 'NameExpr' and self:binding(target)
    if binding then self.assigning[binding] = true end
  end
  local packs = read()
  self.assigning = before
  return packs
end

function statements.AssignStmt(self, node)
  local doc = self:doc_for(node)
  local class = self:class_for(doc, node)
  local single = #node.values == 1 and node.values[1]
  local packs
  if class then
    self:define_class(class, single or nil)
    packs = { { class } }
  elseif single and single.kind == 'FunctionExpr' and doc and doc.has_signature then
    local target = strip(assert(node.targets[1]))
    local base = target.kind == 'OperatorExpr' and target.left and self:look(target.left)
    packs = {
      {
        self:closure(
          single,
          single.body,
          doc,
          nil,
          nil,
          base and base.k == 'class' and base.decl.vars or nil
        ),
      },
    }
  else
    local types = doc and doc.types or EMPTY
    packs = self:while_assigning(node.targets, function()
      return self:values(node.values, function(i)
        if types[i] then return self.program:resolve(types[i], self.frame.vars) end
        return node.targets[i] and self:wanted(node.targets[i]) or nil
      end)
    end)
    for i, read in ipairs(types) do
      local t = self.program:resolve(read, self.frame.vars)
      self:fit(node.values[i] or node, T.at(packs, i), t, 'assign-type-mismatch')
      for _, pack in ipairs(packs) do
        pack[i] = t
      end
    end
  end
  for i, target in ipairs(node.targets) do
    local stated = doc and (doc.types[i] ~= nil or doc.has_signature)
    self:assign(target, T.at(packs, i), node.values[math.min(i, #node.values)], stated)
  end
end

function statements.CompoundAssignStmt(self, node)
  --- @type BinaryExpr
  local as_binary = {
    kind = 'OperatorExpr',
    op = node.op,
    op_tokens = {},
    left = node.target,
    right = node.value,
    start = node.start,
    stop = 0,
    line = node.line,
    column = node.column,
    end_line = node.end_line,
    end_column = node.end_column,
  }
  self:assign(node.target, self:expr(as_binary), node.value)
end

function statements.CallStmt(self, node) self:call(node.expression) end
function statements.DoStmt(self, node) self:block(node.body) end

function statements.IfStmt(self, node)
  local done = State.new()
  done.dead = true
  local frame = self.frame
  frame.depth = frame.depth + 1
  for _, clause in ipairs(node.clauses) do
    self:expr(clause.condition)
    local before = frame.state:copy()
    self:narrow(clause.condition, true)
    self:block(clause.body)
    done = State.join(done, frame.state)
    frame.state = before
    self:narrow(clause.condition, false)
  end
  if node.else_body then self:block(node.else_body) end
  frame.depth = frame.depth - 1
  frame.state = State.join(done, frame.state)
end

--- Runs a loop's body. What the body assigns is forgotten first, because a
--- later pass starts with it.
--- @param node WhileStmt|RepeatStmt|NumericForStmt|GenericForStmt
--- @param enter fun() what holds at the start of each pass
--- @param leave? fun() what holds when the loop ends by itself
function Flow:loop(node, enter, leave)
  local frame = self.frame
  local runs = self.file.runs
  local writes = runs.loop_writes[node]
  runs.loop_writes[node] = writes or {}
  for _, binding in ipairs(assert(self.file.writes_in[node])) do
    local info = frame.visible[binding]
    if info then
      local place = Place.variable(info.id)
      local now = frame.state.facts[place] or self:binding_type(binding)
      -- The first pass saw everything that the body assigns, except from a
      -- nested function.
      local later = not info.closure_writes and writes and writes[binding]
        or self:binding_type(binding)
      frame.state:forget(place, true)
      self:know(place, T.union { now, later })
    end
  end
  local before = frame.state:copy()
  local effects, calls_before = frame.effects, #frame.calls.list
  frame.effects = { fields = {}, calls = {}, unknown = false }
  local known = runs.loop_effects[node]
  if known then
    before:forget_fields(not known.unknown and known.fields or nil, relate.is_sub)
    if known.shrinks then before:forget_items() end
    frame.state = before:copy()
  end
  local breaks = frame.breaks
  frame.breaks = {}
  frame.depth = frame.depth + 1
  table.insert(frame.loops, node)
  enter()
  self:block(node.body)
  local ended = frame.state
  frame.state = before
  if node.kind == 'RepeatStmt' then
    frame.state = ended
    if not ended.dead then self:expr(node.condition) end
  end
  table.remove(frame.loops)
  frame.depth = frame.depth - 1
  if leave then leave() end
  for _, state in ipairs(frame.breaks) do
    frame.state = State.join(frame.state, state)
  end
  frame.breaks = breaks
  self:keep_effects(node, effects, calls_before)
end

--- @param node WhileStmt|RepeatStmt|NumericForStmt|GenericForStmt
--- @param outer nvelope.check.Effects
--- @param calls_before integer how many calls the body made before the loop
function Flow:keep_effects(node, outer, calls_before)
  local inner = self.frame.effects
  --- @type nvelope.check.Effects
  local total = { fields = {}, calls = {}, unknown = inner.unknown, shrinks = inner.shrinks }
  for name, t in pairs(inner.fields) do
    total.fields[name] = t
    outer.fields[name] = outer.fields[name] and T.union { outer.fields[name], t } or t
  end
  for callee in pairs(inner.calls) do
    outer.calls[callee] = true
    self:effects_of(callee, {}, total)
  end
  total.unknown = total.unknown or self:any_suspends(self.frame.calls.list, calls_before)
  outer.unknown = outer.unknown or inner.unknown
  outer.shrinks = outer.shrinks or inner.shrinks
  self.frame.effects = outer
  self.file.runs.loop_effects[node] = total
end

function statements.WhileStmt(self, node)
  self:loop(node, function()
    self:expr(node.condition)
    self:narrow(node.condition, true)
  end, function()
    self:quietly(function() self:expr(node.condition) end)
    self:narrow(node.condition, false)
  end)
end

function statements.RepeatStmt(self, node)
  self:loop(node, function() end, function() self:narrow(node.condition, true) end)
end

function statements.NumericForStmt(self, node)
  for _, part in ipairs { node.from, node.to, node.step } do
    self:operand(part, self:expr(part), T.number, 'count with')
  end
  self:loop(node, function()
    local binding = self:declared(node.name)
    local from = self:look(node.from)
    local step_type = node.step and self:look(node.step)
    local whole = relate.is_sub(from, T.integer)
      and (not step_type or relate.is_sub(step_type, T.integer))
    self:declare(binding, whole and T.integer or T.number, true)
    self:in_bounds(node, binding)
  end)
end

--- Whether `node` is 1 or more for certain, as in `1` and `#list + 1`.
--- @param node Expression
--- @return boolean
local function is_index(node)
  local value = constant(node)
  if type(value) == 'number' then return value >= 1 end
  if node.kind ~= 'OperatorExpr' or node.op ~= '+' then return false end
  local length = strip(node.left)
  return length.kind == 'OperatorExpr' and length.op == '#' and is_index(strip(node.right))
end

--- `for i = 1, #list` and `for i = #list, 1, -1` only make indexes of `list`.
--- @param node NumericForStmt
--- @param binding Binding
function Flow:in_bounds(node, binding)
  for _, pair in ipairs { { node.from, node.to }, { node.to, node.from } } do
    local low, high = strip(pair[1]), strip(pair[2])
    while high.kind == 'OperatorExpr' and high.op == '-' and high.left do
      local less = constant(high.right)
      if type(less) ~= 'number' or less < 0 then break end
      high = strip(high.left)
    end
    high = self:meaning(high)
    if is_index(low) and high.kind == 'OperatorExpr' and high.op == '#' and high.right then
      local list = self:place(high.right)
      local item = relate.member(T.non_nil(self:look(high.right)), T.integer)
      if list and item then self:know(Place.item(list, self:root(binding)), T.non_nil(item)) end
    end
  end
end

function statements.GenericForStmt(self, node)
  local packs = self:values(node.values)
  local iterator = T.at(packs, 1)
  local iterated, first_name = assert(node.values[1]), assert(node.names[1])
  if iterator.k ~= 'any' then iterator = self:need(iterated, iterator, 'iterate with') end
  local rets = {}
  local runs_code = {} --- @type nvelope.check.Fn[]
  for _, member in ipairs(T.members(iterator)) do
    local fn = relate.call_of(member)
    if fn then
      if fn.coroutine or self:suspends(fn) then runs_code[#runs_code + 1] = fn end
      local given = self:returns(fn)
      -- The loop calls it with its state, which is nil here, and the last value.
      if fn.coroutine then self:send(fn.coroutine, { NIL, T.at(given, 1) }) end
      -- A first value of nil ends the loop, so the body never sees those values.
      local goes_on = vim.tbl_filter(
        function(pack) return (pack[1] or pack.rest or NIL) ~= NIL end,
        given
      )
      vim.list_extend(rets, #goes_on > 0 and goes_on or given)
    else
      if member.k ~= 'any' and member.k ~= 'function' and member.k ~= 'never' then
        self:report(
          iterated,
          'call-non-callable',
          'cannot iterate with a value of type `%s`',
          T.show(member)
        )
      end
      rets[#rets + 1] = { rest = ANY }
    end
  end
  self:loop(node, function()
    for _, fn in ipairs(runs_code) do
      self:after_call(fn, {})
    end
    for i, name in ipairs(node.names) do
      local t = T.at(rets, i)
      if i == 1 then t = T.non_nil(t) end
      local binding = self:declared(name)
      self:check_implicit(binding, t, name, iterated)
      self:declare(binding, t, true)
    end
    -- In `for key in pairs(map)`, `map[key]` is the second value.
    local target = self:call_to(iterated, 'ipairs') or self:call_to(iterated, 'pairs')
    local map = target and target[1] and self:place(target[1])
    local key = self:root(self:declared(first_name))
    if map then self:know(Place.item(map, key), T.at(rets, 2)) end
  end)
end

function statements.ReturnStmt(self, node)
  local want = self.frame.want
  local packs = self:values(node.values, function(i) return want and T.at(want, i) or nil end)
  local frame = self.frame
  if want and #want > 0 then self:check_return(node, packs, want) end
  vim.list_extend(frame.found, packs)
  frame.state.dead = true
end

--- @param node ReturnStmt
--- @param packs nvelope.check.Pack[]
--- @param want nvelope.check.Pack[]
function Flow:check_return(node, packs, want)
  for _, pack in ipairs(packs) do
    local fits, bad = nil, 1 --- @type nvelope.check.Pack?, integer
    for _, option in ipairs(want) do
      local ok = true
      for i, t in ipairs(option) do
        local got = pack[i] or pack.rest or NIL
        if ok and not relate.is_sub(got, t) then
          ok, bad = false, i
        end
      end
      if ok then fits = fits or option end
    end
    for i, t in ipairs(fits or EMPTY) do
      local value = node.values[math.min(i, #node.values)] or node
      self:fit(value, pack[i] or pack.rest or NIL, t, 'return-type-mismatch')
    end
    if not fits then
      local at = node.values[math.min(bad, #node.values)] or node
      local wanted = T.at(want, bad)
      self:fit(at, pack[bad] or pack.rest or NIL, wanted, 'return-type-mismatch')
      return
    end
  end
end

function statements.BreakStmt(self)
  local frame = self.frame
  table.insert(frame.breaks, frame.state:copy())
  frame.state.dead = true
end

function statements.ContinueStmt(self) self.frame.state.dead = true end
function statements.GotoStmt(self) self.frame.state.dead = true end

--------------------------------------------------------------------------------
-- Sources
--------------------------------------------------------------------------------

--- @param file nvelope.check.File
--- @param quiet boolean
--- @param bodies boolean whether to check the functions too
function Flow:run_file(file, quiet, bodies)
  local outer_file, outer_frame = self.file, self.frame
  if not file.state then file.state = 'running' end
  self.file = file
  self.frame = {
    file = file,
    state = State.new(),
    names = {},
    visible = {},
    found = {},
    vararg = ANY,
    effects = { fields = {}, calls = {}, unknown = false },
    calls = { list = {}, params = {}, yields = {} },
    handoffs = {},
    pending = {},
    depth = 0,
    breaks = {},
    loops = {},
    params = {},
    given = {},
  }
  if quiet then self.quiet = self.quiet + 1 end
  local recording = self.recording
  self.recording = bodies
  self:block(file.chunk.body)
  local found = self.frame.found
  if #found > 0 then file.exports = { T.at(found, 1) } end
  file.state = 'ready'
  if bodies then self:drain(quiet) end
  self.recording = recording
  if quiet then self.quiet = self.quiet - 1 end
  self.file, self.frame = outer_file, outer_frame
end

--- Runs `fn` as if nothing else were running, because what a file gives others may
--- not depend on which of them asks first.
--- @param fn fun()
function Flow:alone(fn)
  local file, frame, trial = self.file, self.frame, self.trial
  local recording, lenient = self.recording, self.lenient
  local quiet, nesting, assigning = self.quiet, self.nesting, self.assigning
  self.trial, self.recording, self.lenient = nil, nil, nil
  self.quiet, self.nesting, self.assigning = 0, 0, {}
  fn()
  self.file, self.frame, self.trial = file, frame, trial
  self.recording, self.lenient = recording, lenient
  self.quiet, self.nesting, self.assigning = quiet, nesting, assigning
end

--- Finds out what a source gives others: what it returns, and the fields that it
--- adds to classes.
--- @param file nvelope.check.File
function Flow:learn(file)
  if file.state then return end
  self.program.signals:within(file.signal, function()
    self:alone(function() self:run_file(file, true, file.own) end)
  end)
end

--- Finds what to report in a file of the project.
--- @param file nvelope.check.File
function Flow:check_file(file)
  self:learn(file)
  if file.is_checked then return end
  file.is_checked = true
  -- What the first run read may have had less exact types.
  file.reads = {}
  self.program.signals:within(file.signal, function()
    self:alone(function() self:run_file(file, false, true) end)
  end)
end

--- Makes this the check that questions about types go to.
function Flow:attach()
  local program = self.program
  relate.hooks.namespace = function(path, key)
    -- A field of `_G` is the global itself.
    local global = type(key) == 'string'
      and program:global(path == '_G' and key or path .. '.' .. key)
    if global then return global end
    -- A class with the same name says the rest, such as the index of `vim.bo[0]`.
    local class = program:declared(path, {})
    local found, indexed = nil, nil
    if class then
      found, indexed = relate.member(class, key)
    end
    if found and found == class then return T.namespace(path) end
    return found, indexed
  end
  relate.hooks.added = function(shape) return self.file and self.file.added[shape] end
  relate.hooks.origins = function(path) return program:origins(path) end
  relate.hooks.type_origins = function(name, field) return program:type_origins(name, field) end
  relate.hooks.names = function(path, out)
    for _, child in ipairs(program:listed('children', path)) do
      out[child:sub(#path + 2)] = true
    end
    local class = program:declared(path, {})
    if class and T.force(class).k ~= 'namespace' then relate.names(class, out) end
  end
  relate.hooks.rets = function(fn) return self:returns(fn) end
  program.learn = function(file) self:learn(file) end
  program.static = function(node)
    local value = constant(node)
    if value ~= nil then return T.literal(value) end
    return ANY
  end
end

--- @param program nvelope.check.Program
--- @return nvelope.check.Flow
function Flow.new(program)
  local self = setmetatable({
    program = program,
    quiet = 0,
    nesting = 0,
    assigning = {},
  } --[[@as nvelope.check.Flow]], Flow)
  program.flow = self
  self:attach()
  return self
end

--- Checks one source of the project that is not checked yet. A caller that also has
--- other work can do it between two of these calls.
--- @param program nvelope.check.Program
--- @return boolean is_done whether there was none left
function Flow.check_next(program)
  local flow = program.flow or Flow.new(program)
  for _, path in ipairs(program:own().paths) do
    local file = program:file(path)
    if not file.is_checked and #file.errors == 0 then
      flow:check_file(file)
      return false
    end
  end
  return true
end

--- Checks the project's own sources, or only what changed since the last time.
--- @param program nvelope.check.Program
--- @return nvelope.check.Flow flow
--- @return nvelope.check.File[] own
function Flow.check(program)
  local flow, own = program.flow or Flow.new(program), {}
  for i, path in ipairs(program:own().paths) do
    local file = program:file(path)
    own[i] = file
    if #file.errors == 0 then flow:check_file(file) end
  end
  return flow, own
end

return Flow
