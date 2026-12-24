local Lexer = require 'nvelope.parser.lexer'
local TokenKind = require('nvelope.parser.token').TokenKind
local sorted_keys = require 'nvelope.sorted_keys'

--- Writes values as Lua code.
local M = {}

--- What a file can hold as Lua code.
--- @alias nvelope.literal.Value string|number|boolean|nvelope.literal.Fields
--- @alias nvelope.literal.Fields table<string|number, nvelope.literal.Value>

--- @param value string|number|boolean
--- @return string
function M.scalar(value)
  if type(value) == 'string' then return (('%q'):format(value):gsub('\\\n', '\\n')) end
  if type(value) == 'number' and tonumber(tostring(value)) ~= value then
    return ('%.17g'):format(value)
  end
  return tostring(value)
end

--- @param text string
--- @return boolean
function M.is_name(text)
  local token = Lexer.new(text):read_at(1)
  return token.kind == TokenKind.Name and token.stop == #text
end

--- @param key string|number|boolean
--- @return string
function M.key(key)
  if type(key) == 'string' and M.is_name(key) then return key end
  return '[' .. M.scalar(key) .. ']'
end

--- @param value nvelope.literal.Value
--- @param indent? string
--- @return string
function M.write(value, indent)
  if type(value) ~= 'table' then return M.scalar(value) end
  local keys, is_list = sorted_keys(value), vim.islist(value)
  if #keys == 0 then return '{}' end
  local outer = indent or ''
  local inner = outer .. '  '
  local lines = { '{' }
  for _, key in ipairs(keys) do
    local item = M.write(value[key] --[[@as nvelope.literal.Value]], inner)
    lines[#lines + 1] = inner .. (is_list and item or M.key(key) .. ' = ' .. item) .. ','
  end
  lines[#lines + 1] = outer .. '}'
  return table.concat(lines, '\n')
end

return M
