--- A place is a variable, or what a chain of steps from one reaches, such as
--- `opts.on_done` or `rows[i]`. The same steps always give the same number, so a
--- place can be the key of a table, and each run visits places in one order.
--- @alias nvelope.check.Place integer

--- What the last step of a place is: the name of a field, or `true` for an item
--- of a list or a value of a map.
--- @alias nvelope.check.Step string|true

local M = {}

--- @type true
M.ITEM = true

--- @type table<nvelope.check.Place, nvelope.check.Place>
local base_of = {}
--- @type table<nvelope.check.Place, nvelope.check.Step>
local step_of = {}
--- Each place that a place is made of, with itself: `rows[i]` has `rows` and `i`.
--- @type nvelope.check.Place[][]
local parts_of = {}

--- @param base? nvelope.check.Place
--- @param step? nvelope.check.Step
--- @param key? nvelope.check.Place
--- @return nvelope.check.Place
local function new(base, step, key)
  local place = #parts_of + 1
  local parts = { place }
  vim.list_extend(parts, base and parts_of[base] or {})
  vim.list_extend(parts, key and parts_of[key] or {})
  parts_of[place] = parts
  base_of[place], step_of[place] = base, step
  return place
end

--- The table in `map` under `key`, made when it is missing.
--- @generic K, V
--- @param map table<K, table<any, V>>
--- @param key K
--- @return table<any, V>
local function row(map, key)
  local known = map[key]
  if known then return known end
  local made = {}
  map[key] = made
  return made
end

local variables = {} --- @type table<integer, nvelope.check.Place>
local globals = {} --- @type table<string, nvelope.check.Place>
local fields = {} --- @type table<nvelope.check.Place, table<string|number|boolean, nvelope.check.Place>>
local items = {} --- @type table<nvelope.check.Place, table<nvelope.check.Place, nvelope.check.Place>>
local lasts = {} --- @type table<nvelope.check.Place, nvelope.check.Place>
local offsets = {} --- @type table<nvelope.check.Place, table<number, nvelope.check.Place>>

--- @param id integer the variable's own number
--- @return nvelope.check.Place
function M.variable(id)
  variables[id] = variables[id] or new()
  return variables[id]
end

--- @param name string
--- @return nvelope.check.Place
function M.global(name)
  globals[name] = globals[name] or new()
  return globals[name]
end

--- What `base` holds under a key that the code writes out, such as `base.name`,
--- `base['a b']`, or `base[1]`.
--- @param base nvelope.check.Place
--- @param key string|number|boolean
--- @return nvelope.check.Place
function M.field(base, key)
  local known = row(fields, base)
  known[key] = known[key] or new(base, type(key) == 'string' and key or M.ITEM)
  return known[key]
end

--- What `base` holds under the key that another place holds, as in `base[i]`.
--- @param base nvelope.check.Place
--- @param key nvelope.check.Place
--- @return nvelope.check.Place
function M.item(base, key)
  local known = row(items, base)
  known[key] = known[key] or new(base, M.ITEM, key)
  return known[key]
end

--- `base[#base]`
--- @param base nvelope.check.Place
--- @return nvelope.check.Place
function M.last(base)
  lasts[base] = lasts[base] or new(base, M.ITEM)
  return lasts[base]
end

--- The number `delta` more than the one that `place` holds, as in `i + 1`.
--- @param place nvelope.check.Place
--- @param delta number
--- @return nvelope.check.Place
function M.offset(place, delta)
  local known = row(offsets, place)
  known[delta] = known[delta] or new(nil, nil, place)
  return known[delta]
end

--- @param place nvelope.check.Place
--- @return nvelope.check.Step? step nil for a variable
function M.step(place) return step_of[place] end

--- Whether a change of `part` can change what `place` means.
--- @param place nvelope.check.Place
--- @param part nvelope.check.Place
--- @return boolean
function M.depends(place, part)
  for _, other in ipairs(assert(parts_of[place])) do
    if other == part then return true end
  end
  return false
end

--- Whether the way to `place` goes through an item of `list`.
--- @param place nvelope.check.Place
--- @param list? nvelope.check.Place nil for any list
--- @return boolean
function M.goes_through_item(place, list)
  for _, part in ipairs(assert(parts_of[place])) do
    if step_of[part] == M.ITEM and (not list or base_of[part] == list) then return true end
  end
  return false
end

return M
