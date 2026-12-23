local Lexer = require 'nvelope.parser.lexer'
local Parser = require 'nvelope.parser.parser'
local apply_edits = require 'nvelope.parser.edit'
local compile = require 'nvelope.parser.compile'
local linting = require 'nvelope.parser.lint'
local pretty = require 'nvelope.parser.pretty'
local scope = require 'nvelope.parser.scope'
local token_module = require 'nvelope.parser.token'
local visit = require 'nvelope.parser.visit'

---@class ParseResult
---@field ast Chunk
---@field errors Diagnostic[]

local M = {
  Lexer = Lexer,
  Token = token_module.Token,
  TokenKind = token_module.TokenKind,
  Parser = Parser,
  visit = visit,
  apply_edits = apply_edits,
  scope = scope,
  lint = linting.lint,
  rules = linting.rules,
  compile = compile,
  pretty = pretty,
}

---Parse LuaJIT source into an AST plus any recovered syntax diagnostics.
---@param source string
---@return ParseResult
function M.parse(source)
  local parser = Parser.new(source)
  return { ast = parser:chunk(), errors = parser.errors }
end

return M
