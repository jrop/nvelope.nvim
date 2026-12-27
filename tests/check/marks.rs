//! What a comment says about who may use a field, and whether anyone still should.
use super::expects_with;

const BOX: &str = r#"
--- @class demo.Box
--- @field size integer
--- @field private secret string
--- @field protected shared string
--- @field package near string
local Box = {}
Box.__index = Box

--- @return demo.Box
function Box.new()
  return setmetatable({ size = 1, secret = 's', shared = 'a', near = 'b' }, Box)
end

--- @private
function Box:open() return self.secret .. self.near end

function Box:use() return self:open() .. self.shared end

--- @private
function Box.reset() end

return Box
"#;

#[test]
fn a_private_member_is_for_the_files_of_its_class() {
    expects_with(
        r#"
local Box = require 'demo.box'
local box = Box.new()
print(box.size, box:use(), require('demo.lid').show)
print(box.secret) -- expect: access-invisible
print(box:open()) -- expect: access-invisible
print(box.shared) -- expect: access-invisible
print(box.near) -- expect: access-invisible
box.secret = 'x' -- expect: access-invisible
Box.reset() -- expect: access-invisible
Box.reset() --- @diagnostic disable-line: access-invisible
"#,
        &[
            ("lua/demo/box.lua", BOX),
            (
                "lua/demo/lid.lua",
                "--- @class demo.Lid: demo.Box\nlocal Lid = {}\n\
                 function Lid:show() print(self.shared) end\nreturn Lid",
            ),
            ("spec/box_spec.lua", "print(require('demo.box').new().secret)"),
        ],
    );
}

#[test]
fn a_deprecated_member_is_reported_where_code_uses_it() {
    expects_with(
        r#"
local old = require 'demo.old'
print(old.sum(1)) -- expect: deprecated
print(old.total(1))
local sum = old.sum -- expect: deprecated
vim.api.nvim_buf_set_option(sum(2), 'filetype', 'lua') -- expect: deprecated
"#,
        &[(
            "lua/demo/old.lua",
            r#"
local M = {}

--- @param n integer
--- @return integer
function M.total(n) return n end

--- @deprecated use `total`
--- @param n integer
--- @return integer
function M.sum(n) return M.total(n) end

return M
"#,
        )],
    );
}

#[test]
fn a_nodiscard_result_must_be_used() {
    expects_with(
        r#"
--- @class demo.Task
local Task = {}
Task.__index = Task

--- @nodiscard
--- @return boolean
function Task:start() return self ~= nil end

--- @nodiscard
--- @return demo.Task
local function make() return setmetatable({}, Task) end

make() -- expect: discard-returns
local task = make()
task:start() -- expect: discard-returns
if task:start() then print(make()) end
pcall(make)
return Task
"#,
        &[],
    );
}
