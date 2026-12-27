//! Removes the top-level statements of a project that its code cannot reach, such as a function
//! of a module that nothing calls. It decides that as `nvl check` does for `unused-function`,
//! but it asks for more proof: when a table goes where the types do not follow it, all of its
//! fields stay.
use super::libraries::Libraries;
use crate::manifest::Manifest;
use super::{Checker, with_deep_stack};
use crate::parser::{NodeId, Tree, Trivia};
use crate::{Result, bail};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

/// The comments that have their lines to themselves: the first line of each, by its last line.
fn comments_of(tree: &Tree, lines: &[&[u8]]) -> HashMap<usize, usize> {
    let is_blank = |text: &[u8]| text.iter().all(u8::is_ascii_whitespace);
    let mut first = HashMap::new();
    for Trivia { span, .. } in tree.trivia.iter().filter(|trivia| trivia.kind.is_comment()) {
        let before = &lines[span.line as usize - 1][..span.column as usize - 1];
        let after = &lines[span.end_line as usize - 1][span.end_column as usize - 1..];
        if is_blank(before) && is_blank(after) {
            first.insert(span.end_line as usize, span.line as usize);
        }
    }
    first
}

/// The source without `statements`, and without the comments right above them. Later lines
/// move up.
fn without(tree: &Tree, statements: &HashSet<NodeId>) -> Vec<u8> {
    let lines: Vec<&[u8]> = tree.source.split(|byte| *byte == b'\n').collect();
    let comments = comments_of(tree, &lines);
    let range = |statement: &NodeId| {
        let span = tree.span(*statement);
        (span.line as usize, span.end_line as usize)
    };
    // The lines that a statement that stays is on.
    let staying = tree.statements(tree.body()).iter().filter(|statement| !statements.contains(statement));
    let shared: HashSet<usize> = staying.map(range).flat_map(|(first, last)| [first, last]).collect();
    let mut dropped: HashSet<usize> = HashSet::new();
    for (first, last) in statements.iter().map(range) {
        if shared.contains(&first) || shared.contains(&last) {
            continue;
        }
        dropped.extend(first..=last);
        let mut above = first - 1;
        while let Some(start) = comments.get(&above) {
            dropped.extend(*start..=above);
            above = start - 1;
        }
    }
    let mut out: Vec<&[u8]> = Vec::new();
    let mut is_after_gap = false;
    for (i, line) in lines.into_iter().enumerate() {
        if dropped.contains(&(i + 1)) {
            is_after_gap = true;
        } else if !(is_after_gap && line.is_empty() && out.last().is_none_or(|last| last.is_empty())) {
            out.push(line);
            is_after_gap = is_after_gap && line.is_empty();
        }
    }
    out.join(&b'\n')
}

/// The folder that the sources seem to be in. It does not exist, but the check asks the system for
/// files in it, such as a module that replaces a built-in one. So each system has to accept the
/// name, and answer that there is no such file.
pub const SHAKEN_ROOT: &str = "/nvl-shaken-project";

/// The project `sources`, by path, such as `lua/demo/util.lua`, without what nothing reaches
/// from its entry modules, `lua/<name>.lua` and `lua/<name>/init.lua`. What those modules
/// return is for the project's users, so it stays without a use in the project. `libs` names
/// the libraries of the hosts that it runs in.
pub fn shake(sources: &BTreeMap<String, Vec<u8>>, libs: &[String]) -> Result<BTreeMap<String, Vec<u8>>> {
    with_deep_stack(|| {
        let held = sources.iter().map(|(path, text)| (format!("{SHAKEN_ROOT}/{path}"), Arc::from(&text[..])));
        let libraries = Libraries::named(SHAKEN_ROOT, libs, &Manifest::default())?;
        let checker = Checker::new(SHAKEN_ROOT.to_string(), libraries, Some(held.collect()));
        let own = checker.check_own();
        let mut removed: HashMap<u32, HashSet<NodeId>> = HashMap::new();
        for reachable in checker.unreached(&own, true).0 {
            let definition = &reachable.definition;
            removed.entry(definition.file.id).or_default().insert(definition.statement);
        }
        let mut out = BTreeMap::new();
        for file in &own {
            let path = checker.below_root(&file.path);
            if let Some(problem) = file.tree().errors.first() {
                bail!("{path}:{}: {}", problem.span.line, String::from_utf8_lossy(&problem.message));
            }
            let statements = removed.remove(&file.id).unwrap_or_default();
            out.insert(path.to_string(), without(file.tree(), &statements));
        }
        match checker.failed() {
            Some(error) => Err(error),
            None => Ok(out),
        }
    })
}
