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

  it('prints the skill from a bundled nvl, far from the checkout', function()
    local elsewhere = h.fixture {}
    local out = elsewhere .. '-out/nvl'
    h.run_ok { 'bundle', '--root', 'lua', '--out', out, '--bin', 'nvelope' }

    local proc = vim
      .system({ 'nvim', '--clean', '-l', out, 'skill' }, { cwd = elsewhere, text = true })
      :wait()
    assert.equal(proc.code, 0, proc.stderr)
    assert.equal(proc.stdout, h.slurp(SKILL))
  end)
end)
