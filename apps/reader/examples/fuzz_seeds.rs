//! Writes W7's Word and Excel files, taken apart as the fuzz target `office` takes them, into the
//! folder it begins from (`apps/reader/fuzz`).

#[path = "../tests/parts/mod.rs"]
mod parts;

use delego_domain::reading::Format;
use std::path::Path;

fn main() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("fuzz/corpus/office");
    std::fs::create_dir_all(&corpus).expect("the folder");
    let mut count = 0;
    for (first, format) in [(2u8, Format::Word), (3, Format::Excel)] {
        for file in parts::office_files(format) {
            let mut seed = vec![first];
            for (name, text) in &file.parts {
                if seed.len() > 1 {
                    seed.push(0xFF);
                }
                seed.extend(name.as_bytes());
                seed.push(b'\n');
                seed.extend(text);
            }
            std::fs::write(corpus.join(&file.file), seed).expect("a seed");
            count += 1;
        }
    }
    println!("{count} seeds in {}", corpus.display());
}
