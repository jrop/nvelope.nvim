//! What `nvl` downloads arrives in an archive.
use nvelope::download::unpack;
use nvelope::files::TemporaryFolder;
use std::io::{Cursor, Write};
use zip::write::SimpleFileOptions;

#[test]
fn a_compressed_zip_gives_its_files_back() {
    let text = "a line that repeats\n".repeat(1000);
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    archive.start_file("nvim/bin/readme.txt", options).unwrap();
    archive.write_all(text.as_bytes()).unwrap();
    let content = archive.finish().unwrap().into_inner();
    assert!(content.len() < text.len() / 10);

    let folder = TemporaryFolder::new().unwrap();
    unpack("nvim.zip", &content, &folder.0).unwrap();
    assert_eq!(std::fs::read_to_string(folder.0.join("nvim/bin/readme.txt")).unwrap(), text);
}
