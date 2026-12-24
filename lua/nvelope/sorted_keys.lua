--- @param a unknown
--- @param b unknown
--- @return boolean
local function is_before(a, b)
  if type(a) ~= type(b) then return type(a) == 'number' end
  if type(a) == 'number' and type(b) == 'number' then return a < b end
  return tostring(a) < tostring(b)
end

--- The keys of a map in a fixed order, numbers before strings, so that no output
--- depends on the order in which Lua walks a table.
--- @generic K: string|number|boolean
--- @param map table<K, unknown>
--- @return K[]
return function(map)
  local keys = vim.tbl_keys(map)
  table.sort(keys, is_before)
  return keys
end
