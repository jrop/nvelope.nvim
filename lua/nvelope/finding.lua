--- @class nvelope.Finding
--- @field path string
--- @field line integer
--- @field column integer
--- @field code string
--- @field message string
--- @field fix? Edit[] present when the edits cannot change what the code does

--- @param path string
--- @param at { line: integer, column: integer } the node or the token that it is about
--- @param code string
--- @param message string
--- @param fix? Edit[]
--- @return nvelope.Finding
return function(path, at, code, message, fix)
  return {
    path = path,
    line = at.line,
    column = at.column,
    code = code,
    message = message,
    fix = fix,
  }
end
