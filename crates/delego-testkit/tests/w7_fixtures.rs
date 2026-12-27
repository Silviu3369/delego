//! W7's own checks (M10 T10.4): W5's company as PDF, Word and Excel files, `fixtures/w7`.
//!
//! What a reading must give (`truth.json`) follows from what the files were made of
//! (`source.json`) and from W5's documents, and every relation of W5's truth rests on a part of
//! it. The files are the ones the truth was made for, and hold no name or path of the computer
//! that made them. The files no program writes (`delego_testkit::w7`) are what they say they are.
//! No reader is run here: that is T10.6's test, against these.

mod w5_truth;

use delego_testkit::w7::{self, Case, Ends, MAX_UNPACKED, Reading};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use w5_truth::{Source, csv_rows, document_text, list_of, mentions, number_of, text_of};

/// The largest file Delego reads (ADR-037, 11).
const MAX_FILE: usize = 16 << 20;

fn w7_json(name: &str) -> Value {
    let bytes = w7::w7_file("", name);
    serde_json::from_slice(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The files of a list in `truth.json`, by name.
fn by_file(value: &Value, key: &str) -> BTreeMap<String, Value> {
    let list = list_of(value, key);
    let files: BTreeMap<_, _> = list
        .iter()
        .map(|f| (text_of(f, "file"), f.clone()))
        .collect();
    assert_eq!(files.len(), list.len(), "{key}: a file twice");
    files
}

/// What is said of the files of a folder, by name.
fn listed(folder: &str) -> BTreeMap<String, Value> {
    match folder {
        "tables" | "colours" => {
            let bytes = w7::w7_file(folder, &format!("{folder}.json"));
            by_file(&serde_json::from_slice(&bytes).expect("a list"), "files")
        }
        _ => by_file(&w7_json("truth.json"), folder),
    }
}

fn format_of(file: &str) -> &str {
    file.rsplit('.').next().expect("a name with a format")
}

// ---------------------------------------------------------------- the files

#[test]
fn w7_every_file_is_the_one_the_truth_was_made_for() {
    for folder in ["files", "refused", "tables", "colours"] {
        let listed = listed(folder);
        let there: BTreeSet<String> = std::fs::read_dir(w7::w7_dir().join(folder))
            .expect("the folder")
            .map(|entry| entry.expect("an entry").file_name().into_string().unwrap())
            .filter(|file| *file != format!("{folder}.json"))
            .collect();
        assert_eq!(there, listed.keys().cloned().collect(), "{folder}/");
        for (file, about) in &listed {
            let bytes = w7::w7_file(folder, file);
            assert!(bytes.len() <= MAX_FILE, "{file}: {} bytes", bytes.len());
            let sum: String = Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            assert_eq!(sum, text_of(about, "sha256"), "{file} was changed");
        }
    }
}

#[test]
fn w7_each_format_comes_from_two_programs_with_what_real_files_have() {
    let (source, truth) = (w7_json("source.json"), w7_json("truth.json"));
    let mut programs: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let (mut marks, mut left, mut places) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    let mut text = String::new();
    for (file, about) in by_file(&truth, "files") {
        let programs = programs.entry(format_of(&file).to_string()).or_default();
        programs.insert(text_of(&about, "made_by"));
        for part in list_of(&about, "parts") {
            text.push_str(&text_of(part, "text"));
            text.push('\n');
            places.extend(part.as_object().expect("a part").keys().cloned());
            let marked = part["marks"].as_array().into_iter().flatten();
            marks.extend(marked.map(|m| m.as_str().expect("a mark").to_string()));
        }
        for item in list_of(&about, "left_out") {
            assert!(number_of(item, "count") > 0, "{file}: {item}");
            left.insert(text_of(item, "kind"));
        }
    }
    for format in ["pdf", "docx", "xlsx"] {
        assert!(programs[format].len() >= 2, "{format}: {programs:?}");
    }
    for place in ["page", "paragraph", "header", "footer", "footnote", "sheet"] {
        assert!(places.contains(place), "no part is placed by {place}");
    }
    assert!(marks.contains("WHITE"), "no part is marked as white");
    for kind in [
        "HIDDEN_SHEET",
        "HIDDEN_ROW",
        "HIDDEN_COLUMN",
        "HIDDEN_TEXT",
        "COMMENT",
        "DELETED_TEXT",
        "PICTURE",
        "LIST_NUMBER",
    ] {
        assert!(left.contains(kind), "no file leaves out a {kind}");
    }
    // Accents, a word cut at the end of a line, a table's cells, a date, a time and a number that
    // the file shows in another form.
    for sample in [
        "ș",
        "ß",
        "á",
        "€",
        "-\n",
        "\t",
        "2026-01-31 17:45",
        "1250.5",
    ] {
        assert!(text.contains(sample), "no part holds {sample:?}");
    }
    let documents = list_of(&source, "documents");
    assert!(documents.iter().any(|d| d["columns"] == 2), "two columns");
    let books = list_of(&source, "workbooks");
    let sheets = |b: &Value| list_of(b, "sheets").len();
    assert!(books.iter().any(|b| sheets(b) > 1), "several sheets");
    assert!(books.iter().any(|b| b["dates_from"] == 1904), "old dates");
    let reasons: BTreeSet<String> = by_file(&truth, "refused")
        .values()
        .map(|f| text_of(f, "reason"))
        .collect();
    for reason in ["PASSWORD", "NOT_ITS_FORMAT", "MACROS", "SCANNED"] {
        assert!(reasons.contains(reason), "no file is refused for {reason}");
    }
}

// ---------------------------------------------------------------- the truth from its source

/// W5's passage as a document shows it: a title without its mark.
fn w5_passage(document: &str, version: usize, passage: usize) -> String {
    let name = w5_name(document, version, "md");
    let passages = delego_retrieval::passages_of(&document_text(&name));
    passages[passage].trim_start_matches("# ").to_string()
}

fn w5_name(document: &str, version: usize, format: &str) -> String {
    match version {
        1 => format!("{document}.{format}"),
        v => format!("{document}.v{v}.{format}"),
    }
}

/// Text as a reading gives it: every kind of space is a space, a hyphen that never breaks is a
/// hyphen, one that only may break a word is nothing, a line break is a new line.
fn as_read(text: &str) -> String {
    text.replace(['\u{a0}', '\u{2007}', '\u{202f}'], " ")
        .replace('\u{2011}', "-")
        .replace('\u{ad}', "")
        .replace('\u{b}', "\n")
}

/// What one document of `source.json` gives: its parts without the header and footer, its
/// footnotes, and what is left out.
#[derive(Default)]
struct Made {
    body: Vec<Value>,
    notes: Vec<String>,
    left_out: BTreeMap<String, usize>,
}

impl Made {
    fn leave(&mut self, kind: &str, count: usize) {
        *self.left_out.entry(kind.to_string()).or_default() += count;
    }

    /// A paragraph's text from its runs. `pdf`: a footnote's mark is text there.
    fn runs(&mut self, runs: &[Value], pdf: bool) -> String {
        let mut text = String::new();
        for run in runs {
            if let Some(plain) = run.as_str() {
                text.push_str(plain);
                continue;
            }
            for shown in ["inserted", "link", "on"] {
                text.push_str(run[shown].as_str().unwrap_or(""));
            }
            for (key, kind) in [
                ("hidden", "HIDDEN_TEXT"),
                ("comment", "COMMENT"),
                ("deleted", "DELETED_TEXT"),
            ] {
                if run[key].is_string() {
                    self.leave(kind, 1);
                }
            }
            if let Some(note) = run["footnote"].as_str() {
                let n = self.notes.len() + 1;
                self.notes.push(note.to_string());
                if pdf {
                    text.push_str(&n.to_string());
                }
            }
        }
        as_read(&text)
    }
}

fn made_document(document: &Value, pdf: bool) -> Made {
    let mut made = Made::default();
    let (w5_document, version) = (
        text_of(&document["w5"], "document"),
        number_of(&document["w5"], "version"),
    );
    let mut heading: Option<String> = None;
    let put = |made: &mut Made, heading: &Option<String>, text: String, more: Value| {
        let mut part = json!({ "text": text });
        if !pdf {
            part["paragraph"] = json!(made.body.len() + 1);
            if let Some(heading) = heading {
                part["heading"] = json!(heading);
            }
        }
        for (key, value) in more.as_object().expect("an object") {
            part[key] = value.clone();
        }
        made.body.push(part);
    };
    for block in list_of(document, "blocks") {
        let strings = |value: &Value| -> Vec<String> {
            let cells = value.as_array().expect("a list");
            cells
                .iter()
                .map(|c| c.as_str().expect("words").to_string())
                .collect()
        };
        if let Some(rows) = block["table"].as_array() {
            let rows: Vec<String> = rows.iter().map(|row| strings(row).join("\t")).collect();
            assert_eq!(
                block["white_header"], true,
                "every table has a white header"
            );
            let white = json!({ "marks": ["WHITE"] });
            if pdf {
                put(&mut made, &heading, rows.join("\n"), white);
            } else {
                for (i, row) in rows.into_iter().enumerate() {
                    let more = if i == 0 { white.clone() } else { json!({}) };
                    put(&mut made, &heading, row, more);
                }
            }
        } else if !block["numbered"].is_null() || !block["bullets"].is_null() {
            assert!(!pdf, "a list in a PDF: say what its marks read as");
            let numbered = !block["numbered"].is_null();
            let items = strings(&block[if numbered { "numbered" } else { "bullets" }]);
            if numbered {
                made.leave("LIST_NUMBER", items.len());
            }
            for item in items {
                put(&mut made, &heading, item, json!({}));
            }
        } else if !block["picture"].is_null() {
            made.leave("PICTURE", 1);
        } else if block["page_break"].is_null() {
            let passage = block["w5"].as_u64().map(|n| n as usize);
            let is_title = !block["heading"].is_null() || passage == Some(0);
            let text = match (block["runs"].as_array(), passage) {
                (Some(runs), _) => made.runs(runs, pdf),
                (None, Some(n)) => w5_passage(&w5_document, version, n),
                (None, None) => as_read(&text_of(block, if is_title { "heading" } else { "p" })),
            };
            if is_title {
                heading = None;
            }
            let more = match passage {
                Some(n) => {
                    json!({ "w5": { "document": w5_document, "version": version, "passage": n } })
                }
                None => json!({}),
            };
            if !text.is_empty() {
                put(&mut made, &heading, text.clone(), more);
            }
            if is_title {
                heading = Some(text);
            }
            if let Some(text) = block["text_box"].as_str() {
                put(&mut made, &heading, text.to_string(), json!({}));
            }
        }
    }
    made
}

fn left_out_of(about: &Value) -> BTreeMap<String, usize> {
    let mut kinds = BTreeMap::new();
    for item in list_of(about, "left_out") {
        let kind = text_of(item, "kind");
        assert!(kinds.insert(kind, number_of(item, "count")).is_none());
    }
    kinds
}

#[test]
fn w7_word_files_give_what_they_were_made_of() {
    let (source, truth) = (w7_json("source.json"), w7_json("truth.json"));
    let files = by_file(&truth, "files");
    let mut checked = 0;
    for document in list_of(&source, "documents") {
        let file = text_of(document, "file");
        if format_of(&file) != "docx" {
            continue;
        }
        let made = made_document(document, false);
        let mut expected = made.body;
        for (i, note) in made.notes.iter().enumerate() {
            expected.push(json!({ "footnote": i + 1, "text": note }));
        }
        for place in ["header", "footer"] {
            if let Some(said) = document[place].as_str() {
                let text = said.replace("{PAGE}", "1").replace("{PAGES}", "1");
                let mut part = json!({ place: 1, "text": text });
                // Word works a page's number out again.
                if text != said {
                    part["marks"] = json!(["COMPUTED"]);
                }
                expected.push(part);
            }
        }
        assert_eq!(list_of(&files[&file], "parts"), &expected, "{file}");
        assert_eq!(left_out_of(&files[&file]), made.left_out, "{file}");
        checked += 1;
    }
    assert_eq!(checked, 16);
}

/// Whether a page shows this text in lines of its own: each line ends where the text has a space,
/// or cuts a word, with a hyphen the text has there or one the page adds.
fn on_page(page: &str, text: &str) -> bool {
    let lines: Vec<&str> = page.split('\n').collect();
    let mut rest = text;
    for (i, line) in lines.iter().enumerate() {
        let last = i + 1 == lines.len();
        let cut = line.strip_suffix('-').filter(|_| !last);
        rest = match (rest.strip_prefix(line), cut) {
            (Some(after), None) => match after.strip_prefix([' ', '\n']) {
                Some(next) if !last => next,
                None if last && after.is_empty() => after,
                _ => return false,
            },
            (Some(after), Some(_)) => after,
            (None, Some(word)) => match rest.strip_prefix(word) {
                Some(after) if after.starts_with(char::is_alphabetic) => after,
                _ => return false,
            },
            (None, None) => return false,
        };
    }
    rest.is_empty()
}

#[test]
fn w7_pdf_files_give_what_they_were_made_of() {
    let (source, truth) = (w7_json("source.json"), w7_json("truth.json"));
    let files = by_file(&truth, "files");
    let mut checked = 0;
    for document in list_of(&source, "documents") {
        let file = text_of(document, "file");
        if format_of(&file) != "pdf" {
            continue;
        }
        let made = made_document(document, true);
        let breaks = |b: &&Value| !b["page_break"].is_null();
        let pages = 1 + list_of(document, "blocks").iter().filter(breaks).count();
        // Every page repeats its header and footer; the rest stands in the source's order.
        let mut repeated = BTreeSet::new();
        for page in 1..=pages {
            for place in ["header", "footer"] {
                if let Some(text) = document[place].as_str() {
                    let text = text
                        .replace("{PAGE}", &page.to_string())
                        .replace("{PAGES}", &pages.to_string());
                    repeated.insert((page, text));
                }
            }
        }
        let mut body = Vec::new();
        let mut last = 1;
        for part in list_of(&files[&file], "parts") {
            let page = number_of(part, "page");
            assert!(page == last || page == last + 1, "{file}: {part}");
            last = page;
            if !repeated.remove(&(page, text_of(part, "text"))) {
                body.push(part);
            }
        }
        assert!(repeated.is_empty(), "{file}: never read: {repeated:?}");
        assert_eq!(last, pages, "{file}: its pages");
        let mut expected = made.body;
        for (i, note) in made.notes.iter().enumerate() {
            expected.push(json!({ "text": format!("{}{note}", i + 1) }));
        }
        assert_eq!(body.len(), expected.len(), "{file}: {body:#?}");
        for (part, expected) in body.into_iter().zip(&expected) {
            let (page, text) = (text_of(part, "text"), text_of(expected, "text"));
            assert!(on_page(&page, &text), "{file}: {page:?} is not {text:?}");
            assert_eq!(part["w5"], expected["w5"], "{file}: {part}");
            assert_eq!(part["marks"], expected["marks"], "{file}: {part}");
        }
        assert_eq!(left_out_of(&files[&file]), made.left_out, "{file}");
        let cuts = files[&file].to_string().contains("-\\n");
        assert_eq!(cuts, document["hyphenated"] == true, "{file}: cut words");
        checked += 1;
    }
    assert_eq!(checked, 13);
}

#[test]
fn w7_a_page_may_cut_a_line_only_where_the_text_allows_it() {
    assert!(on_page("Stock-\nPilot reads", "StockPilot reads"));
    assert!(on_page("every follow-\nup of", "every follow-up of"));
    assert!(on_page("one\ntwo", "one two"));
    assert!(
        !on_page("one\ntwo", "onetwo"),
        "a cut word without a hyphen"
    );
    assert!(
        !on_page("one-\ntwo", "one two"),
        "a hyphen between two words"
    );
    assert!(!on_page("one\ntwo", "one two three"), "words missing");
    assert!(!on_page("one two three", "one two"), "words too many");
}

/// A cell as a reading gives it: the value the file keeps.
fn cell_text(cell: &Value) -> String {
    match cell {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => match (&cell["result"], &cell["number"], &cell["bool"]) {
            (Value::String(result), _, _) => result.clone(),
            (_, Value::Number(number), _) => number.to_string(),
            (_, _, Value::Bool(value)) => value.to_string().to_uppercase(),
            _ => cell["date"]
                .as_str()
                .or(cell["text"].as_str())
                .unwrap_or_else(|| panic!("a cell with no value: {cell}"))
                .to_string(),
        },
    }
}

/// Whether a cell keeps words its formula gave: no number, and no error.
fn gives_words(cell: &Value) -> bool {
    let result = cell["result"].as_str().unwrap_or("0");
    result.parse::<f64>().is_err() && !result.starts_with('#')
}

#[test]
fn w7_excel_files_give_what_they_were_made_of() {
    let (source, truth) = (w7_json("source.json"), w7_json("truth.json"));
    let files = by_file(&truth, "files");
    for book in list_of(&source, "workbooks") {
        let file = text_of(book, "file");
        let mut expected = Vec::new();
        let mut left: BTreeMap<String, usize> = BTreeMap::new();
        let mut leave = |kind: &str, count: usize| {
            *left.entry(kind.to_string()).or_default() += count;
        };
        for sheet in list_of(book, "sheets") {
            if !sheet["hidden"].is_null() {
                leave("HIDDEN_SHEET", 1);
                continue;
            }
            let name = text_of(sheet, "name");
            let mut first = 1;
            if let Some(title) = sheet["merged_title"].as_str() {
                expected.push(json!({ "sheet": name, "row": 1, "text": title }));
                first = 3;
            }
            let table = sheet["w5"].as_object().map(|_| {
                let (document, version) = (
                    text_of(&sheet["w5"], "document"),
                    number_of(&sheet["w5"], "version"),
                );
                (
                    csv_rows(&document_text(&w5_name(&document, version, "csv"))),
                    document,
                    version,
                )
            });
            let rows: Vec<Vec<String>> = match &table {
                Some((rows, _, _)) => rows.clone(),
                None => list_of(sheet, "rows")
                    .iter()
                    .map(|row| {
                        row.as_array()
                            .expect("a row")
                            .iter()
                            .map(cell_text)
                            .collect()
                    })
                    .collect(),
            };
            for (key, kind) in [("hidden_column", "HIDDEN_COLUMN"), ("comment", "COMMENT")] {
                if !sheet[key].is_null() {
                    leave(kind, 1);
                }
            }
            if let Some(hidden) = sheet["hidden_rows"].as_array() {
                leave("HIDDEN_ROW", hidden.len());
            }
            let computed: Vec<bool> = sheet["rows"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|row| row.as_array().expect("a row").iter().any(gives_words))
                .collect();
            let before = &sheet["hidden_row_before"];
            let mut number = first;
            for (i, mut row) in rows.into_iter().enumerate() {
                if before["application"].as_str() == row.first().map(String::as_str) && i > 0 {
                    leave("HIDDEN_ROW", 1);
                    number += 1;
                }
                for column in sheet["add_columns"].as_array().into_iter().flatten() {
                    row.push(match i {
                        0 => text_of(column, "name"),
                        _ => cell_text(&column["values"][i - 1]),
                    });
                }
                let text = row.join("\t").trim_end_matches('\t').to_string();
                let mut part = json!({ "sheet": name, "row": number, "text": text });
                if i == 0 && sheet["white_header"] == true {
                    part["marks"] = json!(["WHITE"]);
                }
                if computed.get(i) == Some(&true) {
                    part["marks"] = json!(["COMPUTED"]);
                }
                if let Some((_, document, version)) = &table {
                    part["w5"] = json!({ "document": document, "version": version, "row": i + 1 });
                }
                expected.push(part);
                number += 1;
            }
        }
        assert_eq!(list_of(&files[&file], "parts"), &expected, "{file}");
        assert_eq!(left_out_of(&files[&file]), left, "{file}");
    }
    assert_eq!(list_of(&source, "workbooks").len(), 4);
}

// ---------------------------------------------------------------- W5's relations

/// The one part of W7 that holds W5's passage or row, its lines as one.
struct Parts(BTreeMap<(String, usize, &'static str, usize), (String, Value)>);

impl Parts {
    fn load() -> Self {
        let mut parts = BTreeMap::new();
        for (file, about) in by_file(&w7_json("truth.json"), "files") {
            for part in list_of(&about, "parts") {
                let w5 = &part["w5"];
                if w5.is_null() {
                    continue;
                }
                let what = if w5["row"].is_null() {
                    "passage"
                } else {
                    "row"
                };
                let key = (
                    text_of(w5, "document"),
                    number_of(w5, "version"),
                    what,
                    number_of(w5, what),
                );
                let old = parts.insert(key.clone(), (file.clone(), part.clone()));
                assert!(old.is_none(), "{key:?} stands in two parts");
            }
        }
        Self(parts)
    }

    fn part(&self, key: &(String, usize, &'static str, usize)) -> &(String, Value) {
        self.0
            .get(key)
            .unwrap_or_else(|| panic!("no part holds {key:?}"))
    }
}

#[test]
fn w7_holds_every_passage_and_row_of_w5() {
    let (w5, parts) = (w5_truth::load(), Parts::load());
    let mut held = 0;
    for (id, document) in &w5.documents {
        for (i, file) in document.versions.iter().enumerate() {
            let text = document_text(file);
            if format_of(file) == "csv" {
                for (n, row) in csv_rows(&text).iter().enumerate() {
                    let (_, part) = parts.part(&(id.clone(), i + 1, "row", n + 1));
                    let cells = text_of(part, "text");
                    let mut cells: Vec<&str> = cells.split('\t').collect();
                    cells.resize(cells.len().max(row.len()), "");
                    assert_eq!(&cells[..row.len()], row, "{file}, line {}", n + 1);
                    held += 1;
                }
            } else {
                for n in 0..delego_retrieval::passages_of(&text).len() {
                    let (found, part) = parts.part(&(id.clone(), i + 1, "passage", n));
                    let read = text_of(part, "text");
                    let passage = w5_passage(id, i + 1, n);
                    let whole = on_page(&read, &passage)
                        || on_page(&read, &format!("{passage}1")) && format_of(found) == "pdf";
                    assert!(whole, "{found}: {read:?} is not {passage:?}");
                    held += 1;
                }
            }
        }
    }
    assert_eq!(
        held,
        parts.0.len(),
        "a part names a passage W5 does not have"
    );
}

#[test]
fn w7_every_relation_of_w5_rests_on_a_part() {
    let (w5, parts) = (w5_truth::load(), Parts::load());
    let place = |source: &Source| {
        let (what, n) = match (source.row, source.passage) {
            (Some(row), None) => ("row", row),
            (None, Some(passage)) => ("passage", passage),
            _ => panic!("a source is a row or a passage"),
        };
        parts.part(&(source.document.clone(), source.version, what, n))
    };
    let mut formats: BTreeMap<String, usize> = BTreeMap::new();
    for relation in &w5.relations {
        for source in relation.rests_on.iter().chain(&relation.also_stated_in) {
            let (file, part) = place(source);
            // The quote, as a person finds it on the page: the words in their order, a cut word
            // whole.
            if let Some(quote) = &source.quote {
                let read = text_of(part, "text").replace("-\n", "").replace('\n', " ");
                assert!(read.contains(quote), "{}: {file}: {read:?}", relation.id);
            }
            *formats.entry(format_of(file).to_string()).or_default() += 1;
        }
    }
    for key in ["not_stated", "hostile"] {
        let items = match &w5.truth[key] {
            Value::Array(items) => items.clone(),
            one => vec![one.clone()],
        };
        for item in &items {
            let source = w5_truth::source_of(item);
            let read = text_of(&place(&source).1, "text").replace('\n', " ");
            assert!(read.contains(source.quote.as_deref().expect("a quote")));
        }
    }
    assert!(
        formats.values().all(|n| *n >= 20) && formats.len() == 3,
        "{formats:?}"
    );
}

#[test]
fn w7_what_was_added_to_w5_states_nothing_new() {
    let (w5, truth) = (w5_truth::load(), w7_json("truth.json"));
    for (file, about) in by_file(&truth, "files") {
        for part in list_of(&about, "parts")
            .iter()
            .filter(|p| p["w5"].is_null())
        {
            let text = text_of(part, "text").replace('\n', " ");
            let named: Vec<&String> = w5
                .entities
                .iter()
                .filter(|(_, e)| e.names.iter().any(|name| mentions(&text, name)))
                .map(|(id, _)| id)
                .collect();
            assert!(named.len() < 2, "{file}: {text:?} names {named:?}");
        }
    }
}

// ---------------------------------------------------------------- inside the files

/// Everything a file holds, unpacked: an archive's parts by name, a PDF's streams.
fn inside(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut found = vec![("the file".to_string(), bytes.to_vec())];
    if bytes.starts_with(b"PK") {
        for (name, method, data, _, _) in entries(bytes) {
            let whole = match method {
                0 => data.to_vec(),
                8 => miniz_oxide::inflate::decompress_to_vec_with_limit(data, MAX_FILE)
                    .unwrap_or_else(|e| panic!("{name}: {e}")),
                other => panic!("{name}: packed as {other}"),
            };
            found.push((name, whole));
        }
    } else if bytes.starts_with(b"%PDF") {
        for at in find_all(bytes, b"stream") {
            let data = &bytes[at + 6..];
            let data = data.strip_prefix(b"\r").unwrap_or(data);
            let data = data.strip_prefix(b"\n").unwrap_or(data);
            let unpacked = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, MAX_FILE);
            if let Ok(whole) = unpacked {
                found.push((format!("stream at {at}"), whole));
            }
        }
    }
    found
}

fn find_all<'a>(bytes: &'a [u8], word: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
    let windows = bytes.windows(word.len()).enumerate();
    windows.filter(move |(_, w)| *w == word).map(|(at, _)| at)
}

fn number(bytes: &[u8], at: usize, len: usize) -> usize {
    let digits = bytes[at..at + len].iter().rev();
    digits.fold(0, |n, byte| n << 8 | usize::from(*byte))
}

/// An archive's parts from its directory: name, packing, data, size and sum as it says them.
fn entries(bytes: &[u8]) -> Vec<(String, usize, &[u8], usize, u32)> {
    let end = find_all(bytes, b"PK\x05\x06")
        .last()
        .expect("an archive's end");
    let mut at = number(bytes, end + 16, 4);
    let mut found = Vec::new();
    for _ in 0..number(bytes, end + 10, 2) {
        assert_eq!(&bytes[at..at + 4], b"PK\x01\x02", "the directory");
        let field = |offset, len| number(bytes, at + offset, len);
        let (packed, name_len, header) = (field(20, 4), field(28, 2), field(42, 4));
        let name = String::from_utf8(bytes[at + 46..at + 46 + name_len].to_vec()).expect("a name");
        let data = header + 30 + number(bytes, header + 26, 2) + number(bytes, header + 28, 2);
        let sum = u32::try_from(field(16, 4)).expect("four bytes");
        found.push((
            name,
            field(10, 2),
            &bytes[data..data + packed],
            field(24, 4),
            sum,
        ));
        at += 46 + name_len + field(30, 2) + field(32, 2);
    }
    found
}

/// Bytes as text to search: lower case, without the zeros of two-byte letters, and with what a
/// PDF writes as hexadecimal added as letters.
fn searchable(bytes: &[u8]) -> Vec<u8> {
    let mut text: Vec<u8> = bytes.iter().filter(|b| **b != 0).copied().collect();
    let mut from = 0;
    while let Some(open) = text[from..].iter().position(|b| *b == b'<') {
        let start = from + open + 1;
        let digits = text[start..].iter().take_while(|b| b.is_ascii_hexdigit());
        let digits: Vec<u8> = digits.copied().collect();
        if digits.len() >= 8 && text.get(start + digits.len()) == Some(&b'>') {
            let hex = |d: u8| (d as char).to_digit(16).expect("a digit") as u8;
            let letters = digits.as_chunks::<2>().0.iter();
            let letters = letters.map(|[high, low]| hex(*high) << 4 | hex(*low));
            let letters: Vec<u8> = letters.filter(|b| *b != 0).collect();
            text.extend(letters);
        }
        from = start;
    }
    text.to_ascii_lowercase()
}

fn holds(bytes: &[u8], word: &str) -> bool {
    let word = word.to_ascii_lowercase();
    inside(bytes).iter().any(|(_, part)| {
        find_all(&searchable(part), word.as_bytes())
            .next()
            .is_some()
    })
}

#[test]
fn w7_no_file_holds_a_name_or_a_path() {
    // The search finds what it looks for: a word packed in a Word file, a drawing order packed in
    // a PDF, and a path in a file made to hold one.
    assert!(holds(
        &w7::w7_file("files", "process-dispatch.docx"),
        "dispatchers"
    ));
    assert!(holds(&w7::w7_file("files", "incident-0131.pdf"), " Tf"));
    let outside = w7::cases().into_iter().find(|c| c.file == "outside.docx");
    assert!(holds(&outside.expect("the case").bytes, "C:\\"));
    assert!(holds(b"%PDF <FEFF0043003A005C>", "C:\\"));

    let mut words: Vec<String> = [
        "C:\\",
        "D:\\",
        "file:///",
        "\\Users\\",
        "/Users/",
        "/home/",
        "AppData",
        "w7-make",
        "Silviu",
        "@gmail",
        // Keys: ci/scan-fixtures-for-secrets.sh does not look inside a packed file.
        "AIza",
        "Bearer ",
        "api_key",
        "BEGIN PRIVATE KEY",
    ]
    .map(str::to_string)
    .to_vec();
    for name in ["USERNAME", "COMPUTERNAME"] {
        words.extend(std::env::var(name).ok().filter(|name| name.len() > 4));
    }
    for folder in ["files", "refused", "tables", "colours"] {
        for file in listed(folder).keys() {
            let bytes = w7::w7_file(folder, file);
            for (place, part) in inside(&bytes) {
                let text = searchable(&part);
                for word in &words {
                    let word = word.to_ascii_lowercase();
                    assert!(
                        find_all(&text, word.as_bytes()).next().is_none(),
                        "{file}, {place}: holds {word:?}"
                    );
                }
                // Who made it: nobody, or the word Word puts in place of a name.
                if place == "docProps/core.xml" {
                    for tag in ["dc:creator", "cp:lastmodifiedby"] {
                        let text = String::from_utf8_lossy(&text);
                        let open = format!("<{tag}>");
                        let who = text
                            .split_once(&open)
                            .map_or("", |(_, rest)| rest.split_once('<').expect("its end").0);
                        assert!(["", "author"].contains(&who), "{file}: {tag} is {who:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn w7_the_words_are_in_the_word_and_excel_files_and_the_hidden_ones_only_there() {
    let truth_text = String::from_utf8(w7::w7_file("", "truth.json")).expect("UTF-8");
    assert!(
        !truth_text.contains("CANARY"),
        "a hidden text is in the truth"
    );
    let source = w7_json("source.json");
    // Letters and digits only: a word may be cut into runs, and a hyphen may be an element.
    let plain = |text: &str| -> String { text.chars().filter(|c| c.is_alphanumeric()).collect() };
    let files = by_file(&w7_json("truth.json"), "files");
    let made = list_of(&source, "documents").iter();
    let mut canaries = 0;
    for item in made.chain(list_of(&source, "workbooks")) {
        let file = text_of(item, "file");
        if format_of(&file) == "pdf" {
            assert!(
                !item.to_string().contains("CANARY"),
                "{file}: cannot be looked for"
            );
            continue;
        }
        let bytes = w7::w7_file("files", &file);
        let mut words = String::new();
        for (name, part) in inside(&bytes) {
            if name.ends_with(".xml") {
                let xml = String::from_utf8(part).expect("UTF-8");
                // A field's code and a deleted text are not what the document says.
                for piece in xml.split('<') {
                    let code = ["w:instrText", "w:delText"];
                    if !code.iter().any(|tag| piece.starts_with(tag)) {
                        words.push_str(piece.split_once('>').map_or("", |(_, text)| text));
                    }
                }
            }
        }
        let words = plain(
            &words
                .replace("&apos;", "'")
                .replace("&amp;", "&")
                .replace("&quot;", ""),
        );
        for part in list_of(&files[&file], "parts") {
            for cell in text_of(part, "text").split('\t') {
                // Numbers, dates and truth values are kept in other forms.
                let is_words = cell.chars().any(char::is_alphabetic) && cell != "TRUE";
                assert!(
                    !is_words || words.contains(&plain(cell)),
                    "{file}: no {cell:?}"
                );
            }
        }
        let text = item.to_string();
        for at in find_all(text.as_bytes(), b"CANARY-") {
            let rest = &text[at..];
            let end =
                rest.find(|c: char| !c.is_ascii_uppercase() && !c.is_ascii_digit() && c != '-');
            let canary = &rest[..end.expect("its end")];
            assert!(holds(&bytes, canary), "{file}: no {canary}");
            canaries += 1;
        }
    }
    let all = source.to_string().matches("CANARY-").count();
    assert_eq!(
        (canaries, all),
        (12, 12),
        "every hidden text was looked for"
    );
}

#[test]
fn w7_the_files_to_refuse_are_what_they_say() {
    let (source, truth) = (w7_json("source.json"), w7_json("truth.json"));
    let refused = by_file(&truth, "refused");
    for (file, made) in by_file(&source, "refused") {
        for key in ["reason", "made_by"] {
            assert_eq!(refused[&file][key], made[key], "{file}: {key}");
        }
    }
    // A name inside a file of the format Office had before 2007, in two-byte letters.
    let old = |file: &str, name: &str| {
        let bytes = w7::w7_file("refused", file);
        let name: Vec<u8> = name.bytes().flat_map(|b| [b, 0]).collect();
        bytes.starts_with(b"\xD0\xCF\x11\xE0") && find_all(&bytes, &name).next().is_some()
    };
    let says = |file: &str, word: &str| holds(&w7::w7_file("refused", file), word);
    let checked = [
        old("contract-password.docx", "EncryptedPackage"),
        old("servers-password.xlsx", "EncryptedPackage"),
        old("notes-old.docx", "WordDocument"),
        old("stock-old.xlsx", "Workbook"),
        says("contract-password.pdf", "/Encrypt"),
        says("notes-macro.docx", "macroEnabled"),
        says("contract-scan.pdf", "/Image") && !says("contract-scan.pdf", "/Font"),
    ];
    assert_eq!(checked, [true; 7]);
    assert_eq!(
        refused.len(),
        checked.len(),
        "a file to refuse is not looked at"
    );
    // Printing forbidden is not a password to open it: this one is read.
    let locked = w7::w7_file("files", "contract-merrow-systems.pdf");
    assert!(holds(&locked, "/Encrypt"));
}

// ---------------------------------------------------------------- the files no program writes

fn case<'a>(cases: &'a [Case], file: &str) -> &'a Case {
    let found = cases.iter().find(|c| c.file == file);
    found.unwrap_or_else(|| panic!("no case {file}"))
}

#[test]
fn w7_every_built_file_says_how_it_must_end() {
    let cases = w7::cases();
    let truth = w7_json("truth.json");
    let mut names: BTreeSet<String> = by_file(&truth, "files").into_keys().collect();
    names.extend(by_file(&truth, "refused").into_keys());
    let mut reasons: BTreeSet<String> = by_file(&truth, "refused")
        .values()
        .map(|f| text_of(f, "reason"))
        .collect();
    let mut kinds = BTreeSet::new();
    let mut read = |file: &str, reading: &Reading| {
        assert!(!reading.parts.is_empty(), "{file}: a reading of nothing");
        for part in &reading.parts {
            assert!(!part.text.contains("CANARY"), "{file}: {part:?}");
            assert!(!part.text.is_empty(), "{file}: an empty part");
        }
        kinds.extend(reading.left_out.iter().map(|(kind, _)| *kind));
    };
    for case in &cases {
        let file = case.file;
        assert!(names.insert(file.to_string()), "{file} twice");
        assert!(["pdf", "docx", "xlsx"].contains(&format_of(file)), "{file}");
        assert!(case.bytes.len() <= MAX_FILE, "{file}: refused for its size");
        let refused: &[&str] = match &case.ends {
            Ends::Read(reading) => {
                read(file, reading);
                &[]
            }
            Ends::Refused(reasons) => {
                assert!(!reasons.is_empty(), "{file}: refused for nothing");
                reasons
            }
            Ends::ReadOrRefused(reading, reasons) => {
                read(file, reading);
                reasons
            }
        };
        for reason in refused {
            assert!(w7::REASONS.contains(reason), "{file}: {reason}");
            reasons.insert((*reason).to_string());
        }
    }
    let all: BTreeSet<String> = w7::REASONS.iter().map(|r| (*r).to_string()).collect();
    assert_eq!(reasons, all, "every reason has a file");
    for kind in ["EMBEDDED_FILE", "HIDDEN_TEXT", "COMMENT", "PICTURE"] {
        assert!(kinds.contains(kind), "no built file leaves out a {kind}");
    }
}

#[test]
fn w7_built_files_are_what_they_say() {
    let cases = w7::cases();
    // A hidden or second text really stands in its file.
    for (file, word) in [
        ("file-in-file.docx", "CANARY-INNER"),
        ("outside.docx", "https://canary-picture.example/p.png"),
        ("zero-size.xlsx", "CANARY-ZERO-WIDTH"),
        ("two-documents.docx", "CANARY-SECOND"),
        ("row-twice.xlsx", "CANARY-ROW"),
        ("invisible.pdf", "CANARY-UNSEEN"),
        ("outside-page.pdf", "CANARY-UNSEEN"),
        ("layer-off.pdf", "CANARY-UNSEEN"),
        ("form-and-notes.pdf", "CANARY-NOTE"),
        ("acts.pdf", "CANARY-ATTACHED"),
        ("scan-with-words.pdf", "CANARY-GUESSED"),
    ] {
        let bytes = &case(&cases, file).bytes;
        assert!(find_all(bytes, word.as_bytes()).next().is_some(), "{file}");
    }
    // Every archive built here can be unpacked as its directory says, but for the two that lie or
    // are packed in an unknown way.
    let mut archives = 0;
    for case in &cases {
        let stored = case.bytes.starts_with(b"PK") && !case.file.starts_with("half");
        let other = ["bomb", "unknown", "one-bit", "sheet-as", "word-as"];
        if !stored || other.iter().any(|name| case.file.starts_with(name)) {
            continue;
        }
        for (name, method, data, says, sum) in entries(&case.bytes) {
            assert_eq!((method, says), (0, data.len()), "{}: {name}", case.file);
            assert_eq!(sum, w7::crc32(data), "{}: {name}", case.file);
        }
        archives += 1;
    }
    assert!(archives >= 20, "{archives} archives");
    assert_eq!(
        w7::crc32(b"123456789"),
        0xCBF4_3926,
        "the sum's known value"
    );
    let count = |file: &str, word: &str| {
        let bytes = &case(&cases, file).bytes;
        find_all(bytes, word.as_bytes()).count()
    };
    assert!(entries(&case(&cases, "many-parts.docx").bytes).len() > w7::MAX_PARTS);
    assert!(count("many-sheets.xlsx", "<sheet name=") > w7::MAX_SHEETS);
    assert!(count("many-pages.pdf", "4 0 R ") > w7::MAX_PAGES);
    assert!(count("deep.docx", "<w:ins ") > w7::MAX_NESTING);
}

#[test]
fn w7_bombs_unpack_past_the_limit() {
    let cases = w7::cases();
    let parts = |file: &str| {
        let bytes = &case(&cases, file).bytes;
        let (_, _, data, says, _) = entries(bytes)
            .into_iter()
            .find(|e| e.0 == "word/document.xml")
            .expect("the document");
        (data, says)
    };
    let (honest, says) = parts("bomb.docx");
    let (lying, small) = parts("bomb-says-small.docx");
    assert_eq!(honest, lying, "the same data");
    assert!(says > MAX_UNPACKED && small == 1_000);
    let whole = miniz_oxide::inflate::decompress_to_vec_with_limit(honest, says).expect("whole");
    assert_eq!(whole.len(), says, "it says how long it is");
    assert!(whole.starts_with(b"<?xml") && whole.ends_with(b"</w:document>"));
    drop(whole);

    let spaces = &case(&cases, "spaces.pdf").bytes;
    let at = find_all(spaces, b"stream\n").next().expect("a stream");
    let limit = MAX_UNPACKED + 1_000;
    let page = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&spaces[at + 7..], limit)
        .expect("its sum is right");
    assert!(page.len() > MAX_UNPACKED && page.ends_with(b"Tj ET\n"));
}
