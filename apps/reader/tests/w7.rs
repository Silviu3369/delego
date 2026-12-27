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

/// The file as Delego gets it, or the reason it is not read.
fn read(file: &str, bytes: &[u8]) -> Result<Reading, String> {
    let format = format_of(file);
    let said = delego_reader::read(format, bytes);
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
    truth[key].as_array().expect("a list").clone()
}

#[test]
fn q29_each_file_gives_exactly_its_text_its_places_and_what_was_left_out() {
    let files = truth("files");
    assert_eq!(files.len(), 33, "16 Word files, 13 PDFs and 4 Excel files");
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

/// The same tables as three programs print them, with cells of several lines. A program draws a
/// cell's lines one after the other, so the next cell's first line is drawn after the last of them.
#[test]
fn q29_each_cell_of_a_printed_table_is_in_one_piece() {
    let about: Value =
        serde_json::from_slice(&w7::w7_file("tables", "tables.json")).expect("tables.json");
    let list = |key: &str| about[key].as_array().expect("a list").clone();
    let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (tables, rows) = (list("tables").len(), list("rows"));
    let lined = list("tables").iter().filter(|t| t["lines"] == true).count();
    for file in list("files") {
        let file = file["file"].as_str().expect("a name").to_string();
        let reading = read(&file, &w7::w7_file("tables", &file)).expect("a reading");
        assert!(reading.left_out().is_empty(), "{file}");
        assert!(reading.parts().all(|part| part.marks.is_empty()), "{file}");
        let text: Vec<&str> = reading.parts().map(|part| part.text).collect();
        let text = text.join("\n");
        for row in &rows {
            let cells: Vec<&str> = row
                .as_array()
                .expect("a row")
                .iter()
                .filter_map(Value::as_str)
                .collect();
            for cell in &cells {
                let times = words(&text).matches(cell).count();
                assert!(times >= tables, "{file}: {cell:?} {times} times in {text}");
            }
            // A drawn line parts two cells, however little room is beside it.
            let first = cells[3].split(' ').next().expect("a word");
            let side_by_side = format!("{}\t{}\t{first}", cells[1], cells[2]);
            let times = text.matches(&side_by_side).count();
            assert_eq!(times, lined, "{file}: {side_by_side:?} in {text}");
        }
    }
}

/// Boxes whose colours go over into one another, as a browser prints them. It writes a small program
/// for each, and one that looks as if it could fail would refuse a page that every person can read.
#[test]
fn q29_a_page_with_colours_that_go_over_into_one_another_is_read() {
    let about: Value =
        serde_json::from_slice(&w7::w7_file("colours", "colours.json")).expect("colours.json");
    let list = |key: &str| about[key].as_array().expect("a list").clone();
    let lines = list("lines");
    let lines: Vec<&str> = lines.iter().filter_map(Value::as_str).collect();
    for file in list("files") {
        let file = file["file"].as_str().expect("a name").to_string();
        let reading = read(&file, &w7::w7_file("colours", &file)).expect("a reading");
        assert!(reading.left_out().is_empty(), "{file}");
        assert!(reading.parts().all(|part| part.marks.is_empty()), "{file}");
        let text: Vec<&str> = reading.parts().map(|part| part.text).collect();
        assert_eq!(text.join("\n"), lines.join("\n"), "{file}");
    }
}

/// A page that is only a picture does not refuse the file. It is named.
#[test]
fn q29_a_page_that_is_only_a_picture_is_named() {
    let cases = w7::cases();
    let case = cases.iter().find(|case| case.file == "picture-page.pdf");
    let reading = read("picture-page.pdf", &case.expect("built").bytes).expect("read");
    assert_eq!(reading.picture_pages(), [2]);
    // A page with a picture beside its words is no picture page.
    let contract = w7::w7_file("files", "contract-nordvik-hosting.pdf");
    let contract = read("contract-nordvik-hosting.pdf", &contract).expect("read");
    assert!(contract.picture_pages().is_empty());
}

#[test]
fn q29_each_file_to_refuse_is_refused_with_its_reason() {
    let files = truth("refused");
    assert_eq!(files.len(), 7);
    for about in files {
        let file = about["file"].as_str().expect("a name");
        let why = read(file, &w7::w7_file("refused", file)).expect_err(file);
        assert_eq!(why, about["reason"].as_str().expect("a reason"), "{file}");
    }
}

#[test]
fn q30_each_odd_damaged_or_hostile_file_ends_as_it_must() {
    let cases = w7::cases();
    assert_eq!(cases.len(), 56);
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
