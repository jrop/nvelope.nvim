--- What a constant Lua pattern says about its matches.
local M = {}

--- @class nvelope.check.PatternInfo
--- @field captures ('string'|'integer')[] a `()` capture is an integer
--- @field always boolean whether the pattern matches every string

--- @param pattern string
--- @return nvelope.check.PatternInfo
function M.read(pattern)
  local captures, always = {}, true
  local pos = 1
  if pattern:sub(1, 1) == '^' then pos = 2 end
  while pos <= #pattern do
    local char = pattern:sub(pos, pos)
    if char == '(' then
      local is_position = pattern:sub(pos + 1, pos + 1) == ')'
      captures[#captures + 1] = is_position and 'integer' or 'string'
      pos = pos + (is_position and 2 or 1)
    elseif char == ')' then
      pos = pos + 1
    else
      local kind = char == '%' and pattern:sub(pos + 1, pos + 1) or ''
      local stop = pos
      if kind == 'b' then
        stop = pos + 3
      elseif char == '%' then
        stop = pos + 1
      end
      if char == '[' or kind == 'f' then
        local from = kind == 'f' and pos + 3 or pos + 1
        if pattern:sub(from, from) == '^' then from = from + 1 end
        from = from + 1
        while from <= #pattern and pattern:sub(from, from) ~= ']' do
          from = from + (pattern:sub(from, from) == '%' and 2 or 1)
        end
        stop = from
      end
      local suffix = pattern:sub(stop + 1, stop + 1)
      local optional = kind ~= 'b'
        and kind ~= 'f'
        and (suffix == '*' or suffix == '-' or suffix == '?')
      if optional or suffix == '+' and kind ~= 'b' and kind ~= 'f' then stop = stop + 1 end
      always = always and optional
      pos = stop + 1
    end
  end
  return { captures = captures, always = always }
end

return M
