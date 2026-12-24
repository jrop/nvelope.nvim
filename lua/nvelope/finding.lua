--- @class nvelope.Finding
--- @field path string
--- @field line integer
--- @field column integer
--- @field width integer how many bytes it is about, which can go on below its line
--- @field code string
--- @field message string
--- @field fix? Edit[] present when the edits cannot change what the code does

--- Where a finding is: a node, a token, or a comment.
--- @alias nvelope.finding.Place { line: integer, column: integer, start: integer, stop: integer }

--- @param path string
--- @param at Readonly<nvelope.finding.Place> the node or the token that it is about
--- @param code string
--- @param message string
--- @param fix? Edit[]
--- @return nvelope.Finding
return function(path, at, code, message, fix)
  return {
    path = path,
    line = at.line,
    column = at.column,
    width = at.stop - at.start + 1,
    code = code,
    message = message,
    fix = fix,
  }
end
