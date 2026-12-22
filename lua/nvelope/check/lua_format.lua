--- What a constant `string.format` format says about its arguments.
local M = {}

local KINDS = { s = 'any', p = 'any', q = 'text' } --- @type table<string, 'any'|'text'|'number'>
for conversion in ('diouxXeEfFgGaAc'):gmatch '.' do
  KINDS[conversion] = 'number'
end

--- @param format string
--- @return ('any'|'text'|'number')[]? kinds what each argument has to be, or nil when the format is invalid
--- @return string? problem the part of the format that is invalid
function M.read(format)
  local kinds = {}
  local pos = 1
  while true do
    local start = format:find('%', pos, true)
    if not start then return kinds end
    if format:sub(start + 1, start + 1) == '%' then
      pos = start + 2
    else
      local stop = format:match('^[-+ #0]*%d*%.?%d*()', start + 1) --[[@as integer]]
      local kind = KINDS[format:sub(stop, stop)]
      if not kind then return nil, format:sub(start, stop) end
      kinds[#kinds + 1] = kind
      pos = stop + 1
    end
  end
end

return M
