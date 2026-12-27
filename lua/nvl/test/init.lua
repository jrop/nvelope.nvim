--- What a spec needs to declare its cases and to check values. `nvl test` runs the spec.
---
--- ```lua
--- local Test = require 'nvl.test'
--- local describe, it, assert = Test.describe, Test.it, Test.assert
--- ```
local suite = require 'nvl.test.suite'

--- @class (exact) nvl.test
return {
  assert = require 'nvl.test.assert',
  describe = suite.describe,
  it = suite.it,
  pending = suite.pending,
  before_all = suite.before_all,
  after_all = suite.after_all,
  before_each = suite.before_each,
  after_each = suite.after_each,
}
