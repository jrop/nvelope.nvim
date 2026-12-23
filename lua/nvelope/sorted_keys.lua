--- @param a any
--- @param b any
--- @return boolean
local function is_before(a, b)
  if type(a) ~= type(b) then return type(a) == 'number' end
  return a < b
end

--- The keys of a map in a fixed order, numbers before strings, so that no output
--- depends on the order in which Lua walks a table.
--- @generic K: string|number
--- @param map table<K, any>
--- @return K[]
return function(map)
  local keys = vim.tbl_keys(map)
  table.sort(keys, is_before)
  return keys
end
