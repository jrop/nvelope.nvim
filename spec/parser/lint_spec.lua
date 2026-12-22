local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local M = require 'nvelope.parser'

---@param source string
---@param rules table<string, LintRule>
---@return string[]
local function lint(source, rules)
  return vim.tbl_map(
    function(found)
      return ('%s@%d:%d %s'):format(found.rule, found.node.line, found.node.column, found.message)
    end,
    M.lint(M.parse(source).ast, rules)
  )
end

describe('lint', function()
  it('reports each goto and label under the name the caller gave the rule', function()
    assert.deep_equal(lint('goto done\n::done::', { no_goto = M.rules.no_goto() }), {
      'no_goto@1:1 use structured control flow instead of goto',
      'no_goto@2:1 use structured control flow instead of labels',
    })
  end)

  it('reports an else whose every preceding branch returns', function()
    local source = table.concat({
      'if a then return 1 elseif b then return 2 else return 3 end',
      'if a then return 1 elseif b then f() else return 3 end',
      'if a then return 1 end',
    }, '\n')
    assert.deep_equal(lint(source, { else_after_return = M.rules.else_after_return() }), {
      'else_after_return@1:48 drop this else: every branch before it returns',
    })
  end)

  it(
    'reports an if that ends a function and holds the rest of its work, suggesting an early return',
    function()
      local source = table.concat({
        'local function f(x)',
        '  local y = x',
        '  if y then',
        '    a()',
        '    b()',
        '  end',
        'end',
        'local function g(x) if x then a() end end',
        'local function h(x) if x then a() b() else c() end end',
        'local function i(x) if x then a() b() end c() end',
      }, '\n')
      assert.deep_equal(lint(source, { early_return = M.rules.if_wraps_function_body() }), {
        'early_return@3:3 invert this if and return early, so its body needs no nesting',
      })
    end
  )

  it('reports blocks nested deeper than the limit, counting from zero in each function', function()
    local source = table.concat({
      'if a then',
      '  while b do',
      '    for i = 1, 2 do',
      '      local f = function() if c then do end end end',
      '    end',
      '  end',
      'end',
    }, '\n')
    assert.deep_equal(lint(source, { depth = M.rules.nesting_depth { limit = 2 } }), {
      'depth@3:5 this block nests 3 deep, more than the limit of 2',
    })
  end)

  it('limits nesting to 4 blocks by default', function()
    local source = 'if a then if a then if a then if a then if a then end end end end end'
    assert.deep_equal(lint(source, { depth = M.rules.nesting_depth() }), {
      'depth@1:41 this block nests 5 deep, more than the limit of 4',
    })
  end)

  it('reports locals that are never read, unless their names start with an underscore', function()
    local source =
      'local a, _b = 1, 2\nlocal c = 3\nc = 4\nlocal function f(x) return 1 end\nreturn f'
    assert.deep_equal(lint(source, { unused = M.rules.unused_local() }), {
      "unused@1:7 'a' is never read",
      "unused@2:7 'c' is never read",
      "unused@4:18 'x' is never read",
    })
  end)

  it("reports globals that are neither LuaJIT's own nor in the caller's allowed list", function()
    local source = 'print(x, bit.band(1, 2))\ny = vim.fn'
    assert.deep_equal(
      lint(source, { globals = M.rules.undefined_global { allowed = { 'vim' } } }),
      {
        "globals@1:7 'x' is not a known global",
        "globals@2:1 'y' is not a known global",
      }
    )
  end)

  it('reports each global a module defines through _G under a fixed name', function()
    local source = table.concat({
      'function _G.opfunc() end',
      '_G.state = 1',
      "_G['other'] = 1",
      '_G[own_name] = 1',
      'local seen = _G.state',
      '_G.state.count = 1',
    }, '\n')
    assert.deep_equal(lint(source, { shared = M.rules.shared_name() }), {
      'shared@1:10 every copy of this module writes this global; give each copy its own name',
      'shared@2:1 every copy of this module writes this global; give each copy its own name',
      'shared@3:1 every copy of this module writes this global; give each copy its own name',
    })
  end)

  it('reports each augroup and namespace a module creates under a fixed name', function()
    local source = table.concat({
      "vim.api.nvim_create_augroup('mine', {})",
      "local ns = api.nvim_create_namespace 'mine'",
      "local own = vim.api.nvim_create_namespace ''",
      "vim.api.nvim_create_augroup('mine.' .. own, {})",
      'vim.api.nvim_create_augroup(name, {})',
    }, '\n')
    assert.deep_equal(lint(source, { shared = M.rules.shared_name() }), {
      'shared@1:29 every copy of this module shares this name; give each copy its own',
      'shared@2:38 every copy of this module shares this name; give each copy its own',
    })
  end)
end)
