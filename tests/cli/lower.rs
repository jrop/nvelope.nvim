use super::*;

#[test]
fn lowers_each_module_of_a_build_to_lua_5_1_keeping_its_lines_and_layout() {
    let entry = run_entry(
        "local  x=1 && 2\nlocal double = |a| -> a * 2\nif  x != 2 then\nreturn 0\nend\nerror(double(x))\n",
        &[],
        &[],
    );
    assert!(entry.result.unwrap_err().ends_with(": 4"));
    assert_eq!(entry.line, Some(6));
    assert_eq!(
        entry.module,
        "local  x=1 and 2\nlocal double = function(a) return a * 2 end\nif  x ~= 2 then\nreturn 0\nend\nerror(double(x))\n"
    );
}

#[test]
fn fails_the_build_on_a_module_that_lua_5_1_cannot_express_naming_the_module() {
    Project::new(&[("entry.lua", "do goto done end\n::done::\nreturn 1\n")])
        .bundle_fails(&[], "entry.lua: cannot compile: 1:4: Lua 5.1 has no goto");
}
