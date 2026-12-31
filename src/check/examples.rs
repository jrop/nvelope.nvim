//! Checks the Lua blocks of Markdown files. The mark after `lua` on the first line of a block
//! says how: `check` checks it as a source of its own, `nocheck` skips it, and without a mark
//! only its syntax has to be right.
use super::disable::codes_at;
use super::finding::{Code, Finding};
use super::program::File;
use super::{Checker, Keeper, Report, syntax_errors};
use crate::parser::{Tree, parse};
use crate::{Result, files, in_parallel};
use std::path::Path;

/// A Lua block of a Markdown file.
struct Example {
    /// The whole file with blanks in place of all that is not in the block, so that each piece
    /// of code is at its place in the file.
    tree: Tree,
    is_checked: bool,
}

/// The first line of a fenced block: its mark, such as three backquotes, and what follows it.
fn opening(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    let mark = line.chars().next().filter(|mark| matches!(mark, '`' | '~'))?;
    let info = line.trim_start_matches(mark);
    let fence = &line[..line.len() - info.len()];
    (fence.len() >= 3 && !(mark == '`' && info.contains('`'))).then_some((fence, info))
}

fn blank(line: &str) -> String {
    line.bytes().map(|byte| if matches!(byte, b'\n' | b'\r') { char::from(byte) } else { ' ' }).collect()
}

/// Reads a block as a program, or else as an expression, such as the table that a plugin manager
/// takes. A block that is neither is what its first error comes later as. `fence` is where the
/// blanks of its opening line start.
fn parse_block(program: String, fence: usize) -> Tree {
    const RETURN: &str = "return";
    let as_program = parse(program.as_bytes());
    let Some(error) = as_program.errors.first() else { return as_program };
    // The opening line has room for this word, because "```lua" is as long.
    let mut expression = program;
    expression.replace_range(fence..fence + RETURN.len(), RETURN);
    let as_expression = parse(expression.as_bytes());
    let is_expression = as_expression.errors.first().is_none_or(|other| other.span.start > error.span.start);
    if is_expression { as_expression } else { as_program }
}

/// The Lua blocks of a Markdown file, except those with `nocheck`.
fn blocks(markdown: &str) -> Vec<Example> {
    let mut out = Vec::new();
    let mut blanked = String::new();
    let mut lines = markdown.split_inclusive('\n');
    while let Some(line) = lines.next() {
        let start = blanked.len() + line.len() - line.trim_start().len();
        blanked += &blank(line);
        let Some((fence, info)) = opening(line) else { continue };
        let mut text = blanked.clone();
        for line in lines.by_ref() {
            blanked += &blank(line);
            let line_end = line.trim();
            if line_end.starts_with(fence) && line_end.trim_start_matches(&fence[..1]).is_empty() {
                break;
            }
            text += line;
        }
        let mut words = info.split_whitespace();
        let is_lua = words.next() == Some("lua");
        let marks: Vec<&str> = words.collect();
        if is_lua && !marks.contains(&"nocheck") {
            out.push(Example { tree: parse_block(text, start), is_checked: marks.contains(&"check") });
        }
    }
    out
}

impl Checker {
    /// What is wrong with a block that the checker holds in place of the Markdown file `path`.
    fn check_example(&self, path: &str) -> Result<Vec<Finding>> {
        let file = self.file(&format!("{}/{path}", self.root));
        if file.tree().errors.is_empty() {
            self.check_file(&file);
        }
        let mut findings = self.findings_of(&file, Vec::new(), true);
        if let Some(error) = self.failed() {
            return Err(error);
        }
        match_expected(&file, &mut findings);
        // An example can define what it never uses.
        findings.retain(|finding| finding.code != Code::UnusedLocal);
        self.finish(&mut findings);
        Ok(findings)
    }
}

/// Removes the findings that a comment such as `-- expect: need-check-nil` names on their line,
/// and reports each name without a finding.
fn match_expected(file: &File, findings: &mut Vec<Finding>) {
    let source = &file.tree().source;
    for comment in file.tree().trivia.iter().filter(|trivia| trivia.kind.is_comment()) {
        let text = String::from_utf8_lossy(&source[comment.span.range()]);
        let Some(after) = text.strip_prefix("--").and_then(|text| text.trim_start().strip_prefix("expect:")) else {
            continue;
        };
        let line = comment.span.line;
        let start = comment.span.start as usize + text.len() - after.trim_start().len();
        for code in codes_at(source, start) {
            let count = findings.len();
            findings.retain(|finding| finding.span.line != line || finding.code.name() != code.name);
            if findings.len() == count {
                let message = format!("no `{}` is on this line", code.name);
                let mut span = comment.span;
                span.column += code.start as u32 - span.start;
                span.start = code.start as u32;
                findings.push(Finding { path: file.path.clone(), span, code: Code::UnmetExpect, message, fix: None });
            }
        }
    }
}

/// Checks the blocks of the project's Markdown files, and adds what it finds to `report`.
pub(super) fn check(root: &Path, keeper: &mut Keeper, report: &mut Report) -> Result<()> {
    let paths = files::own_markdown(root)?;
    let read = in_parallel(&paths, |path| {
        let markdown = files::read(&root.join(path))?.unwrap_or_default();
        let read = blocks(&String::from_utf8_lossy(&markdown)).into_iter().map(|block| {
            let mut errors = Vec::new();
            if !block.is_checked {
                errors = syntax_errors(path, &block.tree);
                errors.iter_mut().for_each(|error| error.message += "; `lua nocheck` skips this block");
            }
            (block, errors)
        });
        Ok(read.collect::<Vec<_>>())
    })?;
    report.files += read.iter().filter(|blocks| !blocks.is_empty()).count();
    for (path, blocks) in paths.iter().zip(read) {
        for (block, errors) in blocks {
            report.findings.extend(errors);
            if block.is_checked {
                keeper.buffers.insert(path.clone(), String::from_utf8_lossy(&block.tree.source).into_owned());
                keeper.is_stale = true;
                report.findings.extend(keeper.ask(|checker| checker.check_example(path))?);
            }
        }
        keeper.buffers.remove(path);
    }
    Ok(())
}
