use super::*;

const ENTRY: &[(&str, &str)] = &[("entry.lua", "return 1\n")];

#[test]
fn requires_an_entry_for_bin() {
    let project = Project::new(ENTRY);
    nvl(&["bundle", "--bin", "--root", &project.root(), "--out", &project.beside("x")])
        .fails("--bin needs an entry (for example: nvl bundle mycli --bin)");
}

#[test]
fn rejects_an_unknown_option() {
    nvl(&["bundle", "--nope", "entry"]).fails("unknown or unexpected option: --nope");
}

#[test]
fn accepts_an_inline_long_option_value() {
    let project = Project::new(ENTRY);
    let out = project.beside("entry.lua");
    let stdout =
        nvl(&["bundle", &format!("--root={}", project.root()), &format!("--out={out}"), "entry"]).ok();
    assert_eq!(Bundle::from_report(&stdout).path, out);
}

#[test]
fn rejects_an_option_with_no_value() {
    nvl(&["bundle", "--root"]).fails("option requires argument: --root");
}

#[test]
fn rejects_extra_positional_arguments() {
    nvl(&["bundle", "entry", "extra"]).fails("unexpected argument extra");
}

#[test]
fn lists_the_subcommands_in_the_top_level_help() {
    for flag in ["--help", "-h"] {
        let help = nvl(&[flag]).ok();
        contains(&help, "Usage: nvl <command>");
        contains(&help, "bundle");
    }
}

#[test]
fn returns_build_help_without_bundling() {
    for flag in ["--help", "-h"] {
        let help = nvl(&["bundle", flag]).ok();
        contains(&help, "Usage: nvl bundle [<entry>]");
        contains(&help, "--root");
        contains(&help, "--force");
    }
}

#[test]
fn rejects_an_entry_given_without_a_subcommand() {
    let project = Project::new(ENTRY);
    nvl(&["--root", &project.root(), "entry"]).fails("unknown or unexpected option: --root");
    nvl(&["entry"]).fails("unknown command: entry");
}

#[test]
fn requires_a_subcommand() {
    nvl(&[]).fails("missing command (for example: nvl bundle myplugin)");
}

#[test]
fn prints_both_versions() {
    for flag in ["--version", "-V"] {
        let version = nvl(&[flag]).ok();
        let numbers = |text: &str| {
            let numbers: Vec<&str> = text.split(['.', '-', '+']).take(3).collect();
            numbers.len() == 3 && numbers.iter().all(|number| number.parse::<u32>().is_ok())
        };
        let (own, neovim) = version.trim_end().split_once(" (Neovim ").unwrap();
        assert!(numbers(own.strip_prefix("nvelope ").unwrap()), "{version}");
        assert!(numbers(neovim.trim_end_matches(')')), "{version}");
    }
}

#[test]
fn reports_an_entry_file_that_is_not_on_disk() {
    let project = Project::new(&[("present.lua", "return 1\n")]);
    nvl(&["bundle", "--root", &project.root(), "missing"]).fails("module \"missing\" is not in the bundle");
}

#[test]
fn prints_the_agent_skill() {
    let skill = nvl(&["skill"]).ok();
    assert_eq!(skill, read("skills/nvelope/SKILL.md"));
    assert!(skill.starts_with("---\nname: nvelope\ndescription: "));
}
