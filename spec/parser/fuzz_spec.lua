local Test = require 'nvelope.vendor.test'
local describe, it, pending = Test.describe, Test.it, Test.pending
local assert = Test.assert

local M = require 'nvelope.parser'
local check_coverage = require 'spec.parser.coverage'
local lua51 = require 'spec.parser.lua51'
if not lua51 then
  pending 'fuzzing with mutated project sources (Lua 5.1 is not installed)'
  return
end

local ROOT = vim.fn.fnamemodify(assert(debug.getinfo(1, 'S')).source:sub(2), ':p:h:h:h')
local SEED = math.floor(tonumber(os.getenv 'FUZZ_SEED') or 1)
local MUTANTS = 3000

local FRAGMENTS = {
  ' ',
  '\n',
  '\r\n',
  '(',
  ')',
  '{',
  '}',
  '[',
  ']',
  '[[',
  ']]',
  '[==[',
  '--',
  '--[[',
  '"',
  "'",
  '\\',
  ',',
  ';',
  ':',
  '::',
  '.',
  '..',
  '...',
  '=',
  '==',
  '~=',
  '!=',
  '+=',
  '?',
  '?.',
  '??',
  '->',
  '|',
  '||',
  '&&',
  '!',
  '#',
  '0x',
  '1e',
  '1_0',
  '0b1',
  'end',
  'local',
  'function',
  'return',
  'if',
  'then',
  'do',
  'goto',
  'continue',
  'const',
  'x',
  'nil',
}

---LuaJIT checks these while it compiles a chunk, after the syntax is known to
---be valid, so a parser that only checks syntax accepts the chunks they reject.
local COMPILE_CHECKS = {
  'no loop to break',
  'no loop to continue',
  'undefined label',
  'jumps into the scope of local',
  "cannot use '...' outside a vararg function",
}

---@param message string
---@return boolean
local function is_compile_check(message)
  for _, check in ipairs(COMPILE_CHECKS) do
    if message:find(check, 1, true) then return true end
  end
  return false
end

local REFUSALS = {
  'continue outside a loop',
  'Lua 5.1 has no',
  'continue in a repeat loop whose until condition reads',
}

---@param message string
---@return boolean
local function is_refusal(message)
  for _, refusal in ipairs(REFUSALS) do
    if message:find(refusal, 1, true) then return true end
  end
  return false
end

local LOAD_EACH = [[
local chunks = {}
for chunk in (io.read '*a' .. '\0'):gmatch '(.-)%z' do chunks[#chunks + 1] = chunk end
for index, chunk in ipairs(chunks) do
  local loaded, message = loadstring(chunk)
  if not loaded then io.write(index, '\t', (message:gsub('\n', ' ')), '\n') end
end
]]

---@param chunks string[]
---@return table<integer, string>
local function lua51_load_errors(chunks)
  local result = vim
    .system({ lua51, '-e', LOAD_EACH }, { stdin = table.concat(chunks, '\0') })
    :wait()
  assert.equal(result.code, 0, result.stderr)
  local errors = {}
  for index, message in (result.stdout --[[@as string]]):gmatch '(%d+)\t([^\n]*)' do
    errors[tonumber(index) --[[@as integer]]] = message
  end
  return errors
end

---@return string[]
local function corpus()
  local sources = {}
  for _, dir in ipairs { 'lua/nvelope/parser', 'spec/parser' } do
    for name, type in vim.fs.dir(vim.fs.joinpath(ROOT, dir)) do
      if type == 'file' and name:match '%.lua$' then
        local file = assert(io.open(vim.fs.joinpath(ROOT, dir, name), 'r'))
        sources[#sources + 1] = file:read '*a'
        file:close()
      end
    end
  end
  table.sort(sources)
  return sources
end

---@param source string
---@return string
local function mutate(source)
  local at = math.random(1, #source + 1)
  local width = math.random(0, 8)
  local choice = math.random(1, 3)
  if choice == 1 then return source:sub(1, at - 1) .. source:sub(at + width) end
  if choice == 2 then
    return source:sub(1, at - 1) .. assert(FRAGMENTS[math.random(#FRAGMENTS)]) .. source:sub(at)
  end
  local from = math.random(1, #source + 1)
  return source:sub(1, at - 1) .. source:sub(from, from + width) .. source:sub(at)
end

---@return fun(): string?
local function mutants()
  math.randomseed(SEED)
  local sources = corpus()
  local made = 0
  return function()
    if made == MUTANTS then return nil end
    made = made + 1
    local source = assert(sources[math.random(#sources)])
    local start = math.random(1, #source)
    local window = source:sub(start, start + math.random(20, 400))
    for _ = 1, math.random(1, 3) do
      window = mutate(window)
    end
    return window
  end
end

describe('fuzzing with mutated project sources (FUZZ_SEED=' .. SEED .. ')', function()
  it(
    'parses and analyzes every mutant without raising, and holds every token of an error-free one',
    function()
      for source in mutants() do
        local ok, raised = pcall(M.parse, source)
        assert.ok(ok, ('parse raised %s on:\n%s'):format(tostring(raised), source))
        local result = raised --[[@as ParseResult]]
        local analyzed, analysis = pcall(M.scope, result.ast)
        assert.ok(analyzed, ('scope raised %s on:\n%s'):format(tostring(analysis), source))
        if #result.errors == 0 then check_coverage(result.ast, source) end
      end
    end
  )

  it(
    'compiles every error-free mutant to code that has nothing left to lower and that Lua 5.1 loads',
    function()
      local sources, outputs = {}, {}
      for source in mutants() do
        if #M.parse(source).errors == 0 then
          local ok, compiled = pcall(M.compile, source)
          if not ok then
            assert.ok(
              is_refusal(tostring(compiled)),
              ('compile raised (%s) on:\n%s'):format(compiled, source)
            )
          else
            assert.equal(
              M.compile(compiled),
              compiled,
              'the output still has syntax to lower:\n' .. source
            )
            sources[#sources + 1], outputs[#outputs + 1] = source, compiled
          end
        end
      end

      for index, message in pairs(lua51_load_errors(outputs)) do
        assert.ok(
          is_compile_check(message),
          ('Lua 5.1 rejects the output (%s) of:\n%s\n--- output:\n%s'):format(
            message,
            sources[index],
            outputs[index]
          )
        )
      end
    end
  )

  if not loadstring 'local a = 0; a += 1' then
    pending "agrees with this LuaJIT's loadstring (this LuaJIT rejects the extension syntax)"
    return
  end

  it("agrees with LuaJIT's loadstring on which mutants are valid", function()
    for source in mutants() do
      local parser_ok = #M.parse(source).errors == 0
      local chunk, message = loadstring(source)
      if parser_ok and not chunk then
        assert.ok(
          is_compile_check(message),
          ('only LuaJIT rejects (%s):\n%s'):format(message, source)
        )
      end
      if chunk then assert.ok(parser_ok, 'only the parser rejects:\n' .. source) end
    end
  end)
end)
