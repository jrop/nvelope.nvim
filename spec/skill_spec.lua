local Test = require 'nvelope.vendor.test'
local h = require 'spec.helpers'
local describe, it, after_each = Test.describe, Test.it, Test.after_each
local assert = Test.assert

after_each(h.remove_created)

local SKILL = 'skills/nvelope/SKILL.md'

describe('nvl skill', function()
  it('prints the agent skill', function()
    local proc = h.cli { 'skill' }
    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(proc.stdout, h.slurp(SKILL))
    assert.matches(proc.stdout or '', '^%-%-%-\nname: nvelope\ndescription: ')
  end)
end)
