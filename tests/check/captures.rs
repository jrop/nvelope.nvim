//! Functions that lose the variables around them.
use crate::{check, expects, project};

#[test]
fn a_dumped_function_reads_no_variable_from_outside() {
    expects(
        r#"
local count = 1
print(string.dump(function() return count end)) -- expect: lost-variable
print(string.dump(function() count = 2 end)) -- expect: lost-variable
print(string.dump(function()
  local own = 1
  local add = function() return own end
  return function() return add() + count end -- expect: lost-variable
end))
print(string.dump(function() return vim.api.nvim_get_current_buf() end))
local function named() return count end -- expect: lost-variable
print(string.dump(named))
local function again() return again() end -- expect: lost-variable
print(string.dump(again))
print(count, named())
"#,
    );
}

#[test]
fn a_function_that_dumps_its_parameter_loses_the_variables_too() {
    expects(
        r#"
--- @class demo.Child
local Child = {}
Child.__index = Child

--- @param f fun(...: unknown): unknown
--- @param ... unknown
--- @return string, unknown...
function Child:run(f, ...) return string.dump(f), ... end

--- @param pred fun(): unknown
function Child:wait(pred)
  while self:run(pred) == '' do print 'again' end
end

--- @param f fun()
local function plain(f) f() end

local child = setmetatable({}, Child)
local buf = 1
child:run(function() return buf end) -- expect: lost-variable
child:run(function(given) return given end, buf)
child:wait(function() return buf end) -- expect: lost-variable
plain(function() print(buf) end)
return Child
"#,
    );
}

#[test]
fn a_spec_says_where_the_child_loses_a_variable() {
    let spec = "local Nvim = require('nvl.test.neovim').Nvim\nlocal nvim = Nvim.start()\n\
        local buf = 1\nnvim:run(function() return buf end)\n";
    let folder = project(&[("spec/demo_spec.lua", spec)]);
    let found = check(&folder.0);
    let [only] = &found[..] else { panic!("{found:#?}") };
    assert!(only.message.starts_with("`buf` is nil when the function runs, because `string.dump` at "), "{only:?}");
    let host = include_str!("../../lua/nvl/test/neovim.lua");
    let line = host.lines().position(|line| line.contains("{ string.dump(f), ... }")).unwrap() + 1;
    assert!(only.message.contains(&format!("<nvl.test.neovim>:{line} ")), "{only:?}");
}
