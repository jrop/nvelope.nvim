use crate::{check, expects, project};

#[test]
fn obeys_diagnostic_comments_and_cast() {
    expects(
        r#"
--- @param node demo.Node?
--- @param other demo.Node?
return function(node, other)
  --- @diagnostic disable-next-line: need-check-nil
  print(node.name)
  --- @diagnostic disable: need-check-nil
  print(node.next.name)
  --- @diagnostic enable: need-check-nil
  --- @cast other demo.Node
  print(other.name)
end
"#,
    );
}

#[test]
fn takes_only_what_neovim_ships_for_a_part_of_vim() {
    let folder = project(&[
        ("vim/demo/nvelope.json", r#"{ "libs": ["neovim"] }"#),
        ("vim/demo/lua/demo/init.lua", "function vim.no_such_thing() end\n"),
        ("vim/demo/lua/demo/use.lua", "vim.no_such_thing()\n"),
    ]);
    let codes: Vec<&str> = check(&folder.0.join("vim/demo")).iter().map(|finding| finding.code).collect();
    assert_eq!(codes, ["undefined-field"]);
}

#[test]
fn reports_a_file_that_does_not_parse_and_checks_the_rest() {
    let folder = project(&[
        ("lua/demo/broken.lua", "local x = 'a' + 1\nif x then return {} \n"),
        ("lua/demo/whole.lua", "return 'a' + 1\n"),
    ]);
    let found = check(&folder.0);
    let codes: Vec<(&str, &str)> = found.iter().map(|finding| (&*finding.path, finding.code)).collect();
    assert_eq!(codes, [("lua/demo/broken.lua", "syntax"), ("lua/demo/whole.lua", "operand-type-mismatch")]);
}
