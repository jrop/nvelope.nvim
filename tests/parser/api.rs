use nvelope::parser::{Edit, apply_edits, lower, parse, pretty};

fn edit(start: u32, end: u32, text: &str) -> Edit {
    Edit { start, end, text: text.into() }
}

fn applied(source: &str, edits: &[Edit]) -> String {
    String::from_utf8(apply_edits(source.as_bytes(), edits)).unwrap()
}

#[test]
fn replaces_a_nodes_span_with_new_text() {
    assert_eq!(applied("local x = old_name + 1", &[edit(10, 18, "new_name")]), "local x = new_name + 1");
}

#[test]
fn reads_every_offset_from_the_original_source_whatever_the_order_of_the_edits() {
    let edits = [edit(6, 8, "third"), edit(0, 2, "first"), edit(3, 5, "second")];
    assert_eq!(applied("aa bb cc", &edits), "first second third");
}

#[test]
#[should_panic(expected = "edits overlap: bytes 0-3 and 2-4")]
fn raises_on_edits_that_overlap_naming_both_ranges() {
    applied("abcdef", &[edit(0, 3, "x"), edit(2, 4, "y")]);
}

#[test]
fn inserts_before_a_replacement_at_the_same_byte_keeping_the_order_of_the_inserts() {
    assert_eq!(applied("ab", &[edit(1, 2, "X"), edit(1, 1, "1"), edit(1, 1, "2")]), "a12X");
}

#[test]
fn lowers_and_lays_out_a_source() {
    let lowered = lower(parse(b"local  x = 1 && 2")).unwrap();
    assert_eq!(pretty(&lowered.source).unwrap(), b"local x = 1 and 2\n");
}
