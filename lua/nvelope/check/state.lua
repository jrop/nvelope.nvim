local Place = require 'nvelope.check.place'
local T = require 'nvelope.check.types'

--- What is known at one point of a function: the type of each place, such as
--- `opts` or `opts.on_done`, and what testing one place says about others.

--- @class nvelope.check.Group the values of one call, which vary together
--- @field places nvelope.check.Place[]
--- @field packs nvelope.check.Pack[]

--- @class nvelope.check.State
--- @field facts table<nvelope.check.Place, nvelope.check.Type>
--- @field conds table<nvelope.check.Place, { node: Expression, uses: nvelope.check.Place[] }> what a variable's truth stands for
--- @field groups table<nvelope.check.Place, nvelope.check.Group>
--- @field dead boolean whether no run reaches this point
local State = {}
State.__index = State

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

--- Forgets each place that is stale, and what a variable's truth says about it.
--- @param is_stale fun(place: nvelope.check.Place, fact?: nvelope.check.Type): boolean
function State:forget_where(is_stale)
  for place, cond in pairs(self.conds) do
    for _, use in ipairs(cond.uses) do
      if is_stale(use, self.facts[use]) then self.conds[place] = nil end
    end
  end
  for place, fact in pairs(self.facts) do
    if is_stale(place, fact) then self.facts[place] = nil end
  end
end

--- Forgets the places inside `place`, and with `whole`, `place` itself.
--- @param place nvelope.check.Place
--- @param whole boolean
function State:forget(place, whole)
  for other in pairs(self.facts) do
    if Place.depends(other, place) and (whole or other ~= place) then self.facts[other] = nil end
  end
  for other, cond in pairs(self.conds) do
    local stale = whole and other == place
    for _, use in ipairs(cond.uses) do
      stale = stale or Place.depends(use, place)
    end
    if stale then self.conds[other] = nil end
  end
  if whole then self.groups[place] = nil end
end

--- Forgets what is known about fields that other code may assign.
--- @param written? table<nvelope.check.Step, nvelope.check.Type> by the step that leads to them; nil when any may be
--- @param fits fun(a: nvelope.check.Type, b: nvelope.check.Type): boolean
function State:forget_fields(written, fits)
  self:forget_where(function(place, fact)
    local step = Place.step(place)
    if not step then return false end
    if not written then return true end
    local value = written[step]
    if not value then return false end
    if not fact then return true end
    -- A number that is put in `rows[i][j]` is not put in `rows`, whose items
    -- are tables, although both are items.
    local same = step ~= Place.ITEM
      or T.non_nil(value).k == 'never'
      or fits(T.widen(fact), T.widen(value))
    return same and not fits(value, fact)
  end)
end

--- Forgets which items a list has, because code may have removed some.
--- @param list? nvelope.check.Place nil for every list
function State:forget_items(list)
  self:forget_where(function(place) return Place.goes_through_item(place, list) end)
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
  local merged = {} --- @type table<nvelope.check.Place[], nvelope.check.Group>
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
