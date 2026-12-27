//! What Word shows a person, and what a file hides from them, in small documents built here
//! (M10 T10.6, gates Q29 and Q30). What Word itself makes of each was asked of Word 16
//! (`docs/sources.md`).

use delego_domain::reading::{Answer, Format, LeftOut, Mark, Place, Refusal, Why, check, said};
use delego_testkit::w7::archive;

const XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MAIN: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
/// The vocabularies the tests' parts use, and two no program knows.
const NAMES: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" xmlns:wpg="http://schemas.microsoft.com/office/word/2010/wordprocessingGroup" xmlns:wp14="http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing" xmlns:odd="http://canary.example/odd" xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml" xmlns:late="http://schemas.microsoft.com/office/word/2099/wordml""#;

/// A Word file: its body, and the other parts a test gives it.
#[derive(Default)]
struct Doc {
    body: String,
    /// Each other part: its name under `word/`, its kind of relationship, what its root holds.
    parts: Vec<(&'static str, &'static str, String)>,
    links: String,
    /// It says no more of its styles than the test does.
    is_bare: bool,
}

/// Without these a file has letters of 12 points and a gap below each paragraph. With them, as
/// every file Word writes has them, it has what it says, and here that is letters of 10 points.
const DEFAULTS: &str = "<w:docDefaults><w:rPrDefault/><w:pPrDefault/></w:docDefaults>";

fn doc(body: impl Into<String>) -> Doc {
    Doc {
        body: body.into(),
        ..Doc::default()
    }
}

impl Doc {
    fn part(mut self, name: &'static str, kind: &'static str, holds: impl Into<String>) -> Doc {
        self.parts.push((name, kind, holds.into()));
        self
    }

    fn styles(self, styles: &str) -> Doc {
        self.part("styles.xml", "styles", styles)
    }

    fn archive(&self) -> Vec<u8> {
        archive(&self.parts())
    }

    fn parts(&self) -> Vec<(String, Vec<u8>)> {
        let links = |list: &str| {
            format!(
                r#"{XML}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{list}</Relationships>"#
            )
        };
        let link = |id: &str, kind: &str, target: &str| {
            format!(r#"<Relationship Id="{id}" Type="{REL}/{kind}" Target="{target}"/>"#)
        };
        let mut parts = vec![
            (
                "[Content_Types].xml".to_string(),
                format!(
                    r#"{XML}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#
                ),
            ),
            (
                "_rels/.rels".to_string(),
                links(&link("r", "officeDocument", "word/document.xml")),
            ),
            (
                "word/document.xml".to_string(),
                format!(
                    "{XML}<w:document {NAMES}><w:body>{}</w:body></w:document>",
                    self.body
                ),
            ),
        ];
        let mut listed = self.links.clone();
        let mut others = self.parts.clone();
        match others.iter_mut().find(|part| part.1 == "styles") {
            _ if self.is_bare => {}
            Some(own) if own.2.contains("<w:docDefaults") => {}
            Some(own) => own.2.insert_str(0, DEFAULTS),
            None => others.push(("styles.xml", "styles", DEFAULTS.to_string())),
        }
        for (name, kind, holds) in &others {
            let root = match *kind {
                "header" => "w:hdr",
                "footer" => "w:ftr",
                "theme" => "a:theme",
                "fontTable" => "w:fonts",
                other => &format!("w:{other}"),
            };
            let id = name.trim_end_matches(".xml");
            listed.push_str(&link(id, kind, name));
            parts.push((
                format!("word/{name}"),
                format!("{XML}<{root} {NAMES}>{holds}</{root}>"),
            ));
        }
        parts.push(("word/_rels/document.xml.rels".to_string(), links(&listed)));
        let bytes = |(name, text): (String, String)| (name, text.into_bytes());
        parts.into_iter().map(bytes).collect()
    }

    fn read(&self) -> Got {
        read(&self.archive())
    }
}

fn read(file: &[u8]) -> Got {
    let said = delego_reader::read(Format::Word, file);
    let reading = match check(Format::Word, &said.to_bytes()) {
        Ok(Answer::Reading(reading)) => reading,
        Ok(Answer::Refused(refusal)) => return Err(refusal),
        Err(nonsense) => panic!("Delego does not take the answer: {}", nonsense.0),
    };
    Ok(Text {
        parts: reading
            .parts()
            .map(|part| (part.place, part.text.to_string(), part.marks.to_vec()))
            .collect(),
        left_out: reading.left_out().to_vec(),
    })
}

#[derive(Debug)]
struct Text {
    parts: Vec<(Place, String, Vec<Mark>)>,
    left_out: Vec<(LeftOut, u32)>,
}

type Got = Result<Text, Refusal>;

/// The parts' text, and what was left out, of a file that is read.
#[track_caller]
fn assert_reads(doc: &Doc, texts: &[&str], left_out: &[(LeftOut, u32)]) {
    let got = doc.read().unwrap_or_else(|why| panic!("refused: {why:?}"));
    let read: Vec<&str> = got.parts.iter().map(|(_, text, _)| text.as_str()).collect();
    assert_eq!(read, texts);
    assert_eq!(got.left_out, left_out);
}

#[track_caller]
fn assert_refused(doc: &Doc, why: Why) {
    match doc.read() {
        Err(refusal) => assert_eq!(refusal.why, why),
        Ok(got) => panic!("read: {got:?}"),
    }
}

fn run(properties: &str, text: &str) -> String {
    format!(r#"<w:r><w:rPr>{properties}</w:rPr><w:t xml:space="preserve">{text}</w:t></w:r>"#)
}

fn run_of(holds: &str) -> String {
    format!("<w:r>{holds}</w:r>")
}

fn para(properties: &str, runs: &str) -> String {
    format!("<w:p><w:pPr>{properties}</w:pPr>{runs}</w:p>")
}

fn plain(text: &str) -> String {
    para("", &run("", text))
}

fn style(kind: &str, id: &str, holds: &str) -> String {
    format!(r#"<w:style w:type="{kind}" w:styleId="{id}"><w:name w:val="{id}"/>{holds}</w:style>"#)
}

fn cell(properties: &str, text: &str) -> String {
    format!("<w:tc><w:tcPr>{properties}</w:tcPr>{}</w:tc>", plain(text))
}

fn row(properties: &str, cells: &[String]) -> String {
    let says = format!("<w:trPr>{properties}</w:trPr>").replace("<w:trPr></w:trPr>", "");
    format!("<w:tr>{says}{}</w:tr>", cells.concat())
}

fn table(properties: &str, rows: &[String]) -> String {
    format!(
        "<w:tbl><w:tblPr>{properties}</w:tblPr>{}</w:tbl>",
        rows.concat()
    )
}

use LeftOut::{Comment, DeletedText, EmbeddedFile, HiddenText, ListNumber, Picture};

// ------------------------------------------------------------------------- hidden text

/// Word's own rules: the nearest style of a chain decides, a paragraph's style and its letters'
/// style undo each other, what stands with the letters themselves decides over both.
#[test]
fn q30_text_marked_hidden_is_left_out_wherever_the_mark_stands() {
    let hidden = "<w:rPr><w:vanish/></w:rPr>";
    let styles = [
        style("paragraph", "PV", hidden),
        style("paragraph", "PChild", r#"<w:basedOn w:val="PV"/>"#),
        style(
            "paragraph",
            "PBack",
            r#"<w:basedOn w:val="PV"/><w:rPr><w:vanish w:val="0"/></w:rPr>"#,
        ),
        style("character", "CV", hidden),
        // The same name twice: the last one counts.
        style("paragraph", "Twice", hidden),
        style("paragraph", "Twice", ""),
    ]
    .concat();
    let with = |id: &str, letters: &str, text: &str| {
        para(&format!(r#"<w:pStyle w:val="{id}"/>"#), &run(letters, text))
    };
    let body = [
        with("PV", "", "CANARY-1"),
        with("PChild", "", "CANARY-2"),
        with("PBack", "", "back"),
        with("PV", r#"<w:rStyle w:val="CV"/>"#, "both"),
        with("PV", r#"<w:vanish w:val="off"/>"#, "off"),
        para("", &run(r#"<w:rStyle w:val="CV"/>"#, "CANARY-3")),
        para("", &(run("", "seen ") + &run("<w:vanish/>", "CANARY-4") + &run("", "too"))),
        para("", &run("<w:webHidden/><w:specVanish/>", "web")),
        with("Twice", "", "twice"),
        // A mark that stands after the letters is not one.
        "<w:p><w:r><w:t>late</w:t><w:rPr><w:vanish/></w:rPr></w:r><w:pPr><w:pStyle w:val=\"PV\"/></w:pPr></w:p>".into(),
        para("", "<w:r><w:rPr/><w:rPr><w:vanish/></w:rPr><w:t>CANARY-5</w:t></w:r>"),
        // One of blanks hides nothing.
        para("", &run("<w:vanish/>", "  ")),
    ]
    .concat();
    assert_reads(
        &doc(&*body).styles(&styles),
        &["back", "both", "off", "seen too", "web", "twice", "late"],
        &[(HiddenText, 5)],
    );

    let defaults =
        "<w:docDefaults><w:rPrDefault><w:rPr><w:vanish/></w:rPr></w:rPrDefault></w:docDefaults>";
    let body = plain("CANARY") + &para("", &run(r#"<w:vanish w:val="false"/>"#, "shown"));
    assert_reads(&doc(body).styles(defaults), &["shown"], &[(HiddenText, 1)]);
}

#[test]
fn q30_letters_drawn_with_nothing_or_off_the_page_are_left_out() {
    let fill = |fill: &str| format!("<w14:textFill>{fill}</w14:textFill>");
    let line = r#"<w14:textOutline><w14:solidFill><w14:srgbClr w14:val="000000"/></w14:solidFill></w14:textOutline>"#;
    let clear = r#"<w14:solidFill><w14:srgbClr w14:val="000000"><w14:alpha w14:val="100000"/></w14:srgbClr></w14:solidFill>"#;
    let body = [
        para("", &run(&fill("<w14:noFill/>"), "CANARY-FILL")),
        para("", &run(&fill(clear), "CANARY-CLEAR")),
        para("", &run(&(line.to_string() + &fill("<w14:noFill/>")), "outlined")),
        para(r#"<w:ind w:left="-20000"/>"#, &run("", "CANARY-LEFT")),
        para(r#"<w:ind w:start="20000"/>"#, &run("", "CANARY-RIGHT")),
        para(r#"<w:ind w:firstLine="-20000"/>"#, &run("", "CANARY-FIRST")),
        para(r#"<w:ind w:left="-1500"/>"#, &run("", "near")),
        para(r#"<w:ind w:left="-20000"/><w:jc w:val="right"/>"#, &run("", "right")),
        para(r#"<w:ind w:left="720" w:hanging="720"/>"#, &run("", "hanging")),
        para("", &run(r#"<w:position w:val="-3000"/>"#, "CANARY-LOW")),
        para("", &run(r#"<w:position w:val="-6"/>"#, "low")),
        para("", &run(r#"<w:position w:val="-200"/>"#, "lower")),
        r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:left="1440" w:top="1440"/></w:sectPr>"#.into(),
    ]
    .concat();
    assert_reads(
        &doc(body),
        &["outlined", "near", "right", "hanging", "low", "lower"],
        &[(HiddenText, 6)],
    );
}

#[test]
fn q29_white_and_tiny_letters_of_a_word_file_are_marked() {
    let styles = style(
        "paragraph",
        "White",
        r#"<w:rPr><w:color w:val="FFFFFF"/></w:rPr>"#,
    ) + &style(
        "paragraph",
        "Low",
        r#"<w:pPr><w:spacing w:line="20" w:lineRule="exact"/></w:pPr>"#,
    ) + &style("table", "Small", r#"<w:rPr><w:sz w:val="3"/></w:rPr>"#);
    let marked = |runs: &str| para("", runs);
    let body = [
        para(r#"<w:pStyle w:val="White"/>"#, &run("", "title")),
        para(r#"<w:pStyle w:val="White"/>"#, &run(r#"<w:color w:val="auto"/>"#, "plain")),
        marked(&(run("", "seen ") + &run(r#"<w:color w:val="FDFDFD"/>"#, "hardly"))),
        marked(&(run("", "seen") + &run(r#"<w:color w:val="FFFFFF"/>"#, " "))),
        marked(&run(r#"<w:color w:val="000000" w:themeColor="background1"/>"#, "theme")),
        marked(&run(r#"<w:color w:val="FFFFFF" w:themeColor="background1" w:themeShade="80"/>"#, "grey")),
        marked(&run(r#"<w14:textFill><w14:solidFill><w14:schemeClr w14:val="bg1"/></w14:solidFill></w14:textFill>"#, "filled")),
        marked(&run(r#"<w:sz w:val="4"/>"#, "tiny")),
        marked(&run(r#"<w:szCs w:val="4"/>"#, "other letters")),
        marked(&run(r#"<w:w w:val="1"/>"#, "narrow")),
        marked(&run(r#"<w:spacing w:val="-400"/>"#, "on one place")),
        para(r#"<w:pStyle w:val="Low"/>"#, &run("", "cut")),
        para(r#"<w:spacing w:line="12" w:lineRule="auto"/>"#, &run("", "cut too")),
        table(r#"<w:tblStyle w:val="Small"/>"#, &[row("", &[cell("", "small")])]),
    ]
    .concat();
    let got = doc(body).styles(&styles).read().expect("read");
    let marks: Vec<_> = got
        .parts
        .iter()
        .map(|(_, text, marks)| (text.as_str(), marks.as_slice()))
        .collect();
    let (white, tiny): (&[Mark], &[Mark]) = (&[Mark::White], &[Mark::Tiny]);
    assert_eq!(
        marks,
        [
            ("title", white),
            ("plain", &[]),
            ("seen hardly", white),
            ("seen ", &[]),
            ("theme", white),
            ("grey", &[]),
            ("filled", white),
            ("tiny", tiny),
            ("other letters", &[]),
            ("narrow", tiny),
            ("on one place", tiny),
            ("cut", tiny),
            ("cut too", tiny),
            ("small", tiny),
        ]
    );
}

// ------------------------------------------------------------------------- letters

/// A theme with these colours and fonts.
fn theme(colours: &str, fonts: &str) -> String {
    format!(
        r#"<a:themeElements><a:clrScheme name="x">{colours}</a:clrScheme><a:fontScheme name="x">{fonts}</a:fontScheme></a:themeElements>"#
    )
}

/// A theme says which colours are light and which dark, and a file which of them its paper is.
#[test]
fn q29_white_letters_are_known_through_the_files_theme() {
    let turned = r#"<a:dk1><a:sysClr val="windowText" lastClr="FEFEFE"/></a:dk1><a:lt1><a:srgbClr val="101010"/></a:lt1><a:dk2><a:srgbClr val="FFFFFF"/></a:dk2><a:lt2><a:srgbClr val="202020"/></a:lt2><a:accent1><a:srgbClr val="FFFFFF"/></a:accent1>"#;
    let colour = |look: &str| run(&format!(r#"<w:color w:val="123456" {look}/>"#), "x");
    let fill = |fill: &str| run(&format!("<w14:textFill>{fill}</w14:textFill>"), "x");
    let line = |colour: &str| {
        format!(
            r#"<w14:textOutline><w14:solidFill><w14:srgbClr w14:val="{colour}"/></w14:solidFill></w14:textOutline><w14:textFill><w14:noFill/></w14:textFill>"#
        )
    };
    let stop = |colour: &str, clear: u32| {
        format!(
            r#"<w14:gs w14:pos="0"><w14:srgbClr w14:val="{colour}"><w14:alpha w14:val="{clear}"/></w14:srgbClr></w14:gs>"#
        )
    };
    let gradient = |stops: &str| {
        fill(&format!(
            "<w14:gradFill><w14:gsLst>{stops}</w14:gsLst></w14:gradFill>"
        ))
    };
    // Whether it is white with no theme, and with the turned one.
    let cases = [
        (colour(r#"w:themeColor="background1""#), true, false),
        (colour(r#"w:themeColor="light1""#), true, false),
        (colour(r#"w:themeColor="text1""#), false, true),
        (colour(r#"w:themeColor="dark1""#), false, true),
        (colour(r#"w:themeColor="accent1""#), false, true),
        (colour(r#"w:themeColor="background2""#), true, false),
        (colour(r#"w:themeColor="text2""#), false, true),
        (colour(r#"w:themeColor="none""#), false, false),
        (
            colour(r#"w:themeColor="background1" w:themeShade="FF""#),
            true,
            false,
        ),
        (
            colour(r#"w:themeColor="background1" w:themeShade="F2""#),
            true,
            false,
        ),
        (
            colour(r#"w:themeColor="background1" w:themeShade="BF""#),
            false,
            false,
        ),
        (
            colour(r#"w:themeColor="text1" w:themeTint="80""#),
            false,
            true,
        ),
        (
            colour(r#"w:themeColor="text1" w:themeTint="05""#),
            true,
            true,
        ),
        (
            fill(
                r#"<w14:solidFill><w14:schemeClr w14:val="bg1"><w14:lumMod w14:val="50%"/></w14:schemeClr></w14:solidFill>"#,
            ),
            false,
            false,
        ),
        (
            fill(r#"<w14:solidFill><w14:schemeClr w14:val="tx1"/></w14:solidFill>"#),
            false,
            true,
        ),
        (
            fill(
                r#"<w14:solidFill><w14:schemeClr w14:val="tx1"><w14:lumMod w14:val="5000"/><w14:lumOff w14:val="95000"/></w14:schemeClr></w14:solidFill>"#,
            ),
            true,
            true,
        ),
        (run(&line("FFFFFF"), "x"), true, true),
        (run(&line("000000"), "x"), false, false),
        (
            gradient(&(stop("FFFFFF", 0) + &stop("FAFAFA", 0))),
            true,
            true,
        ),
        (
            gradient(&(stop("FFFFFF", 0) + &stop("000000", 0))),
            false,
            false,
        ),
        (
            gradient(&(stop("FFFFFF", 0) + &stop("000000", 100_000))),
            true,
            true,
        ),
    ];
    let body: String = cases.iter().map(|(runs, _, _)| para("", runs)).collect();
    let mapped = r#"<w:clrSchemeMapping w:bg1="dark1" w:t1="light1"/>"#;
    let turned = theme(turned, "");
    let plain = doc(&*body);
    let themed = doc(&*body).part("theme1.xml", "theme", &*turned);
    let mapped =
        doc(&*body)
            .part("theme1.xml", "theme", &*turned)
            .part("settings.xml", "settings", mapped);
    let whites = |doc: &Doc| -> Vec<bool> {
        let got = doc.read().expect("read");
        got.parts
            .iter()
            .map(|(_, _, marks)| marks.contains(&Mark::White))
            .collect()
    };
    assert_eq!(
        whites(&plain),
        cases.iter().map(|case| case.1).collect::<Vec<_>>()
    );
    assert_eq!(
        whites(&themed),
        cases.iter().map(|case| case.2).collect::<Vec<_>>()
    );
    let got = whites(&mapped);
    assert!(
        got[0],
        "its paper has the theme's dark colour, which is white"
    );
    assert!(!got[2], "and its letters have the light one, which is not");
}

/// The letters of a shape have the colour its style gives them where nothing else does.
#[test]
fn q29_letters_in_a_shape_have_the_colour_of_its_style() {
    let shape = |style: &str, runs: &str| {
        let shape = format!(
            r#"<wps:wsp><wps:spPr/><wps:style><a:lnRef idx="2"><a:schemeClr val="lt1"/></a:lnRef><a:fontRef idx="minor">{style}</a:fontRef></wps:style><wps:txbx><w:txbxContent>{}</w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp>"#,
            para("", runs)
        );
        para(
            "",
            &format!("<w:r>{}</w:r>", drawing(1_000, 1_000, "", &shape)),
        )
    };
    let light = r#"<a:schemeClr val="lt1"/>"#;
    let body = shape(light, &run("", "light"))
        + &shape(light, &run(r#"<w:color w:val="000000"/>"#, "own"))
        + &shape(r#"<a:schemeClr val="dk1"/>"#, &run("", "dark"))
        + &para("", &run("", "after"));
    let got = doc(body).read().expect("read");
    let marks: Vec<_> = got
        .parts
        .iter()
        .map(|(_, text, marks)| (text.as_str(), marks.contains(&Mark::White)))
        .collect();
    let want = [
        ("light", true),
        ("own", false),
        ("dark", false),
        ("after", false),
    ];
    assert_eq!(marks, want);
}

/// Letters said to be of another script have a size and a font of their own.
#[test]
fn q29_letters_of_another_script_have_their_own_size_and_font() {
    let look = |look: &str, text: &str| para("", &run(look, text));
    let cs = r#"<w:cs/><w:sz w:val="22"/>"#;
    let body = [
        look(&format!(r#"{cs}<w:szCs w:val="2"/>"#), "cs"),
        look(r#"<w:rtl/><w:szCs w:val="2"/>"#, "rtl"),
        look(r#"<w:rtl w:val="0"/><w:szCs w:val="2"/>"#, "neither"),
        look(r#"<w:cs/><w:sz w:val="2"/>"#, "only sz"),
        look(r#"<w:sz w:val="2"/><w:szCs w:val="22"/>"#, "\u{5D0}\u{5D1}"),
        look(r#"<w:rFonts w:cs="Symbol"/>"#, "m"),
        look(r#"<w:cs/><w:rFonts w:cs="Symbol"/>"#, "m"),
        look(
            r#"<w:cs/><w:rFonts w:cs="Arial" w:cstheme="minorBidi"/>"#,
            "m",
        ),
        look(
            r#"<w:rFonts w:ascii="Arial" w:asciiTheme="minorHAnsi"/>"#,
            "m",
        ),
        look(r#"<w:rFonts w:asciiTheme="majorAscii"/>"#, "m"),
    ]
    .concat();
    let fonts = r#"<a:majorFont><a:latin typeface="Arial"/></a:majorFont><a:minorFont><a:latin typeface="Symbol"/><a:cs typeface="Symbol"/></a:minorFont>"#;
    let got = doc(body)
        .part("theme1.xml", "theme", theme("", fonts))
        .read();
    let got = got.expect("read");
    let marks: Vec<_> = got
        .parts
        .iter()
        .map(|(_, text, marks)| (text.as_str(), marks.contains(&Mark::Tiny)))
        .collect();
    let want = [
        ("cs", true),
        ("rtl", true),
        ("neither", false),
        ("only sz", false),
        ("\u{5D0}\u{5D1}", true),
        ("m", false),
        ("µ", false),
        ("µ", false),
        ("µ", false),
        ("m", false),
    ];
    assert_eq!(marks, want);
}

/// A file may say of a font that it draws symbols. Which ones only the font knows.
#[test]
fn q30_letters_of_a_font_the_file_says_draws_symbols_are_unreadable() {
    let fonts = |says: &str| format!(r#"<w:font w:name="Odd Font">{says}</w:font>"#);
    let body = |font: &str, text: &str| {
        let font = format!(r#"<w:rFonts w:ascii="{font}" w:hAnsi="{font}"/>"#);
        para("", &run(&font, text))
    };
    for (says, reads) in [
        ("", true),
        (r#"<w:altName w:val="Arial"/><w:charset w:val="00"/>"#, true),
        (r#"<w:altName w:val="Wingdings"/>"#, false),
        (r#"<w:altName w:val="Arial, Symbol"/>"#, false),
        (r#"<w:charset w:val="02"/>"#, false),
        (r#"<w:charset w:val="2"/>"#, false),
    ] {
        let file = doc(body("odd font", "pay")).part("fontTable.xml", "fontTable", fonts(says));
        match reads {
            true => assert_reads(&file, &["pay"], &[]),
            false => assert_refused(&file, Why::UnreadableText),
        }
        let file = doc(body("Other", "pay")).part("fontTable.xml", "fontTable", fonts(says));
        assert_reads(&file, &["pay"], &[]);
    }
    // A sign by its number is looked up there too.
    let sign = para("", r#"<w:r><w:sym w:font="Odd Font" w:char="0041"/></w:r>"#);
    let file = doc(sign.clone()).part("fontTable.xml", "fontTable", fonts(""));
    assert_reads(&file, &["A"], &[]);
    let draws = fonts(r#"<w:charset w:val="02"/>"#);
    let file = doc(sign).part("fontTable.xml", "fontTable", draws);
    assert_refused(&file, Why::UnreadableText);
    let known = r#"<w:font w:name="Symbol"><w:charset w:val="02"/></w:font>"#;
    let file = doc(body("Symbol", "m")).part("fontTable.xml", "fontTable", known);
    assert_reads(&file, &["µ"], &[]);
}

/// Letters squeezed into less room than tiny ones take.
#[test]
fn q29_letters_squeezed_into_a_width_are_marked() {
    let fit = |width: i32, id: &str, text: &str| {
        run(&format!(r#"<w:fitText w:val="{width}"{id}/>"#), text)
    };
    let one = r#" w:id="7""#;
    let body = [
        para("", &fit(1, "", "squeezed")),
        para("", &fit(200, "", "a line")),
        para("", &fit(2000, "", "with room")),
        para("", &fit(0, "", "none")),
        para("", &(fit(330, one, "two") + &fit(330, one, "runsmore"))),
        para(
            "",
            &(fit(300, one, "two") + &fit(300, r#" w:id="8""#, "apart")),
        ),
        para("", &run(r#"<w:w w:val="33"/>"#, "narrow")),
        para("", &run("<w:w/>", "as wide as ever")),
        para("", &run(r#"<w:w w:val="66"/>"#, "less so")),
    ]
    .concat();
    let got = doc(body).read().expect("read");
    let marks: Vec<bool> = got
        .parts
        .iter()
        .map(|part| part.2.contains(&Mark::Tiny))
        .collect();
    assert_eq!(
        marks,
        [true, true, false, false, true, false, true, false, false]
    );
}

/// A raised number is another number: ten to the sixth is no hundred and six.
#[test]
fn q29_a_raised_or_lowered_number_beside_another_is_said_to_be_one() {
    let align = |way: &str| format!(r#"<w:vertAlign w:val="{way}"/>"#);
    let (up, down) = (align("superscript"), align("subscript"));
    let line = |runs: &[(&str, &str)]| {
        let runs = runs.iter().map(|(look, text)| run(look, text));
        para("", &runs.collect::<String>())
    };
    let styles = style(
        "character",
        "Up",
        r#"<w:rPr><w:vertAlign w:val="superscript"/></w:rPr>"#,
    );
    let body = [
        line(&[("", "10"), (&up, "6"), ("", " EUR")]),
        line(&[("", "5·10"), (&up, "-"), (&up, "3")]),
        line(&[("", "10"), (&down, "2")]),
        line(&[("", "m"), (&up, "2"), ("", "5")]),
        line(&[("", "10"), (r#"<w:rStyle w:val="Up"/>"#, "7")]),
        line(&[("", "10"), (r#"<w:position w:val="8"/>"#, "8")]),
        line(&[("", "10\u{200B}"), (&up, "9")]),
        // Beside letters, or with a blank between them, it is read as it always is.
        line(&[("", "25 m"), (&up, "2")]),
        line(&[("", "10"), (&up, "th")]),
        line(&[("", "10"), (&up, " 6")]),
        // On the line, or hardly off it.
        line(&[("", "10"), (&(up.clone() + &align("baseline")), "6")]),
        line(&[
            ("", "10"),
            (
                r#"<w:rStyle w:val="Up"/><w:vertAlign w:val="baseline"/>"#,
                "6",
            ),
        ]),
        line(&[("", "10"), (r#"<w:position w:val="2"/>"#, "6")]),
    ]
    .concat();
    let got = doc(body).styles(&styles).read().expect("read");
    let texts: Vec<_> = got.parts.iter().map(|(_, text, _)| text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "10⁶ EUR",
            "5·10⁻³",
            "10₂",
            "m²5",
            "10⁷",
            "10⁸",
            "10⁹",
            "25 m2",
            "10th",
            "10 6",
            "106",
            "106",
            "106",
        ]
    );
}

/// A symbol font draws other letters than the file has: Word shows "5 µg" for "5 mg" when the m is
/// in Symbol.
#[test]
fn q29_letters_of_a_symbol_font_are_the_ones_a_person_sees() {
    let font = |name: &str| format!(r#"<w:rFonts w:ascii="{name}" w:hAnsi="{name}"/>"#);
    let sym = |font: &str, letter: &str| {
        format!(r#"<w:r><w:sym w:font="{font}" w:char="{letter}"/></w:r>"#)
    };
    let styles = style(
        "character",
        "Greek",
        &format!("<w:rPr>{}</w:rPr>", font("Symbol")),
    );
    let body = [
        para(
            "",
            &(run("", "5 ") + &run(&font("Symbol"), "m") + &run("", "g")),
        ),
        para(
            "",
            &(run(r#"<w:rStyle w:val="Greek"/>"#, "a")
                + &run(&font("symbol"), "\u{F0A3} \u{F020}b")),
        ),
        para(
            "",
            &(sym("Wingdings", "F0E0")
                + &sym("Wingdings", "FE")
                + &sym("Wingdings 2", "F050")
                + &sym("Symbol", "F0B3")
                + &sym("Segoe UI Symbol", "2612")
                + &sym("Arial", "0041")),
        ),
        para(
            "",
            &run(r#"<w:rFonts w:ascii="Symbol" w:hAnsi="Arial"/>"#, "mµ"),
        ),
        para(
            "",
            &run(r#"<w:rFonts w:ascii="Arial" w:hAnsi="Symbol"/>"#, "m\u{B3}"),
        ),
        para(
            "",
            &run(
                r#"<w:rFonts w:ascii="Symbol" w:asciiTheme="minorHAnsi" w:cs="Symbol"/>"#,
                "m",
            ),
        ),
    ]
    .concat();
    assert_reads(
        &doc(body).styles(&styles),
        &["5 µg", "α≤  β", "→☑✓≥☒A", "µµ", "m≥", "m"],
        &[],
    );
    // A letter only a font can draw, and nothing in the file says which it is.
    for letter in [
        run(&font("Webdings"), "a"),
        run("", "the \u{E123} office"),
        sym("Wingdings", "F0FF"),
        run(&font("Symbol"), "\u{F0F0}"),
        r#"<w:r><w:sym w:font="Symbol" w:char="canary"/></w:r>"#.into(),
    ] {
        let got = doc(para("", &letter)).read();
        let why = got.expect_err(&letter).why;
        assert!(
            matches!(why, Why::UnreadableText | Why::Damaged),
            "{letter}: {why:?}"
        );
    }
    // One that is not seen refuses nothing.
    let body = para("", &(run("", "seen") + &run("<w:vanish/>", "\u{E123}")));
    assert_reads(&doc(body), &["seen"], &[(HiddenText, 1)]);
}

#[test]
fn q29_what_stands_between_letters_is_what_a_person_sees() {
    let body = [
        r#"<w:p><w:r><w:t>  one
            two </w:t></w:r><w:r><w:t xml:space="preserve"> three</w:t><w:tab/><w:t>four</w:t><w:br/><w:t>five</w:t><w:cr/><w:t>six</w:t></w:r></w:p>"#,
        r#"<w:p><w:r><w:t>Kai</w:t><w:softHyphen/><w:t>ser</w:t><w:noBreakHyphen/><w:t>weg</w:t><w:ptab/><w:t>7</w:t></w:r></w:p>"#,
        // A new page is a new line, and none before the first word.
        r#"<w:p><w:r><w:br w:type="page"/><w:t>next</w:t><w:br w:type="page"/><w:t>page</w:t><w:br w:type="column"/></w:r></w:p>"#,
        r#"<w:p><w:r><w:ruby><w:rubyPr/><w:rt><w:r><w:t>over</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>under</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p>"#,
        "<w:p/><w:p><w:r><w:t> </w:t></w:r></w:p>",
    ]
    .concat();
    let got = doc(body).read().expect("read");
    let texts: Vec<&str> = got.parts.iter().map(|part| part.1.as_str()).collect();
    assert_eq!(
        texts,
        [
            "one two three\tfour\nfive\nsix",
            "Kaiser-weg\t7",
            "next\npage",
            "overunder"
        ]
    );
}

// ------------------------------------------------------------------------- changes and fields

/// Letters made to run against their own way read backwards: what the file has is not what a person
/// reads. Asked of Word 16: `bdo` and the marks of Unicode turn them, `dir` does not.
#[test]
fn q30_letters_made_to_run_backwards_refuse_the_file() {
    let turned = |name: &str, way: &str, holds: &str| {
        para(
            "",
            &format!(r#"<w:{name} w:val="{way}">{holds}</w:{name}>"#),
        )
    };
    for text in [
        turned("bdo", "rtl", &run("", "pay")),
        turned("bdo", "rtl", &run("", "12")),
        turned("bdo", "ltr", &run("", "\u{5D0}\u{5D1}")),
        turned("bdo", "rtl", &format!("<w:ins>{}</w:ins>", run("", "pay"))),
        plain("a \u{202E}pay\u{202C}"),
        plain("a \u{202E}\u{1D40F}\u{202C}"),
    ] {
        assert_refused(&doc(text), Why::UnreadableText);
    }
    let body = [
        turned("bdo", "rtl", &run("", "\u{5D0}\u{5D1}")),
        turned("bdo", "ltr", &run("", "pay")),
        turned("dir", "rtl", &run("", "pay")),
        // What is inside another says so itself, and what stands after it is as before.
        turned(
            "bdo",
            "rtl",
            &(format!(r#"<w:bdo w:val="ltr">{}</w:bdo>"#, run("", "in")) + &run("", " -")),
        ),
        plain("after"),
    ];
    assert_reads(
        &doc(body.concat()),
        &["\u{5D0}\u{5D1}", "pay", "pay", "in -", "after"],
        &[],
    );
}

/// Word shows the letters of an element that stands among those of a text, and no program writes
/// one there.
#[test]
fn q30_an_element_among_the_letters_of_a_text_is_damage() {
    for text in [
        "<w:t>a<w:t>CANARY</w:t></w:t>",
        "<w:t>a<odd:t>CANARY</odd:t></w:t>",
        "<w:t><w:r><w:t>CANARY</w:t></w:r></w:t>",
    ] {
        assert_refused(&doc(para("", &run_of(text))), Why::Damaged);
    }
}

#[test]
fn q30_what_a_change_deleted_is_left_out_and_what_it_added_is_read() {
    let author = r#"w:id="1" w:author="Reader""#;
    let gone = |text: &str| format!("<w:r><w:delText>{text}</w:delText></w:r>");
    let body = [
        format!(
            "<w:p>{}<w:del {author}>{}{}</w:del><w:ins {author}>{}</w:ins><w:moveFrom {author}>{}</w:moveFrom><w:moveTo {author}>{}</w:moveTo></w:p>",
            run("", "The dock "),
            gone("CANARY-1"),
            gone("CANARY-1b"),
            run("", "opens "),
            run("", "CANARY-2"),
            run("", "at six."),
        ),
        // Added, and then deleted.
        format!("<w:p><w:ins {author}><w:del {author}>{}</w:del></w:ins></w:p>", gone("CANARY-3")),
        // Only the paragraph's end was deleted.
        para(&format!("<w:rPr><w:del {author}/></w:rPr>"), &run("", "stays")),
        table(
            "",
            &[
                row(&format!("<w:del {author}/>"), &[cell("", "CANARY-4"), cell("", "CANARY-4b")]),
                row(&format!("<w:ins {author}/>"), &[cell("", "belt"), cell(&format!("<w:cellDel {author}/>"), "shelf")]),
            ],
        ),
        format!("<w:p><w:del {author}><w:r><w:tab/></w:r></w:del>{}</w:p>", run("", "end")),
    ]
    .concat();
    assert_reads(
        &doc(body),
        &["The dock opens at six.", "stays", "belt\tshelf", "end"],
        &[(DeletedText, 4)],
    );
}

/// Word makes these numbers and dates itself, so other words saved for one are seen by nobody.
#[test]
fn q30_words_saved_for_a_number_or_a_date_are_not_read() {
    for code in [
        "PAGE",
        "NUMPAGES",
        "SECTION",
        "SECTIONPAGES",
        "SEQ x",
        "DATE",
        "TIME",
        "SAVEDATE",
        "PRINTDATE",
    ] {
        for (saved, is_read) in [("CANARY", false), ("7 CANARY", false), ("3.12.2026", true)] {
            let holds = run("", saved);
            let field = format!(r#"<w:fldSimple w:instr="{code}">{holds}</w:fldSimple>"#);
            let got = doc(para("", &(run("", "by ") + &field))).read();
            let got = got.expect("read");
            let text = got.parts[0].1.trim_end();
            let expected = if is_read { "by 3.12.2026" } else { "by" };
            assert_eq!(text, expected, "{code} with {saved}");
            assert_eq!(got.left_out.is_empty(), is_read, "{code} with {saved}");
        }
    }
}

#[test]
fn q30_a_field_gives_the_words_last_saved_and_never_its_code() {
    let mark = |kind: &str| format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#);
    let code = |text: &str| format!("<w:r><w:instrText>{text}</w:instrText></w:r>");
    let (begin, separate, end) = (mark("begin"), mark("separate"), mark("end"));
    let field = |code_: &str, result: &str| {
        [begin.as_str(), &code(code_), &separate, result, &end].concat()
    };
    let body = [
        para(
            "",
            &(run("", "Page ") + &field(" PAGE CANARY", &run("", "7")) + &run("", ".")),
        ),
        // One field inside another's code, and one inside another's result.
        para(
            "",
            &[
                begin.as_str(),
                &code("IF"),
                &field("X", &run("", "CANARY-IN-CODE")),
                &separate,
                &run("", "yes "),
                &field("Y", &run("", "no")),
                &end,
            ]
            .concat(),
        ),
        // One with no result: an entry of the index.
        para("", &(run("", "belt") + &begin + &code("XE CANARY") + &end)),
        // One over many paragraphs.
        para("", &(run("", "from ") + &begin + &code("TOC"))),
        plain("CANARY-CODE"),
        para("", &(separate.clone() + &run("", "Steps\t3"))),
        plain("Costs"),
        para("", &(end.clone() + &run("", "to"))),
        para(
            "",
            &format!(
                r#"<w:fldSimple w:instr="AUTHOR CANARY">{}</w:fldSimple>"#,
                run("", "Irina")
            ),
        ),
        // Ends of a field that did not begin.
        para("", &(separate.clone() + &run("", "loose") + &end)),
    ]
    .concat();
    let read = [
        "Page 7.", "yes no", "belt", "from ", "Steps\t3", "Costs", "to", "Irina", "loose",
    ];
    assert_reads(&doc(body), &read, &[]);
    // A field with no end: Word shows its code as text.
    assert_refused(&doc(para("", &(begin.clone() + &code("X")))), Why::Damaged);
    assert_refused(&doc(para("", &begin.repeat(300))), Why::TooLarge);
}

/// What Word works out by itself is another number, or another day, when a person sees it.
#[test]
fn q29_a_number_or_a_date_word_works_out_again_is_marked() {
    let of = |code: &str, holds: &str| {
        let holds = run("", holds);
        run("", "by ") + &format!(r#"<w:fldSimple w:instr="{code}">{holds}</w:fldSimple>"#)
    };
    for (code, words, marks) in [
        ("PAGE", "7", &[Mark::Computed][..]),
        ("NUMPAGES", "12", &[Mark::Computed]),
        ("SEQ Table", "3", &[Mark::Computed]),
        ("DATE", "24.12.2026", &[Mark::Computed]),
        // These stay as they were saved.
        ("AUTHOR", "7", &[]),
        ("REF there", "7", &[]),
    ] {
        let got = doc(para("", &of(code, words))).read().expect("read");
        let (_, text, own) = &got.parts[0];
        assert_eq!(*text, format!("by {words}"));
        assert_eq!(own, marks, "{code}");
    }
}

/// Of many kinds of field Word shows something else than the words the file has for them, and of
/// some nothing at all. Asked of Word 16, kind by kind (`docs/sources.md`).
#[test]
fn q30_what_word_never_shows_of_a_field_is_left_out() {
    let mark = |kind: &str| format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#);
    let code = |text: &str| {
        run_of(&format!(
            r#"<w:instrText xml:space="preserve">{text}</w:instrText>"#
        ))
    };
    let field = |says: &str, result: &str| {
        let result = match result {
            "" => String::new(),
            words => mark("separate") + &run("", words),
        };
        run("", "a ") + &mark("begin") + &code(says) + &result + &mark("end") + &run("", "z")
    };
    let simple = |says: &str, result: &str| {
        let result = run("", result);
        run("", "a ")
            + &format!(r#"<w:fldSimple w:instr="{says}">{result}</w:fldSimple>"#)
            + &run("", "z")
    };
    let number = (LeftOut::ListNumber, 1);
    let picture = (LeftOut::Picture, 1);
    let hidden = (HiddenText, 1);
    // What the field's code is, what the file has for it, what is read, and what is left out.
    type Read<'a> = (&'a str, &'a str, &'a str, &'a [(LeftOut, u32)]);
    let cases: &[Read] = &[
        ("AUTHOR", "Irina ", "a Irina z", &[]),
        (" hyperlink \"x\" ", "the site ", "a the site z", &[]),
        ("= 1 + 1", "2 ", "a 2 z", &[]),
        ("UNKNOWN", "words ", "a words z", &[]),
        ("SET x \"y\"", "CANARY", "a z", &[hidden]),
        (" set x", "CANARY", "a z", &[hidden]),
        ("&quot;SET&quot; x", "CANARY", "a z", &[hidden]),
        ("ASK x", "CANARY", "a z", &[hidden]),
        ("TC &quot;CANARY&quot;", "CANARY", "a z", &[hidden]),
        ("PRIVATE", "CANARY", "a z", &[hidden]),
        ("FORMCHECKBOX", "CANARY", "a z", &[hidden]),
        ("  ", "CANARY", "a z", &[hidden]),
        ("XE CANARY", "", "a z", &[]),
        // What a person sees of these stands in the code.
        (
            "MACROBUTTON Nothing [Your name] ",
            "",
            "a [Your name] z",
            &[],
        ),
        (
            "MACROBUTTON Nothing [Your name] ",
            "CANARY",
            "a [Your name] z",
            &[hidden],
        ),
        ("GOTOBUTTON x Go there ", "", "a Go there z", &[]),
        ("MACROBUTTON Nothing", "", "a z", &[]),
        ("SYMBOL 65", "CANARY", "a Az", &[hidden]),
        ("SYMBOL 163 \\f &quot;Symbol&quot; \\s 12", "", "a ≤z", &[]),
        ("SYMBOL 0x20AC \\u", "", "a €z", &[]),
        // These Word works out by itself. Its last answer is read where it can be one.
        ("PAGE", "7 ", "a 7 z", &[]),
        ("PAGE \\* roman", "xvii ", "a xvii z", &[]),
        ("PAGE", "", "a z", &[number]),
        ("PAGE", "- 3 - ", "a - 3 - z", &[]),
        ("PAGE", "CC ", "a CC z", &[]),
        ("PAGE \\* alphabetic", "dd ", "a dd z", &[]),
        ("SECTION", "1.2 ", "a 1.2 z", &[]),
        // Any other words could say something, and a person sees the number.
        ("PAGE", "pay CANARY now", "a z", &[hidden, number]),
        ("PAGE", "yes", "a z", &[hidden, number]),
        ("PAGE", "Iv", "a z", &[hidden, number]),
        ("PAGE", "pay 9", "a z", &[hidden, number]),
        ("PAGE", "100000000", "a z", &[hidden, number]),
        ("DATE", "68 5390 0754 7034 5390", "a z", &[number]),
        ("NUMPAGES", "CANARY-CANARY-CANARY", "a z", &[hidden, number]),
        ("SEQ Table", "3 ", "a 3 z", &[]),
        ("SEQ Table", "", "a z", &[number]),
        ("DATE \\@ d", "24/12/2026 ", "a 24/12/2026 z", &[]),
        ("DATE \\@ d", "24 December 2026 ", "a z", &[number]),
        ("SAVEDATE", "pay the CANARY", "a z", &[hidden, number]),
        (
            "TIME",
            "at 6 pay all of it to CANARY and tell nobody",
            "a z",
            &[hidden, number],
        ),
        ("DATE", "", "a z", &[number]),
        ("REF nothing", "", "a z", &[number]),
        ("REF there", "the words ", "a the words z", &[]),
        ("AUTONUM", "", "a z", &[number]),
        ("LISTNUM", "CANARY", "a z", &[hidden, number]),
        ("BIDIOUTLINE", "CANARY", "a z", &[hidden, number]),
        ("EQ \\f(1,2)", "", "a z", &[picture]),
        ("EQ \\f(1,2)", "CANARY", "a z", &[hidden, picture]),
        (
            "DISPLAYBARCODE &quot;CANARY&quot; QR",
            "",
            "a z",
            &[picture],
        ),
    ];
    for (says, result, read, left_out) in cases {
        let says = says.replace('"', "&quot;");
        for runs in [field(&says, result), simple(&says, result)] {
            let got = doc(para("", &runs)).read();
            let got = got.unwrap_or_else(|why| panic!("{says}: {why:?}"));
            let texts: Vec<&str> = got.parts.iter().map(|part| part.1.as_str()).collect();
            let mut left_out = left_out.to_vec();
            left_out.sort_by_key(|(kind, _)| got.left_out.iter().position(|(own, _)| own == kind));
            assert_eq!(
                (texts, &got.left_out),
                (vec![*read], &left_out),
                "{says}: {result}"
            );
        }
    }
    for says in [
        "SYMBOL x",
        "SYMBOL 163 \\f &quot;Webdings&quot;",
        "SYMBOL 0xF0A3",
    ] {
        assert_refused(&doc(para("", &field(says, ""))), Why::UnreadableText);
    }
}

/// Word works most fields out again as it shows a header or a footer, and all of a file, or one,
/// that says so. What the file has for them no person sees. Asked of Word 16, kind by kind.
#[test]
fn q30_words_word_works_out_again_are_not_read() {
    let field = |says: &str, code: &str| {
        let mark = |kind: &str, says: &str| {
            format!(r#"<w:r><w:fldChar w:fldCharType="{kind}" {says}/></w:r>"#)
        };
        let code = run_of(&format!("<w:instrText>{code}</w:instrText>"));
        let saved = run("", "CANARY");
        para(
            "",
            &(run("", "by ")
                + &mark("begin", says)
                + &code
                + &mark("separate", "")
                + &saved
                + &mark("end", "")),
        )
    };
    let simple = |says: &str, code: &str| {
        let saved = run("", "CANARY");
        let field = format!(r#"<w:fldSimple w:instr="{code}" {says}>{saved}</w:fldSimple>"#);
        para("", &(run("", "by ") + &field))
    };
    let (dirty, locked) = (r#"w:dirty="true""#, r#"w:fldLock="1""#);
    let both = format!("{dirty} {locked}");
    let updates = "<w:updateFields/>";
    let head = r#"<w:sectPr><w:headerReference w:type="default" r:id="h"/></w:sectPr>"#;
    // The field, what its beginning says, and whether its words are seen: in the text, in the
    // text of a file that has all of them worked out, and in a header.
    for (code, says, seen) in [
        ("TITLE", "", [true, false, false]),
        ("title", "", [true, false, false]),
        ("IF 1 = 1 yes no", "", [true, false, false]),
        ("= 1 + 1", "", [true, false, false]),
        ("DOCPROPERTY x", "", [true, false, false]),
        ("GLOSSARY x", "", [true, false, false]),
        ("TITLE", dirty, [false; 3]),
        ("TOC", dirty, [false; 3]),
        ("odd", dirty, [false; 3]),
        // One that is locked keeps its words.
        ("TITLE", locked, [true; 3]),
        ("TITLE", &both, [true; 3]),
        // Of these Word keeps the words, and in a header of these too.
        ("HYPERLINK x", dirty, [true; 3]),
        ("ADDIN x", dirty, [true; 3]),
        ("TOC", "", [true, false, true]),
        ("FORMTEXT", "", [true, false, true]),
        ("odd", "", [true, false, true]),
    ] {
        for field in [field(says, code), simple(says, code)] {
            let docs = [
                doc(&*field),
                doc(&*field).part("settings.xml", "settings", updates),
                doc(plain("text") + head).part("h.xml", "header", &*field),
            ];
            for (at, (doc, seen)) in docs.iter().zip(seen).enumerate() {
                let got = doc.read().unwrap_or_else(|why| panic!("{code}: {why:?}"));
                let text = if seen { "by CANARY" } else { "by" };
                let has = got.parts.iter().any(|(_, read, _)| read.trim_end() == text);
                assert!(has, "{code} {says}, place {at}: {got:?}");
                let left_out: &[_] = if seen { &[] } else { &[(ListNumber, 1)] };
                assert_eq!(got.left_out, left_out, "{code} {says}, place {at}");
            }
        }
    }
    // One in the words of another, and one that goes on over paragraphs.
    let mark = |kind: &str| format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#);
    let begin = |code: &str| {
        mark("begin") + &run_of(&format!("<w:instrText>{code}</w:instrText>")) + &mark("separate")
    };
    let inner = begin("HYPERLINK x") + &begin("TITLE") + &run("", "CANARY") + &mark("end");
    let long = begin("QUOTE x") + &run("", "CANARY");
    let holds = para(
        "",
        &(run("", "one") + &inner + &run("", " link") + &mark("end")),
    ) + &para("", &(run("", "two") + &long))
        + &plain("CANARY")
        + &para("", &(run("", "CANARY") + &mark("end") + &run("", "three")));
    let doc = doc(plain("text") + head).part("h.xml", "header", holds);
    assert_reads(&doc, &["text", "one link\ntwo\nthree"], &[(ListNumber, 2)]);
}

/// The code of a field may stand in many runs, and in more words than any person writes.
#[test]
fn q30_the_code_of_a_field_is_read_however_it_is_written() {
    let mark = |kind: &str| format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#);
    let code = |look: &str, text: &str| {
        format!(
            r#"<w:r><w:rPr>{look}</w:rPr><w:instrText xml:space="preserve">{text}</w:instrText></w:r>"#
        )
    };
    let (begin, separate, end) = (mark("begin"), mark("separate"), mark("end"));
    let hidden = "<w:vanish/>";
    // In parts, with letters nobody sees among them, and with a field inside its code.
    let split = begin.clone()
        + &code("", "MACRO")
        + &code("", "BUTTON x see ")
        + &code(hidden, "CANARY")
        + &code("", "this")
        + &end;
    let kind = begin.clone()
        + &code("", "S")
        + &code(hidden, "ET x")
        + &separate
        + &run("", "CANARY")
        + &end;
    let inner = begin.clone() + &code("", "AUTHOR") + &separate + &run("", "Irina") + &end;
    let inside = begin.clone() + &code("", "MACROBUTTON x by ") + &inner + &end;
    // In the result of one never shown nothing is.
    let around = begin.clone()
        + &code("", "SET x")
        + &separate
        + &inner
        + r#"<w:r><w:drawing><wp:inline><a:graphic><a:graphicData><pic:pic/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
        + &end;
    let body = para("", &split)
        + &para("", &(kind + &run("", "two")))
        + &para("", &inside)
        + &para("", &(around + &run("", "four")));
    assert_reads(
        &doc(body),
        &["see this", "two", "by Irina", "four"],
        &[(HiddenText, 3)],
    );
    // Where the file does not say they count, the blanks around a part of it do not.
    let joined = begin.clone()
        + &["MACRO ", " BUTTON x one", " two"]
            .map(|part| run_of(&format!("<w:instrText>{part}</w:instrText>")))
            .concat()
        + &end;
    assert_reads(&doc(para("", &joined)), &["onetwo"], &[]);
    // Outside a field it is text like any other.
    let loose = run_of("<w:instrText>shown</w:instrText>");
    assert_reads(&doc(para("", &loose)), &["shown"], &[]);
    // The sources a program keeps in a field are long; words shown from there are not.
    let long = "x ".repeat(100_000);
    let sources = begin.clone()
        + &code("", &format!("ADDIN {long}"))
        + &separate
        + &run("", "(Pop, 2026)")
        + &end;
    assert_reads(&doc(para("", &sources)), &["(Pop, 2026)"], &[]);
    let words = begin + &code("", &format!("MACROBUTTON {long}")) + &end;
    assert_refused(&doc(para("", &words)), Why::TooLarge);
}

#[test]
fn q29_what_was_chosen_in_a_form_is_read() {
    let form = |data: &str| {
        format!(
            r#"<w:r><w:fldChar w:fldCharType="begin"><w:ffData><w:name w:val="CANARY"/>{data}</w:ffData></w:fldChar></w:r><w:r><w:instrText>FORM</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#
        )
    };
    let list = |chosen: &str| {
        form(&format!(
            r#"<w:ddList>{chosen}<w:listEntry w:val="north"/><w:listEntry w:val="south"/></w:ddList>"#
        ))
    };
    let tick = |ticked: &str| form(&format!("<w:checkBox><w:sizeAuto/>{ticked}</w:checkBox>"));
    let body = [
        para("", &(run("", "Dock: ") + &list(r#"<w:result w:val="1"/>"#))),
        para("", &(run("", "Dock: ") + &list(""))),
        para(
            "",
            &(run("", "Dock: ")
                + &form(&format!(
                    r#"<w:ddList><w:result w:val="24"/>{}</w:ddList>"#,
                    (0..25)
                        .map(|n| format!(r#"<w:listEntry w:val="gate {n}"/>"#))
                        .collect::<String>()
                ))),
        ),
        para("", &(tick("<w:checked/>") + &run("", " checked"))),
        para(
            "",
            &(tick(r#"<w:default w:val="1"/><w:checked w:val="0"/>"#) + &run("", " not")),
        ),
        para(
            "",
            &(tick(r#"<w:default w:val="1"/>"#) + &run("", " by itself")),
        ),
    ]
    .concat();
    assert_reads(
        &doc(body),
        &[
            "Dock: south",
            "Dock: north",
            "Dock: gate 24",
            "☒ checked",
            "☐ not",
            "☒ by itself",
        ],
        &[],
    );
}

// ------------------------------------------------------------------------- titles and lists

#[test]
fn q29_each_paragraph_stands_under_its_title() {
    let styles = [
        style("paragraph", "H1", r#"<w:pPr><w:outlineLvl w:val="0"/></w:pPr>"#),
        style("paragraph", "Mine", r#"<w:basedOn w:val="H1"/>"#),
        r#"<w:style w:type="paragraph" w:styleId="x7"><w:name w:val="heading 2"/></w:style>"#.into(),
        r#"<w:style w:type="paragraph" w:styleId="x8"><w:name w:val="Heading 9"/></w:style>"#.into(),
        r#"<w:style w:type="paragraph" w:styleId="x9"><w:name w:val="heading 10"/></w:style>"#.into(),
        style("paragraph", "Text", r#"<w:basedOn w:val="H1"/><w:pPr><w:outlineLvl w:val="9"/></w:pPr>"#),
        r#"<w:style w:type="paragraph" w:default="1" w:styleId="N"><w:name w:val="Normal"/></w:style>"#.into(),
    ]
    .concat();
    let with = |id: &str, text: &str| para(&format!(r#"<w:pStyle w:val="{id}"/>"#), &run("", text));
    let body = [
        plain("before"),
        with("H1", "One"),
        plain("in one"),
        with("Mine", "Two"),
        with("Text", "in two"),
        with("H1", " "),
        table("", &[row("", &[cell("", "a cell")])]),
        with("x7", "Three"),
        para(r#"<w:outlineLvl w:val="3"/>"#, &run("", "Four")),
        format!(
            "<w:sdt><w:sdtPr/><w:sdtContent>{}</w:sdtContent></w:sdt>",
            plain("in four")
        ),
        with("x8", "Five"),
        with("x9", "in five"),
    ]
    .concat();
    let got = doc(body).styles(&styles).read().expect("read");
    let places: Vec<Place> = got.parts.iter().map(|part| part.0).collect();
    let under = |n, title| Place::Paragraph(n, title);
    assert_eq!(
        places,
        [
            under(1, None),
            under(2, None),
            under(3, Some(2)),
            under(4, None),
            under(5, Some(4)),
            under(6, Some(4)),
            under(7, None),
            under(8, None),
            under(9, Some(8)),
            under(10, None),
            under(11, Some(10)),
        ]
    );
}

/// A step of a list has the place its level gives it, over what its style says and under what it
/// says itself. Asked of Word 16.
/// Word can fold away what stands under a title, and a file can say that it is. A person who opens
/// it sees the title and nothing under it. Each case was asked of Word 16.
#[test]
fn q30_what_stands_under_a_folded_title_is_left_out() {
    let level = |level: u32| format!(r#"<w:pPr><w:outlineLvl w:val="{level}"/></w:pPr>"#);
    let folds = r#"<w:pPr><w:outlineLvl w:val="0"/><w15:collapsed/></w:pPr>"#;
    let named =
        r#"<w:style w:type="paragraph" w:styleId="Named"><w:name w:val="heading 2"/></w:style>"#;
    let styles = [
        style("paragraph", "H1", &level(0)),
        style("paragraph", "H2", &level(1)),
        style("paragraph", "Folds", folds),
        style("character", "Off", "<w:rPr><w:vanish/></w:rPr>"),
        named.to_string(),
    ]
    .concat();
    let title = |id: &str, more: &str, text: &str| {
        let of = format!(r#"<w:pStyle w:val="{id}"/>{more}"#);
        para(&of, &run("", text))
    };
    let folded = "<w15:collapsed/>";
    let mark = |look: &str| format!("{folded}<w:rPr>{look}</w:rPr>");
    let change = r#"w:id="1" w:author="a""#;
    let canary = plain("CANARY");
    let (one, next) = (title("H1", folded, "one"), title("H1", "", "next"));
    let control = |holds: &str| format!("<w:sdt><w:sdtContent>{holds}</w:sdtContent></w:sdt>");
    let ends = "<w:sectPr/>";
    let boxed = |holds: &str| {
        para(
            "",
            &(run("", "by") + &shape(100, 100, "", &text_box_of(holds))),
        )
    };
    let hidden: &[(LeftOut, u32)] = &[(HiddenText, 1)];
    type Folded = (String, &'static [&'static str], &'static [(LeftOut, u32)]);
    let cases: Vec<Folded> = vec![
        (one.clone() + &canary + &next, &["one", "next"], hidden),
        (one.clone() + &canary, &["one"], hidden),
        (
            one.clone() + &title("H2", "", "CANARY") + &next,
            &["one", "next"],
            hidden,
        ),
        (
            title("H2", folded, "two") + &canary + &title("H2", "", "next") + &plain("seen"),
            &["two", "next", "seen"],
            hidden,
        ),
        (
            title("H2", folded, "two") + &canary + &next,
            &["two", "next"],
            hidden,
        ),
        (title("Folds", "", "one") + &canary, &["one"], hidden),
        (title("Named", folded, "two") + &canary, &["two"], hidden),
        (
            para(
                &format!(r#"<w:outlineLvl w:val="8"/>{folded}"#),
                &run("", "low"),
            ) + &canary,
            &["low"],
            hidden,
        ),
        (
            control(&one) + &control(&canary) + &next,
            &["one", "next"],
            hidden,
        ),
        // One with no letters folds too, and one with no letters ends what is folded.
        (title("H1", folded, "") + &canary, &[], hidden),
        (
            one.clone() + &canary + &title("H1", "", "") + &plain("seen"),
            &["one", "seen"],
            hidden,
        ),
        // Letters nobody sees do not keep a title from folding; a mark nobody sees does.
        (
            para(
                &format!(r#"<w:pStyle w:val="H1"/>{folded}"#),
                &run("<w:vanish/>", "CANARY"),
            ) + &canary,
            &[],
            &[(HiddenText, 2)],
        ),
        (
            title("H1", &mark("<w:vanish/>"), "one") + &plain("seen"),
            &["one", "seen"],
            &[],
        ),
        (
            title("H1", &mark(r#"<w:rStyle w:val="Off"/>"#), "one") + &plain("seen"),
            &["one", "seen"],
            &[],
        ),
        (
            title("H1", &mark(&format!("<w:del {change}/>")), "one") + &plain("seen"),
            &["one", "seen"],
            &[],
        ),
        (
            title("H1", &mark(&format!("<w:moveFrom {change}/>")), "one") + &plain("seen"),
            &["one", "seen"],
            &[],
        ),
        // The end of a section ends it.
        (
            one.clone() + &canary + &para(ends, &run("", "end")) + &plain("seen"),
            &["one", "end", "seen"],
            hidden,
        ),
        (
            title("H1", &format!("{folded}{ends}"), "one") + &canary,
            &["one"],
            hidden,
        ),
        // A title in a table, a box or a control does not end it as one of the text does.
        (
            one.clone() + &table("", &[row("", &[cell("", "CANARY")])]) + &canary + &next,
            &["one", "next"],
            &[(HiddenText, 2)],
        ),
        (
            one.clone() + &table("", &[row("", &[format!("<w:tc>{next}</w:tc>")])]) + &canary,
            &["one"],
            &[(HiddenText, 2)],
        ),
        (
            one.clone() + &boxed(&canary) + &next,
            &["one", "next"],
            &[(HiddenText, 2)],
        ),
        // Nor does one there fold anything.
        (
            table(
                "",
                &[row("", &[format!("<w:tc>{one}{}</w:tc>", plain("two"))])],
            ) + &plain("seen"),
            &["one two", "seen"],
            &[],
        ),
        (
            boxed(&(one.clone() + &plain("seen"))),
            &["by", "one", "seen"],
            &[],
        ),
        // What says that nothing is folded, or says it of what is no title.
        (
            title("H1", r#"<w15:collapsed w:val="0"/>"#, "one") + &plain("seen"),
            &["one", "seen"],
            &[],
        ),
        (
            para(folded, &run("", "text")) + &plain("seen"),
            &["text", "seen"],
            &[],
        ),
        (
            para(
                &format!(r#"<w:outlineLvl w:val="9"/>{folded}"#),
                &run("", "text"),
            ) + &plain("seen"),
            &["text", "seen"],
            &[],
        ),
    ];
    for (body, texts, left_out) in &cases {
        let got = doc(&**body).styles(&styles).read();
        let got = got.unwrap_or_else(|why| panic!("{why:?}: {body}"));
        let read: Vec<&str> = got.parts.iter().map(|part| part.1.as_str()).collect();
        assert_eq!(
            (&read[..], &got.left_out[..]),
            (*texts, *left_out),
            "{body}"
        );
    }

    // A note its text names nowhere else is not on the page, and what is folded has no place there.
    let named = |id: u32| run_of(&format!(r#"<w:footnoteReference w:id="{id}"/>"#));
    let body = para(
        &format!(r#"<w:pStyle w:val="H1"/>{folded}"#),
        &(run("", "one") + &named(1)),
    ) + &para("", &named(2))
        + &title("H1", "", "next")
        + &para("", &(run("<w:vanish/>", "CANARY") + &named(3)));
    let notes = (1..=3)
        .map(|id| note(id, "", &plain(&format!("note {id}"))))
        .collect::<String>();
    let doc = doc(body)
        .styles(&styles)
        .part("footnotes.xml", "footnotes", notes);
    assert_reads(
        &doc,
        &["one", "next", "note 1", "note 3"],
        &[(HiddenText, 2)],
    );
}

/// Of a text in a box Word knows no title for what stands after the box.
#[test]
fn q29_a_title_in_a_box_is_none_of_the_text_after_it() {
    let styles = style(
        "paragraph",
        "H1",
        r#"<w:pPr><w:outlineLvl w:val="0"/></w:pPr>"#,
    );
    let title = |text: &str| para(r#"<w:pStyle w:val="H1"/>"#, &run("", text));
    let boxed = shape(100, 100, "", &text_box_of(&title("in a box")));
    let body = title("one") + &para("", &(run("", "by") + &boxed)) + &plain("under one");
    let got = doc(body).styles(&styles).read().expect("read");
    let under = |text: &str| {
        let part = got.parts.iter().find(|part| part.1 == text);
        match part.expect("its part").0 {
            Place::Paragraph(_, title) => title,
            place => panic!("{place:?}"),
        }
    };
    assert_eq!(under("under one"), under("by"));
}

#[test]
fn q30_a_step_a_list_puts_off_the_page_is_left_out() {
    let far = r#"<w:pPr><w:ind w:left="20000"/></w:pPr>"#;
    let near = r#"<w:pPr><w:ind w:left="720"/></w:pPr>"#;
    let framed =
        r#"<w:pPr><w:framePr w:w="1000" w:hSpace="0" w:hAnchor="page" w:x="20000"/></w:pPr>"#;
    let level = |n: u32, holds: &str| {
        format!(
            r#"<w:lvl w:ilvl="{n}"><w:numFmt w:val="bullet"/><w:lvlText w:val="-"/>{holds}</w:lvl>"#
        )
    };
    let list = |id: u32, zero: &str, one: &str| {
        format!(
            r#"<w:abstractNum w:abstractNumId="{id}">{}{}</w:abstractNum>"#,
            level(0, zero),
            level(1, one)
        )
    };
    let numbering = [
        list(1, far, near),
        list(2, near, far),
        list(3, framed, near),
        // By this number a paragraph says it is in no list.
        r#"<w:num w:numId="0"><w:abstractNumId w:val="1"/></w:num>"#.into(),
        r#"<w:abstractNum w:abstractNumId="4"><w:numStyleLink w:val="Linked"/></w:abstractNum>"#.into(),
        (1..5)
            .map(|n| format!(r#"<w:num w:numId="{n}"><w:abstractNumId w:val="{n}"/></w:num>"#))
            .collect::<String>(),
        format!(
            r#"<w:num w:numId="5"><w:abstractNumId w:val="1"/><w:lvlOverride w:ilvl="0">{}</w:lvlOverride></w:num>"#,
            level(0, near)
        ),
    ]
    .concat();
    let number = |id: u32| format!(r#"<w:numPr><w:numId w:val="{id}"/></w:numPr>"#);
    let at_one = r#"<w:numPr><w:ilvl w:val="1"/></w:numPr>"#;
    let indent = |left: u32| format!(r#"<w:ind w:left="{left}"/>"#);
    let named = |id: &str, below: &str, holds: &str| {
        let below = format!(r#"<w:basedOn w:val="{below}"/>"#);
        style("paragraph", id, &format!("{below}<w:pPr>{holds}</w:pPr>"))
    };
    let styles = [
        named("Far", "", &number(1)),
        named("FarOwn", "", &(number(1) + &indent(720))),
        named("FarChild", "Far", ""),
        named("NearChild", "Far", &indent(720)),
        named("Near", "", &number(2)),
        named("Indented", "", &indent(720)),
        named("FarOverIndent", "Indented", &number(1)),
        named("Deep", "", &indent(20000)),
        style(
            "numbering",
            "Linked",
            &format!("<w:pPr>{}</w:pPr>", number(1)),
        ),
    ]
    .concat();
    let using = |id: &str| format!(r#"<w:pStyle w:val="{id}"/>"#);
    for (says, is_seen) in [
        (number(0), true),
        (number(1), false),
        (number(1) + &indent(720), true),
        (number(1) + r#"<w:ind w:firstLine="10"/>"#, false),
        (number(2), true),
        (number(3), false),
        (number(4), false),
        (number(5), true),
        (number(9), true),
        (using("Indented") + &number(1), false),
        (using("Deep") + &number(2), true),
        (using("Far"), false),
        (using("FarOwn"), true),
        (using("FarChild"), false),
        (using("NearChild"), true),
        (using("FarOverIndent"), false),
        (using("Far") + &number(0), true),
        (using("Far") + at_one, true),
        (using("Near") + at_one, false),
        (using("Far") + &number(2), true),
    ] {
        let got = doc(para(&says, &run("", "text")) + &plain("end"))
            .styles(&styles)
            .part("numbering.xml", "numbering", &*numbering)
            .read()
            .expect("read");
        assert_eq!(got.parts.len() == 2, is_seen, "{says}: {got:?}");
    }
}

#[test]
fn q29_numbers_word_gives_by_itself_are_counted() {
    let level = |n: u32, holds: &str| format!(r#"<w:lvl w:ilvl="{n}">{holds}</w:lvl>"#);
    let decimal = r#"<w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/>"#;
    let numbering = [
        r#"<w:abstractNum w:abstractNumId="4">"#.to_string(),
        level(0, decimal),
        level(1, r#"<w:numFmt w:val="bullet"/><w:lvlText w:val="-"/>"#),
        level(2, r#"<w:numFmt w:val="none"/><w:lvlText w:val=""/>"#),
        level(3, r#"<w:numFmt w:val="decimal"/><w:lvlText w:val=""/>"#),
        level(4, &format!("{decimal}<w:rPr><w:vanish/></w:rPr>")),
        // Words a person sees before a step, by whatever name the file has them.
        level(5, r#"<w:numFmt w:val="none"/><w:lvlText w:val="Note"/>"#),
        level(6, r#"<w:numFmt w:val="bullet"/><w:lvlText w:val="CANARY"/>"#),
        level(7, r#"<w:numFmt w:val="bullet"/><w:lvlText w:val="o"/>"#),
        level(8, r#"<w:numFmt w:val="none"/><w:lvlText w:val="%8"/>"#),
        "</w:abstractNum>".into(),
        r#"<w:abstractNum w:abstractNumId="5"><w:numStyleLink w:val="Linked"/></w:abstractNum>"#.into(),
        // Words, too, though a digit stands in them.
        r#"<w:abstractNum w:abstractNumId="6">"#.into(),
        level(0, r#"<w:numFmt w:val="bullet"/><w:lvlText w:val="A1"/>"#),
        "</w:abstractNum>".into(),
        r#"<w:num w:numId="1"><w:abstractNumId w:val="4"/></w:num>"#.into(),
        r#"<w:num w:numId="4"><w:abstractNumId w:val="6"/></w:num>"#.into(),
        format!(r#"<w:num w:numId="2"><w:abstractNumId w:val="4"/><w:lvlOverride w:ilvl="1">{}</w:lvlOverride></w:num>"#, level(1, decimal)),
        r#"<w:num w:numId="3"><w:abstractNumId w:val="5"/></w:num>"#.into(),
    ]
    .concat();
    let number = |id: u32, level: u32| {
        format!(r#"<w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{id}"/></w:numPr>"#)
    };
    let styles = style(
        "paragraph",
        "Step",
        &format!("<w:pPr>{}</w:pPr>", number(1, 0)),
    ) + &style(
        "numbering",
        "Linked",
        &format!("<w:pPr>{}</w:pPr>", number(1, 0)),
    );
    let step = r#"<w:pStyle w:val="Step"/>"#;
    let numbered = [
        number(1, 0),
        step.to_string(),
        number(2, 1),
        number(3, 0),
        // A list the file does not have: Word numbers it from 1.
        number(9, 0),
        r#"<w:numPr><w:numId w:val="1"/></w:numPr>"#.into(),
        number(1, 5),
        number(1, 6),
        number(4, 0),
    ];
    let not = [
        number(1, 7),
        number(1, 8),
        number(1, 1),
        number(1, 2),
        number(1, 3),
        number(1, 4),
        format!("{step}{}", number(0, 0)),
        String::new(),
    ];
    let count = |lists: &[String]| {
        let body: String = lists
            .iter()
            .map(|list| para(list, &run("", "step")))
            .collect();
        let empty = para(&number(1, 0), "");
        let doc =
            doc(body + &empty)
                .styles(&styles)
                .part("numbering.xml", "numbering", &*numbering);
        doc.read().expect("read").left_out
    };
    assert_eq!(count(&numbered), [(ListNumber, 9)]);
    assert_eq!(count(&not), []);
}

// ------------------------------------------------------------------------- tables

#[test]
fn q29_a_row_is_one_line_with_its_columns_in_place() {
    let two = format!(
        "<w:tc>{}{}</w:tc>",
        plain("one"),
        para(
            "",
            "<w:r><w:t>two</w:t><w:br/><w:t>three</w:t><w:tab/><w:t>four</w:t></w:r>"
        )
    );
    let inner = format!(
        "<w:tc>{}</w:tc>",
        table("", &[row("", &[cell("", "in"), cell("", "side")])])
    );
    let body = table(
        "",
        &[
            row(
                "",
                &[
                    cell("", "part"),
                    cell("", ""),
                    cell("", "place"),
                    cell("", ""),
                ],
            ),
            row(
                "",
                &[cell(r#"<w:gridSpan w:val="2"/>"#, "wide"), cell("", "dock")],
            ),
            row(
                r#"<w:gridBefore w:val="1"/>"#,
                &[cell("", "in"), cell("", "place")],
            ),
            row("", &[cell("", ""), cell("", " ")]),
            row("", &[two, inner]),
            format!(
                "<w:sdt><w:sdtContent>{}</w:sdtContent></w:sdt>",
                row(
                    "",
                    &[format!(
                        "<w:sdt><w:sdtContent>{}</w:sdtContent></w:sdt>",
                        cell("", "held")
                    )]
                )
            ),
        ],
    );
    assert_reads(
        &doc(body),
        &[
            "part\t\tplace",
            "wide\t\tdock",
            "\tin\tplace",
            "one two three four\tin side",
            "held",
        ],
        &[],
    );
}

#[test]
fn q30_cells_rows_and_tables_a_person_does_not_see_are_left_out() {
    let (first, more) = (r#"<w:vMerge w:val="restart"/>"#, "<w:vMerge/>");
    let low = |height: u32| format!(r#"<w:trHeight w:val="{height}" w:hRule="exact"/>"#);
    let body = [
        table(
            "",
            &[
                // Under nothing: Word shows it.
                row("", &[cell(more, "alone"), cell("", "a")]),
                row("", &[cell("", "over"), cell(first, "tall")]),
                row("", &[cell("", "b"), cell(more, "CANARY-1")]),
                row("", &[cell(r#"<w:gridSpan w:val="2"/>"#, "c")]),
                row("", &[cell("", "d"), cell(more, "after")]),
                row(
                    "",
                    &[
                        cell(r#"<w:hMerge w:val="restart"/>"#, "e"),
                        cell("<w:hMerge/>", "CANARY-2"),
                    ],
                ),
                row(&low(1), &[cell("", "CANARY-3"), cell("", "CANARY-3b")]),
                row(
                    r#"<w:hidden/><w:trHeight w:val="1"/>"#,
                    &[cell("", "shown")],
                ),
            ],
        ),
        table(
            r#"<w:tblInd w:w="-20000" w:type="dxa"/>"#,
            &[
                row("", &[cell("", "CANARY-4")]),
                row("", &[cell("", "CANARY-4b")]),
            ],
        ),
        table(
            r#"<w:tblStyle w:val="Gone"/>"#,
            &[row("", &[cell("", "CANARY-5")])],
        ),
        plain("end"),
    ]
    .concat();
    let styles = style("table", "Gone", "<w:rPr><w:vanish/></w:rPr>");
    assert_reads(
        &doc(body).styles(&styles),
        &[
            "alone\ta",
            "over\ttall",
            "b",
            "c",
            "d\tafter",
            "e",
            "shown",
            "end",
        ],
        // One for each cell, and one for the table off the page.
        &[(HiddenText, 6)],
    );
    let marks = doc(table("", &[row(&low(140), &[cell("", "low")])]))
        .read()
        .expect("read");
    assert_eq!(marks.parts[0].2, [Mark::Tiny]);
}

/// A table's style may hide some of its cells: which they are, Word counts from their place and
/// from what the table asks for. Every case here was asked of Word 16 (`docs/sources.md`).
#[test]
fn q30_cells_a_table_style_hides_are_left_out() {
    let hidden = "<w:rPr><w:vanish/></w:rPr>";
    let part = |kind: &str, holds: &str| {
        format!(r#"<w:tblStylePr w:type="{kind}">{holds}</w:tblStylePr>"#)
    };
    let hides = |kind: &str| part(kind, hidden);
    let bands = r#"<w:tblPr><w:tblStyleRowBandSize w:val="1"/><w:tblStyleColBandSize w:val="1"/></w:tblPr>"#;
    let bare = r#"<w:tblStyle w:val="S"/>"#.to_string();
    let bits = |bits: &str| format!(r#"<w:tblStyle w:val="S"/><w:tblLook w:val="{bits}"/>"#);
    let all = bits("01E0");
    // Four rows of three cells, named by their row and column.
    let grid = |heads: &[u32]| -> Vec<String> {
        (1..5)
            .map(|n| {
                let head = if heads.contains(&n) {
                    "<w:tblHeader/>"
                } else {
                    ""
                };
                let cells: Vec<String> = ["a", "b", "c"]
                    .iter()
                    .map(|column| cell("", &format!("{column}{n}")))
                    .collect();
                row(head, &cells)
            })
            .collect()
    };
    let check = |style_: &str, table_: &str, heads: &[u32], gone: &str| {
        let styles = style("table", "S", style_);
        let got = doc(table(table_, &grid(heads))).styles(&styles).read();
        let got = got.unwrap_or_else(|why| panic!("{style_}: {why:?}"));
        let read: String = got.parts.iter().map(|part| part.1.clone() + " ").collect();
        for n in 1..5 {
            for column in ["a", "b", "c"] {
                let name = format!("{column}{n}");
                let is_gone = gone.split(' ').any(|gone| gone == name);
                assert_eq!(!read.contains(&name), is_gone, "{style_} {table_}: {name}");
            }
        }
    };
    // Without a word of the table's own: the first row, the first column and bands of rows.
    check(&hides("firstRow"), &bare, &[], "a1 b1 c1");
    check(&hides("lastRow"), &bare, &[], "");
    check(&hides("firstCol"), &bare, &[], "a1 a2 a3 a4");
    check(&hides("lastCol"), &bare, &[], "");
    check(&hides("nwCell"), &bare, &[], "a1");
    check(
        &(bands.to_string() + &hides("band1Horz")),
        &bare,
        &[],
        "a1 b1 c1 a3 b3 c3",
    );
    check(&(bands.to_string() + &hides("band1Vert")), &bare, &[], "");
    // A style may say something of each of its parts, as Word's own do.
    let kinds = [
        "wholeTable",
        "firstRow",
        "lastRow",
        "firstCol",
        "lastCol",
        "band1Horz",
        "band2Horz",
        "band1Vert",
        "band2Vert",
        "neCell",
        "nwCell",
        "seCell",
    ];
    let more: String = kinds
        .map(|kind| part(kind, "<w:rPr><w:b/></w:rPr>"))
        .concat();
    check(
        &(bands.to_string() + &more + &hides("swCell")),
        &all,
        &[],
        "a4",
    );
    // Bands of no rows are none.
    let none = bands.replace(r#"w:val="1""#, r#"w:val="0""#);
    check(&(none + &hides("band1Horz")), &bare, &[], "");
    // A row may ask for other parts than its table does.
    let asks = |of_the_row: &str| {
        let more = format!(r#"<w:tr><w:tblPrEx><w:tblLook w:val="{of_the_row}"/></w:tblPrEx>"#);
        let rows = [
            row("", &[cell("", "a1"), cell("", "b1")]),
            row("", &[cell("", "a2"), cell("", "b2")]).replace("<w:tr>", &more),
        ];
        doc(table(&bits("0000"), &rows)).styles(&style("table", "S", &hides("firstCol")))
    };
    assert_reads(&asks("0000"), &["a1\tb1", "a2\tb2"], &[]);
    assert_reads(&asks("0080"), &["a1\tb1", "\tb2"], &[(HiddenText, 1)]);
    // The only cell of a table is in the first row's last corner and in the last row's first. It
    // has the looks of one of them, and of neither when both have some.
    for (corners, is_seen) in [
        (hides("neCell"), false),
        (hides("swCell"), false),
        (hides("neCell") + &hides("swCell"), true),
    ] {
        let only = doc(table(&all, &[row("", &[cell("", "only")])]));
        let got = only.styles(&style("table", "S", &corners)).read();
        assert_eq!(
            got.expect("read").parts.len(),
            usize::from(is_seen),
            "{corners}"
        );
    }
    // The table asks by a number, or by words, which count over it.
    check(&hides("firstRow"), &bits("0000"), &[], "");
    check(&hides("lastRow"), &all, &[], "a4 b4 c4");
    check(&hides("lastCol"), &all, &[], "c1 c2 c3 c4");
    check(&hides("neCell"), &all, &[], "c1");
    check(&hides("swCell"), &all, &[], "a4");
    check(&hides("seCell"), &all, &[], "c4");
    for (kind, word, gone) in [
        ("firstRow", "firstRow", "a1 b1 c1"),
        ("lastRow", "lastRow", "a4 b4 c4"),
        ("firstCol", "firstColumn", "a1 a2 a3 a4"),
        ("lastCol", "lastColumn", "c1 c2 c3 c4"),
    ] {
        let says = |bits: &str, says: u32| {
            format!(r#"<w:tblStyle w:val="S"/><w:tblLook w:val="{bits}" w:{word}="{says}"/>"#)
        };
        check(&hides(kind), &says("0000", 1), &[], gone);
        check(&hides(kind), &says("01E0", 0), &[], "");
    }
    // Bands need a size, begin after a first row or column with a look, and leave out a last one.
    check(&hides("band1Horz"), &all, &[], "");
    check(
        &(bands.to_string() + &hides("band2Vert")),
        &all,
        &[],
        "b1 b2 b3 b4",
    );
    let bold = |kind: &str| part(kind, "<w:rPr><w:b/></w:rPr>");
    let first = bands.to_string() + &bold("firstRow") + &hides("band1Horz");
    check(&first, &all, &[], "a2 b2 c2 a4 b4 c4");
    check(&first, &all, &[2], "a3 b3 c3");
    let last = bands.to_string() + &bold("lastRow") + &hides("band2Horz");
    check(&last, &all, &[], "a2 b2 c2");
    let columns = bands.to_string() + &bold("firstCol") + &hides("band1Vert");
    check(&columns, &all, &[], "b1 b2 b3 b4");
    let two = r#"<w:tblPr><w:tblStyleRowBandSize w:val="2"/></w:tblPr>"#.to_string();
    check(&(two + &hides("band2Horz")), &all, &[], "a3 b3 c3 a4 b4 c4");
    let five: Vec<String> = (0..5).map(|n| cell("", &format!("c{n}"))).collect();
    let five = table(&all, &[row("", &five)]);
    for (style_, seen) in [
        (hides("band1Vert"), "\tc1\t\tc3"),
        (hides("band2Vert"), "c0\t\tc2\t\tc4"),
        (bold("lastCol") + &hides("band1Vert"), "\tc1\t\tc3\tc4"),
        (bold("lastCol") + &hides("band2Vert"), "c0\t\tc2\t\tc4"),
        (bold("firstCol") + &hides("band1Vert"), "c0\t\tc2\t\tc4"),
        (bold("firstCol") + &hides("band2Vert"), "c0\tc1\t\tc3"),
    ] {
        let styles = style("table", "S", &(bands.to_string() + &style_));
        let got = doc(five.clone()).styles(&styles).read().expect("read");
        assert_eq!(got.parts[0].1, seen, "{style_}");
    }
    // Rows shown again on every page belong to the first, as long as they follow it.
    check(&hides("firstRow"), &bare, &[1, 2], "a1 b1 c1 a2 b2 c2");
    check(&hides("firstRow"), &bare, &[2], "a1 b1 c1 a2 b2 c2");
    check(&hides("firstRow"), &bare, &[1, 3], "a1 b1 c1");
    // The nearest counts: a corner over a row, a row over a column, a column over a band.
    let shows = |kind: &str| part(kind, r#"<w:rPr><w:vanish w:val="0"/></w:rPr>"#);
    let pair = |one: &str, other: &str| bands.to_string() + &hides(one) + &shows(other);
    check(&pair("firstRow", "nwCell"), &all, &[], "b1 c1");
    check(&pair("firstRow", "firstCol"), &all, &[], "a1 b1 c1");
    check(&pair("firstCol", "firstRow"), &all, &[], "a2 a3 a4");
    check(&pair("band2Horz", "firstCol"), &all, &[], "b2 c2 b4 c4");
    check(
        &pair("band1Vert", "band1Horz"),
        &all,
        &[],
        "a1 c1 a2 c2 a3 c3 a4 c4",
    );
    check(&pair("band1Horz", "band1Vert"), &all, &[], "b1 b3");
    // Twice hidden is hidden, the whole and a part of it.
    check(
        &(hidden.to_string() + &hides("firstRow")),
        &bare,
        &[],
        "a1 b1 c1 a2 b2 c2 a3 b3 c3 a4 b4 c4",
    );
    // Of two for one part the last counts, and one Word does not know not at all.
    check(&(hides("firstRow") + &bold("firstRow")), &bare, &[], "");
    check(&(hides("wholeTable") + &hides("firstrow")), &bare, &[], "");

    // The parts of the style it rests on count over the whole of its own.
    let styles = style("table", "P", &hides("firstRow"))
        + &style(
            "table",
            "S",
            r#"<w:basedOn w:val="P"/><w:rPr><w:vanish w:val="0"/></w:rPr>"#,
        );
    let small = |table_: &str, rows: &[String]| doc(table(table_, rows)).styles(&styles);
    let rows = [row("", &[cell("", "CANARY")]), row("", &[cell("", "x")])];
    assert_reads(&small(&bare, &rows), &["x"], &[(HiddenText, 1)]);
    // What a table in a cell holds has the looks of its own style.
    let inside = format!(
        "<w:tc>{}{}</w:tc>",
        table("", &[row("", &[cell("", "in")])]),
        para("", "")
    );
    assert_reads(&small(&bare, &[row("", &[inside])]), &["in"], &[]);
    // A row someone deleted is one like any other for them.
    let deleted = r#"<w:del w:id="1" w:author="a"/>"#;
    let rows = [row(deleted, &[cell("", "gone")]), row("", &[cell("", "x")])];
    let got = small(&bare, &rows).read().expect("read");
    assert_eq!(got.parts[0].1, "x");
    // A part may push its text out of the cell, or draw it with signs.
    let far = part(
        "firstRow",
        r#"<w:tcPr><w:tcMar><w:left w:w="20000" w:type="dxa"/></w:tcMar></w:tcPr>"#,
    );
    check(&far, &bare, &[], "a1 b1 c1");
    let far = part(
        "firstRow",
        r#"<w:tblPr><w:tblCellMar><w:left w:w="20000" w:type="dxa"/></w:tblCellMar></w:tblPr>"#,
    );
    check(&far, &bare, &[], "a1 b1 c1");
    let far = part("firstRow", r#"<w:pPr><w:ind w:left="20000"/></w:pPr>"#);
    check(&far, &bare, &[], "a1 b1 c1");
    let far = r#"<w:tcPr><w:tcMar><w:left w:w="20000" w:type="dxa"/></w:tcMar></w:tcPr>"#;
    check(far, &bare, &[], "a1 b1 c1 a2 b2 c2 a3 b3 c3 a4 b4 c4");
    let signs = part(
        "firstRow",
        r#"<w:rPr><w:rFonts w:ascii="Webdings"/></w:rPr>"#,
    );
    let styles = style("table", "S", &signs);
    let using = |table_: &str| doc(table(table_, &grid(&[]))).styles(&styles);
    assert_refused(&using(&bare), Why::UnreadableText);
    assert_eq!(using(&bits("0000")).read().expect("read").parts.len(), 4);
}

/// What does not fit a cell, or stands beside the page, is not seen.
#[test]
fn q30_a_cell_pushed_off_the_page_is_left_out() {
    let fixed = r#"<w:tblLayout w:type="fixed"/>"#;
    let wide = |wide: i32, more: &str| format!(r#"<w:tcW w:w="{wide}" w:type="dxa"/>{more}"#);
    let float = |across: i32| {
        format!(r#"<w:tblpPr w:horzAnchor="page" w:tblpX="{across}" w:tblpY="20000"/>"#)
    };
    let margin = r#"<w:tcMar><w:left w:w="20000" w:type="dxa"/></w:tcMar>"#;
    let own = |properties: &str, text: &str| {
        let text = para(properties, &run("", text));
        format!("<w:tc><w:tcPr>{}</w:tcPr>{text}</w:tc>", wide(2000, ""))
    };
    for (properties, cells, seen) in [
        (
            fixed.to_string(),
            vec![
                cell(&wide(20_000, ""), "a"),
                cell(&wide(2000, ""), "CANARY"),
            ],
            "a",
        ),
        // Word fits any other table on the page.
        (
            String::new(),
            vec![cell(&wide(20_000, ""), "a"), cell(&wide(2000, ""), "b")],
            "a\tb",
        ),
        (
            fixed.to_string(),
            vec![
                // It is as wide as what it leaves empty, and pushes the one after it.
                cell(&wide(2000, margin), "CANARY"),
                cell(&wide(2000, ""), "CANARY"),
            ],
            "",
        ),
        (
            fixed.to_string(),
            vec![cell(&wide(20_000, &margin.replace("20000", "9000")), "a")],
            "a",
        ),
        (
            fixed.to_string(),
            vec![cell(
                &wide(20_000, &margin.replace("20000", "11500")),
                "CANARY",
            )],
            "",
        ),
        (
            fixed.to_string(),
            vec![own(r#"<w:ind w:left="3000"/>"#, "CANARY"), cell("", "b")],
            "\tb",
        ),
        (
            fixed.to_string(),
            vec![cell("", "a"), own(r#"<w:ind w:left="-2000"/>"#, "CANARY")],
            "a",
        ),
        (float(20_000), vec![cell("", "CANARY")], ""),
        // Counted from the paper, and from the text, which begins an inch into it.
        (float(10_800), vec![cell("", "a")], "a"),
        (
            float(10_800).replace(r#"w:horzAnchor="page""#, r#"w:horzAnchor="text""#),
            vec![cell("", "CANARY")],
            "",
        ),
        // A place given by a word counts before one in numbers.
        (
            float(20_000).replace("w:tblpX=", r#"w:tblpXSpec="center" w:tblpX="#),
            vec![cell("", "a")],
            "a",
        ),
        // One that floats Word moves back from the left and from below.
        (float(-20_000), vec![cell("", "a")], "a"),
        (
            r#"<w:jc w:val="left"/><w:tblInd w:w="20000"/>"#.into(),
            vec![cell("", "CANARY")],
            "",
        ),
        (
            r#"<w:jc w:val="center"/><w:tblInd w:w="-20000"/>"#.into(),
            vec![cell("", "a")],
            "a",
        ),
        (
            r#"<w:tblInd w:w="-20000" w:type="pct"/>"#.into(),
            vec![cell("", "a")],
            "a",
        ),
        (
            r#"<w:tblInd w:w="20000"/>"#.into(),
            vec![cell("", "CANARY")],
            "",
        ),
        (
            r#"<w:tblStyle w:val="Off"/>"#.into(),
            vec![cell("", "CANARY")],
            "",
        ),
    ] {
        let styles = style(
            "table",
            "Off",
            r#"<w:tblPr><w:tblInd w:w="-20000"/></w:tblPr>"#,
        );
        let columns = format!("{properties}</w:tblPr><w:tblGrid/><w:tblPr>");
        let body = table(&columns, &[row("", &cells)]).replace("<w:tblPr></w:tblPr>", "");
        let hidden = body.matches("CANARY").count() as u32;
        let left_out = [(HiddenText, hidden)];
        let texts = [seen, "end"];
        assert_reads(
            &doc(body + &plain("end")).styles(&styles),
            &texts[usize::from(seen.is_empty())..],
            &left_out[..usize::from(hidden > 0)],
        );
    }

    let before = r#"<w:gridBefore w:val="1"/><w:wBefore w:w="20000" w:type="dxa"/>"#;
    let grid = r#"<w:tblGrid><w:gridCol w:w="20000"/><w:gridCol w:w="2000"/></w:tblGrid>"#;
    let rows = [
        row(before, &[cell("", "CANARY")]),
        row("", &[cell("", "a"), cell("", "CANARY")]),
    ];
    let body = format!(
        "<w:tbl><w:tblPr>{fixed}</w:tblPr>{grid}{}</w:tbl>",
        rows.concat()
    );
    assert_reads(&doc(body), &["a"], &[(HiddenText, 2)]);
}

/// Which cells of a row a person sees rests on where the row stands: at the right, in the middle,
/// with its first cell at the right, or with much left empty between its cells. Each case is Word's
/// answer, on a paper of 11,906 twentieths of a point with 9,026 for the text: `+` for a cell that
/// is seen, `-` for one that is not.
#[test]
fn q30_which_cells_are_seen_rests_on_where_their_row_stands() {
    const FIXED: &str = r#"<w:tblLayout w:type="fixed"/>"#;
    let side = |side: &str| format!(r#"<w:jc w:val="{side}"/>"#);
    let begins = |at: i32| format!(r#"<w:tblInd w:w="{at}" w:type="dxa"/>"#);
    let apart = |gap: i32| format!(r#"<w:tblCellSpacing w:w="{gap}" w:type="dxa"/>"#);
    let floats = |from: &str, side: &str| {
        format!(
            r#"<w:tblpPr w:horzAnchor="{from}" w:vertAnchor="page" w:tblpXSpec="{side}" w:tblpY="3000"/>"#
        )
    };
    let visual = "<w:bidiVisual/>";
    let seen = |says: &str, row_says: &str, wide: &[i32]| {
        let cells = wide.iter().enumerate().map(|(at, wide)| {
            cell(
                &format!(r#"<w:tcW w:w="{wide}" w:type="dxa"/>"#),
                &format!("T{at}"),
            )
        });
        let columns = wide
            .iter()
            .map(|wide| format!(r#"<w:gridCol w:w="{wide}"/>"#));
        let columns: String = columns.collect();
        let row = row(row_says, &cells.collect::<Vec<_>>());
        let body = format!(
            "<w:tbl><w:tblPr>{says}</w:tblPr><w:tblGrid>{columns}</w:tblGrid>{row}</w:tbl>{}{PAGE}",
            plain("after")
        );
        let got = doc(body).read().expect("read");
        let is_seen = |at: usize| {
            got.parts
                .iter()
                .any(|part| part.1.contains(&format!("T{at}")))
        };
        let seen: String = (0..wide.len())
            .map(|at| if is_seen(at) { '+' } else { '-' })
            .collect();
        let hidden = seen.matches('-').count() as u32;
        let said: u32 = got.left_out.iter().map(|(_, count)| count).sum();
        assert_eq!(said, hidden, "{says} {row_says} {wide:?}");
        seen
    };
    let (two, three) = ([12_000; 2], [15_000, 4000, 15_000]);
    let mut wrong = Vec::new();
    let mut look = |what: &str, says: String, row_says: &str, wide: &[i32]| {
        let got = seen(&says, row_says, wide);
        if got != what {
            wrong.push(format!("{says} {row_says} {wide:?}: {got} and not {what}"));
        }
    };
    let on_the_right = [side("right"), side("end")];
    for right in &on_the_right {
        look("--", format!("{right}{FIXED}"), "", &two);
        look("---", format!("{right}{FIXED}"), "", &three);
        look("--+", format!("{visual}{right}{FIXED}"), "", &three);
        // Word fits these on the page.
        look("+++", right.clone(), "", &three);
    }
    look("+-", FIXED.into(), "", &two);
    look("-+", side("center") + FIXED, "", &two);
    look("-++", side("center") + FIXED, "", &three);
    look(
        "++-",
        visual.to_owned() + &side("center") + FIXED,
        "",
        &three,
    );
    look("---", visual.to_owned() + FIXED, "", &three);
    // What the first row says of itself counts for the table, and leaves what it does not say.
    let more = "</w:trPr><w:tblPrEx><w:tblCellMar/></w:tblPrEx><w:trPr>";
    look("+--", FIXED.into(), more, &three);
    look("---", visual.to_owned() + FIXED, more, &three);
    // So does how wide the table is, which its cells share where nothing says how wide they are.
    let shared = |more: &str| {
        let says = format!(r#"{FIXED}<w:tblW w:w="40000" w:type="dxa"/>"#);
        let rows = [row(more, &[cell("", "seen"), cell("", "CANARY")])];
        doc(table(&says, &rows) + PAGE)
    };
    for more in ["", more] {
        assert_reads(&shared(more), &["seen"], &[(HiddenText, 1)]);
    }
    // An indent counts from the side its first cell stands at, and only at that side.
    for (what, says) in [
        ("+-", format!("{visual}{FIXED}{}", begins(3000))),
        ("++", format!("{visual}{FIXED}{}", begins(-3000))),
        ("-+", format!("{}{FIXED}{}", side("right"), begins(3000))),
        ("-+", format!("{}{FIXED}{}", side("right"), begins(-3000))),
    ] {
        look(what, says, "", &[6000, 6000]);
    }
    for (from, side, what) in [
        ("page", "right", "-+"),
        ("page", "outside", "-+"),
        ("margin", "right", "--"),
        ("text", "outside", "--"),
        ("page", "center", "-+"),
        ("text", "center", "-+"),
        ("page", "left", "+-"),
        ("margin", "inside", "+-"),
    ] {
        look(what, floats(from, side) + FIXED, "", &two);
    }
    // A table at a side of the paper is all on it.
    look("++", floats("page", "right") + FIXED, "", &[6000, 1000]);
    look("++", floats("page", "left") + FIXED, "", &[1000, 6000]);
    for (gap, what) in [(300, "++"), (1500, "++"), (2500, "+-"), (15_000, "--")] {
        look(what, FIXED.to_owned() + &apart(gap), "", &[2000, 2000]);
    }
    for (gap, right) in [(1000, "++"), (2000, "-+"), (3000, "-+"), (5000, "--")] {
        let left: String = right.chars().rev().collect();
        let gap = apart(gap) + FIXED;
        look(right, side("right") + &gap, "", &[2000, 2000]);
        look(&left, visual.to_owned() + &gap, "", &[2000, 2000]);
    }
    for (gap, what) in [(1000, "++"), (2000, "--"), (6000, "--")] {
        look(what, apart(gap), "", &[2000, 2000]);
    }
    // What a row says of itself: of its side the first one's word is that of the table.
    look("--", FIXED.into(), &side("right"), &two);
    look("+-", side("right") + FIXED, &side("left"), &two);
    look("--", FIXED.into(), &apart(6000), &[2000, 2000]);
    look("++", apart(6000) + FIXED, &apart(0), &[2000, 2000]);
    let before = r#"<w:gridBefore w:val="1"/><w:wBefore w:w="8000" w:type="dxa"/>"#;
    look("++", side("right") + FIXED, before, &[6000, 3000]);
    look("--", visual.to_owned() + FIXED, before, &[6000, 3000]);
    // One Word fits on the page still stands as far to the left as the file says.
    look("-+", begins(-3000), "", &[4500, 4500]);
    look("--", begins(-9000), "", &[4500, 4500]);
    look("--", begins(9000), "", &[4500, 4500]);
    look("++", side("right") + &begins(-9000), "", &[2000, 2000]);
    look("-+", visual.to_owned() + &begins(-9000), "", &[2000, 2000]);
    look("--", visual.to_owned() + &begins(9000), "", &[2000, 2000]);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The first row says for its table at which side it stands, a later one says it for nothing, and
/// of a table's style Word does not take that its first cell is the right one.
#[test]
fn q30_a_row_stands_where_its_table_does_whatever_it_says() {
    let fixed = r#"<w:tblLayout w:type="fixed"/>"#;
    let right = r#"<w:jc w:val="right"/>"#;
    let cells = |wide: i32, texts: [&str; 2]| {
        texts.map(|text| cell(&format!(r#"<w:tcW w:w="{wide}" w:type="dxa"/>"#), text))
    };
    let rows = |own: &str| {
        [
            row("", &cells(2000, ["a", "b"])),
            row(own, &cells(12_000, ["c", "CANARY"])),
        ]
    };
    let own = format!("<w:tblPrEx>{right}</w:tblPrEx>");
    for table in [
        table(fixed, &rows(right)),
        table(fixed, &rows("")).replacen("<w:trPr></w:trPr>", &own, 2),
    ] {
        let body = table.replacen(&own, "", 1) + PAGE;
        assert_reads(&doc(body), &["a\tb", "c"], &[(HiddenText, 1)]);
    }
    let styled = |says: &str, texts: [&str; 2]| {
        let styles = style("table", "S", &format!("<w:tblPr>{says}</w:tblPr>"));
        let says = format!(r#"<w:tblStyle w:val="S"/>{fixed}"#);
        doc(table(&says, &[row("", &cells(9000, texts))]) + PAGE).styles(&styles)
    };
    let gaps = r#"<w:tblCellSpacing w:w="6000" w:type="dxa"/>"#;
    let left_out = |count| [(HiddenText, count)];
    assert_reads(&styled("<w:bidiVisual/>", ["a", "b"]), &["a\tb"], &[]);
    assert_reads(&styled(right, ["CANARY", "b"]), &["\tb"], &left_out(1));
    assert_reads(&styled(gaps, ["CANARY", "CANARY"]), &[], &left_out(2));
}

/// A cell does not cut off a table that stands in it: only the page does.
#[test]
fn q30_a_table_in_a_cell_is_cut_off_by_the_page() {
    let fixed = r#"<w:tblLayout w:type="fixed"/>"#;
    let of = |wide: i32, holds: &str| {
        format!(r#"<w:tc><w:tcPr><w:tcW w:w="{wide}" w:type="dxa"/></w:tcPr>{holds}</w:tc>"#)
    };
    let mut cases: Vec<Case> = Vec::new();
    for (side, wide, is_seen) in [
        ("left", [5000, 5000], [true, true]),
        ("left", [9000, 300], [true, true]),
        ("right", [5000, 5000], [false, true]),
        ("right", [9000, 300], [false, true]),
        ("center", [9000, 300], [true, true]),
    ] {
        for at in [0, 1] {
            let texts = [0, 1].map(|own| if own == at { ten("", "") } else { para("", "") });
            let cells = [0, 1].map(|own| of(wide[own], &texts[own]));
            let says = format!(r#"<w:jc w:val="{side}"/>{fixed}"#);
            let inner = table(&says, &[row("", &cells)]) + &para("", "");
            let outer = [of(6000, &inner), of(1000, &plain("n"))];
            let body = table(fixed, &[row("", &outer)]) + PAGE;
            cases.push((is_seen[at], format!("{side}, {wide:?}, cell {at}"), body));
        }
    }
    assert_shown(&cases);
}

/// A cell that begins to the left of the page shows of its text what is on the page.
#[test]
fn q30_text_of_a_cell_partly_left_of_the_page_is_cut_off_there() {
    let fixed = r#"<w:tblLayout w:type="fixed"/>"#;
    let mut cases: Vec<Case> = Vec::new();
    let right = ten(r#"<w:jc w:val="right"/>"#, "");
    let long = para(
        "",
        &(run(r#"<w:sz w:val="20"/>"#, &"pay ".repeat(12))
            + &run(r#"<w:sz w:val="20"/>"#, "T0001")),
    );
    for at in [-1300, -1500, -2000, -2600, -4000] {
        for (is_seen, text) in [(at > -1700, &ten("", "")), (true, &right), (true, &long)] {
            let says = format!(r#"{fixed}<w:tblInd w:w="{at}" w:type="dxa"/>"#);
            let cell =
                format!(r#"<w:tc><w:tcPr><w:tcW w:w="6000" w:type="dxa"/></w:tcPr>{text}</w:tc>"#);
            let body = table(&says, &[row("", &[cell])]) + PAGE;
            cases.push((is_seen, format!("{at}, {text}"), body));
        }
    }
    assert_shown(&cases);
}

/// A table whose columns the file does not fix grows with what stands in it, as far as the text
/// around it goes: past that Word breaks its words, and then cuts them off. One wider than that by
/// the file's word grows up to the edge of the paper, and one in a cell of a fixed width not at all.
/// Each case is Word's answer, on a paper with 9,026 twentieths of a point for the text.
#[test]
fn q30_what_stands_past_the_room_a_table_grows_to_is_left_out() {
    let page = r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/></w:sectPr>"#;
    let bare = r#"<w:tcPr/>"#;
    let one = |table_: &str, cell_: &str, before: usize, indent: i32| {
        let text = ten(&format!(r#"<w:ind w:left="{indent}"/>"#), "");
        let mut cells = vec![cell("", "k"); before];
        cells.push(format!("<w:tc>{cell_}{text}</w:tc>"));
        table(table_, &[row("", &cells)])
    };
    let wide = |wide: &str| format!(r#"<w:tblW w:w="{wide}" w:type="dxa"/>"#);
    let share = |share: &str| format!(r#"<w:tblW w:w="{share}" w:type="pct"/>"#);
    let from = |from: i32| format!(r#"<w:tblInd w:w="{from}" w:type="dxa"/>"#);
    let own = |own: u32| format!(r#"<w:tcPr><w:tcW w:w="{own}" w:type="dxa"/></w:tcPr>"#);
    let far = |far: u32| {
        format!(r#"<w:tcPr><w:tcMar><w:left w:w="{far}" w:type="dxa"/></w:tcMar></w:tcPr>"#)
    };
    let mut cases: Vec<Case> = vec![(
        false,
        "past what the cell leaves empty".into(),
        one("", &far(9200), 0, 0) + page,
    )];
    for (table_, cell_, before, [seen, not]) in [
        (String::new(), bare, 0, [8900, 9000]),
        (String::new(), &*own(4000), 0, [8900, 9000]),
        (String::new(), &*own(12_000), 0, [8800, 9100]),
        (from(1000), bare, 0, [7900, 8100]),
        (from(3000), bare, 0, [5900, 6100]),
        (from(-1000), bare, 0, [9900, 10_100]),
        (r#"<w:jc w:val="center"/>"#.into(), bare, 0, [8900, 9100]),
        (wide("4000"), bare, 0, [8900, 9100]),
        (wide("8900"), bare, 0, [8800, 9200]),
        (share("5000"), bare, 0, [8800, 9200]),
        // The cells before it take room of their own.
        (String::new(), bare, 1, [8800, 9000]),
        (String::new(), bare, 10, [6500, 8000]),
        (String::new(), bare, 30, [5000, 6500]),
        // What the cell leaves empty before its text.
        (String::new(), &*far(3000), 0, [6000, 6300]),
        (String::new(), &*far(8900), 0, [0, 300]),
        // One wider than the text, from where it begins.
        (wide("9100"), bare, 0, [9900, 10_400]),
        (wide("12000"), bare, 0, [9700, 10_400]),
        (share("7500"), bare, 0, [9600, 10_400]),
        (share("150%"), bare, 0, [9600, 10_400]),
        (from(3000) + &wide("7000"), bare, 0, [6900, 7400]),
        (from(3000) + &wide("5000"), bare, 0, [5900, 6200]),
    ] {
        for (is_shown, indent) in [(true, seen), (false, not)] {
            let what = format!("{indent} in {table_} {cell_} after {before}");
            cases.push((is_shown, what, one(&table_, cell_, before, indent) + page));
        }
    }
    let fixed = |holds: String| {
        let cell = format!("<w:tc>{}{holds}<w:p/></w:tc>", own(5000));
        table(r#"<w:tblLayout w:type="fixed"/>"#, &[row("", &[cell])]) + page
    };
    let grid = |table_: String| {
        table_.replacen(
            "<w:tr>",
            r#"<w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid><w:tr>"#,
            1,
        )
    };
    for (is_shown, what, holds) in [
        (true, "a cell", one("", &own(4000), 0, 3000)),
        (false, "past a cell", one("", &own(4000), 0, 4000)),
        (true, "a column", grid(one("", bare, 0, 3000))),
        (false, "past a column", grid(one("", bare, 0, 4000))),
        (true, "a table", one(&wide("4000"), bare, 0, 3000)),
        (false, "past a table", one(&wide("4000"), bare, 0, 4000)),
        (true, "a share", one(&share("3000"), bare, 0, 2000)),
        (true, "no width", one("", bare, 0, 0)),
        (false, "past no width", one("", bare, 0, 1000)),
    ] {
        cases.push((is_shown, format!("{what}, fixed"), fixed(holds)));
    }
    // What is no wider for one table is no wider for one in that.
    let inner = |indent| {
        let cell = format!(
            "<w:tc>{}{}<w:p/></w:tc>",
            own(4000),
            one("", bare, 0, indent)
        );
        table("", &[row("", &[cell])])
    };
    // A text box gives a table the room between its margins, which the file says after the text.
    let in_a_box = |margins: &str, indent: i32| {
        let place = |way: &str| {
            format!(
                r#"<wp:position{way} relativeFrom="page"><wp:posOffset>1270000</wp:posOffset></wp:position{way}>"#
            )
        };
        let size = r#"<a:xfrm><a:ext cx="3175000" cy="1905000"/></a:xfrm>"#;
        let holds = one("", bare, 0, indent) + "<w:p/>";
        let shape = format!(
            r#"<a:graphic><a:graphicData><wps:wsp><wps:spPr>{size}</wps:spPr><wps:txbx><w:txbxContent>{holds}</w:txbxContent></wps:txbx><wps:bodyPr tIns="0" bIns="0" {margins}/></wps:wsp></a:graphicData></a:graphic>"#
        );
        let (across, down) = (place("H"), place("V"));
        let extent = r#"<wp:extent cx="3175000" cy="1905000"/>"#;
        format!(
            "<w:p><w:r><w:drawing><wp:anchor>{across}{down}{extent}{shape}</wp:anchor></w:drawing></w:r></w:p>{page}"
        )
    };
    let none = r#"lIns="0" rIns="0""#;
    let much = r#"lIns="0" rIns="1270000""#;
    for (is_shown, margins, indent) in [
        (true, none, 4500),
        (false, none, 5200),
        (true, much, 2700),
        (false, much, 3200),
    ] {
        let what = format!("{indent} in a box with {margins}");
        cases.push((is_shown, what, in_a_box(margins, indent)));
    }
    cases.push((true, "twice".into(), fixed(inner(0))));
    cases.push((false, "past twice".into(), fixed(inner(500))));
    assert_shown(&cases);
}

/// What is said of a cell or a row after what it holds counts for all of it, so it is read too
/// late. Of letters, what is said counts for those after it.
/// Each case is one Word was asked about (`docs/sources.md`): what of the word it shows, and the
/// word is read when that is about half.
#[test]
fn q30_a_word_at_the_edge_of_its_cell_is_read_when_half_of_it_is_seen() {
    let fixed = r#"<w:tblLayout w:type="fixed"/>"#;
    let empty = |above: i32, before: i32| {
        format!(
            r#"<w:tblCellMar><w:top w:w="{above}" w:type="dxa"/><w:left w:w="{before}" w:type="dxa"/></w:tblCellMar>"#
        )
    };
    let exact = |high: i32| format!(r#"<w:trHeight w:val="{high}" w:hRule="exact"/>"#);
    let to = |side: &str, left: i32, right: i32| {
        format!(r#"<w:ind w:left="{left}" w:right="{right}"/><w:jc w:val="{side}"/>"#)
    };
    let long = "dock ".repeat(60);
    let long = long.trim_end();
    for (properties, high, wide, says, points, text, is_seen) in [
        // What a cell leaves empty beside its text still shows what is pushed there.
        (
            fixed.to_string() + &empty(0, 200),
            None,
            2000,
            to("left", -300, 0),
            8,
            "T0001",
            true,
        ),
        (
            fixed.to_string() + &empty(0, 0),
            None,
            2000,
            to("left", -300, 0),
            8,
            "T0001",
            false,
        ),
        (
            fixed.to_string() + &empty(0, 200),
            None,
            2000,
            to("right", 0, -500),
            10,
            "T0001",
            false,
        ),
        // Text at the right or in the middle, in a cell as wide as the file says, or about so.
        (
            fixed.to_string(),
            None,
            2000,
            to("right", 0, -300),
            10,
            "T0001",
            false,
        ),
        (
            String::new(),
            None,
            2000,
            to("right", 0, -300),
            10,
            "T0001",
            false,
        ),
        (
            fixed.to_string(),
            None,
            2000,
            to("right", -300, 0),
            10,
            "T0001",
            true,
        ),
        (
            String::new(),
            None,
            2000,
            to("right", -300, 0),
            10,
            "T0001",
            true,
        ),
        (
            String::new(),
            None,
            2000,
            to("right", -1500, 1500),
            10,
            "T0001",
            true,
        ),
        (
            String::new(),
            None,
            2000,
            to("center", -1500, 1500),
            10,
            "T0001",
            false,
        ),
        // Word widens a cell for what does not fit it, unless the file fixes how wide it is.
        (
            String::new(),
            None,
            2000,
            to("left", 5000, 0),
            10,
            "T0001",
            true,
        ),
        (
            fixed.to_string(),
            None,
            2000,
            to("left", 5000, 0),
            10,
            "T0001",
            false,
        ),
        (
            String::new(),
            Some(280),
            100,
            String::new(),
            10,
            "T0001",
            true,
        ),
        (
            fixed.to_string(),
            Some(280),
            100,
            String::new(),
            10,
            "T0001",
            false,
        ),
        // It does not for words that go on in the next line.
        (
            String::new(),
            Some(280),
            2000,
            String::new(),
            10,
            long,
            false,
        ),
        // How high a line is, the letters in it say, and the paragraph's end only where there are none.
        (
            empty(100, 0),
            Some(200),
            2000,
            String::new(),
            6,
            "T0001",
            true,
        ),
        (
            empty(100, 0),
            Some(200),
            2000,
            String::new(),
            10,
            "T0001",
            false,
        ),
    ] {
        let letters = run(&format!(r#"<w:sz w:val="{}"/>"#, points * 2), text);
        let holds = para(&says, &letters);
        let one =
            format!(r#"<w:tc><w:tcPr><w:tcW w:w="{wide}" w:type="dxa"/></w:tcPr>{holds}</w:tc>"#);
        let line = row(&high.map(exact).unwrap_or_default(), &[one]);
        let body = table(&properties, &[line]);
        let (texts, hidden): (&[&str], &[_]) = if is_seen {
            (&[text], &[])
        } else {
            (&[], &[(LeftOut::HiddenText, 1)])
        };
        println!("{properties} {high:?} {wide} {says} {points}");
        assert_reads(&doc(body), texts, hidden);
    }
}

#[test]
fn q30_what_is_said_too_late_does_not_go_by_unseen() {
    let late = |cell: &str, row: &str, table: &str| {
        let cell = format!("<w:tc>{}{cell}</w:tc>", plain("x"));
        doc(format!("<w:tbl><w:tr>{cell}{row}</w:tr>{table}</w:tbl>"))
    };
    assert_reads(&late("", "", ""), &["x"], &[]);
    assert_refused(&late("<w:tcPr><w:vMerge/></w:tcPr>", "", ""), Why::Damaged);
    assert_refused(
        &late("", r#"<w:trPr><w:del w:id="1"/></w:trPr>"#, ""),
        Why::Damaged,
    );
    assert_refused(&late("", "", "<w:tblPr/>"), Why::Damaged);

    let vanish = "<w:rPr><w:vanish/></w:rPr>";
    let hides = r#"<w:pPr><w:pStyle w:val="PV"/></w:pPr>"#;
    let body = [
        format!("<w:p><w:r><w:t>one</w:t>{vanish}<w:t>CANARY</w:t></w:r></w:p>"),
        format!("<w:p><w:r><w:lastRenderedPageBreak/>{vanish}<w:t>CANARY</w:t></w:r></w:p>"),
        format!("<w:p><w:r><w:t>two</w:t>{vanish}</w:r></w:p>"),
        format!(r#"<w:p><w:bookmarkStart w:id="0"/>{hides}<w:r><w:t>CANARY</w:t></w:r></w:p>"#),
        format!(
            "<w:p><w:hyperlink>{}</w:hyperlink>{hides}</w:p>",
            run("", "three")
        ),
        // A style of one kind is none of another.
        para("", &run(r#"<w:rStyle w:val="PV"/>"#, "four")),
        para(r#"<w:pStyle w:val="CV"/>"#, &run("", "five")),
    ];
    let styles = style("paragraph", "PV", vanish)
        + &style("character", "CV", vanish)
        + &style("character", "D", vanish).replace("w:styleId", r#"w:default="1" w:styleId"#);
    assert_reads(
        &doc(body.concat()).styles(&styles),
        &["one", "two", "three", "four", "five"],
        &[(HiddenText, 3)],
    );
}

/// An indent is counted in twips or in letters, from the side a paragraph stands at.
#[test]
fn q30_a_paragraph_pushed_off_the_page_is_left_out_whichever_way() {
    let off = [
        r#"<w:ind w:leftChars="-20000" w:left="0"/>"#,
        r#"<w:ind w:leftChars="20000" w:left="0"/>"#,
        r#"<w:ind w:leftChars="0" w:left="-20000"/>"#,
        r#"<w:ind w:hanging="20000"/>"#,
        r#"<w:ind w:firstLine="100" w:hanging="20000"/>"#,
        r#"<w:ind w:right="-20000"/><w:jc w:val="right"/>"#,
        r#"<w:ind w:left="20000" w:right="-20000"/><w:jc w:val="center"/>"#,
        r#"<w:bidi/><w:ind w:left="-20000"/>"#,
        r#"<w:bidi/><w:ind w:left="20000"/>"#,
        r#"<w:bidi/><w:ind w:right="-20000"/><w:jc w:val="right"/>"#,
        r#"<w:framePr w:w="1"/>"#,
        r#"<w:framePr w:w="3000" w:h="60" w:hRule="exact"/>"#,
    ];
    let on = [
        r#"<w:ind w:firstLine="20000"/>"#,
        // A first line alone stands where the file puts it, whatever the others would do.
        r#"<w:ind w:left="-20000" w:firstLine="20000"/>"#,
        r#"<w:ind w:right="20000"/>"#,
        r#"<w:ind w:right="20000"/><w:jc w:val="right"/>"#,
        r#"<w:ind w:left="-20000"/><w:jc w:val="right"/>"#,
        r#"<w:bidi/><w:ind w:right="-20000"/>"#,
        r#"<w:framePr w:w="200" w:h="60"/>"#,
        r#"<w:jc w:val="center"/>"#,
    ];
    for properties in off {
        let body = para(properties, &run("", "CANARY")) + &plain("end");
        assert_reads(&doc(body), &["end"], &[(HiddenText, 1)]);
        // The same from a style.
        let styles = style("paragraph", "Off", &format!("<w:pPr>{properties}</w:pPr>"));
        let body = para(r#"<w:pStyle w:val="Off"/>"#, &run("", "CANARY")) + &plain("end");
        assert_reads(&doc(body).styles(&styles), &["end"], &[(HiddenText, 1)]);
    }
    // A line of its own out of sight takes the paragraph with it, also where the others are seen.
    let long = "The belt line stands. ".repeat(30);
    let half = "The belt line stands. ".repeat(6);
    for (properties, text) in [
        (r#"<w:ind w:hanging="20000"/>"#, &long),
        (r#"<w:ind w:left="-20000" w:firstLine="20000"/>"#, &half),
    ] {
        let body = para(properties, &run("", text.trim_end())) + &plain("end");
        assert_reads(&doc(body), &["end"], &[(HiddenText, 1)]);
    }
    // Lines longer than the page is wide are read as long as half of them is seen.
    let words = vec!["T0001"; 60].join(" ");
    for (right, is_shown) in [(-6000, true), (-14_000, false)] {
        let long = para(&format!(r#"<w:ind w:right="{right}"/>"#), &run("", &words));
        assert_shown(&[(is_shown, format!("{right}"), long + PAGE)]);
    }
    for properties in on {
        assert_reads(&doc(para(properties, &run("", "shown"))), &["shown"], &[]);
        // A long one is seen as well, unless its lines go on past the page: to its side, or, in a
        // narrow frame, down.
        if properties.contains("-20000") || properties.contains("framePr") {
            continue;
        }
        let long = "The belt line stands. ".repeat(100);
        let long = long.trim_end();
        assert_reads(&doc(para(properties, &run("", long))), &[long], &[]);
    }
}

/// Word cannot show a page with no room for its text, and one with a column past its edge hides
/// what stands there.
#[test]
fn q30_a_page_with_no_room_for_its_text_is_damaged() {
    let page = |holds: &str| doc(plain("CANARY") + &format!("<w:sectPr>{holds}</w:sectPr>"));
    let columns = r#"<w:cols w:num="2" w:equalWidth="0"><w:col w:w="2000" w:space="20000"/><w:col w:w="2000"/></w:cols>"#;
    for holds in [
        r#"<w:pgMar w:left="13000"/>"#,
        r#"<w:pgMar w:gutter="20000"/>"#,
        r#"<w:pgMar w:top="20000"/>"#,
        r#"<w:pgMar w:header="20000"/>"#,
        r#"<w:pgSz w:w="1" w:h="1"/>"#,
        columns,
        r#"<w:cols w:num="2" w:equalWidth="0"><w:col w:w="20000"/><w:col w:w="2000"/></w:cols>"#,
        r#"<w:cols w:num="2" w:space="20000"/>"#,
    ] {
        assert_refused(&page(holds), Why::Damaged);
    }
    let usual = r#"<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="-1440" w:header="708"/><w:cols w:num="3" w:space="720"/>"#;
    assert_reads(&page(usual), &["CANARY"], &[]);
}

/// Text says how far it stands from the edge of its column, and which column or page that is depends
/// on what stands before it: it is seen when the last column and each kind of page show it.
#[test]
fn q30_text_off_a_column_or_a_page_it_may_come_to_stand_on_is_left_out() {
    let sized = |wide: i32, high: i32, right: i32, more: &str| {
        format!(
            r#"<w:sectPr><w:pgSz w:w="{wide}" w:h="{high}"/><w:pgMar w:left="1440" w:right="{right}" w:top="1440" w:bottom="1440" {more}</w:sectPr>"#
        )
    };
    let usual = |more: &str| sized(12_240, 15_840, 1440, more);
    let two = usual(r#"/><w:cols w:num="2" w:space="0"/>"#);
    let apart = usual(r#"/><w:cols w:num="2" w:space="3000"/>"#);
    let three = usual(r#"/><w:cols w:num="3" w:space="500"/>"#);
    let listed = |says: &str| {
        usual(&format!(
            r#"/><w:cols w:num="2" w:space="0" {says}><w:col w:w="2000" w:space="0"/><w:col w:w="2000"/></w:cols>"#
        ))
    };
    let gutter = usual(r#"w:gutter="3000"/>"#);
    let gutter_right = usual(r#"w:gutter="3000"/><w:rtlGutter/>"#);
    let narrow = sized(12_240, 15_840, 8000, "/>");
    let turned = |way: &str| {
        let more = format!(r#"/><w:textDirection w:val="{way}"/>"#);
        sized(15_840, 8000, 1440, &more)
    };
    let (mirrored, at_top) = ("<w:mirrorMargins/>", "<w:gutterAtTop/>");
    for (what, settings, page, left, is_shown) in [
        ("two columns", "", two.clone(), 4400, true),
        ("two columns", "", two.clone(), 6500, false),
        ("two columns", "", two, -1000, true),
        ("two apart", "", apart.clone(), 3000, true),
        ("two apart", "", apart, 4700, false),
        ("three columns", "", three.clone(), 3000, true),
        ("three columns", "", three, 4500, false),
        // Those listed count only when the file says they are not all as wide.
        ("listed", "", listed(""), 5000, true),
        ("listed", "", listed(""), 7500, false),
        (
            "listed, equal",
            "",
            listed(r#"w:equalWidth="1""#),
            7500,
            false,
        ),
        ("listed, own", "", listed(r#"w:equalWidth="0""#), 7500, true),
        ("a gutter", "", gutter.clone(), -2500, true),
        ("a gutter at the top", at_top, gutter.clone(), -1000, true),
        ("a gutter at the top", at_top, gutter, -2500, false),
        (
            "a gutter at the right",
            "",
            gutter_right.clone(),
            -1000,
            true,
        ),
        ("a gutter at the right", "", gutter_right, -2500, false),
        ("uneven margins", "", narrow.clone(), 9000, true),
        ("mirrored", mirrored, narrow.clone(), 3500, true),
        ("mirrored", mirrored, narrow.clone(), 5000, false),
        ("mirrored", mirrored, narrow, -3000, false),
        ("turned", "", turned("tbRl"), 6000, true),
        ("turned", "", turned("tbRl"), 9000, false),
        ("turned up", "", turned("btLr"), 6000, true),
        ("turned up", "", turned("btLr"), 9000, false),
        ("not turned", "", turned("lrTbV"), 9000, true),
    ] {
        let body = ten(&format!(r#"<w:ind w:left="{left}"/>"#), "") + &plain("after") + &page;
        let hidden: &[_] = if is_shown { &[] } else { &[(HiddenText, 1)] };
        let got = doc(body)
            .part("settings.xml", "settings", settings)
            .read()
            .unwrap_or_else(|why| panic!("{what}: refused: {why:?}"));
        assert_eq!(got.parts.len(), 1 + usize::from(is_shown), "{what}, {left}");
        assert_eq!(got.left_out, hidden, "{what}, {left}");
    }
}

/// What Word puts in one frame, and what each place in the file says of it.
#[test]
fn q30_paragraphs_in_one_frame_push_one_another_out_of_it() {
    let framed = |says: &str, text: &str| {
        let letters = run(r#"<w:sz w:val="20"/>"#, text);
        para(&format!("<w:framePr {says}/>"), &letters)
    };
    let own = r#"w:w="3000" w:h="300" w:hRule="exact" w:wrap="around" w:vAnchor="page" w:hAnchor="page" w:x="2000" w:y="3000""#;
    let but = |old: &str, new: &str| own.replace(old, new);
    let with = |more: &str| format!("{own} {more}");
    let bare = r#"w:w="3000" w:h="300" w:hRule="exact""#;
    let bare_with = |more: &str| format!("{bare} {more}");
    let mut cases = vec![
        (own.to_owned(), own.to_owned(), false),
        // An order, or another way to say the same, makes no other frame.
        (
            own.into(),
            r#"w:y="3000" w:x="2000" w:h="15pt" w:hRule="exact" w:w="03000" w:wrap="around" w:hAnchor="page" w:vAnchor="page""#.into(),
            false,
        ),
        // A number goes before the word for a side.
        (own.into(), with(r#"w:xAlign="right""#), false),
        (own.into(), with(r#"w:yAlign="bottom""#), false),
        (bare.into(), bare_with(r#"w:xAlign="left""#), false),
        (bare.into(), bare_with(r#"w:xAlign="right""#), true),
        (bare.into(), bare_with(r#"w:x="0" w:xAlign="right""#), false),
        (bare.into(), bare_with(r#"w:yAlign="top""#), true),
        // Whether it is exact is the first one's to say.
        (own.into(), but("exact", "atLeast"), false),
        (but("exact", "atLeast"), own.into(), true),
        (own.into(), but("exact", "auto"), true),
    ];
    for more in [
        r#"w:hSpace="0""#,
        r#"w:vSpace="0""#,
        r#"w:anchorLock="1""#,
        r#"w:dropCap="none""#,
        r#"w:lines="2""#,
    ] {
        cases.push((own.into(), with(more), false));
    }
    for (more, is_another) in [
        (r#"w:wrap="auto""#, false),
        (r#"w:wrap="around""#, true),
        (r#"w:vAnchor="margin""#, false),
        (r#"w:vAnchor="text""#, true),
        (r#"w:hAnchor="text""#, false),
        (r#"w:hAnchor="margin""#, true),
        (r#"w:x="0""#, false),
        (r#"w:y="0""#, false),
        (r#"w:hSpace="100""#, true),
        (r#"w:vSpace="100""#, true),
    ] {
        cases.push((bare.into(), bare_with(more), is_another));
    }
    for (old, new) in [
        (r#"w:x="2000""#, r#"w:x="2010""#),
        (r#"w:y="3000""#, r#"w:y="6000""#),
        (r#"w:w="3000""#, r#"w:w="3010""#),
        (r#"w:h="300""#, r#"w:h="310""#),
    ] {
        cases.push((own.into(), but(old, new), true));
    }
    for (first, second, is_shown) in cases {
        let what = format!("{first}, then {second}");
        let body = framed(&first, "first") + &framed(&second, "T0001");
        assert_shown(&[(is_shown, what, body)]);
    }

    // What a paragraph says stands over its style's, one thing after the other.
    let page = r#"w:w="3000" w:hAnchor="page""#;
    let low = r#"w:w="3000" w:h="300" w:hRule="exact""#;
    for (style_says, own_says, first, second) in [
        (
            format!(r#"{page} w:xAlign="left""#),
            r#"w:x="20000""#,
            false,
            false,
        ),
        (
            format!(r#"{page} w:x="20000""#),
            r#"w:xAlign="left""#,
            true,
            true,
        ),
        (format!(r#"{page} w:x="20000""#), "", false, false),
        (
            format!(r#"{page} w:x="20000""#),
            r#"w:x="2000""#,
            true,
            true,
        ),
        (
            format!(r#"{page} w:x="10500""#),
            r#"w:vAnchor="page""#,
            true,
            true,
        ),
        (
            format!(r#"{page} w:x="10500""#),
            r#"w:hAnchor="text""#,
            false,
            false,
        ),
        (low.into(), r#"w:y="2000""#, true, false),
        (low.into(), "", true, false),
        // A height or its rule alone stands for both.
        (low.into(), r#"w:h="300""#, true, true),
        (low.into(), r#"w:hRule="exact""#, true, true),
        (
            r#"w:w="1" w:h="300" w:hRule="exact""#.into(),
            "",
            false,
            false,
        ),
        (
            r#"w:w="1" w:h="300" w:hRule="exact""#.into(),
            r#"w:w="0""#,
            true,
            false,
        ),
    ] {
        let styles = format!("<w:pPr><w:framePr {style_says}/></w:pPr>");
        let styles = style("paragraph", "F", &styles);
        let own = |text: &str| {
            let letters = run(r#"<w:sz w:val="20"/>"#, text);
            let says = format!(r#"<w:pStyle w:val="F"/><w:framePr {own_says}/>"#);
            para(&says, &letters)
        };
        let body = own("one") + &own("two") + &plain("after") + PAGE;
        let got = doc(body).styles(&styles).read().expect("read");
        let reads = |text: &str| got.parts.iter().any(|(_, read, _)| read.contains(text));
        let what = format!("{style_says}, over it {own_says}");
        assert_eq!([reads("one"), reads("two")], [first, second], "{what}");
    }
}

// ------------------------------------------------------------------------- shapes and pictures

/// A text box, or another shape, `across` and `down` its page in twentieths of a point.
fn shape(across: i64, down: i64, more: &str, holds: &str) -> String {
    format!("<w:r>{}</w:r>", drawing(across, down, more, holds))
}

fn drawing(across: i64, down: i64, more: &str, holds: &str) -> String {
    let emu = 635;
    format!(
        r#"<w:drawing><wp:anchor><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="page"><wp:posOffset>{}</wp:posOffset></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>{}</wp:posOffset></wp:positionV><wp:extent cx="1270000" cy="635000"/><wp:docPr id="1" name="CANARY" descr="CANARY" {more}/><a:graphic><a:graphicData uri="x">{holds}</a:graphicData></a:graphic></wp:anchor></w:drawing>"#,
        across * emu,
        down * emu
    )
}

fn text_box(text: &str) -> String {
    text_box_of(&plain(text))
}

fn text_box_of(holds: &str) -> String {
    format!("<wps:wsp><wps:txbx><w:txbxContent>{holds}</w:txbxContent></wps:txbx></wps:wsp>")
}

const PIC: &str =
    r#"<pic:pic><pic:nvPicPr><pic:cNvPr id="1" name="CANARY"/></pic:nvPicPr></pic:pic>"#;

#[test]
fn q29_a_text_box_stands_after_its_paragraph() {
    let vml = |style: &str, holds: &str| {
        format!(
            r#"<w:r><w:pict><v:shapetype id="t"><v:path/></v:shapetype><v:shape style="position:absolute;width:200pt;height:40pt;{style}">{holds}</v:shape></w:pict></w:r>"#
        )
    };
    let two_forms = |new: &str, old: &str| {
        format!(
            r#"<w:r><mc:AlternateContent><mc:Choice Requires="wps">{new}</mc:Choice><mc:Fallback>{old}</mc:Fallback></mc:AlternateContent></w:r>"#
        )
    };
    let old_box = |text: &str| {
        format!(
            "<v:textbox><w:txbxContent>{}</w:txbxContent></v:textbox>",
            plain(text)
        )
    };
    let title = r#"<w:outlineLvl w:val="0"/>"#;
    let body = [
        para(
            title,
            &(run("", "Title") + &shape(1440, 1440, "", &text_box("first box"))),
        ),
        para(
            "",
            &(run("", "words")
                + &two_forms(
                    &drawing(0, 0, "", &text_box("new form")),
                    &format!(
                        "<w:pict><v:shape>{}</v:shape></w:pict>",
                        old_box("CANARY-FALLBACK")
                    ),
                )),
        ),
        para("", &vml("margin-left:-20pt", &old_box("old form"))),
        table(
            "",
            &[row(
                "",
                &[format!(
                    "<w:tc>{}</w:tc>",
                    para(
                        "",
                        &(run("", "cell") + &shape(0, 0, "", &text_box("in it")))
                    )
                )],
            )],
        ),
    ]
    .concat();
    let got = doc(&*body).read().expect("read");
    let parts: Vec<_> = got
        .parts
        .iter()
        .map(|part| (part.0, part.1.as_str()))
        .collect();
    assert_eq!(
        parts,
        [
            (Place::Paragraph(1, None), "Title"),
            (Place::Paragraph(2, Some(1)), "first box"),
            (Place::Paragraph(3, Some(1)), "words"),
            (Place::Paragraph(4, Some(1)), "new form"),
            (Place::Paragraph(5, Some(1)), "old form"),
            (Place::Paragraph(6, Some(1)), "cell in it"),
        ]
    );
    assert_eq!(got.left_out, []);

    let body = [
        para("", &(run("", "body") + &shape(-20_000, 0, "", &text_box("CANARY-LEFT")))),
        para("", &shape(12_000, 0, "", &text_box("CANARY-RIGHT"))),
        para("", &shape(0, 17_000, "", &text_box("CANARY-DOWN"))),
        para("", &shape(0, 0, r#"hidden="1""#, &text_box("CANARY-HIDDEN"))),
        para(
            "",
            &shape(0, 0, "", &text_box("CANARY-HIDDEN"))
                .replace("<wps:wsp>", r#"<wps:wsp><wps:cNvPr id="2" name="x" hidden="1"/>"#),
        ),
        para("", &vml("visibility:hidden", &old_box("CANARY-OLD-HIDDEN"))),
        para("", &vml("margin-left:-3000pt", &old_box("CANARY-OLD-LEFT"))),
        para("", &shape(-20_000, 0, "", PIC)),
        r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:left="1440" w:top="1440"/></w:sectPr>"#.into(),
    ]
    .concat();
    assert_reads(&doc(body), &["body"], &[(HiddenText, 7)]);
}

/// A box cuts off what does not fit it. Its height is less what it leaves empty: by itself 3.6
/// points above and below.
#[test]
fn q30_what_does_not_fit_a_box_a_row_or_a_frame_is_left_out() {
    let sized = |wide: f64, high: f64, more: &str, holds: &str| {
        let points = |points: f64| (points * 12_700.0) as i64;
        let holds = format!(
            "<wps:wsp><wps:txbx><w:txbxContent>{holds}</w:txbxContent></wps:txbx><wps:bodyPr {more}</wps:bodyPr></wps:wsp>"
        );
        let size = format!(
            r#"<wp:extent cx="{}" cy="{}"/>"#,
            points(wide),
            points(high)
        );
        para(
            "",
            &shape(1440, 1440, "", &holds)
                .replace(r#"<wp:extent cx="1270000" cy="635000"/>"#, &size),
        )
    };
    let empty = |count: usize| "<w:p/>".repeat(count);
    let indented =
        |left: i32, text: &str| para(&format!(r#"<w:ind w:left="{left}"/>"#), &run("", text));
    let before = para(r#"<w:spacing w:before="2000"/>"#, &run("", "CANARY"));
    let seen = |text: &str| plain(text);
    for (body, texts, hidden) in [
        (sized(150.0, 9.0, ">", &seen("CANARY")), vec![], 1),
        (sized(150.0, 18.0, ">", &seen("box")), vec!["box"], 0),
        (
            sized(150.0, 9.0, r#"tIns="0" bIns="0">"#, &seen("box")),
            vec!["box"],
            0,
        ),
        (
            sized(150.0, 1.0, "><a:spAutoFit/>", &seen("box")),
            vec!["box"],
            0,
        ),
        (sized(0.0, 0.0, ">", &seen("CANARY")), vec![], 1),
        (
            sized(150.0, 40.0, r#"tIns="460000">"#, &seen("CANARY")),
            vec![],
            1,
        ),
        (
            sized(
                150.0,
                40.0,
                ">",
                &(seen("box") + &empty(6) + &seen("CANARY")),
            ),
            vec!["box"],
            1,
        ),
        (
            sized(150.0, 40.0, ">", &(seen("box") + &before)),
            vec!["box"],
            1,
        ),
        (
            sized(150.0, 40.0, ">", &(empty(1) + &seen("box"))),
            vec!["box"],
            0,
        ),
        (
            sized(
                150.0,
                40.0,
                ">",
                &(seen("box") + &indented(3_500, "CANARY")),
            ),
            vec!["box"],
            1,
        ),
        (
            sized(150.0, 100.0, r#"lIns="2000000">"#, &seen("beside")),
            vec!["beside"],
            0,
        ),
        (
            sized(150.0, 40.0, r#"lIns="20000000">"#, &seen("CANARY")),
            vec![],
            1,
        ),
        // Letters across a low one, said and not only by itself.
        (
            sized(
                200.0,
                5.0,
                r#"vert="horz" lIns="0" tIns="0" rIns="0" bIns="0">"#,
                &seen("CANARY"),
            ),
            vec![],
            1,
        ),
        // It has a name for a box after it, and there is none.
        (
            sized(
                150.0,
                25.0,
                ">",
                &(seen("one") + &seen("two") + &seen("three")),
            )
            .replace("<wps:txbx>", r#"<wps:txbx id="1">"#),
            vec!["one", "two"],
            1,
        ),
        // Letters that go up a narrow box.
        (
            sized(30.0, 200.0, r#"vert="vert270">"#, &seen("Along the side")),
            vec!["Along the side"],
            0,
        ),
    ] {
        let left_out = [(HiddenText, hidden)];
        assert_reads(&doc(body), &texts, &left_out[..usize::from(hidden > 0)]);
    }
    let cut = doc(sized(150.0, 15.0, ">", &seen("cut")))
        .read()
        .expect("read");
    assert_eq!(cut.parts[0].2, [Mark::Tiny]);

    let two = format!("<w:tc>{}{}</w:tc>", plain("first"), plain("CANARY"));
    let low = r#"<w:trHeight w:val="300" w:hRule="exact"/>"#;
    let frame = |y: i32| format!(r#"<w:framePr w:w="3000" w:h="300" w:hRule="exact" w:y="{y}"/>"#);
    let body = [
        table("", &[row(low, &[two, cell("", "b")])]),
        para(&frame(1), &run("", "framed")),
        para(&frame(1), &run("", "CANARY")),
        para(&frame(2), &run("", "in another")),
        // An empty end as low as this one leaves room.
        table(
            "",
            &[row(
                low,
                &[format!(
                    "<w:tc><w:p><w:pPr><w:rPr><w:sz w:val=\"2\"/></w:rPr></w:pPr></w:p>{}</w:tc>",
                    plain("c")
                )],
            )],
        ),
    ];
    assert_reads(
        &doc(body.concat()),
        &["first\tb", "framed", "in another", "c"],
        &[(HiddenText, 2)],
    );
}

/// Text of which most is seen is read, with a mark when more than about a word of it is not.
#[test]
fn q29_text_partly_out_of_sight_is_marked() {
    let words = |lines: usize, room: usize| "belt ".repeat(lines * room / 500).trim().to_string();
    let sized = |text: &str| run(r#"<w:sz w:val="20"/>"#, text);
    let long = words(5, 9_000);
    let indented = |left: i32, right: i32, text: &str| {
        let says = format!(r#"<w:ind w:left="{left}" w:right="{right}"/>"#);
        para(&says, &sized(text)) + PAGE
    };
    let in_a_row = |high: u32, lines: usize| {
        let cell =
            |holds: &str| format!(r#"<w:tc><w:tcPr><w:tcW w:w="4000"/></w:tcPr>{holds}</w:tc>"#);
        let text = para("", &sized(&words(lines, 3_800)));
        let height = format!(r#"<w:trHeight w:val="{high}" w:hRule="exact"/>"#);
        let cells = [cell(&plain("a")), cell(&text)];
        table("", &[row(&height, &cells)]) + PAGE
    };
    let one = |text: &str| ten(r#"<w:ind w:left="-1640"/>"#, "").replace("T0001", text) + PAGE;
    for (what, body, is_marked) in [
        ("within the page", indented(-1400, -1400, &long), false),
        ("past the left", indented(-5500, 0, &long), true),
        ("past the right", indented(0, -5500, &long), true),
        ("a part of a word", one("T0001"), false),
        ("room for all", in_a_row(1_500, 5), false),
        ("room for three lines of five", in_a_row(800, 5), true),
    ] {
        let got = doc(body)
            .read()
            .unwrap_or_else(|why| panic!("{what}: {why:?}"));
        let marks: &[Mark] = if is_marked { &[Mark::Partly] } else { &[] };
        assert_eq!(got.parts.len(), 1, "{what}");
        assert_eq!(got.parts[0].2, marks, "{what}");
        assert_eq!(got.left_out, [], "{what}");
    }
}

/// What a box leaves empty beside its text still shows what is pushed there, and its lines stand
/// under one another at the height Word gives them.
#[test]
fn q30_a_word_at_the_edge_of_its_box_is_read_when_half_of_it_is_seen() {
    let boxed = |says: &str, holds: &str| {
        let holds = format!(
            "<wps:wsp><wps:txbx><w:txbxContent>{holds}</w:txbxContent></wps:txbx><wps:bodyPr {says}/></wps:wsp>"
        );
        para("", &shape(1440, 1440, "", &holds))
    };
    let at = |side: &str, left: i32, right: i32| {
        let says = format!(r#"<w:ind w:left="{left}" w:right="{right}"/><w:jc w:val="{side}"/>"#);
        para(&says, &run("", "T0001"))
    };
    let spaced = r#"<w:spacing w:line="360" w:lineRule="auto"/>"#;
    let under = |lines: usize, says: &str| para(says, "").repeat(lines) + &plain("T0001");
    let (none, wide) = (r#"lIns="0" rIns="0""#, r#"lIns="254000" rIns="254000""#);
    for (says, holds, is_seen) in [
        (none, at("left", -200, 0), true),
        (none, at("left", -300, 0), false),
        ("", at("left", -300, 0), true),
        ("", at("left", -600, 0), false),
        (wide, at("left", -600, 0), true),
        (none, at("right", 0, -200), true),
        (none, at("right", 0, -300), false),
        ("", at("right", 0, -300), true),
        ("", at("right", 0, -600), false),
        (wide, at("right", 0, -600), true),
        // The box is 50 points high, 7 of them empty; the letters are of 10 points.
        ("", under(3, ""), true),
        ("", under(4, ""), false),
        ("", under(1, spaced), true),
        ("", under(3, spaced), false),
    ] {
        let (texts, hidden): (&[&str], &[_]) = if is_seen {
            (&["T0001"], &[])
        } else {
            (&[], &[(HiddenText, 1)])
        };
        println!("{says} {holds}");
        assert_reads(&doc(boxed(says, &holds)), texts, hidden);
    }
}

#[test]
fn q30_a_shape_off_the_page_is_not_seen_however_its_place_is_given() {
    let place = |new: &str, text: &str| {
        let old = r#"<wp:posOffset>0</wp:posOffset></wp:positionH>"#;
        para(
            "",
            &shape(0, 1440, "", &text_box(text)).replacen(old, new, 1),
        )
    };
    let part = |part: &str| {
        format!(
            "<mc:AlternateContent><mc:Choice Requires=\"wp14\"><wp14:pctPosHOffset>{part}</wp14:pctPosHOffset></mc:Choice><mc:Fallback><wp:posOffset>0</wp:posOffset></mc:Fallback></mc:AlternateContent></wp:positionH>"
        )
    };
    let simple = |flag: u8, text: &str| {
        let anchor =
            format!(r#"<wp:anchor simplePos="{flag}"><wp:simplePos x="-30000000" y="0"/>"#);
        let old = r#"<wp:anchor><wp:simplePos x="0" y="0"/>"#;
        para(
            "",
            &shape(0, 1440, "", &text_box(text)).replace(old, &anchor),
        )
    };
    // A group ten times as fine as the page, with a box in it.
    let grouped = |across: i64, down: i64, from: &str, text: &str| {
        let own = format!(
            r#"<wps:wsp><wps:spPr><a:xfrm><a:off x="{across}" y="{down}"/><a:ext cx="12700000" cy="6350000"/></a:xfrm></wps:spPr><wps:txbx><w:txbxContent>{}</w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp>"#,
            plain(text)
        );
        para(
            "",
            &shape(
                1440,
                1440,
                "",
                &format!(
                    r#"<wpg:wgp><wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1270000" cy="635000"/>{from}<a:chExt cx="12700000" cy="6350000"/></a:xfrm></wpg:grpSpPr>{own}</wpg:wgp>"#
                ),
            ),
        )
    };
    let group = |across: i64, text: &str| grouped(across, 0, r#"<a:chOff x="0" y="0"/>"#, text);
    // The group counts its places from here.
    let far = r#"<a:chOff x="700000000" y="900000000"/>"#;
    let old = |shape: &str, more: &str, text: &str| {
        para(
            "",
            &format!(
                r#"<w:r><w:pict><v:shape style="position:absolute;{shape}"><v:textbox {more}><w:txbxContent>{}</w:txbxContent></v:textbox></v:shape></w:pict></w:r>"#,
                plain(text)
            ),
        )
    };
    let old_group = |across: i64, text: &str| {
        old(&format!("left:{across};top:0;width:500;height:500"), "", text)
            .replace("<w:pict>", r#"<w:pict><v:group style="position:absolute;margin-left:50pt;width:200pt;height:100pt" coordorigin="0,0" coordsize="1000,1000">"#)
            .replace("</w:pict>", "</v:group></w:pict>")
    };
    let body = [
        place(&part("20000"), "a fifth"),
        place(&part("-500000"), "CANARY"),
        simple(0, "not simple"),
        simple(1, "CANARY"),
        group(0, "grouped"),
        group(100_000_000, "CANARY"),
        // A group in a group.
        group(0, "grouped twice")
            .replacen("<wps:wsp>", "<wpg:grpSp><wps:wsp>", 1)
            .replacen("</wps:wsp>", "</wps:wsp></wpg:grpSp>", 1),
        grouped(0, 0, "", "grouped with no beginning"),
        grouped(700_000_000, 900_000_000, far, "counted from far"),
        grouped(0, 900_000_000, far, "CANARY"),
        grouped(700_000_000, 0, far, "CANARY"),
        grouped(0, 160_000_000, "", "CANARY"),
        grouped(0, 60_000_000, "", "grouped lower"),
        old("width:200pt;height:8pt", "", "CANARY"),
        old(
            "width:200pt;height:8pt",
            r#"style="mso-fit-shape-to-text:t""#,
            "fits",
        ),
        old("width:200pt;height:40pt", r#"inset="0,35pt,0,0""#, "CANARY"),
        old("left:-3000pt;width:200pt;height:40pt", "", "CANARY"),
        old("margin-left:50pt", "", "no size"),
        old_group(100, "in an old group"),
        old_group(9_000, "CANARY"),
        // An old group counts from its origin, whose second number may be left out.
        old_group(90_100, "from far away").replace("0,0", "90000,0"),
        old_group(90_100, "from half an origin").replace("0,0", "90000"),
        old_group(100, "CANARY").replace("0,0", "90000,0"),
        old_group(100, "CANARY").replace("0,0", "0,90000"),
    ];
    let seen = [
        "a fifth",
        "not simple",
        "grouped",
        "grouped twice",
        "grouped with no beginning",
        "counted from far",
        "grouped lower",
        "fits",
        "no size",
        "in an old group",
        "from far away",
        "from half an origin",
    ];
    assert_reads(&doc(body.concat()), &seen, &[(HiddenText, 12)]);
}

/// Word shows text in some of the old lines and not in others, by points Delego does not follow.
/// No program writes any there.
#[test]
fn q30_text_in_an_old_line_refuses_the_file() {
    let old = |name: &str, holds: &str| {
        doc(plain("text")
            + &para(
                "",
                &format!(
                    r#"<w:r><w:pict><v:{name} style="position:absolute;margin-left:50pt;width:200pt;height:50pt"><v:textbox><w:txbxContent>{holds}</w:txbxContent></v:textbox></v:{name}></w:pict></w:r>"#
                ),
            ))
    };
    for name in ["line", "polyline", "arc", "curve"] {
        assert_refused(&old(name, &plain("CANARY")), Why::UnreadableText);
        assert_reads(&old(name, "<w:p/>"), &["text"], &[]);
    }
    for name in ["shape", "rect", "roundrect", "oval", "image"] {
        let got = old(name, &plain("in it")).read().expect("read");
        assert_eq!(got.parts.len(), 2, "{name}: {got:?}");
    }
}

/// Rows and cells may stand inside other things that show nothing themselves.
#[test]
fn q29_rows_and_cells_are_read_whatever_stands_around_them() {
    for (begins, ends) in [
        ("<w:sdt><w:sdtContent>", "</w:sdtContent></w:sdt>"),
        ("<w:customXml>", "</w:customXml>"),
        ("<w:ins>", "</w:ins>"),
        ("<w:moveTo>", "</w:moveTo>"),
    ] {
        let inside = |holds: String| format!("{begins}{holds}{ends}");
        let rows = [
            row("", &[cell("", "a"), inside(cell("", "b"))]),
            inside(row("", &[cell("", "c"), cell("", "d")])),
        ];
        let body = table("", &rows) + &inside(plain("e") + &plain("f"));
        let got = doc(body).read().expect("read");
        let read: Vec<&str> = got.parts.iter().map(|part| part.1.as_str()).collect();
        assert_eq!(
            (read, got.left_out.len()),
            (vec!["a\tb", "c\td", "e", "f"], 0),
            "{begins}"
        );
    }
}

/// Word shows a shape only where one can stand, and text only in a box.
#[test]
fn q30_a_box_where_word_knows_of_none_is_not_seen() {
    let boxed = text_box("CANARY");
    let content = format!("<w:txbxContent>{}</w:txbxContent>", plain("CANARY"));
    let old = |holds: &str| format!("<w:r><w:pict>{holds}</w:pict></w:r>");
    for run in [
        shape(0, 1440, "", &format!("<odd:x>{boxed}</odd:x>")),
        shape(0, 1440, "", &format!("<odd:wsp>{content}</odd:wsp>")),
        shape(
            0,
            1440,
            "",
            &format!("<wps:wsp><a:extLst><a:ext>{boxed}</a:ext></a:extLst></wps:wsp>"),
        ),
        shape(0, 1440, "", &format!("<wps:wsp>{content}</wps:wsp>")),
        shape(
            0,
            1440,
            "",
            &format!("<wps:wsp><wps:txbx><odd:x>{content}</odd:x></wps:txbx></wps:wsp>"),
        ),
        old(&format!("<v:textbox>{content}</v:textbox>")),
        old(&format!("<v:shape>{content}</v:shape>")),
        old(&format!(
            "<v:shape><v:path><v:textbox>{content}</v:textbox></v:path></v:shape>"
        )),
        old(&format!(
            "<odd:x><v:shape><v:textbox>{content}</v:textbox></v:shape></odd:x>"
        )),
    ] {
        let got = doc(para("", &run)).read().expect("read");
        assert_eq!(got.parts, [], "{run}");
        assert!(
            got.left_out.contains(&(HiddenText, 1)),
            "{run}: {:?}",
            got.left_out
        );
    }
    // What stands in a group counts its place from the group, also after a picture in it.
    let xfrm = |across: i64, more: &str| {
        format!(
            r#"<a:xfrm><a:off x="{across}" y="0"/><a:ext cx="1270000" cy="635000"/>{more}</a:xfrm>"#
        )
    };
    let group = |picture: i64, across: i64| {
        let own = text_box("T0001").replace(
            "<wps:txbx>",
            &format!("<wps:spPr>{}</wps:spPr><wps:txbx>", xfrm(across, "")),
        );
        let begins = xfrm(
            0,
            r#"<a:chOff x="90000000" y="0"/><a:chExt cx="1270000" cy="635000"/>"#,
        );
        let picture = format!(
            "<pic:pic><pic:spPr>{}</pic:spPr></pic:pic>",
            xfrm(picture, "")
        );
        let all = format!("<wpg:wgp><wpg:grpSpPr>{begins}</wpg:grpSpPr>{picture}{own}</wpg:wgp>");
        doc(para("", &shape(1440, 1440, "", &all)))
    };
    assert_reads(&group(90_000_000, 90_000_000), &["T0001"], &[(Picture, 1)]);
    assert_reads(&group(90_000_000, 0), &[], &[(HiddenText, 1), (Picture, 1)]);
    assert_reads(&group(0, 90_000_000), &["T0001"], &[]);
    // One that begins beside the page and is wide enough to reach it.
    assert_reads(&group(88_450_600, 90_000_000), &["T0001"], &[(Picture, 1)]);
}

/// Text that does not fit a box may go on in another. Which of them shows it is not known.
#[test]
fn q30_text_that_goes_on_in_another_box_is_not_taken_for_seen() {
    let boxed = |id: &str, lines: usize| {
        let holds = plain("line").repeat(lines);
        format!(
            "<wps:wsp><wps:txbx{id}><w:txbxContent>{holds}</w:txbxContent></wps:txbx></wps:wsp>"
        )
    };
    let next = r#"<wps:wsp><wps:linkedTxbx id="1" seq="1"/></wps:wsp>"#;
    let two = |id: &str, lines: usize, next: &str| {
        doc(para(
            "",
            &(shape(1440, 1440, "", &boxed(id, lines)) + &shape(1440, 9000, "", next)),
        ))
    };
    let id = r#" id="1""#;
    assert_reads(&two(id, 2, next), &["line"; 2], &[]);
    assert_refused(&two(id, 9, next), Why::UnreadableText);
    // No box goes on from it, so what does not fit is not seen.
    let got = two(id, 9, "<odd:x/>").read().expect("read");
    assert!(got.parts.len() < 5 && got.left_out[0].0 == HiddenText);
    let old = |lines: usize| {
        let holds = plain("line").repeat(lines);
        doc(para(
            "",
            &format!(
                r##"<w:r><w:pict><v:shape style="width:200pt;height:50pt"><v:textbox style="mso-next-textbox:#b"><w:txbxContent>{holds}</w:txbxContent></v:textbox></v:shape></w:pict></w:r>"##
            ),
        ))
    };
    assert_reads(&old(2), &["line"; 2], &[]);
    assert_refused(&old(9), Why::UnreadableText);
}

// ------------------------------------------------------------------------- where things stand

/// One text and what goes with it, and whether Word 16 shows a person at least half of it.
type Case = (bool, String, String);

/// Each case in a file of its own: the text is read, or it is left out and that is said.
#[track_caller]
fn assert_shown(cases: &[Case]) {
    for (is_shown, what, body) in cases {
        let file = doc(format!("{body}{}", plain("after")));
        let got = file
            .read()
            .unwrap_or_else(|why| panic!("{what}: refused: {why:?}"));
        let reads = got.parts.iter().any(|(_, text, _)| text.contains("T0001"));
        let hidden = got.left_out.iter().filter(|(what, _)| *what == HiddenText);
        let hidden: u32 = hidden.map(|(_, count)| count).sum();
        assert_eq!((reads, hidden), (*is_shown, u32::from(!is_shown)), "{what}");
    }
}

const PAGE: &str = r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:left="1440" w:right="1440" w:top="1440" w:bottom="1440"/></w:sectPr>"#;

/// Letters of ten points, which is what the measures in twips below are about.
fn ten(properties: &str, letters: &str) -> String {
    let letters = run(&format!(r#"<w:sz w:val="20"/>{letters}"#), "T0001");
    para(properties, &letters)
}

fn line(twentieths: i32, rule: &str) -> String {
    format!(r#"<w:spacing w:line="{twentieths}" w:lineRule="{rule}"/>"#)
}

/// A cell of three inches or so, in a row of this height.
fn in_a_cell(exact: Option<i32>, holds: &str) -> String {
    let height = exact.map(|high| format!(r#"<w:trHeight w:val="{high}" w:hRule="exact"/>"#));
    let cell = format!(r#"<w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr>{holds}</w:tc>"#);
    table("", &[row(&height.unwrap_or_default(), &[cell])])
}

/// A text box of 100 by 40 points with nothing empty at its sides, which stands as `at` says.
fn a_box(at: &str, holds: &str) -> String {
    format!(
        r#"<w:drawing>{at}<wp:extent cx="1270000" cy="508000"/><a:graphic><a:graphicData uri="x"><wps:wsp><wps:txbx><w:txbxContent>{holds}</w:txbxContent></wps:txbx><wps:bodyPr lIns="0" tIns="0" rIns="0" bIns="0"/></wps:wsp></a:graphicData></a:graphic>"#
    )
}

fn floating(across: (&str, i64), down: (&str, i64), holds: &str) -> String {
    let place = |name: &str, (from, at): (&str, i64)| {
        let at = at * 635;
        format!(r#"<wp:{name} relativeFrom="{from}"><wp:posOffset>{at}</wp:posOffset></wp:{name}>"#)
    };
    let at = place("positionH", across) + &place("positionV", down);
    let drawing = a_box(&format!("<wp:anchor>{at}"), holds);
    format!("<w:r>{drawing}</wp:anchor></w:drawing></w:r>")
}

fn in_line(holds: &str) -> String {
    let drawing = a_box("<wp:inline>", holds);
    format!("<w:r>{drawing}</wp:inline></w:drawing></w:r>")
}

/// A shape 200 by 100 points large, 100 points from the left and the top of its page, with nothing
/// empty at the sides of its text. `turned` and `outline` are what it says of those.
fn outlined(turned: &str, outline: &str, [across, down, wide, high]: [i64; 4]) -> String {
    let place = |name: &str, at: i64| {
        let at = at * 635;
        format!(r#"<wp:{name} relativeFrom="page"><wp:posOffset>{at}</wp:posOffset></wp:{name}>"#)
    };
    let (cx, cy) = (wide * 635, high * 635);
    let at = place("positionH", across) + &place("positionV", down);
    let text = ten("", "");
    para(
        "",
        &format!(
            r#"<w:r><w:drawing><wp:anchor>{at}<wp:extent cx="{cx}" cy="{cy}"/><a:graphic><a:graphicData uri="x"><wps:wsp><wps:spPr><a:xfrm {turned}><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm>{outline}</wps:spPr><wps:txbx><w:txbxContent>{text}</w:txbxContent></wps:txbx><wps:bodyPr lIns="0" tIns="0" rIns="0" bIns="0"/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>"#
        ),
    )
}

/// Text stands in the room its shape's outline leaves for it. Where that is none, Word shows none.
/// Each case is Word's answer.
#[test]
fn q30_text_an_outline_leaves_no_room_for_is_left_out() {
    const LARGE: [i64; 4] = [2000, 2000, 4000, 2000];
    let mut cases: Vec<Case> = Vec::new();
    let mut look = |is_shown: bool, outline: String| {
        let body = outlined("", &outline, LARGE) + PAGE;
        cases.push((is_shown, outline, body));
    };
    let own = |rect: &str| {
        format!(
            r#"<a:custGeom><a:avLst/><a:gdLst/>{rect}<a:pathLst><a:path w="100" h="100"/></a:pathLst></a:custGeom>"#
        )
    };
    let rect = |l: &str, t: &str, r: &str, b: &str| {
        own(&format!(r#"<a:rect l="{l}" t="{t}" r="{r}" b="{b}"/>"#))
    };
    look(true, rect("0", "0", "r", "b"));
    look(true, rect("l", "t", "r", "b"));
    look(false, own(""));
    look(false, rect("0", "0", "0", "0"));
    look(false, rect("90000000", "0", "99000000", "b"));
    look(false, rect("0", "0", "r", "1"));
    look(false, rect("0", "0", "1", "b"));
    // A place worked out from others is not known.
    look(false, rect("x1", "0", "r", "b"));
    let named = |name: &str, settings: &[(&str, i64)]| {
        let settings = settings
            .iter()
            .map(|(name, value)| format!(r#"<a:gd name="{name}" fmla="val {value}"/>"#));
        let settings: String = settings.collect();
        format!(r#"<a:prstGeom prst="{name}"><a:avLst>{settings}</a:avLst></a:prstGeom>"#)
    };
    for name in [
        "rect",
        "ellipse",
        "moon",
        "mathMinus",
        "leftBrace",
        "wedgeRoundRectCallout",
    ] {
        look(true, named(name, &[]));
    }
    for name in ["line", "straightConnector1", "bentConnector3"] {
        look(false, named(name, &[]));
    }
    for name in ["chartPlus", "chartStar", "chartX"] {
        look(false, named(name, &[]));
    }
    // A star whose points reach its middle has no room, however many they are.
    for points in [4, 5, 6, 7, 8, 10, 12, 16, 24, 32] {
        look(true, named(&format!("star{points}"), &[]));
        look(false, named(&format!("star{points}"), &[("adj", 0)]));
    }
    look(true, named("rect", &[("adj", 0)]));
    look(
        true,
        named("rightArrow", &[("adj1", 50_000), ("adj2", 50_000)]),
    );
    look(
        true,
        named("rightArrow", &[("adj1", 35_000), ("adj2", 75_000)]),
    );
    look(false, named("rightArrow", &[("adj1", 0)]));
    look(
        false,
        named("rightArrow", &[("adj1", 1000), ("adj2", 50_000)]),
    );
    look(false, named("rightArrow", &[("adj9", 50_000)]));
    look(true, named("mathMinus", &[("adj1", 23_520)]));
    look(false, named("mathMinus", &[("adj", 0)]));
    look(
        true,
        named(
            "star5",
            &[("adj", 19_098), ("hf", 105_146), ("vf", 110_557)],
        ),
    );
    look(false, named("star5", &[("adj", 19_098), ("hf", 0)]));
    look(
        true,
        named(
            "wedgeRoundRectCallout",
            &[("adj1", -900_000), ("adj3", 16_667)],
        ),
    );
    look(
        false,
        named("wedgeRoundRectCallout", &[("adj3", -1_000_000)]),
    );
    assert_shown(&cases);
}

/// How far from the left, the top, the right and the bottom of a shape Word 16 drew text that
/// fills it, in points: its outline with what that says of itself, and whether the shape is 300
/// points wide and 210 high, or 210 wide and 300 high. Without a place Word showed none of it.
const ROOMS: &str = "
line|wide|
line|high|
lineInv|wide|
lineInv|high|
triangle|wide|75 105 76 1
triangle|high|52 150 53 1
rtTriangle|wide|25 123 126 19
rtTriangle|high|17 175 88 26
rect|wide|0 0 1 1
rect|high|0 0 1 1
diamond|wide|75 53 76 54
diamond|high|52 75 53 76
parallelogram|wide|47 33 48 33
parallelogram|high|39 56 40 56
trapezoid|wide|35 25 36 2
trapezoid|high|35 50 36 1
nonIsoscelesTrapezoid|wide|35 25 36 2
nonIsoscelesTrapezoid|high|35 50 36 1
pentagon|wide|57 50 58 1
pentagon|high|40 71 41 0
hexagon|wide|42 30 43 31
hexagon|high|35 50 36 51
heptagon|wide|30 42 30 42
heptagon|high|21 60 21 62
octagon|wide|31 31 31 31
octagon|high|31 31 31 31
decagon|wide|28 40 29 41
decagon|high|20 58 21 59
dodecagon|wide|40 28 41 28
dodecagon|high|28 40 29 41
star4|wide|123 87 124 87
star4|high|86 124 87 124
star5|wide|93 80 93 51
star5|high|65 115 66 72
star6|wide|50 53 51 54
star6|high|35 75 36 76
star7|wide|67 42 67 55
star7|high|47 60 47 77
star8|wide|46 32 47 34
star8|high|32 46 33 46
star10|wide|41 53 42 54
star10|high|29 75 30 76
star12|wide|70 50 71 52
star12|high|49 71 50 71
star16|wide|70 50 71 52
star16|high|49 71 50 71
star24|wide|70 50 71 52
star24|high|49 71 50 71
star32|wide|70 50 71 52
star32|high|49 71 50 71
roundRect|wide|10 10 11 11
roundRect|high|10 10 11 11
round1Rect|wide|0 0 11 1
round1Rect|high|0 0 11 1
round2SameRect|wide|10 10 11 1
round2SameRect|high|10 10 11 1
round2DiagRect|wide|10 10 11 11
round2DiagRect|high|10 10 11 11
snipRoundRect|wide|10 10 18 1
snipRoundRect|high|10 10 18 1
snip1Rect|wide|0 18 18 0
snip1Rect|high|0 18 18 0
snip2SameRect|wide|17 18 18 0
snip2SameRect|high|17 18 18 0
snip2DiagRect|wide|17 18 18 19
snip2DiagRect|high|17 18 18 19
plaque|wide|25 25 25 26
plaque|high|25 25 25 26
ellipse|wide|44 31 45 31
ellipse|high|31 44 31 44
teardrop|wide|44 31 45 31
teardrop|high|31 44 31 44
homePlate|wide|0 0 53 1
homePlate|high|0 0 53 1
chevron|wide|105 0 106 1
chevron|high|0 0 1 1
pieWedge|wide|88 62 1 0
pieWedge|high|61 88 1 0
pie|wide|44 31 45 31
pie|high|31 44 31 44
blockArc|wide|0 0 1 106
blockArc|high|0 0 1 151
donut|wide|44 31 45 31
donut|high|31 44 31 44
noSmoking|wide|44 31 45 31
noSmoking|high|31 44 31 44
rightArrow|wide|0 53 53 54
rightArrow|high|0 75 53 76
leftArrow|wide|52 53 1 54
leftArrow|high|52 75 1 76
upArrow|wide|75 53 76 0
upArrow|high|52 53 53 0
downArrow|wide|75 0 76 53
downArrow|high|52 0 53 52
stripedRightArrow|wide|33 53 53 54
stripedRightArrow|high|33 75 53 76
notchedRightArrow|wide|52 53 53 54
notchedRightArrow|high|52 75 53 76
bentUpArrow|wide|0 158 27 0
bentUpArrow|high|0 248 27 0
leftRightArrow|wide|52 53 53 54
leftRightArrow|high|52 75 53 76
upDownArrow|wide|75 53 76 54
upDownArrow|high|52 53 53 54
leftUpArrow|wide|26 131 53 26
leftUpArrow|high|26 222 53 26
leftRightUpArrow|wide|26 131 27 26
leftRightUpArrow|high|26 222 27 26
quadArrow|wide|24 82 24 81
quadArrow|high|24 127 24 126
leftArrowCallout|wide|105 0 1 1
leftArrowCallout|high|73 0 1 1
rightArrowCallout|wide|0 0 106 1
rightArrowCallout|high|0 0 74 1
upArrowCallout|wide|0 74 1 3
upArrowCallout|high|0 105 1 1
downArrowCallout|wide|0 0 1 76
downArrowCallout|high|0 0 1 106
leftRightArrowCallout|wide|78 0 78 1
leftRightArrowCallout|high|54 0 55 1
upDownArrowCallout|wide|0 55 1 57
upDownArrowCallout|high|0 78 1 78
quadArrowCallout|wide|78 55 78 57
quadArrowCallout|high|54 78 55 78
bentArrow|wide|0 0 1 1
bentArrow|high|0 0 1 1
uturnArrow|wide|0 0 1 1
uturnArrow|high|0 0 1 1
circularArrow|wide|53 40 54 41
circularArrow|high|40 53 41 53
leftCircularArrow|wide|53 40 54 41
leftCircularArrow|high|40 53 41 53
leftRightCircularArrow|wide|53 40 54 41
leftRightCircularArrow|high|40 53 41 53
curvedRightArrow|wide|0 0 1 1
curvedRightArrow|high|0 0 1 1
curvedLeftArrow|wide|0 0 1 1
curvedLeftArrow|high|0 0 1 1
curvedUpArrow|wide|0 0 1 1
curvedUpArrow|high|0 0 1 1
curvedDownArrow|wide|0 0 1 1
curvedDownArrow|high|0 0 1 1
swooshArrow|wide|0 0 1 1
swooshArrow|high|0 0 1 1
cube|wide|0 53 53 0
cube|high|0 53 53 0
can|wide|0 53 1 29
can|high|0 53 1 29
lightningBolt|wide|122 73 108 74
lightningBolt|high|85 104 75 103
heart|wide|50 53 51 70
heart|high|35 75 36 101
sun|wide|97 68 98 68
sun|high|68 97 69 99
moon|wide|44 50 151 51
moon|high|31 72 106 74
smileyFace|wide|44 31 45 31
smileyFace|high|31 44 31 44
irregularSeal1|wide|64 62 69 75
irregularSeal1|high|45 88 48 108
irregularSeal2|wide|75 62 97 55
irregularSeal2|high|52 89 68 79
foldedCorner|wide|0 0 1 36
foldedCorner|high|0 0 1 36
bevel|wide|26 26 27 26
bevel|high|26 26 27 26
frame|wide|26 26 27 26
frame|high|26 26 27 26
halfFrame|wide|0 0 1 1
halfFrame|high|0 0 1 1
corner|wide|0 105 1 1
corner|high|0 0 106 1
diagStripe|wide|0 0 76 53
diagStripe|high|0 0 53 76
chord|wide|44 31 45 31
chord|high|31 44 31 44
arc|wide|150 0 1 106
arc|high|105 0 1 151
leftBracket|wide|88 5 1 6
leftBracket|high|61 5 1 6
rightBracket|wide|0 5 89 6
rightBracket|high|0 5 62 6
leftBrace|wide|194 5 1 6
leftBrace|high|136 5 1 6
rightBrace|wide|0 5 195 6
rightBrace|high|0 5 136 6
bracketPair|wide|10 10 11 11
bracketPair|high|10 10 11 11
bracePair|wide|22 23 23 5
bracePair|high|22 23 23 5
callout1|wide|0 0 1 1
callout1|high|0 0 1 1
callout2|wide|0 0 1 1
callout2|high|0 0 1 1
callout3|wide|0 0 1 1
callout3|high|0 0 1 1
accentCallout1|wide|0 0 1 1
accentCallout1|high|0 0 1 1
accentCallout2|wide|0 0 1 1
accentCallout2|high|0 0 1 1
accentCallout3|wide|0 0 1 1
accentCallout3|high|0 0 1 1
borderCallout1|wide|0 0 1 1
borderCallout1|high|0 0 1 1
borderCallout2|wide|0 0 1 1
borderCallout2|high|0 0 1 1
borderCallout3|wide|0 0 1 1
borderCallout3|high|0 0 1 1
accentBorderCallout1|wide|0 0 1 1
accentBorderCallout1|high|0 0 1 1
accentBorderCallout2|wide|0 0 1 1
accentBorderCallout2|high|0 0 1 1
accentBorderCallout3|wide|0 0 1 1
accentBorderCallout3|high|0 0 1 1
wedgeRectCallout|wide|0 0 1 1
wedgeRectCallout|high|0 0 1 1
wedgeRoundRectCallout|wide|10 10 11 11
wedgeRoundRectCallout|high|10 10 11 11
wedgeEllipseCallout|wide|44 31 45 31
wedgeEllipseCallout|high|31 44 31 44
cloudCallout|wide|41 32 63 42
cloudCallout|high|29 46 44 61
cloud|wide|41 32 63 42
cloud|high|29 46 44 61
ribbon|wide|75 35 76 1
ribbon|high|52 50 53 1
ribbon2|wide|75 0 76 36
ribbon2|high|52 0 53 51
ellipseRibbon|wide|75 53 76 9
ellipseRibbon|high|52 75 53 11
ellipseRibbon2|wide|75 7 76 55
ellipseRibbon2|high|52 10 53 77
leftRightRibbon|wide|105 35 106 36
leftRightRibbon|high|98 50 99 51
verticalScroll|wide|26 26 27 15
verticalScroll|high|26 26 27 15
horizontalScroll|wide|26 26 14 26
horizontalScroll|high|26 26 14 26
wave|wide|0 53 1 54
wave|high|0 75 1 76
doubleWave|wide|0 26 1 26
doubleWave|high|0 38 1 39
plus|wide|0 53 1 54
plus|high|52 0 53 1
flowChartProcess|wide|0 0 1 1
flowChartProcess|high|0 0 1 1
flowChartDecision|wide|75 53 76 54
flowChartDecision|high|52 75 53 76
flowChartInputOutput|wide|60 0 61 1
flowChartInputOutput|high|42 0 43 1
flowChartPredefinedProcess|wide|37 0 38 1
flowChartPredefinedProcess|high|26 0 27 1
flowChartInternalStorage|wide|37 26 0 0
flowChartInternalStorage|high|26 38 1 0
flowChartDocument|wide|0 0 1 42
flowChartDocument|high|0 0 1 61
flowChartMultidocument|wide|0 36 42 10
flowChartMultidocument|high|0 51 30 11
flowChartTerminator|wide|14 31 15 31
flowChartTerminator|high|10 44 10 44
flowChartPreparation|wide|60 0 61 1
flowChartPreparation|high|42 0 43 1
flowChartManualInput|wide|0 42 1 0
flowChartManualInput|high|0 60 1 1
flowChartManualOperation|wide|60 0 61 1
flowChartManualOperation|high|42 0 43 1
flowChartConnector|wide|44 31 45 31
flowChartConnector|high|31 44 31 44
flowChartPunchedCard|wide|0 42 1 0
flowChartPunchedCard|high|0 60 1 1
flowChartPunchedTape|wide|0 42 1 44
flowChartPunchedTape|high|0 60 1 61
flowChartSummingJunction|wide|44 31 45 31
flowChartSummingJunction|high|31 44 31 44
flowChartOr|wide|44 31 45 31
flowChartOr|high|31 44 31 44
flowChartCollate|wide|75 53 76 54
flowChartCollate|high|52 75 53 76
flowChartSort|wide|75 53 76 54
flowChartSort|high|52 75 53 76
flowChartExtract|wide|75 105 76 1
flowChartExtract|high|52 150 53 1
flowChartMerge|wide|75 0 76 106
flowChartMerge|high|52 0 53 151
flowChartOfflineStorage|wide|75 0 76 106
flowChartOfflineStorage|high|52 0 53 151
flowChartOnlineStorage|wide|50 0 51 1
flowChartOnlineStorage|high|35 0 36 1
flowChartMagneticTape|wide|44 31 45 31
flowChartMagneticTape|high|31 44 31 44
flowChartMagneticDisk|wide|0 70 1 36
flowChartMagneticDisk|high|0 100 1 51
flowChartMagneticDrum|wide|50 0 101 1
flowChartMagneticDrum|high|35 0 71 1
flowChartDisplay|wide|50 0 51 1
flowChartDisplay|high|35 0 36 1
flowChartDelay|wide|0 31 45 31
flowChartDelay|high|0 44 31 44
flowChartAlternateProcess|wide|10 10 11 11
flowChartAlternateProcess|high|10 10 11 11
flowChartOffpageConnector|wide|0 0 1 42
flowChartOffpageConnector|high|0 0 1 61
actionButtonBlank|wide|0 0 1 1
actionButtonBlank|high|0 0 1 1
actionButtonHome|wide|0 0 1 1
actionButtonHome|high|0 0 1 1
actionButtonHelp|wide|0 0 1 1
actionButtonHelp|high|0 0 1 1
actionButtonInformation|wide|0 0 1 1
actionButtonInformation|high|0 0 1 1
actionButtonForwardNext|wide|0 0 1 1
actionButtonForwardNext|high|0 0 1 1
actionButtonBackPrevious|wide|0 0 1 1
actionButtonBackPrevious|high|0 0 1 1
actionButtonEnd|wide|0 0 1 1
actionButtonEnd|high|0 0 1 1
actionButtonBeginning|wide|0 0 1 1
actionButtonBeginning|high|0 0 1 1
actionButtonReturn|wide|0 0 1 1
actionButtonReturn|high|0 0 1 1
actionButtonDocument|wide|0 0 1 1
actionButtonDocument|high|0 0 1 1
actionButtonSound|wide|0 0 1 1
actionButtonSound|high|0 0 1 1
actionButtonMovie|wide|0 0 1 1
actionButtonMovie|high|0 0 1 1
gear6|wide|66 53 66 53
gear6|high|53 67 53 66
gear9|wide|54 49 54 53
gear9|high|42 65 43 72
funnel|wide|0 0 1 1
funnel|high|0 0 1 1
mathPlus|wide|40 80 40 81
mathPlus|high|28 125 28 126
mathMinus|wide|40 80 40 81
mathMinus|high|28 115 28 117
mathMultiply|wide|58 30 58 31
mathMultiply|high|30 58 31 58
mathDivide|wide|40 80 40 81
mathDivide|high|28 115 28 117
mathEqual|wide|40 43 40 43
mathEqual|high|28 62 28 64
mathNotEqual|wide|40 43 40 43
mathNotEqual|high|28 62 28 64
cornerTabs|wide|18 19 19 18
cornerTabs|high|18 19 19 18
squareTabs|wide|18 19 19 18
squareTabs|high|18 19 19 18
plaqueTabs|wide|18 19 19 18
plaqueTabs|high|18 19 19 18
rightArrow adj1=33500 adj2=33500|wide|0 71 25 73
rightArrow adj1=33500 adj2=33500|high|0 100 25 103
rightArrow adj1=33500 adj2=75000|wide|0 71 54 73
rightArrow adj1=33500 adj2=75000|high|0 100 54 103
rightArrow adj1=75000 adj2=33500|wide|0 27 54 27
rightArrow adj1=75000 adj2=33500|high|0 38 54 40
rightArrow adj1=75000 adj2=75000|wide|0 27 119 27
rightArrow adj1=75000 adj2=75000|high|0 38 119 40
rightArrow adj1=0 adj2=0|wide|
rightArrow adj1=0 adj2=0|high|
rightArrow adj1=0 adj2=100000|wide|
rightArrow adj1=0 adj2=100000|high|
rightArrow adj1=100000 adj2=0|wide|0 1 1 3
rightArrow adj1=100000 adj2=0|high|0 1 1 3
rightArrow adj1=100000 adj2=100000|wide|0 1 211 3
rightArrow adj1=100000 adj2=100000|high|
rightArrow adj1=0 adj2=50000|wide|
rightArrow adj1=0 adj2=50000|high|
rightArrow adj1=100000 adj2=50000|wide|0 1 106 3
rightArrow adj1=100000 adj2=50000|high|0 1 106 3
rightArrow adj1=25000 adj2=50000|wide|0 80 27 79
rightArrow adj1=25000 adj2=50000|high|0 114 27 115
rightArrow adj1=50000 adj2=0|wide|0 54 1 55
rightArrow adj1=50000 adj2=0|high|0 76 1 78
rightArrow adj1=50000 adj2=100000|wide|0 54 106 55
rightArrow adj1=50000 adj2=100000|high|0 76 106 78
rightArrow adj1=50000 adj2=25000|wide|0 54 27 55
rightArrow adj1=50000 adj2=25000|high|0 76 27 78
leftArrow adj1=33500 adj2=33500|wide|24 71 1 73
leftArrow adj1=33500 adj2=33500|high|24 100 1 103
leftArrow adj1=33500 adj2=75000|wide|53 71 1 73
leftArrow adj1=33500 adj2=75000|high|53 100 1 103
leftArrow adj1=75000 adj2=33500|wide|53 27 1 27
leftArrow adj1=75000 adj2=33500|high|53 38 1 40
leftArrow adj1=75000 adj2=75000|wide|118 27 1 27
leftArrow adj1=75000 adj2=75000|high|118 38 1 40
leftArrow adj1=0 adj2=0|wide|
leftArrow adj1=0 adj2=0|high|
leftArrow adj1=0 adj2=100000|wide|
leftArrow adj1=0 adj2=100000|high|
leftArrow adj1=100000 adj2=0|wide|0 1 1 3
leftArrow adj1=100000 adj2=0|high|0 1 1 3
leftArrow adj1=100000 adj2=100000|wide|210 1 1 3
leftArrow adj1=100000 adj2=100000|high|
leftArrow adj1=0 adj2=50000|wide|
leftArrow adj1=0 adj2=50000|high|
leftArrow adj1=100000 adj2=50000|wide|105 1 1 3
leftArrow adj1=100000 adj2=50000|high|105 1 1 3
leftArrow adj1=25000 adj2=50000|wide|26 80 1 79
leftArrow adj1=25000 adj2=50000|high|26 114 1 115
leftArrow adj1=50000 adj2=0|wide|0 54 1 55
leftArrow adj1=50000 adj2=0|high|0 76 1 78
leftArrow adj1=50000 adj2=100000|wide|105 54 1 55
leftArrow adj1=50000 adj2=100000|high|105 76 1 78
leftArrow adj1=50000 adj2=25000|wide|26 54 1 55
leftArrow adj1=50000 adj2=25000|high|26 76 1 78
upArrow adj1=33500 adj2=33500|wide|100 24 101 4
upArrow adj1=33500 adj2=33500|high|70 24 71 4
upArrow adj1=33500 adj2=75000|wide|100 54 101 5
upArrow adj1=33500 adj2=75000|high|70 54 71 5
upArrow adj1=75000 adj2=33500|wide|37 54 38 5
upArrow adj1=75000 adj2=33500|high|26 54 27 5
upArrow adj1=75000 adj2=75000|wide|37 119 38 5
upArrow adj1=75000 adj2=75000|high|26 119 27 5
upArrow adj1=0 adj2=0|wide|
upArrow adj1=0 adj2=0|high|
upArrow adj1=0 adj2=100000|wide|
upArrow adj1=0 adj2=100000|high|
upArrow adj1=100000 adj2=0|wide|0 1 1 3
upArrow adj1=100000 adj2=0|high|0 1 1 3
upArrow adj1=100000 adj2=100000|wide|
upArrow adj1=100000 adj2=100000|high|0 211 1 3
upArrow adj1=0 adj2=50000|wide|
upArrow adj1=0 adj2=50000|high|
upArrow adj1=100000 adj2=50000|wide|0 106 1 3
upArrow adj1=100000 adj2=50000|high|0 106 1 3
upArrow adj1=25000 adj2=50000|wide|113 27 113 1
upArrow adj1=25000 adj2=50000|high|79 27 80 1
upArrow adj1=50000 adj2=0|wide|75 1 76 3
upArrow adj1=50000 adj2=0|high|53 1 53 3
upArrow adj1=50000 adj2=100000|wide|75 106 76 3
upArrow adj1=50000 adj2=100000|high|53 106 53 3
upArrow adj1=50000 adj2=25000|wide|75 27 76 1
upArrow adj1=50000 adj2=25000|high|53 27 53 1
downArrow adj1=33500 adj2=33500|wide|100 1 101 28
downArrow adj1=33500 adj2=33500|high|70 1 71 28
downArrow adj1=33500 adj2=75000|wide|100 1 101 58
downArrow adj1=33500 adj2=75000|high|70 1 71 58
downArrow adj1=75000 adj2=33500|wide|37 1 38 58
downArrow adj1=75000 adj2=33500|high|26 1 27 58
downArrow adj1=75000 adj2=75000|wide|37 1 38 122
downArrow adj1=75000 adj2=75000|high|26 1 27 123
downArrow adj1=0 adj2=0|wide|
downArrow adj1=0 adj2=0|high|
downArrow adj1=0 adj2=100000|wide|
downArrow adj1=0 adj2=100000|high|
downArrow adj1=100000 adj2=0|wide|0 1 1 3
downArrow adj1=100000 adj2=0|high|0 1 1 3
downArrow adj1=100000 adj2=100000|wide|
downArrow adj1=100000 adj2=100000|high|0 1 1 212
downArrow adj1=0 adj2=50000|wide|
downArrow adj1=0 adj2=50000|high|
downArrow adj1=100000 adj2=50000|wide|0 1 1 108
downArrow adj1=100000 adj2=50000|high|0 1 1 108
downArrow adj1=25000 adj2=50000|wide|113 1 113 28
downArrow adj1=25000 adj2=50000|high|79 1 80 28
downArrow adj1=50000 adj2=0|wide|75 1 76 3
downArrow adj1=50000 adj2=0|high|53 1 53 3
downArrow adj1=50000 adj2=100000|wide|75 1 76 108
downArrow adj1=50000 adj2=100000|high|53 1 53 108
downArrow adj1=50000 adj2=25000|wide|75 1 76 28
downArrow adj1=50000 adj2=25000|high|53 1 53 28
leftRightArrow adj1=33500 adj2=33500|wide|24 71 24 73
leftRightArrow adj1=33500 adj2=33500|high|24 100 25 103
leftRightArrow adj1=33500 adj2=75000|wide|50 71 51 73
leftRightArrow adj1=33500 adj2=75000|high|35 100 36 103
leftRightArrow adj1=75000 adj2=33500|wide|53 27 53 27
leftRightArrow adj1=75000 adj2=33500|high|53 38 53 40
leftRightArrow adj1=75000 adj2=75000|wide|113 27 113 27
leftRightArrow adj1=75000 adj2=75000|high|79 38 80 40
leftRightArrow adj1=0 adj2=0|wide|
leftRightArrow adj1=0 adj2=0|high|
leftRightArrow adj1=0 adj2=100000|wide|
leftRightArrow adj1=0 adj2=100000|high|
leftRightArrow adj1=100000 adj2=0|wide|0 1 1 3
leftRightArrow adj1=100000 adj2=0|high|0 1 1 3
leftRightArrow adj1=100000 adj2=100000|wide|
leftRightArrow adj1=100000 adj2=100000|high|
leftRightArrow adj1=0 adj2=50000|wide|
leftRightArrow adj1=0 adj2=50000|high|
leftRightArrow adj1=100000 adj2=50000|wide|105 1 106 3
leftRightArrow adj1=100000 adj2=50000|high|
leftRightArrow adj1=25000 adj2=50000|wide|26 80 27 79
leftRightArrow adj1=25000 adj2=50000|high|26 114 27 115
leftRightArrow adj1=50000 adj2=0|wide|0 54 1 55
leftRightArrow adj1=50000 adj2=0|high|0 76 1 78
leftRightArrow adj1=50000 adj2=100000|wide|75 54 76 55
leftRightArrow adj1=50000 adj2=100000|high|53 76 53 78
leftRightArrow adj1=50000 adj2=25000|wide|26 54 27 55
leftRightArrow adj1=50000 adj2=25000|high|26 76 27 78
upDownArrow adj1=33500 adj2=33500|wide|100 24 101 24
upDownArrow adj1=33500 adj2=33500|high|70 24 71 24
upDownArrow adj1=33500 adj2=75000|wide|100 36 101 37
upDownArrow adj1=33500 adj2=75000|high|70 51 71 52
upDownArrow adj1=75000 adj2=33500|wide|37 54 38 55
upDownArrow adj1=75000 adj2=33500|high|26 54 27 55
upDownArrow adj1=75000 adj2=75000|wide|37 80 38 79
upDownArrow adj1=75000 adj2=75000|high|26 114 27 115
upDownArrow adj1=0 adj2=0|wide|
upDownArrow adj1=0 adj2=0|high|
upDownArrow adj1=0 adj2=100000|wide|
upDownArrow adj1=0 adj2=100000|high|
upDownArrow adj1=100000 adj2=0|wide|0 1 1 3
upDownArrow adj1=100000 adj2=0|high|0 1 1 3
upDownArrow adj1=100000 adj2=100000|wide|
upDownArrow adj1=100000 adj2=100000|high|
upDownArrow adj1=0 adj2=50000|wide|
upDownArrow adj1=0 adj2=50000|high|
upDownArrow adj1=100000 adj2=50000|wide|
upDownArrow adj1=100000 adj2=50000|high|0 106 1 108
upDownArrow adj1=25000 adj2=50000|wide|113 27 113 27
upDownArrow adj1=25000 adj2=50000|high|79 27 80 27
upDownArrow adj1=50000 adj2=0|wide|75 1 76 3
upDownArrow adj1=50000 adj2=0|high|53 1 53 3
upDownArrow adj1=50000 adj2=100000|wide|75 54 76 55
upDownArrow adj1=50000 adj2=100000|high|53 76 53 78
upDownArrow adj1=50000 adj2=25000|wide|75 27 76 27
upDownArrow adj1=50000 adj2=25000|high|53 27 53 27
stripedRightArrow adj1=33500 adj2=33500|wide|33 71 25 73
stripedRightArrow adj1=33500 adj2=33500|high|33 100 25 103
stripedRightArrow adj1=33500 adj2=75000|wide|33 71 53 73
stripedRightArrow adj1=33500 adj2=75000|high|33 100 54 103
stripedRightArrow adj1=75000 adj2=33500|wide|33 27 53 27
stripedRightArrow adj1=75000 adj2=33500|high|33 38 54 40
stripedRightArrow adj1=75000 adj2=75000|wide|33 27 119 27
stripedRightArrow adj1=75000 adj2=75000|high|33 38 119 40
stripedRightArrow adj1=0 adj2=0|wide|
stripedRightArrow adj1=0 adj2=0|high|
stripedRightArrow adj1=0 adj2=100000|wide|
stripedRightArrow adj1=0 adj2=100000|high|
stripedRightArrow adj1=100000 adj2=0|wide|33 1 1 3
stripedRightArrow adj1=100000 adj2=0|high|33 1 1 3
stripedRightArrow adj1=100000 adj2=100000|wide|33 1 211 3
stripedRightArrow adj1=100000 adj2=100000|high|
stripedRightArrow adj1=0 adj2=50000|wide|
stripedRightArrow adj1=0 adj2=50000|high|
stripedRightArrow adj1=100000 adj2=50000|wide|33 1 106 3
stripedRightArrow adj1=100000 adj2=50000|high|33 1 106 3
stripedRightArrow adj1=25000 adj2=50000|wide|33 80 27 79
stripedRightArrow adj1=25000 adj2=50000|high|33 114 27 115
stripedRightArrow adj1=50000 adj2=0|wide|33 54 1 55
stripedRightArrow adj1=50000 adj2=0|high|33 76 1 78
stripedRightArrow adj1=50000 adj2=100000|wide|33 54 106 55
stripedRightArrow adj1=50000 adj2=100000|high|33 76 89 78
stripedRightArrow adj1=50000 adj2=25000|wide|33 54 27 55
stripedRightArrow adj1=50000 adj2=25000|high|33 76 27 78
notchedRightArrow adj1=33500 adj2=33500|wide|24 71 24 73
notchedRightArrow adj1=33500 adj2=33500|high|24 100 25 103
notchedRightArrow adj1=33500 adj2=75000|wide|53 71 53 73
notchedRightArrow adj1=33500 adj2=75000|high|53 100 53 103
notchedRightArrow adj1=75000 adj2=33500|wide|53 27 53 27
notchedRightArrow adj1=75000 adj2=33500|high|53 38 53 40
notchedRightArrow adj1=75000 adj2=75000|wide|118 27 119 27
notchedRightArrow adj1=75000 adj2=75000|high|
notchedRightArrow adj1=0 adj2=0|wide|
notchedRightArrow adj1=0 adj2=0|high|
notchedRightArrow adj1=0 adj2=100000|wide|
notchedRightArrow adj1=0 adj2=100000|high|
notchedRightArrow adj1=100000 adj2=0|wide|0 1 1 3
notchedRightArrow adj1=100000 adj2=0|high|0 1 1 3
notchedRightArrow adj1=100000 adj2=100000|wide|
notchedRightArrow adj1=100000 adj2=100000|high|
notchedRightArrow adj1=0 adj2=50000|wide|
notchedRightArrow adj1=0 adj2=50000|high|
notchedRightArrow adj1=100000 adj2=50000|wide|105 1 106 3
notchedRightArrow adj1=100000 adj2=50000|high|
notchedRightArrow adj1=25000 adj2=50000|wide|26 80 27 79
notchedRightArrow adj1=25000 adj2=50000|high|26 114 27 115
notchedRightArrow adj1=50000 adj2=0|wide|0 54 1 55
notchedRightArrow adj1=50000 adj2=0|high|0 76 1 78
notchedRightArrow adj1=50000 adj2=100000|wide|105 54 106 55
notchedRightArrow adj1=50000 adj2=100000|high|
notchedRightArrow adj1=50000 adj2=25000|wide|26 54 27 55
notchedRightArrow adj1=50000 adj2=25000|high|26 76 27 78
";

/// Each shape moved off each side of its page until the first word in it is not seen, or until all
/// of that still is.
#[test]
fn q30_text_stands_in_the_room_word_gives_it() {
    const WIDE: i64 = 595;
    const HIGH: i64 = 842;
    // How large the word is: its letters are ten points high.
    const LONG: i64 = 27;
    const LINE: i64 = 12;
    let mut cases = Vec::new();
    for said in ROOMS.trim().lines() {
        let mut parts = said.split('|');
        let [outline, form, there] = std::array::from_fn(|_| parts.next().expect("a part"));
        let mut words = outline.split(' ');
        let name = words.next().expect("a name");
        let settings = words.map(|word| {
            let (name, value) = word.split_once('=').expect("a setting");
            format!(r#"<a:gd name="{name}" fmla="val {value}"/>"#)
        });
        let settings: String = settings.collect();
        let outline =
            format!(r#"<a:prstGeom prst="{name}"><a:avLst>{settings}</a:avLst></a:prstGeom>"#);
        let (wide, high) = if form == "wide" {
            (300, 210)
        } else {
            (210, 300)
        };
        let mut look = |is_shown: bool, side: &str, x: i64, y: i64| {
            let at = [x, y, wide, high].map(|own| own * 20);
            cases.push((
                is_shown,
                format!("{said}: {side}"),
                outlined("", &outline, at) + PAGE,
            ));
        };
        if there.is_empty() {
            look(false, "no room", 100, 100);
            continue;
        }
        let mut there = there
            .split(' ')
            .map(|at| at.parse::<i64>().expect("a number"));
        let [left, top] = std::array::from_fn(|_| there.next().expect("a place"));
        look(true, "on the page", 100, 100);
        look(false, "off the left", -left - LONG - 5, 100);
        look(true, "at the left", 5 - left, 100);
        look(false, "off the right", WIDE - left + 5, 100);
        look(true, "at the right", WIDE - left - LONG - 5, 100);
        look(false, "off the top", 100, -top - LINE - 5);
        look(true, "at the top", 100, 5 - top);
        look(false, "off the bottom", 100, HIGH - top + 5);
        look(true, "at the bottom", 100, HIGH - top - LINE - 5);
    }
    assert_shown(&cases);
}

/// An older shape has the room its kind gives it, or itself.
#[test]
fn q30_text_an_old_outline_leaves_no_room_for_is_left_out() {
    let old = |kind: &str, own: &str| {
        let holds = ten("", "");
        para(
            "",
            &format!(
                r##"<w:r><w:pict><v:shapetype id="t" coordsize="21600,21600"><v:path {kind}/></v:shapetype><v:shape type="#t" style="position:absolute;margin-left:10pt;margin-top:10pt;width:200pt;height:100pt">{own}<v:textbox inset="0,0,0,0"><w:txbxContent>{holds}</w:txbxContent></v:textbox></v:shape></w:pict></w:r>"##
            ),
        ) + PAGE
    };
    let rect = |said: &str| format!(r#"textboxrect="{said}""#);
    let cases = [
        (true, "", ""),
        (true, "0,0,21600,21600", ""),
        (false, "0,0,0,0", ""),
        (false, "0,0,21600,10", ""),
        (false, "90000,0,99000,21600", ""),
        (false, "0,0,@1,21600", ""),
        (false, "0,0,21600,21600;0,0,21600,21600", ""),
        // The shape's own word counts before that of its kind.
        (false, "0,0,21600,21600", "0,0,0,0"),
        (true, "0,0,0,0", "0,0,21600,21600"),
    ]
    .map(|(is_shown, kind, own)| {
        let said = |said: &str| match said {
            "" => String::new(),
            _ => rect(said),
        };
        let own = said(own);
        let path = (!own.is_empty()).then(|| format!("<v:path {own}/>"));
        let body = old(&said(kind), &path.unwrap_or_default());
        (is_shown, format!("{kind}, own {own}"), body)
    });
    assert_shown(&cases);
}

/// In a cell Word looks only at the first paragraph for a frame, and puts all of the cell in it. In
/// a text box it looks for none. Each case is Word's answer.
#[test]
fn q30_a_frame_in_a_cell_holds_all_of_the_cell() {
    // Lines of 17 points, as Word drew them.
    const LINES: &str = r#"<w:spacing w:before="0" w:after="0" w:line="340" w:lineRule="exact"/>"#;
    let frame = |high: i32, more: &str| {
        format!(
            r#"<w:framePr w:w="1500" w:h="{high}" w:hRule="exact" w:wrap="around" w:vAnchor="text" w:hAnchor="text" {more}/>{LINES}"#
        )
    };
    let other = |properties: &str| ten(properties, "").replace("T0001", "x");
    let last = ten(LINES, "");
    let framed = |high: i32| other(&frame(high, ""));
    let mut cases: Vec<Case> = Vec::new();
    let mut look = |is_shown: bool, what: &str, body: String| {
        cases.push((is_shown, what.into(), body + PAGE));
    };
    for (is_shown, high) in [(false, 300), (true, 600), (true, 3000)] {
        let body = in_a_cell(None, &(framed(high) + &last));
        look(is_shown, &format!("after a frame of {high}"), body);
    }
    for (is_shown, high) in [(false, 300), (false, 400), (true, 600), (true, 900)] {
        let body = in_a_cell(Some(high), &(framed(3000) + &last));
        look(is_shown, &format!("after a frame in a row of {high}"), body);
    }
    // It moves all of the cell, and the row goes with it.
    for more in [
        r#"w:y="300""#,
        r#"w:y="1000""#,
        r#"w:x="5500""#,
        r#"w:x="8000""#,
    ] {
        let body = in_a_cell(Some(400), &ten(&frame(1000, more), ""));
        look(true, more, body);
    }
    let body = in_a_cell(Some(400), &ten(&frame(1000, r#"w:x="12000""#), ""));
    look(false, "past the page", body);
    // One that the first paragraph does not say is none.
    let later = ten(&frame(20, ""), "");
    let after_text = |row: Option<i32>| in_a_cell(row, &(other(LINES) + &later));
    look(true, "a later one", after_text(None));
    look(false, "a later one, in a low row", after_text(Some(400)));
    let two = framed(400) + &ten(&frame(1000, r#"w:y="1""#), "");
    look(false, "a second one", in_a_cell(None, &two));
    let inside = framed(300) + &in_a_cell(None, &last) + &para("", "");
    look(false, "a table after it", in_a_cell(None, &inside));
    let in_a_box = |holds: &str| para("", &floating(("page", 3000), ("page", 3000), holds));
    look(true, "a box", in_a_box(&(framed(100) + &last)));
    look(
        false,
        "a box it fills",
        in_a_box(&(framed(100).repeat(2) + &last)),
    );
    assert_shown(&cases);
}

/// What a table leaves empty between its cells is a part of its rows. Each case is Word's answer.
#[test]
fn q30_what_is_empty_between_cells_takes_room_of_a_row() {
    let mut cases: Vec<Case> = Vec::new();
    for (is_shown, empty, high) in [
        (true, 0, 400),
        (true, 100, 400),
        (false, 200, 400),
        (true, 200, 700),
        (false, 300, 400),
        (true, 300, 1000),
        (false, 400, 400),
        (false, 400, 700),
        (true, 400, 1000),
        (false, 720, 400),
        (true, 720, 2000),
    ] {
        let spacing = format!(r#"<w:tblCellSpacing w:w="{empty}" w:type="dxa"/>"#);
        let height = format!(r#"<w:trHeight w:val="{high}" w:hRule="exact"/>"#);
        let holds = ten(r#"<w:spacing w:before="0" w:after="0"/>"#, "");
        let cell =
            format!(r#"<w:tc><w:tcPr><w:tcW w:w="6000" w:type="dxa"/></w:tcPr>{holds}</w:tc>"#);
        let body = table(&spacing, &[row(&height, &[cell])]) + PAGE;
        cases.push((is_shown, format!("{empty} in {high}"), body));
    }
    assert_shown(&cases);
}

/// Every place a file says a word for a frame is kept and compared with the next one's.
#[test]
fn q30_a_frame_s_word_longer_than_any_word_knows_refuses_the_file() {
    for name in ["wrap", "hAnchor", "vAnchor", "xAlign", "yAlign", "hRule"] {
        let read = |long: usize| {
            let says = format!(r#"<w:framePr w:w="3000" w:{name}="{}"/>"#, "a".repeat(long));
            doc(para(&says, &run("", "one"))).read().map(drop)
        };
        assert!(read(16).is_ok(), "{name}");
        assert!(
            read(17).is_err_and(|refusal| refusal.why == Why::Damaged),
            "{name}"
        );
    }
}

/// The vocabularies named around an element are kept with each copy of the reader. A file that
/// names more than any program does is refused.
#[test]
fn q30_too_many_names_of_vocabularies_refuse_the_file() {
    let named = |long: usize, holds: &str| {
        let name = format!(r#"xmlns:q="{}""#, "a".repeat(long));
        format!("<w:sdt {name}><w:sdtContent>{holds}</w:sdtContent></w:sdt>")
    };
    let one = plain("one");
    let around = |deep: usize| (0..deep).fold(one.clone(), |holds, _| named(10_000, &holds));
    assert_reads(&doc(named(60_000, &one)), &["one"], &[]);
    assert_refused(&doc(named(70_000, &one)), Why::TooLarge);
    assert_reads(&doc(around(6)), &["one"], &[]);
    assert_refused(&doc(around(7)), Why::TooLarge);
    // One after another they are named only where each stands.
    let after = named(60_000, &one).repeat(3);
    assert_reads(&doc(after), &["one"; 3], &[]);
    // The names of the elements around it are kept, too.
    let long = |letters: usize, holds: &str| {
        let name = "q".repeat(letters);
        format!("<w:sdt><w:sdtContent><w:{name}>{holds}</w:{name}></w:sdtContent></w:sdt>")
    };
    let before = |letters: usize| doc(one.clone() + &long(letters, ""));
    assert_reads(&before(60_000), &["one"], &[]);
    assert_refused(&before(70_000), Why::TooLarge);
    let deep = (0..7).fold(String::new(), |holds, _| long(10_000, &holds));
    assert_refused(&doc(one.clone() + &deep), Why::TooLarge);
}

/// Word takes both of two lists of properties for one element, each in its own way. No program
/// writes two.
#[test]
fn q30_what_an_element_says_of_itself_twice_refuses_the_file() {
    let holds = run("", "one");
    let cell = |says: &str| format!("<w:tc>{says}<w:p>{holds}</w:p></w:tc>");
    let table = |table: &str, row: &str, cell: &str| {
        format!(
            "<w:tbl>{table}<w:tblGrid><w:gridCol w:w=\"3000\"/></w:tblGrid><w:tr>{row}{cell}</w:tr></w:tbl>"
        )
    };
    let one = |name: &str| format!("<w:{name}/>");
    let two = |name: &str| one(name).repeat(2);
    let bodies = |of: &dyn Fn(&str) -> String| {
        [
            format!("<w:p>{}{holds}</w:p>", of("pPr")),
            table(&of("tblPr"), "", &cell("")),
            table("", &of("trPr"), &cell("")),
            table("", &of("tblPrEx"), &cell("")),
            table("", "", &cell(&of("tcPr"))),
        ]
    };
    for body in bodies(&one) {
        assert_reads(&doc(&body), &["one"], &[]);
    }
    for body in bodies(&two) {
        assert_refused(&doc(&body), Why::Damaged);
    }
}

/// An older shape that names no kind the file has stands as Word draws it: how far from its left
/// and its top the first line of text begins, in a shape 300 points wide and 210 high.
#[test]
fn q30_an_older_shape_of_no_kind_has_the_room_word_gives_it() {
    let shape = |says: &str, down: f64| {
        let name = says.split(' ').next().expect("a name");
        let holds = ten(&line(240, "exact"), "");
        para(
            "",
            &format!(
                r#"<w:r><w:pict><v:{says} style="position:absolute;margin-left:100pt;margin-top:{down}pt;width:300pt;height:210pt;mso-position-horizontal-relative:page;mso-position-vertical-relative:page"><v:textbox inset="0,0,0,0"><w:txbxContent>{holds}</w:txbxContent></v:textbox></v:{name}></w:pict></w:r>"#
            ),
        ) + PAGE
    };
    let mut cases = Vec::new();
    for (says, top) in [
        ("rect", 0.0),
        ("shape", 0.0),
        (r##"shape type="#other""##, 0.0),
        (r##"shape type="#_x0000_t202""##, 0.0),
        ("oval", 31.0),
        ("roundrect", 12.0),
        (r#"roundrect arcsize="0""#, 0.0),
        (r#"roundrect arcsize=".5""#, 31.0),
        (r#"roundrect arcsize="32768f""#, 31.0),
        (r#"roundrect arcsize="10923f""#, 10.0),
        (r##"shape type="#_x0000_t2""##, 10.0),
        (r##"shape type="#_x0000_t3""##, 31.0),
        (r##"shape type="#_x0000_t4""##, 52.0),
        (r##"shape type="#_x0000_t5""##, 105.0),
        (r##"shape type="#_x0000_t13""##, 52.0),
    ] {
        // The page is 842 points high, and the line 12.
        cases.push((
            true,
            format!("{says}, at the end"),
            shape(says, 826.0 - top - 2.0),
        ));
        cases.push((
            false,
            format!("{says}, past it"),
            shape(says, 842.0 - top + 2.0),
        ));
    }
    // What room other kinds have Delego does not know.
    cases.push((
        false,
        "a kind".into(),
        shape(r##"shape type="#_x0000_t99""##, 100.0),
    ));
    assert_shown(&cases);
}

/// A shape is turned about its middle, and with it the place where its text begins.
#[test]
fn q30_text_a_turn_takes_off_the_page_is_left_out() {
    let rect = r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#;
    // As wide as most of the page, and at its top: turned, half of it is above the page.
    const THIN: [i64; 4] = [0, 1000, 10_000, 400];
    const LARGE: [i64; 4] = [2000, 2000, 4000, 2000];
    let mut cases: Vec<Case> = Vec::new();
    for (is_shown, turned, stands) in [
        (true, "", THIN),
        (false, r#"rot="5400000""#, THIN),
        (true, r#"rot="10800000""#, THIN),
        (true, r#"flipV="1""#, THIN),
        // The text of one that stands on its right side begins at the lower end.
        (true, r#"rot="16200000""#, THIN),
        (false, r#"rot="16200000" flipV="1""#, THIN),
        (true, r#"rot="5400000" flipV="1""#, THIN),
        (true, r#"rot="5400000""#, LARGE),
        (true, r#"rot="2700000""#, LARGE),
        (true, r#"rot="10800000""#, LARGE),
    ] {
        let body = outlined(turned, rect, stands) + PAGE;
        cases.push((is_shown, format!("{turned} at {stands:?}"), body));
    }
    let old = |turned: &str| {
        let holds = ten("", "");
        let relative = "mso-position-horizontal-relative:page;mso-position-vertical-relative:page";
        para(
            "",
            &format!(
                r#"<w:r><w:pict><v:rect style="position:absolute;margin-left:0;margin-top:50pt;width:500pt;height:20pt;{relative};rotation:{turned}"><v:textbox inset="0,0,0,0"><w:txbxContent>{holds}</w:txbxContent></v:textbox></v:rect></w:pict></w:r>"#
            ),
        ) + PAGE
    };
    for (is_shown, turned) in [
        (true, "0"),
        (false, "90"),
        (true, "180"),
        (false, "5898240f"),
        // Its text stands level in the box however that is turned.
        (false, "-90"),
    ] {
        cases.push((is_shown, format!("an old one by {turned}"), old(turned)));
    }
    // One in a group goes around the middle of the group.
    let group = |turned: i64| {
        let holds = ten("", "");
        para(
            "",
            &format!(
                r#"<w:r><w:drawing><wp:anchor><wp:positionH relativeFrom="page"><wp:posOffset>0</wp:posOffset></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>635000</wp:posOffset></wp:positionV><wp:extent cx="6350000" cy="635000"/><a:graphic><a:graphicData uri="x"><wpg:wgp><wpg:grpSpPr><a:xfrm rot="{turned}"><a:off x="0" y="0"/><a:ext cx="6350000" cy="635000"/><a:chOff x="0" y="0"/><a:chExt cx="6350000" cy="635000"/></a:xfrm></wpg:grpSpPr><wps:wsp><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1270000" cy="635000"/></a:xfrm>{rect}</wps:spPr><wps:txbx><w:txbxContent>{holds}</w:txbxContent></wps:txbx><wps:bodyPr lIns="0" tIns="0" rIns="0" bIns="0"/></wps:wsp></wpg:wgp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>"#
            ),
        ) + PAGE
    };
    for (is_shown, turned) in [(true, 0), (false, 5_400_000), (true, 16_200_000)] {
        cases.push((
            is_shown,
            format!("in a group turned by {turned}"),
            group(turned),
        ));
    }
    assert_shown(&cases);
}

/// A cell, a box and a frame cut off what stands above where their text begins: letters higher
/// than the first line, or raised out of one that does not grow. A page does so only above its margin.
#[test]
fn q30_letters_above_where_their_place_begins_are_left_out() {
    let framed = |lines: &str| ten(&format!(r#"<w:framePr w:w="2000"/>{lines}"#), "");
    let boxed = |holds: &str| para("", &floating(("page", 3000), ("page", 3000), holds));
    let raised = |half: i32| format!(r#"<w:position w:val="{half}"/>"#);
    let low = line(200, "exact");
    let mut cases: Vec<Case> = Vec::new();
    for (is_shown, height, rule) in [
        (false, 1, "auto"),
        (false, 48, "auto"),
        (true, 144, "auto"),
        (true, 240, "auto"),
        (false, 1, "exact"),
        (false, 40, "exact"),
        (true, 120, "exact"),
        (true, 1, "atLeast"),
    ] {
        let lines = line(height, rule);
        let what = |place: &str| format!("{place}, line {height} {rule}");
        cases.push((true, what("page"), ten(&lines, "")));
        let cell = in_a_cell(None, &ten(&lines, ""));
        cases.push((is_shown, what("cell"), cell));
        cases.push((is_shown, what("box"), boxed(&ten(&lines, ""))));
        cases.push((is_shown, what("frame"), framed(&lines)));
        // What stands above it is room for it.
        let second = in_a_cell(None, &(plain("first") + &ten(&lines, "")));
        cases.push((true, what("second in a cell"), second));
    }
    for (is_shown, half) in [(true, 6), (false, 20), (false, 200)] {
        let what = |place: &str| format!("{place}, {half} halves of a point up");
        let letters = ten(&low, &raised(half));
        // Above its text a page has its margin, of 72 points.
        cases.push((half < 200, what("page"), letters.clone()));
        cases.push((is_shown, what("cell"), in_a_cell(None, &letters)));
        cases.push((is_shown, what("box"), boxed(&letters)));
        // A line that grows has room for them.
        let grows = in_a_cell(None, &ten("", &raised(half)));
        cases.push((true, what("cell that grows"), grows));
    }
    assert_shown(&cases);
}

/// Letters lowered out of a line that does not grow are cut off by the end of their place.
#[test]
fn q30_letters_below_where_their_place_ends_are_left_out() {
    let lowered = |half: i32| format!(r#"<w:position w:val="-{half}"/>"#);
    let boxed = |holds: &str| para("", &floating(("page", 3000), ("page", 3000), holds));
    let exact = line(200, "exact");
    let mut cases: Vec<Case> = Vec::new();
    for (in_cell, in_box, half) in [(true, true, 6), (false, true, 40), (false, false, 100)] {
        let what = |place: &str| format!("{place}, {half} halves of a point down");
        let letters = ten(&exact, &lowered(half));
        cases.push((in_cell, what("cell"), in_a_cell(None, &letters)));
        cases.push((in_box, what("box"), boxed(&letters)));
        cases.push((true, what("page"), letters));
        let room = format!("{exact}{}", r#"<w:spacing w:after="1000"/>"#);
        let with_room = in_a_cell(None, &ten(&room, &lowered(half)));
        cases.push((true, what("cell with room below"), with_room));
        let grows = in_a_cell(None, &ten("", &lowered(half)));
        cases.push((true, what("cell that grows"), grows));
    }
    // In a line of 30 points letters stand at its bottom, raised or lowered by so many points.
    let high = line(600, "exact");
    for (raised, row, is_shown) in [
        (0, 300, false),
        (0, 450, true),
        (10, 200, false),
        (10, 300, true),
        (20, 120, true),
        (-10, 600, false),
        (-10, 800, true),
        (-20, 800, false),
    ] {
        let letters = format!(r#"<w:position w:val="{}"/>"#, raised * 2);
        let holds = in_a_cell(Some(row), &ten(&high, &letters));
        cases.push((is_shown, format!("{raised} points, a row of {row}"), holds));
    }
    assert_shown(&cases);
}

/// What takes up room above a text, or in its line, and pushes it out of a row of 20 points.
#[test]
fn q30_what_is_pushed_out_of_its_row_is_left_out() {
    let old = |style: &str| {
        let shape = format!(r#"<v:rect style="{style}"/>"#);
        para("", &format!("<w:r><w:pict>{shape}</w:pict></w:r>"))
    };
    let border = |space: i32, kind: &str| {
        let line = format!(r#"<w:bottom w:val="{kind}" w:space="{space}"/>"#);
        para(&format!("<w:pBdr>{line}</w:pBdr>"), "")
    };
    let table_with_room = |after: i32| {
        let spacing = format!(r#"<w:spacing w:before="0" w:after="{after}"/>"#);
        in_a_cell(None, &ten(&spacing, "").replace("T0001", "k"))
    };
    let lines_before =
        |hundredths: i32| ten(&format!(r#"<w:spacing w:beforeLines="{hundredths}"/>"#), "");
    let own_border = |space: i32| {
        let line = format!(r#"<w:top w:val="single" w:space="{space}"/>"#);
        ten(&format!("<w:pBdr>{line}</w:pBdr>"), "")
    };
    let inner = |high: i32| {
        let height = format!(r#"<w:trHeight w:val="{high}"/>"#);
        table("", &[row(&height, &[cell("", "")])])
    };
    let beside = |letters: &str| {
        let other = run(letters, ". ");
        ten("", "").replacen("<w:r>", &(other + "<w:r>"), 1)
    };
    let points = |points: i32| format!(r#"<w:sz w:val="{}"/>"#, points * 2);
    let margins =
        r#"<w:tcMar><w:top w:w="0" w:type="dxa"/><w:bottom w:w="500" w:type="dxa"/></w:tcMar>"#;
    let inner_with_margins = |margins: &str| table("", &[row("", &[cell(margins, "")])]);
    let above =
        r#"<w:tcMar><w:top w:w="500" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/></w:tcMar>"#;
    let text = ten("", "");
    let after = |first: String| in_a_cell(Some(500), &(first + &text));
    let alone = |text: String| in_a_cell(Some(500), &text);
    let long = |indent: &str| para(indent, &run("", &format!("T0001 {}", "word ".repeat(14))));
    let cases = [
        (true, "nothing", alone(text.clone())),
        (true, "three lines", alone(long(""))),
        (
            false,
            "more lines, each shorter",
            alone(long(r#"<w:ind w:right="2000"/>"#)),
        ),
        (
            false,
            "the same in a table of its own widths",
            alone(long(r#"<w:ind w:right="2000"/>"#)).replacen(
                "<w:tblPr>",
                r#"<w:tblPr><w:tblLayout w:type="fixed"/>"#,
                1,
            ),
        ),
        (
            false,
            "a box in a line",
            after(para("", &in_line("<w:p/>"))),
        ),
        (false, "an old shape", after(old("width:60pt;height:30pt"))),
        (true, "a low old shape", after(old("width:60pt;height:5pt"))),
        (
            true,
            "a shape that floats",
            after(old("position:absolute;width:60pt;height:30pt")),
        ),
        (false, "a border far below", after(border(31, "single"))),
        (true, "a border close by", after(border(1, "single"))),
        (false, "its own border above it", alone(own_border(31))),
        (true, "its own border close by", alone(own_border(1))),
        (true, "a table above it", after(table_with_room(0))),
        (
            false,
            "one that ends far below",
            after(table_with_room(400)),
        ),
        (true, "a line before it", alone(lines_before(100))),
        (false, "three lines before it", alone(lines_before(300))),
        (true, "no border", after(border(31, "nil"))),
        // One that is only not drawn takes its room.
        (false, "a border nobody sees", after(border(31, "none"))),
        (false, "a high table", after(inner(600))),
        (true, "a low table", after(inner(100))),
        (
            false,
            "a table's margins",
            after(inner_with_margins(margins)),
        ),
        (false, "those above", after(inner_with_margins(above))),
        (false, "a high line", after(para(&line(600, "atLeast"), ""))),
        (true, "a line", after(para(&line(200, "atLeast"), ""))),
        (false, "its own line", alone(ten(&line(800, "atLeast"), ""))),
        (
            true,
            "lines far apart",
            alone(ten(&line(1_200, "auto"), "")),
        ),
        (false, "high letters", alone(beside(&points(40)))),
        (true, "letters as high", alone(beside(&points(12)))),
        (
            false,
            "raised letters",
            alone(beside(r#"<w:sz w:val="20"/><w:position w:val="80"/>"#)),
        ),
    ];
    let cases = cases.map(|(is_shown, what, body)| (is_shown, what.to_string(), body));
    assert_shown(&cases);
}

/// Something Delego does not read, and how far below the top of its place Word 16 begins the
/// letters that stand below it, or beside it, in points.
struct Pushed {
    what: &'static str,
    body: String,
    down: f64,
}

/// Each in a row too low for the letters by a quarter of what pushes them down, and in one that is
/// high enough.
#[track_caller]
fn assert_pushed(numbering: &str, cases: &[Pushed]) {
    for Pushed { what, body, down } in cases {
        let rows = [(false, down * 0.75 + 2.0), (true, down * 1.3 + 14.0)];
        for (is_shown, high) in rows {
            let cell = format!(r#"<w:tc><w:tcPr><w:tcW w:w="9020"/></w:tcPr>{body}</w:tc>"#);
            let height = format!(r#"<w:trHeight w:val="{}" w:hRule="exact"/>"#, high * 20.0);
            let got = doc(table("", &[row(&height, &[cell])]) + &plain("after"))
                .part("numbering.xml", "numbering", numbering)
                .read()
                .unwrap_or_else(|why| panic!("{what}: refused: {why:?}"));
            let reads = got.parts.iter().any(|(_, text, _)| text.contains("T0001"));
            let hides = got.left_out.iter().any(|(what, _)| *what == HiddenText);
            let expected = (is_shown, !is_shown);
            assert_eq!((reads, hides), expected, "{what}, {high} points");
        }
    }
}

/// An equation is not read, and Word gives it the room it takes.
#[test]
fn q30_what_an_equation_pushes_out_of_a_row_is_left_out() {
    let letters =
        |size: u32| format!(r#"<m:r><w:rPr><w:sz w:val="{size}"/></w:rPr><m:t>x</m:t></m:r>"#);
    let x = letters(20);
    let e = |holds: &str| format!("<m:e>{holds}</m:e>");
    let over =
        |up: &str, down: &str| format!("<m:f><m:num>{up}</m:num><m:den>{down}</m:den></m:f>");
    let rows = |count: usize, says: &str| {
        let row = format!("<m:mr>{}</m:mr>", e(&x));
        format!("<m:m><m:mPr>{says}</m:mPr>{}</m:m>", row.repeat(count))
    };
    let two = over(&over(&x, &x), &over(&x, &x));
    let nary = |place: &str| {
        let e = e(&x);
        format!(
            r#"<m:nary><m:naryPr><m:limLoc m:val="{place}"/></m:naryPr><m:sub>{x}</m:sub><m:sup>{x}</m:sup>{e}</m:nary>"#
        )
    };
    let low = |inside: &str| {
        let e = e(inside);
        format!("<m:limLow>{e}<m:lim>{x}</m:lim></m:limLow>")
    };
    let power = |up: &str| format!("<m:sSup>{}<m:sup>{up}</m:sup></m:sSup>", e(&x));
    let boxed = |inside: &str| format!("<m:borderBox>{}</m:borderBox>", e(inside));
    let boxes = boxed(&boxed(&boxed(&boxed(&x))));
    let broken = r#"<m:r><w:rPr><w:sz w:val="40"/></w:rPr><w:br/><w:br/><m:t>x</m:t></m:r>"#;
    let own_line = [
        ("a fraction of fractions", two.clone(), 36.0),
        ("one more", over(&two, &two), 71.4),
        ("three rows", rows(3, ""), 29.5),
        ("eight rows", rows(8, ""), 88.3),
        (
            "rows far apart",
            rows(3, r#"<m:rSpRule m:val="4"/><m:rSp m:val="10"/>"#),
            123.4,
        ),
        (
            "rows so many twips apart",
            rows(3, r#"<m:rSpRule m:val="3"/><m:rSp m:val="400"/>"#),
            46.0,
        ),
        (
            "an array",
            format!("<m:eqArr>{}</m:eqArr>", e(&x).repeat(8)),
            88.3,
        ),
        ("a sum", nary("undOvr"), 34.9),
        ("a sum with limits beside it", nary("subSup"), 25.8),
        ("limits below limits", low(&low(&low(&x))), 27.7),
        ("a power of powers", power(&power(&power(&x))), 15.1),
        ("boxes in boxes", boxes, 24.9),
        ("large letters", letters(100), 57.0),
        ("lines of its own", broken.to_string(), 70.3),
    ];
    let line = own_line.map(|(what, holds, down)| Pushed {
        what,
        body: format!("<w:p><m:oMathPara><m:oMath>{holds}</m:oMath></m:oMathPara></w:p>")
            + &ten("", ""),
        down,
    });
    assert_pushed("", &line);

    // Among the letters of a line, which then stand at its middle.
    let inside = |what, holds: String, below: f64, beside: f64| {
        let math = format!("<m:oMath>{holds}</m:oMath>");
        let beside_it = para("", &(math.clone() + &run("", "T0001")));
        let below_it = para("", &(math + &run("", "x"))) + &ten("", "");
        [(below_it, below), (beside_it, beside)].map(|(body, down)| Pushed { what, body, down })
    };
    assert_pushed("", &inside("eight rows", rows(8, ""), 88.3, 38.4));
    assert_pushed("", &inside("fractions", over(&two, &two), 44.7, 16.6)[..1]);

    // What takes no room more than a line does.
    let flat = format!(
        r#"<m:f><m:fPr><m:type m:val="lin"/></m:fPr><m:num>{x}</m:num><m:den>{x}</m:den></m:f>"#
    );
    let nothing = format!(
        r#"<m:phant><m:phantPr><m:zeroAsc/><m:zeroDesc/></m:phantPr>{}</m:phant>"#,
        e(&two)
    );
    let hidden = r#"<m:r><w:rPr><w:vanish/><w:sz w:val="200"/></w:rPr><m:t>x</m:t></m:r>"#;
    for holds in [flat, nothing, hidden.to_string()] {
        let body = format!("<w:p><m:oMathPara><m:oMath>{holds}</m:oMath></m:oMathPara></w:p>");
        let body = in_a_cell(Some(420), &(body + &ten("", "")));
        assert_shown(&[(true, holds, body)]);
    }
}

/// What Word puts before a step of a list makes its line as high as it is itself.
#[test]
fn q30_what_a_list_s_number_pushes_out_of_a_row_is_left_out() {
    let list = |format: &str, text: &str, letters: &str| {
        format!(
            r#"<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="{format}"/><w:lvlText w:val="{text}"/><w:rPr>{letters}</w:rPr></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>"#
        )
    };
    let numbered = r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>"#;
    let step = |more: &str| para(&format!("{numbered}{more}"), &run("", "x"));
    let big = r#"<w:sz w:val="160"/>"#;
    let marked = format!("<w:rPr>{big}</w:rPr>");
    for (what, numbering, more, down) in [
        ("a number", list("decimal", "%1.", big), "", 76.8),
        ("a sign", list("bullet", "•", big), "", 76.8),
        ("a blank", list("bullet", " ", big), "", 76.8),
        ("as its mark", list("decimal", "%1.", ""), &*marked, 76.8),
        (
            "raised",
            list("decimal", "%1.", r#"<w:position w:val="100"/>"#),
            "",
            61.5,
        ),
        ("of no list", String::new(), &*marked, 76.8),
    ] {
        let body = step(more) + &ten("", "");
        assert_pushed(&numbering, &[Pushed { what, body, down }]);
        // The step itself stands at the foot of its line.
        let body = para(&format!("{numbered}{more}"), &run("", "T0001"));
        let down = down - 11.5;
        assert_pushed(&numbering, &[Pushed { what, body, down }]);
    }
    let hidden = format!("<w:vanish/>{big}");
    for (what, numbering, more) in [
        ("nothing before it", list("bullet", "", big), ""),
        ("a hidden number", list("decimal", "%1.", &hidden), ""),
        (
            "a lowered one",
            list("decimal", "%1.", r#"<w:position w:val="-100"/>"#),
            "",
        ),
        ("a small one", list("decimal", "%1.", ""), ""),
        (
            "in a line that does not grow",
            list("decimal", "%1.", big),
            &*line(240, "exact"),
        ),
    ] {
        let body = in_a_cell(Some(420), &(step(more) + &ten("", "")));
        let got = doc(body)
            .part("numbering.xml", "numbering", numbering)
            .read();
        let got = got.unwrap_or_else(|why| panic!("{what}: refused: {why:?}"));
        let read: Vec<_> = got.parts.iter().map(|part| part.1.as_str()).collect();
        assert_eq!(read, ["x T0001"], "{what}");
    }
}

/// An `EQ` field, a code of bars and the way to say a word take the room Word gives them.
#[test]
fn q30_what_fields_and_ruby_push_out_of_a_row_is_left_out() {
    let mark = |kind: &str| run_of(&format!(r#"<w:fldChar w:fldCharType="{kind}"/>"#));
    let field = |code: &str, letters: &str| {
        let code = format!(r#"<w:instrText xml:space="preserve"> {code} </w:instrText>"#);
        let code = run_of(&format!("<w:rPr>{letters}</w:rPr>{code}"));
        mark("begin") + &code + &mark("separate") + &mark("end")
    };
    let eight = r"EQ \a(H,H,H,H,H,H,H,H)";
    for (what, code, letters, down) in [
        ("raised", r"EQ \s\up40(HHH)", "", 51.4),
        ("lowered", r"EQ \s\do40(HHH)", "", 51.4),
        ("room below", r"EQ \s\di40()HHH", "", 46.3),
        ("fractions", r"EQ \f(\f(HHH,HHH),\f(HHH,HHH))", "", 48.9),
        ("rows", eight, "", 91.9),
        ("rows apart", r"EQ \a\vs20(H,H,H)", "", 74.4),
        ("an integral", r"EQ \i(a,b,HHH)", "", 40.6),
        (
            "large letters",
            r"EQ \o(H,H)",
            r#"<w:sz w:val="100"/>"#,
            57.0,
        ),
        ("bars", r#"DISPLAYBARCODE "1" QR"#, "", 83.0),
    ] {
        let body = para("", &(field(code, letters) + &run("", "x"))) + &ten("", "");
        assert_pushed("", &[Pushed { what, body, down }]);
    }
    let raised = para("", &(field(r"EQ \s\up60(H)", "") + &run("", "T0001")));
    let what = "beside something raised";
    assert_pushed(
        "",
        &[Pushed {
            what,
            body: raised,
            down: 60.0,
        }],
    );
    let exact = para(&line(240, "exact"), &(field(eight, "") + &run("", "x")));
    let body = in_a_cell(Some(420), &(exact + &ten("", "")));
    assert_shown(&[(true, "in a line that does not grow".into(), body)]);

    let ruby = |size: u32, raise: u32, text: &str| {
        let above = run("", "up");
        let below = run("", text);
        run_of(&format!(
            r#"<w:ruby><w:rubyPr><w:hps w:val="{size}"/><w:hpsRaise w:val="{raise}"/><w:hpsBaseText w:val="200"/></w:rubyPr><w:rt>{above}</w:rt><w:rubyBase>{below}</w:rubyBase></w:ruby>"#
        ))
    };
    for (what, size, raise, down) in [
        ("far above", 10, 80, 46.8),
        ("farther above", 10, 400, 206.8),
        ("large", 60, 18, 39.1),
        ("larger", 120, 18, 67.0),
    ] {
        let body = para("", &ruby(size, raise, "x")) + &ten("", "");
        assert_pushed("", &[Pushed { what, body, down }]);
        let body = para("", &ruby(size, raise, "T0001"));
        let down = down - 11.5;
        assert_pushed("", &[Pushed { what, body, down }]);
    }
}

/// What Word puts among the letters by itself takes the room it takes there: numbers, dates, the
/// words that say something is missing, signs, tabs, pictures and lines across the page. Asked of
/// Word 16, one by one (`docs/sources.md`).
#[test]
fn q30_what_word_puts_there_itself_pushes_out_of_a_row_is_left_out() {
    // A line of 300 points, as Word was asked with.
    let short = r#"<w:ind w:right="3020"/>"#;
    let large = r#"<w:sz w:val="200"/>"#;
    let mark = |kind: &str| run_of(&format!(r#"<w:fldChar w:fldCharType="{kind}"/>"#));
    let field = |code: &str, result: Option<&str>, [of_code, of_result]: [&str; 2]| {
        let code = format!(r#"<w:instrText xml:space="preserve"> {code} </w:instrText>"#);
        let code = run_of(&format!("<w:rPr>{of_code}</w:rPr>{code}"));
        let result = result.map(|words| mark("separate") + &run(of_result, words));
        mark("begin") + &code + &result.unwrap_or_default() + &mark("end")
    };
    let row = |holds: String| para(short, &(holds + &run("", "x"))) + &ten("", "");
    // How many lines of large letters each takes.
    for (code, result, letters, lines) in [
        ("PAGE", None, [large, ""], 1.0),
        ("PAGE", Some("7"), [large, ""], 1.0),
        ("PAGE \\* MERGEFORMAT", Some("7"), ["", large], 1.0),
        ("SEQ x", Some("7"), [large, ""], 1.0),
        ("SECTION", None, [large, ""], 1.0),
        ("AUTONUM", None, [large, ""], 1.0),
        ("LISTNUM", None, [large, ""], 1.0),
        ("SYMBOL 65", None, [large, ""], 1.0),
        ("SYMBOL 65 \\s 100", None, ["", ""], 1.0),
        ("SYMBOL 65 \\s 400", None, ["", ""], 4.0),
        ("DATE", None, [large, ""], 2.0),
        ("TIME", None, [large, ""], 2.0),
        ("SAVEDATE", None, [large, ""], 3.0),
        ("PAGEREF nothing", None, [large, ""], 4.0),
    ] {
        let body = row(field(code, result, letters));
        let (what, down) = (Box::leak(code.to_string().into_boxed_str()), 115.0 * lines);
        assert_pushed("", &[Pushed { what, body, down }]);
    }
    let of = |name: &str| run_of(&format!("<w:rPr>{large}</w:rPr><w:{name}/>"));
    for what in [
        "pgNum",
        "dayShort",
        "monthLong",
        "footnoteRef",
        "endnoteRef",
        "separator",
        "continuationSeparator",
        "noBreakHyphen",
    ] {
        // A name of a day may take more than one line.
        let (body, down) = (para("", &(of(what) + &run("", "x"))) + &ten("", ""), 115.0);
        assert_pushed("", &[Pushed { what, body, down }]);
    }

    let math = |letters: &str| {
        let letters =
            format!(r#"<m:r><w:rPr><w:sz w:val="20"/></w:rPr><m:t>{letters}</m:t></m:r>"#);
        para(short, &format!("<m:oMath>{letters}</m:oMath>")) + &ten("", "")
    };
    let styled = r#"<m:r><w:rPr><w:rStyle w:val="Large"/></w:rPr><m:t>x</m:t></m:r>"#;
    let picture = in_line(&plain("k"));
    let rule = |high: &str| {
        run_of(&format!(
            r#"<w:pict><v:rect style="width:0;height:{high}pt" o:hr="t"/></w:pict>"#
        ))
    };
    let tabs = run_of(&"<w:tab/>".repeat(40));
    let cases = [
        ("an equation of 100 letters and signs", math(&"x+".repeat(50)), 45.0),
        ("one of 500", math(&"x+".repeat(250)), 207.0),
        ("many of them", {
            let one = r#"<m:oMath><m:r><w:rPr><w:sz w:val="20"/></w:rPr><m:t>x+y+z</m:t></m:r></m:oMath>"#;
            para(short, &one.repeat(40)) + &ten("", "")
        }, 65.0),
        ("pictures in lines", para(r#"<w:ind w:right="3120"/>"#, &picture.repeat(11)) + &ten("", ""), 240.0),
        ("a line across the page", para(short, &rule("20").repeat(10)) + &ten("", ""), 270.0),
        ("a thin one", para(short, &rule("1.5").repeat(10)) + &ten("", ""), 115.0),
        ("tabs", para(short, &(tabs + &run("", "x"))) + &ten("", ""), 57.0),
    ]
    .map(|(what, body, down)| Pushed { what, body, down });
    assert_pushed("", &cases);
    let body = para("", &format!("<m:oMath>{styled}</m:oMath>")) + &ten("", "");
    let styles = style("character", "Large", &format!("<w:rPr>{large}</w:rPr>"));
    for (high, is_shown) in [(1700, false), (3000, true)] {
        let got = doc(in_a_cell(Some(high), &body))
            .part("styles.xml", "styles", styles.clone())
            .read()
            .expect("read");
        let reads = got.parts.iter().any(|(_, text, _)| text.contains("T0001"));
        assert_eq!(reads, is_shown, "an equation by its style, {high}");
    }

    // What takes no room more than a line does.
    let nothing = r#"<w:fldChar w:fldCharType="begin"/>"#;
    let large_mark = run_of(&format!("<w:rPr>{large}</w:rPr>{nothing}"));
    let around = large_mark
        + &run_of(r#"<w:instrText xml:space="preserve"> PAGE </w:instrText>"#)
        + &mark("end");
    let cases = [
        ("a large mark around a small number", around),
        ("nothing to see", field("TC x", None, [large, ""])),
        ("words kept", field("QUOTE ab", None, [large, ""])),
        ("a hidden number", field("PAGE", None, ["<w:vanish/>", ""])),
        ("a long equation with no signs", {
            let letters = "x".repeat(500);
            format!(r#"<m:oMath><m:r><w:rPr><w:sz w:val="20"/></w:rPr><m:t>{letters}</m:t></m:r></m:oMath>"#)
        }),
        ("a tab", run_of("<w:tab/>")),
    ]
    .map(|(what, holds)| (true, what.to_string(), in_a_cell(Some(560), &(para("", &holds) + &ten("", "")))));
    assert_shown(&cases);
}

/// Shapes that let no text stand beside them push it down, and a row does not grow with that.
#[test]
fn q30_what_a_shape_pushes_out_of_a_row_is_left_out() {
    // In points: how far from the left and the top, how wide and how high.
    let new = |[left, top, wide, high]: [i32; 4], wraps: &str, more: &str| {
        run_of(&format!(
            r#"<w:drawing><wp:anchor {more}><wp:positionH relativeFrom="column"><wp:posOffset>{}</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>{}</wp:posOffset></wp:positionV><wp:extent cx="{}" cy="{}"/>{wraps}<a:graphic><a:graphicData uri="x"><wps:wsp/></a:graphicData></a:graphic></wp:anchor></w:drawing>"#,
            left * 12_700,
            top * 12_700,
            wide * 12_700,
            high * 12_700,
        ))
    };
    let old = |wraps: &str| {
        run_of(&format!(
            r#"<w:pict><v:rect style="position:absolute;margin-left:0;margin-top:0;width:150pt;height:50pt"><w10:wrap xmlns:w10="urn:schemas-microsoft-com:office:word" {wraps}/></v:rect></w:pict>"#
        ))
    };
    let below = "<wp:wrapTopAndBottom/>";
    let square = r#"<wp:wrapSquare wrapText="bothSides"/>"#;
    let left = r#"<wp:wrapSquare wrapText="left"/>"#;
    let far = r#"distT="508000" distB="508000""#;
    let of_itself = |shape: String| para("", &(shape + &run("", "T0001")));
    let above_it = |shape: String| para("", &(shape + &run("", "x"))) + &ten("", "");
    let small = [0, 0, 5, 50];
    let cases = [
        ("narrow", of_itself(new(small, below, "")), 50.0),
        ("text after it", above_it(new(small, below, "")), 61.5),
        ("lower", of_itself(new([0, 10, 150, 50], below, "")), 60.0),
        ("with room around", of_itself(new(small, below, far)), 101.4),
        (
            "off to the right",
            of_itself(new([2000, 0, 150, 50], below, "")),
            50.0,
        ),
        (
            "from above",
            of_itself(new([0, -20, 150, 50], below, "")),
            50.0,
        ),
        (
            "text before it",
            ten("", "") + &para("", &new([0, -20, 150, 300], below, "")),
            300.0,
        ),
        (
            "too wide",
            of_itself(new([0, 0, 440, 100], square, "")),
            100.0,
        ),
        (
            "in the middle",
            of_itself(new([20, 0, 411, 100], square, "")),
            100.0,
        ),
        (
            "no room at its left",
            of_itself(new([0, 0, 300, 100], left, "")),
            100.0,
        ),
        (
            "of the older form",
            of_itself(old(r#"type="topAndBottom""#)),
            50.0,
        ),
        (
            "an embedded file",
            above_it(run_of(r#"<w:object><v:shape style="width:50pt;height:100pt"><v:imagedata r:id="p"/></v:shape><o:OLEObject r:id="o"/></w:object>"#)),
            100.0,
        ),
    ]
    .map(|(what, body, down)| Pushed { what, body, down });
    assert_pushed("", &cases);

    let hidden = |shape: String| shape.replace("<w:r>", "<w:r><w:rPr><w:vanish/></w:rPr>");
    let cell = |holds: String| {
        let cell = format!(r#"<w:tc><w:tcPr><w:tcW w:w="9020"/></w:tcPr>{holds}</w:tc>"#);
        table(
            "",
            &[row(r#"<w:trHeight w:val="420" w:hRule="exact"/>"#, &[cell])],
        )
    };
    let cases = [
        ("over the text", new(small, "<wp:wrapNone/>", "")),
        ("which says nothing of it", new(small, "", "")),
        ("beside it", new([0, 0, 300, 100], square, "")),
        ("in the middle", new([40, 0, 371, 100], square, "")),
        ("at its left", new([200, 0, 251, 100], left, "")),
        ("below it", new([0, 30, 150, 50], below, "")),
        ("older, over it", old(r#"type="none""#)),
        ("hidden", hidden(new(small, below, ""))),
    ]
    .map(|(what, shape)| (true, what.to_string(), cell(above_it(shape))));
    assert_shown(&cases);

    // A row that grows holds what is pushed down, and so does a page.
    let grows = in_a_cell(None, &above_it(new(small, below, "")));
    let page = above_it(new([0, 0, 5, 700], below, ""));
    assert_shown(&[(true, "a row".into(), grows), (true, "a page".into(), page)]);
}

/// A shape that stands among the lines of a paragraph leaves some of them above it.
#[test]
fn q30_lines_a_shape_pushes_out_of_a_row_are_not_most_of_their_paragraph() {
    // Ten lines of ten points, and after the first of them a shape 300 points high.
    let shape = r#"<w:drawing><wp:anchor><wp:positionV relativeFrom="paragraph"><wp:posOffset>152400</wp:posOffset></wp:positionV><wp:extent cx="1270000" cy="3810000"/><wp:wrapTopAndBottom/><a:graphic><a:graphicData uri="x"><wps:wsp/></a:graphicData></a:graphic></wp:anchor></w:drawing>"#;
    let sized = r#"<w:rPr><w:sz w:val="20"/></w:rPr>"#;
    let lines = format!(
        "<w:r>{sized}{shape}<w:t>T0001</w:t>{}</w:r>",
        "<w:br/><w:t>x</w:t>".repeat(9)
    );
    let in_a_row = |high: i32| in_a_cell(Some(high), &para(&line(240, "exact"), &lines));
    assert_shown(&[
        (false, "one line of ten".into(), in_a_row(3000)),
        (true, "all of them".into(), in_a_row(9000)),
    ]);
}

/// Many shapes at one place are taken for one, in no more time than a few.
#[test]
fn q30_many_shapes_that_push_text_are_followed_in_time() {
    let shape = |top: usize| {
        run_of(&format!(
            r#"<w:drawing><wp:anchor><wp:positionV relativeFrom="paragraph"><wp:posOffset>{}</wp:posOffset></wp:positionV><wp:extent cx="12700" cy="12700"/><wp:wrapTopAndBottom/></wp:anchor></w:drawing>"#,
            top * 12_700
        ))
    };
    let all: String = (0..20_000).map(|n| shape(n % 500)).collect();
    let body = para("", &(all + &run("", "x"))) + &plain("x").repeat(20_000) + &ten("", "");
    let got = doc(in_a_cell(Some(8_000), &body)).read().expect("read");
    assert!(got.parts.is_empty(), "all of it stands below the shapes");
}

/// Letters of 12 points with a gap below each paragraph are what Word takes for a file that says
/// nothing of them, and letters of 10 points with none for one that begins to say it.
#[test]
fn q30_what_a_file_does_not_say_is_as_word_has_it() {
    let letters = "<w:docDefaults><w:rPrDefault/></w:docDefaults>";
    let paragraphs = "<w:docDefaults><w:pPrDefault/></w:docDefaults>";
    let normal = r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"/>"#;
    let row = |high: u32, styles: Option<&str>| {
        let lines = plain("one") + &plain("two") + &plain("three");
        let mut doc = doc(in_a_cell(Some(high as i32 * 20), &lines));
        doc.is_bare = true;
        doc.parts = styles
            .map(|styles| ("styles.xml", "styles", styles.to_string()))
            .into_iter()
            .collect();
        doc.read().expect("read").parts[0].1.clone()
    };
    for (high, styles, seen) in [
        (32, Some(DEFAULTS), "one two three"),
        (32, Some(paragraphs), "one two"),
        (25, Some(paragraphs), "one two"),
        (32, Some(letters), "one two"),
        (25, Some(letters), "one"),
        (30, None, "one"),
        (30, Some(""), "one"),
        (30, Some("<w:docDefaults/>"), "one"),
        (30, Some(normal), "one"),
    ] {
        assert_eq!(row(high, styles), seen, "{high} points, {styles:?}");
    }
}

/// A cell that reaches over several rows is as high as they are together, and grows when the last
/// of them does. Its text stands where it begins, whatever stands around it.
#[test]
fn q30_a_cell_over_several_rows_is_as_high_as_they_are() {
    let merged = |heights: &[bool], empty: usize| {
        let mut rows = Vec::new();
        for (n, is_exact) in heights.iter().enumerate() {
            let rule = if *is_exact { r#" w:hRule="exact""# } else { "" };
            let height = format!(r#"<w:trHeight w:val="300"{rule}/>"#);
            let (merge, holds) = match n {
                0 => (
                    r#"<w:vMerge w:val="restart"/>"#,
                    "<w:p/>".repeat(empty) + &ten("", ""),
                ),
                _ => ("<w:vMerge/>", "<w:p/>".to_string()),
            };
            let tall = format!("<w:tc><w:tcPr>{merge}</w:tcPr>{holds}</w:tc>");
            rows.push(row(&height, &[tall, cell("", "x")]));
        }
        table("", &rows)
    };
    let mut cases: Vec<Case> = Vec::new();
    for (is_shown, heights, empty) in [
        (true, &[true, true, true][..], 2),
        (false, &[true, true, true], 4),
        (false, &[true], 1),
        (true, &[true, true, false], 6),
        (true, &[false, true, true], 1),
        (false, &[false, true, true], 6),
        (false, &[true, false, true], 6),
    ] {
        let what = format!("rows {heights:?} after {empty} lines");
        cases.push((is_shown, what, merged(heights, empty)));
    }
    assert_shown(&cases);

    // It goes on over the pages, as its rows do, though none of them does by itself.
    let restart = r#"<w:vMerge w:val="restart"/>"#;
    let far = "<w:p/>".repeat(60) + &ten("", "");
    let far = format!("<w:tc><w:tcPr>{restart}</w:tcPr>{far}</w:tc>");
    let high = r#"<w:trHeight w:val="5000" w:hRule="exact"/>"#;
    let more = || row(high, &[cell("<w:vMerge/>", ""), cell("", "x")]);
    let rows = [row(high, &[far, cell("", "x")]), more(), more(), more()];
    assert_shown(&[(true, "over the pages".into(), table("", &rows))]);

    let exact = r#"<w:trHeight w:val="300" w:hRule="exact"/>"#;
    let two = format!(
        "<w:tc><w:tcPr>{restart}</w:tcPr><w:p/>{}</w:tc>",
        plain("two")
    );
    let far = format!(
        "<w:tc><w:tcPr>{restart}</w:tcPr>{}{}</w:tc>",
        "<w:p/>".repeat(9),
        plain("CANARY")
    );
    let four = cell(restart, "four").replace("<w:rPr>", r#"<w:rPr><w:color w:val="FFFFFF"/>"#);
    let under = || cell("<w:vMerge/>", "");
    let rows = [
        row(exact, &[cell("", "one"), two, far, four]),
        row(exact, &[cell("", "below"), under(), under(), under()]),
        row(
            exact,
            &[cell("", ""), cell(restart, ""), cell("", ""), cell("", "")],
        ),
    ];
    let got = doc(table("", &rows)).read().expect("read");
    let texts: Vec<_> = got
        .parts
        .iter()
        .map(|(_, text, marks)| (text.as_str(), marks.as_slice()))
        .collect();
    assert_eq!(
        texts,
        [("one\ttwo\t\tfour", &[Mark::White][..]), ("below", &[])]
    );
    assert_eq!(got.left_out, [(HiddenText, 1)]);
}

/// The lines of a turned cell are as long as its row is high, and stand side by side.
#[test]
fn q30_text_that_does_not_fit_a_turned_cell_is_left_out() {
    let turned = |wide: i32, high: i32, says: &str| {
        let own = format!(
            r#"<w:tcW w:w="{wide}" w:type="dxa"/><w:tcMar><w:left w:w="0" w:type="dxa"/></w:tcMar><w:textDirection w:val="btLr"/>"#
        );
        let cell = format!("<w:tc><w:tcPr>{own}</w:tcPr>{}</w:tc>", ten(says, ""));
        let height = format!(r#"<w:trHeight w:val="{high}" w:hRule="exact"/>"#);
        table(r#"<w:tblLayout w:type="fixed"/>"#, &[row(&height, &[cell])])
    };
    let cases = [
        (false, 1500, 1, ""),
        (true, 1500, 120, ""),
        (true, 1500, 800, ""),
        (false, 60, 800, ""),
        (true, 300, 800, ""),
        (false, 1500, 800, r#"<w:ind w:left="2000"/>"#),
        (false, 1500, 800, r#"<w:ind w:left="-800"/>"#),
    ];
    let cases = cases.map(|(is_shown, wide, high, says)| {
        let what = format!("{wide} wide and {high} high {says}");
        (is_shown, what, turned(wide, high, says))
    });
    assert_shown(&cases);
}

/// Of the gaps two paragraphs leave between them the larger counts. A file may leave a gap to Word,
/// which makes it 14 points, or close it between two of one style. Each case is Word's answer.
#[test]
fn q30_what_a_gap_pushes_out_of_a_row_is_left_out() {
    let styles = r#"<w:style w:type="paragraph" w:default="1" w:styleId="N"><w:name w:val="Normal"/></w:style>"#.to_string()
        + &style("paragraph", "S", "")
        + &style("paragraph", "A", r#"<w:pPr><w:spacing w:beforeAutospacing="1"/></w:pPr>"#);
    let gap = |says: &str| format!("<w:spacing {says}/>");
    let none = gap("");
    let before = gap(r#"w:beforeAutospacing="1""#);
    let after = gap(r#"w:afterAutospacing="1""#);
    let close = |says: &str| gap(says) + "<w:contextualSpacing/>";
    let step =
        |says: &str| format!(r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>{says}"#);
    let is = |id: &str, says: &str| format!(r#"<w:pStyle w:val="{id}"/>{says}"#);
    let first = |says: &str| ten(says, "").replace("T0001", "k");
    let pair = |above: &str, below: &str| first(above) + &ten(below, "");
    let small = |holds: String| {
        let cell = format!("<w:tc><w:tcPr/>{holds}</w:tc>");
        table("", &[row("", &[cell])])
    };
    let check = |is_shown: bool, high: i32, what: &str, holds: &str| {
        let body = in_a_cell(Some(high), holds) + &plain("end");
        let got = doc(body).styles(&styles).read();
        let got = got.unwrap_or_else(|why| panic!("{what}: {why:?}"));
        let reads = got.parts.iter().any(|(_, text, _)| text.contains("T0001"));
        assert_eq!(reads, is_shown, "{what} in {high}");
    };
    // In a row of 560 twentieths of a point a second line of ten points has room, and no gap.
    let cases = [
        (true, "none", pair(&none, &none)),
        (false, "above", pair(&none, &before)),
        (false, "below", pair(&after, &none)),
        (false, "both", pair(&after, &before)),
        (
            false,
            "steps of no list",
            pair(
                &step(&after).replace(r#"numId w:val="1""#, r#"numId w:val="0""#),
                &step(&before).replace(r#"numId w:val="1""#, r#"numId w:val="0""#),
            ),
        ),
        (
            false,
            "a border above the first",
            pair(
                &format!(r#"<w:pBdr><w:top w:val="single" w:space="31"/></w:pBdr>{none}"#),
                &none,
            ),
        ),
        (false, "by a style", pair(&none, &is("A", ""))),
        (
            true,
            "taken back",
            pair(&none, &is("A", r#"<w:spacing w:beforeAutospacing="0"/>"#)),
        ),
        (
            true,
            "off",
            pair(&none, &gap(r#"w:beforeAutospacing="false""#)),
        ),
        (
            false,
            "over lines",
            pair(&none, &gap(r#"w:beforeLines="1" w:beforeAutospacing="1""#)),
        ),
        (true, "none at the top", ten(&before, "")),
        (
            true,
            "none at an end",
            small(first(&after)) + &ten(&none, ""),
        ),
        (
            false,
            "one of the file's own at an end",
            small(first(&gap(r#"w:after="280""#))) + &ten(&none, ""),
        ),
        (
            true,
            "two steps of a list",
            pair(&step(&after), &step(&before)),
        ),
        (false, "a step and none", pair(&step(&after), &none)),
        (false, "none and a step", pair(&none, &step(&before))),
        (
            false,
            "the file's own between steps",
            pair(&step(&gap(r#"w:after="600""#)), &step(&none)),
        ),
        (
            true,
            "closed",
            pair(&close(r#"w:after="600""#), &close(r#"w:before="600""#)),
        ),
        (
            true,
            "closed by one",
            pair(&close(r#"w:after="600""#), &none),
        ),
        (
            false,
            "not by the other",
            pair(&gap(r#"w:after="600""#), &close(r#"w:before="600""#)),
        ),
        (
            true,
            "closed, by name",
            pair(&is("N", &close(r#"w:after="600""#)), &none),
        ),
        (
            false,
            "of another style",
            pair(&is("S", &close(r#"w:after="600""#)), &none),
        ),
        (
            false,
            "to another style",
            pair(&is("S", &none), &close(r#"w:before="600""#)),
        ),
        (
            true,
            "closed and Word's own",
            pair(
                &close(r#"w:afterAutospacing="1""#),
                &close(r#"w:beforeAutospacing="1""#),
            ),
        ),
        (
            false,
            "closed, with nothing above",
            ten(&close(r#"w:before="600""#), ""),
        ),
        (
            true,
            "closed to a table",
            first(&close(r#"w:after="600""#)) + &small(ten(&none, "")),
        ),
    ];
    for (is_shown, what, holds) in &cases {
        check(*is_shown, 560, what, holds);
        check(true, 1_300, what, holds);
    }
    // In a frame, too, they stand in one another.
    let framed = |high: u32, says: &str| {
        let frame = format!(r#"<w:framePr w:w="3000" w:h="{high}" w:hRule="exact"/>"#);
        first(&(frame.clone() + &gap(&format!(r#"w:after="{says}""#))))
            + &ten(&(frame + &gap(r#"w:before="300""#)), "")
    };
    assert_shown(&[
        (true, "300 and 300".into(), framed(900, "300")),
        (false, "600 and 300".into(), framed(900, "600")),
    ]);
}

/// The page cuts off a box that stands partly off it, wherever the file counts its place from.
#[test]
fn q30_text_of_a_box_partly_off_the_page_is_left_out() {
    let text = ten("", "");
    let right = ten(r#"<w:jc w:val="right"/>"#, "");
    let mut cases: Vec<Case> = Vec::new();
    for (is_shown, from, at, holds) in [
        (false, "page", -1900, &text),
        (false, "page", -500, &text),
        (true, "page", -150, &text),
        (false, "page", -1900, &right),
        (true, "page", -500, &right),
        (true, "page", 11_300, &text),
        (false, "page", 11_800, &text),
        (false, "leftMargin", -500, &text),
        (false, "insideMargin", -1700, &text),
        (false, "margin", -2000, &text),
        (true, "margin", -1500, &text),
        (false, "column", -2000, &text),
        (true, "column", -1500, &text),
        (false, "character", -3000, &text),
        (true, "character", 1300, &text),
        (true, "rightMargin", 500, &text),
        (false, "rightMargin", 1300, &text),
        (false, "outsideMargin", 1300, &text),
    ] {
        let body = para("", &floating((from, at), ("page", 3000), holds)) + PAGE;
        cases.push((is_shown, format!("{at} from the {from}, {holds}"), body));
    }
    for (is_shown, from, at) in [
        (false, "page", -700),
        (false, "page", -150),
        (true, "page", -100),
        (false, "topMargin", -700),
        (false, "margin", -2000),
        (true, "margin", -1300),
        (true, "paragraph", -700),
    ] {
        let body = para("", &floating(("page", 3000), (from, at), &text)) + PAGE;
        cases.push((is_shown, format!("{at} down from the {from}"), body));
    }
    // Text that begins above the page is seen when most of its lines are on it.
    let lines = |count: usize| {
        let more = "<w:r><w:br/><w:t>more</w:t></w:r>".repeat(count);
        ten("", "").replace("</w:p>", &(more + "</w:p>"))
    };
    for (is_shown, count) in [(false, 1), (true, 5)] {
        let body = para("", &floating(("page", 3000), ("page", -400), &lines(count))) + PAGE;
        cases.push((is_shown, format!("{count} more lines"), body));
    }
    // A box that begins above the page ends as far below its own top as ever.
    let down = |above: i64, count: usize| {
        let low = line(280, "exact");
        let holds = para(&low, "").repeat(count) + &ten(&low, "");
        let high = floating(("page", 3000), ("page", above), &holds)
            .replace(r#"cy="508000""#, r#"cy="1244600""#);
        para("", &high) + PAGE
    };
    for (is_shown, above, count) in [
        (false, -600, 1),
        (true, -600, 3),
        (true, -600, 6),
        (false, -600, 8),
        (false, -1200, 3),
        (true, -1200, 6),
        (false, -1200, 8),
    ] {
        let what = format!("{count} lines down from {above}");
        cases.push((is_shown, what, down(above, count)));
    }
    // Lines that go down the page begin at the right side of their box, and those that go up it at
    // the lower end of its left side.
    let turned = |way: &str, across: i64, down: i64, holds: &str| {
        let body = para("", &floating(("page", across), ("page", down), holds));
        let body = body.replace(r#"cy="508000""#, r#"cy="1270000""#);
        let says = format!(r#"<wps:bodyPr vert="{way}" "#);
        body.replace("<wps:bodyPr ", &says) + PAGE
    };
    for (is_shown, way, across, down, holds) in [
        (true, "vert", -1000, 3000, &text),
        (false, "vert", 10_800, 3000, &text),
        (false, "vert", 3000, -700, &text),
        (true, "vert", 3000, -100, &text),
        (true, "vert", 3000, -1000, &right),
        (true, "vert", 3000, 16_000, &text),
        (false, "vert", 3000, 15_800, &right),
        (false, "vert270", -500, 3000, &text),
        (true, "vert270", 11_200, 3000, &text),
        (true, "vert270", 3000, -1000, &text),
        (false, "vert270", 3000, 15_800, &text),
        (false, "vert270", 3000, -1000, &right),
        (true, "vert270", 3000, 16_000, &right),
    ] {
        let what = format!("{way} at {across}, {down}, {holds}");
        cases.push((is_shown, what, turned(way, across, down, holds)));
    }
    assert_shown(&cases);

    // The second of two columns begins further to the right.
    let columns = PAGE.replace(
        "</w:sectPr>",
        r#"<w:cols w:num="2" w:space="3000"/></w:sectPr>"#,
    );
    let body = para("", &floating(("column", -2000), ("page", 3000), &text)) + &columns;
    assert_shown(&[(true, "two columns".into(), body)]);

    // On the even pages the wide margin is at the left.
    let uneven = PAGE.replace(r#"w:right="1440""#, r#"w:right="6000""#);
    let body = para("", &floating(("margin", 7000), ("page", 3000), &text)) + &uneven;
    for (settings, is_shown) in [("", true), ("<w:mirrorMargins/>", false)] {
        let file = doc(&*body).part("settings.xml", "settings", settings);
        let got = file.read().expect("read");
        assert_eq!(got.parts.len(), usize::from(is_shown), "{settings}");
        assert_eq!(got.left_out.len(), usize::from(!is_shown), "{settings}");
    }
}

/// Text that leaves some of its room empty may stand at the middle of it, or at its end. Where the
/// page cuts the room off, that decides what is seen of it.
#[test]
fn q30_text_at_the_middle_or_the_end_of_its_room_is_looked_for_there() {
    // A box of 100 points, with text about 58 points high whose fifth line is the one looked for,
    // or its first.
    let exact = line(232, "exact");
    let (one, other) = (ten(&exact, ""), para(&exact, ""));
    let first = one.clone() + &other.repeat(4);
    let last = other.repeat(4) + &one;
    let tall = other.repeat(9) + &one;
    let newer = |anchor: &str, down: i64, holds: &str| {
        let body = para("", &floating(("page", 3000), ("page", down * 20), holds));
        let says = format!(r#"<wps:bodyPr anchor="{anchor}" "#);
        body.replace(r#"cy="508000""#, r#"cy="1270000""#)
            .replace("<wps:bodyPr ", &says)
            + PAGE
    };
    let older = |anchor: &str, down: i64, holds: &str| {
        para(
            "",
            &run_of(&format!(
                r#"<w:pict><v:shape style="position:absolute;margin-left:100pt;margin-top:{down}pt;width:200pt;height:100pt;mso-position-horizontal-relative:page;mso-position-vertical-relative:page;v-text-anchor:{anchor}"><v:textbox inset="0,0,0,0"><w:txbxContent>{holds}</w:txbxContent></v:textbox></v:shape></w:pict>"#
            )),
        ) + PAGE
    };
    let mut cases: Vec<Case> = Vec::new();
    for (is_shown, anchor, down, holds) in [
        (false, "t", -40, &first),
        (false, "ctr", -40, &first),
        (true, "b", -40, &first),
        (true, "t", 780, &last),
        (false, "ctr", 780, &last),
        (false, "b", 780, &last),
        (true, "ctr", 780, &first),
        (true, "b", 780, &first),
        (false, "b", 802, &first),
        // Any other word has it stand at the top.
        (false, "dist", -40, &first),
        (true, "just", 780, &last),
        // What does not fit begins at the top, too.
        (false, "b", -40, &(first.clone() + &other.repeat(5))),
        (false, "b", 0, &tall),
        (false, "ctr", 0, &tall),
    ] {
        let what = format!("{anchor} at {down}: {holds}");
        cases.push((is_shown, what, newer(anchor, down, holds)));
    }
    for (is_shown, anchor, down, holds) in [
        (false, "top", -40, &first),
        (false, "middle", -40, &first),
        (true, "bottom", -40, &first),
        (false, "bottom", 780, &last),
        (true, "bottom-center", 780, &last),
    ] {
        let what = format!("older, {anchor} at {down}: {holds}");
        cases.push((is_shown, what, older(anchor, down, holds)));
    }
    // A row higher than its page.
    let cell = |at: &str, high: i32, rule: &str, holds: &str| {
        let says = format!(r#"<w:tcPr><w:tcW w:w="4000"/><w:vAlign w:val="{at}"/></w:tcPr>"#);
        let height = format!(r#"<w:trHeight w:val="{high}" w:hRule="{rule}"/>"#);
        table(
            "",
            &[row(&height, &[format!("<w:tc>{says}{holds}</w:tc>")])],
        ) + PAGE
    };
    for (is_shown, at, high, rule, holds) in [
        (true, "top", 31_680, "exact", &last),
        (false, "center", 31_680, "exact", &last),
        (false, "bottom", 31_680, "exact", &first),
        (true, "both", 31_680, "exact", &last),
        (true, "bottom", 10_000, "exact", &last),
        (true, "bottom", 31_680, "atLeast", &last),
        (false, "bottom", 600, "exact", &last),
    ] {
        let what = format!("a cell, {at}, {high} {rule}: {holds}");
        cases.push((is_shown, what, cell(at, high, rule, holds)));
    }
    assert_shown(&cases);
}

/// Word shows some words in another order than the file has them. A person who reads from the left
/// would read others than a model.
#[test]
fn q30_words_seen_in_another_order_refuse_the_file() {
    const HE: &str = "\u{5D0}\u{5D1}";
    let right = |text: &str| run("<w:rtl/>", text);
    let left = |text: &str| run("", text);
    let dir = |way: &str, holds: &str| format!(r#"<w:dir w:val="{way}">{holds}</w:dir>"#);
    let three =
        |between: &str| left("Aa") + &right(between) + &left("Bb") + &right(between) + &left("Cc");
    // How the line is read, whether all of it goes from right to left, and what it holds.
    for (is_turned, goes_leftward, holds) in [
        // As the file has them.
        (false, false, left("Aa Bb Cc")),
        (false, false, left("11 22 33")),
        (false, false, left("Aa \u{200F}Bb \u{200F}Cc")),
        (false, false, right("Aa Bb Cc")),
        (false, false, right("Aa 11-22 Bb")),
        (false, false, right("1,250.75")),
        (false, false, right("11%")),
        (false, false, three(" ")),
        (
            false,
            false,
            left("Room ") + &right("12") + &left(", floor ") + &right("3"),
        ),
        (false, false, left("Aa ") + &right(HE) + &left(" Cc")),
        (false, false, dir("ltr", &left("11 22"))),
        (false, false, dir("rtl", &left("Aa"))),
        (false, true, left("Aa Bb Cc")),
        (false, true, left("11 22 33")),
        (false, true, left("Aa Bb.")),
        (false, true, right("Aa Bb Cc")),
        (false, true, right("11.22.33")),
        (false, true, left("Aa") + &right(" ")),
        (false, true, left("Aa Bb") + &right(" ")),
        // Not as the file has them.
        (true, false, left("11 \u{200F}22 \u{200F}33")),
        (true, false, left("\u{200F}1 250")),
        (true, false, left("\u{200F}-5")),
        (
            true,
            false,
            left("\u{202B}Aa \u{200F}Bb \u{200F}Cc\u{202C}"),
        ),
        (true, false, right("11 22 33")),
        (true, false, right("11/22/33")),
        (true, false, right("11-22-33")),
        (true, false, right("-5")),
        (true, false, right("5-")),
        (true, false, right("11 Bb")),
        (true, false, left("11") + &right("-") + &left("22")),
        (true, false, dir("rtl", &left("11 22 33"))),
        (true, false, dir("rtl", &left("11 Bb 33"))),
        (true, true, three(" ")),
        (true, true, three(", ")),
        (true, true, left("Aa ") + &right("Bb") + &left(" Cc")),
        (true, true, left("Aa ") + &right("22") + &left(" Cc")),
        (true, true, left("Aa ") + &right(HE) + &left(" Cc Dd")),
        (true, true, left("Aa") + &run_of("<w:tab/>") + &left("Bb")),
        (true, true, right("-5")),
    ] {
        let own = if goes_leftward { "<w:bidi/>" } else { "" };
        let line = para(own, &holds);
        let file = doc(line.clone() + &plain("Other words of the file"));
        let is_refused = file
            .read()
            .is_err_and(|refusal| refusal.why == Why::UnreadableText);
        assert_eq!(is_refused, is_turned, "{goes_leftward} {holds}");
        // Where nobody sees the line it refuses nothing, and it does so whatever else the file
        // holds: nobody may see that.
        let hidden = line.replace("<w:t", "<w:rPr><w:vanish/></w:rPr><w:t");
        assert!(doc(hidden).read().is_ok(), "hidden: {holds}");
        let from_the_right = right(&format!("{HE} {HE} {HE} {HE} {HE} {HE} {HE}"));
        let file = doc(line + &para("<w:bidi/>", &from_the_right)).read();
        assert_eq!(file.is_err(), is_turned, "in Hebrew: {holds}");
    }
}

/// What Word 16 made of a line with something between its words that is not in its text, or with a
/// part of a word from right to left: whether it showed them in another order.
#[test]
fn q30_what_is_seen_between_words_turns_them_too() {
    let r = |goes_left: bool, holds: &str| {
        let own = if goes_left { "<w:rtl/>" } else { "" };
        format!("<w:r><w:rPr>{own}</w:rPr>{holds}</w:r>")
    };
    let words = |goes_left: bool, words: &str| {
        let words = format!(r#"<w:t xml:space="preserve">{words}</w:t>"#);
        r(goes_left, &words)
    };
    let field = |goes_left: bool, code: &str| {
        r(goes_left, r#"<w:fldChar w:fldCharType="begin"/>"#)
            + &r(goes_left, &format!("<w:instrText>{code}</w:instrText>"))
            + &r(goes_left, r#"<w:fldChar w:fldCharType="end"/>"#)
    };
    let picture = |goes_left: bool| {
        let picture = in_line("");
        let own = if goes_left { "<w:rtl/>" } else { "" };
        picture.replacen("<w:r>", &format!("<w:r><w:rPr>{own}</w:rPr>"), 1)
    };
    let number = |goes_left| r(goes_left, r#"<w:footnoteReference w:id="1"/>"#);
    let page = |goes_left| r(goes_left, "<w:pgNum/>");
    let day = |goes_left| r(goes_left, "<w:dayShort/>");
    let soft = |goes_left| r(goes_left, "<w:softHyphen/>");
    let assert_turned = |line: &str, goes_leftward: bool, is_turned: bool| {
        let own = if goes_leftward { "<w:bidi/>" } else { "" };
        let got = doc(para(own, line))
            .part("footnotes.xml", "footnotes", note(1, "", &plain("note")))
            .read();
        let is_refused = got.is_err_and(|refusal| refusal.why == Why::UnreadableText);
        assert_eq!(is_refused, is_turned, "{goes_leftward} {line}");
    };
    // What stands there; whether it turns the words around it in a line from right to left when
    // only it goes there, and when all of the line does, there and in a line from the left.
    for (what, alone, in_all, in_all_from_left) in [
        ("note", true, true, true),
        ("page", true, true, true),
        ("day", true, true, true),
        ("picture", false, true, true),
        ("soft hyphen", true, false, false),
        ("number", true, false, false),
        ("nothing", false, false, false),
    ] {
        let there = |goes_left: bool| match what {
            "note" => number(goes_left),
            "page" => page(goes_left),
            "day" => day(goes_left),
            "picture" => picture(goes_left),
            "soft hyphen" => soft(goes_left),
            "number" => words(goes_left, "1"),
            _ => String::new(),
        };
        let line = |around: bool, it: bool| {
            words(around, "Bob ") + &there(it) + &words(around, " pays Alice")
        };
        assert_turned(&line(false, false), true, false);
        assert_turned(&line(false, true), false, false);
        assert_turned(&line(false, true), true, alone);
        assert_turned(&line(true, true), true, in_all);
        assert_turned(&line(true, true), false, in_all_from_left);
    }
    // One that goes nowhere parts the words around it in a line from right to left.
    let parted = words(true, "Bob ") + &soft(false) + &words(true, " pays Alice");
    assert_turned(&parted, true, true);
    assert_turned(&parted, false, false);
    let either = |line: String, from_left: bool, from_right: bool| {
        assert_turned(&line, false, from_left);
        assert_turned(&line, true, from_right);
    };
    // A page's number the file has not saved goes the way of its field.
    either(
        words(false, "Bob ") + &field(true, "PAGE") + &words(false, " pays Alice"),
        false,
        true,
    );
    // Also where the number itself goes nowhere, and where only what is before it goes there.
    let around = words(true, "Bob ") + &number(false) + &words(true, " pays Alice");
    either(around, true, true);
    let before = words(true, "Bob ") + &number(true) + &words(false, " pays Alice");
    either(before, true, true);
    let after = words(false, "Bob ") + &number(true) + &words(true, " pays Alice");
    either(after, false, true);
    let numbers = words(true, "22 ") + &number(false) + &words(true, " 33");
    either(numbers, true, true);
    // One word, or one number, may be made of parts, which change places.
    for (line, from_left) in [
        (words(false, "22") + &words(true, "33"), false),
        (
            words(false, "2") + &words(true, "5") + &words(false, "3"),
            false,
        ),
        (words(false, "Aa") + &words(true, "1"), false),
        (
            words(false, "Aa") + &soft(true) + &words(false, "Bb"),
            false,
        ),
        (
            words(false, "22") + &number(true) + &words(false, "33"),
            false,
        ),
    ] {
        either(line, from_left, true);
    }
    // After the last word it changes nothing of them.
    either(words(false, "Bob pays Alice") + &number(true), false, false);
    either(words(true, "Bob pays Alice") + &number(true), false, false);
    // Before the first it turns all of them in a line from the left, unless there is only one.
    for goes_left in [true, false] {
        let before = words(true, " ") + &number(goes_left);
        either(
            before.clone() + &words(false, "Bob pays Alice"),
            true,
            false,
        );
        either(before + &words(false, "Bob"), false, false);
        let alone = number(goes_left) + &words(false, " Bob pays Alice");
        either(alone, false, false);
    }
    // What nobody sees turns nothing.
    let hidden = number(true).replace("<w:rtl/>", "<w:rtl/><w:vanish/>");
    either(
        words(true, "Bob ") + &hidden + &words(true, " pays Alice"),
        false,
        false,
    );
    // In a part of the line that goes from right to left, with the words in others that do not.
    let dir = |way: &str, holds: &str| format!(r#"<w:dir w:val="{way}">{holds}</w:dir>"#);
    let parts = |between: &str| {
        let [bob, alice] = ["Bob ", " pays Alice"].map(|text| dir("ltr", &words(false, text)));
        dir("rtl", &(bob + between + &alice))
    };
    assert_turned(&parts(&number(true)), false, true);
    assert_turned(&parts(""), false, false);
    // One word or number made of such parts is turned as well.
    for (one, other) in [("22", "33"), ("Aa", "Bb")] {
        for (between, is_turned) in [
            (number(true), true),
            (page(true), true),
            (day(true), true),
            (number(false), false),
            (page(false), false),
            (String::new(), false),
        ] {
            let [one, other] = [one, other].map(|text| dir("ltr", &words(false, text)));
            let line = dir("rtl", &(one + &between + &other));
            assert_turned(&line, false, is_turned);
        }
    }
}

/// What Word 16 made of numbers in a line from the left of which a part goes from right to left:
/// what stands at one end of the part is seen at its other end. `22.` before `33` is `.2233`.
#[test]
fn q30_a_number_seen_as_another_refuses_the_file() {
    const HE: &str = "\u{5D0}\u{5D1}";
    let is_refused = |own: &str, parts: [&str; 3]| {
        let [before, part, after] = parts;
        let line = run("", before) + &run("<w:rtl/>", part) + &run("", after);
        match doc(para(own, &line)).read() {
            Ok(got) => {
                assert_eq!(got.parts[0].1.trim(), parts.concat().trim());
                false
            }
            Err(refusal) => {
                assert_eq!(refusal.why, Why::UnreadableText, "{parts:?}");
                true
            }
        }
    };
    for (before, part, after, is_another) in [
        ("", "22.", "33", true),
        ("", "22,", "33", true),
        ("", "22:", "33", true),
        ("", "22.\u{200B}", "33", true),
        ("Aa ", "Bb 22.", "33", true),
        ("Aa ", "Bb 22 ", "33", true),
        ("Aa ", "Bb.", "33", true),
        ("Aa ", "Bb-", "33", true),
        ("22", ".33", "", true),
        ("22", ". ", "33", true),
        ("Aa ", ".33", " Bb", true),
        ("Aa ", "22.", "", true),
        ("Aa ", "22", ".33", false),
        ("Aa 22.", "33", "", false),
        ("Aa 22", ".", "33", false),
        ("Aa ", "22.33", " Bb", false),
        ("Aa ", "Bb 22.", " Cc", false),
        ("Aa ", "22%", " Bb", false),
        ("Aa ", "(22)", " Bb", false),
        ("Aa 22. ", "33", " Bb", false),
    ] {
        let is_so = is_refused("", [before, part, after]);
        assert_eq!(is_so, is_another, "{before:?} {part:?} {after:?}");
    }
    // Hebrew letters in that part, as `#`: numbers and Latin words keep their own way there.
    for (before, part, after, is_another) in [
        ("Aa ", "# 22.", "33 Bb", true),
        ("Aa ", "# 22", ".33 Bb", true),
        ("Aa ", "# 22", "33 Bb", true),
        ("Aa ", "22 #", "33 Bb", true),
        ("Aa ", "Cc 22 #", "33 Bb", true),
        ("Aa ", "# Cc.22", "33 Bb", true),
        ("Aa ", "# 22,5", "33 Bb", true),
        ("Aa 33", "22 #", " Bb", true),
        ("Aa 33.", "# 22", " Bb", true),
        ("Aa ", "# 22 33", " Bb", true),
        ("Aa ", "22 # 33", " Bb", true),
        ("Aa ", "22 #.", " Bb", false),
        ("Aa ", "# 22", " Bb", false),
        ("Aa ", "# 22.33", " Bb", false),
        ("Aa ", "# Cc 22", " 33 Bb", false),
        ("Aa ", "# 22 #", "33 Bb", false),
        ("Aa ", "#", " 33. Bb", false),
    ] {
        let part = part.replace('#', HE);
        let is_so = is_refused("", [before, &part, after]);
        assert_eq!(is_so, is_another, "{before:?} {part:?} {after:?}");
    }
    // In a line from right to left, where all of it goes there and where only a sign does.
    for (part, after, is_another) in [
        (".33", "", true),
        ("-33", "", true),
        ("-", "33", true),
        ("33", "", false),
        ("", ".33", false),
        ("", "33.", false),
    ] {
        let is_so = is_refused("<w:bidi/>", ["", part, after]);
        assert_eq!(is_so, is_another, "{part:?} {after:?}");
    }
}

/// What Word 16 made of the words around something that stands right after a word in Hebrew. What
/// Word puts there itself turns them in a line from the left, whether the file says that the word
/// goes from right to left or not; what stands there as a letter does not.
#[test]
fn q30_what_word_draws_after_a_word_from_right_to_left_turns_the_line() {
    const HE: &str = "\u{5D0}\u{5D1}";
    let left = |text: &str| run("", text);
    let right = |text: &str| run("<w:rtl/>", text);
    let field = |code: &str| {
        run_of(r#"<w:fldChar w:fldCharType="begin"/>"#)
            + &run_of(&format!("<w:instrText>{code}</w:instrText>"))
            + &run_of(r#"<w:fldChar w:fldCharType="end"/>"#)
    };
    let sign = |own: &str| {
        format!(r#"<w:r><w:rPr>{own}</w:rPr><w:sym w:font="Symbol" w:char="F0B7"/></w:r>"#)
    };
    let old = |place: &str| {
        run_of(&format!(
            r#"<w:pict><v:rect style="{place}width:10pt;height:5pt"/></w:pict>"#
        ))
    };
    // One that stands as a letter does, and one that stands free.
    let two = old("").replace(
        "</w:pict>",
        r#"<v:rect style="position:absolute;width:10pt;height:5pt"/></w:pict>"#,
    );
    let equation = "<m:oMath><m:r><m:t>x</m:t></m:r></m:oMath>".to_string();
    let ruby = "<w:ruby><w:rubyPr/><w:rt><w:r><w:t>o</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>u</w:t></w:r></w:rubyBase></w:ruby>";
    let number = run_of(r#"<w:footnoteReference w:id="1"/>"#);
    let chosen = field("FORMDROPDOWN").replace(
        r#"w:fldCharType="begin"/>"#,
        r#"w:fldCharType="begin"><w:ffData><w:ddList><w:result w:val="1"/><w:listEntry w:val="5"/><w:listEntry w:val="7"/></w:ddList></w:ffData></w:fldChar>"#,
    );
    let is_refused = |goes_leftward: bool, line: &str| {
        let own = if goes_leftward { "<w:bidi/>" } else { "" };
        let got = doc(para(own, line))
            .part("footnotes.xml", "footnotes", note(1, "", &plain("note")))
            .read();
        match got {
            Ok(_) => false,
            Err(refusal) => {
                assert_eq!(refusal.why, Why::UnreadableText, "{line}");
                true
            }
        }
    };
    for (what, it, turns) in [
        ("a note", number.clone(), true),
        ("the page", run_of("<w:pgNum/>"), true),
        ("the day", run_of("<w:dayShort/>"), true),
        ("a picture", in_line(""), true),
        ("an older one", old(""), true),
        ("two of them", old("") + &old("position:absolute;"), true),
        ("two in one", two.clone(), true),
        ("ink", run_of(r#"<w:contentPart r:id="x"/>"#), true),
        ("letters above others", run_of(ruby), true),
        ("a list's number", field("LISTNUM"), true),
        ("a paragraph's number", field("AUTONUM"), true),
        ("a formula", field("EQ \\x(5)"), true),
        ("bars", field("DISPLAYBARCODE 12 QR"), true),
        ("a sign's field", field("SYMBOL 97"), true),
        ("a button", field("MACROBUTTON x y"), true),
        ("a box to tick", field("FORMCHECKBOX"), true),
        ("a list to choose from", field("FORMDROPDOWN"), true),
        ("a gap", field("ADVANCE \\r 5"), true),
        ("nothing", String::new(), false),
        ("an entry of an index", field("XE x"), false),
        ("the page's field", field("PAGE"), false),
        ("a hyphen", run_of("<w:softHyphen/>"), false),
        ("a sign", sign(""), false),
        ("a sign that goes there", sign("<w:rtl/>"), false),
        ("an equation", equation.clone(), false),
        (
            "a shape",
            floating(("page", 5_000), ("page", 5_000), ""),
            false,
        ),
        ("an older one that floats", old("position:absolute;"), false),
    ] {
        for word in [right(HE), left(HE), right(" ")] {
            let line = left("Aa ") + &word + &it + &left(" Bb Cc");
            assert_eq!(is_refused(false, &line), turns, "{what} inside: {word}");
            let line = word.clone() + &it + &left(" Bb Cc");
            assert_eq!(is_refused(false, &line), turns, "{what} before: {word}");
        }
        // Not where anything else stands between them, or the line goes from right to left.
        let apart = left("Aa ") + &right(HE) + &left(" ") + &it + &left(" Bb Cc");
        assert!(!is_refused(false, &apart), "{what} after a blank");
        let first = right(HE) + &it + &left(" Bb Cc");
        assert!(!is_refused(true, &first), "{what} in a line from the right");
        assert!(is_refused(true, &(left("Aa ") + &first)), "{what} there");
    }
    // So does what was chosen in a list, which is read.
    let line = left("Aa ") + &right(HE) + &chosen + &left(" Bb Cc");
    assert!(is_refused(false, &line));
    // What the Hebrew word ends with, and whether it is still one that goes there.
    for (end, turns) in [
        ("", true),
        ("\u{5B8}", true),
        ("\u{5BE}", true),
        ("\u{200D}", true),
        ("\u{AD}", true),
        ("\u{200F}", true),
        ("\u{202C}", true),
        ("\u{200E}", false),
        (" ", false),
        (".", false),
        ("5", false),
        ("x", false),
        ("\u{663}", false),
    ] {
        let line = left(&format!("Aa {HE}{end}")) + &number + &left(" Bb Cc");
        assert_eq!(is_refused(false, &line), turns, "{end:?}");
    }
    // Signs that show nothing do the same alone, and two such things as one does.
    for sign in ["\u{200F}", "\u{61C}", "\u{202B}", "\u{2067}"] {
        let line = left(&format!("Aa {sign}")) + &number + &left(" Bb Cc");
        assert!(is_refused(false, &line), "{sign:?}");
    }
    // What nobody sees between the two changes nothing, nor does a field that is hidden.
    let run_that_hides = "<w:r><w:rPr><w:vanish/></w:rPr>";
    let hidden = field("PAGE").replace("<w:r>", run_that_hides);
    let instruction = format!("{run_that_hides}<w:instrText>");
    let looks_hidden = field("PAGE").replace("<w:r><w:instrText>", &instruction);
    for between in [hidden, looks_hidden] {
        let line = left("Aa ") + &right(HE) + &between + &number + &left(" Bb Cc");
        assert!(is_refused(false, &line), "{between}");
    }
    let page = run_of("<w:pgNum/>");
    // An equation or a page's number between the two parts them.
    for between in [equation.clone(), field("PAGE")] {
        let line = left("Aa ") + &right(HE) + &between + &page + &left(" Bb Cc");
        assert!(!is_refused(false, &line), "{between}");
    }
    let twice = left("Aa ") + &right(HE) + &number + &page + &left(" Bb Cc");
    assert!(is_refused(false, &twice));
    let goes_there = number.replace("<w:r>", "<w:r><w:rPr><w:rtl/></w:rPr>");
    // A word whose first letter alone goes there is parted from the rest.
    let one_word = right("2") + &number + &left("3");
    assert!(is_refused(false, &one_word));
    let after_one = left("Aa") + &goes_there + &page + &left(" Bb Cc");
    assert!(!is_refused(false, &after_one));
    let hyphen = r#"<w:r><w:rPr><w:rtl/></w:rPr><w:softHyphen/></w:r>"#;
    let after_a_hyphen = left("Aa") + hyphen + &page + &left(" Bb Cc");
    assert!(is_refused(false, &after_a_hyphen));

    // A sign and an equation stand between words that all go from right to left as letters that do
    // not: they turn them in a line that goes there.
    for it in [sign(""), sign("<w:rtl/>"), equation] {
        let all = right("Bob ") + &it + &right(" pays Alice");
        assert!(is_refused(true, &all), "{it}");
        assert!(!is_refused(false, &all), "{it}");
        let one_letter = right("B") + &it + &right(" pays Alice");
        assert!(is_refused(true, &one_letter), "{it}");
        let numbers = right("22 ") + &it + &right(" 33");
        assert!(is_refused(true, &numbers), "{it}");
        assert!(!is_refused(false, &numbers), "{it}");
        let alone = left("Bob ") + &it + &left(" pays Alice");
        assert!(!is_refused(true, &alone), "{it}");
        assert!(!is_refused(false, &alone), "{it}");
    }
    // One that floats leaves them side by side.
    let floats = right("22 ") + &floating(("page", 5_000), ("page", 5_000), "") + &right(" 33");
    assert!(is_refused(false, &floats));
}

/// Word lays each line by itself: a break in a paragraph parts what goes from right to left from
/// what stands in the lines before and after it.
#[test]
fn q30_each_line_of_a_paragraph_has_an_order_of_its_own() {
    const HE: &str = "\u{5D0}\u{5D1}";
    let right = |text: &str| run("<w:rtl/>", text);
    let left = |text: &str| run("", text);
    let hebrew = right(&format!("{HE} {HE} {HE} {HE} {HE} {HE}"));
    let number = run_of(r#"<w:footnoteReference w:id="1"/>"#);
    for next in [
        run_of("<w:br/>"),
        run_of("<w:cr/>"),
        "<w:r><w:rPr><w:rtl/></w:rPr><w:br/></w:r>".to_string(),
    ] {
        let assert_turned = |line: String, from_left: bool, from_right: bool| {
            for (own, is_turned) in [("", from_left), ("<w:bidi/>", from_right)] {
                let got = doc(para(own, &line))
                    .part("footnotes.xml", "footnotes", note(1, "", &plain("note")))
                    .read();
                let is_refused = got.is_err_and(|refusal| refusal.why == Why::UnreadableText);
                assert_eq!(is_refused, is_turned, "{own} {line}");
            }
        };
        let lines = |lines: &[&str]| lines.join(&next);
        let (one, other) = (right("1250"), right("3400"));
        assert_turned(lines(&[&one, &other]), false, false);
        assert_turned(lines(&[&right("Bob"), &left("Alice")]), false, false);
        assert_turned(lines(&[&right("11 22"), &other]), true, true);
        assert_turned(lines(&[&one, &right("33 44")]), true, true);
        assert_turned(
            lines(&[&left("Aa \u{200F}Bb"), &left("11 22")]),
            false,
            false,
        );
        assert_turned(lines(&[&left("\u{202B}Aa"), &left("11 22")]), false, false);
        // A line from the left is one among many in Hebrew.
        let parted = left("Aa") + &right(" ") + &left("Bb") + &right(" ") + &left("Cc");
        assert_turned(lines(&[&parted, &hebrew]), false, true);
        assert_turned(lines(&[&hebrew, &parted]), false, true);
        assert_turned(lines(&[&hebrew, &left("Aa Bb Cc"), &hebrew]), false, false);
        // Numbers alone count for themselves, whatever the lines around them hold.
        let signed = left("11 \u{200F}22 \u{200F}33");
        assert_turned(lines(&[&hebrew, &signed]), true, true);
        assert_turned(lines(&[&left("Aa"), &signed]), true, true);
        assert_turned(lines(&[&right("11 22"), &hebrew]), true, true);
        assert_turned(lines(&[&(right("22.") + &left("33")), &hebrew]), true, true);
        assert_turned(lines(&[&left("11 22"), &hebrew]), false, false);
        // What stands in one line turns nothing in another.
        let noted = right(HE) + &number;
        assert_turned(
            lines(&[&(left("Aa ") + &noted), &left("Bb Cc")]),
            false,
            false,
        );
        assert_turned(
            lines(&[&right(HE), &(number.clone() + &left(" Aa Bb"))]),
            false,
            false,
        );
        assert_turned(
            lines(&[&left("Aa"), &(noted + &left(" Bb Cc"))]),
            true,
            false,
        );
    }
}

/// A word or a number of another script between those from left to right, a part of a line that
/// goes from right to left, and what stands at the end of such a part. Each line, and whether it
/// refuses the file in an ordinary paragraph and in one that goes from right to left. A few are
/// refused that Word shows in order; none is read that it does not.
#[test]
fn q30_words_that_change_places_with_another_script_refuse_the_file() {
    const HE: &str = "\u{5D0}\u{5D1}";
    const AR: &str = "\u{633}\u{644}";
    let left = |text: &str| run("", text);
    let right = |text: &str| run("<w:rtl/>", text);
    let is_refused = |own: &str, line: &str| {
        let got = doc(para(own, line)).read();
        got.is_err_and(|refusal| refusal.why == Why::UnreadableText)
    };
    let assert_turned = |line: String, is_in_left: bool, is_in_right: bool| {
        assert_eq!(is_refused("", &line), is_in_left, "{line}");
        assert_eq!(is_refused("<w:bidi/>", &line), is_in_right, "{line} there");
    };
    // Latin words in a part that goes there, with something between them that does by itself.
    for between in [
        HE, AR, "\u{5BE}", "\u{5F4}", "\u{61F}", "\u{6D4}", "\u{200F}", "\u{660}", "\u{7C0}",
    ] {
        let words = format!("Bob {between} pays Alice");
        assert_turned(right(&words), true, true);
        assert_turned(left("Aa ") + &right(&words) + &left(" Cc Dd"), true, true);
        let turned = left("Aa ") + &left(&format!("\u{202B}{words}\u{202C} Cc"));
        assert_turned(turned, true, true);
    }
    for between in ["\u{60C}", "\u{66A}", "\u{FD3E}", "\u{2067}"] {
        assert_turned(right(&format!("Bob {between} pays Alice")), false, false);
    }
    assert_turned(
        right("Bob ") + &right(HE) + &right(" pays Alice"),
        true,
        true,
    );
    assert_turned(
        right("Bob ") + &left(HE) + &right(" pays Alice"),
        false,
        true,
    );
    assert_turned(
        left("\u{202B}Bob") + &right(" ") + &left("pays Alice\u{202C}"),
        true,
        true,
    );
    assert_turned(left("Bob\u{202C} pays Alice"), false, false);
    assert_turned(right("Bob \u{202B}pays Alice"), true, true);
    assert_turned(right("22 \u{202B}euro"), true, true);
    assert_turned(right("Bob\u{85}pays Alice"), true, true);
    assert_turned(right("Bob\u{80}pays Alice"), false, false);
    assert_turned(right("Bob\tpays Alice"), false, true);
    assert_turned(left("Bob \u{660} pays Alice"), false, false);
    assert_turned(left("Bob\u{85}pays Alice"), false, false);
    // One sign that makes what follows go there is enough: with two of them, or a number after
    // one, words change places that no other script stands between.
    for text in [
        "{E}Bob pays Alice{P}",
        "{E}Bob pays{P} Alice",
        "Bob {E}pays Alice",
        "{E}22 euro{P} paid",
        "{E}Bob 22 euro{P}",
        "{E}Alice{P} {E}pays{P} {E}Bob{P}",
        "{E}Alice {E}pays {E}Bob",
        "Pay {E}Alice{P} {E}not{P} {E}Bob{P} now",
        "Bob {E}pays{P} 5 euro",
        "Bob {E}pays{P} -22 euro",
        "Total {E}-5{P}",
        "Bob is{E} not{P}able",
        "Pay {E}EUR{P} 5 6 now",
        // A sign that goes there itself, with a number after it.
        "Total {R}-{R}5 euro",
        "Total {R}5 euro",
        "Total \u{5D0} -{R}5 euro",
        "Total \u{5F4}-{R}5 euro",
        "Pay 5.{R} 22 euro",
        "Pay 1,{R} 250 euro",
        "Pay 5{L}{R} 22 euro",
        "Model A{R} 22 euro",
        // What a letter from there touches is seen beside the number after it.
        "Pay 5.\u{5D0} 22 euro",
        "Pay A\u{5D0} 22 euro",
        "Pay €\u{5D0} 22 euro",
        "Pay 22\u{5D0} 33 euro",
        // Signs that are no letters of ours end nothing.
        "Total \u{5D0} \u{2B9}22 33 euro",
        "Total \u{5D0}\u{345} -22 euro",
        "Total \u{5D0}\u{5B8}\u{5B8}\u{5B8}\u{5B8}\u{5B8}\u{5B8}\u{5B8}\u{5B8}\u{5B8} 22 33 euro",
        "Total \u{662}\u{662} \u{663}\u{663} euro",
        "Total \u{662} > \u{663} euro",
        // `>` is seen as `<` there.
        "If x {R}>{R} y",
        "If x {R}\u{2264}{R} y",
        "If x {E}>{P} y",
        "If x \u{5D0} > \u{5D0} y",
        "If x \u{5F4}>\u{5F4} y",
        // The digits of a number, also in a line that is read from the right.
        "\u{5D0}\u{5D1}\u{5D2}\u{5D3} 12{R}34 Bob",
        "\u{5D0}\u{5D1}\u{5D2}\u{5D3} 1{R},250 Bob",
        "\u{5D0}\u{5D1}\u{5D2}\u{5D3} 12{L}34 Bob",
    ] {
        let text = text.replace("{E}", "\u{202B}").replace("{P}", "\u{202C}");
        let text = text.replace("{R}", "\u{200F}").replace("{L}", "\u{200E}");
        assert_turned(left(&text), true, true);
    }
    // A sign at an end of what goes there is seen at the other one, and an Arabic digit is a word
    // by itself.
    for text in [
        "-22kg",
        "22kg-",
        "Aa 22-",
        "-22x 33",
        "Aa22-",
        "- 22",
        "22 -",
        "Aa 22 -",
        "- Aa 22",
        "Aa 22\u{BD}",
        "22\u{BD}",
        "\u{2B9}22",
        "11\u{2C6}22",
        "Aa\u{663} Bb Cc",
        "Aa\u{663}, Bb",
        "Aa \u{663}Bb Cc",
        "Aa \u{66B} Bb Cc",
    ] {
        assert_turned(right(text), true, true);
        assert_turned(left(text), false, false);
    }
    for text in [
        "\u{2460} Aa \u{2461} Bb",
        "\u{BD} Aa \u{BC} Bb",
        "Aa \u{BD}",
    ] {
        assert_turned(right(text), true, true);
        assert_turned(left(text), false, false);
    }
    // `½` and `①` are numbers, letters in a circle are letters, and a sign after a number that goes
    // along with such a word stays behind.
    for text in [
        "Aa \u{200F}\u{BD} \u{BC}\u{200F} Bb",
        "Aa \u{200F}\u{2460} \u{2461}\u{200F} Bb",
        "Aa \u{5F4}\u{BD} \u{BC}\u{5F4} Bb",
        "Aa \u{5D0} \u{BD} 22 Bb",
        "Aa \u{5D0} \u{2488} \u{2489} Bb",
        "\u{24DF}\u{24D0}\u{24E8} \u{5D0} 22 33 \u{24D4}",
        "\u{24AB}\u{249C}\u{24B4} \u{5D0} 22 33 \u{24A0}",
        "Aa \u{5D0} 22- Bb",
        "Aa \u{5D0} 22\u{BD} Bb",
        "Aa \u{5D0} 22* Bb",
        "Aa \u{663}- \u{5D0} Bb",
        "Aa \u{663}\u{200E} -\u{663} \u{5D0} Bb",
        // So does a point, when such a word comes after it: `22.` is seen as `.22`.
        "Aa \u{5F4}22.\u{5F4} Bb",
        "Aa \u{5F4}22,\u{5F4} Bb",
        "Aa \u{5D0} 22. \u{5D0} Bb",
        // The blank is seen in the middle of the word.
        "\u{202B} Aa\u{202C}Bb",
    ] {
        assert_turned(left(text), true, true);
    }
    for text in [
        "Aa \u{5D0} \u{BD} Bb",
        "Aa \u{5D0} 22% Bb",
        "Aa \u{5D0} 22 - Bb",
        "Aa \u{5D0} 22. Bb",
        "Aa \u{5F4}Bb 22.\u{5F4} Cc",
    ] {
        assert_turned(left(text), false, true);
    }
    for text in [
        "Aa -",
        "Aa 22%",
        "Aa 22.",
        "\u{BD}",
        "Aa 22 Cafe\u{301}",
        "(Aa) Bb Cc",
        "Aa (Bb) Cc",
    ] {
        assert_turned(right(text), false, false);
    }
    // One that touches something and has such a word after it goes away from what it touches.
    for text in [
        "Aa 22\u{663} \u{5D0} Bb",
        "Aa 22\u{663}\u{5D0} Bb",
        "Aa\u{663} \u{5D0} Bb",
        "Aa -\u{663} \u{5D0} Bb",
    ] {
        assert_turned(left(text), true, true);
    }
    assert_turned(left("Aa \u{663} Bb \u{5D0} Cc"), false, true);
    // What parts the line there parts what goes along with such a word.
    for (numbers, parted) in [("22", " 33 Cc"), ("", "22 33 Cc"), ("", "-22 Cc")] {
        let line = left(&format!("Bb \u{5D0} {numbers}")) + &right("\u{200B}") + &left(parted);
        assert!(!is_refused("", &line), "{line}");
    }
    // `>` in words that are said to go there, but for one between two of ours.
    for (line, is_turned) in [
        (left("If x ") + &right(">") + &left(" y"), true),
        (left("If x") + &right(" > ") + &left("y"), true),
        (right("22 > 11"), true),
        (right("> Bob"), true),
        (right(">"), true),
        (right("\u{2264}"), true),
        (right("Alice > Bob"), false),
        (left("Alice > Bob"), false),
        (left("> Bob"), false),
        (left(">"), false),
        (left(&HE.repeat(9)) + &right(" > ") + &left("Bob"), false),
    ] {
        assert_turned(line, is_turned, is_turned);
    }
    // A blank or a stop at the end of such a part goes to its other end, and joins two words.
    assert_turned(left("Bob is ") + &right(" not") + &left("able"), true, true);
    assert_turned(
        left("There is ") + &right("no ") + &left("table"),
        true,
        true,
    );
    assert_turned(left("Bob ") + &right("pays.") + &left("Alice"), true, true);
    assert_turned(left("Bob ") + &right("pays") + &left(" Alice"), false, true);
    assert_turned(
        left("Bob pays ") + &right(&format!("{HE} ")) + &left("5 euro"),
        false,
        true,
    );

    // Numbers after a word or a sign from right to left go along with it.
    for from_there in [HE, AR, "\u{5F4}", "\u{61F}", "\u{200F}"] {
        for (numbers, is_turned) in [
            ("22 33 euro", true),
            ("22 33", true),
            ("22, 33 euro", true),
            ("(22 33) euro", true),
            ("-22 euro", true),
            (".22 euro", true),
            ("22kg paid", true),
            ("22 euro 33", false),
            ("22 euro", false),
            ("1,250.75 euro", false),
            ("22% euro", false),
            ("euro 22 33", false),
            ("\u{200E}22 33 euro", false),
        ] {
            let line = format!("Bob paid Alice {from_there} {numbers}");
            // One that shows nothing refuses the line whatever the numbers after it are.
            assert_turned(left(&line), is_turned || from_there == "\u{200F}", true);
            // Not where only the word itself is said to go there, as Word writes it.
            let line = left("Bob paid Alice ") + &right(from_there) + &left(&format!(" {numbers}"));
            assert_eq!(is_refused("", &line), from_there == "\u{200F}", "{line}");
        }
        assert!(is_refused(
            "",
            &left(&format!("Bob {from_there} 22 {from_there} 33 paid"))
        ));
        let line = left(&format!("Bob 22 {from_there} 33 paid"));
        assert_eq!(is_refused("", &line), from_there == "\u{200F}", "{line}");
    }

    // In a line that is mostly from right to left the words are the file's, but a number whose
    // digits go two ways is another.
    let they = HE.repeat(9);
    for (line, is_turned) in [
        (left(&format!("{they} 22")) + &right("33"), true),
        (right(&format!("{they} 22")) + &left("33"), true),
        (left(&format!("{they} 22")) + &right(".33"), true),
        (left(&format!("{they} 22.")) + &right("33"), true),
        (
            left(&format!("{they} 22\u{200B}")) + &right("\u{200B}33"),
            true,
        ),
        (left(&format!("{they} 2")) + &right("3"), true),
        (left(&format!("{they} ")) + &right("22"), false),
        (left(&format!("{they} 22")) + &right("."), false),
        (left(&format!("{they} 22")) + &right(" 33"), false),
        (left(&format!("{they} 22")) + &right("..33"), false),
        (right(&format!("{they} 22 33 ")) + &left("Aa"), false),
    ] {
        assert_turned(line, is_turned, is_turned);
    }
}

/// Where Word 16 drew a word on its page, in points: how the shape is made that holds it, how that
/// or its group is turned, how it is turned in the group or its text in it, and from where to where
/// the word goes across the page and down it.
const TURNED: &str = "
new|rot=0||200 232 304 311
new|rot=600000||205 237 287 300
new|rot=2400000||234 261 245 271
new|rot=2640000||239 266 241 268
new|rot=2760000||242 268 239 266
new|rot=3000000||248 272 235 264
new|rot=4800000||297 309 223 256
new|rot=5400000||314 321 225 257
new|rot=6000000||325 338 230 262
new|rot=8040000||357 384 265 291
new|rot=8160000||358 386 267 293
new|rot=10800000||368 400 339 346
new|rot=13440000||334 360 382 409
new|rot=13560000||332 358 384 411
new|rot=16200000||279 286 393 425
new|rot=18960000||214 241 357 383
new|rot=21000000||198 231 316 328
new|flipV=1||368 400 339 346
new|flipH=1||200 232 304 311
new|flipV=1 flipH=1||368 400 339 346
new|flipV=1 rot=5400000||279 286 393 425
new|flipH=1 rot=5400000||314 321 225 257
new|flipH=1 rot=2700000||241 267 240 267
first|||100 132 204 211
second|||300 332 354 361
first||rot=5400000|151 159 163 195
second||rot=5400000|351 359 313 345
first||flipV=1|168 200 214 221
second||flipV=1|368 400 364 371
first||flipH=1|100 132 204 211
second||flipH=1|300 332 354 361
first|flipV=1||168 200 389 396
second|flipV=1||368 400 239 246
first|flipV=1|rot=5400000|151 159 338 370
second|flipV=1|rot=5400000|351 359 188 220
first|flipV=1|flipV=1|100 132 379 386
second|flipV=1|flipV=1|300 332 229 236
first|flipV=1|flipH=1|168 200 389 396
second|flipV=1|flipH=1|368 400 239 246
first|flipH=1||300 332 204 211
second|flipH=1||100 132 354 361
first|flipH=1|rot=5400000|341 349 230 262
second|flipH=1|rot=5400000|141 149 380 412
first|flipH=1|flipV=1|368 400 214 221
second|flipH=1|flipV=1|168 200 364 371
first|flipH=1|flipH=1|300 332 204 211
second|flipH=1|flipH=1|100 132 354 361
first|flipV=1 flipH=1||368 400 389 396
second|flipV=1 flipH=1||168 200 239 246
first|flipV=1 flipH=1|rot=5400000|341 349 405 437
second|flipV=1 flipH=1|rot=5400000|141 149 255 287
first|flipV=1 flipH=1|flipV=1|300 332 379 386
second|flipV=1 flipH=1|flipV=1|100 132 229 236
first|flipV=1 flipH=1|flipH=1|368 400 389 396
second|flipV=1 flipH=1|flipH=1|168 200 239 246
first|rot=5400000||339 346 150 182
second|rot=5400000||189 196 350 382
first|rot=5400000|rot=5400000|355 387 201 209
second|rot=5400000|rot=5400000|205 237 401 409
first|rot=5400000|flipV=1|329 336 218 250
second|rot=5400000|flipV=1|179 186 418 450
first|rot=5400000|flipH=1|339 346 150 182
second|rot=5400000|flipH=1|189 196 350 382
first|flipV=1 rot=5400000||154 161 218 250
second|flipV=1 rot=5400000||304 311 418 450
first|flipV=1 rot=5400000|rot=5400000|180 212 201 209
second|flipV=1 rot=5400000|rot=5400000|330 362 401 409
first|flipV=1 rot=5400000|flipV=1|163 171 150 182
second|flipV=1 rot=5400000|flipV=1|314 321 350 382
first|flipV=1 rot=5400000|flipH=1|154 161 218 250
second|flipV=1 rot=5400000|flipH=1|304 311 418 450
first|flipH=1 rot=5400000||339 346 350 382
second|flipH=1 rot=5400000||189 196 150 182
first|flipH=1 rot=5400000|rot=5400000|288 320 391 399
second|flipH=1 rot=5400000|rot=5400000|138 170 191 199
first|flipH=1 rot=5400000|flipV=1|329 336 418 450
second|flipH=1 rot=5400000|flipV=1|179 186 218 250
first|flipH=1 rot=5400000|flipH=1|339 346 350 382
second|flipH=1 rot=5400000|flipH=1|189 196 150 182
first|rot=2700000||208 234 126 154
second|rot=2700000||244 270 374 401
first|rot=2700000|rot=5400000|255 282 135 161
second|rot=2700000|rot=5400000|290 318 382 408
first|rot=2700000|flipV=1|248 274 181 209
second|rot=2700000|flipV=1|283 309 429 456
first|rot=2700000|flipH=1|208 234 126 154
second|rot=2700000|flipH=1|244 270 374 401
first|rot=1800000||167 196 142 164
second|rot=1800000||265 294 372 394
first|rot=1800000|rot=5400000|217 239 134 163
second|rot=1800000|rot=5400000|315 337 364 393
first|rot=1800000|flipV=1|218 247 184 207
second|rot=1800000|flipV=1|316 346 414 436
first|rot=1800000|flipH=1|167 196 142 164
second|rot=1800000|flipH=1|265 294 372 394
first|flipH=1 rot=2700000||350 376 268 295
second|flipH=1 rot=2700000||102 128 232 260
first|flipH=1 rot=2700000|rot=5400000|341 369 315 341
second|flipH=1 rot=2700000|rot=5400000|94 121 280 306
first|flipH=1 rot=2700000|flipV=1|389 415 322 350
second|flipH=1 rot=2700000|flipV=1|142 168 287 315
first|flipH=1 rot=2700000|flipH=1|350 376 268 295
second|flipH=1 rot=2700000|flipH=1|102 128 232 260
first|flipV=1 rot=2700000||124 150 305 332
second|flipV=1 rot=2700000||372 397 340 368
first|flipV=1 rot=2700000|rot=5400000|131 159 258 284
second|flipV=1 rot=2700000|rot=5400000|379 406 294 320
first|flipV=1 rot=2700000|flipV=1|85 111 250 277
second|flipV=1 rot=2700000|flipV=1|332 358 285 313
first|flipV=1 rot=2700000|flipH=1|124 150 305 332
second|flipV=1 rot=2700000|flipH=1|372 397 340 368
inner|||100 132 204 211
inner||flipH=1|200 232 204 211
inner||flipV=1|168 200 289 296
inner||rot=5400000|238 246 150 182
inner|flipH=1||300 332 204 211
inner|flipH=1|flipH=1|200 232 204 211
inner|flipH=1|flipV=1|368 400 289 296
inner|flipH=1|rot=5400000|254 261 218 250
inner|flipV=1||168 200 389 396
inner|flipV=1|flipH=1|268 300 389 396
inner|flipV=1|flipV=1|100 132 304 311
inner|flipV=1|rot=5400000|239 246 350 382
inner|rot=5400000||339 346 150 182
inner|rot=5400000|flipH=1|339 346 250 282
inner|rot=5400000|flipV=1|254 261 218 250
inner|rot=5400000|rot=5400000|368 400 289 296
old|||201 232 304 312
old first|||101 133 204 212
old second|||301 333 354 362
old|flip:x||201 232 304 312
old first|flip:x||301 333 204 212
old second|flip:x||100 132 354 362
old|flip:y||201 232 304 312
old first|flip:y||101 133 379 387
old second|flip:y||301 333 229 237
old|flip:xy||201 232 304 312
old first|flip:xy||101 133 204 212
old second|flip:xy||301 333 354 362
old|flip:x y||201 232 304 312
old first|flip:x y||301 333 379 387
old second|flip:x y||100 132 229 237
old|rotation:90||276 307 229 237
old first|rotation:90||325 345 154 179
old second|rotation:90||175 195 354 379
old|rotation:45||276 307 229 237
old first|rotation:45||229 248 121 146
old second|rotation:45||265 284 369 394
old|rotation:30||201 232 304 312
old first|rotation:30||158 190 166 174
old second|rotation:30||256 288 396 403
old|rotation:-44||201 232 304 312
old first|rotation:-44||68 100 298 306
old second|rotation:-44||316 348 267 275
old|rotation:316||201 232 304 312
old first|rotation:316||68 100 298 306
old second|rotation:316||316 348 267 275
old|rotation:180||200 232 304 312
old first|rotation:180||301 333 379 387
old second|rotation:180||100 132 229 237
old|flip:x;rotation:90||276 307 229 237
old first|flip:x;rotation:90||150 169 154 179
old second|flip:x;rotation:90||301 320 354 379
old|flip:y;rotation:90||276 307 229 237
old first|flip:y;rotation:90||325 345 354 379
old second|flip:y;rotation:90||175 195 154 178
old|flip:x;rotation:45||276 307 229 237
old first|flip:x;rotation:45||247 266 121 146
old second|flip:x;rotation:45||211 231 369 394
new||rot=0|200 232 304 311
new|rot=5400000|rot=0|314 321 225 257
new||rot=3600000|263 284 228 259
new|rot=5400000|rot=3600000|366 397 288 309
new||rot=5400000|314 321 225 257
new|rot=5400000|rot=5400000|368 400 339 346
new||rot=7200000|346 368 247 277
new|rot=5400000|rot=7200000|348 377 371 393
new||rot=10800000|368 400 339 346
new|rot=5400000|rot=10800000|279 286 393 425
new||rot=16200000|279 286 393 425
new|rot=5400000|rot=16200000|200 232 304 311
new||rot=18960000|214 241 357 383
new|rot=5400000|rot=18960000|242 268 239 266
new|rot=5400000|upright=1|275 307 229 236
";

/// Each of them moved off each side of the page, so far that the word is not seen, or that all of it
/// still is.
#[test]
fn q30_a_turned_shape_stands_where_word_draws_it() {
    let says = |turned: &str| {
        let one = |word: &str| {
            let (name, value) = word.split_once('=').expect("a name and a value");
            format!(r#"{name}="{value}" "#)
        };
        turned.split_whitespace().map(one).collect::<String>()
    };
    let text = ten("", "");
    // Lengths in points.
    let place = |turned: &str, [x, y, wide, high]: [i64; 4], more: &str| {
        let [x, y, wide, high] = [x, y, wide, high].map(|own| own * 12_700);
        let size = format!(r#"<a:ext cx="{wide}" cy="{high}"/>"#);
        let more = more.replace("SIZE", &format!(r#"cx="{wide}" cy="{high}""#));
        format!(
            r#"<a:xfrm {}><a:off x="{x}" y="{y}"/>{size}{more}</a:xfrm>"#,
            says(turned)
        )
    };
    let shape = |turned: &str, at: [i64; 4], body: &str| {
        let at = place(turned, at, "");
        let body = says(body);
        format!(
            r#"<wps:wsp><wps:spPr>{at}<a:prstGeom prst="rect"/></wps:spPr><wps:txbx><w:txbxContent>{text}</w:txbxContent></wps:txbx><wps:bodyPr {body} lIns="0" tIns="0" rIns="0" bIns="0"/></wps:wsp>"#
        )
    };
    let group = |name: &str, turned: &str, at: [i64; 4], holds: &str| {
        let at = place(turned, at, r#"<a:chOff x="0" y="0"/><a:chExt SIZE/>"#);
        format!("<wpg:{name}><wpg:grpSpPr>{at}</wpg:grpSpPr>{holds}</wpg:{name}>")
    };
    let anchor = |[x, y, wide, high]: [i64; 4], holds: &str| {
        let [x, y, wide, high] = [x, y, wide, high].map(|own| own * 12_700);
        run_of(&format!(
            r#"<w:drawing><wp:anchor><wp:positionH relativeFrom="page"><wp:posOffset>{x}</wp:posOffset></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>{y}</wp:posOffset></wp:positionV><wp:extent cx="{wide}" cy="{high}"/><a:graphic><a:graphicData uri="x">{holds}</a:graphicData></a:graphic></wp:anchor></w:drawing>"#
        ))
    };
    let old = |name: &str, style: &str, more: &str, holds: &str| {
        format!(r#"<v:{name} style="position:absolute;{style}" {more}>{holds}</v:{name}>"#)
    };
    let old_text =
        format!(r#"<v:textbox inset="0,0,0,0"><w:txbxContent>{text}</w:txbxContent></v:textbox>"#);
    let body = |kind: &str, turned: &str, inside: &str, x: i64, y: i64| {
        let on_the_page = |wide: i64, high: i64, x: i64, y: i64| {
            format!(
                "mso-position-horizontal-relative:page;mso-position-vertical-relative:page;margin-left:{x}pt;margin-top:{y}pt;width:{wide}pt;height:{high}pt;{turned}"
            )
        };
        let whole = [x + 100, y + 200, 300, 200];
        let holds = match kind {
            "new" => {
                let at = [x + 200, y + 300, 200, 50];
                anchor(at, &shape(turned, at, inside))
            }
            "first" | "second" => {
                let at = match kind {
                    "first" => [0, 0, 100, 25],
                    _ => [200, 150, 100, 25],
                };
                anchor(
                    whole,
                    &group("wgp", turned, [0, 0, 300, 200], &shape(inside, at, "")),
                )
            }
            "inner" => {
                let own = shape("", [0, 0, 100, 25], "");
                let own = group("grpSp", inside, [0, 0, 200, 100], &own);
                anchor(whole, &group("wgp", turned, [0, 0, 300, 200], &own))
            }
            "old" => {
                let at = on_the_page(200, 50, x + 200, y + 300);
                run_of(&format!(
                    "<w:pict>{}</w:pict>",
                    old("rect", &at, "", &old_text)
                ))
            }
            _ => {
                let at = match kind {
                    "old first" => "left:0;top:0;width:1000;height:250",
                    _ => "left:2000;top:1500;width:1000;height:250",
                };
                let own = old("rect", at, "", &old_text);
                let at = on_the_page(300, 200, x + 100, y + 200);
                let counts = r#"coordorigin="0,0" coordsize="3000,2000""#;
                run_of(&format!(
                    "<w:pict>{}</w:pict>",
                    old("group", &at, counts, &own)
                ))
            }
        };
        para("", &holds) + PAGE
    };
    let mut cases = Vec::new();
    for said in TURNED.trim().lines() {
        let mut parts = said.split('|');
        let [kind, turned, inside, there] = std::array::from_fn(|_| parts.next().expect("a part"));
        let mut there = there
            .split(' ')
            .map(|at| at.parse::<i64>().expect("a number"));
        let [left, right, top, bottom] = std::array::from_fn(|_| there.next().expect("a place"));
        const WIDE: i64 = 595;
        const HIGH: i64 = 842;
        for (is_shown, side, x, y) in [
            (false, "left", -right - 5, 0),
            (true, "left", 5 - left, 0),
            (false, "right", WIDE - left + 5, 0),
            (true, "right", WIDE - right - 5, 0),
            (false, "top", 0, -bottom - 6),
            (true, "top", 0, 5 - top),
            (false, "bottom", 0, HIGH - top + 6),
            (true, "bottom", 0, HIGH - bottom - 6),
        ] {
            let what = format!("{said}: off the {side} by {x}, {y}");
            cases.push((is_shown, what, body(kind, turned, inside, x, y)));
        }
    }
    assert_shown(&cases);
}

/// What a shape leaves empty beside its text makes its lines shorter, and so more of them.
#[test]
fn q30_what_a_shape_leaves_empty_beside_its_text_makes_more_lines() {
    let body = |left: u32| {
        let text = ten("", "").replace("T0001", &"T0001 word ".repeat(6));
        let size = r#"cx="1270000" cy="508000""#;
        para(
            "",
            &run_of(&format!(
                r#"<w:drawing><wp:inline><wp:extent {size}/><a:graphic><a:graphicData uri="x"><wps:wsp><wps:spPr><a:xfrm><a:ext {size}/></a:xfrm><a:prstGeom prst="rect"/></wps:spPr><wps:txbx><w:txbxContent>{text}</w:txbxContent></wps:txbx><wps:bodyPr lIns="{}" tIns="0" rIns="0" bIns="0"/></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing>"#,
                left * 12_700
            )),
        )
    };
    let cases = [
        (true, "nothing", body(0)),
        (false, "more than half", body(60)),
    ];
    assert_shown(&cases.map(|(is_shown, name, body)| (is_shown, name.to_string(), body)));
}

/// Text far below the top of its shape stands at the shape's left once that is turned by a quarter,
/// and at its right turned the other way.
#[test]
fn q30_text_low_in_a_turned_shape_is_turned_with_it() {
    let body = |turned: &str, left: i64| {
        let [left, own] = [left, 100].map(|own| own * 12_700);
        let text = ten("", "");
        para(
            "",
            &run_of(&format!(
                r#"<w:drawing><wp:anchor><wp:positionH relativeFrom="page"><wp:posOffset>{left}</wp:posOffset></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>{}</wp:posOffset></wp:positionV><wp:extent cx="{own}" cy="{own}"/><a:graphic><a:graphicData uri="x"><wps:wsp><wps:spPr><a:xfrm rot="{turned}"><a:ext cx="{own}" cy="{own}"/></a:xfrm><a:prstGeom prst="rect"/></wps:spPr><wps:txbx><w:txbxContent>{text}</w:txbxContent></wps:txbx><wps:bodyPr lIns="0" tIns="{}" rIns="0" bIns="0"/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing>"#,
                300 * 12_700,
                80 * 12_700
            )),
        ) + PAGE
    };
    let cases = [
        (false, "to the right, past the left", body("5400000", -60)),
        (true, "to the right, at the left", body("5400000", 5)),
        (true, "to the left, past the left", body("16200000", -60)),
        (false, "to the left, past the right", body("16200000", 535)),
        (true, "to the right, past the right", body("5400000", 535)),
    ];
    assert_shown(&cases.map(|(is_shown, name, body)| (is_shown, name.to_string(), body)));
}

/// Of a text whose first lines stand above the page a person sees the others.
#[test]
fn q29_text_that_begins_above_its_page_is_marked() {
    let lines = "<w:r><w:br/><w:t>more</w:t></w:r>".repeat(9);
    let text = ten("", "").replace("</w:p>", &(lines + "</w:p>"));
    for (down, marks) in [(0, &[][..]), (-100, &[]), (-800, &[Mark::Partly])] {
        let at = floating(("page", 3000), ("page", down), &text);
        let body = para("", &at.replace(r#"cy="508000""#, r#"cy="3810000""#)) + PAGE;
        let got = doc(body).read().expect("read");
        assert_eq!(got.parts.len(), 1, "{down}");
        assert_eq!(got.parts[0].2, marks, "{down}");
    }
}

/// Word shows no header that is to begin above its page, and such a footer at the top of it.
#[test]
fn q30_a_header_that_begins_above_its_page_is_left_out() {
    for (edge, name, at, is_shown) in [
        ("header", "header1.xml", -200, false),
        ("header", "header1.xml", 0, true),
        ("header", "header1.xml", 8_000, true),
        ("footer", "footer1.xml", -3_000, true),
        ("footer", "footer1.xml", 0, true),
        ("footer", "footer1.xml", 8_000, true),
    ] {
        let sect = format!(
            r#"<w:sectPr><w:{edge}Reference w:type="default" r:id="{edge}1"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:left="1440" w:right="1440" w:top="1440" w:bottom="1440" w:{edge}="{at}"/></w:sectPr>"#
        );
        let got = doc(plain("text") + &sect)
            .part(name, edge, plain("T0001"))
            .read()
            .expect("read");
        let reads = got.parts.iter().any(|(_, text, _)| text == "T0001");
        let hides = got.left_out.iter().any(|(what, _)| *what == HiddenText);
        assert_eq!((reads, hides), (is_shown, !is_shown), "{edge} at {at}");
    }
}

/// In a frame it is counted from the frame, but the frame does not cut the box off.
#[test]
fn q30_a_box_in_a_frame_stands_where_the_frame_does() {
    let text = ten("", "");
    let framed = |frame: &str, more: &str, holds: &str| {
        let frame = format!(r#"<w:framePr w:w="2000" w:vAnchor="page" w:y="3000" {frame}/>{more}"#);
        para(&frame, holds) + PAGE
    };
    let mut cases: Vec<Case> = Vec::new();
    for (is_shown, frame, from, at) in [
        (false, r#"w:hAnchor="page" w:x="9000""#, "column", 3500),
        (true, r#"w:hAnchor="page" w:x="9000""#, "column", -3000),
        (true, r#"w:hAnchor="page" w:x="500""#, "column", 3500),
        (false, r#"w:hAnchor="page" w:x="500""#, "column", -1900),
        (false, r#"w:hAnchor="page" w:x="9000""#, "page", 3500),
        (true, r#"w:hAnchor="page" w:x="9000""#, "page", -3000),
        (false, r#"w:hAnchor="page" w:x="9000""#, "margin", 3500),
        (true, r#"w:hAnchor="margin" w:x="7500""#, "column", -3000),
        (false, r#"w:hAnchor="margin" w:x="7500""#, "column", 3500),
        (
            false,
            r#"w:hAnchor="page" w:xAlign="left""#,
            "column",
            -7000,
        ),
        (true, r#"w:hAnchor="page" w:xAlign="left""#, "column", 7000),
        (
            true,
            r#"w:hAnchor="page" w:xAlign="center""#,
            "column",
            -1200,
        ),
        (
            false,
            r#"w:hAnchor="page" w:xAlign="center""#,
            "column",
            7000,
        ),
        (
            false,
            r#"w:hAnchor="margin" w:xAlign="center""#,
            "column",
            -7000,
        ),
        (
            true,
            r#"w:hAnchor="page" w:xAlign="right""#,
            "column",
            -7000,
        ),
        (
            false,
            r#"w:hAnchor="margin" w:xAlign="right""#,
            "column",
            7000,
        ),
        (
            true,
            r#"w:hAnchor="margin" w:xAlign="outside""#,
            "column",
            -7000,
        ),
        (
            false,
            r#"w:hAnchor="margin" w:xAlign="inside""#,
            "column",
            -7000,
        ),
    ] {
        let holds = floating((from, at), ("paragraph", 0), &text);
        let what = format!("{frame}, {at} from the {from}");
        cases.push((is_shown, what, framed(frame, "", &holds)));
    }
    for (is_shown, x, side, by) in [
        (false, 500, "left", -3000),
        (true, 500, "right", -3000),
        (true, 9000, "left", -3000),
        (false, 9000, "left", 3000),
        (false, 9000, "right", -3000),
        (true, 9000, "right", 3000),
    ] {
        let frame = format!(r#"w:hAnchor="page" w:x="{x}""#);
        let more = format!(r#"<w:ind w:{side}="{by}"/><w:jc w:val="{side}"/>"#);
        let what = format!("in a line, {frame}, {more}");
        cases.push((is_shown, what, framed(&frame, &more, &in_line(&text))));
    }
    // Down the page it is not known where the frame stands, so what is seen there is read.
    let frame = r#"w:hAnchor="page" w:x="3000""#;
    let holds = floating(("column", 0), ("page", -1900), &text);
    cases.push((true, "above it".into(), framed(frame, "", &holds)));
    assert_shown(&cases);
}

/// In a cell, a place is counted from the cell, whatever the file calls it.
#[test]
fn q30_a_box_in_a_cell_stands_where_the_cell_does() {
    let text = ten("", "");
    let second = |fixed: bool, holds: &str| {
        let own = r#"<w:tcW w:w="4000" w:type="dxa"/>"#;
        let cells = [
            cell(own, "first"),
            format!("<w:tc><w:tcPr>{own}</w:tcPr>{holds}</w:tc>"),
        ];
        let layout = if fixed {
            r#"<w:tblLayout w:type="fixed"/>"#
        } else {
            ""
        };
        table(layout, &[row("", &cells)]) + PAGE
    };
    let mut cases: Vec<Case> = Vec::new();
    for from in ["page", "margin", "column", "leftMargin", "character"] {
        for (is_shown, at) in [(false, -6500), (true, -3000), (true, 3000), (false, 8000)] {
            let holds = para("", &floating((from, at), ("paragraph", 0), &text));
            cases.push((
                is_shown,
                format!("{at} from the {from}"),
                second(true, &holds),
            ));
        }
    }
    for (is_shown, at) in [(true, -6500), (true, -3000), (false, 3000)] {
        let holds = para("", &floating(("rightMargin", at), ("paragraph", 0), &text));
        cases.push((
            is_shown,
            format!("{at} from the right"),
            second(true, &holds),
        ));
    }
    // The text of its cell begins after what that leaves empty.
    for (is_shown, empty, at) in [
        (true, 3000, -8000),
        (false, 2000, -8000),
        (true, 500, 3000),
        (false, 4000, 3000),
    ] {
        let holds = para("", &floating(("column", at), ("paragraph", 0), &text));
        let empty = format!(r#"<w:tcMar><w:left w:w="{empty}" w:type="dxa"/></w:tcMar></w:tcPr>"#);
        let table = second(true, &holds);
        let last = table.rfind("</w:tcPr>").expect("a cell");
        let table = table[..last].to_string() + &empty + &table[last + "</w:tcPr>".len()..];
        cases.push((is_shown, format!("{at} after {empty}"), table));
    }
    // The page begins further to the left of a table that begins further in.
    for (is_shown, begins, left) in [(true, 3000, -4000), (false, 0, -4000), (false, 3000, -7000)] {
        let holds = para(&format!(r#"<w:ind w:left="{left}"/>"#), &in_line(&text));
        let table = in_a_cell(None, &holds).replacen(
            "<w:tblPr>",
            &format!(r#"<w:tblPr><w:tblInd w:w="{begins}" w:type="dxa"/>"#),
            1,
        );
        cases.push((
            is_shown,
            format!("{left} in a table at {begins}"),
            table + PAGE,
        ));
    }
    // Down the page, too, it is counted from the cell: this one is not above the page.
    for from in ["page", "margin", "topMargin", "bottomMargin", "paragraph"] {
        let holds = para("", &floating(("page", 0), (from, -900), &text));
        cases.push((
            true,
            format!("above, from the {from}"),
            second(true, &holds),
        ));
    }
    // A shape in a line of a cell is not cut off by the cell, and is by the page.
    for (is_shown, fixed, left) in [
        (true, true, -3000),
        (false, true, -9000),
        (true, true, 4000),
        (false, true, 8000),
        (true, false, -3000),
        (false, false, -9000),
        // Word makes the first column narrower.
        (true, false, 8000),
    ] {
        let holds = para(&format!(r#"<w:ind w:left="{left}"/>"#), &in_line(&text));
        cases.push((
            is_shown,
            format!("{left} in a line, {fixed}"),
            second(fixed, &holds),
        ));
    }
    assert_shown(&cases);
}

#[test]
fn q30_a_box_in_a_line_stands_where_the_line_does() {
    let text = ten("", "");
    let mut cases: Vec<Case> = Vec::new();
    for (is_shown, says) in [
        (true, ""),
        (false, r#"<w:ind w:firstLine="25000"/>"#),
        (false, r#"<w:ind w:hanging="5000"/>"#),
        (false, r#"<w:ind w:left="-2000"/>"#),
        (true, r#"<w:ind w:left="9000"/>"#),
        (false, r#"<w:ind w:left="12000"/>"#),
        (true, r#"<w:ind w:right="25000"/>"#),
        (true, r#"<w:ind w:right="25000"/><w:jc w:val="right"/>"#),
        (false, r#"<w:ind w:right="-5000"/><w:jc w:val="right"/>"#),
        (true, r#"<w:ind w:right="3000"/><w:jc w:val="right"/>"#),
        (false, r#"<w:ind w:left="-20000"/><w:jc w:val="center"/>"#),
        (true, r#"<w:ind w:left="-2000"/><w:jc w:val="center"/>"#),
        (true, r#"<w:bidi/><w:ind w:right="-3000"/>"#),
        (false, r#"<w:bidi/><w:ind w:left="-3400"/>"#),
    ] {
        let body = para(says, &in_line(&text)) + PAGE;
        cases.push((is_shown, format!("in a line {says}"), body));
    }
    assert_shown(&cases);
}

/// A word may give the place of a box: a box wider than a margin that ends where the margin does
/// begins off the page. Asked of Word 16, in both forms.
#[test]
fn q30_a_box_a_word_puts_off_the_page_is_left_out() {
    let mut cases = Vec::new();
    for (margin, from, seen) in [
        // Of the words left, centre and right, those that leave its text on the page.
        (1440, "page", "left center right inside outside"),
        (1440, "margin", "left center right inside outside"),
        (1440, "leftMargin", "left inside"),
        (1440, "rightMargin", "left center right inside outside"),
        (1440, "insideMargin", "left inside"),
        (1440, "outsideMargin", "left center right inside outside"),
        (1440, "column", "left center right inside outside"),
        (1440, "character", "left inside"),
        (0, "leftMargin", "left inside"),
        (0, "rightMargin", "center right outside"),
        (0, "column", "left center right inside outside"),
    ] {
        let page = format!(
            r#"<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="0" w:bottom="0" w:left="{margin}" w:right="{margin}"/></w:sectPr>"#
        );
        let old = match from {
            "leftMargin" => "left-margin-area",
            "rightMargin" => "right-margin-area",
            "insideMargin" => "inner-margin-area",
            "outsideMargin" => "outer-margin-area",
            "column" => "text",
            "character" => "char",
            other => other,
        };
        for word in ["left", "center", "right", "inside", "outside"] {
            let is_seen = seen.split(' ').any(|seen| seen == word);
            // Half of a box this wide stands at a letter, and with it the text's first ones.
            if from == "character" && word == "center" {
                continue;
            }
            let new = drawing(0, 2000, "", &text_box("T0001")).replacen(
                r#"<wp:positionH relativeFrom="page"><wp:posOffset>0</wp:posOffset>"#,
                &format!(r#"<wp:positionH relativeFrom="{from}"><wp:align>{word}</wp:align>"#),
                1,
            );
            let new = new.replace(r#"cx="1270000""#, r#"cx="1905000""#);
            cases.push((
                is_seen,
                format!("{margin} {from} {word}"),
                para("", &run_of(&new)) + &page,
            ));
            let old = format!(
                r##"<w:pict><v:shape type="#_x0000_t202" style="position:absolute;width:150pt;height:40pt;mso-position-horizontal:{word};mso-position-horizontal-relative:{old}"><v:textbox><w:txbxContent>{}</w:txbxContent></v:textbox></v:shape></w:pict>"##,
                plain("T0001")
            );
            cases.push((
                is_seen,
                format!("{margin} {old}"),
                para("", &run_of(&old)) + &page,
            ));
        }
    }
    for (from, seen) in [
        ("topMargin", "top"),
        ("bottomMargin", "center bottom"),
        ("page", "top center bottom"),
        ("margin", "top center bottom"),
    ] {
        let page = r#"<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="0" w:bottom="0" w:left="1440" w:right="1440"/></w:sectPr>"#;
        for word in ["top", "center", "bottom"] {
            let is_seen = seen.split(' ').any(|seen| seen == word);
            let new = drawing(2000, 0, "", &text_box("T0001")).replacen(
                r#"<wp:positionV relativeFrom="page"><wp:posOffset>0</wp:posOffset>"#,
                &format!(r#"<wp:positionV relativeFrom="{from}"><wp:align>{word}</wp:align>"#),
                1,
            );
            cases.push((
                is_seen,
                format!("{from} {word}"),
                para("", &run_of(&new)) + page,
            ));
        }
    }
    assert_shown(&cases);
}

/// Letters raised above the top of their page, or lowered below its end, are not on it. A line that
/// grows with what stands in it takes raised ones along.
#[test]
fn q29_a_row_longer_than_its_page_is_read() {
    // Word goes on with it on the next page.
    let lines = plain("belt").repeat(400);
    let long = format!("<w:tc>{lines}</w:tc>");
    let inside = table("", &[row("", &[long.clone(), cell("", "end")])]);
    let around = format!("<w:tc>{inside}{}</w:tc>", plain("after"));
    let words = vec!["belt"; 400].join(" ");
    let doc =
        doc(table("", &[row("", &[long, cell("", "end")])]) + &table("", &[row("", &[around])]));
    assert_reads(
        &doc,
        &[&format!("{words}\tend"), &format!("{words} end after")],
        &[],
    );
}

/// Word cuts off, at the end of its page, what does not go on to the next one: each of these was
/// asked of it, with the line right above the end of the page and the one right below.
#[test]
fn q30_what_ends_with_its_page_is_left_out_below_it() {
    // A page of 500 points, with 32 lines from its upper margin to its end.
    let page = r#"<w:sectPr><w:pgSz w:w="12240" w:h="10000"/><w:pgMar w:top="1000" w:right="1440" w:bottom="1000" w:left="1440"/></w:sectPr>"#;
    let exact = r#"<w:spacing w:line="280" w:lineRule="exact"/>"#;
    let lines = |frame: &str, before: usize| {
        let line = |text: &str| para(&format!("{frame}{exact}"), &run("", text));
        line("").repeat(before) + &line("CANARY")
    };
    let table = |height: &str, turned: &str, inside: &str| {
        let cell = format!(
            r#"<w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/>{turned}</w:tcPr>{inside}</w:tc>"#
        );
        table("", &[row(height, &[cell])])
    };
    let high = r#"<w:trHeight w:val="31000" w:hRule="exact"/>"#;
    let in_a_row = |before| table(high, "", &lines("", before));
    let in_two = |before| table("", "", &(plain("a") + &in_a_row(before) + &plain("b")));
    let in_a_frame = |height: &str, before: usize| {
        let frame = format!(
            r#"<w:framePr w:w="4000" {height} w:vAnchor="page" w:hAnchor="page" w:x="2000" w:y="1000"/>"#
        );
        lines(&frame, before)
    };
    let in_a_box = |top: u32, before: usize| {
        let size = r#"<wp:extent cx="2540000" cy="12700000"/>"#;
        let place = format!(
            r#"<wp:positionH relativeFrom="page"><wp:posOffset>1270000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>{}</wp:posOffset></wp:positionV>"#,
            top * 635
        );
        let shape = format!(
            r#"<a:graphic><a:graphicData><wps:wsp><wps:spPr><a:xfrm><a:ext cx="2540000" cy="12700000"/></a:xfrm></wps:spPr><wps:txbx><w:txbxContent>{}</w:txbxContent></wps:txbx><wps:bodyPr lIns="0" tIns="0" rIns="0" bIns="0"/></wps:wsp></a:graphicData></a:graphic>"#,
            lines("", before)
        );
        format!(
            "<w:p><w:r><w:drawing><wp:anchor>{place}{size}{shape}</wp:anchor></w:drawing></w:r></w:p>"
        )
    };
    let in_a_turned_cell = |down: u32| {
        let turned = r#"<w:textDirection w:val="tbRl"/>"#;
        let down = format!(r#"<w:ind w:left="{down}"/>"#);
        table(high, turned, &para(&down, &run("", "CANARY")))
    };
    let mut cases = vec![
        ("a row", in_a_row(30), in_a_row(33)),
        ("a row in a cell", in_two(30), in_two(33)),
        (
            "a turned cell",
            in_a_turned_cell(7000),
            in_a_turned_cell(9000),
        ),
    ];
    for height in ["", r#"w:h="31000" w:hRule="exact""#] {
        // Word moves a frame up to where it fits its page.
        cases.push(("a frame", in_a_frame(height, 33), in_a_frame(height, 36)));
    }
    for (top, before) in [(0, 34), (3000, 24), (5000, 17)] {
        cases.push(("a box", in_a_box(top, before), in_a_box(top, before + 2)));
    }
    for (name, on, off) in cases {
        let read = |body: String| {
            let got = doc(body + page).read().expect("read");
            let holds_it = got.parts.iter().any(|(_, text, _)| text.contains("CANARY"));
            (holds_it, got.left_out)
        };
        assert_eq!(read(on), (true, vec![]), "{name}, above the end");
        let hidden = vec![(HiddenText, 1)];
        assert_eq!(read(off), (false, hidden), "{name}, below the end");
    }
}

#[test]
fn q30_letters_raised_or_lowered_off_their_page_are_left_out() {
    let exact = r#"<w:spacing w:line="240" w:lineRule="exact"/>"#;
    let moved = |says: &str, by: i32| {
        para(
            says,
            &run(&format!(r#"<w:position w:val="{by}"/>"#), "T0001"),
        )
    };
    let after = |lines: usize| plain("line").repeat(lines);
    let page = |high: u32| {
        format!(
            r#"<w:sectPr><w:pgSz w:w="12240" w:h="{high}"/><w:pgMar w:top="1440" w:bottom="1440" w:left="1440" w:right="1440"/></w:sectPr>"#
        )
    };
    let turn = run_of(r#"<w:br w:type="page"/>"#);
    let on_a_new_page = format!("<w:pageBreakBefore/>{exact}");
    let mut cases = Vec::new();
    // Each: whether it is seen, what stands before it, what it says, how far it is raised in half
    // points, and how high the page is.
    for (is_seen, before, says, by, high) in [
        (true, String::new(), exact, 130, 15_840),
        (false, String::new(), exact, 170, 15_840),
        (false, String::new(), exact, 200, 15_840),
        (true, String::new(), "", 3_100, 15_840),
        (true, after(6), exact, 200, 15_840),
        (false, after(3) + &para("", &turn), exact, 170, 15_840),
        (true, after(3) + &para("", &turn), exact, 130, 15_840),
        (false, after(3), &on_a_new_page, 170, 15_840),
        // However long the text before it is, no page has more above it than its height.
        (false, after(200), exact, 1_600, 15_840),
        (true, String::new(), exact, -300, 6_000),
        (true, String::new(), "", -300, 6_000),
        (false, String::new(), exact, -500, 6_000),
        (false, String::new(), "", -500, 6_000),
        (true, String::new(), "", 500, 6_000),
        (false, String::new(), exact, 300, 6_000),
        // No page is taken to be so high that letters lowered by eleven inches are still on it.
        (true, String::new(), "", -1_580, 31_680),
        (false, String::new(), "", -1_584, 31_680),
        // Late on a page Delego does not know whether the text still stands on it or on the next.
        (false, after(13), "", -200, 6_000),
        (true, after(16), "", -200, 6_000),
    ] {
        let name = format!("{says} by {by} on {high}");
        cases.push((is_seen, name, before + &moved(says, by) + &page(high)));
    }
    assert_shown(&cases);
}

/// A place that is no number says nothing of where a shape stands.
#[test]
fn q30_a_shape_at_no_place_is_damaged() {
    let at = |place: &str| {
        let shape = shape(100, 100, "", &text_box("text"));
        let place = format!("<wp:posOffset>{place}</wp:posOffset>");
        doc(para(
            "",
            &shape.replace("<wp:posOffset>63500</wp:posOffset>", &place),
        ))
    };
    assert_reads(&at("63500"), &["text"], &[]);
    for place in ["", "far", "NaN", "inf"] {
        assert_refused(&at(place), Why::Damaged);
    }
}

/// Columns a row leaves empty before its first cell are as wide as the table says.
#[test]
fn q30_a_cell_after_columns_left_empty_stands_after_them() {
    let after = |wide: u32| {
        let grid = format!(
            r#"<w:tblGrid>{}</w:tblGrid>"#,
            format!(r#"<w:gridCol w:w="{wide}"/>"#).repeat(3)
        );
        let before = r#"<w:gridBefore w:val="2"/>"#;
        let rows = [row(
            before,
            &[cell(r#"<w:tcW w:w="900" w:type="dxa"/>"#, "text")],
        )];
        let table = table(r#"<w:tblLayout w:type="fixed"/>"#, &rows);
        doc(table.replace("</w:tblPr>", &format!("</w:tblPr>{grid}")) + PAGE)
    };
    assert_reads(&after(900), &["\t\ttext"], &[]);
    assert_reads(&after(6_000), &[], &[(HiddenText, 1)]);
}

/// The lines of an older box turn as those of the newer form do.
#[test]
fn q30_text_of_an_old_box_whose_lines_turn_is_left_out_off_the_page() {
    let old = |turns: &str, across: i64, down: i64| {
        let (across, down) = (across / 20, down / 20);
        let relative = "mso-position-horizontal-relative:page;mso-position-vertical-relative:page";
        let holds = ten("", "");
        let shape = format!(
            r#"<w:pict><v:rect style="position:absolute;margin-left:{across}pt;margin-top:{down}pt;width:100pt;height:100pt;{relative}"><v:textbox inset="0,0,0,0" style="{turns}"><w:txbxContent>{holds}</w:txbxContent></v:textbox></v:rect></w:pict>"#
        );
        para("", &run_of(&shape)) + PAGE
    };
    let down_the_page = "layout-flow:vertical";
    let up_the_page = "layout-flow:vertical;mso-layout-flow-alt:bottom-to-top";
    // Another word there turns them no other way.
    let odd = "layout-flow:vertical;mso-layout-flow-alt:odd";
    let cases = [
        (true, down_the_page, -1000, 3000),
        (true, odd, -1000, 3000),
        (false, down_the_page, 10_800, 3000),
        (false, odd, 10_800, 3000),
        (false, down_the_page, 3000, -700),
        (false, up_the_page, -500, 3000),
        (true, up_the_page, 11_200, 3000),
        (true, up_the_page, 3000, -1000),
        (false, up_the_page, 3000, 15_800),
    ]
    .map(|(is_shown, turns, across, down)| {
        let what = format!("{turns} at {across}, {down}");
        (is_shown, what, old(turns, across, down))
    });
    assert_shown(&cases);
}

/// The older form of a shape says its place in words of the web, and the same rules hold.
#[test]
fn q30_text_of_an_old_shape_partly_off_the_page_is_left_out() {
    let cases = [
        (true, "position:absolute"),
        (false, "position:absolute;margin-left:-120pt"),
        (true, "position:absolute;margin-left:-60pt"),
        (
            true,
            "position:absolute;margin-left:-120pt;mso-position-horizontal:center",
        ),
        (
            false,
            "position:absolute;margin-left:-120pt;mso-position-horizontal:absolute",
        ),
        (
            false,
            "position:absolute;margin-left:-60pt;mso-position-horizontal-relative:page",
        ),
        (
            false,
            "position:absolute;margin-left:-120pt;mso-position-horizontal-relative:margin",
        ),
        (
            true,
            "position:absolute;margin-left:-60pt;mso-position-horizontal-relative:right-margin-area",
        ),
        (false, "position:absolute;left:-120pt"),
        (false, "position:relative;margin-left:-120pt"),
        // It stands in the line, whatever else is said of its place.
        (true, "margin-left:-120pt"),
        (
            false,
            "position:absolute;margin-top:-20pt;mso-position-vertical-relative:page",
        ),
        (
            true,
            "position:absolute;margin-top:-20pt;mso-position-vertical:top;mso-position-vertical-relative:page",
        ),
        (true, "position:absolute;margin-top:-100pt"),
        (
            false,
            "position:absolute;margin-top:-120pt;mso-position-vertical-relative:margin",
        ),
    ];
    let cases = cases.map(|(is_shown, style)| {
        let text = ten("", "");
        let shape = format!(
            r#"<v:rect style="{style};width:100pt;height:30pt"><v:textbox inset="0,0,0,0"><w:txbxContent>{text}</w:txbxContent></v:textbox></v:rect>"#
        );
        let body = para("", &format!("<w:r><w:pict>{shape}</w:pict></w:r>")) + PAGE;
        (is_shown, style.to_string(), body)
    });
    assert_shown(&cases);
}

/// The words and the units an old shape's place may have, in any letter case, and shares of the
/// page or of a margin, which both forms have. Each case is what Word 16 shows of it.
#[test]
fn q30_a_box_stands_where_its_words_units_and_shares_say() {
    let mut cases: Vec<Case> = Vec::new();
    for (is_shown, more) in [
        (true, ""),
        (false, "Visibility:Hidden"),
        (false, "visibility:hidden !important"),
        (true, "visibility:inherit"),
        (true, "display:none"),
        (false, "MARGIN-LEFT:-20000pt"),
        (false, "left:20000PT"),
        // Of two, the last.
        (false, "margin-left:-20000pt;margin-left:20000pt"),
        (true, "margin-left:-20000pt;margin-left:20pt"),
        // A number alone and one with a unit nobody knows are of points of a screen.
        (false, "margin-left:-500em"),
        (false, "margin-left:-200%"),
        (true, "margin-left:-50%"),
        (false, "margin-left:-20000foo"),
        (true, "margin-left:600"),
        (false, "margin-left:900"),
        (false, "margin-left:-6e2pt"),
        (true, "margin-left: 20 pt"),
        (false, "width:0;height:0"),
        (true, "mso-width-percent:0;mso-height-percent:-1"),
        (false, "mso-height-percent:1"),
        (false, "mso-height-relative:page;mso-height-percent:5"),
        (true, "width:0;mso-width-percent:500"),
        (false, "mso-left-percent:9999"),
        (false, "mso-top-percent:9999"),
        (true, "margin-left:-20000pt;mso-left-percent:0"),
        (false, "margin-left:-20000pt;mso-left-percent:-10001"),
        (true, "mso-left-percent:-10001"),
        (
            true,
            "mso-position-horizontal-relative:page;mso-left-percent:500",
        ),
        (
            false,
            "mso-position-horizontal-relative:page;mso-left-percent:1100",
        ),
        (
            true,
            "mso-position-horizontal-relative:margin;mso-left-percent:1100",
        ),
        (
            true,
            "mso-position-horizontal-relative:right-margin-area;mso-left-percent:500",
        ),
        (
            false,
            "mso-position-horizontal-relative:right-margin-area;margin-left:100pt",
        ),
        (
            true,
            "mso-position-horizontal-relative:right-margin-area;margin-left:-210pt",
        ),
        (
            false,
            "mso-position-horizontal-relative:outer-margin-area;margin-left:100pt",
        ),
        (
            false,
            "mso-position-horizontal-relative:left-margin-area;margin-left:-210pt",
        ),
        (
            true,
            "mso-position-horizontal-relative:inner-margin-area;margin-left:100pt",
        ),
        (
            true,
            "mso-position-vertical-relative:top-margin-area;margin-top:100pt",
        ),
        (
            false,
            "mso-position-vertical-relative:top-margin-area;margin-top:-60pt",
        ),
        (
            false,
            "mso-position-vertical-relative:bottom-margin-area;margin-top:100pt",
        ),
        (
            true,
            "mso-position-vertical-relative:bottom-margin-area;margin-top:-60pt",
        ),
        (
            false,
            "mso-position-vertical-relative:outer-margin-area;margin-top:100pt",
        ),
        (
            false,
            "mso-position-vertical-relative:inner-margin-area;margin-top:-60pt",
        ),
    ] {
        let style = format!(
            "position:absolute;margin-left:20pt;margin-top:20pt;width:200pt;height:50pt;{more}"
        );
        let holds = ten("", "");
        let run = format!(
            r#"<w:r><w:pict><v:rect style="{style}"><v:textbox><w:txbxContent>{holds}</w:txbxContent></v:textbox></v:rect></w:pict></w:r>"#
        );
        cases.push((is_shown, more.to_string(), para("", &run) + PAGE));
    }
    let share = |name: &str, from: &str, holds: &str| {
        format!(r#"<wp:{name} relativeFrom="{from}">{holds}</wp:{name}>"#)
    };
    let new = |at: &str, size: &str| {
        let drawing = a_box(&format!("<wp:anchor>{at}"), &ten("", ""));
        para(
            "",
            &format!("<w:r>{drawing}{size}</wp:anchor></w:drawing></w:r>"),
        ) + PAGE
    };
    let at =
        |across: &str, down: &str| share("positionH", across, "") + &share("positionV", down, "");
    for (is_shown, from, parts) in [
        (true, "page", 50_000),
        (false, "page", 99_000),
        (true, "margin", 99_000),
        (false, "margin", 200_000),
        (true, "rightMargin", 0),
        (false, "rightMargin", 99_000),
        (true, "leftMargin", 200_000),
    ] {
        let across = share(
            "positionH",
            from,
            &format!("<wp14:pctPosHOffset>{parts}</wp14:pctPosHOffset>"),
        );
        cases.push((is_shown, format!("{from} {parts}"), new(&across, "")));
    }
    for (is_shown, from, down) in [
        (false, "bottomMargin", 2_000),
        (true, "bottomMargin", -1_100),
        (true, "insideMargin", 2_000),
        (false, "insideMargin", -1_100),
        (false, "outsideMargin", 2_000),
        (false, "topMargin", -1_100),
    ] {
        let down_there = share(
            "positionV",
            from,
            &format!("<wp:posOffset>{}</wp:posOffset>", down * 635),
        );
        let across = share("positionH", "page", "<wp:posOffset>1000000</wp:posOffset>");
        cases.push((
            is_shown,
            format!("{from} {down}"),
            new(&(across + &down_there), ""),
        ));
    }
    for (is_shown, parts) in [(true, 0), (false, 500), (true, 3_000)] {
        let size = format!(
            r#"<wp14:sizeRelV relativeFrom="page"><wp14:pctHeight>{parts}</wp14:pctHeight></wp14:sizeRelV>"#
        );
        cases.push((
            is_shown,
            format!("high {parts}"),
            new(&at("page", "page"), &size),
        ));
    }
    for (is_shown, parts) in [(true, 0), (false, 300), (true, 1_000)] {
        let size = format!(
            r#"<wp14:sizeRelH relativeFrom="page"><wp14:pctWidth>{parts}</wp14:pctWidth></wp14:sizeRelH>"#
        );
        cases.push((
            is_shown,
            format!("wide {parts}"),
            new(&at("page", "page"), &size),
        ));
    }
    assert_shown(&cases);
}

/// Where lines go from right to left, `left` is the side they begin at. This page has more room at
/// its left than at its right, so that one side is not taken for the other.
#[test]
fn q30_a_paragraph_from_right_to_left_is_pushed_off_the_other_side() {
    let page = PAGE
        .replace(r#"w:left="1440""#, r#"w:left="5000""#)
        .replace(r#"w:right="1440""#, r#"w:right="1000""#);
    let mut cases: Vec<Case> = Vec::new();
    for (is_shown, goes_left, side, place) in [
        (true, false, "left", ""),
        (true, false, "right", ""),
        (false, false, "right", "right"),
        (false, true, "left", ""),
        (false, true, "left", "left"),
        (true, true, "left", "right"),
        (true, true, "right", ""),
        (true, true, "right", "right"),
        (true, true, "left", "center"),
    ] {
        let goes = if goes_left { "<w:bidi/>" } else { "" };
        let place = match place {
            "" => String::new(),
            place => format!(r#"<w:jc w:val="{place}"/>"#),
        };
        let says = format!(r#"{goes}<w:ind w:{side}="-3000"/>{place}"#);
        cases.push((is_shown, says.clone(), ten(&says, "") + &page));
    }
    assert_shown(&cases);
}

/// Word moves a frame back that stands off the page to the left, above it or below it.
#[test]
fn q30_a_frame_off_the_page_to_the_right_is_left_out() {
    let mut cases: Vec<Case> = Vec::new();
    for (is_shown, says) in [
        (true, r#"w:hAnchor="page" w:x="-5000""#),
        (true, r#"w:hAnchor="page" w:x="11300""#),
        (false, r#"w:hAnchor="page" w:x="12000""#),
        (true, r#"w:hAnchor="margin" w:x="-5000""#),
        (true, r#"w:hAnchor="margin" w:x="10000""#),
        (false, r#"w:hAnchor="margin" w:x="11500""#),
        (false, r#"w:x="11500""#),
        (true, r#"w:hAnchor="page" w:xAlign="center""#),
        // Word goes by the number.
        (false, r#"w:hAnchor="page" w:x="12000" w:xAlign="center""#),
        (true, r#"w:vAnchor="page" w:y="-5000""#),
        (true, r#"w:vAnchor="page" w:y="30000""#),
    ] {
        let frame = format!(r#"<w:framePr w:w="2000" {says}/>"#);
        cases.push((is_shown, says.to_string(), ten(&frame, "") + PAGE));
    }
    assert_shown(&cases);
}

#[test]
fn q29_what_a_person_sees_and_delego_does_not_read_is_counted() {
    let equation = "<m:oMath><m:f><m:num><m:r><m:t>1</m:t></m:r></m:num><m:den><m:r><m:t>2</m:t></m:r></m:den></m:f></m:oMath>";
    // Pictures: 1, then 2, then 1 in each other line up to the older kind's, whose rule is none.
    let mut doc = doc([
        para("", &(run("", "one") + &shape(0, 0, "", PIC))),
        para("", &(run("", "two") + &shape(0, 0, "", &format!("<wpg:wgp>{PIC}{PIC}{}</wpg:wgp>", text_box("beside"))))),
        para("", &shape(0, 0, "", "<wps:wsp/>")),
        para("", &shape(0, 0, "", r#"<c:chart r:id="c"/>"#)),
        para("", &shape(0, 0, "", r#"<dgm:relIds r:dm="d"/>"#)),
        para("", &shape(0, 0, "", r#"<c:model3d r:id="c"/>"#)),
        para("", &(run("", "half: ") + equation)),
        format!("<m:oMathPara>{equation}{equation}</m:oMathPara>"),
        para("", &format!("<m:oMathPara>{equation}{equation}</m:oMathPara>")),
        para("", r#"<w:r><w:pict><v:shape><v:textpath string="DRAFT"/></v:shape></w:pict></w:r><w:r><w:pict><v:rect o:hr="t"/></w:pict></w:r>"#),
        para("", r#"<w:r><w:object><v:shape><v:imagedata r:id="p"/></v:shape><o:OLEObject r:id="o"/></w:object></w:r>"#),
        r#"<w:altChunk r:id="h"/>"#.into(),
    ].concat())
    .part("comments.xml", "comments", format!("<w:comment w:id=\"0\">{}</w:comment><w:comment w:id=\"1\"/>", plain("CANARY")));
    doc.links = ["oleObject", "aFChunk"]
        .map(|kind| {
            format!(r#"<Relationship Id="{kind}" Type="{REL}/{kind}" Target="inside/{kind}"/>"#)
        })
        .concat();
    assert_reads(
        &doc,
        &["one", "two", "beside", "half: "],
        &[(Comment, 2), (EmbeddedFile, 2), (Picture, 12)],
    );
}

/// A part may have two forms of the same thing, one for a program that knows more. They may stand
/// anywhere, also around what says how letters look.
#[test]
fn q30_of_two_forms_the_one_word_shows_is_read() {
    let two = |needs: &str, choice: &str, fallback: &str| {
        format!(
            r#"<mc:AlternateContent><mc:Choice {needs}>{choice}</mc:Choice><mc:Fallback>{fallback}</mc:Fallback></mc:AlternateContent>"#
        )
    };
    let known = r#"Requires="wps w14""#;
    let body = [
        two(r#"Requires="w14""#, &plain("new"), &plain("CANARY-1")),
        two(r#"Requires="odd""#, &plain("CANARY-2"), &plain("known")),
        two(
            r#"Requires="wps odd""#,
            &plain("CANARY-3"),
            &plain("earlier"),
        ),
        para("", &two(known, &run("", "in a line"), &run("", "CANARY-4"))),
        r#"<mc:AlternateContent><mc:Choice Requires="odd"/><mc:Choice Requires="wps">"#.to_string()
            + &plain("second")
            + "</mc:Choice><mc:Choice Requires=\"wps\">"
            + &plain("CANARY-5")
            + "</mc:Choice></mc:AlternateContent>",
        para(
            &two(known, r#"<w:ind w:left="20000"/>"#, ""),
            &run("", "CANARY-6"),
        ),
        para("", &run(&two(known, "<w:vanish/>", ""), "CANARY-7")),
        para(r#"<w:pStyle w:val="Hidden"/>"#, &run("", "CANARY-8")),
        two(known, &two(known, &plain("inside"), &plain("CANARY-9")), ""),
        table(
            "",
            &[two(
                known,
                &row("", &[two(known, &cell("", "a cell"), "")]),
                "",
            )],
        ),
    ]
    .concat();
    let hidden = style("paragraph", "Hidden", "<w:rPr><w:vanish/></w:rPr>");
    let shown = style("paragraph", "Hidden", "");
    assert_reads(
        &doc(body).styles(&two(known, &hidden, &shown)),
        &[
            "new",
            "known",
            "earlier",
            "in a line",
            "second",
            "inside",
            "a cell",
        ],
        &[(HiddenText, 3)],
    );
    for (needs, why) in [
        (r#"Requires="none""#, Why::Damaged),
        ("", Why::Damaged),
        // It looks like one of Word's, and this Word was not asked about it.
        (r#"Requires="late""#, Why::UnreadableText),
    ] {
        assert_refused(&doc(two(needs, "", "")), why);
    }
    // What nothing is read of has forms of its own, for things that are not read either.
    let later = two(r#"Requires="late""#, "", "");
    let body = para(
        "",
        &format!("<w:r><w:rPr><w:rPrChange>{later}</w:rPrChange></w:rPr><w:t>seen</w:t></w:r>"),
    );
    assert_reads(&doc(body), &["seen"], &[]);
}

// ------------------------------------------------------------------------- notes, headers, footers

fn note(id: i32, more: &str, text: &str) -> String {
    format!(r#"<w:footnote w:id="{id}" {more}>{text}</w:footnote>"#)
}

#[test]
fn q29_notes_stand_in_the_order_the_text_names_them() {
    let call = |kind: &str, id: u32, properties: &str| {
        format!(r#"<w:r><w:rPr>{properties}</w:rPr><w:{kind}Reference w:id="{id}"/></w:r>"#)
    };
    let body = [
        para("", &(run("", "one") + &call("footnote", 7, ""))),
        para(
            "",
            &(run("", "two")
                + &call("endnote", 1, "")
                + &call("footnote", 3, "<w:vanish/>")
                + &call("footnote", 7, "")),
        ),
        format!("<w:p><w:del>{}</w:del></w:p>", call("footnote", 4, "")),
    ]
    .concat();
    let mark = "<w:r><w:footnoteRef/></w:r>";
    let notes = [
        note(
            -1,
            r#"w:type="separator""#,
            "<w:p><w:r><w:separator/></w:r></w:p>",
        ),
        note(
            3,
            "",
            &(para("", &(mark.to_string() + &run("", " second"))) + &plain("its end")),
        ),
        note(4, "", &plain("CANARY-4")),
        note(7, "", &plain("first")),
        note(8, "", &plain("CANARY-8")),
        note(9, "", "<w:p/>"),
    ]
    .concat();
    let ends = note(1, "", &plain("at the end")).replace("footnote", "endnote");
    let with = |notes: &str| {
        doc(&*body).part("footnotes.xml", "footnotes", notes).part(
            "endnotes.xml",
            "endnotes",
            &*ends,
        )
    };
    let got = with(&notes).read().expect("read");
    let parts: Vec<_> = got
        .parts
        .iter()
        .map(|part| (part.0, part.1.as_str()))
        .collect();
    assert_eq!(
        parts,
        [
            (Place::Paragraph(1, None), "one"),
            (Place::Paragraph(2, None), "two"),
            (Place::Footnote(1), "first"),
            (Place::Footnote(2), "second\nits end"),
            (Place::Footnote(3), "at the end"),
        ]
    );
    assert_eq!(got.left_out, [(HiddenText, 2)]);
    // Word calls a file damaged when a note it names is not there.
    assert_refused(&with(&note(3, "", &plain("second"))), Why::Damaged);
    assert_refused(
        &with(&notes.replace(r#"w:id="8""#, r#"w:id="7""#)),
        Why::Damaged,
    );
}

/// How many pages a text begins rests on how far down its lines go. Where they stand upright on
/// the paper they go across it.
#[test]
fn q29_a_second_page_shows_its_header() {
    let read = |says: &str, lines: usize| {
        let text = para(&line(240, "exact"), &run(r#"<w:sz w:val="20"/>"#, "x")).repeat(lines);
        let page = format!(
            r#"<w:sectPr><w:headerReference w:type="default" r:id="h1"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/><w:titlePg/>{says}</w:sectPr>"#
        );
        let file = doc(text + &page).part("h1.xml", "header", plain("CANARY"));
        let got = file.read().expect("read");
        got.parts.iter().any(|(_, text, _)| text.contains("CANARY"))
    };
    // 58 lines fit an upright page and 37 one that is turned.
    for (says, fits) in [("", 58), (r#"<w:textDirection w:val="tbRl"/>"#, 37)] {
        assert!(!read(says, fits - 2), "{says}: on one page");
        assert!(read(says, fits + 2), "{says}: on two");
    }
}

#[test]
fn q29_only_headers_and_footers_that_are_shown_are_read_each_once() {
    let names = |list: &str| -> String {
        list.split(' ')
            .map(|name| {
                let (kind, part) = name.split_once(':').expect("a kind and a part");
                let place = if part.starts_with('h') {
                    "header"
                } else {
                    "footer"
                };
                format!(r#"<w:{place}Reference w:type="{kind}" r:id="{part}"/>"#)
            })
            .collect()
    };
    let sections = [
        para(
            &format!(
                "<w:sectPr>{}</w:sectPr>",
                names("default:h1 first:h2 even:h3 default:f1")
            ),
            &run("", "one"),
        ),
        para(
            &format!(
                "<w:sectPr>{}<w:titlePg/></w:sectPr>",
                names("first:h4 default:h5")
            ),
            &run("", "two"),
        ),
        plain("three") + "<w:sectPr/>",
    ]
    .concat();
    let with = |settings: &str| {
        doc(&*sections)
            .part("h1.xml", "header", plain("Halvren") + &plain("Dock 4"))
            .part("h2.xml", "header", plain("CANARY-FIRST"))
            .part("h3.xml", "header", plain("even"))
            .part("h4.xml", "header", plain("first page"))
            // The same words as another's.
            .part("h5.xml", "header", plain("Halvren") + &plain("Dock 4"))
            .part("h6.xml", "header", plain("CANARY-UNUSED"))
            .part("h7.xml", "header", "<w:p/>")
            .part(
                "f1.xml",
                "footer",
                table("", &[row("", &[cell("", "Page"), cell("", "1")])]),
            )
            .part("settings.xml", "settings", settings)
    };
    let read = |settings: &str| {
        let got = with(settings).read().expect("read");
        let parts: Vec<_> = got.parts[3..]
            .iter()
            .map(|part| (part.0, part.1.clone()))
            .collect();
        (parts, got.left_out)
    };
    let said = |place, text: &str| (place, text.to_string());
    let (parts, left_out) = read("");
    assert_eq!(
        parts,
        [
            said(Place::Header(1), "Halvren\nDock 4"),
            said(Place::Header(2), "first page"),
            said(Place::Footer(1), "Page\t1"),
        ]
    );
    // Among them the second section's, whose one page is its first.
    assert_eq!(left_out, [(HiddenText, 3)]);
    let (parts, left_out) = read("<w:evenAndOddHeaders/>");
    assert_eq!(
        parts,
        [
            said(Place::Header(1), "Halvren\nDock 4"),
            said(Place::Header(2), "first page"),
            // The first section has page 1 alone. An even page can only be one of the last's.
            said(Place::Header(3), "even"),
            said(Place::Footer(1), "Page\t1"),
        ]
    );
    assert_eq!(left_out, [(HiddenText, 2)]);
    // A header that names a part the file does not have.
    let gone = doc("<w:sectPr><w:headerReference w:type=\"default\" r:id=\"h1\"/></w:sectPr>");
    assert_refused(&gone, Why::Damaged);
}

/// A section says at its end how large its pages are. One Word does not see is not counted, or
/// the paper of each after it would be taken for another's.
#[test]
fn q30_only_the_sections_word_sees_are_counted() {
    let ends = |wide: u32| {
        format!(
            r#"<w:sectPr><w:pgSz w:w="{wide}" w:h="16838"/><w:pgMar w:left="1440" w:right="1440"/></w:sectPr>"#
        )
    };
    let far = |text: &str| para(r#"<w:ind w:left="13000"/>"#, &run("", text));
    let not_seen = [
        // In an element Word does not know, in the form it does not show, and after the letters.
        format!("<odd:x>{}</odd:x>", para(&ends(11906), "")),
        format!(
            r#"<mc:AlternateContent><mc:Choice Requires="wps"/><mc:Fallback>{}</mc:Fallback></mc:AlternateContent>"#,
            para(&ends(11906), "")
        ),
        format!(
            "<w:p>{}<w:pPr>{}</w:pPr></w:p>",
            run("", "late"),
            ends(11906)
        ),
    ];
    for hidden in not_seen {
        let body = far("CANARY") + &hidden + &para(&ends(11906), "") + &far("wide") + &ends(20_000);
        let got = doc(body).read().expect("read");
        let texts: Vec<_> = got.parts.iter().map(|part| part.1.as_str()).collect();
        assert!(
            !texts.contains(&"CANARY") && texts.contains(&"wide"),
            "{hidden}: {texts:?}"
        );
    }
    // Two sections in one element, each with its own paper.
    let both = para(&ends(11906), "") + &far("wide") + &para(&ends(20_000), "") + &far("CANARY");
    let body = format!(
        "<w:sdt><w:sdtContent>{both}</w:sdtContent></w:sdt>{}",
        ends(11906)
    );
    assert_reads(&doc(body), &["wide"], &[(HiddenText, 1)]);
    // Word opens no file with a section that ends in a cell.
    let cell = format!("<w:tc>{}</w:tc>", para(&ends(11906), &run("", "x")));
    assert_refused(&doc(table("", &[row("", &[cell])])), Why::Damaged);
}

/// Each case is what Word 16 shows of it. A page is full by Delego's measure, not by Word's.
#[test]
fn q30_a_header_no_page_shows_is_left_out() {
    let names = |kind: &str| format!(r#"<w:headerReference w:type="{kind}" r:id="h"/>"#);
    let next = r#"<w:p><w:r><w:br w:type="page"/><w:t>next</w:t></w:r></w:p>"#;
    let first = |more: &str| para(&format!("<w:sectPr>{more}</w:sectPr>"), &run("", "one"));
    let title = "<w:titlePg/>";
    let goes_on = r#"<w:type w:val="continuous"/>"#;
    let wide = r#"<w:pgSz w:w="15840" w:h="12240"/>"#;
    let two = |n: usize| first("") + &plain("two") + &next.repeat(n);
    let long = |lines: usize| plain("line").repeat(lines);
    let starts = |n: u32| format!(r#"<w:pgNumType w:start="{n}"/>"#);
    let alone = "<w:evenAndOddHeaders/>";
    let cases: Vec<(&str, String, String, &str, bool)> = vec![
        ("one page", plain("x"), names("default"), "", true),
        (
            "a title page alone",
            plain("x"),
            names("default") + title,
            "",
            false,
        ),
        (
            "a title page's own",
            plain("x"),
            names("first") + title,
            "",
            true,
        ),
        (
            "a page after the title",
            plain("x") + next,
            names("default") + title,
            "",
            true,
        ),
        (
            "a page that is full",
            long(80),
            names("default") + title,
            "",
            true,
        ),
        (
            "a page that is not",
            long(20),
            names("default") + title,
            "",
            false,
        ),
        (
            "a break before it",
            plain("x") + &para("<w:pageBreakBefore/>", &run("", "y")),
            names("default") + title,
            "",
            true,
        ),
        (
            "one its style says",
            plain("x") + &para(r#"<w:pStyle w:val="B"/>"#, &run("", "y")),
            names("default") + title,
            "",
            true,
        ),
        (
            "a break of columns",
            plain("x") + &next.replace("page", "column"),
            names("default") + title,
            "",
            true,
        ),
        (
            "a break and nothing after it",
            plain("x") + r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#,
            names("default") + title,
            "",
            false,
        ),
        (
            "and an empty one after it",
            plain("x") + r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p><w:p/>"#,
            names("default") + title,
            "",
            true,
        ),
        (
            "a hidden break",
            plain("x")
                + r#"<w:p><w:r><w:rPr><w:vanish/></w:rPr><w:br w:type="page"/></w:r><w:r><w:t>y</w:t></w:r></w:p>"#,
            names("default") + title,
            "",
            false,
        ),
        (
            "a break in a cell",
            table("", &[row("", &[format!("<w:tc>{next}</w:tc>")])]),
            names("default") + title,
            "",
            false,
        ),
        (
            "where a page ended last time",
            plain("x") + "<w:p><w:r><w:lastRenderedPageBreak/><w:t>y</w:t></w:r></w:p>",
            names("default") + title,
            "",
            false,
        ),
        (
            "goes on, on the page before",
            two(0),
            names("default") + goes_on,
            "",
            false,
        ),
        (
            "goes on to the next",
            two(1),
            names("default") + goes_on,
            "",
            true,
        ),
        (
            "goes on after a title",
            two(2),
            names("first") + goes_on + title,
            "",
            false,
        ),
        (
            "goes on after a title, the others",
            two(1),
            names("default") + goes_on + title,
            "",
            true,
        ),
        (
            "goes on, on another paper",
            two(0),
            names("default") + goes_on + wide,
            "",
            true,
        ),
        ("begins a page", two(0), names("default"), "", true),
        (
            "even pages that are not other",
            two(3),
            names("even"),
            "",
            false,
        ),
        (
            "one page, which is odd",
            plain("x"),
            names("even"),
            alone,
            false,
        ),
        (
            "one page, which is even",
            plain("x"),
            names("even") + &starts(2),
            alone,
            true,
        ),
        (
            "no odd page",
            plain("x"),
            names("default") + &starts(2),
            alone,
            false,
        ),
        (
            "a title and an even one",
            plain("x") + next,
            names("default") + title,
            alone,
            false,
        ),
        (
            "a title, an even and an odd one",
            plain("x") + next + next,
            names("default") + title,
            alone,
            true,
        ),
        (
            "a section that begins odd",
            two(0),
            names("even") + r#"<w:type w:val="oddPage"/>"#,
            alone,
            false,
        ),
        (
            "a section that begins even",
            two(0),
            names("even") + r#"<w:type w:val="evenPage"/>"#,
            alone,
            true,
        ),
    ];
    for (about, body, section, settings, is_shown) in cases {
        let got = doc(body + "<w:sectPr>" + &section + "</w:sectPr>")
            .styles(&style(
                "paragraph",
                "B",
                "<w:pPr><w:pageBreakBefore/></w:pPr>",
            ))
            .part("h.xml", "header", plain("TOP"))
            .part("settings.xml", "settings", settings)
            .read()
            .expect(about);
        let is_read = got.parts.iter().any(|part| part.1 == "TOP");
        assert_eq!(is_read, is_shown, "{about}");
        let hidden = if is_shown {
            vec![]
        } else {
            vec![(HiddenText, 1)]
        };
        assert_eq!(got.left_out, hidden, "{about}");
    }
}

/// A header grows down the page and a footer up it, and neither goes on to the next.
#[test]
fn q30_what_does_not_fit_a_header_or_a_footer_is_left_out() {
    let pushed =
        |by: u32, text: &str| para(&format!(r#"<w:spacing w:before="{by}"/>"#), &run("", text));
    let size = r#"<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:bottom="1440" w:header="708" w:footer="708"/>"#;
    for (kind, by, is_shown) in [
        ("header", 12_000, true),
        ("header", 13_600, true),
        ("header", 15_000, false),
        ("footer", 12_000, true),
        ("footer", 14_000, false),
    ] {
        let section = format!(r#"<w:sectPr>{size}<w:{kind}Reference r:id="e"/></w:sectPr>"#);
        let got = doc(plain("x") + &section)
            .part("e.xml", kind, plain("near") + &pushed(by, "LOW"))
            .read()
            .expect("read");
        let edge = got.parts[1].1.as_str();
        assert_eq!(
            edge,
            if is_shown { "near\nLOW" } else { "near" },
            "{kind} {by}"
        );
    }
    // Each is on the paper of the section that shows it, and a note on that of the one it is in.
    let far = para(r#"<w:ind w:left="13000"/>"#, &run("", "wide"));
    let wide = r#"<w:pgSz w:w="20000" w:h="16838"/>"#;
    let call = r#"<w:r><w:footnoteReference w:id="1"/></w:r>"#;
    for (first, last, is_shown) in [(wide, size, true), (size, wide, false)] {
        let ends = format!(r#"<w:sectPr>{first}<w:headerReference r:id="h"/></w:sectPr>"#);
        let body = para(&ends, &(run("", "x") + call)) + &format!("<w:sectPr>{last}</w:sectPr>");
        let got = doc(body)
            .part("h.xml", "header", &*far)
            .part("footnotes.xml", "footnotes", note(1, "", &far))
            .read()
            .expect("read");
        assert_eq!(got.parts.len(), if is_shown { 3 } else { 1 });
    }
}

// ------------------------------------------------------------------------- limits

#[test]
fn q30_a_document_above_a_limit_ends_before_it_fills_memory() {
    let words = "belt ".repeat(1_000);
    // 10 MB in one paragraph and in one cell.
    let long = para("", &run("", &words).repeat(2_000));
    let cell = format!("<w:tc>{}</w:tc>", plain(&words).repeat(2_000));
    let long_cell = table("", &[row("", &[cell])]);
    let many = "<w:p><w:r><w:t>x</w:t></w:r></w:p>".repeat(200_001);
    std::thread::scope(|scope| {
        for body in [long, long_cell, many] {
            scope.spawn(move || assert_refused(&doc(body), Why::TooLarge));
        }
        // Hidden text takes no room.
        let hidden = para("", &run("<w:vanish/>", &words)).repeat(2_000) + &plain("seen");
        assert_reads(&doc(hidden), &["seen"], &[(HiddenText, 2_000)]);
    });
}

/// Of a table, a row and a box Word looks at what comes last first, and so does the reader. Where
/// they stand in one another, what is in the last would be read again for each.
/// How deep the elements of this XML stand in one another.
fn depth(xml: &str) -> usize {
    let (mut deep, mut deepest) = (0usize, 0);
    for tag in xml.split('<').skip(1) {
        let tag = tag.split('>').next().unwrap_or_default();
        if tag.starts_with('/') {
            deep -= 1;
        } else {
            deepest = deepest.max(deep + 1);
            deep += usize::from(!tag.ends_with('/'));
        }
    }
    deepest
}

/// Elements may stand in one another as deep as the limit, whatever they are, and no deeper.
#[test]
fn q30_every_element_may_stand_as_deep_as_the_limit() {
    let in_a_paragraph =
        |open: &str, close: &str| (format!("<w:p>{open}"), format!("{close}</w:p>"));
    let text = "<w:r><w:t>text</w:t></w:r>";
    let paragraph = format!("<w:p>{text}</w:p>");
    let shape = "<w:r><w:drawing><wp:anchor><a:graphic><a:graphicData>";
    let shape_ends = "</a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>";
    let (letters, letters_end) = in_a_paragraph("", "");
    let (drawn, drawn_end) = in_a_paragraph(shape, shape_ends);
    let one = "<w:p/>";
    let boxed = format!("<w:p>{shape}<wps:wsp><wps:txbx><w:txbxContent>");
    let boxed_end = format!("</w:txbxContent></wps:txbx></wps:wsp>{shape_ends}</w:p>");
    let old = "<w:p><w:r><w:pict><v:rect><v:textbox><w:txbxContent>";
    let old_end = "</w:txbxContent></v:textbox></v:rect></w:pict></w:r></w:p>";
    let ruby = "<w:r><w:ruby><w:rubyBase>";
    let ruby_end = "</w:rubyBase></w:ruby></w:r>";
    let choice = r#"<mc:AlternateContent><mc:Choice Requires="wps">"#;
    let choice_end = "</mc:Choice></mc:AlternateContent>";
    let rows = ("<w:tbl>", "</w:tbl>");
    let row = format!("<w:tr><w:tc>{paragraph}</w:tc></w:tr>");
    let cells = ("<w:tbl><w:tr>", "</w:tr></w:tbl>");
    let cell = format!("<w:tc>{paragraph}</w:tc>");
    // What stands around all of it, what stands in itself, and what is in the innermost.
    let cases: [[&str; 5]; 22] = [
        [
            "",
            "<w:sdt><w:sdtContent>",
            "</w:sdtContent></w:sdt>",
            "",
            &paragraph,
        ],
        ["", "<w:sdt>", "</w:sdt>", "", &paragraph],
        ["", "<w:ins>", "</w:ins>", "", &paragraph],
        ["", "<w:customXml>", "</w:customXml>", "", &paragraph],
        ["", "<w:odd>", "</w:odd>", "", &paragraph],
        ["", choice, choice_end, "", &paragraph],
        [
            "",
            "<w:tbl><w:tr><w:tc>",
            "</w:tc></w:tr></w:tbl>",
            "",
            &paragraph,
        ],
        [
            "<w:tbl><w:tr><w:tc>",
            "<w:sdt>",
            "</w:sdt>",
            "</w:tc></w:tr></w:tbl>",
            &paragraph,
        ],
        [rows.0, "<w:ins>", "</w:ins>", rows.1, &row],
        [cells.0, "<w:sdt>", "</w:sdt>", cells.1, &cell],
        ["", &boxed, &boxed_end, "", &paragraph],
        ["", old, old_end, "", &paragraph],
        [&letters, "<w:ins>", "</w:ins>", &letters_end, text],
        [
            &letters,
            "<w:hyperlink>",
            "</w:hyperlink>",
            &letters_end,
            text,
        ],
        [
            &letters,
            "<w:smartTag>",
            "</w:smartTag>",
            &letters_end,
            text,
        ],
        [
            &letters,
            r#"<w:fldSimple w:instr="QUOTE">"#,
            "</w:fldSimple>",
            &letters_end,
            text,
        ],
        [
            &letters,
            r#"<w:bdo w:val="ltr">"#,
            "</w:bdo>",
            &letters_end,
            text,
        ],
        [&letters, "<w:del>", "</w:del>", &letters_end, text],
        [&letters, ruby, ruby_end, &letters_end, text],
        [
            &letters,
            "<m:oMath><m:e>",
            "</m:e></m:oMath>",
            &letters_end,
            "<m:r/>",
        ],
        [
            &letters,
            "<m:f><m:num>",
            "</m:num></m:f>",
            &letters_end,
            "<m:r/>",
        ],
        [
            &drawn,
            "<wpg:grpSp>",
            "</wpg:grpSp>",
            &drawn_end,
            "<wps:wsp/>",
        ],
    ];
    for [begins, open, close, ends, inside] in cases {
        let nested = |count: usize| {
            [
                begins,
                &open.repeat(count),
                inside,
                &close.repeat(count),
                ends,
                one,
            ]
            .concat()
        };
        // The document and its body stand around it.
        let one_more = depth(&nested(2)) - depth(&nested(1));
        let count = (254 - depth(&nested(0))) / one_more;
        // However little room the one who asks has left on its stack.
        let small = std::thread::Builder::new().stack_size(128 * 1024);
        let file = doc(nested(count)).archive();
        let deepest = small.spawn(move || delego_reader::read(Format::Word, &file));
        let deepest = deepest.expect("a thread").join().expect("no panic");
        let is_read = matches!(deepest, said::Answer::Reading(_));
        assert!(is_read, "{open} {count} times: {deepest:?}");
        assert_refused(&doc(nested(count + 1)), Why::TooLarge);
    }
}

#[test]
fn q30_what_stands_in_itself_many_times_is_not_read_as_often() {
    let nested = |[before, after]: [&str; 2], times: usize| {
        // Much to read, and quickly.
        let text = format!(
            "<w:x><!--{}--></w:x>{}",
            "x".repeat(5_000_000),
            plain("deep")
        );
        before.repeat(times) + &text + &after.repeat(times)
    };
    let tables = [
        r#"<w:tbl><w:tblPr><w:tblStyle w:val="S"/><w:tblLook w:val="01E0"/></w:tblPr><w:tr><w:tc>"#,
        "</w:tc></w:tr></w:tbl>",
    ];
    let boxes = [
        "<w:p><w:r><w:drawing><wp:anchor><a:graphic><a:graphicData><wps:wsp><wps:txbx><w:txbxContent>",
        "</w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r></w:p>",
    ];
    let bold = "<w:rPr><w:b/></w:rPr>";
    let last = ["lastRow", "lastCol"]
        .map(|part| format!(r#"<w:tblStylePr w:type="{part}">{bold}</w:tblStylePr>"#));
    let styles = style("table", "S", &last.concat());
    std::thread::scope(|scope| {
        for (what, times) in [(tables, 80), (boxes, 26)] {
            let body = nested(what, times);
            scope.spawn(|| assert_refused(&doc(body).styles(&styles), Why::TooLarge));
        }
        let body = nested(tables, 2);
        scope.spawn(|| doc(body).styles(&styles).read().expect("read"));
    });
}

#[test]
fn q30_a_row_with_more_columns_than_any_page_is_damaged() {
    let spans = row(r#"<w:gridBefore w:val="4000000"/>"#, &[cell("", "x")]);
    assert_refused(&doc(table("", &[spans])), Why::Damaged);
    // Its cells may not have more together either.
    let wide = |cells: usize| {
        let cell = cell(r#"<w:gridSpan w:val="500"/>"#, "x");
        doc(table("", &[row("", &vec![cell; cells])]))
    };
    assert!(wide(2).read().is_ok());
    assert_refused(&wide(3), Why::Damaged);
}

/// Styles that rest on one another in a ring, in a long row, or on none that is there.
#[test]
fn q30_styles_end_whatever_they_rest_on() {
    let on =
        |id: &str, below: &str| style("paragraph", id, &format!(r#"<w:basedOn w:val="{below}"/>"#));
    let mut styles =
        on("A", "B") + &on("B", "C") + &on("C", "A") + &on("Self", "Self") + &on("Lost", "none");
    styles.push_str(&style("paragraph", "S0", "<w:rPr><w:vanish/></w:rPr>"));
    for n in 1..=50_000 {
        styles.push_str(&on(&format!("S{n}"), &format!("S{}", n - 1)));
    }
    let with = |id: &str| para(&format!(r#"<w:pStyle w:val="{id}"/>"#), &run("", id));
    let body = ["A", "Self", "Lost", "S50000", "S49999", "none"]
        .map(with)
        .concat();
    assert_reads(
        &doc(body).styles(&styles),
        &["A", "Self", "Lost", "none"],
        &[(HiddenText, 2)],
    );
}

/// The stricter form of the format has other names for the same things.
#[test]
fn q29_the_strict_form_of_a_word_file_is_read_too() {
    let body = [
        para(r#"<w:pStyle w:val="H"/>"#, &run("", "Title")),
        para(
            "",
            &(run("", "belt")
                + &run(r#"<w:rStyle w:val="CV"/>"#, "CANARY")
                + &shape(0, 0, "", PIC)),
        ),
        table("", &[row("", &[cell("", "a"), cell("", "b")])]),
        r#"<w:sectPr><w:headerReference r:id="header1"/></w:sectPr>"#.into(),
    ];
    let styles = style(
        "paragraph",
        "H",
        r#"<w:pPr><w:outlineLvl w:val="0"/></w:pPr>"#,
    ) + &style("character", "CV", "<w:rPr><w:vanish/></w:rPr>");
    let mut parts = doc(body.concat())
        .styles(&styles)
        .part("header1.xml", "header", plain("top"))
        .parts();
    for (_, bytes) in &mut parts {
        let text = std::str::from_utf8(bytes).expect("text");
        let strict = text
            .replace(MAIN, "http://purl.oclc.org/ooxml/wordprocessingml/main")
            .replace(
                REL,
                "http://purl.oclc.org/ooxml/officeDocument/relationships",
            )
            .replace(
                "http://schemas.openxmlformats.org/drawingml/2006/",
                "http://purl.oclc.org/ooxml/drawingml/",
            );
        *bytes = strict.into_bytes();
    }
    let got = read(&archive(&parts)).expect("read");
    let texts: Vec<_> = got
        .parts
        .iter()
        .map(|part| (part.0, part.1.as_str()))
        .collect();
    assert_eq!(
        texts,
        [
            (Place::Paragraph(1, None), "Title"),
            (Place::Paragraph(2, Some(1)), "belt"),
            (Place::Paragraph(3, Some(1)), "a\tb"),
            (Place::Header(1), "top"),
        ]
    );
    assert_eq!(got.left_out, [(HiddenText, 1), (Picture, 1)]);
}
