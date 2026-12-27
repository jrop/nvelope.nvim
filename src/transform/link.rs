//! Links each call that loads a module of the build to its copy there.
use super::{LinkedText, Module, Part};
use crate::literal;
use std::collections::BTreeSet;

/// The linked text, and the ids of the modules that it loads.
pub fn link(module: &Module) -> (LinkedText, BTreeSet<String>) {
    let tree = module.tree;
    let (mut sites, mut links) = (Vec::new(), BTreeSet::new());
    for (call, found) in &module.requires().calls {
        let Some(id) = &found.module else { continue };
        let Some(key) = module.build.keys_by_id.get(id) else { continue };
        links.insert(id.clone());
        let quoted = String::from_utf8_lossy(&literal::quote(id.as_bytes())).into_owned();
        let arguments = if found.passed.is_some() { "...".to_string() } else { quoted };
        let link = Part::Link { key: key.clone(), arguments };
        sites.push((tree.span(found.passed.unwrap_or(*call)), link, found.passed.is_some()));
    }
    sites.sort_by_key(|(span, ..)| span.start);

    let (mut text, mut copied) = (LinkedText::new(), 0);
    for (span, link, is_passed) in sites {
        let mut before = tree.source[copied..span.start as usize].to_vec();
        // A call over several lines keeps its line breaks, so the lines after it keep
        // their numbers.
        before.extend(tree.text(span).iter().filter(|byte| **byte == b'\n'));
        if is_passed {
            before.extend_from_slice(b"function(...) return ");
        }
        text.extend([Part::Text(before), link]);
        if is_passed {
            text.push(Part::Text(b" end".to_vec()));
        }
        copied = span.end as usize;
    }
    text.push(Part::Text(tree.source[copied..].to_vec()));
    (text, links)
}
