//! The modules `nvl.*`, which exist only while `nvl` runs the code.
use crate::{check, project};

fn messages(files: &[(&str, &str)]) -> Vec<String> {
    let folder = project(files);
    check(&folder.0).iter().map(|finding| finding.message.clone()).collect()
}

#[test]
fn knows_the_types_module_in_a_build_script() {
    let script = "return require('nvl.types').generate():upper()\n";
    assert_eq!(messages(&[("lua/demo/types.build.lua", script)]), [""; 0]);
}

#[test]
fn refuses_a_module_of_nvl_where_nvl_does_not_run_the_code() {
    let types = "return require 'nvl.types'\n";
    for path in ["lua/demo/init.lua", "spec/demo_spec.lua"] {
        assert_eq!(messages(&[(path, types)]), ["`nvl.types` exists only in a build script"], "{path}");
    }
    let test = "return require 'nvl.test'\n";
    for path in ["lua/demo/init.lua", "lua/demo/x.build.lua"] {
        assert_eq!(messages(&[(path, test)]), ["`nvl.test` exists only in a spec"], "{path}");
    }
    assert_eq!(messages(&[("spec/demo_spec.lua", test)]), [""; 0]);
}
