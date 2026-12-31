//! Applies the edits that findings carry.
use super::finding::Finding;
use crate::parser::{Edit, apply_edits, pretty};
use crate::{Error, Result, files};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The text of a file after a fix, which can be empty, and formatted.
pub fn fixed(path: &str, source: &[u8], fix: &[Edit]) -> Result<Vec<u8>> {
    let failed = |message: Vec<u8>| Error(format!("{path}:{}", String::from_utf8_lossy(&message)));
    pretty(&apply_edits(source, fix)).map_err(failed)
}

/// Fixes what it can in the project's hand-written files, and formats each file that it
/// changes. Two fixes that change the same code do not fit together, so the second one waits
/// for the next call. Returns how many findings it fixed.
pub fn apply(root: &Path, findings: &[Finding]) -> Result<usize> {
    let writable: BTreeSet<String> = files::hand_written(root)?.into_iter().collect();
    let mut by_path: BTreeMap<&str, Vec<Edit>> = BTreeMap::new();
    let mut taken: BTreeSet<(&str, u32)> = BTreeSet::new();
    let mut count = 0;
    for finding in findings.iter().filter(|finding| !finding.code.needs_judgment()) {
        let path = &*finding.path;
        let Some(fix) = finding.fix.as_ref().filter(|_| writable.contains(path)) else { continue };
        if fix.iter().any(|edit| taken.contains(&(path, edit.start))) {
            continue;
        }
        taken.extend(fix.iter().map(|edit| (path, edit.start)));
        by_path.entry(path).or_default().extend(fix.iter().cloned());
        count += 1;
    }
    for (path, edits) in by_path {
        let full = root.join(path);
        let source = files::read(&full)?.ok_or_else(|| Error(format!("cannot read {path}")))?;
        files::write(&full, &fixed(path, &source, &edits)?)?;
    }
    Ok(count)
}
