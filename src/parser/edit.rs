/// Replaces the bytes from `start` up to `end` with `text`. An edit whose `end` is
/// its `start` inserts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub start: u32,
    pub end: u32,
    pub text: Vec<u8>,
}

/// Every offset is about the original source, whatever the order of the edits. An
/// insert goes before a replacement at the same byte. Panics when edits overlap,
/// because one of them would get lost.
pub fn apply_edits(source: &[u8], edits: &[Edit]) -> Vec<u8> {
    let mut sorted: Vec<&Edit> = edits.iter().collect();
    sorted.sort_by_key(|edit| (edit.start, edit.end));
    let mut out = Vec::with_capacity(source.len());
    let mut from = 0;
    for (i, edit) in sorted.iter().enumerate() {
        if let Some(last) = i.checked_sub(1).map(|i| sorted[i]).filter(|last| edit.start < last.end) {
            panic!("edits overlap: bytes {}-{} and {}-{}", last.start, last.end, edit.start, edit.end);
        }
        out.extend_from_slice(&source[from..edit.start as usize]);
        out.extend_from_slice(&edit.text);
        from = edit.end as usize;
    }
    out.extend_from_slice(&source[from..]);
    out
}
