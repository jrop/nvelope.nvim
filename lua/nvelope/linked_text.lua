--- The source of a module, with its links to other modules apart from its text.
--- So each reader writes a link in its own form, such as a call of a function
--- in a bundle or a `require` of a vendored file, and no text can look like one.
local M = {}

--- @class nvelope.linked_text.Link
--- @field key string the module that it loads
--- @field args string the arguments of the call: `"<id>"` or `...`

--- @alias nvelope.linked_text.Text (string|nvelope.linked_text.Link)[]

--- @param text nvelope.linked_text.Text
--- @param write fun(key: string, args: string): string the call that a link becomes
--- @return string
function M.render(text, write)
  local out = {}
  for i, part in ipairs(text) do
    out[i] = type(part) == 'string' and part or write(part.key, part.args)
  end
  return table.concat(out)
end

--- @param text nvelope.linked_text.Text
--- @return string[] keys the modules that it links to
function M.keys(text)
  local out = {}
  for _, part in ipairs(text) do
    if type(part) ~= 'string' then out[#out + 1] = part.key end
  end
  return out
end

return M
