//! What the check knows of Lua's own library.
use crate::{check, project};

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
