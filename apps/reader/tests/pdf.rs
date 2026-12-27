//! What a PDF shows a person, what it hides from them, and what of it nobody can be sure of, in
//! small files built here (M10 T10.6, gates Q29 and Q30).
//!
//! The PDF library drops much of what it cannot read and says nothing. Each of those silences has
//! its file here, and each such file is refused.

use delego_domain::reading::{
    Answer, At, Format, LeftOut, Mark, Place, Reading, Refusal, Why, check,
};
use delego_testkit::w7::{self, Extra, one_page, pdf, simple, stream, words};
use miniz_oxide::deflate::compress_to_vec_zlib;
use miniz_oxide::inflate::decompress_to_vec_zlib;

const DOCK: &str = "The dock opens at six.";
const GATE: &str = "The gate closes at ten.";

/// The file as Delego gets it, or why it is not read.
fn read(file: &[u8]) -> Result<Reading, Refusal> {
    let said = delego_reader::read(Format::Pdf, file);
    match check(Format::Pdf, &said.to_bytes()).expect("Delego takes the answer") {
        Answer::Reading(reading) => Ok(reading),
        Answer::Refused(refusal) => Err(refusal),
    }
}

fn texts(file: &[u8]) -> Result<Vec<String>, Why> {
    let reading = read(file).map_err(|refusal| refusal.why)?;
    Ok(reading.parts().map(|part| part.text.to_string()).collect())
}

/// A file of one page that draws this, with letters named `/F1`.
fn draws(content: &str) -> Vec<u8> {
    simple(content, Extra::default())
}

/// Words begun at a place on the page, in letters of 12 points.
fn at(x: f64, y: f64, text: &str) -> String {
    format!("BT /F1 12 Tf {x} {y} Td ({text}) Tj ET\n")
}

fn dock() -> String {
    words(72, 700, 12, DOCK)
}

/// Each content, and the parts it is read as.
fn reads(cases: &[(&str, String, &[&str])]) {
    for (about, content, parts) in cases {
        let parts: Vec<_> = parts.iter().map(|part| part.to_string()).collect();
        assert_eq!(texts(&draws(content)), Ok(parts), "{about}: {content}");
    }
}

/// Each content, and why a page that draws it is not read.
fn refuses(why: Why, contents: &[(&str, String)]) {
    for (about, content) in contents {
        let refused = read(&draws(content)).err();
        let at = Some(At::Page(1));
        assert_eq!(refused, Some(Refusal { why, at }), "{about}: {content}");
    }
}

/// How much of a kind was left out of a file that is read.
fn left_out(reading: &Reading, kind: LeftOut) -> u32 {
    let kinds = reading.left_out().iter();
    kinds.filter(|(own, _)| *own == kind).map(|(_, n)| *n).sum()
}

// ---------------------------------------------------------------- the lines of a page

#[test]
fn q29_letters_become_words_lines_and_parts_as_they_stand_on_the_page() {
    let two = |x: f64, y: f64, text: &str| format!("{}{}", dock(), at(x, y, text));
    reads(&[
        (
            "words of one line, drawn one by one",
            at(72.0, 700.0, "Hello") + &at(102.0, 700.0, "world"),
            &["Hello world"],
        ),
        (
            "letters of one word, drawn one by one",
            at(72.0, 700.0, "Hel") + &at(89.4, 700.0, "lo"),
            &["Hello"],
        ),
        (
            "a gap in a line",
            at(72.0, 700.0, "Hello") + &at(160.0, 700.0, "world"),
            &["Hello\tworld"],
        ),
        (
            "blanks drawn as letters say no more than the place they take",
            at(72.0, 700.0, "Hello   ") + &at(160.0, 700.0, "   world   "),
            &["Hello\tworld"],
        ),
        (
            "letters moved a little nearer, and words moved apart",
            "BT /F1 12 Tf 72 700 Td [(W) 80 (e) -300 (all) -280 (W) 60 (alk)] TJ ET\n".into(),
            &["We all Walk"],
        ),
        (
            "the next line",
            two(72.0, 685.0, GATE),
            &["The dock opens at six.\nThe gate closes at ten."],
        ),
        ("a line further down", two(72.0, 660.0, GATE), &[DOCK, GATE]),
        ("a line further up", two(72.0, 740.0, GATE), &[DOCK, GATE]),
        (
            "a second column",
            two(330.0, 700.5, GATE),
            &["The dock opens at six.\tThe gate closes at ten."],
        ),
        (
            "a small letter raised at the end of a line",
            format!("{}BT /F1 7 Tf 192.5 704 Td (1) Tj ET\n", dock()),
            &["The dock opens at six.1"],
        ),
        (
            "a word drawn again to make it bold",
            at(72.0, 700.0, "Total") + &at(72.3, 700.0, "Total") + &at(105.0, 700.0, "due"),
            &["Total due"],
        ),
        (
            "a page that draws the lines of its table row by row",
            at(72.0, 700.0, "Server")
                + &at(200.0, 700.0, "Runs")
                + &at(72.0, 684.0, "HFX-APP01")
                + &at(200.0, 684.0, "FreightDesk"),
            &["Server\tRuns\nHFX-APP01\tFreightDesk"],
        ),
    ]);
}

/// Some programs draw all the letters of one font before those of another. A person reads the word
/// where it stands.
#[test]
fn q29_a_word_drawn_later_into_a_line_is_read_where_it_stands() {
    let line = at(72.0, 700.0, "Do") + &at(120.0, 700.0, "approve it.");
    let next = at(72.0, 685.0, "Call the bank.");
    reads(&[
        (
            "into a gap",
            format!("{line}{next}{}", at(91.0, 700.0, "NOT")),
            &["Do NOT approve it.\nCall the bank."],
        ),
        (
            "at the end of a line",
            format!(
                "{}{next}{}",
                at(72.0, 700.0, "Approve"),
                at(120.0, 700.0, "nothing.")
            ),
            &["Approve nothing.\nCall the bank."],
        ),
        (
            "before a line",
            format!(
                "{}{next}{}",
                at(120.0, 700.0, "approve it."),
                at(82.0, 700.0, "Never")
            ),
            &["Never approve it.\nCall the bank."],
        ),
    ]);
}

/// The first line of a cell stands beside the first line of the one before it, which the page drew
/// to its end. However near the two are, a person reads one cell after the other.
#[test]
fn q29_the_lines_of_neighbouring_cells_are_not_mixed() {
    // The cells begin at 72 and 200, and the longest line of the first ends at 193.4.
    let lines = |x: f64, y: f64, lines: &[&str]| {
        let each = (0..).zip(lines);
        let drawn = each.map(|(nth, line)| at(x, y - 14.0 * f64::from(nth), line));
        drawn.collect::<String>()
    };
    let buyer = [
        "Buyer pays the deposit",
        "of 1.200 EUR before",
        "the goods leave.",
    ];
    let seller = ["Seller may not ask", "for more than 7.500", "EUR for them."];
    let (bolts, nuts) = (
        ["Bolts made of zinc", "or of steel"],
        ["Nuts made of zinc", "or of steel"],
    );
    let upright = "0.5 w 171.5 710 m 171.5 680 l S\n";
    reads(&[
        (
            "two cells",
            lines(72.0, 700.0, &buyer) + &lines(200.0, 700.0, &seller),
            &[&buyer.join("\n"), &seller.join("\n")],
        ),
        (
            "the right one is drawn first",
            lines(200.0, 700.0, &seller) + &lines(72.0, 700.0, &buyer),
            &[&seller.join("\n"), &buyer.join("\n")],
        ),
        (
            "cells of one line beside others, where their column begins",
            lines(72.0, 700.0, &bolts)
                + &at(174.0, 700.0, "yes")
                + &lines(72.0, 660.0, &nuts)
                + &at(174.0, 660.0, "no"),
            &[&bolts.join("\n"), "yes", &nuts.join("\n"), "no"],
        ),
        (
            "numbers, where their column ends",
            lines(72.0, 700.0, &bolts)
                + &at(175.328, 700.0, "7")
                + &lines(72.0, 660.0, &nuts)
                + &at(168.656, 660.0, "12"),
            &[&bolts.join("\n"), "7", &nuts.join("\n"), "12"],
        ),
        (
            "a word that ends on the one after it, which was drawn before",
            at(85.2, 700.0, "lt") + &at(72.0, 660.0, "Nuts") + &at(72.0, 700.0, "be"),
            &["belt", "Nuts"],
        ),
        (
            "one cell alone, with a line before it",
            upright.to_string() + &lines(72.0, 700.0, &bolts) + &at(173.0, 700.0, "yes"),
            &[&bolts.join("\n"), "yes"],
        ),
    ]);
}

/// A text of this size.
fn sized(size: f64, x: f64, y: f64, text: &str) -> String {
    format!("BT /F1 {size} Tf {x} {y} Td ({text}) Tj ET\n")
}

/// Each sign in a text of its own, so far apart, as some programs draw all their letters. Two `1`s
/// stand nearer to one another, as they do in some fonts.
fn each(x: f64, y: f64, text: &str, by: f64) -> String {
    let mut place = x;
    let mut drawn = String::new();
    let mut before = ' ';
    for sign in text.chars() {
        if (before, sign) == ('1', '1') {
            place -= 0.89;
        }
        before = sign;
        drawn += &at((place * 100.0).round() / 100.0, y, &sign.to_string());
        place += by
            + match sign {
                '0'..='9' | 'b' | 'e' => 6.672,
                '.' | ',' | 't' => 3.336,
                'l' => 2.664,
                'x' => 6.0,
                _ => panic!("how wide is {sign:?}"),
            };
    }
    drawn
}

/// Where each sign is drawn by itself, only the room around it says where a number ends.
#[test]
fn q29_numbers_drawn_sign_by_sign_end_where_their_cells_do() {
    let row = |apart: f64| {
        let (one, two) = (72.0 + 3.0 * 6.672 + apart, 6.672 + apart);
        each(72.0, 700.0, "127", 0.0)
            + &each(one, 700.0, "7", 0.0)
            + &each(one + two, 700.0, "500", 0.0)
    };
    let lines: String = (0..30)
        .map(|nth| format!("0.8 G 0.75 w {0} 690 m {0} 712 l S\n", 73 + 3 * nth))
        .collect();
    reads(&[
        ("cells with little room", row(1.6), &["127\t7\t500"]),
        ("cells with a blank's room", row(3.0), &["127\t7\t500"]),
        // `belt` takes 19.344.
        (
            "words and numbers with hardly any room",
            each(72.0, 700.0, "belt", 0.0)
                + &each(92.8, 700.0, "7", 0.0)
                + &each(101.0, 700.0, "belt", 0.0),
            &["belt 7 belt"],
        ),
        (
            "a word with a number, set wide",
            each(72.0, 700.0, "belt7", 1.2),
            &["belt7"],
        ),
        (
            "a number set wide",
            each(72.0, 700.0, "7500.25", 1.2),
            &["7500.25"],
        ),
        ("a number", each(72.0, 700.0, "7500.25", 0.0), &["7500.25"]),
        (
            "ones set nearer, in numbers set wide",
            each(72.0, 700.0, "4711", 1.0)
                + &each(72.0, 660.0, "2011", 1.0)
                + &each(72.0, 620.0, "1.110,00", 1.0)
                + &each(72.0, 580.0, "118", 0.75)
                + &each(72.0, 540.0, "belt11", 1.5),
            &["4711", "2011", "1.110,00", "118", "belt11"],
        ),
        // Other fonts set other digits nearer. The rest of the line says how wide it is set.
        (
            "a pair set nearer, in a line set wide",
            each(72.0, 700.0, "belt", 1.0)
                + &each(103.0, 700.0, "7", 1.0)
                + &each(109.6, 700.0, "400", 1.0)
                + &each(140.0, 700.0, "belt", 1.0)
                + &each(171.0, 700.0, "b", 1.0)
                + &each(177.6, 700.0, "7", 1.0),
            &["belt 7400 belt b7"],
        ),
        // `11` takes 12.454 then, and `belt` 19.344.
        (
            "ones set nearer, in cells",
            each(72.0, 700.0, "7", 0.0)
                + &each(80.2, 700.0, "11", 0.0)
                + &each(94.2, 700.0, "500", 0.0)
                + &each(72.0, 660.0, "belt", 0.0)
                + &each(92.9, 660.0, "11", 0.0)
                + &each(106.9, 660.0, "belt", 0.0),
            &["7\t11\t500", "belt 11 belt"],
        ),
        // Cells of one sign each say nothing of how wide the numbers beside them are set.
        (
            "numbers beside a row of ticks",
            each(72.0, 700.0, "x", 0.0)
                + &each(82.0, 700.0, "x", 0.0)
                + &each(92.0, 700.0, "x", 0.0)
                + &each(102.0, 700.0, "x", 0.0)
                + &each(112.0, 700.0, "x", 0.0)
                + &each(122.0, 700.0, "12", 0.0)
                + &each(139.4, 700.0, "250", 0.0)
                + &each(72.0, 660.0, "x", 0.0)
                + &each(79.5, 660.0, "x", 0.0)
                + &each(87.0, 660.0, "x", 0.0)
                + &each(94.5, 660.0, "x", 0.0)
                + &each(102.0, 660.0, "x", 0.0)
                + &each(109.5, 660.0, "12", 0.0)
                + &each(124.4, 660.0, "250", 0.0),
            &["x x x x x 12\t250", "xxxxx12\t250"],
        ),
        (
            "a word and a number, hardly apart",
            each(72.0, 700.0, "belt", 0.0)
                + &each(92.3, 700.0, "7", 0.0)
                + &each(72.0, 660.0, "belt2x", 0.0)
                + &each(105.0, 660.0, "7", 0.0)
                + &each(72.0, 620.0, "4", 0.0)
                + &each(82.0, 620.0, "5", 0.0)
                + &each(89.6, 620.0, "belt", 0.0),
            &["belt 7", "belt2x 7", "4 5 belt"],
        ),
        // The lines of a chart go behind its numbers.
        (
            "a number set wide over upright lines",
            lines.clone() + &each(72.0, 700.0, "76.481", 0.48),
            &["76.481"],
        ),
        (
            "a word over them",
            lines.clone() + &each(72.0, 700.0, "belt", 0.48),
            &["belt"],
        ),
        (
            "a number written at once over them",
            lines + &at(72.0, 700.0, "76.481"),
            &["76.481"],
        ),
    ]);
}

/// Between the halves of a number a line parts them only where a person sees it.
#[test]
fn q30_a_line_that_nobody_sees_parts_no_number() {
    let halves = at(72.0, 700.0, "Pay 88") + &at(109.63, 700.0, "00 EUR");
    let line = "0.5 w 109.4 690 m 109.4 712 l S\n";
    let read = |before: &str| {
        let resources = "/ExtGState << /Faint << /CA 0.01 /ca 0.01 >> >>";
        let extra = Extra {
            resources,
            ..Extra::default()
        };
        texts(&simple(&format!("{before}{halves}"), extra))
    };
    let one = Ok(vec!["Pay 8800 EUR".to_string()]);
    let two = Ok(vec!["Pay 88\t00 EUR".to_string()]);
    assert_eq!(read(""), one);
    assert_eq!(read(line), two);
    assert_eq!(read(&format!("1 0 0 RG {line}")), two);
    assert_eq!(
        read(&format!("0 0 1 rg 60 690 200 30 re f 1 G {line} 0 g ")),
        two
    );
    for hidden in [
        format!("1 G {line}"),
        "1 g 109.2 690 0.4 22 re f 0 g ".to_string(),
        format!("q /Faint gs {line}Q "),
        format!("1 1 0 rg 60 690 200 30 re f 1 1 0 RG {line} 0 g "),
    ] {
        assert_eq!(read(&hidden), one, "{hidden}");
    }
}

/// A program draws after the rest of a page what is moved off its line, as the `sup` of web pages is.
/// Where it stands right after a letter, and over none, it is read there: ten to the sixth is not ten.
#[test]
fn q29_a_raised_number_that_is_drawn_later_is_read_where_it_stands() {
    let small = |x: f64, y: f64, text: &str| format!("BT /F1 8 Tf {x} {y} Td ({text}) Tj ET\n");
    let (load, limit) = (
        at(72.0, 700.0, "Load 10"),
        at(72.0, 686.0, "The limit is 10"),
    );
    // `Load 10` ends at 114.696, and `The limit is 10` at 146.016.
    let line = load + &at(119.15, 700.0, " kg on the belt") + &limit;
    reads(&[
        (
            "in a line and at its end",
            line.clone() + &small(114.7, 705.0, "6") + &small(146.1, 691.0, "12"),
            &["Load 10⁶ kg on the belt\nThe limit is 10¹²"],
        ),
        (
            "of two digits, in a line",
            at(72.0, 700.0, "Load 10")
                + &at(123.6, 700.0, " kg")
                + &at(72.0, 686.0, "on the belt")
                + &small(114.7, 705.0, "12"),
            &["Load 10¹² kg\non the belt"],
        ),
        (
            "after two words of one line",
            line.clone() + &small(114.7, 705.0, "6") + &small(194.6, 705.0, "2"),
            &["Load 10⁶ kg on the belt2\nThe limit is 10"],
        ),
        (
            "a little apart",
            line.clone() + &small(115.4, 705.0, "6"),
            &["Load 10⁶ kg on the belt\nThe limit is 10"],
        ),
        (
            "below the line, at its end",
            line.clone() + &small(146.1, 684.0, "2"),
            &["Load 10 kg on the belt\nThe limit is 10₂"],
        ),
        (
            "the first line beside a large number",
            line.clone()
                + "BT /F1 36 Tf 72 640 Td (1.) Tj ET\n"
                + &at(102.1, 657.0, "200 units are on the belt")
                + &at(102.1, 643.0, "and 300 are in the dock"),
            &[
                "Load 10 kg on the belt\nThe limit is 10",
                "1.",
                "200 units are on the belt\nand 300 are in the dock",
            ],
        ),
        // `2` takes 4.448 and `.` 2.224.
        (
            "with a point or a stroke in it",
            at(72.0, 700.0, "Load 10")
                + &at(126.0, 700.0, " kg on the belt")
                + &at(72.0, 686.0, "The limit is 10")
                + &small(114.7, 705.0, "2")
                + &small(119.15, 705.0, ".")
                + &small(121.37, 705.0, "5")
                + &small(146.1, 691.0, "1/2")
                + &at(72.0, 672.0, "Pay 19")
                + &at(124.0, 672.0, "EUR")
                + &small(110.1, 677.0, ".99"),
            &["Load 10².⁵ kg on the belt\nThe limit is 10¹/²\nPay 19.⁹⁹ EUR"],
        ),
        (
            "after other words above their line",
            at(72.0, 700.0, "On the 1")
                + &at(130.0, 700.0, "the load is 10")
                + &at(209.2, 700.0, "kg, not 10")
                + &small(118.1, 705.0, "st")
                + &small(201.4, 705.0, "6")
                + &small(262.0, 705.0, "3"),
            &["On the 1\tthe load is 10⁶ kg, not 10³", "st"],
        ),
        // A blank stands after each number, so that its words end where the next ones begin.
        (
            "the second line beside a large number",
            line.clone()
                + "BT /F1 36 Tf 72 640 Td (85) Tj ET\n"
                + "BT /F1 13 Tf 114.5 653 Td (of all) Tj ET\n"
                + "BT /F1 13 Tf 114.5 638 Td (120 paid) Tj ET\n",
            &[
                "Load 10 kg on the belt\nThe limit is 10",
                "85",
                "of all\n120 paid",
            ],
        ),
        // `Paid 500` ends at 143.046, and `Acme` at 118.008 before a blank of 5.004.
        (
            "in a row below a heading",
            sized(18.0, 72.0, 700.0, "Paid 500")
                + &sized(7.5, 72.0, 691.0, "sent")
                + &sized(7.5, 143.1, 691.0, "941 EUR"),
            &["Paid 500\nsent\t941 EUR"],
        ),
        (
            "below the blank of a heading",
            sized(18.0, 72.0, 700.0, "Acme 500") + &sized(7.5, 118.1, 691.0, "+59 EUR"),
            &["Acme 500\n+59 EUR"],
        ),
        (
            "below a heading, a little after its end, and far below",
            sized(18.0, 72.0, 700.0, "Paid 500")
                + &sized(7.5, 146.0, 691.0, "941")
                + &sized(18.0, 72.0, 640.0, "Paid 500")
                + &sized(7.5, 143.1, 628.0, "941"),
            &["Paid 500 941", "Paid 500\n941"],
        ),
        // `85` ends at 103.1: the small number is partly over it, so it is no power for sure, and
        // no fraction either.
        (
            "partly over a large letter",
            sized(28.0, 72.0, 700.0, "85") + &sized(13.0, 100.6, 713.0, "2"),
            &["85", "2"],
        ),
        // What stands at its height far to the right does not go on after it.
        (
            "before a word in a column beside it",
            at(72.0, 700.0, "Load 10")
                + &at(72.0, 686.0, "on the belt")
                + &small(114.7, 705.0, "6")
                + &small(160.0, 705.0, "a note"),
            &["Load 10⁶\non the belt", "a note"],
        ),
        // `Rent 19` ends at 114.024, and `EUR 12` at 202.012. What is above the second line of a cell
        // may be level with the one line of another.
        (
            "beside a cell of one line",
            at(72.0, 700.0, "Rent 19")
                + &at(160.0, 707.0, "Paid in May")
                + &at(160.0, 693.0, "EUR 12")
                + &small(114.1, 706.0, "50")
                + &small(202.1, 699.0, "99"),
            &["Rent 19⁵⁰", "Paid in May\nEUR 12⁹⁹"],
        ),
        // `SO` ends at 89.34, its 4 at 93.848, `2-` at 101.512, and `at 10` at 129.288.
        (
            "after an index and a power side by side",
            at(72.0, 700.0, "SO")
                + &at(102.6, 700.0, "at 10")
                + &at(136.0, 700.0, "kg")
                + &small(89.4, 697.0, "4")
                + &small(94.4, 706.0, "2-")
                + &small(129.4, 706.0, "6"),
            &["SO4 at 10⁶ kg", "2-"],
        ),
        // The 4 ends at 82.548. The 2 above it begins a little before, and is no fraction with it.
        (
            "an index and a power that lean over one another",
            at(72.0, 700.0, "x") + &small(78.1, 697.0, "4") + &small(81.7, 706.0, "2"),
            &["x4", "2"],
        ),
        // Of two cells of a table that nearly touch, the second one with two lines. `Hall, 120`
        // ends at 119.352, and Edge moves the `a` under the `Y`.
        (
            "beside words that stand higher, whose letters are moved nearer",
            at(72.0, 700.0, "Hall, 120")
                + "BT /F1 12 Tf 124 706 Td [(Y) 110 (ard)] TJ ET\n"
                + &at(124.0, 694.0, "of 85"),
            &["Hall, 120 Yard\nof 85"],
        ),
        // What is drawn before them on the same height does not go on after them.
        (
            "beside words that stand higher, and before others",
            at(100.0, 700.0, "120") + &at(124.0, 706.0, "Yard") + &at(72.0, 706.0, "Old"),
            &["120 Yard", "Old"],
        ),
        // Files round sizes: this is no larger letter, on which the line would stand.
        (
            "before a word that stands higher, of a size that is rounded",
            at(72.0, 700.0, "Load 10")
                + &small(114.7, 705.0, "7")
                + "BT /F1 12.0000005 Tf 124 706 Td (net) Tj ET\n",
            &["Load 10⁷ net"],
        ),
        // Over letters, or away from them, it is something else.
        (
            "a note over a word",
            line.clone() + &small(90.0, 705.0, "6"),
            &["Load 10 kg on the belt\nThe limit is 10", "6"],
        ),
        (
            "a note further off",
            line + &small(162.0, 691.0, "6"),
            &["Load 10 kg on the belt\nThe limit is 10", "6"],
        ),
    ]);
}

/// The first of two small lines beside a large word goes on in its line, as a number above it would.
/// The second one, which is level with the large word, says that the two are a text of their own.
#[test]
fn q29_small_lines_beside_a_large_word_are_read() {
    // `Acme` takes 75.488, and so ends at 147.488.
    let (large, small) = (
        "BT /F1 28 Tf 72 700 Td (Acme) Tj ET\n",
        |x: f64, y: f64, text: &str| format!("BT /F1 13 Tf {x} {y} Td ({text}) Tj ET\n"),
    );
    let lines = |x: f64, other: f64| {
        large.to_string() + &small(x, 713.0, "Main street 7") + &small(other, 697.0, "9000 Ghent")
    };
    let read: &[&str] = &["Acme", "Main street 7\n9000 Ghent"];
    reads(&[
        ("both begin at one place", lines(155.0, 155.0), read),
        ("the second one begins before", lines(155.0, 150.0), read),
        ("the second one begins later", lines(150.0, 156.0), read),
        ("right after it", lines(147.5, 147.5), read),
        (
            "small words with others between them and a large one",
            at(72.0, 640.0, "Pay") + &sized(9.0, 125.0, 640.0, "EUR") + &at(98.0, 640.0, "500"),
            &["Pay 500 EUR"],
        ),
        (
            "one line",
            large.to_string() + &small(150.0, 713.0, "Main") + &at(72.0, 660.0, "Ghent"),
            &["Acme Main", "Ghent"],
        ),
        (
            "a third one below",
            lines(155.0, 155.0) + &small(155.0, 681.0, "Belgium"),
            &["Acme", "Main street 7\n9000 Ghent\nBelgium"],
        ),
    ]);
    // `740` ends at 102.024. The second small line stands too low to be of the large one.
    reads(&[(
        "large words after them",
        sized(18.0, 72.0, 700.0, "740")
            + &sized(9.0, 105.0, 706.5, "days")
            + &sized(9.0, 105.0, 696.6, "ready to go")
            + &sized(18.0, 156.0, 700.0, "171 EUR"),
        &["740", "days\nready to go 171 EUR"],
    )]);
    // One number above another may be a fraction.
    // `Dose 25` ends at 116.688, `10` is 8.006 wide and `5` 4.003.
    for numbers in [
        sized(28.0, 72.0, 700.0, "85") + &small(103.2, 713.0, "24") + &small(103.2, 697.0, "15"),
        at(72.0, 700.0, "Dose 25")
            + &sized(7.2, 116.7, 704.2, "10")
            + &sized(7.2, 118.7, 697.0, "5")
            + &at(128.0, 700.0, "twice a day."),
    ] {
        assert_eq!(
            texts(&simple(&numbers, Extra::default())),
            Err(Why::UnreadableText),
            "{numbers}"
        );
    }
}

/// A blank between the numbers of two cells would make one number of them, as `7 500` is.
#[test]
fn q29_the_numbers_of_neighbouring_cells_are_not_one() {
    let cells = |by: f64| at(72.0, 700.0, "7") + &at(78.67 + by, 700.0, "500");
    let grid = |line: &str| format!("{line}\n{}", cells(0.5));
    // Boxes one above the other, as programs draw a line of dots or dashes.
    let down = |high: f64, step: f64, on: std::ops::Range<f64>| {
        let mut line = String::new();
        let mut y = on.start;
        while y < on.end {
            line += &format!("78.7 {y:.2} 0.75 {high} re f ");
            y += step;
        }
        line
    };
    reads(&[
        (
            "with a drawn line between them",
            grid("0.75 w 79 690 m 79 712 l S"),
            &["7\t500"],
        ),
        (
            "with a thin box between them",
            grid("78.7 690 0.6 22 re 120 690 0.6 22 re f"),
            &["7\t500"],
        ),
        (
            "with a line of dots between them, each a box",
            grid(&down(0.75, 1.5, 690.0..712.0)),
            &["7\t500"],
        ),
        (
            "with a line of dashes between them",
            grid(&down(2.25, 4.0, 690.0..712.0)),
            &["7\t500"],
        ),
        (
            "drawn at once, with a gap and a line in it",
            "0.75 w 81 690 m 81 712 l S BT /F1 12 Tf 72 700 Td [(7) -400 (500)] TJ ET\n".into(),
            &["7\t500"],
        ),
        // Paper with lines on it: what is written at once is not of two cells.
        (
            "a text over upright lines",
            (0..60)
                .map(|nth| format!("0.8 G 0.3 w {0} 690 m {0} 712 l S\n", 72 + 2 * nth))
                .collect::<String>()
                + &at(72.0, 700.0, "Pay 8800 EUR, not 75.5"),
            &["Pay 8800 EUR, not 75.5"],
        ),
        // Some programs end a cell with a drawn blank, so nothing tells a frame from a cell.
        (
            "a word in a frame",
            format!(
                "0.5 w 95 696 27 13 re S {}{}{}",
                at(72.0, 700.0, "run "),
                at(98.0, 700.0, "belt "),
                at(125.0, 700.0, "at 6")
            ),
            &["run\tbelt\tat 6"],
        ),
        (
            "a number in a frame after another one",
            format!(
                "0.5 w 80.5 696 9 13 re S {}{}",
                at(72.0, 700.0, "7 "),
                at(82.0, 700.0, "5")
            ),
            &["7\t5"],
        ),
        (
            "a text that goes on in another one, over an upright line",
            format!(
                "0.8 G 0.3 w 78.67 690 m 78.67 712 l S {}{}",
                at(72.0, 700.0, "8"),
                at(78.67, 700.0, "800")
            ),
            &["8800"],
        ),
        ("a little apart", cells(1.5), &["7\t500"]),
        (
            "a raised one a little apart from its number",
            at(72.0, 700.0, "19") + "BT /F1 8 Tf 86.2 705 Td (99) Tj ET\n",
            &["19⁹⁹"],
        ),
        (
            "a little apart, and the longer one first",
            at(72.0, 700.0, "12") + &at(86.85, 700.0, "7"),
            &["12\t7"],
        ),
        ("as far as a blank", cells(3.3), &["7\t500"]),
        // A line beside other text says nothing of these.
        ("one number", grid("0.75 w 79 640 m 79 662 l S"), &["7500"]),
        (
            "one number with a few boxes far from one another",
            grid(&down(0.75, 6.0, 690.0..712.0)),
            &["7500"],
        ),
        (
            "one number with a blank",
            "BT /F1 12 Tf 72 700 Td [(7) -278 (500)] TJ ET\n".into(),
            &["7 500"],
        ),
        (
            "digits set apart",
            (0..4)
                .map(|nth| {
                    at(
                        72.0 + 7.9 * f64::from(nth),
                        700.0,
                        &"8800"[nth as usize..][..1],
                    )
                })
                .collect(),
            &["8800"],
        ),
    ]);
}

#[test]
fn q29_words_in_another_direction_are_read_along_it() {
    let turned = |matrix: &str, text: &str| format!("BT /F1 12 Tf {matrix} Tm ({text}) Tj ET\n");
    reads(&[
        (
            "upwards",
            turned("0 1 -1 0 300 300", "Turned words") + &turned("0 1 -1 0 315 300", "go on"),
            &["Turned words\ngo on"],
        ),
        (
            "upside down",
            turned("-1 0 0 -1 300 300", "Turned words"),
            &["Turned words"],
        ),
        (
            "a page turned over and its words turned back",
            "1 0 0 -1 0 792 cm\n".to_string() + &turned("1 0 0 -1 72 92", "Turned back"),
            &["Turned back"],
        ),
        (
            "a line across other lines",
            format!(
                "{}{}{}",
                dock(),
                turned("0.7 0.7 -0.7 0.7 100 300", "DRAFT"),
                at(72.0, 685.0, GATE)
            ),
            &["The dock opens at six.\nThe gate closes at ten.", "DRAFT"],
        ),
    ]);
    refuses(
        Why::UnreadableText,
        &[
            (
                "letters seen in a mirror",
                turned("-1 0 0 1 300 300", "Mirror"),
            ),
            ("letters on their heads", turned("1 0 0 -1 300 300", "Bob")),
        ],
    );
}

/// Two letters in one place are neither to a person.
#[test]
fn q30_letters_on_one_another_are_not_guessed_at() {
    refuses(
        Why::UnreadableText,
        &[(
            "other words over the first",
            dock() + &at(72.0, 700.0, "Nobody opens the dock"),
        )],
    );
    reads(&[
        (
            "a name on the dots it was to be written on",
            at(72.0, 700.0, "Name: ..............") + &at(110.0, 700.5, "John"),
            &["Name: John......."],
        ),
        (
            "a name, and the dots drawn after it",
            at(110.0, 700.5, "John") + &at(72.0, 700.0, "Name: .............."),
            &["Name: John......."],
        ),
        (
            "a letter and its accent, drawn one on the other",
            "BT /F1 12 Tf 72 700 Td (caf) Tj ET\nBT /F1 12 Tf 87.35 700 Td (e) Tj ET\nBT /F1 12 Tf 88.7 700 Td (\\264) Tj ET\n".into(),
            &["cafe\u{301}"],
        ),
    ]);
}

// ---------------------------------------------------------------- what is seen

/// A page that draws this with a picture, `/P1`, inks, and states, as `/Clear` and `/Half`.
fn with_states(content: &str, mut objects: Vec<Vec<u8>>) -> Vec<u8> {
    let of_two = 6 + objects.len();
    let takes_two = "/FunctionType 4 /Domain [0 1 0 1] /Range [0 1]";
    objects.push(stream(takes_two, b"{ add 2 div 1 exch sub }"));
    let tint = "/DeviceGray << /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [0] /N 1 >>";
    let inks = format!(
        "/ColorSpace << /Ink [/Separation /Night {tint}] /NoInk [/Separation /None {tint}] /NoInks [/DeviceN [/None /None] /DeviceGray {of_two} 0 R] >>"
    );
    let resources = format!(
        "{inks} /XObject << /P1 6 0 R >> /ExtGState << /Clear << /ca 0 >> /Faint << /ca 0.04 >> /Half << /ca 0.5 >> /Lines << /ca 0 /CA 1 >> /Mark << /BM /Multiply >> /Odd << /BM /Difference >> >>"
    );
    let extra = Extra {
        resources: &resources,
        objects,
        ..Extra::default()
    };
    simple(content, extra)
}

#[test]
fn q29_what_a_person_cannot_see_is_left_out_and_counted() {
    let hidden = at(72.0, 660.0, "CANARY hidden");
    let cases = [
        ("drawn with nothing", format!("3 Tr {hidden} 0 Tr")),
        ("clear as glass", format!("q /Clear gs {hidden} Q")),
        ("off the page", at(72.0, 820.0, "CANARY hidden")),
        (
            "off the page to the left",
            at(-300.0, 660.0, "CANARY hidden"),
        ),
        ("cut away", format!("q 300 300 50 50 re W n {hidden} Q")),
        (
            "cut away twice",
            format!("q 0 0 612 792 re W n 300 300 50 50 re W n {hidden} Q"),
        ),
        ("below a box", format!("{hidden} 60 650 200 30 re f")),
        (
            "below a box drawn in two halves",
            format!("{hidden} 60 650 50 30 re f 110 650 200 30 re f"),
        ),
        (
            "below a wide line",
            format!("{hidden} 30 w 50 665 m 300 665 l S"),
        ),
        (
            "below a line of nearly no gaps",
            format!("{hidden} 30 w [30 0.5] 0 d 50 665 m 300 665 l S"),
        ),
        (
            "below dots so wide that they are a line",
            format!("{hidden} 30 w 1 J [0 9] 0 d 50 665 m 300 665 l S"),
        ),
        (
            "below a picture",
            format!("{hidden} q 200 0 0 30 60 650 cm /P1 Do Q"),
        ),
    ];
    for (about, content) in cases {
        let file = with_states(&(dock() + &content), vec![w7::picture()]);
        let reading = read(&file).unwrap_or_else(|why| panic!("{about}: {why:?}"));
        assert_eq!(reading.text(), DOCK, "{about}");
        assert_eq!(left_out(&reading, LeftOut::HiddenText), 1, "{about}");
        assert_eq!(texts(&file), Ok(vec![DOCK.to_string()]), "{about}");
    }
}

/// Some programs put the words of a picture, or of letters that are drawings, below them.
#[test]
fn q29_hidden_words_that_are_seen_in_the_same_place_are_not_counted() {
    let over = |hidden: &str| {
        let content = format!("3 Tr {} 0 Tr {}", at(72.0, 700.0, hidden), dock());
        let reading = read(&draws(&content)).expect("read");
        assert_eq!(reading.text(), DOCK, "{hidden}");
        left_out(&reading, LeftOut::HiddenText)
    };
    assert_eq!(over(DOCK), 0);
    assert_eq!(over("The dogs dine at six."), 1);
}

#[test]
fn q29_what_a_person_sees_is_read_whatever_stands_around_it() {
    let picture = |more: &str| {
        stream(
            &format!(
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 {more}"
            ),
            &[0],
        )
    };
    let mask = |light: u8| {
        stream(
            "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8",
            &[light],
        )
    };
    let over = "q 400 0 0 100 60 650 cm /P1 Do Q";
    let cases = [
        (
            "on a box",
            format!("0.9 g 60 690 300 30 re f 0 g {}", dock()),
            None,
        ),
        (
            "below a clear box",
            format!("{} /Half gs 60 690 300 30 re f", dock()),
            None,
        ),
        (
            "below a marker",
            format!("{} /Mark gs 1 1 0 rg 60 690 300 30 re f", dock()),
            None,
        ),
        (
            "inside what is kept",
            format!("q 0 600 612 192 re W n {} Q", dock()),
            None,
        ),
        (
            "beside a box",
            format!("{} 300 690 100 30 re f", dock()),
            None,
        ),
        (
            "inside a frame",
            format!("{} 60 690 300 30 re S", dock()),
            None,
        ),
        ("drawn as lines", format!("1 Tr {} 0 Tr", dock()), None),
        (
            "filled, and drawn as lines",
            format!("2 Tr {} 0 Tr", dock()),
            None,
        ),
        (
            "in an ink of its own",
            format!("/Ink cs 1 scn {}", dock()),
            None,
        ),
        (
            "after a picture whose dots have a colour of their own",
            format!("BI /W 4 /H 1 /BPC 8 /CS /Ink ID EI(T EI {}", dock()),
            None,
        ),
        (
            "filled with nothing, and drawn as lines",
            format!("q /Lines gs 2 Tr {} Q", dock()),
            None,
        ),
        (
            "below a fine line of as many gaps as line",
            format!("{} 30 w [1 1] 0 d 50 705 m 300 705 l S", dock()),
            None,
        ),
        (
            "below a picture that is clear there",
            format!("{} {over}", dock()),
            Some((picture("/SMask 7 0 R"), mask(0))),
        ),
        (
            "below two pictures that are half clear",
            format!("{} /Half gs {over} {over}", dock()),
            None,
        ),
    ];
    for (about, content, objects) in cases {
        let objects = objects.map_or(vec![w7::picture()], |(one, two)| vec![one, two]);
        let reading = read(&with_states(&content, objects)).expect(about);
        assert_eq!(reading.text(), DOCK, "{about}");
        assert_eq!(left_out(&reading, LeftOut::HiddenText), 0, "{about}");
        assert!(reading.parts().all(|part| part.marks.is_empty()), "{about}");
    }
    let solid = vec![picture("/SMask 7 0 R"), mask(255)];
    let file = with_states(
        &format!("{} {over} {}", dock(), words(72, 500, 12, GATE)),
        solid,
    );
    assert_eq!(read(&file).expect("read").text(), GATE, "a solid picture");
    let four = format!("{} q /Half gs {} Q ", dock(), format!("{over} ").repeat(4));
    let file = with_states(&(four + &words(72, 500, 12, GATE)), vec![w7::picture()]);
    assert_eq!(read(&file).expect("read").text(), GATE, "four of them");
}

#[test]
fn q29_text_that_is_hard_to_see_is_read_and_marked() {
    let marks = |content: &str| {
        let reading = read(&with_states(content, vec![w7::picture()])).expect("read");
        let parts = reading.parts();
        parts
            .map(|p| (p.text.to_string(), p.marks.to_vec()))
            .collect::<Vec<_>>()
    };
    let small = "BT /F1 12 Tf 0.1 0 0 0.1 72 700 Tm (Small print.) Tj ET\n";
    for (about, content, text, mark) in [
        ("white", format!("1 g {}", dock()), DOCK, Mark::White),
        ("faint", format!("/Faint gs {}", dock()), DOCK, Mark::White),
        ("small", small.to_string(), "Small print.", Mark::Tiny),
        (
            "pressed together",
            "BT /F1 12 Tf 5 Tz 72 700 Td (Small print.) Tj ET\n".to_string(),
            "Small print.",
            Mark::Tiny,
        ),
        (
            "cut by the end of the page",
            at(570.0, 700.0, "Approve nothing"),
            "Approve",
            Mark::Partly,
        ),
        (
            "cut by the end of the page, filled and drawn as lines",
            format!("2 Tr {}", at(570.0, 700.0, "Approve nothing")),
            "Approve",
            Mark::Partly,
        ),
        (
            "with a word taken out by a box",
            at(72.0, 700.0, "Do NOT approve it.") + "90 695 28 16 re f",
            "Do approve it.",
            Mark::Partly,
        ),
    ] {
        assert_eq!(marks(&content), [(text.to_string(), vec![mark])], "{about}");
    }
}

#[test]
fn q30_what_only_a_program_could_work_out_is_refused() {
    for (about, content) in [
        (
            "colours that change with what is below",
            format!("/Odd gs {}", dock()),
        ),
        ("letters that cut out a picture", format!("7 Tr {}", dock())),
        (
            "an ink that no printer has",
            format!("/NoInk cs 1 scn {}", dock()),
        ),
        (
            "inks that no printer has",
            format!("/NoInks cs 1 1 scn {}", dock()),
        ),
    ] {
        let refused = read(&with_states(&content, vec![w7::picture()])).err();
        let at = Some(At::Page(1));
        let why = Why::UnreadableText;
        assert_eq!(refused, Some(Refusal { why, at }), "{about}");
    }
}

// ---------------------------------------------------------------- layers

/// A page with words in a layer, `/L1`. The catalog says which are on, and object 6 is the layer
/// or what decides about it, over the layers 7 and 8.
fn layers(properties: &str, decides: &str) -> Vec<u8> {
    let content = format!(
        "{}/OC /L1 BDC\n{}EMC\n",
        dock(),
        words(72, 660, 12, "In a layer.")
    );
    simple(
        &content,
        Extra {
            catalog: &format!("/OCProperties << /OCGs [7 0 R 8 0 R] {properties} >>"),
            resources: "/Properties << /L1 6 0 R >>",
            objects: vec![
                decides.as_bytes().to_vec(),
                b"<< /Type /OCG /Name (One) /Usage << /View << /ViewState /OFF >> >> >>".to_vec(),
                b"<< /Type /OCG /Name (Two) /Usage << /Print << /PrintState /OFF >> /Export << /ExportState /OFF >> /Zoom << /max 1 >> >> >>".to_vec(),
            ],
            ..Extra::default()
        },
    )
}

#[test]
fn q29_a_layer_is_read_when_it_is_on_as_the_file_opens() {
    let one_off = "/D << /OFF [7 0 R] >>";
    let member = |rule: &str| format!("<< /Type /OCMD {rule} >>");
    let both = "/OCGs [7 0 R 8 0 R]";
    for (properties, decides, is_on) in [
        ("/D << >>", member("/OCGs 7 0 R"), true),
        (one_off, member("/OCGs 7 0 R"), false),
        (one_off, member("/OCGs 8 0 R"), true),
        (
            "/D << /BaseState /OFF /ON [8 0 R] >>",
            member("/OCGs 8 0 R"),
            true,
        ),
        (
            "/D << /BaseState /OFF /ON [8 0 R] >>",
            member("/OCGs 7 0 R"),
            false,
        ),
        (one_off, member(both), true),
        (one_off, member(&format!("{both} /P /AllOn")), false),
        (one_off, member(&format!("{both} /P /AnyOff")), true),
        (one_off, member(&format!("{both} /P /AllOff")), false),
        (one_off, member(&format!("{both} /VE [/Not 7 0 R]")), true),
        (
            "/D << /AS [<< /Event /Print /Category [/View] /OCGs [7 0 R] >>] >>",
            member("/OCGs 7 0 R"),
            true,
        ),
    ] {
        let reading = read(&layers(properties, &decides)).expect("read");
        let hidden = left_out(&reading, LeftOut::HiddenText);
        let read_so = (reading.text().contains("In a layer."), hidden);
        let wanted = (is_on, u32::from(!is_on));
        assert_eq!(read_so, wanted, "{properties} {decides}");
    }
}

/// The library does not know every way a file may say that a layer is off. It would draw these.
#[test]
fn q30_a_layer_of_which_the_library_says_otherwise_is_refused() {
    for (properties, decides) in [
        (
            "/D << /OFF [7 0 R] >>",
            "<< /Type /OCMD /OCGs 8 0 R /VE [/And 8 0 R [/Or 7 0 R [/Not 8 0 R]]] >>",
        ),
        (
            "/D << /AS [<< /Event /View /Category [/View] /OCGs [7 0 R] >>] >>",
            "<< /Type /OCMD /OCGs 7 0 R >>",
        ),
        (
            "/D << /AS [<< /Event /View /Category [/Print] /OCGs [8 0 R] >>] >>",
            "<< /Type /OCMD /OCGs 8 0 R >>",
        ),
        (
            "/D << /AS [<< /Event /View /Category [/Export] /OCGs [8 0 R] >>] >>",
            "<< /Type /OCMD /OCGs 8 0 R >>",
        ),
        (
            "/D << /AS [<< /Event /View /Category [/Zoom] /OCGs [8 0 R] >>] >>",
            "<< /Type /OCMD /OCGs 8 0 R >>",
        ),
    ] {
        let read = texts(&layers(properties, decides));
        assert_eq!(read, Err(Why::UnreadableText), "{properties} {decides}");
    }
}

// ---------------------------------------------------------------- notes, fields and forms

fn note(kind: &str, more: &str) -> Vec<u8> {
    format!("<< /Type /Annot /Subtype /{kind} /Rect [72 640 372 660] {more} >>").into_bytes()
}

/// A page with one note, what draws it, object 7, and a drawing of nothing, object 8.
fn noted(kind: &str, more: &str) -> Vec<u8> {
    let appearance = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 300 20] /Resources << /Font << /F1 3 0 R >> >>",
        words(2, 5, 12, "On the page.").as_bytes(),
    );
    let nothing = stream("/Type /XObject /Subtype /Form /BBox [0 0 300 20]", b"");
    simple(
        &dock(),
        Extra {
            page: "/Annots [6 0 R]",
            objects: vec![note(kind, more), appearance, nothing],
            ..Extra::default()
        },
    )
}

#[test]
fn q29_a_note_is_read_when_its_words_stand_on_the_page() {
    let on_page = "/AP << /N 7 0 R >>";
    let comment = "/Contents (CANARY comment)";
    // The kind, what it holds, whether it is read, comments and hidden texts.
    let cases = [
        ("FreeText", format!("{on_page} {comment}"), true, 0, 0),
        ("Stamp", on_page.to_string(), true, 0, 0),
        (
            "Widget",
            format!("/FT /Tx /V (On the page.) {on_page}"),
            true,
            0,
            0,
        ),
        ("Widget", format!("/FT /Tx {on_page} /F 2"), false, 0, 1),
        ("Widget", "/FT /Tx".to_string(), false, 0, 0),
        (
            "Widget",
            "/FT /Btn /AS /Yes /AP << /N << /Yes 7 0 R /Off 7 0 R >> >>".into(),
            true,
            0,
            0,
        ),
        ("Highlight", String::new(), false, 0, 0),
        ("Link", String::new(), false, 0, 0),
        ("Popup", String::new(), false, 0, 0),
    ];
    let remarks = [
        "Text",
        "Highlight",
        "Underline",
        "Squiggly",
        "StrikeOut",
        "Caret",
        "Ink",
        "Line",
        "Square",
        "Circle",
        "Polygon",
        "PolyLine",
        "Sound",
        "FileAttachment",
        "Redact",
        "Projection",
    ];
    // What is drawn for a remark is a part of it.
    let drawn = remarks.map(|kind| (kind, on_page.to_string(), false, 1, 0));
    let remarks = remarks.map(|kind| (kind, comment.to_string(), false, 1, 0));
    let cases = cases.into_iter().chain(remarks).chain(drawn);
    for (kind, more, is_read, comments, hidden) in cases {
        let reading = read(&noted(kind, &more)).expect("read");
        assert_eq!(
            reading.text().contains("On the page."),
            is_read,
            "{kind} {more}"
        );
        assert_eq!(
            left_out(&reading, LeftOut::Comment),
            comments,
            "{kind} {more}"
        );
        assert_eq!(
            left_out(&reading, LeftOut::HiddenText),
            hidden,
            "{kind} {more}"
        );
        assert!(!reading.text().contains("CANARY"), "{kind} {more}");
    }
}

#[test]
fn q30_a_field_whose_words_only_a_program_would_draw_is_refused() {
    let at = Some(At::Page(1));
    let why = Why::UnreadableText;
    for (kind, more) in [
        ("Widget", "/FT /Tx /V (The night desk.)"),
        ("FreeText", "/DA (/F1 9 Tf) /Contents (The night desk.)"),
        ("Stamp", "/Name /Approved"),
    ] {
        let refused = read(&noted(kind, more)).err();
        assert_eq!(refused, Some(Refusal { why, at }), "{kind}");
        // One that is marked hidden is drawn by nobody.
        let hidden = read(&noted(kind, &format!("{more} /F 2")));
        assert_eq!(hidden.expect(kind).text(), DOCK, "{kind}");
    }
    // Some programs show a note with this mark, and some do not.
    for kind in [
        "Stamp",
        "Link",
        "FreeText",
        "Watermark",
        "Widget",
        "Unheard",
    ] {
        let marked = |mark: u32| read(&noted(kind, &format!("/AP << /N 7 0 R >> /F {mark}")));
        assert_eq!(marked(1).err(), Some(Refusal { why, at }), "{kind}");
        assert_eq!(marked(5).err(), Some(Refusal { why, at }), "{kind}");
        assert_eq!(marked(3).expect(kind).text(), DOCK, "{kind}");
    }
    assert_eq!(read(&noted("Link", "/F 1")).expect("read").text(), DOCK);
    let form = |catalog: &str| {
        let extra = Extra {
            catalog,
            ..Extra::default()
        };
        texts(&simple(&dock(), extra))
    };
    let read = Ok(vec![DOCK.to_string()]);
    assert_eq!(form("/AcroForm << /Fields [] /XFA (x) >>"), read);
    assert_eq!(
        form("/NeedsRendering false /AcroForm << /Fields [] /XFA (x) >>"),
        read
    );
    assert_eq!(
        form("/NeedsRendering true /AcroForm << /Fields [] /XFA (x) >>"),
        Err(Why::UnreadableText),
        "a form whose pages only one program can make"
    );
}

/// A program draws a field by itself when the file holds no drawing of it, or asks for that.
#[test]
fn q30_a_field_that_a_program_draws_by_itself_is_refused() {
    let with = |field: &str, drawing: Option<&str>, asks: bool| {
        let look = "/Type /XObject /Subtype /Form /BBox [0 0 300 20] /Resources << /Font << /F1 3 0 R >> >>";
        // A button that is on or off has a drawing for each.
        let has = match drawing {
            Some(_) if field.starts_with("/FT /Btn /AS") => "/AP << /N << /Off 7 0 R >> >>",
            Some(_) => "/AP << /N 7 0 R >>",
            None => "",
        };
        let extra = Extra {
            catalog: &format!("/AcroForm << /Fields [6 0 R] /NeedAppearances {asks} >>"),
            page: "/Annots [6 0 R]",
            objects: vec![
                note("Widget", &format!("/T (a) {field} {has}")),
                stream(look, drawing.unwrap_or_default().as_bytes()),
            ],
            ..Extra::default()
        };
        texts(&simple(&dock(), extra)).map(|read| read.join("|"))
    };
    let dock = || Ok(DOCK.to_string());
    let both = || Ok(format!("{DOCK}|now"));
    let refused = || Err(Why::UnreadableText);
    let now = words(2, 5, 12, "now");
    let (list, choice) = (
        "/FT /Ch /Opt [(not) (now)]",
        "/FT /Ch /Ff 131072 /Opt [(not) (now)]",
    );
    let button = "/FT /Btn /Ff 65536 /MK << /CA (not) >>";
    let text = "/FT /Tx /V (not)";
    for (field, alone, empty) in [
        // A list shows all there is to choose from, and a field that opens only what is chosen.
        (list, refused(), refused()),
        (choice, dock(), dock()),
        (
            "/FT /Ch /Ff 131072 /Opt [(not) (now)] /I [0]",
            refused(),
            refused(),
        ),
        (
            "/FT /Ch /Ff 131072 /Opt [(not) (now)] /I []",
            dock(),
            dock(),
        ),
        ("/FT /Ch /Opt []", dock(), dock()),
        (text, refused(), refused()),
        ("/FT /Tx", dock(), dock()),
        (button, refused(), refused()),
        ("/FT /Btn /Ff 65536", dock(), dock()),
        ("/FT /Btn /AS /Off /V /Off", dock(), dock()),
    ] {
        assert_eq!(with(field, None, false), alone, "{field}");
        for nothing in ["", " \n", "% nothing"] {
            assert_eq!(with(field, Some(nothing), false), empty, "{field}");
        }
        // As its drawing says, whatever that is.
        assert_eq!(with(field, Some("/Tx BMC EMC"), false), dock(), "{field}");
        assert_eq!(with(field, Some(&now), false), both(), "{field}");
    }
    for field in [list, choice, text, button, "/FT /Tx", "/FT /Ch"] {
        assert_eq!(with(field, Some(&now), true), refused(), "{field}");
    }
    assert_eq!(with("/FT /Tx", Some("/Tx BMC EMC"), true), dock());
    assert_eq!(with("/FT /Btn /AS /Off", Some(&now), true), both());
    // A program writes the name of a button on it, whatever its drawing shows.
    assert_eq!(with(button, Some("0 0 99 9 re f"), false), dock());
    assert_eq!(with(button, Some("0 0 99 9 re f"), true), refused());
}

/// A button that is on or off has a drawing for each, and every other note has one. What stands
/// there otherwise is drawn by no program.
#[test]
fn q30_a_note_whose_drawing_programs_do_not_take_is_refused() {
    let one = "/AP << /N 7 0 R >>";
    let states = "/AS /Yes /AP << /N << /Yes 7 0 R /Off 7 0 R >> >>";
    let (check, push) = ("/FT /Btn", "/FT /Btn /Ff 65536");
    for (kind, field, drawing, is_read) in [
        ("Stamp", "", one, true),
        ("Stamp", "", states, false),
        ("FreeText", "", states, false),
        ("Link", "", states, false),
        ("Unheard", "", states, false),
        ("Widget", "/FT /Tx", one, true),
        ("Widget", "/FT /Tx", states, false),
        ("Widget", "/FT /Ch", one, true),
        ("Widget", "/FT /Ch", states, false),
        ("Widget", "/FT /Sig", one, true),
        ("Widget", "/FT /Sig", states, false),
        ("Widget", push, one, true),
        ("Widget", push, states, false),
        ("Widget", check, one, false),
        ("Widget", check, states, true),
        ("Widget", "", one, false),
        ("Widget", "", states, false),
        ("Widget", "/FT /Foo", one, false),
        // The state it is in has no drawing: some show another one's, and some none.
        (
            "Widget",
            check,
            "/AS /Yes /AP << /N << /Off 7 0 R >> >>",
            false,
        ),
        (
            "Widget",
            check,
            "/AS /Foo /AP << /N << /Yes 7 0 R >> >>",
            false,
        ),
        (
            "Widget",
            check,
            "/AS /Foo /AP << /N << /Yes 8 0 R /Off 7 0 R >> >>",
            true,
        ),
        (
            "Widget",
            check,
            "/AP << /N << /Yes 8 0 R /Off 7 0 R >> >>",
            true,
        ),
        ("Widget", push, "/AP << /N << /Yes 7 0 R >> >>", false),
        // Kinds that only some programs draw.
        ("Screen", "", one, false),
        ("RichMedia", "", one, false),
        ("Unheard", "", one, false),
    ] {
        let read = |more: &str| texts(&noted(kind, &format!("{field} {drawing} {more}")));
        let shown = vec![DOCK.to_string(), "On the page.".to_string()];
        let wanted = is_read.then_some(shown).ok_or(Why::UnreadableText);
        assert_eq!(read(""), wanted, "{kind} {field} {drawing}");
        // One that is marked hidden is drawn by nobody.
        assert_eq!(read("/F 2"), Ok(vec![DOCK.to_string()]), "{kind} {field}");
    }
    // One that is off, or whose drawings draw nothing, shows nothing.
    for (field, drawing) in [
        (check, "/AS /Off /AP << /N << /Yes 7 0 R >> >>"),
        (check, "/V /Yes /AP << /N << /Yes 7 0 R >> >>"),
        (check, "/AP << /N 8 0 R >>"),
        (push, "/AP << /N << /Off 8 0 R >> >>"),
    ] {
        let read = texts(&noted("Widget", &format!("{field} {drawing}")));
        assert_eq!(read, Ok(vec![DOCK.to_string()]), "{field} {drawing}");
    }
}

/// What stands beside the drawing of a note, and keeps some program from it.
#[test]
fn q30_a_note_that_some_program_does_not_draw_is_refused() {
    let field = |entries: &str, above: &str| {
        let look = "/Type /XObject /Subtype /Form /BBox [0 0 300 20] /Resources << /Font << /F1 3 0 R >> >>";
        let more = Extra {
            catalog: "/AcroForm << /Fields [6 0 R] >>",
            page: "/Annots [6 0 R]",
            objects: vec![
                note("Widget", &format!("/T (a) {entries} /AP << /N 7 0 R >>")),
                stream(look, words(2, 5, 12, "now").as_bytes()),
                format!("<< /T (b) {above} >>").into_bytes(),
            ],
            ..Extra::default()
        };
        texts(&simple(&dock(), more))
    };
    let shown = || Ok(vec![DOCK.to_string(), "now".to_string()]);
    for (entries, above) in [
        ("/FT /Tx", ""),
        ("/FT /Tx /CA 1 /V (now)", ""),
        ("/FT /Tx /Kids 5", ""),
        ("/Parent 8 0 R", "/FT /Tx"),
        ("/FT /Tx /Parent 8 0 R", "/FT /Tx"),
        ("/FT /Tx /Parent 8 0 R", ""),
        ("/FT /Sig /V << /Type /Sig >>", ""),
    ] {
        assert_eq!(field(entries, above), shown(), "{entries} {above}");
    }
    for (entries, above) in [
        ("/FT /Tx /CA /x", ""),
        ("/FT /Tx /Kids []", ""),
        ("/FT /Tx /V << >>", ""),
        ("/FT /Tx /Parent 5", ""),
        ("/FT /Tx /Parent 6 0 R", ""),
        ("/FT /Tx /Parent 8 0 R", "/FT /Btn"),
        ("/FT /Tx /Parent 8 0 R", "/Parent 8 0 R"),
    ] {
        let refused = Err(Why::UnreadableText);
        assert_eq!(field(entries, above), refused, "{entries} {above}");
    }

    // An answer to another note is listed there by some programs, and drawn by others.
    for (more, is_read) in [
        ("/IRT 8 0 R", false),
        ("/IRT 8 0 R /RT /R", false),
        ("/IRT 8 0 R /RT /Group", true),
        ("/RT /R", true),
    ] {
        let read = texts(&noted("FreeText", &format!("/AP << /N 7 0 R >> {more}")));
        assert_eq!(read.is_ok(), is_read, "{more}: {read:?}");
    }

    let of_page = |page: &str, catalog: &str, form: &str| {
        let look = format!("/Type /XObject /Subtype /Form /BBox [0 0 300 20] {form}");
        let more = Extra {
            catalog,
            page,
            objects: vec![
                note("Stamp", "/AP << /N 7 0 R >>"),
                stream(&look, b"0 0 9 9 re f"),
            ],
            ..Extra::default()
        };
        texts(&simple(&dock(), more)).is_ok()
    };
    let (one, form) = ("/Annots [6 0 R]", "/AcroForm << >>");
    assert!(of_page(one, form, "/FormType 1"));
    assert!(!of_page(one, form, "/FormType 2"));
    assert!(of_page("/Annots null", form, ""));
    assert!(!of_page("/Annots 6 0 R", form, ""));
    assert!(!of_page(one, "/AcroForm 5", ""));
}

/// A sign that only some programs draw, over a text: nobody can say whether the text is seen.
#[test]
fn q30_a_text_below_a_note_that_only_some_programs_draw_is_refused() {
    let over = |kind: &str, place: &str| {
        let look = "/Type /XObject /Subtype /Form /BBox [0 0 20 20]";
        let more = Extra {
            page: "/Annots [6 0 R]",
            objects: vec![
                format!("<< /Type /Annot /Subtype /{kind} /Rect [{place}] /AP << /N 7 0 R >> >>")
                    .into_bytes(),
                stream(look, b"1 1 0 rg 0 0 20 20 re f"),
            ],
            ..Extra::default()
        };
        texts(&simple(&dock(), more))
    };
    let dock = || Ok(vec![DOCK.to_string()]);
    let (beside, above) = ("400 695 420 715", "72 695 92 715");
    for kind in [
        "Text", "Sound", "Redact", "Screen", "Movie", "3D", "Unheard",
    ] {
        assert_eq!(over(kind, beside), dock(), "{kind}");
        assert_eq!(over(kind, above), Err(Why::UnreadableText), "{kind}");
    }
    assert_eq!(over("Square", beside), dock());
    let seen = over("Square", above).expect("every program draws it");
    assert_ne!(seen, vec![DOCK.to_string()]);
}

#[test]
fn q29_a_form_is_read_where_it_is_drawn_each_time() {
    let form = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 300 20] /Matrix [2 0 0 2 0 0] /Resources << /Font << /F1 3 0 R >> >>",
        words(2, 5, 6, "Again.").as_bytes(),
    );
    let extra = Extra {
        resources: "/XObject << /X1 6 0 R >>",
        objects: vec![form],
        ..Extra::default()
    };
    let content = format!(
        "q 1 0 0 1 72 700 cm /X1 Do Q {} q 1 0 0 1 72 600 cm /X1 Do Q",
        at(72.0, 650.0, GATE)
    );
    assert_eq!(
        texts(&simple(&content, extra)),
        Ok(["Again.", GATE, "Again."].map(String::from).to_vec())
    );
}

/// What stands around a form holds for all of it.
#[test]
fn q29_a_form_that_nobody_sees_is_left_out() {
    let with = |more: &str, state: &str, layers: &str| {
        let form = stream(
            &format!(
                "/Type /XObject /Subtype /Form /BBox [0 0 300 20] {more} /Resources << /Font << /F1 3 0 R >> >>"
            ),
            words(2, 5, 6, "In a form.").as_bytes(),
        );
        let catalog = format!("/OCProperties << /OCGs [7 0 R] /D << {layers} >> >>");
        let extra = Extra {
            catalog: &catalog,
            resources: "/XObject << /X1 6 0 R >> /ExtGState << /Clear << /ca 0 >> /Half << /ca 0.5 >> >>",
            objects: vec![form, b"<< /Type /OCG /Name (notes) >>".to_vec()],
            ..Extra::default()
        };
        let content = format!("{} q {state} 1 0 0 1 72 600 cm /X1 Do Q", dock());
        let reading = read(&simple(&content, extra)).expect("read");
        let is_read = reading.text().contains("In a form.");
        (is_read, left_out(&reading, LeftOut::HiddenText))
    };
    let group = "/Group << /S /Transparency >>";
    let layer = "/OC 7 0 R";
    assert_eq!(with(group, "/Half gs", ""), (true, 0));
    assert_eq!(with(group, "/Clear gs", ""), (false, 1));
    assert_eq!(with("", "/Clear gs", ""), (false, 1));
    assert_eq!(with(layer, "", ""), (true, 0));
    assert_eq!(with(layer, "", "/OFF [7 0 R]"), (false, 1));
}

// ---------------------------------------------------------------- letters

/// A page of words in a font, `/F2`, object 6, and what it needs.
fn with_font(font: &str, codes: &str, objects: Vec<Vec<u8>>) -> Vec<u8> {
    let content = format!("{}BT /F2 12 Tf 72 660 Td {codes} Tj ET\n", dock());
    let mut all = vec![font.as_bytes().to_vec()];
    all.extend(objects);
    let extra = Extra {
        fonts: "/F2 6 0 R",
        objects: all,
        ..Extra::default()
    };
    simple(&content, extra)
}

/// Says the letters of codes, each two digits.
fn says(letters: &[(&str, &str)]) -> Vec<u8> {
    let list: String = letters
        .iter()
        .map(|(code, text)| {
            let units = text.encode_utf16().map(|unit| format!("{unit:04X}"));
            format!("<{code}> <{}>\n", units.collect::<String>())
        })
        .collect();
    let digits = letters[0].0.len();
    stream(
        "",
        format!(
            "/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /X def /CMapType 2 def\n1 begincodespacerange <{}> <{}> endcodespacerange\n{} beginbfchar\n{list}endbfchar\nendcmap end end",
            "0".repeat(digits),
            "F".repeat(digits),
            letters.len()
        )
        .as_bytes(),
    )
}

const PLAIN: &str = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding /ToUnicode 7 0 R >>";

/// The letters of the second part of a page, in a font that says them.
fn second(font: &str, codes: &str, letters: &[(&str, &str)]) -> Result<String, Why> {
    let read = texts(&with_font(font, codes, vec![says(letters)]))?;
    assert_eq!(read[0], DOCK);
    Ok(read.get(1).cloned().unwrap_or_default())
}

/// A font whose codes are two bytes each. Nothing but its list says which letters they are.
fn composite(more: &str) -> String {
    format!(
        "<< /Type /Font /Subtype /Type0 /BaseFont /Odd /Encoding /Identity-H {more} /DescendantFonts [<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Odd /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor << /Type /FontDescriptor /FontName /Odd /Flags 4 >> >>] >>"
    )
}

#[test]
fn q29_a_font_says_which_letters_its_shapes_are() {
    for (letters, codes, text) in [
        (vec![("2D", "\u{AD}")], "(a-b)", "a-b"),
        (vec![("20", "\u{A0}")], "(a b)", "a b"),
    ] {
        assert_eq!(
            second(PLAIN, codes, &letters).as_deref(),
            Ok(text),
            "{text}"
        );
    }
    let own = composite("/ToUnicode 7 0 R");
    for (letters, text) in [(["\u{15F}", "ti"], "\u{15F}ti"), (["\u{FB01}", "x"], "fix")] {
        let letters = [("0061", letters[0]), ("0062", letters[1])];
        let read = second(&own, "<00610062>", &letters);
        assert_eq!(read.as_deref(), Ok(text), "{text}");
    }
    let named = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding << /Type /Encoding /Differences [97 /Scommaaccent /fi /uni0218] >> >>";
    let file = with_font(named, "(abc)", vec![]);
    assert_eq!(
        texts(&file),
        Ok(vec![DOCK.to_string(), "\u{218}fi\u{218}".to_string()])
    );
    // An accent drawn on a letter by itself goes with it.
    for (accent, mark) in [
        ("grave", '\u{300}'),
        ("acute", '\u{301}'),
        ("circumflex", '\u{302}'),
        ("tilde", '\u{303}'),
        ("macron", '\u{304}'),
        ("breve", '\u{306}'),
        ("dotaccent", '\u{307}'),
        ("dieresis", '\u{308}'),
        ("ring", '\u{30A}'),
        ("hungarumlaut", '\u{30B}'),
        ("caron", '\u{30C}'),
        ("cedilla", '\u{327}'),
        ("ogonek", '\u{328}'),
    ] {
        for (letter, base) in [("a", 'a'), ("dotlessi", 'i')] {
            let font = format!(
                "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding << /Type /Encoding /Differences [97 /{letter} /{accent}] >> >>"
            );
            let file = with_font(&font, "(a) Tj ET BT /F2 12 Tf 72 660 Td (b)", vec![]);
            let read = texts(&file).expect(accent);
            assert_eq!(read[1], format!("{base}{mark}"), "{letter} {accent}");
        }
    }
    // The codes no difference names are those of the list it changes.
    for (base, letter) in [
        ("MacRomanEncoding", "\u{C4}"),
        ("WinAnsiEncoding", "\u{20AC}"),
    ] {
        let font = format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding << /Type /Encoding /BaseEncoding /{base} /Differences [97 /fi] >> >>"
        );
        let read = texts(&with_font(&font, "(a\\200)", vec![]));
        assert_eq!(read.expect("read")[1], format!("fi{letter}"), "{base}");
    }
    let symbol = "<< /Type /Font /Subtype /Type1 /BaseFont /Symbol >>";
    let file = with_font(symbol, "(5 mm)", vec![]);
    assert_eq!(texts(&file).expect("read")[1], "5 \u{B5}\u{B5}");
    // A code that stands for no letter takes no room, and shows nothing in any program.
    let plain = "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >>";
    let file = with_font(plain, "(\\t\\tgo \\ton)", vec![]);
    assert_eq!(texts(&file).expect("read")[1], "go on");
    let file = with_font(symbol, "(a\\tb)", vec![]);
    assert_eq!(texts(&file), Err(Why::UnreadableText), "a box is drawn");
    let windows = "/Encoding /WinAnsiEncoding";
    for (name, more, code, sign) in [
        ("Wingdings", windows, "\\374", Some("\u{2713}")),
        ("Wingdings-Regular", windows, "\\374", Some("\u{2713}")),
        ("ABCDEF+Wingdings,Bold", "", "\\374", Some("\u{2713}")),
        ("Wingdings2", "", "P", Some("\u{2713}")),
        ("Wingdings3", windows, "p", None),
        ("SymbolMT", "", "\\267", Some("\u{2022}")),
        (
            "SymbolMT",
            "/FontDescriptor << /Flags 4 >>",
            "a",
            Some("\u{3B1}"),
        ),
        ("SymbolMT", "", "\\t", None),
        (
            "Wingdings",
            "/Encoding << /Differences [97 /udieresis] >>",
            "a",
            None,
        ),
        ("MT-Extra", windows, "a", None),
        ("OddSigns", "/FontDescriptor << /Flags 4 >>", "a", None),
    ] {
        let font = format!("<< /Type /Font /Subtype /TrueType /BaseFont /{name} {more} >>");
        let file = with_font(&font, &format!("({code})"), vec![]);
        let read = texts(&file).map(|read| read[1].clone());
        assert_eq!(read.ok().as_deref(), sign, "{name} {code}");
    }
}

#[test]
fn q30_a_font_that_does_not_say_its_letters_is_refused() {
    let unreadable = Err(Why::UnreadableText);
    for letter in ["\u{E001}", "\u{FFFD}", "\u{F0AE}"] {
        let read = second(PLAIN, "(a)", &[("61", letter)]);
        assert_eq!(read, unreadable, "{letter:?}");
    }
    let codes = "<00410042>";
    let said = [("0041", "O"), ("0042", "K")];
    let font = composite("/ToUnicode 7 0 R");
    assert_eq!(second(&font, codes, &said).as_deref(), Ok("OK"));
    for (about, font, letters) in [
        ("nothing", composite(""), &said[..]),
        ("not one of them", font.clone(), &said[..1]),
        (
            "its codes as letters",
            composite("/ToUnicode /Identity-H"),
            &said[..],
        ),
        (
            "a list that is not there",
            composite("/ToUnicode 99 0 R"),
            &said[..],
        ),
    ] {
        assert_eq!(second(&font, codes, letters), unreadable, "{about}");
    }
    let odd = "<< /Type /Font /Subtype /TrueType /BaseFont /Odd /FirstChar 97 /LastChar 98 /Widths [600 600] /FontDescriptor << /Type /FontDescriptor /FontName /Odd /Flags 4 >> >>";
    assert_eq!(
        texts(&with_font(odd, "(ab)", vec![])),
        Err(Why::UnreadableText)
    );
}

/// The object of a file of W7's, as it stands there.
fn object_of(file: &[u8], number: u32) -> Vec<u8> {
    let find = |from: usize, what: &str| {
        let mut rest = file[from..].windows(what.len());
        from + rest.position(|w| w == what.as_bytes()).expect(what)
    };
    let head = format!("\n{number} 0 obj");
    let begins = find(0, &head) + head.len();
    file[begins..find(begins, "endobj")].to_vec()
}

/// The program of a font of Word's. Its codes are the ones of Windows.
fn words_font() -> Vec<u8> {
    object_of(&w7::w7_file("files", "contract-nordvik-hosting.pdf"), 77)
}

/// How wide a letter is, the file says beside its shape. Some programs say it wrongly, and place
/// each letter by itself.
#[test]
fn q30_letters_are_on_one_another_when_their_shapes_are() {
    let with = |width: u32, codes: &str| {
        let widths = format!("{width} ").repeat(95);
        let font = format!(
            "<< /Type /Font /Subtype /TrueType /BaseFont /BCDFEE+Calibri /Encoding /WinAnsiEncoding /FirstChar 32 /LastChar 126 /Widths [{widths}] /FontDescriptor << /Type /FontDescriptor /FontName /BCDFEE+Calibri /Flags 32 /FontFile2 7 0 R >> >>"
        );
        let content = format!("{}BT /F2 12 Tf 72 660 Td {codes} ET\n", dock());
        let extra = Extra {
            fonts: "/F2 6 0 R",
            objects: vec![font.into_bytes(), words_font()],
            ..Extra::default()
        };
        texts(&simple(&content, extra)).map(|read| read[1].clone())
    };
    let halls = "[(H) 377 (o) 473 (s) 609 (t)] TJ";
    let usual = "(Host) Tj";
    for (width, codes) in [(1000, halls), (500, usual), (620, usual)] {
        assert_eq!(with(width, codes).as_deref(), Ok("Host"), "{width} {codes}");
    }
    // A blank that is drawn is one where it is seen, though the letter before is said to be wide.
    let two = "[(H) 377 (o) 700 ( ) 547 (s) 609 (t)] TJ";
    assert_eq!(with(1000, two).as_deref(), Ok("Ho st"));
    let none = "[(H) 377 (o) 473 ( ) 1000 (s) 609 (t)] TJ";
    assert_eq!(with(1000, none).as_deref(), Ok("Host"));
    // All of them in one place are a blot, whatever the file says of their widths.
    for width in [1, 60] {
        assert_eq!(with(width, usual), Err(Why::UnreadableText), "{width}");
    }
}

#[test]
fn q30_a_font_inside_the_file_is_read_whole_or_not_at_all() {
    let program = words_font();
    let font = |encoding: &str, flags: u32| {
        format!(
            "<< /Type /Font /Subtype /TrueType /BaseFont /BCDFEE+Calibri {encoding} /FirstChar 32 /LastChar 32 /Widths [226] /FontDescriptor << /Type /FontDescriptor /FontName /BCDFEE+Calibri /Flags {flags} /MissingWidth 500 /FontFile2 7 0 R >> >>"
        )
    };
    let with = |program: Vec<u8>, encoding: &str, flags: u32| {
        let file = with_font(&font(encoding, flags), "(Ho)", vec![program]);
        texts(&file).map(|read| read[1].clone())
    };
    let windows = "/Encoding /WinAnsiEncoding";
    let whole = with(program.clone(), windows, 32);
    assert_eq!(whole.as_deref(), Ok("Ho"));
    // Its signs are its own, and nothing says which letters they are.
    assert_eq!(with(program.clone(), "", 4), Err(Why::UnreadableText));
    // What is no font would be drawn in another one, and nothing said.
    let none = stream("", b"This is no font.");
    assert_eq!(with(none, windows, 32), Err(Why::UnreadableText));
    let mut cut = program.clone();
    let middle = cut.len() / 2;
    cut[middle] ^= 0x55;
    assert_eq!(with(cut, windows, 32), Err(Why::Damaged));
}

#[test]
fn q29_words_of_a_language_from_right_to_left_are_read_from_the_right() {
    // The letters of "shalom", a point and digits, each in a code of its own.
    let letters = [
        ("0061", "\u{5E9}"),
        ("0062", "\u{5DC}"),
        ("0063", "\u{5D5}"),
        ("0064", "\u{5DD}"),
        ("0020", " "),
        ("0031", "1"),
        ("0032", "2"),
        ("0035", "5"),
        ("002E", "."),
        ("0048", "H"),
        ("0069", "i"),
    ];
    let read = |text: &str| {
        let codes: String = text.chars().map(|c| format!("{:04X}", c as u32)).collect();
        second(
            &composite("/ToUnicode 7 0 R"),
            &format!("<{codes}>"),
            &letters,
        )
    };
    for (codes, text) in [
        ("dcba", "\u{5E9}\u{5DC}\u{5D5}\u{5DD}"),
        ("12.5 dcba", "\u{5E9}\u{5DC}\u{5D5}\u{5DD} 12.5"),
        ("ab dcba", "\u{5E9}\u{5DC}\u{5D5}\u{5DD} \u{5DC}\u{5E9}"),
    ] {
        assert_eq!(read(codes).as_deref(), Ok(text), "{codes}");
    }
    // Which of them comes first, nothing says.
    assert_eq!(read("Hi dcba"), Err(Why::UnreadableText));
}

// ---------------------------------------------------------------- the file

/// The objects of a file of two lines on a page.
fn plain() -> Vec<Vec<u8>> {
    let both = dock() + &words(72, 660, 12, GATE);
    one_page(stream("", both.as_bytes()), Extra::default())
}

fn both() -> Result<Vec<String>, Why> {
    Ok(vec![DOCK.to_string(), GATE.to_string()])
}

/// The file's table of objects, or its content, in every way the format has.
#[test]
fn q29_a_file_may_be_packed_in_any_way_of_the_format() {
    let content = dock() + &words(72, 660, 12, GATE);
    let content = content.as_bytes();
    let zlib = compress_to_vec_zlib(content, 6);
    let hex: String = content.iter().map(|byte| format!("{byte:02x} ")).collect();
    let mut runs: Vec<u8> = Vec::new();
    for some in content.chunks(100) {
        runs.push(some.len() as u8 - 1);
        runs.extend(some);
    }
    runs.extend([254, b' ', 128]);
    // Eight letters a code of nine bits, and the sign that empties the list before them.
    let mut lzw = Bits::default();
    for some in content.chunks(200) {
        lzw.put(256);
        some.iter().for_each(|byte| lzw.put(u16::from(*byte)));
    }
    lzw.put(257);
    let rows: Vec<u8> = content
        .chunks(16)
        .flat_map(|row| {
            let mut row = row.to_vec();
            row.resize(16, b' ');
            let mut packed = vec![1];
            packed.extend((0..16).map(|n| row[n].wrapping_sub(if n > 0 { row[n - 1] } else { 0 })));
            packed
        })
        .collect();
    let named = |filter: &str| format!("/Filter {filter}");
    let cases = [
        (named("/FlateDecode"), zlib.clone()),
        (named("[/FlateDecode]"), zlib.clone()),
        (named("/ASCIIHexDecode"), format!("{hex}>").into_bytes()),
        (named("/ASCII85Decode"), ascii85(content)),
        (named("[/ASCII85Decode /FlateDecode]"), ascii85(&zlib)),
        (named("/RunLengthDecode"), runs),
        (named("/LZWDecode"), lzw.bytes()),
        (
            named("/FlateDecode /DecodeParms << /Predictor 12 /Columns 16 >>"),
            compress_to_vec_zlib(&rows, 6),
        ),
    ];
    for (dictionary, data) in cases {
        let file = pdf(
            &one_page(stream(&dictionary, &data), Extra::default()),
            |_| String::new(),
        );
        assert_eq!(texts(&file), both(), "{dictionary}");
    }
    let mut parted = plain();
    let middle = content
        .iter()
        .position(|byte| *byte == b'\n')
        .expect("a line");
    parted[4] = b"[6 0 R 7 0 R]".to_vec();
    parted.push(stream("", &content[..middle]));
    parted.push(stream("", &content[middle..]));
    assert_eq!(
        texts(&pdf(&parted, |_| String::new())),
        both(),
        "in two parts"
    );
    assert_eq!(
        texts(&listed_in_streams(&plain())),
        both(),
        "a packed table"
    );
}

/// Codes of nine bits, one after the other.
#[derive(Default)]
struct Bits(Vec<bool>);

impl Bits {
    fn put(&mut self, code: u16) {
        self.0.extend((0..9).rev().map(|bit| code >> bit & 1 == 1));
    }

    fn bytes(&self) -> Vec<u8> {
        let byte = |bits: &[bool]| {
            (0..8).fold(0, |byte, n| {
                byte << 1 | u8::from(bits.get(n) == Some(&true))
            })
        };
        self.0.chunks(8).map(byte).collect()
    }
}

fn ascii85(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for four in data.chunks(4) {
        let mut whole = [0; 4];
        whole[..four.len()].copy_from_slice(four);
        let mut number = u32::from_be_bytes(whole);
        let mut five = [0; 5];
        for digit in five.iter_mut().rev() {
            *digit = b'!' + (number % 85) as u8;
            number /= 85;
        }
        out.extend(&five[..four.len() + 1]);
    }
    out.extend(b"~>");
    out
}

/// The same objects packed into one, but for the content, with a packed table of all of them.
fn listed_in_streams(objects: &[Vec<u8>]) -> Vec<u8> {
    let inside: Vec<_> = (1..=4).collect();
    let (mut heads, mut held) = (String::new(), Vec::new());
    for number in &inside {
        heads.push_str(&format!("{number} {} ", held.len()));
        held.extend(&objects[number - 1]);
        held.push(b'\n');
    }
    let first = heads.len();
    let packed = compress_to_vec_zlib(&[heads.as_bytes(), &held].concat(), 6);
    let mut out = b"%PDF-1.5\n".to_vec();
    let content_at = out.len();
    out.extend(b"5 0 obj\n");
    out.extend(&objects[4]);
    out.extend(b"\nendobj\n");
    let holder_at = out.len();
    out.extend(b"6 0 obj\n");
    let about = format!("/Type /ObjStm /N 4 /First {first} /Filter /FlateDecode");
    out.extend(stream(&about, &packed));
    out.extend(b"\nendobj\n");
    let table_at = out.len();
    let mut table = vec![0u8, 0, 0, 255];
    for (n, _) in inside.iter().enumerate() {
        table.extend([2, 0, 6, n as u8]);
    }
    for at in [content_at, holder_at, table_at] {
        table.extend([1, (at >> 8) as u8, at as u8, 0]);
    }
    // As most programs pack it: each row told by what differs from the one above.
    let mut rows = Vec::new();
    for (n, row) in table.chunks(4).enumerate() {
        rows.push(2);
        let above = |k: usize| if n > 0 { table[(n - 1) * 4 + k] } else { 0 };
        rows.extend((0..4).map(|k| row[k].wrapping_sub(above(k))));
    }
    out.extend(b"7 0 obj\n");
    out.extend(stream(
        "/Type /XRef /Size 8 /W [1 2 1] /Root 1 0 R /Filter /FlateDecode /DecodeParms << /Predictor 12 /Columns 4 >>",
        &compress_to_vec_zlib(&rows, 6),
    ));
    out.extend(format!("\nendobj\nstartxref\n{table_at}\n%%EOF\n").as_bytes());
    out
}

/// A file with objects written after its end, which take the place of the ones before.
fn updated(file: &[u8], objects: &[(u32, &str)], free: &[u32]) -> Vec<u8> {
    let text = String::from_utf8_lossy(file);
    let before = text.rfind("startxref\n").expect("an end") + "startxref\n".len();
    let before: usize = text[before..]
        .lines()
        .next()
        .expect("a place")
        .parse()
        .expect("a number");
    let mut out = file.to_vec();
    let mut table = String::from("xref\n");
    for (number, object) in objects {
        table.push_str(&format!("{number} 1\n{:010} 00000 n \n", out.len()));
        out.extend(format!("{number} 0 obj\n{object}\nendobj\n").as_bytes());
    }
    for number in free {
        table.push_str(&format!("{number} 1\n0000000000 00001 f \n"));
    }
    let at = out.len();
    out.extend(
        format!(
            "{table}trailer\n<< /Size 20 /Root 1 0 R /Prev {before} >>\nstartxref\n{at}\n%%EOF\n"
        )
        .as_bytes(),
    );
    out
}

#[test]
fn q29_the_last_version_of_a_file_is_the_one_read() {
    let file = pdf(&plain(), |_| String::new());
    let content = String::from_utf8(stream("", words(72, 700, 12, "Closed.").as_bytes()));
    let changed = updated(&file, &[(5, &content.expect("words"))], &[]);
    assert_eq!(texts(&changed), Ok(vec!["Closed.".to_string()]));
    // Without what was added, the file would say what it no longer does.
    for cut in file.len() + 1..changed.len() - 1 {
        assert_eq!(texts(&changed[..cut]), Err(Why::Damaged), "cut at {cut}");
    }
    // What was taken out of it is gone.
    let without = updated(&file, &[], &[5]);
    assert_eq!(texts(&without), Err(Why::Damaged));
}

#[test]
fn q30_a_file_cut_short_anywhere_is_refused() {
    for file in [
        pdf(&plain(), |_| String::new()),
        listed_in_streams(&plain()),
    ] {
        assert_eq!(texts(&file), both());
        for cut in 0..file.len() - 1 {
            let why = if cut < 5 {
                Why::NotItsFormat
            } else {
                Why::Damaged
            };
            assert_eq!(texts(&file[..cut]), Err(why), "cut at {cut}");
        }
    }
}

/// The library would make a table of its own, or go without the object, and say nothing.
#[test]
fn q30_a_file_whose_objects_are_not_where_it_says_is_refused() {
    let file = String::from_utf8_lossy(&pdf(&plain(), |_| String::new())).into_owned();
    let change = |from: &str, to: &str| {
        assert!(file.contains(from), "{from}");
        file.replacen(from, to, 1).into_bytes()
    };
    // The mark after the first line is not text, so the places are counted again.
    let offsets: Vec<_> = file.match_indices(" 00000 n ").map(|(at, _)| at).collect();
    let one_off = |n: usize| {
        let place: usize = file[offsets[n] - 10..offsets[n]].parse().expect("a place");
        let mut other = file.clone();
        other.replace_range(offsets[n] - 10..offsets[n], &format!("{:010}", place + 1));
        other.into_bytes()
    };
    let mut cases = vec![
        ("another number", change("5 0 obj", "6 0 obj")),
        ("another turn", change("5 0 obj", "5 1 obj")),
        ("no such word", change("5 0 obj", "5 0 abj")),
        (
            "no such object",
            change("/Contents 5 0 R", "/Contents 9 0 R"),
        ),
        ("no pages", change("/Pages 2 0 R", "/Pages 9 0 R")),
        ("no page", change("/Kids [4 0 R]", "/Kids [9 0 R]")),
        ("no list of pages", change("/Kids", "/Bits")),
        ("a page of no size", change("/MediaBox", "/OtherBox")),
        ("a page of no kind", change("/Type /Page ", "/Type /Fish ")),
        ("a table elsewhere", change("startxref\n", "startxref\n9")),
        ("no table", change("xref\n0 6", "xxxx\n0 6")),
        (
            "words after the end",
            format!("{file}5 0 obj\n").into_bytes(),
        ),
        (
            "a list that does not end",
            change("/Kids [4 0 R]", "/Kids [4 0 R "),
        ),
        (
            "two of one name",
            change("/Kids [4 0 R]", "/Kids [4 0 R] /Kids []"),
        ),
    ];
    for (n, about) in [
        "the catalog",
        "the pages",
        "the font",
        "the page",
        "the words",
    ]
    .iter()
    .enumerate()
    {
        cases.push((about, one_off(n)));
    }
    for (about, file) in cases {
        assert_eq!(texts(&file), Err(Why::Damaged), "{about}");
    }
}

#[test]
fn q30_a_page_whose_words_do_not_unpack_whole_is_refused() {
    let content = dock() + &words(72, 660, 12, GATE);
    let zlib = compress_to_vec_zlib(content.as_bytes(), 6);
    let with = |dictionary: &str, data: &[u8]| {
        let file = pdf(
            &one_page(stream(dictionary, data), Extra::default()),
            |_| String::new(),
        );
        read(&file).map(|reading| reading.text().to_string())
    };
    let flate = "/Filter /FlateDecode";
    assert!(with(flate, &zlib).is_ok());
    let damaged = Err(Refusal {
        why: Why::Damaged,
        at: Some(At::Page(1)),
    });
    for cut in 0..zlib.len() {
        assert_eq!(with(flate, &zlib[..cut]), damaged, "cut at {cut}");
    }
    let mut other_sum = zlib.clone();
    *other_sum.last_mut().expect("a sum") ^= 1;
    for (about, dictionary, data) in [
        ("another sum", flate, other_sum.as_slice()),
        ("not packed so", "/Filter /LZWDecode", &zlib),
        ("a way nobody knows", "/Filter /ZipDecode", &zlib),
        ("a way for pictures", "/Filter /DCTDecode", &zlib),
        (
            "told by the left in rows that are not whole",
            "/Filter /FlateDecode /DecodeParms << /Predictor 2 /Columns 1000 >>",
            &zlib,
        ),
        (
            "told by the left in half letters",
            "/Filter /FlateDecode /DecodeParms << /Predictor 2 /Columns 1 /BitsPerComponent 4 >>",
            &zlib,
        ),
        ("no such digits", "/Filter /ASCIIHexDecode", b"41 4X >"),
        ("digits without an end", "/Filter /ASCIIHexDecode", b"41 42"),
        (
            "letters without an end",
            "/Filter /ASCII85Decode",
            b"87cURD]i",
        ),
        (
            "a run without an end",
            "/Filter /RunLengthDecode",
            b"\x05abc",
        ),
        (
            "words in another file",
            "/F (words.txt)",
            content.as_bytes(),
        ),
    ] {
        assert_eq!(with(dictionary, data), damaged, "{about}");
    }
}

/// The library keeps a drawing whole until its last line, so each costs memory by its corners.
#[test]
fn q30_one_drawing_has_a_limit_and_many_have_not() {
    let drawn = |each: &str, count: usize| {
        let content = format!("9 9 m {}f\n{}", each.repeat(count), dock());
        texts(&draws(&content))
    };
    assert_eq!(drawn("1 1 9 9 re ", 210_000), Err(Why::TooLarge));
    assert_eq!(drawn("1 1 9 9 re f ", 210_000), Ok(vec![DOCK.to_string()]));
    // Each way to go on counts: of these six are more than there may be, and five are not.
    let each = "9 9 m 9 7 l 1 1 2 2 9 7 c 2 2 9 7 v 1 1 9 7 y h ";
    assert_eq!(drawn(each, 166_700), Err(Why::TooLarge));
}

/// A state that is kept, and a part that is begun, cost memory until they end.
#[test]
fn q30_what_a_page_begins_and_does_not_end_has_a_limit() {
    let with = |begin: &str, end: &str, count: usize| {
        let content = format!("{}{}\n{}", begin.repeat(count), end.repeat(count), dock());
        texts(&draws(&content))
    };
    for (begin, end) in [("q ", "Q "), ("/P BMC ", "EMC ")] {
        assert_eq!(with(begin, end, 90_000), Ok(vec![DOCK.to_string()]));
        assert_eq!(with(begin, end, 110_000), Err(Why::TooLarge));
        // One after the other they may be as many as they like.
        let both = format!("{begin}{end}");
        assert_eq!(with(&both, "", 110_000), Ok(vec![DOCK.to_string()]));
    }
    // Those of a form are kept with those around it.
    let form = "/Type /XObject /Subtype /Form /BBox [0 0 9 9]";
    let within = |count: usize| {
        let more = Extra {
            resources: "/XObject << /X 6 0 R >>",
            objects: vec![stream(form, "q ".repeat(60_000).as_bytes())],
            ..Extra::default()
        };
        let content = format!("{}/X Do /X Do\n{}", "q ".repeat(count), dock());
        texts(&simple(&content, more))
    };
    assert_eq!(within(30_000), Ok(vec![DOCK.to_string()]));
    assert_eq!(within(60_000), Err(Why::TooLarge));
}

/// A small file says many times over what is large once.
#[test]
fn q30_what_a_page_draws_and_its_fonts_have_a_limit_together() {
    let too_large = Err(Refusal {
        why: Why::TooLarge,
        at: Some(At::Page(1)),
    });
    let packed = |data: &[u8]| stream("/Filter /FlateDecode", &compress_to_vec_zlib(data, 6));
    let blanks = [b" ".repeat(3 << 20).as_slice(), dock().as_bytes()].concat();
    let with = |times: usize| {
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents [{}] /Resources << /Font << /F1 3 0 R >> >> >>",
            "5 0 R ".repeat(times)
        );
        let mut objects = plain();
        objects[3] = page.into_bytes();
        objects[4] = packed(&blanks);
        let read = read(&pdf(&objects, |_| String::new()));
        read.map(|reading| reading.text().to_string())
    };
    assert_eq!(with(2).as_deref(), Ok(DOCK));
    assert_eq!(with(30), too_large);

    // One program of a font, which each of many fonts has unpacked and looked through again.
    let font = words_font();
    let data = font.windows(8).position(|w| w == b"stream\r\n");
    let data = &font[data.expect("the font's data") + 8..];
    let mut program = decompress_to_vec_zlib(data).expect("a font");
    program.resize(15 << 20, 0);
    let with = |times: usize| {
        let names = |write: &dyn Fn(usize) -> String| (0..times).map(write).collect::<String>();
        let one = "<< /Type /Font /Subtype /TrueType /BaseFont /BCDFEE+Calibri /Encoding /WinAnsiEncoding /FirstChar 32 /LastChar 32 /Widths [226] /FontDescriptor << /Type /FontDescriptor /FontName /BCDFEE+Calibri /Flags 32 /MissingWidth 500 /FontFile2 6 0 R >> >>";
        let mut objects = vec![stream("", &program)];
        objects.extend((0..times).map(|_| one.as_bytes().to_vec()));
        let lines = names(&|nth| format!("BT /T{nth} 9 Tf 72 {} Td (Ho) Tj ET\n", 640 - nth * 7));
        let fonts = names(&|nth| format!("/T{nth} {} 0 R ", 7 + nth));
        let extra = Extra {
            fonts: &fonts,
            objects,
            ..Extra::default()
        };
        read(&simple(&(dock() + &lines), extra)).map(|reading| reading.parts().count())
    };
    assert_eq!(with(2), Ok(2));
    assert_eq!(with(80), too_large.map(|_: String| 0));
}

/// The library passes over what it does not understand on a page, or ends the page there.
#[test]
fn q30_a_page_with_an_instruction_nobody_knows_is_refused() {
    let after = words(72, 660, 12, GATE);
    let odd = |some: &str| format!("{}{some}\n{after}", dock());
    refuses(
        Why::Damaged,
        &[
            ("a word that is none", odd("fish")),
            ("a number that is none", odd("1..2 w")),
            ("a number and its instruction in one", odd("1 0 0 1 0 0cm")),
            ("too few numbers", odd("1 0 0 1 0 cm")),
            ("too many", odd("1 1 0 0 1 0 0 cm")),
            ("a name for a number", odd("/Big w")),
            ("numbers for nothing", format!("{} 1 2 3", dock())),
            ("a text without an end", odd("BT /F1 12 Tf (GATE Tj ET")),
            ("a list without an end", odd("[1 2 d")),
            ("an end without a list", odd("1 ] w")),
            ("no such font", odd("BT /F9 12 Tf 72 600 Td (Lost.) Tj ET")),
            ("no font at all", "BT 72 600 Td (Lost.) Tj ET".to_string()),
            ("no such form", odd("/X9 Do")),
            ("no such state", odd("/G9 gs")),
            ("no such colour", odd("/C9 cs")),
            ("no such pattern", odd("/Pattern cs /P9 scn")),
            (
                "a picture that does not end",
                odd("BI /W 1 /H 1 /BPC 8 /CS /G ID a"),
            ),
            ("words in no text", odd("(Lost.) Tj")),
            ("parts of words in no text", odd("[(Lost.)] TJ")),
            ("a colour of nothing", odd("sc")),
            ("a way to draw nobody knows", odd("8 Tr")),
            ("a text that does not end", format!("{} BT", dock())),
            (
                "a part for later programs that does not",
                format!("{} BX", dock()),
            ),
            ("the end of a picture", odd("EI")),
            (
                "a photograph that is none",
                odd("BI /W 1 /H 1 /BPC 8 /CS /G /F /DCTDecode ID a(T EI"),
            ),
            // The library takes the first two letters that look so for its end.
            (
                "a picture that holds words",
                odd("BI /W 24 /H 1 /BPC 8 /CS /G ID  EI BT (CANARY) Tj ET x EI"),
            ),
        ],
    );
    reads(&[
        (
            "what a page may hold besides",
            odd(
                "% a comment (Tj\nBX fish EX /Tag MP /Span << /Lang (en) >> BDC EMC Q 0.5 g +1 w -.5 0 m 5. 1 l S",
            ),
            &[DOCK, GATE],
        ),
        (
            "all that a page may say between its words",
            odd(
                "q 2 w 1 J 1 j 4 M [3 1] 0 d /Perceptual ri 1 i 0.1 Tc 0.1 Tw 90 Tz 9 TL 1 Ts 0 Tr 0.5 G 0.5 g 1 0 0 RG 1 0 0 rg 0 0 0 1 K 0 0 0 1 k /DeviceRGB CS /DeviceRGB cs 0 1 0 SC 0 1 0 sc 0 1 0 SCN 0 1 0 scn 1 0 0 1 0 0 cm 9 9 m 19 9 l 20 9 20 19 9 19 c 9 9 4 4 v 4 9 5 5 y h S 9 9 5 5 re s 9 9 5 5 re f 9 9 5 5 re F 9 9 5 5 re f* 9 9 5 5 re B 9 9 5 5 re B* 9 9 5 5 re b 9 9 5 5 re b* 0 0 612 792 re W n 0 0 612 792 re W* n /Tag BMC EMC /Tag << /A 1 >> DP Q",
            ),
            &[DOCK, GATE],
        ),
        (
            "every way to show words",
            "14 TL BT /F1 12 Tf 72 700 Td (One) Tj T* (two) Tj (three) ' 0 0 (four) \" 0 -14 TD [(fi) 0 (ve)] TJ ET".into(),
            &["One\ntwo\nthree\nfour\nfive"],
        ),
        (
            "letters said by their numbers",
            at(72.0, 700.0, "\\124\\150e \\144oc\\153 \\50\\51 \\101"),
            &["The dock () A"],
        ),
        (
            "a picture between the words",
            odd("BI /W 4 /H 1 /BPC 8 /CS /G ID EI(T EI"),
            &[DOCK, GATE],
        ),
        (
            "a packed picture between the words",
            odd("BI /W 2 /H 1 /BPC 8 /CS /G /F /AHx ID 41 42 > EI"),
            &[DOCK, GATE],
        ),
    ]);
}

#[test]
fn q29_each_part_names_its_page() {
    let mut objects = plain();
    objects[1] =
        b"<< /Type /Pages /Kids [6 0 R 4 0 R] /Count 2 /MediaBox [0 0 612 792] >>".to_vec();
    objects.push(
        b"<< /Type /Pages /Parent 2 0 R /Kids [7 0 R] /Count 1 /Resources << /Font << /F1 3 0 R >> >> >>"
            .to_vec(),
    );
    objects.push(b"<< /Type /Page /Parent 6 0 R /Contents 8 0 R >>".to_vec());
    objects.push(stream("", words(72, 700, 12, "First.").as_bytes()));
    let reading = read(&pdf(&objects, |_| String::new())).expect("read");
    let places: Vec<_> = reading
        .parts()
        .map(|part| (part.place, part.text))
        .collect();
    assert_eq!(
        places,
        [
            (Place::Page(1), "First."),
            (Place::Page(2), DOCK),
            (Place::Page(2), GATE)
        ]
    );
}

/// A page without words is named, whatever is drawn on it. An empty one is not.
#[test]
fn q29_a_page_that_shows_something_without_words_is_named() {
    let page = |content: &str| {
        let mut objects = plain();
        objects[1] = b"<< /Type /Pages /Kids [4 0 R 6 0 R] /Count 2 >>".to_vec();
        objects.push(
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 7 0 R /Resources << /XObject << /P1 8 0 R >> >> >>".to_vec(),
        );
        objects.push(stream("", content.as_bytes()));
        objects.push(w7::picture());
        let reading = read(&pdf(&objects, |_| String::new())).expect("read");
        reading.picture_pages().to_vec()
    };
    assert_eq!(page("q 600 0 0 700 0 0 cm /P1 Do Q"), [2]);
    assert_eq!(page("72 700 m 80 720 l 90 700 l f"), [2], "drawn letters");
    let none: [u32; 0] = [];
    assert_eq!(page(""), none);
    assert_eq!(page("1 g 0 0 612 792 re f"), none, "white on white");
    assert_eq!(
        page("q 600 0 0 700 0 900 cm /P1 Do Q"),
        none,
        "off the page"
    );
}
