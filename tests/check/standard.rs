//! What the check knows of Lua's own library.
use crate::{check, expects, project};

fn codes_of(source: &str) -> Vec<String> {
    let folder = project(&[("lua/demo/init.lua", source)]);
    check(&folder.0).into_iter().map(|finding| format!("{}: {}", finding.code, finding.message)).collect()
}

#[test]
fn has_every_global_of_luajit_and_every_field_of_its_libraries() {
    let lua = unsafe { mlua::Lua::unsafe_new() };
    let listed: Vec<String> = lua
        .load(
            "local found = {}
            for name, value in pairs(_G) do
              -- Here `ffi` is also a global, but `luajit` has it only as a module.
              if name ~= 'ffi' then found[#found + 1] = name end
              local is_library = type(value) == 'table' and package.loaded[name] == value
              if is_library and name ~= '_G' and name ~= 'ffi' then
                for field in pairs(value) do found[#found + 1] = name .. '.' .. field end
              end
            end
            return found",
        )
        .eval()
        .unwrap();
    assert!(listed.iter().any(|path| path == "string.format"));
    let reads: String = listed.iter().map(|path| format!("print({path})\n")).collect();
    assert!(codes_of(&reads).is_empty(), "{:#?}", codes_of(&reads));
}

#[test]
fn has_no_function_that_only_a_later_lua_has() {
    let found = codes_of("print(rawlen)\n");
    assert!(matches!(&found[..], [only] if only.starts_with("undefined-global")), "{found:#?}");
}

#[test]
fn a_global_that_no_library_declares_is_what_the_file_gives_it() {
    expects(
        r#"
print(_G.no_such_global.name) -- expect: need-check-unknown
print(_G.string.format('%d', 1), _G.vim.fn.has 'nvim')
if type(_G.other) == 'string' then print(_G.other:upper()) end

local function fill() _G.names = { 'a' } end -- expect: shared-name
fill()
print(#_G.names, _G.names.nope) -- expect: undefined-field
function _G.show(text) print(text) end -- expect: shared-name, missing-param-type
_G.show 'a'
_G.count = nil -- expect: shared-name
_G.count = 1 -- expect: shared-name
print(function() return _G.count + 1 end) -- expect: need-check-nil
"#,
    );
}

#[test]
fn knows_the_functions_of_ffi_and_trusts_what_it_makes() {
    expects(
        r#"
local ffi = require 'ffi'
ffi.cdef 'int puts(const char *text);'
ffi.cdef(1) -- expect: param-type-mismatch
local bytes = ffi.new('uint8_t[?]', 4) --- @type { [integer]: integer }
bytes[0] = 1
local lib = ffi.load 'z' --- @type { crc32: fun(seed: integer): integer }
print(lib.crc32(1) + 1, ffi.string(bytes, 4):upper(), ffi.os == 'Linux', ffi.C.puts 'a')
print(ffi.nope) -- expect: undefined-field
return ffi.sizeof('int') + 1
"#,
    );
}
