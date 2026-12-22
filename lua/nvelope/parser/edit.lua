---Replaces the bytes from `start` to `stop`, both inclusive, with `text`. An
---edit with `stop = start - 1` inserts `text` before byte `start`.
---@class Edit
---@field start integer
---@field stop integer
---@field text string

---@param edits Edit[]
---@return Edit[]
local function in_source_order(edits)
  local order = {}
  for i, edit in ipairs(edits) do
    order[edit] = i
  end
  local sorted = { unpack(edits) }
  table.sort(sorted, function(a, b)
    if a.start ~= b.start then return a.start < b.start end
    if a.stop ~= b.stop then return a.stop < b.stop end
    return assert(order[a]) < assert(order[b])
  end)
  return sorted
end

---@param source string
---@param edits Edit[]
---@return string
local function apply_edits(source, edits)
  local sorted = in_source_order(edits)
  local out, from = {}, 1
  for i, edit in ipairs(sorted) do
    local previous = sorted[i - 1]
    if previous and edit.start <= previous.stop then
      error(
        ('edits overlap: bytes %d-%d and %d-%d'):format(
          previous.start,
          previous.stop,
          edit.start,
          edit.stop
        ),
        2
      )
    end
    out[#out + 1] = source:sub(from, edit.start - 1)
    out[#out + 1] = edit.text
    from = edit.stop + 1
  end
  out[#out + 1] = source:sub(from)
  return table.concat(out)
end

return apply_edits
