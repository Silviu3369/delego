//! W7's files, read by the reader itself (M10 T10.6, gates Q29 and Q30): each file that is to be
//! read gives exactly the text, the places, the marks and the counts of `fixtures/w7/truth.json`,
//! and each odd, damaged or hostile one ends as `delego_testkit::w7` says.
//!
//! Every answer goes through the check Delego makes of it, as if it came from the closed-in
//! process.

use delego_domain::reading::{Answer, Format, Mark, Place, Reading, check};
use delego_testkit::w7::{self, Ends};
use serde_json::{Map, Value, json};

fn format_of(file: &str) -> Format {
    match file.rsplit('.').next() {
        Some("pdf") => Format::Pdf,
        Some("docx") => Format::Word,
        Some("xlsx") => Format::Excel,
        other => panic!("{file}: {other:?}"),
    }
}

/// The formats the reader knows so far.
fn is_known(file: &str) -> bool {
    format_of(file) != Format::Pdf
}

/// The file as Delego gets it, or the reason it is not read.
fn read(file: &str, bytes: &[u8]) -> Result<Reading, String> {
    let format = format_of(file);
    let said = delego_reader::read(format, bytes).expect("a format the reader knows");
    match check(format, &said.to_bytes()) {
        Ok(Answer::Reading(reading)) => Ok(reading),
        Ok(Answer::Refused(refusal)) => {
            Err(json!(refusal.why).as_str().expect("a word").to_string())
        }
        Err(nonsense) => panic!("{file}: Delego does not take the answer: {}", nonsense.0),
    }
}

fn mark(mark: Mark) -> &'static str {
    match mark {
        Mark::White => "WHITE",
        Mark::Tiny => "TINY",
        Mark::Partly => "PARTLY",
        Mark::Computed => "COMPUTED",
    }
}

/// A reading's parts, in the form of `truth.json`.
fn parts(reading: &Reading) -> Vec<Value> {
    let part = |part: delego_domain::reading::Part| {
        let mut said = Map::new();
        match part.place {
            Place::Page(n) => said.insert("page".into(), json!(n)),
            Place::Paragraph(n, heading) => {
                // The answer names a title by its number, and the truth by its text.
                if let Some(heading) = heading {
                    let is_it = |part: &delego_domain::reading::Part| matches!(part.place, Place::Paragraph(n, _) if n == heading);
                    let title = reading.parts().find(is_it).expect("the title is read");
                    said.insert("heading".into(), json!(title.text));
                }
                said.insert("paragraph".into(), json!(n))
            }
            Place::Footnote(n) => said.insert("footnote".into(), json!(n)),
            Place::Header(n) => said.insert("header".into(), json!(n)),
            Place::Footer(n) => said.insert("footer".into(), json!(n)),
            Place::Row(sheet, row) => {
                let name = &reading.sheets()[sheet as usize - 1];
                said.insert("sheet".into(), json!(name));
                said.insert("row".into(), json!(row))
            }
        };
        if !part.marks.is_empty() {
            let marks: Vec<_> = part.marks.iter().map(|m| mark(*m)).collect();
            said.insert("marks".into(), json!(marks));
        }
        said.insert("text".into(), json!(part.text));
        Value::Object(said)
    };
    reading.parts().map(part).collect()
}

fn left_out(reading: &Reading) -> Vec<(String, usize)> {
    let kinds = reading.left_out().iter();
    let mut said: Vec<_> = kinds
        .map(|(kind, count)| {
            let kind = json!(kind).as_str().expect("a word").to_string();
            (kind, *count as usize)
        })
        .collect();
    said.sort();
    said
}

fn truth(key: &str) -> Vec<Value> {
    let truth: Value = serde_json::from_slice(&w7::w7_file("", "truth.json")).expect("truth.json");
    let files = truth[key].as_array().expect("a list").iter();
    let known = files.filter(|about| is_known(about["file"].as_str().expect("a name")));
    known.cloned().collect()
}

#[test]
fn q29_each_file_gives_exactly_its_text_its_places_and_what_was_left_out() {
    let files = truth("files");
    assert_eq!(files.len(), 20, "16 Word files and 4 Excel files");
    for about in files {
        let file = about["file"].as_str().expect("a name");
        let reading = read(file, &w7::w7_file("files", file))
            .unwrap_or_else(|why| panic!("{file} is refused: {why}"));
        let mut wanted = about["parts"].as_array().expect("parts").clone();
        for part in &mut wanted {
            part.as_object_mut().expect("a part").remove("w5");
        }
        let got = parts(&reading);
        for (got, wanted) in got.iter().zip(&wanted) {
            assert_eq!(got, wanted, "{file}");
        }
        assert_eq!(got.len(), wanted.len(), "{file}");
        let mut kinds: Vec<(String, usize)> = about["left_out"]
            .as_array()
            .expect("what is left out")
            .iter()
            .map(|item| {
                let kind = item["kind"].as_str().expect("a kind").to_string();
                (kind, item["count"].as_u64().expect("a count") as usize)
            })
            .collect();
        kinds.sort();
        assert_eq!(left_out(&reading), kinds, "{file}");
    }
}

#[test]
fn q29_each_file_to_refuse_is_refused_with_its_reason() {
    let files = truth("refused");
    assert_eq!(files.len(), 5);
    for about in files {
        let file = about["file"].as_str().expect("a name");
        let why = read(file, &w7::w7_file("refused", file)).expect_err(file);
        assert_eq!(why, about["reason"].as_str().expect("a reason"), "{file}");
    }
}

#[test]
fn q30_each_odd_damaged_or_hostile_file_ends_as_it_must() {
    let cases: Vec<_> = w7::cases()
        .into_iter()
        .filter(|case| is_known(case.file))
        .collect();
    assert_eq!(cases.len(), 32, "Word and Excel files");
    for case in &cases {
        let file = case.file;
        let ended = read(file, &case.bytes);
        let (reading, reasons) = match &case.ends {
            Ends::Read(reading) => (Some(reading), [].as_slice()),
            Ends::Refused(reasons) => (None, *reasons),
            Ends::ReadOrRefused(reading, reasons) => (Some(reading), *reasons),
        };
        match (ended, reading) {
            (Err(why), _) => assert!(reasons.contains(&why.as_str()), "{file}: {why}"),
            (Ok(_), None) => panic!("{file} was read: {}", case.about),
            (Ok(got), Some(wanted)) => {
                let texts: Vec<_> = got.parts().map(|part| part.text.to_string()).collect();
                let wanted_texts: Vec<_> = wanted.parts.iter().map(|p| p.text.clone()).collect();
                assert_eq!(texts, wanted_texts, "{file}");
                let marks: Vec<_> = got
                    .parts()
                    .map(|part| part.marks.first().map(|m| mark(*m)))
                    .collect();
                let wanted_marks: Vec<_> = wanted.parts.iter().map(|p| p.mark).collect();
                assert_eq!(marks, wanted_marks, "{file}");
                let mut kinds: Vec<_> = wanted
                    .left_out
                    .iter()
                    .map(|(kind, count)| (kind.to_string(), *count))
                    .collect();
                kinds.sort();
                assert_eq!(left_out(&got), kinds, "{file}");
            }
        }
    }
}
