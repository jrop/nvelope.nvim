local Test = require 'nvelope.vendor.test'
local describe, it = Test.describe, Test.it
local assert = Test.assert

local M = require 'nvelope.parser'

describe('apply_edits', function()
  it("replaces a node's span with new text", function()
    local source = 'local x = old_name + 1'
    local statement = M.parse(source).ast.body.body[1] --[[@as LocalStmt]]
    local value = (statement.values[1] --[[@as OperatorExpr]]).left --[[@as NameExpr]]
    local edited =
      M.apply_edits(source, { { start = value.start, stop = value.stop, text = 'new_name' } })
    assert.equal(edited, 'local x = new_name + 1')
  end)

  it('reads every offset from the original source, whatever the order of the edits', function()
    local edited = M.apply_edits('aa bb cc', {
      { start = 7, stop = 8, text = 'third' },
      { start = 1, stop = 2, text = 'first' },
      { start = 4, stop = 5, text = 'second' },
    })
    assert.equal(edited, 'first second third')
  end)

  it('raises on edits that overlap, naming both ranges', function()
    assert.raises(
      function()
        M.apply_edits(
          'abcdef',
          { { start = 1, stop = 3, text = 'x' }, { start = 3, stop = 4, text = 'y' } }
        )
      end,
      'edits overlap: bytes 1-3 and 3-4'
    )
  end)

  it('inserts before a replacement at the same byte, keeping the order of the inserts', function()
    local edited = M.apply_edits('ab', {
      { start = 2, stop = 2, text = 'X' },
      { start = 2, stop = 1, text = '1' },
      { start = 2, stop = 1, text = '2' },
    })
    assert.equal(edited, 'a12X')
  end)
end)
