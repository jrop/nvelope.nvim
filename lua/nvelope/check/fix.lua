local files = require 'nvelope.files'
local parser = require 'nvelope.parser'

--- Applies the edits that findings carry.
local M = {}

--- Fixes what it can in the project's hand-written files, and formats each file
--- that it changes. Two fixes that change the same code do not fit together, so
--- the second one waits for the next call.
--- @param root string
--- @param findings nvelope.Finding[]
--- @return integer count how many findings it fixed
function M.apply(root, findings)
  local writable = {} --- @type table<string, true>
  for _, rel in ipairs(files.hand_written(root)) do
    writable[rel] = true
  end
  local by_path = {} --- @type table<string, Edit[]>
  local taken = {} --- @type table<string, true> each edited token, as `path:start`
  local count = 0

  --- @param path string
  --- @param fix Edit[]
  --- @return boolean
  local function is_free(path, fix)
    for _, edit in ipairs(fix) do
      if taken[path .. ':' .. edit.start] then return false end
    end
    return true
  end

  for _, finding in ipairs(findings) do
    local path, fix = finding.path, finding.fix
    if fix and writable[path] and is_free(path, fix) then
      by_path[path] = by_path[path] or {}
      for _, edit in ipairs(fix) do
        taken[path .. ':' .. edit.start] = true
      end
      vim.list_extend(by_path[path], fix)
      count = count + 1
    end
  end
  for rel, edits in pairs(by_path) do
    local path = vim.fs.joinpath(root, rel)
    files.write(path, parser.pretty(parser.apply_edits(assert(files.read(path)), edits)))
  end
  return count
end

return M
