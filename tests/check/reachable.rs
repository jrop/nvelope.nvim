//! Code that no run gets to.
use super::expects;

#[test]
fn code_after_a_statement_that_never_ends_is_unreachable() {
    expects(
        r#"
local M = {}
function M.forever()
  while true do print(1) end
  print(2) -- expect: unreachable-code
  print(3)
end
function M.fails()
  error('no')
  print(2) -- expect: unreachable-code
end
--- @param n integer
function M.branches(n)
  if n > 1 then
    return 1
  else
    error('small') -- expect: else-after-return
  end
  print(n) -- expect: unreachable-code
end
function M.disabled()
  do return end
  print(1) -- expect: unreachable-code
end
function M.breaks()
  while true do
    if M.disabled then break end
  end
  print(1)
end
--- @param kind 'a'|'b'
function M.guards(kind)
  if kind == 'a' then return 1 end
  if kind == 'b' then return 2 end
  error('unknown kind: ' .. kind)
end
--- @param next_item fun(): string
function M.reads(next_item)
  while true do
    local item = next_item()
    if item == nil then break end
  end
  print(1)
end
--- @param list integer[]
function M.jumps(list)
  for _, item in ipairs(list) do
    do goto continue end -- expect: no-goto
    print(item)
    ::continue:: -- expect: no-goto
  end
end
return M
"#,
    );
}
