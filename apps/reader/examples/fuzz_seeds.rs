//! Writes W7's files, taken apart as the fuzz targets `office` and `pdf` take them, into the folders
//! they begin from (`apps/reader/fuzz`).

#[path = "../tests/parts/mod.rs"]
mod parts;

use delego_domain::reading::Format;
use std::path::{Path, PathBuf};

fn main() {
    office();
    pdf();
}

fn folder(name: &str) -> PathBuf {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("fuzz/corpus");
    std::fs::create_dir_all(corpus.join(name)).expect("the folder");
    corpus.join(name)
}

fn pdf() {
    let corpus = folder("pdf");
    let files = parts::pdfs();
    for file in &files {
        let own = [&[2], file.objects.join(&b"\nendobj\n"[..]).as_slice()].concat();
        // Large files, and those made to be slow, would leave no time for anything else.
        let is_slow = ["forms-doubling.pdf", "spaces.pdf"].contains(&file.file.as_str());
        if own.len() < 60_000 && !is_slow {
            std::fs::write(corpus.join(&file.file), own).expect("a seed");
        }
        let whole = [&[0], parts::together(&file.objects).as_slice()].concat();
        if whole.len() < 10_000 && !is_slow {
            std::fs::write(corpus.join(format!("whole-{}", file.file)), whole).expect("a seed");
        }
        // What each page draws, on its own.
        let draws = |object: &&Vec<u8>| parts::find(object, b" Tf").is_some();
        for (nth, object) in file.objects.iter().filter(draws).enumerate() {
            let Some(begins) = parts::find(object, b"stream\n") else {
                continue;
            };
            let data = &object[begins + 7..];
            let data = data.strip_suffix(b"\nendstream").unwrap_or(data);
            let own = [&[1], data].concat();
            std::fs::write(corpus.join(format!("page-{nth}-{}", file.file)), own).expect("a seed");
        }
    }
    println!("{} PDFs in {}", files.len(), corpus.display());
}

fn office() {
    let corpus = folder("office");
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
