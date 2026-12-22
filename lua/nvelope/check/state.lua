local T = require 'nvelope.check.types'

--- What is known at one point of a function: the type of each place, such as
--- `opts` or `opts.on_done`, and what testing one place says about others.
---
--- A place is written as text. A variable is `b` and its number, and each step
--- into it adds `.name` or `[key]`, where the key may itself be a place.

--- The name that stands for every item of a list and every value of a map.
local ITEM = '[]'

local last_step = {} --- @type table<string, string|false>

--- The name of the field that a place ends with, or false for a variable.
--- @param place string
--- @return string|false
local function step_of(place)
  local known = last_step[place]
  if known == nil then
    known = place:find '%]$' and ITEM or place:match '%.([%w_]*)$' or false
    last_step[place] = known
  end
  return known
end

--- @class nvelope.check.Group the values of one call, which vary together
--- @field places string[]
--- @field packs nvelope.check.Pack[]

--- @class nvelope.check.State
--- @field facts table<string, nvelope.check.Type>
--- @field conds table<string, { node: Node, uses: string[] }> what a variable's truth stands for
--- @field groups table<string, nvelope.check.Group>
--- @field dead boolean whether no run reaches this point
local State = {}
State.__index = State
State.ITEM = ITEM

--- @return nvelope.check.State
function State.new()
  return setmetatable({ facts = {}, conds = {}, groups = {}, dead = false }, State)
end

--- @return nvelope.check.State
function State:copy()
  local out = State.new()
  for place, t in pairs(self.facts) do
    out.facts[place] = t
  end
  for place, cond in pairs(self.conds) do
    out.conds[place] = cond
  end
  for place, group in pairs(self.groups) do
    out.groups[place] = group
  end
  out.dead = self.dead
  return out
end

--- @param place string
--- @param root string
--- @return boolean
local function depends(place, root)
  local _, stop = place:find(root, 1, true)
  while stop do
    if not place:find('^[%w_]', stop + 1) then return true end
    _, stop = place:find(root, stop + 1, true)
  end
  return false
end

--- Forgets the places inside `place`, and with `whole`, `place` itself.
--- @param place string
--- @param whole boolean
function State:forget(place, whole)
  for other in pairs(self.facts) do
    if depends(other, place) and (whole or other ~= place) then self.facts[other] = nil end
  end
  for other, cond in pairs(self.conds) do
    local stale = whole and other == place
    for _, use in ipairs(cond.uses) do
      stale = stale or depends(use, place)
    end
    if stale then self.conds[other] = nil end
  end
  if whole then self.groups[place] = nil end
end

--- Forgets what is known about fields that other code may assign.
--- @param written? table<string, nvelope.check.Type> by field name; nil when any may be
--- @param fits fun(a: nvelope.check.Type, b: nvelope.check.Type): boolean
function State:forget_fields(written, fits)
  local dropped = {}
  for place, fact in pairs(self.facts) do
    local name = step_of(place)
    if name then
      local value = written and written[name]
      -- A number that is put in `rows[i][j]` is not put in `rows`, whose items
      -- are tables, although both are items.
      local same = name ~= ITEM
        or not value
        or T.non_nil(value).k == 'never'
        or fits(T.widen(fact), T.widen(value))
      if not written or value and same and not fits(value, fact) then
        self.facts[place] = nil
        dropped[place] = true
      end
    end
  end
  if not next(dropped) then return end
  for place, cond in pairs(self.conds) do
    for _, use in ipairs(cond.uses) do
      if dropped[use] then self.conds[place] = nil end
    end
  end
end

--- Forgets which items a list has, because code may have removed some.
--- @param list? string nil for every list
function State:forget_items(list)
  for place in pairs(self.facts) do
    local base = place:match '^(.-)%[[^%[%]]*%]$'
    if base and (not list or base == list) then self.facts[place] = nil end
  end
end

--- What is left of the same call's results when one of two branches ran.
--- @param a nvelope.check.Group
--- @param b nvelope.check.Group
--- @return nvelope.check.Group
local function either(a, b)
  if a == b then return a end
  local packs, added = {}, {}
  for _, pack in ipairs(vim.list_extend(vim.list_slice(a.packs), b.packs)) do
    if not added[pack] then packs[#packs + 1] = pack end
    added[pack] = true
  end
  return { places = a.places, packs = packs }
end

--- What holds after either of two paths.
--- @param a nvelope.check.State
--- @param b nvelope.check.State
--- @return nvelope.check.State
function State.join(a, b)
  if a.dead then return b end
  if b.dead then return a end
  local out = State.new()
  for place, t in pairs(a.facts) do
    local other = b.facts[place]
    if other then out.facts[place] = t == other and t or T.union { t, other } end
  end
  for place, cond in pairs(a.conds) do
    if b.conds[place] == cond then out.conds[place] = cond end
  end
  local merged = {} --- @type table<table, nvelope.check.Group>
  for place, group in pairs(a.groups) do
    local other = b.groups[place]
    if other and other.places == group.places then
      merged[group.places] = merged[group.places] or either(group, other)
      out.groups[place] = merged[group.places]
    end
  end
  return out
end

return State
