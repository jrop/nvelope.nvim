local docs = require 'nvelope.types.docs'

--- Gathers the classes and aliases that the annotations of Lua sources declare.
local M = {}

--- @class nvelope.types.Field
--- @field key? string|number|boolean the field's name or literal key; nil for an index field
--- @field key_type? nvelope.types.Type the type of an index field's keys, such as `string` in `[string]`
--- @field type nvelope.types.Type
--- @field optional boolean
--- @field where string `<path>:<line>`

--- @class nvelope.types.Class
--- @field type_params nvelope.types.TypeParam[]
--- @field modifiers string[] such as `exact` in `---@class (exact) Name`
--- @field parents nvelope.types.Type[]
--- @field fields nvelope.types.Field[]
--- @field where string

--- @class nvelope.types.Alias
--- @field type_params nvelope.types.TypeParam[]
--- @field types nvelope.types.Type[] one per alternative
--- @field where string

--- @class nvelope.types.Source
--- @field path string below the source root, which errors name
--- @field src string

--- @class nvelope.types.Index
--- @field classes table<string, nvelope.types.Class>
--- @field aliases table<string, nvelope.types.Alias>

--- A class declared again, here or in another file, adds to the first one. The
--- first declaration of an alias wins.
--- @param sources nvelope.types.Source[]
--- @return nvelope.types.Index
function M.scan(sources)
  local sorted = vim.list_extend({}, sources)
  table.sort(sorted, function(a, b) return a.path < b.path end)
  local index = { classes = {}, aliases = {} } --- @type nvelope.types.Index
  for _, source in ipairs(sorted) do
    --- @param line integer
    --- @return string
    local function where(line) return source.path .. ':' .. line end
    for _, block in ipairs(docs.read(source.src).blocks) do
      local doc = docs.parse(block)
      for _, declared in ipairs(doc.classes) do
        local class = index.classes[declared.name] or {
          type_params = {},
          modifiers = {},
          parents = {},
          fields = {},
          where = where(declared.line),
        }
        index.classes[declared.name] = class
        if #class.type_params == 0 then class.type_params = declared.params end
        vim.list_extend(class.modifiers, declared.modifiers)
        vim.list_extend(class.parents, declared.parents)
        for _, field in ipairs(declared.fields) do
          table.insert(class.fields, {
            key = field.key,
            key_type = field.key_type,
            type = field.type,
            optional = field.optional,
            where = where(field.line),
          })
        end
      end
      for _, declared in ipairs(doc.aliases) do
        index.aliases[declared.name] = index.aliases[declared.name]
          or { type_params = declared.params, types = declared.types, where = where(declared.line) }
      end
    end
  end
  return index
end

return M
