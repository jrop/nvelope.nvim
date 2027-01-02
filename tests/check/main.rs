//! What `nvl check` finds in small projects.
mod arguments;
mod builtin;
mod calls;
mod captures;
mod casts;
mod comments;
mod coroutines;
mod definitions;
mod generics;
mod globals;
mod incremental;
mod inheritance;
mod library;
mod libs;
mod limit;
mod marks;
mod misses;
mod nil;
mod operators;
mod project;
mod proofs;
mod random_edits;
mod reachable;
mod readonly;
mod shake;
mod standard;
mod tables;
mod bare;
mod unions;
mod unknown;
mod unset;
mod untyped;
mod unused;

use nvelope::check::{Checker, Code, Finding, with_deep_stack};
use nvelope::files::{TemporaryFolder, write};
use std::path::Path;

const TYPES: &str = "\
--- @class demo.Circle
--- @field kind 'circle'
--- @field radius number

--- @class demo.Square
--- @field kind 'square'
--- @field side number
--- @field label? string

--- @alias demo.Shape demo.Circle|demo.Square

--- @class demo.Node
--- @field name string
--- @field next? demo.Node
return {}
";

/// A source that a test writes from the line below its opening quote.
fn text(source: &str) -> &str {
    source.strip_prefix('\n').unwrap_or(source)
}

/// A project that runs in Neovim, unless the files say something else.
fn project(files: &[(&str, &str)]) -> TemporaryFolder {
    let folder = TemporaryFolder::new().unwrap();
    write(&folder.0.join("nvelope.json"), br#"{ "name": "demo", "libs": ["neovim"] }"#).unwrap();
    for (path, source) in files {
        write(&folder.0.join(path), text(source).as_bytes()).unwrap();
    }
    folder
}

fn check(root: &Path) -> Vec<Finding> {
    with_deep_stack(|| Checker::open(root).unwrap().check().unwrap().findings)
}

/// Checks a source with the types above, in which the lines name in `-- expect: <code>`
/// everything that the check must report.
fn expects(source: &str) {
    expects_with(source, &[]);
}

fn expects_with(source: &str, others: &[(&str, &str)]) {
    let mut files = vec![("lua/demo/types.lua", TYPES), ("lua/demo/init.lua", source)];
    files.extend(others);
    let folder = project(&files);
    let mut wanted = Vec::new();
    for (i, line) in text(source).lines().enumerate() {
        let codes = line.split_once("-- expect: ").map_or("", |(_, codes)| codes);
        wanted.extend(codes.split(", ").filter(|code| !code.is_empty()).map(|code| format!("{}: {code}", i + 1)));
    }
    let found = check(&folder.0);
    let mut got: Vec<String> =
        found.iter().map(|finding| format!("{}: {}", finding.span.line, finding.code)).collect();
    wanted.sort();
    got.sort();
    assert_eq!(got, wanted, "{found:#?}");
}
