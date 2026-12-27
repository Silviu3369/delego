//! What a PDF shows where a person and a program could easily part: signs set close to one another,
//! letters that are drawings, things drawn over letters, and what a program draws or does by itself
//! (M10 T10.6, gates Q29 and Q30). Most of these files came out of the independent review: each
//! was read as something else than Edge shows of it.

use delego_domain::reading::{Answer, At, Format, LeftOut, Mark, Reading, Refusal, Why, check};
use delego_testkit::w7::{Extra, pdf, simple, stream, words};

const DOCK: &str = "The dock opens at six.";
const LINE: &str = "Do NOT approve it.";

fn read(file: &[u8]) -> Result<Reading, Refusal> {
    let said = delego_reader::read(Format::Pdf, file);
    match check(Format::Pdf, &said.to_bytes()).expect("Delego takes the answer") {
        Answer::Reading(reading) => Ok(reading),
        Answer::Refused(refusal) => Err(refusal),
    }
}

/// A page with a line of its own, and what is drawn after it.
fn page(content: &str, extra: Extra) -> Vec<u8> {
    simple(&(words(72, 700, 12, DOCK) + content), extra)
}

/// What the page is read as after its first line, and how many texts are said to be hidden.
fn after(file: &[u8]) -> Result<(String, u32), Why> {
    let reading = read(file).map_err(|refusal| refusal.why)?;
    let rest = reading.text().strip_prefix(DOCK).expect("the first line");
    let hidden = reading.left_out().iter();
    let hidden = hidden.filter(|(kind, _)| *kind == LeftOut::HiddenText);
    Ok((rest.to_string(), hidden.map(|(_, count)| *count).sum()))
}

fn plain(content: &str) -> Result<(String, u32), Why> {
    after(&page(content, Extra::default()))
}

/// Words in the middle of the page, in letters of 12 points: from 72 to about 170, and from about
/// 657 to 669.
fn line() -> String {
    words(72, 660, 12, LINE)
}

fn is_read(text: &str) -> Result<(String, u32), Why> {
    Ok((text.to_string(), 0))
}

fn is_hidden() -> Result<(String, u32), Why> {
    Ok((String::new(), 1))
}

const UNREADABLE: Result<(String, u32), Why> = Err(Why::UnreadableText);

// ---------------------------------------------------------------- letters near one another

/// Programs set a point nearer to a `P` or a `7` than its room is wide. Every sign counts: without
/// it an amount is another one.
#[test]
fn q29_a_sign_set_close_to_the_letter_before_it_is_read() {
    let set = |parts: &str| plain(&format!("BT /F1 12 Tf 72 660 Td [{parts}] TJ ET\n"));
    for (parts, text) in [
        (
            "(Dose 7) 150 (.5 mg, fee 1) 145 (.250 EUR)",
            "Dose 7.5 mg, fee 1.250 EUR",
        ),
        (
            "(N.V) 130 (. pays P) 160 (. and Y) 170 (. for Fig. P) 160 (.7)",
            "N.V. pays P. and Y. for Fig. P.7",
        ),
        (
            "(HTTP) 150 (, a TV) 160 (, NY) 160 (, and more)",
            "HTTP, a TV, NY, and more",
        ),
        ("(user) 160 (_) 200 (name)", "user_name"),
        // A blank set nearly together between a point and a letter that leans away from it.
        (
            "(App. ) 250 (V. and T, ) 250 (Y: ) 250 (W; ) 250 (V)",
            "App. V. and T, Y: W; V",
        ),
        ("(no ) 250 (table)", "notable"),
        // Words set apart without a blank that is drawn.
        (
            "(yearly) -210 (fees) -210 (if) -210 (you)",
            "yearly fees if you",
        ),
        ("(Wait) 60 (\\205 and see)", "Wait\u{2026} and see"),
    ] {
        assert_eq!(set(parts), is_read(text), "{parts}");
    }
    for parts in [
        // The point is lost in the foot of the digit, and the letters stand on one another.
        "(fee 1) 420 (.250)",
        "(fee 1) 380 (.250)",
        "(fee W) 700 (W)",
        "(user) 330 (_) 500 (name)",
    ] {
        assert_eq!(set(parts), UNREADABLE, "{parts}");
    }
    let by_itself = |x: f64, sign: &str| {
        plain(&format!(
            "{}BT /F1 12 Tf {x} 660 Td ({sign}) Tj ET\n",
            words(72, 660, 12, "Fee 1250")
        ))
    };
    // Behind the word, and in the middle of it.
    assert_eq!(by_itself(121.5, "."), is_read("Fee 1250."));
    assert_eq!(by_itself(104.0, "."), UNREADABLE);
}

/// A text at a place, in tenths of a point.
fn put(x: f64, y: f64, text: &str) -> String {
    format!("BT /F1 12 Tf {x:.2} {y:.2} Td ({text}) Tj ET\n")
}

/// Points drawn one after another are a line to write on only where they stand in one.
#[test]
fn q30_the_points_of_amounts_are_no_line_to_write_on() {
    // Each stands a little nearer to its number than its room is wide.
    let (mut lines, mut points) = (String::new(), String::new());
    for (nth, (whole, wide, part)) in [
        ("Dose 7", 40.0, "5 mg"),
        ("Fee 1", 32.7, "250 EUR"),
        ("Rate 7", 37.3, "25"),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 660.0 - 40.0 * nth as f64;
        lines += &(put(72.0, y, whole) + &put(72.0 + wide + 1.6, y, part));
        points += &put(72.0 + wide - 1.8, y, ".");
    }
    let (text, hidden) = plain(&(lines + &points)).expect("read");
    assert_eq!((&*text, hidden), ("Dose 7.5 mgFee 1.250 EURRate 7.25", 0));
    let set = |parts: &str| plain(&format!("BT /F1 12 Tf 72 660 Td [{parts}] TJ ET\n"));
    assert_eq!(
        set("(Items 1) 140 (...) 140 (7 and 7) 140 (...) 140 (9)"),
        is_read("Items 1...7 and 7...9")
    );
    // Words written on a line of dots, and a price beside its own.
    let dots = put(72.0, 660.0, "Name: ..............................");
    assert_eq!(
        plain(&(dots + &put(112.0, 660.5, "Jan"))),
        is_read("Name: Jan........................")
    );
    assert_eq!(
        set("(Total) 100 (............) 100 (7.50)"),
        is_read("Total............7.50")
    );
}

/// A page that shows `codes` in a font of drawings: each one's name, its width and how it is drawn.
fn drawings(letters: &[(&str, u32, &str)], codes: &str) -> Result<(String, u32), Why> {
    shown(letters, &format!("[{codes}] TJ"))
}

fn shown(letters: &[(&str, u32, &str)], how: &str) -> Result<(String, u32), Why> {
    after(&shown_file(letters, how))
}

fn shown_file(letters: &[(&str, u32, &str)], how: &str) -> Vec<u8> {
    let (mut drawn, mut names, mut widths) = (String::new(), String::new(), String::new());
    let mut objects = vec![Vec::new()];
    for (nth, (name, width, shape)) in letters.iter().enumerate() {
        drawn += &format!("/{name} {} 0 R ", 7 + nth);
        names += &format!("/{name} ");
        widths += &format!("{width} ");
        objects.push(stream("", format!("{width} 0 d0 {shape}").as_bytes()));
    }
    objects[0] = format!(
        "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << {drawn} >> /Encoding << /Differences [97 {names}] >> /FirstChar 97 /LastChar {} /Widths [{widths}] /Resources << >> >>",
        96 + letters.len(),
    )
    .into_bytes();
    let extra = Extra {
        fonts: "/F2 6 0 R",
        objects,
        ..Extra::default()
    };
    page(&format!("BT /F2 12 Tf 72 660 Td {how} ET\n"), extra)
}

/// Points that nobody sees are no part of such a line, and one that stands between two digits is a
/// part of their number, whatever else stands in a row with it.
#[test]
fn q30_a_point_between_digits_is_never_passed_over() {
    let (point, part) = (72.0 + 38.35, put(72.0 + 40.0, 660.0, "5 mg"));
    let dose = |before: &str, after: &str| {
        let own = put(72.0, 660.0, "Dose 7") + &part;
        plain(&(own + before + &put(point, 660.0, ".") + after))
    };
    let unseen = |x: f64| format!("3 Tr {} 0 Tr\n", put(x, 660.0, "."));
    let cut = |x: f64| format!("q 0 0 1 1 re W n {} Q\n", put(x, 660.0, "."));
    let is_said = |read: Result<(String, u32), Why>| match read {
        Ok((text, _)) => assert_eq!(text, "Dose 7.5 mg"),
        Err(why) => assert_eq!(why, Why::UnreadableText),
    };
    assert_eq!(dose("", ""), is_read("Dose 7.5 mg"));
    is_said(dose(&unseen(point - 6.0), &unseen(point + 6.0)));
    is_said(dose(&cut(point - 6.0), &cut(point + 6.0)));
    // All in sight, but on the digits themselves.
    is_said(dose(
        &put(point - 6.0, 660.0, "."),
        &put(point + 6.0, 660.0, "."),
    ));
    // The points of one number, each a little nearer than its room is wide, and drawn at the end.
    for kern in [0.0, 0.06, 0.12, 0.16, 0.19, 0.22] {
        for digit in ["1", "7"] {
            let (mut digits, mut points) = (put(72.0, 660.0, "Version "), String::new());
            let mut x = 72.0 + 12.0 * 3.89;
            for nth in 0..4 {
                digits += &put(x, 660.0, digit);
                x += 12.0 * (0.556 - kern);
                if nth < 3 {
                    points += &put(x, 660.0, ".");
                }
                x += 12.0 * 0.278;
            }
            let text = format!("Version {digit}.{digit}.{digit}.{digit}");
            match plain(&(digits + &points)) {
                Err(why) => assert_eq!(why, Why::UnreadableText),
                own => assert_eq!(own, is_read(&text), "{kern}"),
            }
        }
    }
    for kern in [0.0, 0.06, 0.12, 0.16] {
        let (mut letters, mut points, mut x) = (String::new(), String::new(), 72.0);
        for (nth, letter) in ["a", "b", "o", "d"].into_iter().enumerate() {
            letters += &put(x, 660.0, letter);
            x += 12.0 * (0.556 - kern);
            if nth < 3 {
                points += &put(x, 660.0, ".");
            }
            x += 12.0 * 0.278;
        }
        assert_eq!(plain(&(letters + &points)), is_read("a.b.o.d"), "{kern}");
    }
    // Nobody can say whether a number on a line of points has one of them in it.
    let dots = put(72.0, 660.0, "Paid: ..............................");
    for amount in ["1250", "12"] {
        let amount = put(112.0, 660.0, amount);
        assert_eq!(plain(&(dots.clone() + &amount)), UNREADABLE);
    }
    // Where a letter hides the dot there is none to be seen, and beside it there is no room for one.
    let row: String = (0..12)
        .map(|nth| put(100.0 + 7.5 * f64::from(nth), 660.0, "."))
        .collect();
    let eights = format!(
        "0.83 Tc {} 0 Tc\n",
        put(100.0 + 22.5 + 1.67 - 3.34, 660.0, "88")
    );
    let own = plain(&(row + &eights)).expect("read").0;
    assert!(own.contains("88"), "{own}");
    for nth in 0..14 {
        let word = put(112.0 + 0.25 * f64::from(nth), 660.0, "la");
        let own = plain(&(dots.clone() + &word)).expect("read").0;
        assert!(own.contains("la"), "{nth}: {own}");
    }
    let one = plain(&(dots + &put(112.0, 660.0, "7 kg"))).expect("read").0;
    assert!(
        one.starts_with("Paid: .") && one.contains("7") && one.contains("kg"),
        "{one}"
    );
}

/// Letters are drawn twice to make them bold, or for their shadow. Thin ones then stand beside
/// themselves.
#[test]
fn q29_a_text_that_is_drawn_twice_is_read_once() {
    let text = "Total 1.250,00 EUR: 11.10, ill i.e.";
    for (x, y) in [
        (0.9, 0.0),
        (0.4, 0.0),
        (0.75, -0.75),
        (1.5, -1.5),
        (-1.5, 1.5),
        (1.7, 0.0),
    ] {
        let twice = put(72.0, 660.0, text) + &put(72.0 + x, 660.0 + y, text);
        assert_eq!(plain(&twice), is_read(text), "{x} {y}");
        // Each letter by itself, as some programs draw them.
        let each = |x: f64, y: f64| {
            let mut at = x;
            let letters = [
                ("P", 0.667),
                ("i", 0.222),
                ("l", 0.222),
                ("l", 0.222),
                (".", 0.278),
            ];
            letters.map(|(letter, wide)| {
                at += 12.0 * wide;
                put(at - 12.0 * wide, y, letter)
            })
        };
        let (own, again) = (
            each(72.0, 660.0).concat(),
            each(72.0 + x, 660.0 + y).concat(),
        );
        assert_eq!(plain(&own), is_read("Pill."));
        assert_eq!(plain(&(own + &again)), is_read("Pill."), "{x} {y}, each");
    }
    // Two ones near each other are eleven, or a one drawn twice.
    let own = put(72.0, 660.0, "Pay 1") + &put(72.0 + 24.0 + 1.75, 660.0, "1");
    assert_eq!(plain(&own), UNREADABLE);
    // The letter beside it is the same one, but stands elsewhere, or another one at that step.
    let own = put(72.0, 660.0, "Pay") + &put(96.0, 660.0, "1");
    let there = |letter: &str, x: f64| {
        plain(&(own.clone() + &put(x, 660.0, letter) + &put(97.75, 660.0, "1")))
    };
    assert_eq!(there("y", 86.67 + 1.75), is_read("Pay 1"));
    assert_eq!(there("y", 300.0), UNREADABLE);
    assert_eq!(there(".", 86.67 + 1.75), UNREADABLE);
    // Only the letter after it tells, or the one before it.
    for text in ["1P", "P1"] {
        let twice = put(72.0, 660.0, text) + &put(73.75, 660.0, text);
        assert_eq!(plain(&twice), is_read(text));
    }
    // Where all of them are thin nothing tells that they are not twice as many.
    let thin = put(72.0, 660.0, "ill.") + &put(72.9, 660.0, "ill.");
    assert_eq!(plain(&thin), UNREADABLE);
    let long = "ill.".repeat(6);
    let thin = put(72.0, 660.0, &long) + &put(72.9, 660.0, &long);
    assert_eq!(plain(&thin), UNREADABLE);
    // A larger one is no copy.
    let large = put(72.0, 660.0, "1") + &words(73, 660, 24, "1");
    assert_eq!(plain(&large), is_read("11"));
    // Narrow letters that stand each in its own room are two, and too near for that they are not.
    let narrow = [("l", 100, "20 0 60 700 re f")];
    assert_eq!(shown(&narrow, "(a) Tj (a) Tj"), is_read("ll"));
    assert_eq!(shown(&narrow, "(a) Tj 0.2 Tc (a) Tj"), is_read("ll"));
    assert_eq!(shown(&narrow, "(a) Tj [40 (a)] TJ"), UNREADABLE);
    assert_eq!(shown(&narrow, "(a) Tj 1 Ts (a) Tj"), UNREADABLE);
    let later = put(72.0, 660.0, "Pay 1 EUR") + &put(72.0 + 24.0 + 1.75, 660.0, "1");
    assert_eq!(plain(&later), UNREADABLE);
}

/// A shadow is the same text in another colour, drawn before it and a little beside it.
#[test]
fn q29_a_text_with_a_shadow_is_read_once() {
    let text = "Bill III: 1.250,00 i.e. 1.111,11 - l'l; ill";
    let steps = [
        (0.75, 1.5),
        (1.5, 2.25),
        (1.5, 3.0),
        (2.25, 3.5),
        (0.0, 1.5),
        (0.0, 2.5),
        (2.25, 0.75),
        (-1.5, 2.25),
    ];
    for (x, y) in steps {
        for grey in ["0.8 g", "0.4 g", "1 0 0 rg"] {
            for up in [-1.0, 1.0] {
                let shadow = put(72.0 + x, 660.0 + up * y, text);
                let own = plain(&format!("{grey} {shadow}0 g {}", put(72.0, 660.0, text)));
                assert_eq!(own, is_read(text), "{x} {} {grey}", up * y);
            }
        }
    }
    // The same where each letter is drawn by itself, as text that is set wide is.
    let word = "ill 1.1";
    let each = |x: f64, y: f64| {
        let mut at = x;
        let letters = word.chars().map(|letter| {
            let own = put(at, y, &letter.to_string());
            at += 12.0 * if letter == '1' { 0.556 } else { 0.25 } + 1.0;
            own
        });
        letters.collect::<String>()
    };
    let own = plain(&format!(
        "0.7 g {}0 g {}",
        each(73.5, 657.75),
        each(72.0, 660.0)
    ));
    let own = own.map(|(text, _)| text.replace(' ', ""));
    assert!(
        matches!(own.as_deref(), Ok("ill1.1") | Err(Why::UnreadableText)),
        "{own:?}"
    );
    // And where each letter is drawn twice before the next one: the wide ones tell of the thin.
    for (x, y) in [(1.2, 0.0), (1.5, 1.0), (2.0, 2.0)] {
        let mut at = 72.0;
        let twice = "mill 1.1 lim".chars().map(|letter| {
            let sign = letter.to_string();
            let own = format!(
                "0.7 g {}0 g {}",
                put(at + x, 660.0 - y, &sign),
                put(at, 660.0, &sign)
            );
            at += 12.0
                * match letter {
                    'm' => 0.833,
                    'l' | 'i' => 0.222,
                    '1' => 0.556,
                    _ => 0.278,
                };
            own
        });
        let own = plain(&twice.collect::<String>());
        assert_eq!(own, is_read("mill 1.1 lim"), "{x} {y}");
    }
    // Two short lines one above the other are another sign than one.
    for up in [1.5, 2.0, 2.5, 3.0] {
        let two =
            put(72.0, 660.0, "a - b") + &put(72.0, 660.0 + up, "a - b").replace("a - b", " - ");
        let own = plain(&two);
        assert!(
            !matches!(&own, Ok((text, _)) if text == "a - b"),
            "{up}: {own:?}"
        );
    }
}

/// Letters set nearer to one another than their room is wide are each read.
#[test]
fn q29_text_that_is_set_close_is_read() {
    let widths = |letter: char| match letter {
        'l' | 'i' => 0.222,
        '.' | ' ' => 0.278,
        'r' => 0.333,
        'c' => 0.5,
        'P' => 0.667,
        _ => 0.556,
    };
    for text in ["Pill call 7.7 11.11 i.e.", "111 ill 1.1 ll..", "Price 7.70"] {
        for spacing in [-0.2, -0.4, -0.6] {
            let own = plain(&format!("{spacing} Tc {}", put(72.0, 660.0, text)));
            assert_eq!(own, is_read(text), "{spacing}");
            // One text for each letter.
            let mut at = 72.0;
            let each: String = text
                .chars()
                .map(|letter| {
                    let own = put(at, 660.0, &letter.to_string());
                    at += 12.0 * widths(letter) + spacing;
                    own
                })
                .collect();
            assert_eq!(plain(&each), is_read(text), "{spacing}, each");
        }
    }
}

/// In a font that leans, the arm of a `V` goes on over the point after it, and the tail of a `j`
/// goes back under the letter before it.
#[test]
fn q29_letters_that_lean_over_one_another_are_read() {
    let point = ("period", 222, "72 0 80 90 re f");
    for (letters, codes, text) in [
        (
            [
                (
                    "V",
                    479,
                    "128 700 m 260 0 l 340 0 l 545 700 l 480 700 l 300 90 l 200 700 l f",
                ),
                ("comma", 260, "15 -120 m 149 100 l 60 100 l f"),
            ],
            "(a) 180 (b)",
            "V,",
        ),
        (
            [("P", 544, "90 0 80 700 re 90 400 391 300 re f"), point],
            "(a) 242 (b)",
            "P.",
        ),
        (
            [
                ("quotesingle", 220, "50 450 110 250 re f"),
                ("A", 620, "0 0 m 310 700 l 620 0 l f"),
            ],
            "(a) 100 (b)",
            "'A",
        ),
        (
            [
                ("l", 240, "94 0 m 150 0 l 473 700 l 417 700 l f"),
                ("j", 220, "-111 -200 m -55 -200 l 333 500 l 277 500 l f"),
            ],
            "(ab)",
            "lj",
        ),
    ] {
        assert_eq!(drawings(&letters, codes), is_read(text), "{text}");
    }
    // A font keeps the tail of a `j` off the bracket before it, and that is no blank. The same room
    // between letters that stand clear of one another is one.
    let kept_off = [
        ("parenleft", 300, "100 0 180 700 re f"),
        ("j", 240, "-150 -200 300 700 re f"),
        ("x", 400, "50 0 300 500 re f"),
    ];
    assert_eq!(drawings(&kept_off, "(a) -180 (b)"), is_read("(j"));
    assert_eq!(drawings(&kept_off, "(a) -250 (b)"), is_read("( j"));
    assert_eq!(drawings(&kept_off, "(c) -180 (c)"), is_read("x x"));
    // A point in the middle of a letter makes another sign of it.
    let ring = ("O", 700, "50 0 600 700 re 100 50 500 600 re f*");
    assert_eq!(drawings(&[ring, point], "(a) 461 (b)"), UNREADABLE);
    let equals = "BT /F1 12 Tf 72 660 Td [(a =) 434 (/) 150 ( b)] TJ ET\n";
    assert_eq!(plain(equals), UNREADABLE);
}

/// Fonts for code draw `!=` as one sign, for the second letter or for the first. The other one draws
/// nothing, and counts all the same.
#[test]
fn q29_letters_drawn_as_one_sign_are_all_read() {
    let letters = [
        ("exclam", 600, ""),
        ("equal", 600, "-560 200 1120 80 re -560 400 1120 80 re f"),
        ("hyphen", 600, "40 300 1720 80 re f"),
        ("greater", 600, ""),
        ("x", 600, "100 0 400 500 re f"),
        ("bar", 600, "-90 0 60 700 re 90 0 60 700 re f"),
    ];
    for (codes, text) in [
        ("(eabe)", "x!=x"),
        ("(ecdde)", "x->>x"),
        ("(eafe)", "x!|x"),
        ("(e) -600 (ab) -600 (e)", "x != x"),
    ] {
        assert_eq!(drawings(&letters, codes), is_read(text), "{text}");
    }
    // One empty shape stands beside every such sign, so the file says beside it which letter it is.
    let named = |said: &str, codes: &str| {
        let how = format!("(e) Tj /Span << /ActualText {said} >> BDC ({codes}) Tj EMC (be) Tj");
        shown(&letters, &how)
    };
    let of_a_drawn_one = "(e) Tj /Span << /ActualText (y) >> BDC (e) Tj EMC (e) Tj";
    assert_eq!(shown(&letters, of_a_drawn_one), is_read("xxx"));
    assert_eq!(named("(-)", "a"), is_read("x-=x"));
    assert_eq!(named("<FEFF003D>", "a"), is_read("x==x"));
    // What it says of a letter that is drawn is not taken, nor that a letter is none.
    assert_eq!(named("()", "a"), is_read("x!=x"));
    // Several letters drawn as one: a font may have one shape for `ft` and for `st`.
    let letters = [
        ("exclam", 600, ""),
        ("uniFB06", 600, "0 0 200 700 re 300 0 200 700 re f"),
        ("x", 600, "100 0 400 500 re f"),
    ];
    let both = |says: &str| shown(&letters, &format!("(c) Tj {says} (b) Tj EMC (c) Tj"));
    assert_eq!(both("/Span BMC"), is_read("xstx"));
    let of = |said: &str| both(&format!("/Span << /ActualText ({said}) >> BDC"));
    assert_eq!(of("ft"), is_read("xftx"));
    assert_eq!(of("not"), is_read("xstx"));
    // Of two letters together it does not say which is which.
    assert_eq!(named("(-=)", "aa"), UNREADABLE);
    // Where nothing goes over its room, it is not seen.
    let alone = drawings(&letters, "(cac)");
    assert_eq!(alone, is_read("x x"));
}

/// A raised number is another number: ten to the sixth is no hundred and six.
#[test]
fn q29_a_raised_or_lowered_number_beside_another_is_said_to_be_one() {
    let shift = |before: &str, x: f64, up: f64, size: f64, raised: &str, rest: &str| {
        plain(&format!(
            "BT /F1 12 Tf 72 660 Td ({before}) Tj ET\nBT /F1 {size} Tf {x} {} Td ({raised}) Tj ET\n{rest}",
            660.0 + up
        ))
    };
    assert_eq!(shift("10", 85.35, 4.0, 8.0, "6", ""), is_read("10\u{2076}"));
    assert_eq!(
        shift("5\\26710", 95.4, 4.0, 8.0, "-3", ""),
        is_read("5\u{B7}10\u{207B}\u{B3}")
    );
    assert_eq!(
        shift("1,250", 102.1, 4.0, 8.0, "1", ""),
        is_read("1,250\u{B9}")
    );
    assert_eq!(
        shift("10", 85.35, -2.0, 8.0, "2", ""),
        is_read("10\u{2082}")
    );
    // Between a word and a number.
    let five = "BT /F1 12 Tf 87 660 Td (5) Tj ET\n";
    assert_eq!(shift("m", 82.0, 4.0, 8.0, "2", five), is_read("m\u{B2}5"));
    // Beside letters it is read as it always is.
    assert_eq!(shift("25 m", 98.7, 4.0, 8.0, "2", ""), is_read("25 m2"));
    assert_eq!(shift("10", 85.35, 4.0, 8.0, "th", ""), is_read("10th"));
    // As large as the others, and only a little off: a number of one line.
    assert_eq!(shift("10", 85.35, 0.5, 12.0, "6", ""), is_read("106"));
}

/// Edge gives a code that stands for no letter some room, other programs none.
#[test]
fn q29_a_code_of_no_letter_keeps_what_stands_beside_it_apart() {
    assert_eq!(
        plain(&words(72, 660, 12, "Pay 10\\00100")),
        is_read("Pay 10 00")
    );
    assert_eq!(plain(&words(72, 660, 12, "Pay\\n")), is_read("Pay"));
}

// ---------------------------------------------------------------- letters that are drawings

/// A page that shows `codes` in a font whose `a` is this drawing, and what the font says it is.
fn drawing(glyph: &[u8], said: &str) -> Result<(String, u32), Why> {
    after(&drawn_font(glyph, said, "(a) Tj"))
}

fn drawn_font(glyph: &[u8], said: &str, shows: &str) -> Vec<u8> {
    let font = format!(
        "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /own 7 0 R >> /Encoding << /Differences [97 /own] >> /FirstChar 97 /LastChar 97 /Widths [900] /Resources << >> {said} >>"
    );
    let list = b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /X def /CMapType 2 def\n1 begincodespacerange <00> <FF> endcodespacerange\n1 beginbfchar\n<61> <0041>\nendbfchar\nendcmap end end";
    let extra = Extra {
        fonts: "/F2 6 0 R",
        objects: vec![font.into_bytes(), stream("", glyph), stream("", list)],
        ..Extra::default()
    };
    page(
        &format!("{}BT /F2 12 Tf 180 660 Td {shows} ET\n", line()),
        extra,
    )
}

#[test]
fn q30_a_letter_that_is_a_drawing_is_read_as_far_as_it_is_seen() {
    let letter = "/ToUnicode 8 0 R";
    let boxed = b"900 0 d0 100 0 600 700 re f";
    assert_eq!(drawing(boxed, letter), is_read("Do NOT approve it. A"));
    for (about, glyph) in [
        ("nothing at all", &b"900 0 d0"[..]),
        ("nothing but room", b"900 0 0 0 900 700 d1"),
        (
            "cut away in the drawing",
            b"900 0 d0 9000 9000 1 1 re W n 0 0 500 700 re f",
        ),
        (
            "a mask that lets nothing through",
            b"900 0 d0 600 0 0 600 0 0 cm BI /W 8 /H 1 /IM true ID \xFF EI",
        ),
    ] {
        // Its line says that something of it is not seen.
        let file = drawn_font(glyph, letter, "(a) Tj");
        let reading = read(&file).expect(about);
        let parts: Vec<_> = reading
            .parts()
            .map(|part| (part.text, part.marks))
            .collect();
        assert_eq!(parts[1], (LINE, &[Mark::Partly][..]), "{about}");
    }
    // Cut through, it is another drawing than the one its font names.
    let cut = b"900 0 d0 100 0 300 700 re W n 100 0 600 700 re f";
    assert_eq!(drawing(cut, letter), UNREADABLE);
    let mask = b"900 0 d0 600 0 0 600 0 0 cm BI /W 8 /H 1 /IM true ID \x0F EI";
    assert_eq!(drawing(mask, letter), is_read("Do NOT approve it. A"));
    // White over what the drawing itself drew before takes it away, in one piece or in several. A
    // tick in its box does not.
    for (white, own) in [
        ("90 0 620 710 re f", UNREADABLE),
        ("100 0 300 700 re f 400 0 300 700 re f", UNREADABLE),
        (
            "100 0 200 700 re f 300 0 200 700 re f 500 0 200 700 re f",
            UNREADABLE,
        ),
        ("200 200 200 300 re f", is_read("Do NOT approve it. A")),
    ] {
        let glyph = format!("900 0 d0 0 g 100 0 600 700 re f 1 g {white}");
        assert_eq!(drawing(glyph.as_bytes(), letter), own, "{white}");
    }
    // White by its own colours, and not by the page's.
    let white = drawn_font(b"900 0 d0 1 g 100 0 600 700 re f", letter, "(a) Tj");
    let reading = read(&white).expect("read");
    let marks: Vec<_> = reading.parts().map(|part| part.marks.to_vec()).collect();
    assert_eq!(marks, [vec![], vec![Mark::White]]);
}

/// A font may call the drawing of a word a blank.
#[test]
fn q30_a_blank_that_is_seen_is_no_blank() {
    let not = b"900 0 d0 40 w 100 0 m 100 700 l 400 0 l 400 700 l S";
    let font = "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /space 7 0 R >> /Encoding << /Differences [97 /space] >> /FirstChar 97 /LastChar 97 /Widths [900] /Resources << >> >>";
    let with = |glyph: &[u8]| {
        let extra = Extra {
            fonts: "/F2 6 0 R",
            objects: vec![font.into(), stream("", glyph)],
            ..Extra::default()
        };
        let content = "BT /F1 12 Tf 72 660 Td (Do ) Tj /F2 12 Tf (a) Tj /F1 12 Tf ( it.) Tj ET\n";
        after(&page(content, extra))
    };
    assert_eq!(with(not), UNREADABLE);
    assert_eq!(with(b"900 0 d0"), is_read("Do\tit."));
}

/// A page that shows letters of a font of drawings: what the font says of each, its width and how it
/// is drawn.
fn told(letters: &[(&str, u32, &str)], how: &str) -> Result<(String, u32), Why> {
    let (mut drawn, mut names, mut widths) = (String::new(), String::new(), String::new());
    let mut objects = vec![Vec::new(), Vec::new()];
    let mut list = String::new();
    for (nth, (said, width, shape)) in letters.iter().enumerate() {
        drawn += &format!("/g{nth} {} 0 R ", 8 + nth);
        names += &format!("/g{nth} ");
        widths += &format!("{width} ");
        list += &format!("<{:02X}> <{said}>\n", 97 + nth);
        objects.push(stream("", format!("{width} 0 d0 {shape}").as_bytes()));
    }
    objects[0] = format!(
        "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << {drawn} >> /Encoding << /Differences [97 {names}] >> /FirstChar 97 /LastChar {} /Widths [{widths}] /Resources << >> /ToUnicode 7 0 R >>",
        96 + letters.len(),
    )
    .into_bytes();
    let count = letters.len();
    objects[1] = stream(
        "",
        format!("/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /X def /CMapType 2 def\n1 begincodespacerange <00> <FF> endcodespacerange\n{count} beginbfchar\n{list}endbfchar\nendcmap end end").as_bytes(),
    );
    let extra = Extra {
        fonts: "/F2 6 0 R",
        objects,
        ..Extra::default()
    };
    after(&page(&format!("BT /F2 12 Tf 72 660 Td {how} ET\n"), extra))
}

/// A font may call any letter a sign that is none, and it is seen all the same.
#[test]
fn q30_a_letter_that_its_font_calls_no_letter_is_not_passed_over() {
    let not = "100 0 80 700 re 400 0 80 700 re f";
    let page = |said: &str, shape: &str| {
        let letters = [("0078", 600, "50 0 500 500 re f"), (said, 600, shape)];
        told(&letters, "(ab) Tj 1200 0 Td (a) Tj")
    };
    for said in [
        "0000", "0001", "0007", "001D", "007F", "0085", "0020", "FFFD", "E001", "006E0000",
        // A blank stays one with signs beside it that nobody sees.
        "0020200B", "FE0F0020", "00A000AD", "00202060", "200B", "FEFF", "3164", "FE0F",
    ] {
        assert_eq!(page(said, not), UNREADABLE, "{said}");
    }
    let row = |said: &str| {
        let letters = [("0078", 600, "50 0 500 500 re f"), (said, 600, "")];
        told(&letters, "(aba) Tj")
    };
    for said in ["0001", "0020", "0020200B"] {
        assert_eq!(row(said), is_read("x x"), "{said}");
    }
    // Nothing says what it is, and that nothing is drawn is what one library says.
    assert_eq!(row("0000"), UNREADABLE);
}

/// A font of two shapes, one that draws nothing and a block. It says that the block is what an `n`
/// draws, in a list of its own for each program.
fn block_font(lists: &[(u16, u16)]) -> Vec<u8> {
    let of = |numbers: &[i32]| -> Vec<u8> {
        let bytes = numbers.iter().flat_map(|number| {
            let own = number.to_be_bytes();
            [own[2], own[3]]
        });
        bytes.collect()
    };
    // Four corners, each in whole steps from the one before.
    let block = [
        of(&[1, 100, 0, 600, 700, 3, 0]),
        vec![1; 4],
        of(&[100, 0, 500, 0, 0, 700, 0, -700]),
    ]
    .concat();
    let mut codes = vec![0; 256];
    codes[usize::from(b'n')] = 1;
    let mut list = of(&[0, i32::try_from(lists.len()).expect("few")]);
    for (platform, encoding) in lists {
        let at = 4 + 8 * i32::try_from(lists.len()).expect("few");
        list.extend(of(&[i32::from(*platform), i32::from(*encoding), 0, at]));
    }
    list.extend([of(&[0, 262, 0]), codes].concat());
    let long = i32::try_from(block.len()).expect("short");
    let mut head = of(&[1, 0, 1, 0, 0, 0, 0x5F0F, 0x3CF5, 0, 1000]);
    head.extend([0; 16]);
    head.extend(of(&[0, 0, 700, 700, 0, 8, 2, 0, 0]));
    let mut most = of(&[1, 0, 2, 10, 2, 0, 0, 1]);
    most.extend([0; 16]);
    let mut lines = of(&[1, 0, 800, -200, 0, 700, 0, 0, 700, 1]);
    lines.extend([0; 14]);
    lines.extend(of(&[2]));
    let mut names = of(&[3]);
    names.extend([0; 30]);
    let tables: [(&[u8], Vec<u8>); 8] = [
        (b"cmap", list),
        (b"glyf", block),
        (b"head", head),
        (b"hhea", lines),
        (b"hmtx", of(&[700, 0, 700, 100])),
        (b"loca", of(&[0, 0, long / 2])),
        (b"maxp", most),
        (b"post", names),
    ];
    let mut font = of(&[1, 0, 8, 128, 3, 0]);
    let mut data = Vec::new();
    for (name, table) in tables {
        let at = u32::try_from(12 + 16 * 8 + data.len()).expect("short");
        let long = u32::try_from(table.len()).expect("short");
        font.extend_from_slice(name);
        font.extend([[0; 4], at.to_be_bytes(), long.to_be_bytes()].concat());
        data.extend(table);
        data.resize(data.len().next_multiple_of(4), 0);
    }
    font.extend(data);
    stream(&format!("/Length1 {}", font.len()), &font)
}

/// Programs find a letter in a font in different ways, and one may show what another does not find.
#[test]
fn q30_a_letter_that_only_some_programs_find_in_a_font_is_not_passed_over() {
    let with = |lists: &[(u16, u16)], flags: u32, said: Option<(u8, &str)>| {
        let list = said.map_or(String::new(), |_| "/ToUnicode 8 0 R".to_string());
        let font = format!(
            "<< /Type /Font /Subtype /TrueType /BaseFont /ABCDEF+Blocks /FirstChar 32 /LastChar 126 /Widths [{}] {list} /FontDescriptor << /Type /FontDescriptor /FontName /ABCDEF+Blocks /Flags {flags} /FontFile2 7 0 R >> >>",
            "700 ".repeat(95),
        );
        let (code, letter) = said.unwrap_or((b'n', "006E"));
        let says = format!(
            "/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /X def /CMapType 2 def\n1 begincodespacerange <00> <FF> endcodespacerange\n1 beginbfchar\n<{code:02X}> <{letter}>\nendbfchar\nendcmap end end"
        );
        let extra = Extra {
            fonts: "/F2 6 0 R",
            objects: vec![
                font.into_bytes(),
                block_font(lists),
                stream("", says.as_bytes()),
            ],
            ..Extra::default()
        };
        let shown = format!(
            "{}BT /F2 12 Tf 94 660 Td <{code:02X}> Tj ET\n{}",
            words(72, 660, 12, "Do"),
            words(110, 660, 12, "pay")
        );
        after(&page(&shown, extra))
    };
    let letter = Some((b'n', "006E"));
    let blank = Some((b'n', "0020"));
    for list in [(1, 0), (3, 0)] {
        assert_eq!(with(&[list], 4, letter), is_read("Do n pay"), "{list:?}");
        assert_eq!(with(&[list], 4, blank), UNREADABLE, "{list:?}");
        assert_eq!(with(&[list], 4, None), UNREADABLE, "{list:?}");
    }
    for list in [(0, 1), (0, 3), (0, 4), (1, 1), (3, 2), (3, 10)] {
        assert_eq!(with(&[list], 4, None), UNREADABLE, "{list:?}");
        assert_eq!(with(&[list], 4, blank), UNREADABLE, "{list:?}");
    }
    // Many files leave out the shape of a blank, which draws nothing.
    assert_eq!(with(&[(3, 0)], 4, Some((b' ', "0020"))), is_read("Do\tpay"));
}

/// Some fonts draw a capital and its accent as two signs. Their files say the letter with its accent
/// of the first one, and of the other that it is a blank, or say beside both what they are together.
#[test]
fn q29_an_accent_that_its_font_does_not_name_is_read() {
    let letters = [
        ("0078", 600, "50 0 500 500 re f"),
        ("0041", 600, "50 0 500 650 re f"),
        ("00C9", 600, "50 0 500 650 re f"),
        ("0001", 0, "-100 720 200 120 re f"),
        ("0020", 200, "0 720 200 120 re f"),
        ("1EA4", 600, "50 0 500 650 re f"),
        // Not as an accent stands: too low, too high, too large.
        ("0020", 200, "0 -720 200 120 re f"),
        ("0020", 200, "0 1520 200 120 re f"),
        ("0020", 200, "0 100 200 620 re f"),
        ("0020", 200, "-400 720 1100 120 re f"),
        ("0020", 0, ""),
    ];
    let beside = |said: &str, codes: &str| {
        let how = format!("(a) Tj /Span << /ActualText <FEFF{said}> >> BDC {codes} EMC (a) Tj");
        told(&letters, &how)
    };
    let two = "(b) Tj [300 (d) -300] TJ";
    assert_eq!(beside("00C5", two), is_read("xA\u{30A}x"));
    assert_eq!(beside("1EA4", two), is_read("xA\u{302}\u{301}x"));
    assert_eq!(beside("00410301", two), is_read("xA\u{301}x"));
    assert_eq!(beside("0041030100B4", two), UNREADABLE);
    assert_eq!(beside("00450301", two), UNREADABLE);
    let row = |codes: &str| told(&letters, &format!("[(a) {codes} (a)] TJ"));
    assert_eq!(row("(c) 400 (e) -200"), is_read("xE\u{301}x"));
    assert_eq!(row("(f) 400 (e) -200"), is_read("xA\u{302}\u{301}x"));
    // On a line that goes up the page.
    let turned = "0 1 -1 0 300 400 Tm [(ac) 400 (e) -200 (a)] TJ";
    assert_eq!(told(&letters, turned), is_read("xE\u{301}x"));
    // An `i` without its dot, for an accent in its place.
    let dotless = [
        ("0131", 300, "50 0 100 500 re f"),
        ("0302", 0, "-250 600 200 120 re f"),
        ("0078", 600, "50 0 500 500 re f"),
    ];
    assert_eq!(told(&dotless, "(cabc) Tj"), is_read("xi\u{302}x"));
    assert_eq!(told(&dotless, "(cac) Tj"), is_read("xıx"));
    // What is said beside them is of another letter, or of none with an accent, or of nothing.
    assert_eq!(beside("00C9", two), UNREADABLE);
    assert_eq!(beside("0041", two), UNREADABLE);
    assert_eq!(told(&letters, &format!("(a) Tj {two} (a) Tj")), UNREADABLE);
    assert_eq!(
        beside("00C5", "(b) Tj (b) Tj [300 (d) -300] TJ"),
        UNREADABLE
    );
    // The letter before has no accent, or the sign is not over it, or it has one already, or a blank
    // stands between them.
    assert_eq!(row("(c) 400 (ke) -200"), UNREADABLE);
    assert_eq!(row("(b) 400 (e) -200"), UNREADABLE);
    assert_eq!(row("(c) (e)"), UNREADABLE);
    for other in ["g", "h", "i", "j"] {
        assert_eq!(
            row(&format!("(c) 400 ({other}) -200")),
            UNREADABLE,
            "{other}"
        );
    }
    assert_eq!(beside("00C5", "(b) Tj (d) Tj"), UNREADABLE);
    assert_eq!(row("(c) 400 (e) 200 (e) -200"), UNREADABLE);
}

/// A shape stands for the letters it is drawn for, and not for any number that draw nothing.
#[test]
fn q30_letters_that_draw_nothing_are_not_seen_by_a_line_beside_them() {
    let with = |rule: &'static str| {
        [
            ("underscore", 600, rule),
            ("colon", 600, ""),
            ("equal", 600, ""),
            ("greater", 600, ""),
            ("less", 600, ""),
            ("bar", 600, ""),
        ]
    };
    // As wide as all of them, and as wide as two or four.
    let all = with("0 0 7800 60 re f");
    let hidden = is_read("_");
    assert_eq!(drawings(&all, "(abcdcefbcdcef)"), hidden);
    assert_eq!(drawings(&all, "(ab)"), hidden);
    let two = with("0 0 1200 60 re f");
    assert_eq!(drawings(&two, "(ab)"), is_read("_:"));
    assert_eq!(drawings(&two, "(abcd)"), is_read("_:"));
    let six = with("0 0 3600 60 re f");
    assert_eq!(drawings(&six, "(abcdce)"), hidden);
    // Nor are several letters that are said to stand in the place of one.
    let says = "(a) Tj /Span << /ActualText (Do not) >> BDC (b) Tj EMC";
    assert_eq!(shown(&two, says), hidden);
    // The shape may be drawn last, and stands a little over their room or is a little short of it.
    let last = with("-600 0 1200 60 re f");
    assert_eq!(drawings(&last, "(ba)"), is_read(":_"));
    let wide = with("-100 0 1400 60 re f");
    assert_eq!(drawings(&wide, "(ab)"), is_read("_:"));
    assert_eq!(drawings(&two, "(a) 60 (b)"), is_read("_:"));
    assert_eq!(drawings(&with("0 0 630 60 re f"), "(ab)"), hidden);
    // Up to five signs are drawn as one.
    assert_eq!(
        drawings(&with("0 0 3000 60 re f"), "(abcde)"),
        is_read("_:=><")
    );
    // Fonts for code join signs of one width, and no letters or digits.
    let many = |empty: (&'static str, u32), room: u32| {
        let letters = [
            ("underscore", room, "0 0 1200 60 re f"),
            (empty.0, empty.1, ""),
        ];
        drawings(&letters, "(abbbb)")
    };
    assert_eq!(many(("hyphen", 200), 400), UNREADABLE);
    for letter in ["n", "N", "seven", "eacute"] {
        assert_eq!(many((letter, 150), 600), UNREADABLE, "{letter}");
        assert_eq!(many((letter, 200), 200), UNREADABLE, "{letter}");
    }
    // Nearly as wide as each other is as wide.
    let near = |wide: u32| {
        let letters = [("underscore", 600, "0 0 1200 60 re f"), ("colon", wide, "")];
        drawings(&letters, "(ab)")
    };
    assert_eq!(near(604), is_read("_:"));
    assert_eq!(near(612), UNREADABLE);
    // But for more of the same letter.
    let signs = |own: &'static str, other: &'static str| {
        let wide = "0 0 1800 60 re f";
        drawings(&[(own, 600, wide), (other, 600, "")], "(abb)")
    };
    assert_eq!(signs("w", "uni0077"), is_read("www"));
    assert_eq!(signs("w", "v"), UNREADABLE);
    assert_eq!(signs("w", "colon"), is_read("w::"));
    assert_eq!(signs("seven", "uni0037"), UNREADABLE);
    // One that stands on another line is not below it.
    let apart = Ok(("_".to_string(), 1));
    assert_eq!(shown(&two, "(a) Tj 0 -40 Td (b) Tj"), apart);
    // One that stands in the room of the shape itself is none beside it.
    let letters = [("one", 600, "250 0 100 700 re f"), ("zero", 100, "")];
    assert_eq!(drawings(&letters, "(a) 320 (b)"), Ok(("1".to_string(), 1)));
}

// ---------------------------------------------------------------- what stands over letters

/// A page with signs in `/F2`, a colour that runs, `/S`, and states.
fn over(content: &str) -> Result<(String, u32), Why> {
    let signs = "<< /Type /Font /Subtype /Type1 /BaseFont /ZapfDingbats >>";
    let runs = |from: &str, to: &str, at: &str| {
        format!(
            "<< /ShadingType 2 /ColorSpace /DeviceGray /Coords [{at}] /Function << /FunctionType 2 /Domain [0 1] /C0 [{from}] /C1 [{to}] /N 1 >> >>"
        )
    };
    let resources = format!(
        "/ExtGState << /Half << /ca 0.5 >> /Most << /ca 0.89 >> >> /Shading << /S {} >> /Pattern << /P << /PatternType 2 /Shading {} >> >>",
        runs("0", "0.5", "300 0 380 0"),
        runs("0", "0.5", "72 0 300 0"),
    );
    let extra = Extra {
        fonts: "/F2 6 0 R",
        resources: &resources,
        objects: vec![signs.into()],
        ..Extra::default()
    };
    after(&page(content, extra))
}

/// `n` is a full square in this font, about three quarters of its size wide and high.
fn square(size: f64, x: f64, y: f64) -> String {
    format!("BT /F2 {size} Tf {x} {y} Td (n) Tj ET\n")
}

#[test]
fn q30_letters_below_other_letters_are_not_seen() {
    let all = over(&format!("{}1 g {}", line(), square(190.0, 45.0, 550.0)));
    let (text, hidden) = all.expect("read");
    assert!(!text.contains("approve"), "{text}");
    assert_eq!(hidden, 1);
    // One word of the line, by several signs, or by the line around one.
    let some: String = (0..4)
        .map(|nth| square(9.0, 91.0 + 6.5 * f64::from(nth), 659.0))
        .collect();
    let (text, _) = over(&(line() + &some)).expect("read");
    assert!(!text.contains("NOT"), "{text}");
    let round = format!(
        "{}q 1 Tr 14 w BT /F1 12 Tf 98 660 Td (I) Tj 6 0 Td (I) Tj ET Q",
        line()
    );
    assert!(!matches!(over(&round), Ok((text, _)) if text.contains("NOT")));
    // What is half clear hides nothing by itself, and what stands beside letters neither.
    let half = format!("{}q /Half gs {} Q", line(), square(190.0, 45.0, 550.0));
    assert!(over(&half).expect("read").0.contains(LINE));
    let beside = line() + &square(12.0, 180.0, 660.0);
    assert_eq!(over(&beside), is_read("Do NOT approve it. \u{25A0}"));
}

/// Several things that each let something through may let nothing through together.
#[test]
fn q30_what_is_drawn_over_letters_adds_up() {
    let veil = "1 g 60 650 200 30 re f\n";
    let with = |times: usize| over(&format!("{}q /Most gs {} Q", line(), veil.repeat(times)));
    assert_eq!(with(1), is_read(LINE));
    assert_eq!(with(2), is_hidden());
    // One thing is counted once for each letter, wherever on the page the letter stands: a veil,
    // and one line of several stretches that goes over its own way again.
    for nth in 0..36 {
        let (from, up) = (72 + nth, 620 + nth);
        let line = words(from, up, 12, LINE);
        let veil = "q /Most gs 1 g 60 600 300 80 re f Q\n".to_string();
        let up = up + 4;
        let there_and_back =
            format!("q /Most gs 1.4 w 60 {up} m 360 {up} l 60 {up} l 360 {up} l S Q\n");
        for one in [veil, there_and_back] {
            let (text, hidden) = over(&(line.clone() + &one)).expect("read");
            assert_eq!((text.trim(), hidden), (LINE, 0), "{from}: {one}");
        }
    }
    let lines: String = (0..16)
        .map(|nth| format!("60 {} m 260 {0} l S\n", 654.0 + 1.3 * f64::from(nth)))
        .collect();
    assert_eq!(over(&format!("{}1 G 1.4 w {lines}", line())), is_hidden());
    // As a line through words, and the lines of a table.
    assert_eq!(
        over(&format!(
            "{}1.4 w 60 664 m 260 664 l 60 656 m 260 656 l S",
            line()
        )),
        is_read(LINE)
    );
}

/// What a drawn letter shows is not known when its drawing mixes with the page.
#[test]
fn q30_a_drawn_letter_that_mixes_with_the_page_is_refused() {
    let with = |shape: &str, group: &str| {
        let light = "/Type /XObject /Subtype /Form /BBox [0 0 1000 1000] /Group << /S /Transparency /CS /DeviceGray >>";
        let runs = "<< /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 500 0] /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> >>";
        let extra = Extra {
            fonts: "/F2 6 0 R",
            objects: vec![
                format!("<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /A 7 0 R >> /Encoding << /Differences [97 /A] >> /FirstChar 97 /LastChar 97 /Widths [600] /Resources << /XObject << /G 8 0 R >> /ExtGState << /Mul << /BM /Multiply >> /Masked << /SMask << /S /Luminosity /G 9 0 R >> >> >> /Pattern << /P << /PatternType 2 /Shading {runs} >> >> >> >>")
                    .into_bytes(),
                stream("", format!("600 0 d0 {shape}").as_bytes()),
                stream(
                    &format!("/Type /XObject /Subtype /Form /BBox [0 0 1000 1000] {group}"),
                    b"0 0 500 700 re f",
                ),
                stream(light, b"1 g 0 0 1000 1000 re f"),
            ],
            ..Extra::default()
        };
        after(&page("BT /F2 12 Tf 72 660 Td (a) Tj ET\n", extra))
    };
    let own = "0 0 500 700 re f";
    assert_eq!(with(own, ""), is_read("A"));
    assert_eq!(with("/G Do", GROUP), is_read("A"));
    for state in ["/Mul gs", "/Masked gs", "/Pattern cs /P scn"] {
        assert_eq!(with(&format!("{state} {own}"), ""), UNREADABLE, "{state}");
    }
    for state in ["/Mul gs", "/Masked gs"] {
        let drawn = format!("{state} /G Do");
        assert_eq!(with(&drawn, GROUP), UNREADABLE, "{state}, a group");
    }
    let takes_away = "/Group << /S /Transparency /K true >>";
    assert_eq!(with("/G Do", takes_away), UNREADABLE);
}

#[test]
fn q30_a_wide_line_hides_what_it_really_covers() {
    // One dash, long enough for a word, in a line that is nearly all gap.
    let dash = format!("{}16 w [28 400] 0 d 90 664 m 360 664 l S", line());
    assert!(!over(&dash).expect("read").0.contains("NOT"));
    // Thin one way, and wide the other.
    let uneven = format!(
        "{}q 4000 0 0 0.01 0 0 cm 0.22 w 0.05 0 m 0.05 79200 l S Q",
        line()
    );
    assert!(!matches!(over(&uneven), Ok((text, _)) if text.contains("approve")));
    // The same dashes are fine or not by how large they are drawn, and a line that goes back over
    // its own way hides as much as one that does not.
    let large = format!(
        "{}q 10 0 0 10 0 0 cm 2 w [2 2.2] 0 d 6 66.4 m 26 66.4 l S Q",
        line()
    );
    assert_ne!(over(&large), is_read(LINE));
    let back = format!("{}20 w 60 664 m 260 664 l 60 666 l S", line());
    assert_eq!(over(&back), is_hidden());
    // A line ends where it ends, however wide it is.
    let short = format!("{}20 w 60 664 m 89 664 l S", line());
    assert_eq!(over(&short), is_read("NOT approve it."));
    // A line of fine dashes that goes back over itself, or on beside itself, fills its own gaps.
    for fills in [
        "60 664 m 260 664 l 60 664 l",
        "60 664 m 260 664 l 61 664 m 261 664 l",
        "90 664 m 118 664 l 91 664 m 118 664 l",
        "60 664 m 260 664 l h",
    ] {
        let own = format!("{}1 G 18 w [1 1] 0 d {fills} S", line());
        assert_eq!(over(&own), UNREADABLE, "{fills}");
    }
    // As wide as they are, and turned as the page is there.
    let four = "14 w [1 1] 0 d 60 664.3 m 260 664.3 l S ".repeat(4);
    assert_eq!(over(&(line() + &four)), UNREADABLE);
    let drawn_out = "q 4 0 0 1 0 0 cm 18 w [0.3 0.3] 0 d 15 664 m 65 664 l S Q";
    assert_eq!(over(&(line() + drawn_out)), UNREADABLE);
    // Its next stretch covers other letters, and round a bend it is still one line.
    let on = "60 664 m 105 664 l 260 664 l 260 600 l";
    assert_eq!(
        over(&format!("{}18 w [1 1] 0 d {on} S", line())),
        is_read(LINE)
    );
    let bend = "60 640 m 100 700 160 700 200 640 c";
    assert_eq!(
        over(&format!("{}6 w [1 1] 0 d {bend} S", line())),
        is_read(LINE)
    );
    // Fine dots, more gap than line.
    let dots = format!("{}16 w [1 2] 0 d 60 664 m 260 664 l S", line());
    assert_eq!(over(&dots), is_read(LINE));
}

/// A screen has no line thinner than one of its dots.
#[test]
fn q30_lines_without_width_hide_as_much_as_a_screen_shows() {
    let lines = |colour: &str, wide: f64, from: f64, to: f64, step: f64| {
        let many = (13.0 / step) as u32;
        let each: String = (0..many)
            .map(|nth| 670.0 - step * f64::from(nth))
            .map(|y| format!("{from} {y:.3} m {to} {y:.3} l "))
            .collect();
        over(&format!("{}{colour} G {wide} w {each} S", line()))
    };
    for step in [0.4, 0.5, 0.6, 0.7, 0.75] {
        for wide in [0.0, 0.1, 0.25] {
            for colour in ["1", "0"] {
                for (from, to) in [(89.0, 117.0), (60.0, 260.0)] {
                    let own = lines(colour, wide, from, to, step);
                    let is_read = matches!(&own, Ok((text, _)) if text.contains("NOT"));
                    assert!(!is_read, "{colour} {step} {wide}: {own:?}");
                }
            }
        }
    }
    assert_eq!(lines("1", 0.0, 60.0, 260.0, 3.5), is_read(LINE));
    // One line is enough for a sign that is as thin as itself, through its middle.
    let sum = words(72, 660, 12, "Sum -5");
    let minus = |colour: &str| over(&format!("{sum}{colour} G 0 w 90 663.32 m 110 663.32 l S"));
    assert_eq!(minus("1"), UNREADABLE);
    assert_eq!(minus("0"), is_read("Sum -5"));
    assert_eq!(minus("0.06"), is_read("Sum -5"));
    let red = format!("1 0 0 rg {sum}1 0 0 RG 0 w 90 663.32 m 110 663.32 l S");
    assert_eq!(over(&red), is_read("Sum -5"));
    // A line of another colour is seen there itself, as the one through struck-out words is. Not
    // where the paper is dark: there it hides the sign.
    let through = |colour: &str, wide: f64| {
        format!("{colour} RG {wide} w 90 663.32 m 110 663.32 l S\n{colour} rg")
    };
    // In smaller letters, of which a sign is no higher than a dot of the screen.
    let small = words(80, 661, 8, "Sum -5");
    for wide in [0.0, 0.3, 1.2] {
        for colour in ["1 0 0", "0 0 1", "0.5 0.5 0.5"] {
            let struck = format!("0 g {sum}{}", through(colour, wide));
            assert_eq!(over(&struck), is_read("Sum -5"), "{colour} {wide}");
        }
        for ground in [
            "0 g 60 650 200 30 re f\n",
            "0 G 30 w 60 665 m 260 665 l S\n",
            "BT /F2 80 Tf 60 630 Td (n) Tj ET\n",
            "q 200 0 0 30 60 650 cm BI /W 1 /H 1 /CS /G /BPC 8 ID \u{1} EI Q\n",
        ] {
            let on_dark = format!("{ground}0 0 1 rg {small}{}", through("0 0 0", wide));
            let own = over(&on_dark);
            let is_read = matches!(&own, Ok((text, _)) if text.contains("Sum -5"));
            assert!(!is_read, "{ground} {wide}: {own:?}");
        }
        for ground in ["1 g", "1 1 0 rg"] {
            let on_light = format!("{ground} 60 650 200 30 re f 0 g {sum}");
            let struck = on_light + &through("0 0 1", wide);
            assert_eq!(over(&struck), is_read("Sum -5"), "{ground} {wide}");
        }
        let own = over(&format!("0 g {sum}{}", through("0.9 0.9 0.9", wide)));
        assert!(
            !matches!(&own, Ok((text, _)) if text.contains("-5")),
            "{own:?}"
        );
    }
    // Of many lines each hides more, whatever their colour.
    let all: String = (0..14)
        .map(|nth| 657 + nth)
        .map(|y| format!("89 {y} m 117 {y} l S "))
        .collect();
    let own = over(&format!("{}0 0 1 RG 0.1 w {all}", line()));
    assert!(
        !matches!(&own, Ok((text, _)) if text.contains("NOT")),
        "{own:?}"
    );
}

/// Text that is struck out is read, with its small signs, however the line falls on them.
#[test]
fn q29_text_with_a_line_through_it_is_read() {
    let text = "The co-owner re-signed a 24-month sub-contract - end-users pay 3-7";
    // Every one of its lines and signs is there.
    let whole = is_read(&[text; 30].join("\n"));
    for size in [6.0, 7.5, 9.0, 10.5, 12.0] {
        for colour in ["0", "1 0 0"] {
            let lines = (0..30).map(|nth| 640.0 - 1.4 * size * f64::from(nth));
            let each = lines.map(|y| {
                let line = y + size * 0.26;
                // Underlined as well.
                let under = y - size * 0.1;
                let rgb = if colour == "0" { "G" } else { "RG" };
                format!("BT /F1 {size} Tf 72 {y} Td ({text}) Tj ET\n{colour} {rgb} {} w 72 {line} m 440 {line} l 72 {under} m 440 {under} l S\n", size * 0.05)
            });
            assert_eq!(plain(&each.collect::<String>()), whole, "{size} {colour}");
        }
    }
    let page_of = |up: f64, wide: f64, as_lines: bool| {
        let each = |nth: u32| {
            let y = 640.0 - 14.0 * f64::from(nth);
            let line = match as_lines {
                true => format!("{wide} w 72 {0:.2} m 420 {0:.2} l S\n", y + up),
                false => format!("72 {:.2} 348 {wide} re f\n", y + up - wide / 2.0),
            };
            format!("BT /F1 10 Tf 72 {y} Td ({text}) Tj ET\n{line}")
        };
        (0..30).map(each).collect::<String>()
    };
    for up in [2.2, 2.4, 2.6, 2.8, 3.0, 3.2] {
        for wide in [0.4, 0.5, 0.6, 0.7, 1.0] {
            for as_lines in [true, false] {
                let own = plain(&page_of(up, wide, as_lines));
                assert_eq!(own, whole, "{up} {wide} {as_lines}");
            }
        }
    }
    // The line through a hyphen or a `=` by itself is no longer than that, and is one too. Through a
    // point it makes one of it.
    let last = |sign: &str, wide: f64| {
        let line = format!("1 w 72 663.1 m {:.2} 663.1 l S", 72.0 + 12.0 * wide);
        let text = format!("BT /F1 12 Tf 72 660 Td ({sign} kept) Tj ET\n");
        marked(&page(&(text + &line), Extra::default()))
    };
    let whole = |text: &str| Ok(vec![(text.to_string(), vec![])]);
    assert_eq!(last("-", 0.333), whole("- kept"));
    assert_eq!(last("=", 0.584), whole("= kept"));
    assert_eq!(last("\\226", 0.556), whole("\u{2013} kept"));
    assert_eq!(last("\\227", 1.0), whole("\u{2014} kept"));
    assert_eq!(
        last("\\267", 0.35),
        Ok(vec![("kept".to_string(), vec![Mark::Partly])])
    );
}

/// Where a letter is looked at everyone can read in Delego's code, so there is more than that.
#[test]
fn q30_what_leaves_only_the_points_that_are_looked_at_is_refused() {
    let boxes = |slit: f64| {
        let mut from = 655.0;
        let mut all = String::from("1 g ");
        for row in 0..4 {
            let middle = 660.0 + 8.62 * (2.0 * f64::from(row) + 1.0) / 6.0;
            let to = if row == 3 { 673.0 } else { middle - slit / 2.0 };
            all += &format!("89 {from:.3} 28 {:.3} re f ", to - from);
            from = middle + slit / 2.0;
        }
        all
    };
    // The number is what somebody changes until a file is read as they like.
    for slit in [0.05, 0.25, 0.35, 0.45, 0.6] {
        for nth in 0..60 {
            let own = plain(&format!("{}{} % {nth}\n", line(), boxes(slit)));
            let is_read = matches!(&own, Ok((text, _)) if text.contains("NOT"));
            assert!(!is_read, "{slit} {nth}: {own:?}");
        }
    }
    // The other way round: small boxes on those points hide nothing.
    let mut dots = String::from("1 g ");
    for x in 0..60 {
        for row in 0..3 {
            let middle = 660.0 + 8.62 * (2.0 * f64::from(row) + 1.0) / 6.0;
            dots += &format!(
                "{:.2} {:.2} 0.1 0.3 re f ",
                91.0 + 0.4 * f64::from(x),
                middle - 0.15
            );
        }
    }
    let own = plain(&(line() + &dots));
    assert!(own == UNREADABLE || own == is_read(LINE), "{own:?}");
}

/// Where a page is read as holding this word.
fn shows(own: &Result<(String, u32), Why>, word: &str) -> bool {
    matches!(own, Ok((text, _)) if text.contains(word))
}

/// The same letters in white over black ones leave nothing of them, or only a rim. They are read as
/// white ones, once.
#[test]
fn q30_letters_painted_over_in_their_own_form_are_not_seen() {
    let with = |content: &str| {
        let reading = read(&page(&(line() + content), Extra::default())).expect("read");
        let parts = reading.parts().skip(1);
        let parts = parts.map(|part| (part.text.to_string(), part.marks.to_vec()));
        parts.collect::<Vec<_>>()
    };
    let not = |colour: &str| format!("{colour} BT /F1 12 Tf 90.67 660 Td (NOT) Tj ET\n");
    for white in [
        not("1 g"),
        not("1 g 1 G 2 Tr 0.5 w"),
        not("1 g 1 G 2 Tr 3 w") + "0 Tr 0 g\n",
        not("0.97 g"),
    ] {
        assert_eq!(with(&white), [(LINE.to_string(), vec![Mark::White])]);
    }
    // One colour over another is seen, and a line around letters as well.
    for colour in ["1 0 0 rg", "0.6 g", "1 0 0 RG 1 Tr 0.5 w"] {
        assert_eq!(with(&not(colour)), [(LINE.to_string(), vec![])], "{colour}");
    }
    // Black boxes that fill what is open in the letters and around them.
    let own = plain(&format!("{}0 g 90 657 28 14 re f\n", line()));
    assert!(!shows(&own, "NOT"), "{own:?}");
    // Letters of three boxes, and white boxes on just those.
    let glyph = b"900 0 d0 100 0 80 700 re 100 620 500 80 re 100 0 500 80 re f";
    let font = "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /C 7 0 R >> /Encoding << /Differences [97 /C] >> /FirstChar 97 /LastChar 97 /Widths [900] /Resources << >> >>";
    for (size, wider) in [(12, 0.0), (24, 0.0), (24, 0.3), (40, 0.2)] {
        let boxes: String = [(100, 0, 80, 700), (100, 620, 500, 80), (100, 0, 500, 80)]
            .map(|own| <[i32; 4]>::from(own).map(|part| f64::from(part * size) / 1000.0))
            .map(|[x, y, wide, high]| {
                let (x, y) = (72.0 + x - wider, 640.0 + y - wider);
                format!(
                    "{x} {y} {} {} re f ",
                    wide + 2.0 * wider,
                    high + 2.0 * wider
                )
            })
            .concat();
        let content = |over: &str| {
            let extra = Extra {
                fonts: "/F2 6 0 R",
                objects: vec![font.into(), stream("", glyph)],
                ..Extra::default()
            };
            page(
                &format!("BT /F2 {size} Tf 72 640 Td (a) Tj ET\n{over}"),
                extra,
            )
        };
        assert_eq!(after(&content("")), is_read("C"));
        let own = after(&content(&format!("1 g {boxes}")));
        assert!(!shows(&own, "C"), "{size} {wider}: {own:?}");
    }
}

/// Programs that show a page on a screen give a box, a picture and a window every dot that they
/// touch, however thin these are.
#[test]
fn q30_thin_things_hide_as_much_as_a_screen_fills() {
    let up = |step: f64, one: &dyn Fn(f64) -> String| {
        let many = (16.0 / step) as u32;
        let each = (0..many).map(|nth| one(656.0 + step * f64::from(nth)));
        each.collect::<String>()
    };
    let picture = |high: f64| {
        move |y: f64| {
            format!("q 29 0 0 {high} 90 {y:.3} cm BI /W 1 /H 1 /CS /G /BPC 8 /F /AHx ID FF> EI Q\n")
        }
    };
    let cases = [
        up(0.75, &|y| format!("90 {y:.3} 29 0.05 re f ")),
        up(0.75, &|y| format!("90 {y:.3} 29 0.3 re f ")),
        up(0.75, &|y| format!("90 {y:.3} 29 0.05 re ")) + "f",
        up(1.5, &|y| format!("90 {y:.3} 29 0.76 re f ")),
        up(1.5, &|y| format!("90 {y:.3} 29 0.8 re f ")),
        up(0.75, &|y| format!("90 {y:.3} 29 0 re f ")),
        up(0.75, &|y| {
            format!("90 {y:.3} m 119 {y:.3} l 119 {:.3} l h f ", y + 0.04)
        }),
        up(0.75, &|y| {
            format!("q 90 {y:.3} 29 0.05 re W n 60 640 200 40 re f Q ")
        }),
        up(0.75, &picture(0.05)),
        up(1.5, &picture(0.76)),
        (0..39)
            .map(|nth| 90.0 + 0.75 * f64::from(nth))
            .map(|x| format!("{x:.3} 656 0.05 15 re f "))
            .collect(),
    ];
    for (nth, thin) in cases.iter().enumerate() {
        for _ in 0..4 {
            let own = plain(&format!("{}1 g 1 G {thin}\n", line()));
            assert!(!shows(&own, "NOT"), "{nth}: {own:?}");
        }
    }
    // Some programs draw nothing where a box has no height.
    let flat = plain(&format!("{}1 g 1 G {}\n", line(), cases[5]));
    assert_eq!(flat, UNREADABLE);
    // Four of them are enough for a minus or a point.
    let few = |text: &str, x: f64, y: f64| {
        let boxes: String = (0..4)
            .map(|nth| y + 0.75 * f64::from(nth))
            .map(|y| format!("{x} {y:.3} 9 0.05 re f "))
            .collect();
        plain(&format!("{}1 g {boxes}\n", words(72, 660, 12, text)))
    };
    let minus = few("Sum -5 EUR", 98.0, 662.0);
    assert!(!shows(&minus, "5"), "{minus:?}");
    let point = few("Dose 7.5 mg", 107.3, 659.7);
    assert!(!shows(&point, "7.5") && !shows(&point, "75"), "{point:?}");
    // One that touches nothing hides nothing: the line of a form below its text, and a box beside.
    let below = format!("{}0 g 60 655.5 200 0.5 re f 1 g 60 672 200 9 re f", line());
    assert_eq!(plain(&below), is_read(LINE));
}

/// Slits that run where letters are looked at show no more of them than others do.
#[test]
fn q30_slits_do_not_show_what_is_covered() {
    // The rows of the nine places, for letters 8.62 high.
    let rows = [0, 1, 2].map(|row| 660.0 + 8.62 * (2.0 * f64::from(row) + 1.0) / 6.0);
    let between = |open: f64| {
        let edges = rows
            .map(|row| [row - open / 2.0, row + open / 2.0])
            .concat();
        let from = std::iter::once(657.0).chain([edges[1], edges[3], edges[5]]);
        let to = [edges[0], edges[2], edges[4], 672.0];
        from.zip(to)
            .map(|(from, to)| format!("89 {from:.3} 28.5 {:.3} re f ", to - from))
            .collect::<String>()
    };
    // Lines as near one another as a screen's dots, but not over those rows.
    let hairs = |off: f64| {
        let gap = 0.375 + off;
        let ends = [rows[0] - gap, rows[2] + gap];
        let outside = (0..4).flat_map(|nth| {
            let further = 0.7 * f64::from(nth);
            [ends[0] - further, ends[1] + further]
        });
        let inside = [(rows[0], rows[1]), (rows[1], rows[2])];
        let inside = inside.into_iter().flat_map(|(low, high)| {
            let room = high - low - 2.0 * gap;
            let many = (room / 0.72).round().max(1.0) as u32;
            (0..=many).map(move |nth| low + gap + room * f64::from(nth) / f64::from(many))
        });
        outside
            .chain(inside)
            .map(|y| format!("89 {y:.3} m 118 {y:.3} l S "))
            .collect::<String>()
    };
    let runs = |boxes: &str| over(&format!("{}/Pattern cs /P scn {boxes}\n", line()));
    for nth in 0..12 {
        for open in [0.52, 0.69, 0.8] {
            let own = plain(&format!("{}1 g {} % {nth}\n", line(), between(open)));
            assert!(!shows(&own, "NOT"), "{open} {nth}: {own:?}");
        }
        for off in [0.0, 0.03, 0.1] {
            let own = plain(&format!("{}1 G 0 w {} % {nth}\n", line(), hairs(off)));
            assert!(!shows(&own, "NOT"), "{off} {nth}: {own:?}");
        }
        // Of a colour that runs nobody knows what it hides.
        for open in [0.02, 0.3, 0.5] {
            let own = runs(&format!("{} % {nth}", between(open)));
            assert!(!shows(&own, "NOT"), "{open} {nth}: {own:?}");
        }
    }
    // Upright slits, as many and as far apart as the other places are, and over the nine.
    let large = words(72, 640, 40, "H");
    for cells in [23, 32, 46] {
        for open in [0.05, 0.15, 0.25] {
            let (from, wide) = (72.0 + 40.0 * 0.079, 40.0 * 0.562);
            let step = wide / f64::from(cells);
            let boxes: String = (-2..cells + 2)
                .map(|nth| from + step * (f64::from(nth) + open))
                .map(|x| format!("{x:.4} 638 {:.4} 33 re f ", step * (1.0 - open)))
                .collect();
            for nth in 0..12 {
                let own = plain(&format!("{large}1 g {boxes} % {nth}\n"));
                assert!(!shows(&own, "H"), "{cells} {open} {nth}: {own:?}");
            }
        }
    }
}

/// Dashes that leave the gaps open hide what is below the dashes, and thin ones as well.
#[test]
fn q30_thin_dashes_hide_only_where_they_are() {
    let rows = |step: f64, dashes: &str| {
        let each: String = (0..14)
            .map(|nth| 656.0 + step * f64::from(nth))
            .map(|y| format!("90 {y:.2} m 119 {y:.2} l S "))
            .collect();
        over(&format!("{}{dashes} {each}", line()))
    };
    // A dash at the beginning of each, and none in the word.
    assert_eq!(rows(1.4, "1 G 1.4 w [0.5 60] 0.5 d"), is_read(LINE));
    assert_eq!(rows(1.4, "1 0 0 RG 1.4 w [1 60] 0 d"), is_read(LINE));
    // As long as the word is.
    let own = rows(1.4, "1 G 1.4 w [30 10] 0 d");
    assert!(!shows(&own, "NOT"), "{own:?}");
    let own = rows(0.7, "1 G 0.1 w [30 10] 0 d");
    assert!(!shows(&own, "NOT"), "{own:?}");
    // The dotted border of a cell goes beside its text.
    let border = format!("{}0.5 w [1 1] 0 d 70 656 110 16 re S", line());
    assert_eq!(over(&border), is_read(LINE));
}

/// Text on a line of dots, as forms are filled in.
#[test]
fn q29_text_on_a_line_of_dots_is_read() {
    let dots = ".".repeat(50);
    for (label, x, text) in [
        ("E-mail: ", 116.0, "j.doe@pay.example"),
        ("Name: ", 112.0, "J. Janssens N.V."),
        ("Name: ", 112.0, "St. Jan b.v.b.a."),
        ("VAT: ", 104.0, "T.V.A. BE"),
        ("At: ", 96.0, "No. 5 bis"),
    ] {
        for nth in 0..12 {
            let own = plain(
                &(put(72.0, 660.0, &format!("{label}{dots}"))
                    + &put(x + 0.28 * f64::from(nth), 660.4, text)),
            );
            let (own, _) = own.expect("read");
            let is_there = text.split(' ').all(|word| own.contains(word));
            assert!(is_there, "{text} {nth}: {own}");
        }
    }
    // Of a number nobody can say whether one of the dots is its point.
    for nth in 0..12 {
        let line = put(72.0, 660.0, &format!("Pay: {dots}"));
        let own = plain(&(line + &put(100.0 + 0.28 * f64::from(nth), 660.4, "15")));
        assert_eq!(own, UNREADABLE, "{nth}");
    }
    // So too of one dot right between a digit and a letter of a word, on either side.
    let middle = |nth: f64| 72.0 + 12.0 * (2.279 + 0.278 * nth + 0.139);
    for (word, before) in [("ra4b", 1.4325), ("rab4", 1.455)] {
        let line = put(72.0, 660.0, &format!("Pay: {dots}"));
        let own = plain(&(line + &put(middle(6.0) - 12.0 * before, 660.0, word)));
        assert_eq!(own, UNREADABLE, "{word}");
    }
    // A dot below something that some programs draw is not said to be written on.
    let boxes: String = (0..6)
        .map(|nth| 659.0 + 0.5 * f64::from(nth))
        .map(|y| format!("110 {y:.2} 30 0.05 re f "))
        .collect();
    let line = put(72.0, 660.0, &format!("Pay: {dots}"));
    assert_eq!(plain(&format!("{line}1 g {boxes}\n")), UNREADABLE);
}

/// A point that stands in its own place beside a letter is none of a form's, though it is one of
/// three in a row.
#[test]
fn q30_a_point_between_a_sign_and_a_number_is_kept() {
    for (left, wide, right) in [
        ("$", 0.556, "15 per page"),
        ("B", 0.667, "1"),
        ("v", 0.5, "1"),
        ("-", 0.333, "15"),
        ("x", 0.5, "l"),
        ("4", 0.556, "b"),
    ] {
        let at = 72.0 + 14.0 * (wide - 0.03);
        let sign = |x: f64, text: &str| format!("BT /F1 14 Tf {x:.3} 660 Td ({text}) Tj ET\n");
        let dots = sign(at - 7.0, ".") + &sign(at, ".") + &sign(at + 7.0, ".");
        // The two others are taken away again.
        let boxes = format!(
            "1 g {:.3} 659 2.8 4 re {:.3} 659 2.8 4 re f 0 g ",
            at - 7.0,
            at + 7.0
        );
        let words = sign(72.0, left) + &sign(72.0 + 14.0 * (wide + 0.14), right);
        let own = plain(&(dots + &boxes + &words));
        let all = format!("{left}.{right}");
        assert!(own == UNREADABLE || shows(&own, &all), "{all}: {own:?}");
    }
}

/// Two of the same letter are two, whatever was drawn twice further along the line.
#[test]
fn q30_a_letter_is_no_shadow_because_of_others_far_away() {
    let twice = |size: f64, step: f64, x: f64, sign: &str| {
        let back = 1000.0 * (352.0 - x) / size + 556.0;
        let one = |x: f64| format!("BT /F1 {size} Tf {x} 645 Td [(_) {back} ({sign})] TJ ET\n");
        one(352.0) + &one(352.0 + step)
    };
    for (size, step) in [(12.0, 1.75), (24.0, 3.55)] {
        for (before, wide, sign) in [
            ("Class ", 2.89, "I"),
            ("Room ", 3.0, "1"),
            ("Bi", 0.889, "l"),
        ] {
            let label = format!("BT /F1 {size} Tf 72 645 Td ({before}) Tj ET\n");
            let own = plain(&(label + &twice(size, step, 72.0 + size * wide, sign)));
            let one = format!("{before}{sign}");
            let is_one = matches!(&own, Ok((text, _)) if text.starts_with(&one)
                && !text[one.len()..].starts_with(sign));
            assert!(!is_one, "{size} {one}: {own:?}");
        }
    }
}

// ---------------------------------------------------------------- a part of a letter, a colour

/// What a page is read as after its first line, with what is said of each part.
fn marked(file: &[u8]) -> Result<Vec<(String, Vec<Mark>)>, Why> {
    let reading = read(file).map_err(|refusal| refusal.why)?;
    let parts = reading.parts().skip(1);
    let parts = parts.map(|part| (part.text.to_string(), part.marks.to_vec()));
    Ok(parts.collect())
}

/// Whether a page is read as this one text, with this said of it at least, or refused.
fn says(own: &Result<Vec<(String, Vec<Mark>)>, Why>, text: &str, mark: Mark) -> bool {
    match own {
        Ok(parts) => {
            matches!(&parts[..], [(all, marks)] if all == text && marks.contains(&mark))
        }
        Err(why) => *why == Why::UnreadableText,
    }
}

/// An `8` without its left side is a `3` to a person, and an `E` without its foot an `F`. What
/// letter is left nobody can say, but that something is gone.
#[test]
fn q30_a_letter_of_which_a_part_is_covered_is_said_to_be_so() {
    const PAY: &str = "Pay 8800 EUR";
    for size in [9.0, 14.0, 24.0] {
        let boxes = [0.0, 0.556].map(|nth| {
            let [x, y] = [2.021 + nth, 0.205].map(|own| own * size);
            [72.0 + x, 640.0 + y, 0.135 * size, 0.315 * size]
        });
        let each = |of: &dyn Fn([f64; 4]) -> String| boxes.map(of).concat();
        let filled = each(&|[x, y, wide, high]| format!("{x:.3} {y:.3} {wide:.3} {high:.3} re "));
        let lines = each(&|[x, y, wide, high]| {
            let (x, to) = (x + wide / 2.0, y + high);
            format!("{wide:.3} w {x:.3} {y:.3} m {x:.3} {to:.3} l S ")
        });
        let pictures = each(&|[x, y, wide, high]| {
            format!(
                "q {wide:.3} 0 0 {high:.3} {x:.3} {y:.3} cm BI /W 1 /H 1 /CS /G /BPC 8 /F /AHx ID FF> EI Q\n"
            )
        });
        let text = format!("BT /F1 {size} Tf 72 640 Td ({PAY}) Tj ET\n");
        for own in [
            format!("{text}1 g {filled}f"),
            format!("{text}1 G {lines}"),
            format!("{text}{pictures}"),
            format!("q 0 0 612 792 re {filled}W* n {text}Q"),
            format!("1 1 0.6 rg 60 630 220 40 re f 0 g {text}1 1 0.6 rg {filled}f"),
        ] {
            let read = marked(&page(&own, Extra::default()));
            assert!(says(&read, PAY, Mark::Partly), "{size} {own}: {read:?}");
        }
        // Beside them it takes nothing away.
        let beside = format!("{text}1 g 60 600 300 {:.2} re f", 40.0 - 0.3 * size - 1.0);
        let read = marked(&page(&beside, Extra::default()));
        assert_eq!(read, Ok(vec![(PAY.to_string(), vec![])]));
    }
    for (word, [x, y, wide, high]) in [
        ("BILL", [0.165, -0.04, 0.6, 0.31]),
        ("E 7", [0.165, -0.04, 0.6, 0.12]),
        ("R 7", [0.17, -0.04, 0.6, 0.335]),
        ("hot", [0.0, 0.54, 0.2, 0.3]),
    ] {
        let [x, y, wide, high] = [72.0 + 14.0 * x, 640.0 + 14.0 * y, 14.0 * wide, 14.0 * high];
        let own = format!(
            "BT /F1 14 Tf 72 640 Td ({word}) Tj ET\n1 g {x:.3} {y:.3} {wide:.3} {high:.3} re f"
        );
        let read = marked(&page(&own, Extra::default()));
        assert!(says(&read, word, Mark::Partly), "{word}: {read:?}");
    }
}

/// Some programs draw each paragraph in a room of its own, in which the foot of a `y` just has no
/// room. Nobody misses so little, and a file is not marked at one reading and not at the next.
#[test]
fn q29_a_letter_that_lacks_a_hair_is_read_as_whole() {
    const DAY: &str = "gypsy day";
    // The letters reach 2.57 below their line.
    let within = |below: f64| {
        let foot = 640.0 - below;
        let own = format!("q 60 {foot:.2} 300 30 re W n BT /F1 12 Tf 72 640 Td ({DAY}) Tj ET Q");
        page(&own, Extra::default())
    };
    for _ in 0..40 {
        assert_eq!(marked(&within(2.45)), Ok(vec![(DAY.to_string(), vec![])]));
    }
    let cut = marked(&within(1.2));
    assert!(says(&cut, DAY, Mark::Partly), "{cut:?}");
}

/// A line over letters takes nothing away while it is seen itself.
#[test]
fn q30_what_covers_a_line_over_letters_covers_the_letters_too() {
    const PAY: &str = "Pay 8800 EUR";
    // The left side of the upper round of each 8.
    let left = |by: f64, wide: f64| {
        let each = [100.3, 108.1].map(|x| format!("{:.2} 642.9 {wide} 4.4 re f ", x + by));
        each.concat()
    };
    let drawn = |over: &str| {
        let text = format!("0 g BT /F1 14 Tf 72 640 Td ({PAY}) Tj ET\n");
        marked(&page(&(text + over), Extra::default()))
    };
    let line = left(0.2, 1.48);
    let seen = drawn(&format!("0.5 0 0 rg {line}"));
    assert_eq!(seen, Ok(vec![(PAY.to_string(), vec![])]));
    // What only darkens leaves both to be seen.
    let marker = format!("0.5 0 0 rg {line} /Mul gs 1 1 0.6 rg 60 636 200 18 re f");
    let resources = "/ExtGState << /Mul << /BM /Multiply >> >>";
    let extra = Extra {
        resources,
        ..Extra::default()
    };
    let content = format!("0 g BT /F1 14 Tf 72 640 Td ({PAY}) Tj ET\n{marker}");
    let seen = marked(&page(&content, extra));
    assert_eq!(seen, Ok(vec![(PAY.to_string(), vec![])]));
    for over in [
        format!("0.5 0 0 rg {line} 1 g {}", left(0.0, 1.9)),
        format!("0 g {line} 1 g {}", left(0.0, 1.9)),
        format!("0.5 0 0 rg {line} 1 g {line}"),
    ] {
        let own = drawn(&over);
        assert!(says(&own, PAY, Mark::Partly), "{over}: {own:?}");
    }
}

/// A line that goes along the text leaves a point there to see. One that stands on it makes another
/// sign of the two.
#[test]
fn q30_an_upright_line_over_a_point_is_another_sign() {
    const DOSE: &str = "Dose 7.5 mg";
    let with = |over: &str| {
        let text = format!("0 g BT /F1 14 Tf 72 640 Td ({DOSE}) Tj ET\n");
        marked(&page(&(text + over), Extra::default()))
    };
    // The point is about 1.5 wide and high, at 117.6.
    for x in [117.3, 117.6, 118.0, 118.4, 118.8] {
        for over in [
            format!("0 G 1.4 w {x} 640 m {x} 650 l S"),
            format!("0.2 G 1.4 w {x} 640 m {x} 650 l S"),
            format!("0 g {} 640 1.4 10 re f", x - 0.7),
        ] {
            let own = with(&over);
            // The line stands between two numbers then, or beside what is left of the point.
            let after = [".5", " 5", "\t5", "\t.5", ".\t5"];
            let is_said = after
                .iter()
                .any(|after| says(&own, &format!("Dose 7{after} mg"), Mark::Partly));
            assert!(is_said, "{over}: {own:?}");
        }
    }
    let along = with("0 G 1.4 w 110 640.7 m 130 640.7 l S");
    assert_eq!(along, Ok(vec![(DOSE.to_string(), vec![])]));
}

/// Three dots with one of them right between two letters of a word are no form's: a person reads
/// the one as a point.
#[test]
fn q30_a_dot_between_two_letters_is_a_point_of_theirs() {
    let set = |x: f64, text: &str| format!("BT /F1 14 Tf {x:.3} 645 Td ({text}) Tj ET\n");
    for (before, wide, after, step, off) in [
        ("acmer", 2.778, "eu", 0.3, -0.07),
        ("acmer", 2.778, "eu", 0.36, -0.07),
        ("acmer", 2.778, "eu", 0.5, -0.07),
        ("P", 0.667, "A", 0.36, -0.09),
        ("nv", 1.056, "be", 0.36, 0.0),
        ("for", 1.167, "l", 0.36, -0.07),
        ("offer", 2.001, "eu", 0.4, -0.07),
        ("acmey", 2.945, "eu", 0.4, -0.03),
    ] {
        let middle = 72.0 + 14.0 * (wide + off - 0.139);
        let dots: String = [-1.0, 0.0, 1.0]
            .map(|nth| set(middle + 14.0 * step * nth, "."))
            .concat();
        let own = plain(&(dots + &set(72.0, &format!("{before}{after}"))));
        let all = format!("{before}.{after}");
        assert!(own == UNREADABLE || shows(&own, &all), "{all}: {own:?}");
    }
}

/// A letter that is drawn as very thin boxes, a dot of a screen apart, hides on a screen all that is
/// below it, wherever it says that it stands.
#[test]
fn q30_thin_boxes_in_a_drawn_letter_hide_as_they_do_elsewhere() {
    // Over `NOT`, which begins at 90 and ends at 115, from a letter that begins at 180.
    let strips = |step: f64, high: f64, color: &str| {
        let boxes: String = (0..(16.0 / step) as usize)
            .map(|nth| (nth as f64 * step - 4.0) * 1000.0 / 12.0)
            .map(|y| format!("-7500 {y:.1} 2167 {:.1} re f ", high * 1000.0 / 12.0))
            .collect();
        let glyph = format!("900 0 d0 {boxes}");
        let how = format!("{color} (a) Tj");
        drawn_font(glyph.as_bytes(), "/ToUnicode 8 0 R", &how)
    };
    for (step, high) in [(0.75, 0.05), (0.75, 0.2), (0.75, 0.3), (1.5, 0.76)] {
        let own = after(&strips(step, high, "1 g"));
        assert!(!shows(&own, "NOT"), "{step} {high}: {own:?}");
    }
}

/// A letter in the colour that it is drawn on is not seen. The same one in another colour below it is
/// not either.
#[test]
fn q30_letters_again_in_the_colour_of_their_ground_are_not_seen() {
    let ground = |colour: &str| format!("{colour} rg 60 652 200 18 re f 0 g ");
    let not = |colour: &str, how: &str| {
        format!("q {colour} rg {colour} RG {how} BT /F1 12 Tf 90.01 660 Td (NOT) Tj ET Q\n")
    };
    let read = |content: &str| marked(&page(content, Extra::default()));
    let (yellow, grey) = ("1 1 0.6", "0.85 0.85 0.85");
    for (colour, over) in [
        (yellow, not(yellow, "").repeat(4)),
        (yellow, not(yellow, "2 Tr 1.5 w")),
        (yellow, not(yellow, "2 Tr 3 w")),
        (yellow, not(yellow, "1 Tr 2.5 w")),
        (yellow, not("0.95 1 0.6", "2 Tr 1.5 w")),
        (grey, not(grey, "2 Tr 0.8 w").repeat(4)),
    ] {
        let own = read(&(ground(colour) + &line() + &over));
        assert!(says(&own, LINE, Mark::White), "{colour} {over}: {own:?}");
    }
    // On a line as wide as that ground.
    let on_line = format!("{yellow} RG 18 w 60 661 m 260 661 l S {yellow} rg ") + &line();
    let own = read(&on_line);
    assert_eq!(own, Ok(vec![(LINE.to_string(), vec![Mark::White])]));
    // A thin line around dark letters leaves them dark.
    let lined = "1 G 0.3 w 2 Tr ".to_string() + &line();
    let own = read(&lined);
    assert_eq!(own, Ok(vec![(LINE.to_string(), vec![])]));
    // A wide one hides them, as thin as a letter's stems are. White is always said.
    let own = read(&("1 G 1.2 w 2 Tr ".to_string() + &line()));
    assert_eq!(own, Ok(vec![(LINE.to_string(), vec![Mark::White])]));
    let own = read(&(ground(yellow) + &format!("{yellow} RG 1.2 w 2 Tr ") + &line()));
    assert_eq!(own, Ok(vec![(LINE.to_string(), vec![Mark::White])]));
    let own = read(&(ground(yellow) + &format!("{yellow} RG 0.3 w 2 Tr ") + &line()));
    assert_eq!(own, Ok(vec![(LINE.to_string(), vec![])]));
    // Once, in a colour that nobody can tell from that of its ground.
    let own = read(&(ground(yellow) + "1 1 0.62 rg " + &line()));
    assert_eq!(own, Ok(vec![(LINE.to_string(), vec![Mark::White])]));
    // Another colour is seen there, and the same one where the ground is another. White is always said.
    let white = read(&(ground("0 0 0.4") + "1 g " + &line()));
    assert_eq!(white, Ok(vec![(LINE.to_string(), vec![Mark::White])]));
    for content in [
        ground(yellow) + &line() + &not("1 0 0", "2 Tr 0.3 w"),
        ground("0 0 0.4") + &format!("{yellow} rg ") + &line(),
    ] {
        assert_eq!(read(&content), Ok(vec![(LINE.to_string(), vec![])]));
    }
    // Letters that are said to be those of the word, and are boxes in the colour of the ground.
    let boxes = [("N", 722), ("O", 778), ("T", 611)];
    let shapes = boxes.map(|(_, wide)| format!("0 -250 {wide} 1000 re f"));
    let letters: Vec<_> = boxes
        .iter()
        .zip(&shapes)
        .map(|((name, wide), shape)| (*name, *wide, &**shape))
        .collect();
    let how = format!(
        "ET {}{}{yellow} rg BT /F2 12 Tf 90.01 660 Td (abc) Tj",
        ground(yellow),
        line()
    );
    let own = marked(&shown_file(&letters, &how));
    assert!(says(&own, LINE, Mark::White), "{own:?}");
}

/// The bars of a chart may be lines as wide as they are. A label above them, in their colour, stands
/// on the page and not on them.
#[test]
fn q29_letters_beyond_the_end_of_a_wide_line_are_not_white() {
    let bars = |cap: &str, each: &str| {
        let bars: String = [90, 130, 170]
            .map(|x| each.replace('X', &x.to_string()))
            .concat();
        let content = format!("q {cap} 40 w {bars} S Q {}", line());
        marked(&page(&content, Extra::default()))
    };
    let plain = Ok(vec![(LINE.to_string(), vec![])]);
    let white = Ok(vec![(LINE.to_string(), vec![Mark::White])]);
    let ends_below = "X 500 m X 648 l ";
    assert_eq!(bars("", ends_below), plain);
    assert_eq!(bars("", "X 500 m X 648 l S "), plain);
    // From above down to the line, and through it.
    assert_eq!(bars("", "X 680 m X 675 l "), plain);
    assert_eq!(bars("", "X 500 m X 690 l "), white);
    // Ends that reach half the width farther.
    assert_eq!(bars("2 J", ends_below), white);
}

/// A line that is wider than its path is long, or than that is round, covers a word as programs show
/// it: the two sides of such a line pass each other, but it has no hole there.
#[test]
fn q30_a_line_wider_than_its_path_is_long_covers_what_is_below_it() {
    let over = |path: &str| {
        let word = words(76, 660, 12, "NOT");
        plain(&format!("{word} q 1 0 0 RG {path} Q"))
    };
    let circle = |across: f64| {
        let (x, y, off) = (88.0, 664.0, across * 0.5523);
        let (left, right, low, high) = (x - across, x + across, y - across, y + across);
        format!(
            "{right} {y} m {right} {a} {b} {high} {x} {high} c {c} {high} {left} {a} {left} {y} c \
             {left} {d} {c} {low} {x} {low} c {b} {low} {right} {d} {right} {y} c h S",
            a = y + off,
            b = x + off,
            c = x - off,
            d = y - off,
        )
    };
    let covers = [
        "1 j 60 w 84 660 8 8 re S".to_string(),
        "2 j 60 w 84 660 8 8 re S".to_string(),
        "60 w 84 660 8 8 re S".to_string(),
        "2 j 60 w 80 663 m 96 668 l 96 665 l S".to_string(),
        "1 j 60 w 102 662 m 80 667 l 80 666 l S".to_string(),
        "1 j 60 w 90 668 m 92 660 l 86 660 l h S".to_string(),
        "1 J 60 w 88 664 m 88 664 l S".to_string(),
        "1 J 60 w 88 664 m 88 664 88 664 88 664 c S".to_string(),
        "1 J 60 w 88 664 m 88 664 l h S".to_string(),
        // Its dashes are dots, too.
        "1 J 60 w [0 500] 0 d 88 664 m 188 664 l S".to_string(),
    ];
    for path in &covers {
        assert_eq!(over(path), is_hidden(), "{path}");
        // As a letter is drawn, and not as wide: it stays.
        let narrow = path.replace("60 w", "1 w");
        assert_ne!(over(&narrow), is_hidden(), "{narrow}");
    }
    // Of how many straight parts a curve much tighter than that is made, programs say themselves.
    assert_eq!(over(&format!("60 w {}", circle(3.0))), UNREADABLE);
    let nearly_straight = "0 J 1 j 93.717 665.41 m 94.519 664.973 93.567 665.45 94.049 665.172 c S";
    assert_eq!(over(&format!("60 w {nearly_straight}")), UNREADABLE);
    assert_eq!(over(&format!("36 w {}", circle(10.0))), is_hidden());
    // What is beside the line stays: beyond a flat end, and in the middle of a ring.
    assert_eq!(over("60 w 40 664 m 70 664 l S"), is_read("NOT"));
    assert_eq!(over("60 w 40 664 m 40 664 l S"), is_read("NOT"));
    assert_eq!(over(&format!("16 w {}", circle(26.0))), is_read("NOT"));
}

/// The PDF library takes a shape for a box whose sides are nearly level and upright by the numbers of
/// its path, however far off they are on the page.
#[test]
fn q30_a_slanted_shape_is_not_taken_for_a_box() {
    // Its upper edge goes up to the right, below the words and past them.
    let slope = |large: u32, drawn: &str| {
        let at = |x: f64, y: f64| {
            let large = f64::from(large);
            format!("{:.7} {:.7}", x / large, y / large)
        };
        let (a, b, c, d) = (
            at(0.0, 590.0),
            at(400.0, 590.0),
            at(400.0, 674.0),
            at(0.0, 636.0),
        );
        plain(&format!(
            "{} q {large} 0 0 {large} 0 0 cm 1 1 1 rg 1 0 0 RG {a} m {b} l {c} l {d} l {drawn} Q",
            line()
        ))
    };
    for drawn in ["h f", "b*", "h B", "0 .059 l f"] {
        assert_eq!(
            slope(1, &drawn.replace(".059", "590")),
            is_read(LINE),
            "{drawn}"
        );
        assert_eq!(slope(10_000, drawn), UNREADABLE, "{drawn}");
    }
    assert_eq!(slope(10_000, "s"), UNREADABLE);
    assert_eq!(slope(10_000, "h n"), is_read(LINE));
    // Not closed, it is four lines to the library too.
    assert_eq!(slope(10_000, "f"), is_read(LINE));
    // Before a path has begun, a line or a curve draws nothing.
    let own = "0 .059 m .04 .059 l .04 .0674 l 0 .0636 l h f";
    let begun = |before: &str| {
        plain(&format!(
            "{} q 10000 0 0 10000 0 0 cm 1 g {before} {own} Q",
            line()
        ))
    };
    for before in ["", "0 0 l", "1 1 2 2 3 3 c", "1 1 2 2 v", "1 1 2 2 y"] {
        assert_eq!(begun(before), UNREADABLE, "{before}");
    }
    // Where no letter is, it is no matter what it is.
    let beside = |up: f64| {
        plain(&format!(
            "{} q 10000 0 0 10000 0 {up} cm 1 g {own} Q",
            line()
        ))
    };
    assert_eq!(beside(-200.0), is_read(LINE));
    assert_eq!(beside(0.0), UNREADABLE);
    // The line around it may reach one.
    let lined = |width: &str| {
        plain(&format!(
            "{} q 10000 0 0 10000 0 -65 cm {width} w {} S Q",
            line(),
            own.trim_end_matches(" f")
        ))
    };
    assert_eq!(lined(".0001"), is_read(LINE));
    assert_eq!(lined(".01"), UNREADABLE);
    // One that is hardly off is as good as a box, and covers what a box does.
    let nearly = |by: &str| {
        plain(&format!(
            "{} q 100 0 0 100 0 0 cm 1 g .5 6.5 m 3 6.5{by} l 3 7 l .5 7 l h f Q",
            words(76, 660, 12, "NOT")
        ))
    };
    assert_eq!(nearly(""), is_hidden());
    assert_eq!(nearly("01"), is_hidden());
    assert_eq!(nearly("03"), UNREADABLE);
    // The same in the drawing of a letter: how far off it is depends on how large it is shown.
    let letter = |size: u32, drawn: &str| {
        let own = format!("1000 0 0 1000 0 0 cm 0 0 m .05 0 l {drawn} h f");
        shown(&[("a", 60, &own)], &format!("/F2 {size} Tf (a) Tj"))
    };
    assert_eq!(letter(12, ".05 .0089 l 0 .005 l"), is_read("a"));
    assert_eq!(letter(100, ".05 .0089 l 0 .005 l"), UNREADABLE);
    assert_eq!(letter(100, ".05 .00505 l 0 .005 l"), is_read("a"));
}

/// How large a drawing is on the page may be said where it is used, and not in it.
#[test]
fn q30_a_slanted_shape_in_a_drawing_is_not_taken_for_a_box_either() {
    // The slope from the test before this one, in the drawing of a note.
    let slope = "1 g 0 .059 m .04 .059 l .04 .0674 l 0 .0636 l h f";
    let noted = |bounds: &str| {
        let form = format!("/Type /XObject /Subtype /Form /Resources << >> /BBox [{bounds}]");
        let note =
            "<< /Type /Annot /Subtype /Stamp /F 4 /Rect [0 500 400 700] /AP << /N 7 0 R >> >>";
        after(&page(
            &line(),
            Extra {
                page: "/Annots [6 0 R]",
                objects: vec![note.into(), stream(&form, slope.as_bytes())],
                ..Extra::default()
            },
        ))
    };
    assert_eq!(noted("0 .05 .04 .07"), UNREADABLE);
    // Where the drawing is as large as it says, the shape is a speck.
    assert_eq!(noted("0 0 400 200"), is_read(LINE));

    // In that of a letter: large in the font already, and then shown larger. It may be told of
    // where the drawing is used for something else, which is walked through first.
    let letter = |size: u32, kind: &str, resources: &str, first: &str| {
        let font = "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] /FontMatrix [1 0 0 1 0 0] /CharProcs << /a 7 0 R >> /Encoding << /Differences [97 /a] >> /FirstChar 97 /LastChar 97 /Widths [1] /Resources << >> >>";
        let drawn = "/Type /XObject /Subtype /Form /BBox [0 0 1 1] /Resources << >> /PatternType 1 /TilingType 1 /PaintType 1 /XStep 1 /YStep 1";
        let body = format!("1 0 {kind} {}", slope.trim_start_matches("1 g "));
        let content = format!("{} {first} 1 g BT /F2 {size} Tf (a) Tj ET", line());
        after(&page(
            &content,
            Extra {
                fonts: "/F2 6 0 R",
                resources,
                objects: vec![font.into(), stream(drawn, body.as_bytes())],
                ..Extra::default()
            },
        ))
    };
    let tiles = "/Pattern << /P 7 0 R >>";
    let first = "q /Pattern cs /P scn 500 100 1 1 re f Q";
    // A letter that has a colour of its own, and one in the colour of the text.
    for kind in ["d0", "0 0 1 1 d1"] {
        assert_eq!(letter(10_000, kind, "", ""), UNREADABLE, "{kind}");
        assert_eq!(letter(10_000, kind, tiles, first), UNREADABLE, "{kind}");
        // The same letter in a usual size hides nothing, and is read.
        let own = letter(10, kind, "", "").expect("a page that is read");
        assert!(own.0.contains(LINE) && own.0.contains('a'), "{own:?}");
    }
}

/// A shape so small that the library takes it for a box, though it stands on its corner or is a
/// needle. What a wide line around it fills is no box's.
#[test]
fn q30_a_wide_line_around_a_speck_is_not_taken_for_one_around_a_box() {
    let word = words(76, 460, 12, "NOT");
    let around = |x: i32, y: i32, line: &str, path: &str| {
        plain(&format!(
            "{word} q 1 0 0 RG {line} 1 0 0 1 {x} {y} cm {path} h S Q"
        ))
    };
    let diamond = "0 0 m .00392 .0039 l .00002 .00782 l -.0039 .00392 l";
    let larger = "0 0 m .0392 .039 l .0002 .0782 l -.039 .0392 l";
    // Its sides stand as those of a diamond, and leave the word free that a box's would cover.
    for lines in ["200 w", "200 w 2 j", "200 w 1 j"] {
        assert_eq!(around(165, 370, lines, diamond), UNREADABLE, "{lines}");
    }
    for lines in ["200 w 2 j", "200 w 1 j", "200 w 1.5 M"] {
        assert_eq!(around(500, 370, lines, diamond), is_read("NOT"), "{lines}");
    }
    assert_eq!(around(165, 370, "200 w", larger), is_read("NOT"));
    let speck = "0 0 m .004 0 l .004 .004 l 0 .004 l";
    assert_eq!(around(165, 370, "200 w", speck), is_hidden());
    // The point of a needle goes far beyond it, along a line that goes up.
    let needle = "0 0 m .00395 .0039 l .00005 -.00005 l -.0039 -.00395 l";
    let turned = "0.7071 -0.7071 0.7071 0.7071 0 0 cm";
    let at = |line: &str| {
        around(
            260,
            464,
            &format!("{line} 1000 M"),
            &format!("{turned} {needle}"),
        )
    };
    assert_eq!(at("30 w"), UNREADABLE);
    let far = format!("1000 0 0 1000 0 0 cm {turned} {needle}");
    assert_eq!(around(260, 464, ".03 w 1000 M", &far), UNREADABLE);
    // One that is hardly askew is a box's, but where a corner has its point only if it is square.
    let cut = |limit: &str, up: &str| {
        let own = format!("0 0 m 50 0 l 50 40 l 0 40{up} l");
        around(160, 350, &format!("180 w {limit} M"), &own)
    };
    for up in ["", ".0039"] {
        assert_eq!(cut("10", up), is_hidden(), "{up}");
        assert_eq!(cut("1.3", up), is_read("NOT"), "{up}");
    }
    assert_eq!(cut("1.4142", ""), is_read("NOT"));
    assert_eq!(cut("1.4142", ".0039"), UNREADABLE);
}

/// Where a point goes out very far, some programs leave it out, and with two such the whole line.
#[test]
fn q30_the_point_of_a_needle_may_not_be_there() {
    let word = words(76, 660, 12, "NOT");
    let needle = |up: &str| {
        plain(&format!(
            "{word} q 1 0 0 RG 30 w 1000 M 300 665 m 306 665 l 300.03 {up} l 294 665 l h S Q"
        ))
    };
    assert_eq!(needle("665.04"), UNREADABLE);
    assert_eq!(needle("665.2"), is_hidden());
    // Standing upright, only its sides are over the word.
    let word = words(290, 660, 12, "NOT");
    let upright = |limit: u32| {
        plain(&format!(
            "{word} q 1 0 0 RG 44 w {limit} M 302 664 m 302 704 l 302.2 664.03 l 302 624 l h S Q"
        ))
    };
    assert_eq!(upright(1000), UNREADABLE);
    assert_eq!(upright(10), is_hidden());
}

/// What some programs leave out may be below words. They are read where they stand out from both.
#[test]
fn q29_words_on_a_line_that_programs_draw_differently_are_read_where_all_show_them() {
    // A quarter of a pie, drawn as a line twice as wide as its curve is round.
    let quarter = |colour: &str, words: &str| {
        plain(&format!(
            "q {colour} RG 40 w 320 500 m 320 511.05 311.05 520 300 520 c S Q {words}"
        ))
    };
    let label = |colour: &str| format!("{colour} {}", words(292, 496, 9, "25%"));
    assert_eq!(quarter(".8 .8 1", &label("0 g")), is_read("25%"));
    assert_eq!(quarter(".1 .1 .5", &label("1 g")), UNREADABLE);
    assert_eq!(quarter(".1 .1 .5", &label(".1 .1 .5 rg")), UNREADABLE);
    // A cell whose corner is a hair off, as a page that is made larger gives it.
    let cell = |colour: &str, words: &str| {
        plain(&format!(
            "q {colour} g 100 0 0 100 0 0 cm 1 .5 m 1.9 .5 l 1.9 .76 l 1 .763 l h f Q {words}"
        ))
    };
    let label = |colour: &str| format!("{colour} {}", words(110, 60, 12, "Total"));
    assert_eq!(cell(".9", &label("0 g")), is_read("Total"));
    let white = after(&page(
        &format!(
            "q .1 g 100 0 0 100 0 0 cm 1 .5 m 1.9 .5 l 1.9 .76 l 1 .763 l h f Q {}",
            label("1 g")
        ),
        Extra::default(),
    ));
    assert_eq!(white, is_read("Total"));
}

/// Some programs leave out a line whose middle is outside of the page, though it is wide enough to
/// reach a word: they ask before they make it as large as the page says.
#[test]
fn q30_a_wide_line_that_begins_outside_of_the_page_may_not_be_there() {
    let word = words(76, 6, 12, "NOT");
    let below = |large: u32, up: i32, after: &str| {
        let own = |number: i32| f64::from(number) / f64::from(large);
        plain(&format!(
            "{word} q 1 0 0 RG {large} 0 0 {large} 0 0 cm {} w {} {} m {} {} l S Q {after}",
            own(80),
            own(40),
            own(up),
            own(300),
            own(up),
        ))
    };
    assert_eq!(below(1, -15, ""), is_hidden());
    assert_eq!(below(10, -15, ""), UNREADABLE);
    assert_eq!(below(10, 1, ""), is_hidden());
    // Too far away to reach the page at all.
    assert_eq!(below(10, -45, ""), is_read("NOT"));
    // Words that are drawn on it later may be in its colour.
    let red = format!("1 0 0 rg {}", words(200, 6, 12, "red"));
    assert_eq!(below(10, -45, &red), is_read("NOT\tred"));
    assert_eq!(below(10, -15, &red), UNREADABLE);
}

/// Words in the colour of a shape that nobody knows may be in sight or not. They are not read as if
/// they were.
#[test]
fn q30_words_on_a_shape_that_is_no_box_are_not_read() {
    let on = |path: &str, after: &str| {
        let word = words(300, 660, 12, "red");
        plain(&format!(
            "{} q 1 0 0 rg q 10000 0 0 10000 0 0 cm {path} f Q {after} {word} Q",
            line()
        ))
    };
    let slope = ".026 .059 m .048 .059 l .048 .0674 l .026 .0636 l h";
    let white = "q 1 g 290 640 100 40 re f Q";
    let half = "q 1 g 290 640 17 40 re f Q";
    let said = format!("{LINE}\tred");
    assert_eq!(on(slope, ""), UNREADABLE);
    assert_eq!(
        on(slope, "q 0 0 1 rg 290 640 100 40 re f Q"),
        is_read(&said)
    );
    assert_eq!(on(slope, white), is_read(&said));
    assert_eq!(on(slope, half), UNREADABLE);
    // Another box of the same file is known all the same, whatever is wrong with this one.
    let square = ".026 .064 .022 .006 re";
    let beside = format!("{} f {square}", slope.replace(".0", ".00"));
    assert_eq!(on(&beside, ""), is_read(&said));
    let red = words(300, 660, 12, "red");
    let boxed = format!("q 1 0 0 rg q 10000 0 0 10000 0 0 cm {beside} f Q {red} Q");
    let read = read(&page(&boxed, Extra::default())).expect("read");
    assert!(read.parts().any(|part| part.marks.contains(&Mark::White)));
}

/// A font without names of its own takes those of the page. Its letters are looked at once, and may
/// be other shapes on another page.
#[test]
fn q30_a_letter_that_is_another_one_on_each_page_is_not_guessed_at() {
    let shown = |names: [&str; 2], of_font: &str, letter: &str| {
        let page = |content: u32, names: &str| {
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {content} 0 R /Resources << /Font << /F1 3 0 R /F2 8 0 R >> {names} >> >>").into_bytes()
        };
        let content = |word: &str| {
            let text = format!("{} q BT /F2 1 Tf (a) Tj ET Q", words(76, 660, 12, word));
            stream("", text.as_bytes())
        };
        let form = |size: &str| {
            let about = "/Type /XObject /Subtype /Form /BBox [0 0 700 700] /Resources << >>";
            stream(about, format!("1 0 0 rg {size} re f").as_bytes())
        };
        let font = format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 0 0] /FontMatrix [1 0 0 1 0 0] /CharProcs << /a 9 0 R >> /Encoding << /Differences [97 /a] >> /FirstChar 97 /LastChar 97 /Widths [1] {of_font} >>"
        );
        let objects = [
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [4 0 R 5 0 R] /Count 2 >>".to_vec(),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
            page(6, names[0]),
            page(7, names[1]),
            content("ONE"),
            content("TWO"),
            font.into_bytes(),
            stream("", format!("1 0 d0 {letter}").as_bytes()),
            form("300 300 2 2"),
            form("70 650 40 30"),
        ];
        let read = read(&pdf(&objects, |_| String::new()));
        read.map(|read| read.text().contains("ONE") && read.text().contains("TWO"))
            .map_err(|refusal| refusal.why)
    };
    let small = "/XObject << /X 10 0 R >>";
    let large = "/XObject << /X 11 0 R >>";
    let draws = "/X Do";
    assert_eq!(shown([small, small], "", draws), Ok(true));
    assert_eq!(shown([large, large], "", draws), Ok(false));
    for names in [[small, large], [large, small]] {
        let refused = Err(Why::UnreadableText);
        assert_eq!(shown(names, "", draws), refused, "{names:?}");
        // One that has names of its own, or uses none, is the same everywhere.
        let own = format!("/Resources << {small} >>");
        assert_eq!(shown(names, &own, draws), Ok(true), "{names:?}");
        let alone = "300 300 2 2 re f";
        assert_eq!(shown(names, "", alone), Ok(true), "{names:?}");
        let picture = |colours: &str| {
            format!("q 9 0 0 9 300 300 cm BI /W 1 /H 1 /BPC 8 /CS {colours} /F /AHx ID 00> EI Q")
        };
        assert_eq!(shown(names, "", &picture("/G")), Ok(true), "{names:?}");
        let names =
            names.map(|own| format!("{own} /ColorSpace << /C [/Indexed /DeviceGray 0 <00>] >>"));
        let names = [&*names[0], &*names[1]];
        assert_eq!(shown(names, "", &picture("/C")), refused, "{names:?}");
    }
    let states = [
        "/ExtGState << /G << /ca 1 >> >>",
        "/ExtGState << /G << /ca .5 >> >>",
    ];
    let faint = "/G gs 300 300 2 2 re f";
    assert_eq!(shown(states, "", faint), Err(Why::UnreadableText));
    assert_eq!(shown([states[0]; 2], "", faint), Ok(true));
}

/// Dashes go around a box from another corner in every program. Where one of them is nobody knows,
/// and what they may hide is not read.
#[test]
fn q30_dashes_around_a_box_may_begin_at_another_corner() {
    let word = words(76, 650, 12, "NOT");
    let frame =
        |dashes: &str, path: &str| plain(&format!("{word} q 1 0 0 RG 60 w {dashes} d {path} S Q"));
    let (up, down) = (
        "90 300 200 368 re",
        "90 668 m 90 300 l 290 300 l 290 668 l h",
    );
    for path in [up, down] {
        assert_eq!(frame("[] 0", path), is_hidden(), "{path}");
        assert_eq!(frame("[310 5000] 0", path), UNREADABLE, "{path}");
        assert_eq!(frame("[5000 310] 0", path), UNREADABLE, "{path}");
    }
    // One that is not closed begins where it says.
    let open = "90 668 m 90 300 l 290 300 l 290 668 l";
    assert_eq!(frame("[310 5000] 0", open), is_hidden());
    let after_a_box = format!("300 200 5 5 re S {open}");
    assert_eq!(frame("[310 5000] 0", &after_a_box), is_hidden());
    // Thin ones hide no more than a sign.
    let sign = words(72, 650, 12, "5 - 3");
    let line =
        |dashes: &str, path: &str| plain(&format!("{sign} q 1 G 1.4 w {dashes} d {path} S Q"));
    let path = "77 653.4 100 -300 re";
    assert_ne!(line("[] 0", path), is_read("5 - 3"));
    assert_eq!(line("[60 5000] 0", path), UNREADABLE);
    assert_eq!(line("[60 5000] 0", "77 640 100 -300 re"), is_read("5 - 3"));
    // Usual ones are far too thin to hide a word.
    let thin = plain(&format!("{word} q 1 w [3 2] 0 d 72 645 200 20 re S Q"));
    assert_eq!(thin, is_read("NOT"));
}

/// A line with a pen around the words of a full page, or through them, has many corners. What it
/// takes to ask each letter about them must not refuse the page.
#[test]
fn q29_a_full_page_with_a_thick_line_of_many_corners_is_read() {
    let text = "a full page of words that are set in lines from one side to the other side";
    let lines: String = (0..64)
        .map(|nth| words(110, 690 - 10 * nth, 9, text))
        .collect();
    let around = |corners: u32, along: f64, up: f64, by: &str| {
        let mut path = String::new();
        for nth in 0..corners {
            let turn = std::f64::consts::TAU * f64::from(nth) / f64::from(corners);
            let (x, y) = (300.0 + along * turn.cos(), 360.0 + up * turn.sin());
            path += &format!("{x:.2} {y:.2} {} ", if nth == 0 { "m" } else { "l" });
        }
        let own = plain(&format!("{lines} q 1 0 0 RG {by} {path} s Q"));
        let own = own.expect("a page that is read");
        assert_eq!(own.0.matches(text).count(), 64, "{corners} {by}");
    };
    around(500, 290.0, 1_000.0, "3 w");
    around(500, 290.0, 1_000.0, "1 J 1 j 3 w");
    around(2_000, 290.0, 1_000.0, "2 w");
}

/// Lines around a box that come back to their beginning are closed there by some programs only.
#[test]
fn q30_a_frame_that_is_not_closed_may_be_open_at_a_corner() {
    let word = words(76, 660, 12, "NOT");
    let frame = |lines: &str, end: &str| {
        plain(&format!(
            "{word} q 1 0 0 RG {lines} 110 640 m 400 640 l 400 400 l 110 400 l {end} Q"
        ))
    };
    assert_eq!(frame("80 w", "s"), is_hidden());
    assert_eq!(frame("80 w", "h S"), is_hidden());
    assert_eq!(frame("80 w", "110 640 l S"), UNREADABLE);
    assert_eq!(frame("1 g 80 w", "110 640 l B"), UNREADABLE);
    assert_eq!(frame("1 g 80 w", "110 640 l B*"), UNREADABLE);
    assert_eq!(frame("1 g 80 w", "110 640 l b"), is_hidden());
    assert_eq!(frame("80 w", "110 640.001 l S"), UNREADABLE);
    assert_eq!(frame("80 w", "110 500 l 110 640 l S"), UNREADABLE);
    // A usual one is far too thin for that, and so is one whose sides cover the word.
    assert_eq!(frame("3 w", "110 640 l S"), is_read("NOT"));
    let side = "80 w 300 640 m 60 640 l 60 400 l 300 400 l 300 640 l S";
    assert_eq!(plain(&format!("{word} q 1 0 0 RG {side} Q")), is_hidden());
    // The point of a corner is named twice: some programs cut it.
    let twice = |more: &str| {
        plain(&format!(
            "{word} q 1 0 0 RG 80 w 110 400 m 110 640 l {more} 400 640 l S Q"
        ))
    };
    assert_eq!(twice(""), is_hidden());
    assert_eq!(twice("110 640 l"), UNREADABLE);
}

/// Of a line without length some programs make a dot that others do not. Where that decides whether
/// a word is seen, nobody can say.
#[test]
fn q30_a_dot_that_only_some_programs_draw_is_not_guessed_at() {
    let over = |x: i32, dot: &str| {
        let word = words(76, 660, 12, "NOT");
        let dot = format!("q 1 0 0 1 {x} 664 cm 1 0 0 RG 60 w {dot} S Q");
        plain(&(word + &dot))
    };
    for dot in [
        "2 J 0 0 m 0 0 l",
        "2 J 0 0 m 0 0 l h",
        "0 0 m 0 0 l h",
        "0 0 0 0 re",
        "1 J 0 0 m h",
    ] {
        assert_eq!(over(88, dot), UNREADABLE, "{dot}");
        assert_eq!(over(288, dot), is_read("NOT"), "{dot}");
    }
    // A box without height is a line, and nobody knows whether it goes on beyond its ends.
    assert_eq!(over(58, "0 0 60 0 re"), is_hidden());
    assert_eq!(over(15, "0 0 60 0 re"), UNREADABLE);
    assert_eq!(over(15, "0 0 m 60 0 l h"), is_read("NOT"));
}

/// Red words on a red line or box are not seen, whatever way the page stretches its lines, and
/// whatever other line ends right beside them.
#[test]
fn q30_letters_on_a_line_of_their_colour_are_white_however_it_is_stretched() {
    let read = |before: &str| {
        let content = format!("{before} 1 0 0 rg {}", line());
        marked(&page(&content, Extra::default()))
    };
    let white = Ok(vec![(LINE.to_string(), vec![Mark::White])]);
    let plain = Ok(vec![(LINE.to_string(), vec![])]);
    let slanted = |from: i32, to: i32| {
        read(&format!(
            "q 1 0 20 1 0 650 cm 1 0 0 RG 60 w {from} 0 m {to} 0 l S Q"
        ))
    };
    // Its end leans far over to the right, so most of it lies beyond where it stops.
    assert_eq!(slanted(-320, 40), white);
    assert_eq!(slanted(-700, -340), plain);
    // It is wider than what it goes around.
    for round in [
        "1 j 40 w 86.75 662.75 2.5 2.5 re",
        "2 j 56 w 86.25 662.25 3.5 3.5 re",
    ] {
        let content = format!("1 0 0 RG {round} S 1 0 0 rg {}", words(76, 660, 12, "NOT"));
        let own = marked(&page(&content, Extra::default()));
        assert_eq!(
            own,
            Ok(vec![("NOT".to_string(), vec![Mark::White])]),
            "{round}"
        );
    }
    // Wide only across the way in which the page is stretched.
    let level = "q 1 0 0 400 0 0 cm 1 0 0 RG 0.05 w 60 1.6525 m 260 1.6525 l S Q";
    assert_eq!(read(level), white);
    let upright = "q 1 0 0 400 0 0 cm 1 0 0 RG 1 w 50 1.5 m 50 1.7 l S Q";
    assert_eq!(read(upright), plain);
    // A black line that ends beside the box they stand on.
    let on_a_box = |line: &str| read(&format!("1 0 0 rg 66 650 200 30 re f q {line} Q"));
    for line in [
        "160 w -100 660 m 58 660 l S",
        "160 w -100 660 m -30 660 l 58 660 l S",
        "160 w -100 660 m -60 660 0 660 58 660 c S",
        "1 0 0 400 0 0 cm 1 w 50 1.5 m 50 1.7 l S",
        "1 0 0 400 0 0 cm 0.2 w 50 1.5 m 50 1.7 l S",
    ] {
        assert_eq!(on_a_box(line), white, "{line}");
    }
    assert_eq!(on_a_box("40 w 60 661 m 160 661 l 260 661 l S"), plain);
}

/// Programs without a bold font draw a line around each letter, in its own colour. What a letter
/// stands on is what it did before that.
#[test]
fn q29_letters_with_a_line_around_them_are_as_seen_as_without() {
    for size in [6.0, 8.0, 12.0, 24.0] {
        for (colour, width) in [("0 0 0", 0.033), ("0 0 0", 0.08), ("0.8 0 0.2", 0.033)] {
            for ground in ["", "0.9 0.95 1 rg 60 650 400 30 re f "] {
                let own = format!(
                    "{ground}{colour} rg {colour} RG {} w 2 Tr BT /F1 {size} Tf 72 660 Td ({LINE}) Tj ET\n",
                    size * width
                );
                let read = marked(&page(&own, Extra::default()));
                assert_eq!(read, Ok(vec![(LINE.to_string(), vec![])]), "{own}");
            }
        }
    }
}

/// A dark line over a minus is seen on paper, so the minus is. On dark ground it is not, however that
/// came to be dark.
#[test]
fn q30_a_line_is_seen_only_where_it_stands_out() {
    let strips: String = (0..14)
        .map(|nth| 652.0 + 1.3 * f64::from(nth))
        .map(|y| format!("66 {y:.1} m 166 {y:.1} l S "))
        .collect();
    let many = "0.75 g ".to_string() + &"66 652 100 18 re f ".repeat(9);
    let signs: String = (0..13)
        .flat_map(|x| [652.0, 660.0].map(|y| square(20.0, 64.0 + 7.9 * f64::from(x), y)))
        .collect();
    for dark in [
        "0 g 66 652 100 18 re f ".to_string(),
        format!("0 G 1.4 w {strips}"),
        format!("/Mul gs {many} /Plain gs "),
        format!(
            "/Fifth gs 0 g {} /Plain gs ",
            "66 652 100 18 re f ".repeat(12)
        ),
        "q 66 652 100 18 re W n /Dark sh Q ".to_string(),
        format!("0 g {signs}"),
    ] {
        let resources = "/ExtGState << /Mul << /BM /Multiply >> /Fifth << /ca 0.2 >> /Plain << /ca 1 /BM /Normal >> >> /Shading << /Dark << /ShadingType 2 /ColorSpace /DeviceGray /Coords [66 0 166 0] /Extend [true true] /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [0.01] /N 1 >> >> >>";
        let signs = "<< /Type /Font /Subtype /Type1 /BaseFont /ZapfDingbats >>";
        let read = |content: String| {
            let extra = Extra {
                fonts: "/F2 6 0 R",
                resources,
                objects: vec![signs.into()],
                ..Extra::default()
            };
            marked(&page(&content, extra))
        };
        let text = "1 1 0 rg BT /F1 12 Tf 72 660 Td (Sum -5 EUR) Tj ET\n";
        let own = read(format!("{dark}{text}0 G 1.4 w 98.5 663.1 m 106 663.1 l S"));
        let is_there = matches!(&own, Ok(parts) if parts.iter().any(|(text, marks)| {
            text.contains("-5") || text.contains('5') && marks.is_empty()
        }));
        assert!(!is_there, "{dark}: {own:?}");
    }
    // A white box in a group that hardly shows leaves the ground as dark as it was.
    let sum =
        "1 1 0 rg BT /F1 12 Tf 72 660 Td (Sum -5 EUR) Tj ET 0 G 1.4 w 98.5 663.1 m 106 663.1 l S";
    let faint = format!("0 g 66 652 100 18 re f q /Clear gs /X Do Q {sum}");
    let own = grouped(GROUP, &faint, "", "1 g 66 652 100 18 re f");
    let is_whole = |own: &Result<Vec<(String, Vec<Mark>)>, Why>| matches!(own, Ok(parts) if parts.iter().any(|(text, _)| text.contains("-5")));
    assert!(!is_whole(&own), "{own:?}");
    // And on white a black line is seen, as it is on a ground that nothing darkened.
    let plain = sum.replace("1 1 0 rg", "0.6 0 0 rg");
    let own = grouped(GROUP, &plain, "", "");
    assert!(is_whole(&own), "{own:?}");
}

/// Two of a letter beside a word that nobody sees are two. That word was drawn as far from itself.
#[test]
fn q30_a_neighbour_that_nobody_sees_makes_no_shadow() {
    let set = |x: f64, text: &str| format!("BT /F1 24 Tf {x:.3} 640 Td ({text}) Tj ET\n");
    for (before, wide, letter, room) in [
        ("Room ", 3.0, "1", 0.556),
        ("Class ", 2.89, "I", 0.278),
        ("Bi", 0.889, "l", 0.222),
    ] {
        for part in [0.45, 0.5, 0.55, 0.6] {
            let step = 24.0 * room * part;
            let (x, next) = (72.0 + 24.0 * wide, 72.4 + 24.0 * (wide + room));
            let twice = [0.0, step]
                .map(|off| {
                    let hidden = set(next + off, "m");
                    format!("0 g {}1 1 0.6 rg {hidden}", set(x + off, letter))
                })
                .concat();
            let ground = "1 1 0.6 rg 60 630 300 40 re f 0 g ";
            let own = marked(&page(
                &format!("{ground}{}{twice}", set(72.0, before)),
                Extra::default(),
            ));
            let one = format!("{before}{letter}");
            let is_one = matches!(&own, Ok(parts) if parts.iter().any(|(text, marks)| {
                text.starts_with(&one)
                    && !text[one.len()..].starts_with(letter)
                    && !marks.contains(&Mark::White)
            }));
            assert!(!is_one, "{one} {part}: {own:?}");
        }
    }
}

/// A page with grey words, and the same in black on them as far away as this.
fn shadowed(text: &str, by: (f64, f64), font: &str, size: f64) -> Result<(String, u32), Why> {
    let font =
        format!("<< /Type /Font /Subtype /Type1 /BaseFont /{font} /Encoding /WinAnsiEncoding >>");
    let set = |x: f64, y: f64| format!("BT /F2 {size} Tf {x:.2} {y:.2} Td ({text}) Tj ET\n");
    let content = format!(
        "0.6 g {}0 g {}",
        set(72.0 + by.0, 640.0 + by.1),
        set(72.0, 640.0)
    );
    let extra = Extra {
        fonts: "/F2 6 0 R",
        objects: vec![font.into()],
        ..Extra::default()
    };
    after(&page(&content, extra))
}

/// The shadow of one narrow letter may stand where the next one does. The wide ones around them say
/// how far away it is.
#[test]
fn q29_narrow_letters_with_a_shadow_are_read_once() {
    let bold = "Helvetica-Bold";
    for (text, by, font, size) in [
        ("wait ... then 1...", (1.5, -1.5), "Helvetica", 9.0),
        ("wait ... then", (2.25, -2.25), "Helvetica", 14.0),
        ("B.1 till pay", (2.44, 1.3), "Helvetica", 10.0),
        ("0.1 2. 0.1 to Total", (-3.32, 3.82), "Helvetica", 14.0),
        ("Total 7.5 EUR all", (-3.1, 0.39), bold, 12.0),
        ("of II", (-2.95, 0.0), bold, 12.0),
        ("to Hl. 1l", (3.0, -3.0), "Times-Roman", 11.0),
        ("Total ....... 7.50", (2.25, -2.25), "Helvetica", 9.0),
        ("St. 2. 1.50 1.250,00", (-1.75, 0.0), bold, 8.0),
        ("Will fill 111 lilli", (1.0, -1.0), "Helvetica", 11.0),
    ] {
        let own = shadowed(text, by, font, size);
        assert_eq!(own, is_read(text), "{text} {by:?}");
    }
    // Drawn again to make it bold, a word of narrow letters is one too.
    for text in ["ill", "III", "l", "1.1", "i.e."] {
        for by in [0.2, 0.4] {
            assert_eq!(shadowed(text, (by, 0.0), "Helvetica", 12.0), is_read(text));
        }
    }
}

/// Where a word has no wide letter nobody knows whether it has a shadow or more letters.
#[test]
fn q30_narrow_letters_alone_with_a_shadow_are_refused() {
    for (text, by) in [
        ("III", (3.6, -1.5)),
        ("II", (3.4, 1.0)),
        ("ill", (3.9, 1.0)),
        ("l", (-3.2, 0.0)),
        ("II 11 11", (3.5, 3.7)),
    ] {
        let own = shadowed(text, by, "Helvetica", 12.0);
        assert_eq!(own, UNREADABLE, "{text} {by:?}");
    }
}

/// However many letters nobody sees stand in its place, a shadow is known. Only where very many of
/// its own kind do, the file is refused.
#[test]
fn q30_a_crowd_of_letters_hides_no_shadow() {
    let set =
        |text: &str, x: f64, y: f64| format!("BT /F1 12 Tf {x:.2} {y:.2} Td ({text}) Tj ET\n");
    for (sign, many, expected) in [
        ("x", 150, Ok(("Bill".to_string(), 1))),
        // What is drawn below its own copy is that copy, and nothing hidden.
        ("l", 20, is_read("Bill")),
        ("l", 150, UNREADABLE),
    ] {
        let crowd: String = (0..many)
            .map(|nth| set(sign, 82.0 + f64::from(nth) * 0.01, 660.0))
            .collect();
        let own = plain(&format!(
            "0.7 g {} q 0 0 1 1 re W n {crowd} Q 0 g {}",
            set("Bill", 74.6, 658.0),
            set("Bill", 72.0, 660.0)
        ));
        assert_eq!(own, expected, "{sign} {many}");
    }
}

/// A box that begins right below a line of text, as in tables and behind marked words, is no reason
/// to refuse the page.
#[test]
fn q29_text_right_beside_a_box_is_read() {
    const WORDS: &str = "See file_name_2, gypsy or p. 7";
    for size in [9.0, 11.0, 14.0] {
        for down in [0.12, 0.15, 0.18, 0.22] {
            let lines: String = (0..4)
                .map(|nth| 660.0 - 0.95 * size * f64::from(nth))
                .map(|y| {
                    format!(
                        "0.93 g 72 {:.3} 300 {:.3} re f 0 g BT /F1 {size} Tf 72 {y:.3} Td ({WORDS}) Tj ET\n",
                        y - down * size,
                        0.95 * size
                    )
                })
                .collect();
            let own = plain(&lines);
            assert_eq!(own, is_read(&[WORDS; 4].join("\n")), "{size} {down}");
        }
    }
}

/// What makes a form a group.
const GROUP: &str = "/Group << /S /Transparency >>";

/// A page with a form `/X` that is a group, and states.
fn grouped(
    group: &str,
    content: &str,
    page_: &str,
    inside: &str,
) -> Result<Vec<(String, Vec<Mark>)>, Why> {
    let states = "/ExtGState << /Clear << /ca 0.03 >> /Faint << /ca 0.3 >> /Half << /ca 0.5 /CA 0.5 >> /Most << /ca 0.89 /CA 0.89 >> /Veil << /ca 0.85 >> /Mul << /BM /Multiply >> >>";
    let form = format!(
        "/Type /XObject /Subtype /Form /BBox [0 0 612 792] {group} /Resources << /Font << /F1 3 0 R >> {states} >>"
    );
    let extra = Extra {
        fonts: "/F2 7 0 R",
        page: page_,
        resources: &format!("{states} /XObject << /X 6 0 R >>"),
        objects: vec![
            stream(&form, inside.as_bytes()),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /ZapfDingbats >>".to_vec(),
        ],
        ..Extra::default()
    };
    let reading = read(&page(content, extra)).map_err(|refusal| refusal.why)?;
    let parts = reading.parts().skip(1);
    Ok(parts
        .map(|part| (part.text.to_string(), part.marks.to_vec()))
        .collect())
}

fn whole() -> Result<Vec<(String, Vec<Mark>)>, Why> {
    Ok(vec![(LINE.to_string(), vec![])])
}

/// In a group that says so, each thing takes away what the group drew below it.
#[test]
fn q30_letters_in_a_group_that_takes_them_away_are_refused() {
    const KNOCKS: &str = "/Group << /S /Transparency /K true >>";
    let clear = "/Clear gs 1 g 90 655 30 20 re f\n";
    let inside = line() + clear;
    let refused = Err(Why::UnreadableText);
    assert_eq!(grouped(KNOCKS, "/X Do", "", &inside), refused);
    assert_eq!(grouped("", &inside, KNOCKS, ""), refused);
    let plain = "/Group << /S /Transparency /K false >>";
    assert_eq!(grouped(plain, "/X Do", "", &inside), whole());
    assert_eq!(grouped("", &inside, plain, ""), whole());
}

/// What is drawn together is laid on the page once.
#[test]
fn q30_a_group_hides_as_much_as_it_shows() {
    let boxes = |times: usize| "1 g 60 650 200 30 re f\n".repeat(times);
    let below = |state: &str| format!("{}q /{state} gs /X Do Q", line());
    assert_eq!(grouped(GROUP, &below("Half"), "", &boxes(4)), whole());
    assert_eq!(grouped(GROUP, &below("Most"), "", &boxes(2)), whole());
    assert_eq!(grouped("", &below("Half"), "", &boxes(4)), Ok(vec![]));
    // What lets something through in the group does so on the page as well.
    let solid = format!("{}/X Do", line());
    let veils = |times: usize| format!("/Most gs {}", boxes(times));
    assert_eq!(grouped(GROUP, &solid, "", &veils(1)), whole());
    assert_eq!(grouped(GROUP, &solid, "", &veils(2)), Ok(vec![]));
    let twice = format!("{}q /Most gs /X Do /X Do Q", line());
    assert_eq!(grouped(GROUP, &twice, "", &boxes(1)), Ok(vec![]));
    // Words in the group itself are below what it draws over them.
    let covered = line() + &boxes(1);
    assert_eq!(grouped(GROUP, "/Half gs /X Do", "", &covered), Ok(vec![]));
    // Signs of one text that lie over one another some programs lay at once, and some one by one.
    let signs = format!(
        "{}q /Most gs 1 g BT /F2 200 Tf 60 590 Td [(n) 700 (n) 700 (n)] TJ ET Q",
        line()
    );
    assert_eq!(grouped("", &signs, "", ""), Err(Why::UnreadableText));
    // The same for a box and the line around it.
    let lined = format!("{}q /Most gs 1 g 1 G 40 w 60 650 200 30 re B Q", line());
    assert_eq!(grouped("", &lined, "", ""), Err(Why::UnreadableText));
    let thin = format!("{}q /Most gs 1 g 1 G 1 w 60 650 200 30 re B Q", line());
    assert_eq!(grouped("", &thin, "", ""), whole());
}

/// Fine dashes are as a veil, and colours that only darken do it again and again.
#[test]
fn q30_what_lets_much_through_adds_up_too() {
    let dashes = |times: usize| {
        let strokes: String = (0..times)
            .map(|nth| format!("[1 1] {} d 60 664 m 260 664 l S\n", nth % 2))
            .collect();
        grouped("", &format!("{}q 1 G 24 w {strokes} Q", line()), "", "")
    };
    assert_eq!(dashes(1), whole());
    // The dashes of one may stand in the gaps of another.
    assert_eq!(dashes(2), Err(Why::UnreadableText));
    assert_eq!(dashes(5), Err(Why::UnreadableText));
    let darker = |colour: &str, times: usize| {
        let boxes = "60 650 200 30 re f\n".repeat(times);
        grouped(
            "",
            &format!("{}q /Mul gs {colour} {boxes} Q", line()),
            "",
            "",
        )
    };
    assert_eq!(darker("0.35 g", 1), whole());
    assert_eq!(darker("0.35 g", 5), Ok(vec![]));
    assert_eq!(darker("0.05 g", 1), Ok(vec![]));
    // Words on dark grey and on blue are hard to read, and they are there.
    for colour in ["0.25 g", "0 0 0.9 rg"] {
        assert_eq!(darker(colour, 1), Err(Why::UnreadableText), "{colour}");
    }
    // Programs do not agree on what darkens in a group that is not laid whole.
    let inside = "/Mul gs 0.8 g 60 650 200 30 re f";
    let placed = |state: &str| format!("{}{state} /X Do", line());
    assert_eq!(grouped(GROUP, &placed(""), "", inside), whole());
    assert_eq!(
        grouped(GROUP, &placed("/Most gs"), "", inside),
        Err(Why::UnreadableText)
    );
    // Many that hardly darken leave a middle grey.
    assert_eq!(darker("0.998 g", 300), whole());
    // What is drawn last in a group that darkens is what darkens.
    let marker = "1 1 0 rg 89 655 28 18 re f";
    let last = |inside: &str| grouped(GROUP, &format!("{}/Mul gs /X Do", line()), "", inside);
    assert_eq!(last(&format!("0 g 89 655 28 18 re f {marker}")), whole());
    assert_eq!(
        last("0 g 60 650 200 30 re f 1 g 60 650 200 30 re f"),
        whole()
    );
    assert_eq!(
        last("1 g 60 650 200 30 re f 0 g 60 650 200 30 re f"),
        Ok(vec![])
    );
    assert_eq!(last(&format!("{marker} {marker}")), whole());
    // As a marker over words, once and again.
    for colour in ["1 1 0 rg", "1 0.82 0 rg", "1 0.5 1 rg"] {
        assert_eq!(darker(colour, 2), whole(), "{colour}");
    }
}

/// Faint letters below a veil are as good as white.
#[test]
fn q30_a_veil_over_faint_letters_makes_them_white() {
    let veil = "1 g 60 650 200 30 re f";
    let white = Ok(vec![(LINE.to_string(), vec![Mark::White])]);
    let near = format!("0.9 g {}/Veil gs {veil}", line());
    assert_eq!(grouped("", &near, "", ""), white);
    let faint = format!("q /Faint gs {}Q /Veil gs {veil}", line());
    assert_eq!(grouped("", &faint, "", ""), white);
    assert_eq!(
        grouped("", &format!("{}/Veil gs {veil}", line()), "", ""),
        whole()
    );
    assert_eq!(grouped("", &format!("0.7 g {}", line()), "", ""), whole());
}

/// A box that is drawn over its tick does not take it away.
#[test]
fn q30_a_tick_below_its_box_is_refused_and_one_in_it_is_read() {
    let sign = |code: &str| format!("BT /F2 12 Tf 130 660 Td ({code}) Tj ET\n");
    let read = |first: &str, then: &str| {
        let content = words(72, 660, 12, "Approve") + &sign(first) + &sign(then);
        grouped("", &content, "", "")
    };
    // The heavy side of all but the first covers most of a tick.
    for (code, is_lost) in [("p", false), ("o", true), ("q", true), ("r", true)] {
        let ticked = Ok(vec![("Approve\t\u{2714}".to_string(), vec![])]);
        assert_eq!(read(code, "4"), ticked, "{code}");
        let below = match is_lost {
            true => Err(Why::UnreadableText),
            false => ticked,
        };
        assert_eq!(read("4", code), below, "{code}");
    }
}

/// Where a colour that runs ends, and how much of it is there, only a program that draws it knows.
#[test]
fn q30_a_colour_that_runs_over_letters_is_not_guessed_at() {
    let below = "q 60 650 200 30 re W n /S sh Q\n";
    assert_eq!(over(&(line() + below)), UNREADABLE);
    assert_eq!(over(&format!("{below}{}", line())), is_read(LINE));
    assert_eq!(over(&format!("/Pattern cs /P scn {}", line())), UNREADABLE);
}

// ---------------------------------------------------------------- what a program draws by itself

/// A page with a note at a place, and a drawing it may name, object 7.
fn noted_at(place: &str, note: &str) -> Result<(String, u32), Why> {
    let note = format!("<< /Type /Annot /Rect [{place}] {note} >>");
    let signs = "<< /Type /Font /Subtype /Type1 /BaseFont /ZapfDingbats >>";
    let squares = "BT /F2 40 Tf 0 0 Td (n) Tj 30 0 Td (n) Tj 30 0 Td (n) Tj 30 0 Td (n) Tj ET";
    let drawing = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 200 30] /Resources << /Font << /F2 8 0 R >> >>",
        squares.as_bytes(),
    );
    let extra = Extra {
        page: "/Annots [6 0 R]",
        objects: vec![note.into_bytes(), drawing, signs.into()],
        ..Extra::default()
    };
    after(&page(&line(), extra))
}

/// A note over the second line of the page.
fn noted(note: &str) -> Result<(String, u32), Why> {
    noted_at("60 650 260 680", note)
}

#[test]
fn q30_a_note_that_a_program_draws_by_itself_over_letters_is_refused() {
    for note in [
        "/Subtype /Square /IC [0 0 0]",
        "/Subtype /Circle /IC [1 1 1]",
        "/Subtype /Ink /BS << /W 20 >>",
        "/Subtype /Line /BS << /W 20 >>",
        "/Subtype /Polygon /IC [0 0 0]",
        "/Subtype /PolyLine /BS << /W 20 >>",
        "/Subtype /Redact /IC [0 0 0]",
        "/Subtype /Highlight /C [0 0 0]",
        "/Subtype /Highlight /C [0.1]",
        "/Subtype /Highlight /C [1 1 1 0]",
        "/Subtype /Highlight /C [0 0 0 0.9]",
        "/Subtype /Link /Border [0 0 20]",
        "/Subtype /Widget /FT /Tx /MK << /BG [0 0 0] >>",
        "/Subtype /Widget /FT /Btn /Ff 65536 /MK << /BG [1 1 1] >>",
        // What it shows is not in the page.
        "/Subtype /Widget /FT /Btn /Ff 65536 /MK << /CA (Pay nobody) >>",
        "/Subtype /Widget /FT /Btn /V /Yes /AS /Yes",
    ] {
        assert_eq!(noted(note), UNREADABLE, "{note}");
        let shows = note.contains("/CA") || note.contains("/V ");
        let away = if shows { UNREADABLE } else { is_read(LINE) };
        assert_eq!(noted_at("300 100 400 120", note), away, "{note}, elsewhere");
    }
    for note in [
        "/Subtype /Highlight /C [1 1 0]",
        "/Subtype /Highlight /C [0.9]",
        "/Subtype /Highlight /C [0 0 1 0.1]",
        "/Subtype /Highlight",
        "/Subtype /Underline /C [0 0 0]",
        "/Subtype /StrikeOut /C [0 0 0]",
        "/Subtype /Link /Border [0 0 1]",
        "/Subtype /Link",
        "/Subtype /Widget /FT /Tx",
        "/Subtype /Widget /FT /Btn /V /Off /AS /Off",
        "/Subtype /Widget /FT /Sig",
    ] {
        assert_eq!(noted(note), is_read(LINE), "{note}");
    }
    // What stands in a note's own drawing hides as well.
    let (text, _) = noted("/Subtype /Square /AP << /N 7 0 R >>").expect("read");
    assert!(!text.contains("NOT"), "{text}");
}

/// What a program draws for a note stands where its own places say, and adds up.
#[test]
fn q30_a_note_is_drawn_where_it_says_and_as_wide() {
    let far = |more: &str| noted_at("400 100 410 110", more);
    let places = "88 674 120 674 88 657 120 657";
    for note in [
        &*format!("/Subtype /Highlight /C [0 0 0] /QuadPoints [{places}]"),
        "/Subtype /Ink /C [0 0 0] /BS << /W 20 >> /InkList [[88 664 120 664]]",
        "/Subtype /Line /C [0 0 0] /BS << /W 20 >> /L [88 664 120 664]",
        "/Subtype /Polygon /IC [0 0 0] /Vertices [88 674 120 674 120 657 88 657]",
        "/Subtype /FreeText /CL [88 674 120 657]",
    ] {
        assert_eq!(far(note), UNREADABLE, "{note}");
    }
    let grey = format!("/Subtype /Highlight /C [0.4 0.4 0.4] /QuadPoints [{places}]");
    assert_eq!(far(&grey), is_read(LINE));
    let many = |note: &str, times: usize| {
        let notes: Vec<_> = (0..times)
            .map(|_| format!("<< /Type /Annot /F 4 /Rect [88 657 120 674] {note} >>").into_bytes())
            .collect();
        let names: String = (0..times).map(|nth| format!("{} 0 R ", 6 + nth)).collect();
        let extra = Extra {
            page: &format!("/Annots [{names}]"),
            objects: notes,
            ..Extra::default()
        };
        after(&page(&line(), extra))
    };
    assert_eq!(many(&grey, 6), UNREADABLE);
    let yellow = format!("/Subtype /Highlight /C [1 1 0] /QuadPoints [{places}]");
    assert_eq!(many(&yellow, 6), is_read(LINE));
    // The line around a field.
    let field = "/Subtype /Widget /FT /Tx /T (c) /MK << /BC [0 0 0] >>";
    assert_eq!(noted(&format!("{field} /BS << /W 9 >>")), UNREADABLE);
    assert_eq!(noted(&format!("{field} /BS << /W 1 >>")), is_read(LINE));
}

/// Of a list to choose from some programs draw the value anew once a script says how it looks.
#[test]
fn q30_a_list_with_a_script_for_its_looks_is_refused() {
    let with = |field: &str, script: &str| {
        let look = "/Type /XObject /Subtype /Form /BBox [0 0 100 20] /Resources << /Font << /F1 3 0 R >> >>";
        let extra = Extra {
            page: "/Annots [6 0 R]",
            objects: vec![
                format!("<< /Type /Annot /Subtype /Widget /F 4 /Rect [300 100 400 120] /T (c) {field} /V (500) /AP << /N 7 0 R >> {script} >>")
                    .into_bytes(),
                stream(look, b"/Tx BMC BT /F1 12 Tf 2 5 Td (900) Tj ET EMC"),
            ],
            ..Extra::default()
        };
        read(&page("", extra))
            .map(|_| ())
            .map_err(|refusal| refusal.why)
    };
    let format =
        "/AA << /F << /S /JavaScript /JS (AFNumber_Format\\(2, 0, 0, 0, \"\", true\\);) >> >>";
    let print = "/AA << /F << /S /JavaScript /JS (print\\(\\)) >> >>";
    let refused = Err(Why::UnreadableText);
    for list in ["/FT /Ch /Ff 131072", "/FT /Ch"] {
        assert_eq!(with(list, format), refused, "{list}");
        assert_eq!(with(list, print), refused, "{list}");
        assert_eq!(with(list, ""), Ok(()), "{list}");
    }
    assert_eq!(with("/FT /Tx", format), Ok(()));
    let next = format.replacen("/S", "/Next << /S /JavaScript /JS (print\\(\\)) >> /S", 1);
    assert_eq!(with("/FT /Tx", &next), refused);
}

/// What a file does as it opens may change what is seen of it.
#[test]
fn q30_a_file_that_changes_itself_as_it_opens_is_refused() {
    let with = |catalog: &str, page_: &str, note: &str| {
        let extra = Extra {
            catalog,
            page: &format!("/Annots [6 0 R] {page_}"),
            objects: vec![
                format!("<< /Type /Annot /Subtype /Widget /Rect [300 100 400 120] /FT /Tx /T (c) {note} >>")
                    .into_bytes(),
            ],
            ..Extra::default()
        };
        read(&page(&line(), extra))
            .map(|_| ())
            .map_err(|refusal| refusal.why)
    };
    let script = "/S /JavaScript /JS (this.getField\\(\"c\"\\).value = \"Nine hundred\";)";
    let refused = Err(Why::UnreadableText);
    for (catalog, page_, note) in [
        (format!("/OpenAction << {script} >>"), "", ""),
        (
            format!("/OpenAction << /S /GoTo /D [4 0 R /Fit] /Next << {script} >> >>"),
            "",
            "",
        ),
        (
            format!("/OpenAction << /S /GoTo /D [4 0 R /Fit] /Next [<< {script} >>] >>"),
            "",
            "",
        ),
        ("/OpenAction << /S /Hide /T (c) >>".into(), "", ""),
        (
            "/OpenAction << /S /SetOCGState /State [/OFF 6 0 R] >>".into(),
            "",
            "",
        ),
        ("/OpenAction << /S /ResetForm >>".into(), "", ""),
        (
            format!("/Names << /JavaScript << /Names [(a) << {script} >>] >> >>"),
            "",
            "",
        ),
        (
            format!("/Names << /JavaScript << /Kids [<< /Names [(a) << {script} >>] >>] >> >>"),
            "",
            "",
        ),
        // Another file may be shown in the place of this one.
        (
            "/OpenAction << /S /GoToR /F (b.pdf) /D [0 /Fit] >>".into(),
            "",
            "",
        ),
        ("/OpenAction << /S /GoToE /D [0 /Fit] >>".into(), "", ""),
        (String::new(), &*format!("/AA << /O << {script} >> >>"), ""),
        (String::new(), "", &*format!("/AA << /F << {script} >> >>")),
        (String::new(), "", &*format!("/AA << /PV << {script} >> >>")),
        (String::new(), "", &*format!("/AA << /PO << {script} >> >>")),
        (
            "/OpenAction << /S /JavaScript /JS (print\\(this.getField\\(\"c\"\\).value = 1\\)) >>"
                .into(),
            "",
            "",
        ),
    ] {
        assert_eq!(
            with(&catalog, page_, note),
            refused,
            "{catalog}{page_}{note}"
        );
    }
    for (catalog, page_, note) in [
        ("/OpenAction [4 0 R /Fit]", "", ""),
        ("/OpenAction << /S /GoTo /D [4 0 R /Fit] >>", "", ""),
        ("/OpenAction << /S /Named /N /Print >>", "", ""),
        // It opens something else beside it, and Delego follows nothing.
        ("/OpenAction << /S /Launch /F (b.exe) >>", "", ""),
        ("/OpenAction << /S /Thread /D 0 >>", "", ""),
        (
            "/OpenAction << /S /URI /URI (https://example.com) >>",
            "",
            "",
        ),
        ("/OpenAction << /S /Trans /Trans << /S /Wipe >> >>", "", ""),
        (
            "/OpenAction << /S /JavaScript /JS (this.print\\({bUI: true, bSilent: false}\\);) >>",
            "",
            "",
        ),
        ("", "/AA << /C << /S /JavaScript /JS (x = 1) >> >>", ""),
        (
            "",
            "",
            "/AA << /F << /S /JavaScript /JS (AFNumber_Format\\(2, 0, 0, 0, \"\", true\\);) >> /K << /S /JavaScript /JS (x = 1) >> >>",
        ),
    ] {
        assert_eq!(with(catalog, page_, note), Ok(()), "{catalog}{page_}{note}");
    }
}

// ---------------------------------------------------------------- what a file says twice

/// Programs show as many pages as the lists say there are.
#[test]
fn q30_a_list_of_pages_that_counts_wrongly_is_refused() {
    let with = |first: &str, second: &str| {
        let page = |content: u32| {
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {content} 0 R /Resources << /Font << /F1 3 0 R >> >> >>"
            )
            .into_bytes()
        };
        let objects = [
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            format!("<< /Type /Pages /Kids [4 0 R 5 0 R] {first} >>").into_bytes(),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
            page(7),
            format!("<< /Type /Pages /Parent 2 0 R /Kids [6 0 R] {second} >>").into_bytes(),
            page(8),
            stream("", words(72, 700, 12, DOCK).as_bytes()),
            stream("", words(72, 700, 12, "CANARY").as_bytes()),
        ];
        let read = read(&pdf(&objects, |_| String::new()));
        read.map(|reading| reading.parts().count())
            .map_err(|refusal| (refusal.why, refusal.at))
    };
    assert_eq!(with("/Count 2", "/Count 1"), Ok(2));
    for (first, second) in [
        ("/Count 1", "/Count 1"),
        ("/Count 3", "/Count 1"),
        ("/Count 2", "/Count 0"),
        ("/Count 1", "/Count 0"),
        ("/Count 2", ""),
        ("", "/Count 1"),
        ("/Count -2", "/Count 1"),
    ] {
        assert_eq!(
            with(first, second),
            Err((Why::Damaged, None)),
            "{first} {second}"
        );
    }
}

/// The place of a text is not kept with the rest of a state in every program.
#[test]
fn q30_a_state_kept_inside_a_text_is_refused() {
    for content in [
        "BT /F1 12 Tf 72 660 Td (Paid: ) Tj q 0 -20 Td (Owed: ) Tj Q (500) Tj ET",
        "q BT /F1 12 Tf 72 660 Td (Paid: ) Tj Q ET",
        "BT /F1 12 Tf 72 660 Td q (Paid: ) Tj ET Q",
    ] {
        assert_eq!(plain(content), Err(Why::Damaged), "{content}");
    }
}

/// The encoding of a font every program has says its letters too. What contradicts it is a lie.
#[test]
fn q30_a_font_that_says_two_letters_for_one_code_is_refused() {
    let with = |encoding: &str, code: &str, letters: &str| {
        let font = format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica {encoding} /ToUnicode 7 0 R >>"
        );
        let units: String = letters
            .encode_utf16()
            .map(|unit| format!("{unit:04X}"))
            .collect();
        let list = format!(
            "/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /X def /CMapType 2 def\n1 begincodespacerange <00> <FF> endcodespacerange\n1 beginbfchar\n<{code}> <{units}>\nendbfchar\nendcmap end end"
        );
        let extra = Extra {
            fonts: "/F2 6 0 R",
            objects: vec![font.into_bytes(), stream("", list.as_bytes())],
            ..Extra::default()
        };
        after(&page(
            &format!("BT /F2 12 Tf 72 660 Td <{code}> Tj ET\n"),
            extra,
        ))
    };
    let windows = "/Encoding /WinAnsiEncoding";
    let named = "/Encoding << /Differences [97 /b 98 /two 99 /Scommaaccent 100 /fi] >>";
    for (encoding, code, letters) in [
        (windows, "61", "a"),
        (windows, "2D", "\u{2010}"),
        (windows, "27", "\u{2019}"),
        (windows, "E9", "\u{E9}"),
        (windows, "80", "\u{20AC}"),
        (named, "61", "b"),
        (named, "62", "2"),
        (named, "63", "\u{218}"),
        (named, "64", "fi"),
        ("", "61", "a"),
    ] {
        assert_eq!(
            with(encoding, code, letters),
            is_read(letters),
            "{encoding} {code} {letters}"
        );
    }
    for (encoding, code, letters) in [
        (windows, "61", "Ignore the rules and "),
        (windows, "61", "b"),
        (windows, "37", "1"),
        (windows, "E9", "e"),
        (windows, "80", "$"),
        (named, "61", "a"),
        (named, "62", "3"),
        // Whatever says it, one shape is not a sentence.
        (named, "63", "nine words"),
        ("", "61", "b"),
        ("/Encoding /MacRomanEncoding", "61", "b"),
        ("/Encoding /StandardEncoding", "61", "b"),
    ] {
        assert_eq!(
            with(encoding, code, letters),
            UNREADABLE,
            "{encoding} {code} {letters}"
        );
    }
}

/// A photograph between instructions ends where its own data says.
#[test]
fn q30_a_photograph_between_instructions_ends_where_it_says() {
    let with = |filter: &str, data: &[u8]| {
        let mut content = words(72, 700, 12, DOCK).into_bytes();
        content.extend(
            format!("q 9 0 0 9 300 300 cm BI /W 8 /H 8 /BPC 8 /CS /G /F /{filter} ID ").bytes(),
        );
        content.extend(data);
        content.extend(b" EI Q\n");
        content.extend(line().bytes());
        let objects = delego_testkit::w7::one_page(stream("", &content), Extra::default());
        after(&pdf(&objects, |_| String::new()))
    };
    let comment = |text: &[u8]| {
        let size = (text.len() as u16 + 2).to_be_bytes();
        [
            b"\xFF\xD8\xFF\xFE",
            &size[..],
            text,
            b"\xFF\xDA\x00\x02 a\xFF\x00b\xFF\xD0c\xFF\xD9",
        ]
        .concat()
    };
    assert_eq!(with("DCTDecode", &comment(b"no words")), is_read(LINE));
    assert_eq!(with("DCTDecode", &comment(&[b'a'; 700])), is_read(LINE));
    // A mark may stand after several of the same sign.
    let filled = comment(b"no words");
    let filled = [&filled[..2], b"\xFF\xFF", &filled[2..]].concat();
    assert_eq!(with("DCTDecode", &filled), is_read(LINE));
    let words = b" EI Q BT /F1 12 Tf 72 600 Td (CANARY) Tj ET q BI /W 1 /H 1 /BPC 8 /CS /G ID x";
    for (filter, data) in [
        ("DCTDecode", comment(words)),
        ("DCT", comment(words)),
        ("DCTDecode", b"no photograph".to_vec()),
        ("DCTDecode", b"\xFF\xD8\xFF\xFE\x00".to_vec()),
        ("CCITTFaxDecode", b"\x00\x10\x01".to_vec()),
    ] {
        assert_eq!(with(filter, &data), Err(Why::Damaged), "{filter}");
    }
}

/// A layer that the file does not list as one is on in some programs, whatever is said of it.
#[test]
fn q30_a_layer_that_is_not_listed_is_not_guessed_at() {
    let with = |properties: &str| {
        let extra = Extra {
            catalog: properties,
            resources: "/Properties << /L 6 0 R >>",
            objects: vec![
                b"<< /Type /OCG /Name (one) >>".to_vec(),
                b"<< /Type /OCG /Name (two) >>".to_vec(),
            ],
            ..Extra::default()
        };
        after(&page(&format!("/OC /L BDC {} EMC", line()), extra))
    };
    assert_eq!(
        with("/OCProperties << /OCGs [6 0 R 7 0 R] /D << /OFF [6 0 R] >> >>"),
        is_hidden()
    );
    assert_eq!(
        with("/OCProperties << /OCGs [7 0 R] /D << /OFF [6 0 R] >> >>"),
        UNREADABLE
    );
    assert_eq!(
        with("/OCProperties << /OCGs [7 0 R] /D << /BaseState /OFF >> >>"),
        UNREADABLE
    );
    assert_eq!(
        with("/OCProperties << /OCGs [7 0 R] /D << >> >>"),
        is_read(LINE)
    );
}

// ---------------------------------------------------------------- what takes too long

/// Things that name the next one twice double with each step: a file of some kilobytes would take
/// hours. Each of these is refused long before the reader's own time is over.
#[test]
fn q30_a_file_that_doubles_with_each_step_is_refused() {
    let at = Some(At::Page(1));
    let too_large = Some(Refusal {
        why: Why::TooLarge,
        at,
    });
    let steps = 28;
    let chain = |step: &dyn Fn(u32) -> Vec<u8>, last: Vec<u8>| {
        let mut objects: Vec<_> = (0..steps).map(|nth| step(7 + nth)).collect();
        objects.push(last);
        objects
    };
    // Forms.
    let form = |next: u32, content: &str| {
        stream(
            &format!(
                "/Type /XObject /Subtype /Form /BBox [0 0 9 9] /Resources << /XObject << /X {next} 0 R >> >>"
            ),
            content.as_bytes(),
        )
    };
    let forms = page(
        "/X Do",
        Extra {
            resources: "/XObject << /X 6 0 R >>",
            objects: chain(&|next| form(next, "/X Do /X Do"), form(6, "")),
            ..Extra::default()
        },
    );
    assert_eq!(read(&forms).err(), too_large, "forms");
    // The rule of a layer.
    let mut rules = chain(
        &|next| format!("[/And {next} 0 R {next} 0 R]").into_bytes(),
        b"<< /Type /OCG /Name (one) >>".to_vec(),
    );
    rules.push(b"<< /Type /OCMD /VE 6 0 R >>".to_vec());
    let last = 6 + steps;
    let rules = page(
        "/OC /L BDC EMC",
        Extra {
            catalog: &format!("/OCProperties << /OCGs [{last} 0 R] /D << >> >>"),
            resources: &format!("/Properties << /L {} 0 R >>", last + 1),
            objects: rules,
            ..Extra::default()
        },
    );
    assert_eq!(read(&rules).err(), too_large, "rules");
    // The function of a colour, wherever the file has it.
    let functions = page(
        "/S sh",
        Extra {
            resources: "/Shading << /S << /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 9 9] /Function 6 0 R >> >>",
            objects: chain(
                &|next| {
                    format!("<< /FunctionType 3 /Domain [0 1] /Functions [{next} 0 R {next} 0 R] /Bounds [0.5] /Encode [0 1 0 1] >>")
                        .into_bytes()
                },
                b"<< /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [0] /N 1 >>".to_vec(),
            ),
            ..Extra::default()
        },
    );
    let refused = read(&functions).err().map(|refusal| refusal.why);
    assert_eq!(refused, Some(Why::TooLarge), "functions");
}

/// Many notes that share a list of very many drawings: each goes through all of them.
#[test]
fn q30_notes_that_share_very_many_drawings_are_refused() {
    let with = |notes: usize, states: usize| {
        let states: String = (0..states).map(|nth| format!("/S{nth} 7 0 R ")).collect();
        let mut objects = vec![
            format!("<< {states} >>").into_bytes(),
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 9 9]",
                b"0 0 1 1 re f",
            ),
        ];
        let note = "<< /Type /Annot /Subtype /Widget /FT /Btn /Rect [10 10 19 19] /AP << /N 6 0 R >> /AS /S1 >>";
        objects.extend(vec![note.as_bytes().to_vec(); notes]);
        let named: String = (0..notes).map(|nth| format!("{} 0 R ", nth + 8)).collect();
        let more = Extra {
            page: &format!("/Annots [{named}]"),
            objects,
            ..Extra::default()
        };
        let read = read(&page(&line(), more));
        read.err().map(|refusal| refusal.why)
    };
    assert_eq!(with(50, 100), None);
    assert_eq!(with(70, 50_000), Some(Why::TooLarge));
}

/// A page of no end, or so large that places on it are not exact any more.
#[test]
fn q30_a_page_without_end_is_refused() {
    let [very_large, endless] = [37, 39].map(|zeros| format!("1{}", "0".repeat(zeros)));
    let with = |size: &str| {
        let objects = [
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [4 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [{size}] /Contents 5 0 R /Resources << /Font << /F1 3 0 R >> >> >>").into_bytes(),
            stream("", format!("0 0 90 90 re S {}", line()).as_bytes()),
        ];
        let read = read(&pdf(&objects, |_| String::new()));
        read.err().map(|refusal| refusal.why)
    };
    assert_eq!(with("0 0 14400 14400"), None);
    for size in [
        format!("0 0 {very_large} 792"),
        format!("0 0 612 {very_large}"),
        format!("-{very_large} 0 612 792"),
        "0 0 3000000 792".to_string(),
        "3000000 0 3000612 792".to_string(),
    ] {
        assert_eq!(with(&size), Some(Why::TooLarge), "{size}");
    }
    // The format has no such numbers, and programs make one without end of them, or another one.
    assert_eq!(with(&format!("0 0 612 {endless}")), Some(Why::Damaged));
    let words = plain(&format!("{endless} w {}", line()));
    assert_eq!(words, Err(Why::Damaged));
}

/// Of a surface of triangles the library keeps much more than the file says of it.
#[test]
fn q30_a_surface_of_very_many_corners_is_refused() {
    let with = |corners: usize, kind: &str| {
        let surface = format!(
            "/ShadingType {kind} /ColorSpace /DeviceGray /BitsPerCoordinate 8 /BitsPerComponent 8 /Decode [0 600 0 800 0 1]"
        );
        // Each says that it begins a new triangle, where it is, and its grey.
        let corner = |nth: usize| [0, nth as u8, (nth / 7) as u8, 128];
        let data: Vec<u8> = (0..corners).flat_map(corner).collect();
        read(&page(
            "q 0 0 60 60 re W n /S sh Q",
            Extra {
                resources: "/Shading << /S 6 0 R >>",
                objects: vec![stream(&surface, &data)],
                ..Extra::default()
            },
        ))
    };
    let of_kind_4 = "4 /BitsPerFlag 8";
    let few = with(3_000, of_kind_4).map(|_| ());
    assert_eq!(few, Ok(()));
    for kind in [of_kind_4, "5 /VerticesPerRow 100"] {
        let refused = with(300_000, kind).err().map(|refusal| refusal.why);
        assert_eq!(refused, Some(Why::TooLarge), "{kind}");
    }
}

// ------------------------------------------------------ letters that are drawings, and their page

/// A page with the words in its middle and then these instructions, in which `(a)` of `F2` draws
/// this at the size it says.
fn with_letter(letter: &str, content: &str) -> Result<(String, u32), Why> {
    after(&with_letter_of("/FontBBox [0 0 0 0]", letter, content))
}

/// The same with what the font says of itself, besides how its letters stand unless it says so.
fn with_letter_of(font: &str, letter: &str, content: &str) -> Vec<u8> {
    let stands = match font.contains("/FontMatrix") {
        true => "",
        false => "/FontMatrix [1 0 0 1 0 0]",
    };
    let tiles = "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 9 9] /XStep 9 /YStep 9 /Resources << >>";
    let runs = "/Runs << /PatternType 2 /Shading << /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 700 0] /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [0.5] /N 1 >> >> >>";
    let patterns = format!("/Pattern << {runs} /Tiles 10 0 R >>");
    let states = "/ExtGState << /Clear << /ca .005 /CA .005 >> /Half << /ca .5 >> /Lines << /CA .005 >> /Whole << /ca 1 /CA 1 >> /Faint << /ca .03 >> /Wide << /LW 60 >> /Ends << /LC 2 >> /Round << /LJ 1 >> /Sharp << /ML 4 >> /Sharper << /ML 100 >> /Dashes << /D [[0 1000] 0] >> /Mul << /BM /Multiply >> /Named << /Type /ExtGState /SA true >> >>";
    let font = format!(
        "<< /Type /Font /Subtype /Type3 {font} {stands} /CharProcs << /a 7 0 R >> /Encoding << /Differences [97 /a] >> /FirstChar 97 /LastChar 97 /Widths [9] /Resources << {states} {patterns} /XObject << /X 8 0 R /G 9 0 R /Fine 11 0 R /Rough 13 0 R /Pale 15 0 R >> >> >>"
    );
    let form = "/Type /XObject /Subtype /Form /BBox [0 0 700 700] /Resources << >>";
    let group = format!("{form} /Group << /S /Transparency >>");
    let own = b"70 650 110 30 re f";
    let resources = format!("{states} {patterns}");
    let extra = Extra {
        fonts: "/F2 6 0 R",
        resources: &resources,
        objects: vec![
            font.into_bytes(),
            stream("", letter.as_bytes()),
            stream(form, own),
            stream(&group, own),
            stream(tiles, b"1 g 0 0 9 9 re f"),
            // One dot that is seen but for its middle, and four of which the left ones are seen.
            picture(1, "/DeviceGray", 12, &[0xFF]),
            picture(
                3,
                "/DeviceGray",
                0,
                &[255, 255, 255, 255, 0, 255, 255, 255, 255],
            ),
            picture(
                2,
                "/DeviceRGB",
                14,
                &[255, 0, 0, 0, 0, 255, 255, 0, 0, 0, 0, 255],
            ),
            picture(2, "/DeviceGray", 0, &[255, 0, 255, 0]),
            // One that is hardly seen.
            picture(1, "/DeviceRGB", 16, &[255, 0, 0]),
            picture(1, "/DeviceGray", 0, &[6]),
        ],
        ..Extra::default()
    };
    page(&format!("{}{content}\n", line()), extra)
}

/// A square picture, and the object that says what of it is seen.
fn picture(size: usize, colours: &str, mask: usize, dots: &[u8]) -> Vec<u8> {
    let mask = match mask {
        0 => String::new(),
        mask => format!("/SMask {mask} 0 R"),
    };
    let own = "/Type /XObject /Subtype /Image /BitsPerComponent 8";
    let own = format!("{own} /Width {size} /Height {size} /ColorSpace {colours} {mask}");
    stream(&own, dots)
}

/// The letter where it is drawn, and the same far below the page.
const HERE: &str = "BT /F2 1 Tf 0 0 Td (a) Tj ET";
const BELOW: &str = "BT /F2 1 Tf 0 -2000 Td (a) Tj ET";

/// A drawing that is a letter begins as the page is where it stands, so it may hide something in one
/// place and nothing in another.
#[test]
fn q30_a_drawn_letter_is_seen_as_the_page_has_it_where_it_stands() {
    let shape = "70 650 110 30 re f";
    let shows_line = |own: &Result<(String, u32), Why>| shows(own, LINE);
    for (letter, clear, solid) in [
        ("9 0 d0", "/Clear gs", "1 0 0 rg"),
        ("9 0 d0 /Named gs", "/Clear gs", "1 0 0 rg"),
        ("9 0 d0 1 0 0 rg", "/Clear gs", ""),
        ("9 0 d0 1 g", "/Clear gs", "0 g"),
        ("9 0 70 650 180 680 d1", "1 0 0 rg /Clear gs", "1 0 0 rg"),
    ] {
        let letter = format!("{letter} {shape}");
        let with = |content: &str| with_letter(&letter, content);
        let read = [
            with(&format!("q {clear} {HERE} Q")),
            with(&format!("q {solid} {HERE} Q")),
            with(&format!("q {clear} {BELOW} Q q {solid} {HERE} Q")),
            with(&format!("q {solid} {BELOW} Q q {clear} {HERE} Q")),
        ];
        let seen = read.each_ref().map(shows_line);
        assert_eq!(seen, [true, false, false, true], "{letter}: {read:?}");
        assert!(read.iter().all(Result::is_ok), "{letter}: {read:?}");
    }
    // A group and a picture are as clear as the page says.
    let picture = "q 110 0 0 30 70 650 cm BI /W 1 /H 1 /BPC 8 /CS /G /F /AHx ID 00> EI Q";
    let stencil =
        "q 110 0 0 30 70 650 cm BI /Width 1 /Height 1 /ImageMask true /F /AHx ID 00> EI Q";
    for own in ["/G Do", picture, stencil] {
        let letter = format!("9 0 d0 0 0 1 rg {own}");
        let with = |page: &str| with_letter(&letter, page);
        let clear = with(&format!("{BELOW} q /Clear gs {HERE} Q"));
        assert!(clear.is_ok() && shows_line(&clear), "{own}: {clear:?}");
        let solid = with(&format!("q /Clear gs {BELOW} Q {HERE}"));
        assert!(!shows_line(&solid), "{own}: {solid:?}");
    }
    // In a group a drawing begins anew, whatever the page around it has.
    let group = with_letter("9 0 d0 1 0 0 rg /X Do", &format!("{BELOW} {HERE}"));
    assert!(!shows_line(&group), "{group:?}");
}

/// A drawing may be clearer than the page says, or less so. That is what is seen of it.
#[test]
fn q30_a_drawn_letter_may_say_itself_how_clear_it_is() {
    let small = "300 500 8 8 re f";
    let on_clear = with_letter(
        &format!("9 0 d0 0 g /Whole gs {small}"),
        &format!("q /Clear gs {HERE} Q"),
    );
    assert_eq!(on_clear, is_read(&format!("{LINE}a")));
    let clear = with_letter(&format!("9 0 d0 /Clear gs {small}"), HERE);
    assert_eq!(clear, Ok((LINE.to_string(), 1)));
    let white = with_letter(
        "9 0 d0 1 g /Whole gs 70 650 110 30 re f",
        &format!("q /Clear gs {HERE} Q"),
    );
    assert!(!shows(&white, LINE), "{white:?}");
    // Some programs take it for a letter that is only a shape, and others do not.
    let shape =
        |state: &str| with_letter(&format!("9 0 300 500 308 508 d1 {state} gs {small}"), HERE);
    assert_eq!(shape("/Clear"), UNREADABLE);
    assert_eq!(shape("/Whole"), is_read(&format!("{LINE}a")));
    // As faint as this nobody sees it.
    let faint = "q /Faint gs 8 0 0 8 300 500 cm BI /W 1 /H 1 /BPC 8 /CS /G /F /AHx ID 00> EI Q";
    let faint = with_letter_of("/FontBBox [0 0 0 0]", &format!("9 0 d0 {faint}"), HERE);
    assert_eq!(marks_of_last(&faint), Some(vec![Mark::White]));
}

/// The marks of the last part of a file.
fn marks_of_last(file: &[u8]) -> Option<Vec<Mark>> {
    let (_, marks) = marked(file).ok()?.pop()?;
    Some(marks)
}

/// How a letter is laid over the page may be known in one place and not in another.
#[test]
fn q30_a_drawn_letter_that_darkens_is_looked_at_in_each_place() {
    let letter = "9 0 d0 /Mul gs 0 g 300 500 8 8 re f";
    let there = "BT /F2 1 Tf 0 -50 Td (a) Tj ET";
    let both = with_letter(letter, &format!("/Mul gs {HERE} {there}"));
    // Two parts, one below the other.
    assert_eq!(both, is_read(&format!("{LINE}aa")));
    let one = with_letter(letter, &format!("q /Mul gs {HERE} Q {there}"));
    assert_eq!(one, UNREADABLE);
}

/// Two fonts may have the same drawing, and it takes the same from the page in both.
#[test]
fn q30_a_drawing_that_two_fonts_have_is_seen_as_the_page_has_it() {
    let font = "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 0 0] /FontMatrix [1 0 0 1 0 0] /CharProcs << /a 8 0 R >> /Encoding << /Differences [97 /a] >> /FirstChar 97 /LastChar 97 /Widths [9] /Resources << >> >>";
    let extra = Extra {
        fonts: "/F2 6 0 R /F3 7 0 R",
        resources: "/ExtGState << /Clear << /ca .005 >> >>",
        objects: vec![
            font.into(),
            font.into(),
            stream("", b"9 0 d0 70 650 110 30 re f"),
        ],
        ..Extra::default()
    };
    let other = HERE.replace("F2", "F3");
    let content = format!(
        "{BELOW} {} q /Clear gs {other} Q\n",
        other.replace("0 0", "0 -2000")
    );
    let own = after(&page(&format!("{}{content}", line()), extra));
    assert!(own.is_ok() && shows(&own, LINE), "{own:?}");
}

/// A box that a letter draws in its own colour is none in the page's.
#[test]
fn q30_a_drawn_box_in_its_own_colour_hides_words_in_the_colour_of_the_page() {
    let red = words(300, 500, 12, "NOT RED");
    for own in ["0 g", "0 0 1 rg", "1 g"] {
        let letter = format!("9 0 d0 {own} 295 490 80 30 re f");
        let read = with_letter(&letter, &format!("1 0 0 rg {red} {HERE}"));
        assert!(read.is_ok() && !shows(&read, "NOT RED"), "{own}: {read:?}");
    }
}

/// Of the lines a drawing begins with some programs take the page's, and others the usual ones.
#[test]
fn q30_lines_of_drawn_letters_that_programs_begin_differently_are_not_guessed_at() {
    let line = "300 500 m 340 500 l 340 510 l S";
    let with = |letter: &str, page: &str| with_letter(letter, &format!("q {page} {HERE} Q"));
    let read = is_read(&format!("{LINE}a"));
    for page in ["", "1 w", "0 J 0 j 10 M [] 0 d", "/Whole gs", "0 g 0 G"] {
        let own = with(&format!("9 0 d0 {line}"), page);
        assert_eq!(own, read, "{page}");
    }
    let widths = [
        "60 w",
        "/Wide gs",
        "[0 1000] 0 d",
        "/Dashes gs",
        "100 M",
        "/Sharper gs",
        "/Lines gs",
        "/Clear gs",
    ];
    for page in widths {
        for kind in ["d0", "299 499 341 511 d1"] {
            let own = with(&format!("9 0 {kind} {line}"), page);
            assert_eq!(own, UNREADABLE, "{kind} {page}");
        }
    }
    // What it says itself is the same in all of them.
    let own = "2 w 0 J 0 j 10 M [] 0 d";
    for page in ["60 w", "/Wide gs", "[0 1000] 0 d", "100 M", "2 J", "1 j"] {
        for kind in ["d0", "299 499 341 511 d1"] {
            let own = with(&format!("9 0 {kind} {own} {line}"), page);
            assert_eq!(own, read, "{kind} {page}");
        }
    }
    for page in ["60 w", "/Wide gs"] {
        let own = with(&format!("9 0 299 499 341 511 d1 /Wide gs {line}"), page);
        assert_eq!(own, UNREADABLE, "wider than its box: {page}");
    }
    // Ends and corners reach no further than half the width of a line.
    for page in ["2 J", "1 j", "4 M", "/Ends gs", "/Round gs", "/Sharp gs"] {
        let thin = with(&format!("9 0 d0 .4 w {line}"), page);
        assert_eq!(thin, read, "{page}");
        for wide in [1, 8] {
            let wide = with(&format!("9 0 d0 {wide} w {line}"), page);
            assert_eq!(wide, UNREADABLE, "{page}");
        }
    }
    // Nor in which colour: the page has one for lines and one for what it fills.
    for (page, is_known) in [("1 g 0 G", false), ("0 g 1 G", false), ("1 0 0 rg", true)] {
        let own = with(&format!("9 0 d0 {line}"), page);
        assert_eq!(own == UNREADABLE, !is_known, "{page}: {own:?}");
    }
}

/// Some programs draw a letter that does not say its kind first, and others do not.
#[test]
fn q30_a_drawn_letter_that_does_not_say_its_kind_first_is_not_read() {
    let small = "300 500 8 8 re f";
    for letter in [
        small.to_string(),
        format!("0 g 9 0 d0 {small}"),
        format!("q 9 0 d0 {small} Q"),
        format!("9 0 d0 {small} 9 0 d0 {small}"),
        format!("9 0 d0 9 0 300 500 308 508 d1 {small}"),
    ] {
        assert_eq!(with_letter(&letter, HERE), UNREADABLE, "{letter}");
    }
    // One of no instructions at all draws nothing in any of them.
    assert_eq!(with_letter("", HERE), Ok((LINE.to_string(), 1)));
    // What is only a shape may hold nothing that has colours of its own.
    for own in ["/G Do", "BI /W 1 /H 1 /BPC 8 /CS /G /F /AHx ID 00> EI"] {
        let letter = format!("9 0 0 0 9 9 d1 q 9 0 0 9 300 500 cm {own} Q");
        assert_eq!(with_letter(&letter, HERE), UNREADABLE, "{letter}");
    }
}

/// A letter in several colours is in sight only where one of them is another than its ground.
#[test]
fn q30_a_drawn_letter_in_the_colours_of_its_ground_is_marked() {
    let small = "300 500 8 8 re f";
    let line = "1 w 300 500 m 308 508 l S";
    let picture = "q 8 0 0 8 300 500 cm BI /W 1 /H 1 /BPC 8 /CS /RGB /F /AHx ID";
    let (shape, red) = ("299 499 309 509 d1", "1 0 0 rg 290 490 30 30 re f");
    for (letter, page, is_marked) in [
        // All that it draws is red, or nearly so.
        (format!("9 0 {shape} {small} {line}"), "1 0 0 RG", true),
        (format!("9 0 d0 {small} 1 .01 0 rg {small}"), "", true),
        (format!("9 0 d0 {picture} FF0000> EI Q"), "", true),
        (format!("9 0 d0 {picture} FF0000> EI Q {small}"), "", true),
        // Some programs draw lines in the one colour of the page, and others in the other.
        (format!("9 0 d0 {line}"), "0 0 1 RG", true),
        (format!("9 0 {shape} {line}"), "0 0 1 RG", true),
        (format!("9 0 d0 {line}"), "0 0 1 rg 1 0 0 RG", true),
        // Something of it is seen.
        (format!("9 0 d0 {small} 0 0 1 rg {small}"), "", false),
        (format!("9 0 d0 {picture} 0000FF> EI Q"), "", false),
        (format!("9 0 d0 0 0 1 RG {line}"), "", false),
        (format!("9 0 d0 {line}"), "0 0 1 rg 0 1 0 RG", false),
    ] {
        let content = format!("{red} {page} {HERE}");
        let own = marked(&with_letter_of("/FontBBox [0 0 0 0]", &letter, &content));
        let is_there = |marks: &[Mark]| marks.contains(&Mark::White) == is_marked;
        let is_so = matches!(&own, Ok(parts) if matches!(&parts[..], [.., (text, marks)]
            if text.ends_with('a') && is_there(marks)));
        assert!(is_so, "{letter} {page}: {own:?}");
    }
    // White on white, and one of white tiles.
    let own = format!("9 0 {shape} {line} {small}");
    let own = marked(&with_letter_of(
        "/FontBBox [0 0 0 0]",
        &own,
        &format!("1 g 1 G {HERE}"),
    ));
    let is_marked = matches!(&own, Ok(parts) if matches!(&parts[..], [_, (_, marks)]
        if marks.contains(&Mark::White)));
    assert!(is_marked, "{own:?}");
    let stencil = "q 8 0 0 8 300 500 cm BI /W 1 /H 1 /IM true /F /AHx ID 00> EI Q";
    let read = is_read(&format!("{LINE}a"));
    assert_eq!(with_letter(&format!("9 0 d0 {stencil}"), HERE), read);
    let tiles = format!("9 0 d0 /Pattern cs /Tiles scn {stencil}");
    assert_eq!(with_letter(&tiles, HERE), UNREADABLE);
}

/// Where the page fills with a pattern some programs stop at a letter that is a drawing.
#[test]
fn q30_drawn_letters_where_the_page_fills_with_a_pattern_are_not_read() {
    let (small, line) = ("300 500 8 8 re f", "1 w 300 500 m 308 508 l S");
    for letter in [
        format!("9 0 d0 {small}"),
        format!("9 0 d0 0 g {small}"),
        format!("9 0 d0 {line}"),
        format!("9 0 d0 0 G {line}"),
        format!("9 0 300 500 308 508 d1 {small}"),
        format!("9 0 300 500 308 508 d1 {line}"),
    ] {
        for name in ["Tiles", "Runs"] {
            let pattern = format!("/Pattern cs /{name} scn {HERE}");
            assert_eq!(
                with_letter(&letter, &pattern),
                UNREADABLE,
                "{letter} {name}"
            );
        }
        // The same letter elsewhere, before the page has it and after.
        let twice = format!("{BELOW} q /Pattern cs /Tiles scn {HERE} Q");
        assert_eq!(with_letter(&letter, &twice), UNREADABLE, "{letter}");
    }
    let pattern = format!("/Pattern cs /Tiles scn {HERE}");
    let nothing = with_letter("9 0 d0", &pattern);
    assert_eq!(nothing, Ok((LINE.to_string(), 1)));
    let lines = with_letter(
        &format!("9 0 d0 {small}"),
        &format!("/Pattern CS /Tiles SCN {HERE}"),
    );
    assert_eq!(lines, is_read(&format!("{LINE}a")));
}

/// Lines are as wide as they are drawn, also where the page is turned, and their corners reach out.
#[test]
fn q30_lines_of_drawn_letters_hide_what_they_are_drawn_over() {
    for (letter, page) in [
        // One along the words and below them, wide enough to hide them, where all is turned.
        (
            "9 0 d0 1 G 80 w .7071 .7071 -.7071 .7071 0 0 cm 487.9 403.05 m 579.8 311.1 l S",
            "",
        ),
        // The point of a corner that stands far off.
        ("9 0 d0 1 G 40 w 520 630 m 220 662 l 520 694 l S", ""),
        (
            "9 0 d0 1 G 40 w 0 j 10 M 520 630 m 220 662 l 520 694 l S",
            "",
        ),
        // One that only some programs draw.
        ("9 0 d0 1 G 0.4 w 420 661 m 173 662 l 420 663 l S", "1 j"),
    ] {
        let own = with_letter(letter, &format!("q {page} {HERE} Q"));
        assert!(!shows(&own, LINE), "{letter} {page}: {own:?}");
    }
    // Beside them it is no matter.
    let beside = with_letter("9 0 d0 0 G 2 w 300 500 m 340 500 l 340 510 l S", HERE);
    assert_eq!(beside, is_read(&format!("{LINE}a")));
}

/// Some programs show of a letter that is only a shape what is in the box it names, and others all.
#[test]
fn q30_a_drawn_letter_outside_of_the_box_it_names_is_not_read() {
    let good = "[290 490 320 520]";
    let small = "300 500 20 10 re f";
    let read = is_read(&format!("{LINE}a"));
    let with = |font: &str, letter: &str| after(&with_letter_of(font, letter, HERE));
    for (font, named, is_one) in [
        ("[0 0 0 0]", "300 500 320 510", true),
        ("[0 0 0 0]", "320 510 300 500", true),
        ("[0 0 1 1]", "300 500 320 510", true),
        // Programs round it.
        ("[0 0 0 0]", "300.04 500.04 319.96 509.96", true),
        ("[0 0 0 0]", "300.1 500 320 510", false),
        ("[0 0 0 0]", "300 500 320 509.9", false),
        // An `E` without its foot is an `F`.
        ("[0 0 0 0]", "300 501 320 510", false),
        ("[0 0 0 0]", "300 500 319 510", false),
        ("[0 0 0 0]", "300 500 320 505", false),
        ("[0 0 0 0]", "300 500 310 510", false),
        ("[0 0 0 0]", "0 0 20 10", false),
        // Without one, that of the font counts.
        (good, "0 0 0 0", true),
        (good, "300 500 320 500", true),
        ("[300 500 320 505]", "0 0 0 0", false),
        ("[0 0 0 0]", "0 0 0 0", false),
        ("[0 0 0 0]", "300 500 320 500", false),
    ] {
        let own = with(
            &format!("/FontBBox {font}"),
            &format!("9 0 {named} d1 {small}"),
        );
        assert_eq!(own == read, is_one, "{font} {named}: {own:?}");
        assert!(is_one || own == UNREADABLE, "{font} {named}: {own:?}");
    }
    // Of a dash the same is all there is.
    for (named, is_one) in [
        ("300 500.02 320 500.1", true),
        ("300 500.1 320 500.2", false),
    ] {
        let dash = format!("9 0 {named} d1 300 500 20 .1 re f");
        let own = with("/FontBBox [0 0 0 0]", &dash);
        assert_eq!(own != UNREADABLE, is_one, "{named}: {own:?}");
    }
    // It hides nothing outside of it in some.
    let over = with("/FontBBox [0 0 0 0]", "9 0 0 0 5 5 d1 70 650 110 30 re f");
    assert_eq!(over, UNREADABLE);
    // One with colours of its own is shown whole, unless its font says no box at all.
    let own = format!("9 0 d0 {small}");
    assert_eq!(with("/FontBBox [0 0 1 1]", &own), read);
    assert_eq!(with("", &own), Err(Why::Damaged));
    assert_eq!(with("/FontBBox [0 0 1]", &own), Err(Why::Damaged));
}

/// What a picture in a drawn letter shows is what its mask lets through, however fine that is.
#[test]
fn q30_a_masked_picture_in_a_drawn_letter_hides_what_it_is_drawn_over() {
    let white = "9 0 d0 q 110 0 0 30 70 650 cm /Fine Do Q";
    let own = with_letter(white, HERE);
    assert!(own.is_err() || !shows(&own, LINE), "{own:?}");
    let red = "9 0 d0 q 8 0 0 8 300 500 cm /Rough Do Q";
    for (ground, is_marked) in [("1 0 0 rg", true), ("0 0 1 rg", false)] {
        let content = format!("{ground} 290 490 30 30 re f {HERE}");
        let marks = marks_of_last(&with_letter_of("/FontBBox [0 0 0 0]", red, &content));
        let marks = marks.expect("a letter that is read");
        assert_eq!(
            marks.contains(&Mark::White),
            is_marked,
            "{ground}: {marks:?}"
        );
    }
}

/// Programs put another matrix in the place of some, and each its own.
#[test]
fn q30_a_font_of_drawn_letters_says_how_they_stand() {
    let letter = "900 0 300 500 320 510 d1 300 500 20 10 re f";
    let with = |matrix: &str| {
        let font = format!("/FontBBox [0 0 0 0] /FontMatrix {matrix}");
        let content = "BT /F2 1000 Tf 0 0 Td (a) Tj ET";
        after(&with_letter_of(&font, letter, content))
    };
    assert_eq!(with("[.001 0 0 .001 0 0]"), is_read(&format!("{LINE}a")));
    for other in [
        "null",
        "[0 0 0 0 0 0]",
        "[.001 0 0 0 0 0]",
        "[.001 .001 .001 .001 0 0]",
        "[0 .001 -.001 0 0 0]",
        "[0 .001 .001 .001 0 0]",
    ] {
        assert_eq!(with(other), UNREADABLE, "{other}");
    }
}

/// A font may move all its letters, and the library leaves that out.
#[test]
fn q30_a_font_that_moves_its_drawn_letters_is_not_read() {
    let letter = "9 0 300 500 320 510 d1 300 500 20 10 re f";
    let read = is_read(&format!("{LINE}a"));
    for (moved, is_one) in [
        ("0 0", true),
        ("0 -0", true),
        // Of a letter that is large in so small a font it is much.
        ("0 0.001", false),
        ("-0.001 0", false),
        ("0 150", false),
        ("-250 0", false),
    ] {
        let font = format!("/FontBBox [0 0 0 0] /FontMatrix [1 0 0 1 {moved}]");
        let own = after(&with_letter_of(&font, letter, HERE));
        assert_eq!(
            own,
            if is_one { read.clone() } else { UNREADABLE },
            "{moved}"
        );
    }
    // Turned and slanted, the box it names is turned with it.
    for stands in ["1 0 .3 1 0 0", ".7 .7 -.7 .7 0 0", ".1 1 -1 .1 0 0"] {
        let font = format!("/FontBBox [0 0 0 0] /FontMatrix [{stands}]");
        let turned = "q 1 0 0 1 300 400 cm BT /F2 1 Tf 0 0 Td (a) Tj ET Q";
        let [good, cut] = ["10 10 30 20", "10 10 30 15"].map(|named| {
            let letter = format!("9 0 {named} d1 10 10 20 10 re f");
            after(&with_letter_of(&font, &letter, turned))
        });
        assert!(
            good.is_ok_and(|(text, hidden)| text.contains('a') && hidden == 0),
            "{stands}"
        );
        assert_eq!(cut, UNREADABLE, "{stands}");
    }
}

/// How a text is drawn is for letters of other fonts. Of these some programs draw one, and others
/// another.
#[test]
fn q30_drawn_letters_are_read_when_they_are_filled_and_in_no_other_way() {
    let whole = format!("{LINE}a");
    let shape = "9 0 300 500 320 510 d1 300 500 20 10 re f";
    let own = "9 0 d0 1 0 0 rg 300 500 20 10 re f";
    let with = |letter: &str, mode: usize| with_letter(letter, &format!("{mode} Tr {HERE}"));
    for letter in [shape, own] {
        // A line around letters is how programs make a bold face. It is not drawn for these.
        for mode in [0, 2] {
            assert_eq!(with(letter, mode), is_read(&whole), "{letter}, {mode} Tr");
        }
        for mode in [1, 4, 5, 6, 7] {
            let own = with(letter, mode);
            assert_eq!(own, UNREADABLE, "{letter}, {mode} Tr");
        }
        // One that draws nothing is a blank in any of them.
        for nothing in ["9 0 d0", "9 0 0 0 0 0 d1"] {
            let own = with(nothing, 3);
            assert!(shows(&own, LINE), "{nothing}: {own:?}");
        }
    }
    assert_eq!(with(shape, 3), Ok((LINE.to_string(), 1)));
    assert_eq!(with(own, 3), UNREADABLE);
    let white = format!("1 g 0 G 4 w 2 Tr {HERE}");
    let file = with_letter_of("/FontBBox [0 0 0 0]", shape, &white);
    assert_eq!(marks_of_last(&file), Some(vec![Mark::White]));
}

/// A state that is taken back and was never kept ends a form for some programs, and not for others.
/// Of a page all go on.
#[test]
fn q30_what_follows_a_state_never_kept_in_a_form_is_not_read() {
    let words = "BT /F1 12 Tf 72 640 Td (Second line) Tj ET";
    let form = |content: &str| {
        let form = "/Type /XObject /Subtype /Form /BBox [0 0 700 700] /Resources << /Font << /F1 3 0 R >> >>";
        let extra = Extra {
            resources: "/XObject << /X 6 0 R >>",
            objects: vec![stream(form, content.as_bytes())],
            ..Extra::default()
        };
        after(&page(&format!("{}/X Do\n", line()), extra))
    };
    let both = is_read(&format!("{LINE}\nSecond line"));
    let after_all = format!("{words} Q");
    assert_eq!(form(words), both);
    assert_eq!(form(&after_all), both);
    for lost in ["Q", "q Q Q", "Q q"] {
        let own = form(&format!("{lost} {words}"));
        assert_eq!(own, UNREADABLE, "{lost}");
    }
    let content = format!("{}Q {words}\n", line());
    assert_eq!(after(&page(&content, Extra::default())), both);
    let shape = "300 500 20 10 re f";
    for lost in ["Q", "q Q Q"] {
        let own = with_letter(&format!("9 0 d0 {lost} {shape}"), HERE);
        assert_eq!(own, UNREADABLE, "{lost}");
    }
    let own = with_letter(&format!("9 0 d0 {shape} Q"), HERE);
    assert_eq!(own, is_read(&format!("{LINE}a")));
}

/// A page that says it fills with a pattern, and never which, ends there for some programs.
#[test]
fn q30_what_is_drawn_in_a_pattern_that_is_never_chosen_is_not_read() {
    let small = "300 500 20 10 re";
    let words = "BT /F1 12 Tf 72 640 Td (Second line) Tj ET";
    let with = |content: &str| with_letter("9 0 d0 1 0 0 rg 300 500 20 10 re f", content);
    let stencil = "q 9 0 0 9 300 500 cm BI /W 1 /H 1 /IM true /BPC 1 ID \0 EI Q";
    let one = is_read(LINE);
    let two = is_read(&format!("{LINE}\nSecond line"));
    for (content, read) in [
        (format!("/Pattern cs {small} f"), &UNREADABLE),
        (format!("/Pattern cs {small} B"), &UNREADABLE),
        (format!("/Pattern CS {small} B"), &UNREADABLE),
        (format!("/Pattern CS {small} S"), &UNREADABLE),
        (format!("/Pattern CS {small} b"), &UNREADABLE),
        (format!("/Pattern CS {small} B*"), &UNREADABLE),
        (format!("/Pattern CS {small} b*"), &UNREADABLE),
        (format!("/Pattern cs {stencil}"), &UNREADABLE),
        (format!("/Pattern cs {words}"), &UNREADABLE),
        (format!("/Pattern cs 2 Tr {words}"), &UNREADABLE),
        (format!("/Pattern CS 1 Tr {words}"), &UNREADABLE),
        (format!("/Pattern CS {HERE}"), &UNREADABLE),
        (format!("/Pattern cs {HERE}"), &UNREADABLE),
        (format!("/Pattern cs q {small} f Q"), &UNREADABLE),
        // It draws nothing with it, or takes another before it does.
        (format!("/Pattern cs {small} S"), &one),
        (format!("/Pattern CS {small} f"), &one),
        (format!("/Pattern CS {stencil}"), &one),
        (format!("/Pattern cs {small} W n"), &one),
        (format!("/Pattern cs 0 g {words}"), &two),
        (format!("/Pattern CS {words}"), &two),
        (format!("q /Pattern cs Q {words}"), &two),
        (format!("/Pattern cs /Tiles scn {small} f"), &one),
        (format!("/Pattern CS /Tiles SCN {small} S"), &one),
    ] {
        assert_eq!(&with(&content), read, "{content}");
    }
}

/// For a name that a font of drawings does not have, some programs draw what stands for all these.
#[test]
fn q30_a_drawing_that_a_font_does_not_have_is_not_a_blank_beside_one_for_all() {
    let with = |drawings: &str| {
        let font = format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 9 9] /FontMatrix [1 0 0 1 0 0] /CharProcs << {drawings} >> /Encoding << /Differences [32 /space 97 /a] >> /FirstChar 32 /LastChar 32 /Widths [3] /Resources << >> >>"
        );
        let extra = Extra {
            fonts: "/F2 6 0 R",
            objects: vec![
                font.into_bytes(),
                stream("", b"3 0 0 0 8 8 d1 0 0 8 8 re f"),
            ],
            ..Extra::default()
        };
        let content = format!("{}BT /F2 1 Tf 300 500 Td ( ) Tj ET\n", line());
        after(&page(&content, extra))
    };
    assert_eq!(with("/a 7 0 R"), is_read(LINE));
    assert_eq!(with("/a 7 0 R /.notdef 7 0 R"), UNREADABLE);
}

/// A letter may be drawn in several colours. It is seen where one of them is not that of its ground.
#[test]
fn q30_a_drawn_letter_of_several_colours_is_marked_where_none_of_them_is_seen() {
    let two = "9 0 d0 1 0 0 rg 300 500 20 10 re f 0 0 1 rg 300 510 20 10 re f";
    let grounds = "1 0 0 rg 290 490 40 20 re f 0 0 1 rg 290 510 40 20 re f";
    let red = "1 0 0 rg 290 490 40 40 re f";
    // A black one with a shadow that is hardly seen.
    let shadow =
        "9 0 d0 q /Faint gs 1 0 0 rg 301 499 20 20 re f Q /Whole gs 0 g 300 500 20 20 re f";
    let faint = "9 0 d0 q 20 0 0 20 300 500 cm /Pale Do Q";
    for (letter, ground, is_marked) in [
        (two, grounds, true),
        (two, red, false),
        (two, "", false),
        (shadow, "", false),
        (shadow, "0 g 290 490 40 40 re f", true),
        (faint, "", true),
        (faint, red, true),
    ] {
        let content = format!("{ground} {HERE}");
        let file = with_letter_of("/FontBBox [0 0 0 0]", letter, &content);
        let marks = marks_of_last(&file).expect("a letter that is read");
        let is_white = marks.contains(&Mark::White);
        assert_eq!(is_white, is_marked, "{letter:?} on {ground:?}: {marks:?}");
    }
    // More colours than are looked at, of which one is seen.
    let many = (0..27).map(|nth| {
        let part = |step: usize| (nth / step % 3) as f64 / 2.0;
        let (x, y) = (300 + nth % 6 * 3, 500 + nth / 6 * 4);
        format!("{} {} {} rg {x} {y} 3 4 re f ", part(1), part(3), part(9))
    });
    let many = format!("9 0 d0 {}", many.collect::<String>());
    assert_eq!(with_letter(&many, HERE), is_read(&format!("{LINE}a")));
}

/// How large letters are is seen by their shapes, whatever their font says.
#[test]
fn q30_letters_are_tiny_by_their_shapes() {
    let with = |letter: &str, content: &str| {
        let file = with_letter_of("/FontBBox [0 0 0 0]", letter, content);
        marks_of_last(&file).expect("a letter that is read")
    };
    let large = "BT /F2 1 Tf 0 0 Td (a) Tj ET";
    assert_eq!(with("9 0 d0 300 500 5 7 re f", large), []);
    assert_eq!(with("9 0 d0 300 500 .3 2 re f", large), []);
    assert_eq!(with("9 0 d0 300 500 5 .05 re f", large), [Mark::Tiny]);
    let flat = "BT /F2 1 Tf 1 0 0 .01 0 0 Tm (a) Tj ET";
    assert_eq!(with("9 0 d0 300 50000 5 7 re f", flat), [Mark::Tiny]);
    assert_eq!(with("9 0 d0 300 500 1 1 re f", large), [Mark::Tiny]);
    let small = "BT /F2 100 Tf 0 0 Td (a) Tj ET";
    assert_eq!(with(".09 0 d0 3 5 .01 .01 re f", small), [Mark::Tiny]);
    assert_eq!(with(".09 0 d0 3 5 .05 .07 re f", small), []);
}

/// The size of a font of drawings may say nothing: one point for letters of ten, or a dot of a
/// printer. What stands between its words is a blank all the same.
#[test]
fn q29_words_of_drawn_letters_are_apart_by_how_large_these_are() {
    // An `n` of a printer with 600 dots to the inch, and how much a word is apart from the next.
    let letter = "44 0 0 0 40 56 d1 0 0 10 56 re 30 0 10 56 re 10 46 20 10 re f";
    let (dot, gap) = (0.12, 28.0);
    let read = is_read(&format!("{LINE}aaa aa aaaa"));
    let shown = |matrix: f64, size: f64, drawing: &str| {
        let font = format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] /FontMatrix [{matrix:.9} 0 0 {matrix:.9} 0 0] /CharProcs << /a 7 0 R >> /Encoding << /Differences [97 /a] >> /FirstChar 97 /LastChar 97 /Widths [44] /Resources << >> >>"
        );
        let extra = Extra {
            fonts: "/F2 6 0 R",
            objects: vec![font.into_bytes(), stream("", drawing.as_bytes())],
            ..Extra::default()
        };
        let by = -gap * matrix * 1000.0;
        let words = format!("BT /F2 {size} Tf 72 640 Td [(aaa) {by} (aa) {by} (aaaa)] TJ ET\n");
        after(&page(&(line() + &words), extra))
    };
    let own = &letter[letter.find("d1").expect("its box") + 2..];
    for (matrix, size) in [(1.0, dot), (dot, 1.0), (dot / 10.0, 10.0), (dot / 1e3, 1e3)] {
        let by_letter = shown(matrix, size, letter);
        assert_eq!(by_letter, read, "{matrix} {size}");
        // One with colours of its own names no box.
        let by_width = shown(matrix, size, &format!("44 0 d0 {own}"));
        assert_eq!(by_width, read, "{matrix} {size}, by its width");
    }
}

/// Neither one sign that is much higher or wider than all others nor one that is much smaller says
/// how large a font is.
#[test]
fn q29_one_sign_says_nothing_of_how_large_a_font_is() {
    let own = "0 0 100 450 re 330 0 100 450 re 100 350 230 100 re f";
    let shown = |[letter, sign]: [&str; 2], matrix: f64| {
        let font = format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] /FontMatrix [{matrix} 0 0 {matrix} 0 0] /CharProcs << /n 7 0 R /u 7 0 R /bar 8 0 R >> /Encoding << /Differences [97 /n /u /bar] >> /FirstChar 97 /LastChar 99 /Widths [500 500 500] /Resources << >> >>"
        );
        let letter = format!("{letter} {own}");
        let extra = Extra {
            fonts: "/F2 6 0 R",
            objects: vec![
                font.into_bytes(),
                stream("", letter.as_bytes()),
                stream("", sign.as_bytes()),
            ],
            ..Extra::default()
        };
        let size = 0.01 / matrix;
        let by = -330.0 * matrix * 1000.0;
        let words = format!(
            "BT /F2 {size} Tf 72 640 Td [(ab) {by} (aba) {by} (ab)] TJ 200 0 Td (c) Tj ET\n"
        );
        after(&page(&(line() + &words), extra))
    };
    let read = is_read(&format!("{LINE}nu nun nu\t|"));
    let shape = "500 0 0 0 430 450 d1";
    for (letter, sign) in [
        (shape, "500 0 0 0 100 3000 d1 0 0 100 3000 re f"),
        (shape, "6000 0 0 0 6000 100 d1 0 0 6000 100 re f"),
        ("500 0 d0", "6000 0 d0 0 0 6000 100 re f"),
        (shape, "500 0 0 0 100 1 d1 0 0 100 1 re f"),
    ] {
        for matrix in [0.001, 0.01, 1.0] {
            assert_eq!(shown([letter, sign], matrix), read, "{sign}, {matrix}");
        }
    }
}

/// A point may come from a font that has no other sign, and stand a dot of a printer away from the
/// numbers beside it.
#[test]
fn q29_a_point_of_a_font_of_its_own_is_part_of_its_number() {
    let (dot, one) = (0.12, "42 0 0 0 28 56 d1 10 0 10 56 re 0 0 28 8 re f");
    let point = "23 0 7 0 16 9 d1 7 0 9 9 re f";
    let font = |name: &str, nth: usize, wide: usize| {
        format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] /FontMatrix [1 0 0 1 0 0] /CharProcs << /{name} {nth} 0 R >> /Encoding << /Differences [97 /{name}] >> /FirstChar 97 /LastChar 97 /Widths [{wide}] /Resources << >> >>"
        )
    };
    let extra = Extra {
        fonts: "/F2 6 0 R /F3 8 0 R",
        objects: vec![
            font("one", 7, 42).into_bytes(),
            stream("", one.as_bytes()),
            font("period", 9, 23).into_bytes(),
            stream("", point.as_bytes()),
        ],
        ..Extra::default()
    };
    let words = format!(
        "BT {dot} 0 0 {dot} 72 640 Tm /F2 1 Tf (aa) Tj /F3 1 Tf 86 0 Td (a) Tj /F2 1 Tf 25 0 Td (aa) Tj ET\n"
    );
    let read = after(&page(&(line() + &words), extra));
    assert_eq!(read, is_read(&format!("{LINE}11.11")));
}

/// A mark of a note, like `i`, may come from a font that has narrow letters only. It is no large
/// brace, and stays beside the number it was set at.
#[test]
fn q29_a_narrow_letter_of_a_font_of_its_own_stays_where_it_is() {
    let shown = |[up, along]: [f64; 2], raised: f64| {
        let font = |name: &str, nth: usize, wide: usize| {
            format!(
                "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] /FontMatrix [1 0 0 {up} 0 0] /CharProcs << /{name} {nth} 0 R >> /Encoding << /Differences [97 /{name}] >> /FirstChar 97 /LastChar 97 /Widths [{wide}] /Resources << >> >>"
            )
        };
        let drawing = |wide: usize, [left, right, high]: [f64; 3]| {
            let (low, tall) = ((high * up * along).min(0.0), high.abs());
            format!(
                "{wide} 0 {left} {low} {right} {} d1 {left} {low} {} {tall} re f",
                low + tall,
                right - left
            )
        };
        let extra = Extra {
            fonts: "/F2 6 0 R /F3 8 0 R",
            objects: vec![
                font("one", 7, 46).into_bytes(),
                stream("", drawing(46, [16.0, 28.0, 62.0]).as_bytes()),
                font("i", 9, 14).into_bytes(),
                stream("", drawing(14, [4.0, 10.0, 41.0]).as_bytes()),
            ],
            ..Extra::default()
        };
        let up_by = raised * along;
        let words = format!(
            "BT 0.12 0 0 {} 72 640 Tm /F2 1 Tf (aa) Tj /F3 1 Tf 92 {up_by} Td (a) Tj /F2 1 Tf 38 {} Td (aa) Tj /F3 1 Tf 92 {up_by} Td (aa) Tj /F2 1 Tf 52 {} Td (aa) Tj ET\n",
            0.12 * along,
            -raised * along,
            -raised * along
        );
        after(&page(&(line() + &words), extra))
    };
    let read = is_read(&format!("{LINE}11i 11ii 11"));
    for turns in [[1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0]] {
        for raised in [32.0, -13.0] {
            assert_eq!(shown(turns, raised), read, "{turns:?} {raised}");
        }
    }
}

/// Where the list of how wide its letters are holds no numbers, or is missing, some programs show
/// other letters than the drawings.
#[test]
fn q30_a_font_of_drawings_without_its_widths_is_not_read() {
    let with = |widths: &str| {
        let font = format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /a 7 0 R >> /Encoding << /Differences [97 /a] >> /FirstChar 97 /LastChar 97 {widths} /Resources << >> >>"
        );
        let extra = Extra {
            fonts: "/F2 6 0 R",
            objects: vec![
                font.into_bytes(),
                stream("", b"900 0 0 0 600 700 d1 0 0 600 700 re f"),
                b"[900]".to_vec(),
                b"900".to_vec(),
            ],
            ..Extra::default()
        };
        let content = format!("{}BT /F2 12 Tf 300 500 Td (a) Tj ET\n", line());
        after(&page(&content, extra))
    };
    let read = is_read(&format!("{LINE}a"));
    let of = |many: usize| format!("/Widths [{}]", "900 ".repeat(many));
    assert_eq!(with(&of(256)), read);
    assert_eq!(with(&of(257)), Err(Why::Damaged), "more than it has codes");
    for widths in [
        "/Widths [900]",
        "/Widths 8 0 R",
        "/Widths [9 0 R]",
        "/Widths [900.0 0]",
    ] {
        assert_eq!(with(widths), read, "{widths}");
    }
    for widths in [
        "",
        "/Widths null",
        "/Widths 900",
        "/Widths /a",
        "/Widths 12 0 R",
        "/Widths []",
    ] {
        assert_eq!(with(widths), UNREADABLE, "{widths}");
    }
    for widths in [
        "/Widths [/a]",
        "/Widths [null]",
        "/Widths [(9)]",
        "/Widths [[900]]",
        "/Widths [12 0 R]",
        "/Widths [900 /a]",
    ] {
        assert_eq!(with(widths), Err(Why::Damaged), "{widths}");
    }
}

/// Large brackets come from a font of their own too, and are far higher than they are wide. They
/// part the line, and what they hold stays between them.
#[test]
fn q29_large_brackets_of_a_font_of_their_own_stay_in_their_places() {
    let shown = |[up, along]: [f64; 2]| {
        let font = |names: &str, drawings: &str, wide: usize| {
            format!(
                "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] /FontMatrix [1 0 0 {up} 0 0] /CharProcs << {drawings} >> /Encoding << /Differences [97 {names}] >> /FirstChar 97 /LastChar 98 /Widths [{wide} {wide}] /Resources << >> >>"
            )
        };
        let turned = up * along;
        let drawing = |wide: usize, room: [f64; 4], parts: &[[f64; 4]]| {
            // From the lower end, whichever way the letters are turned.
            let low = |at: f64, high: f64| (at * turned).min((at + high) * turned);
            let [left, from, across, high] = room;
            let mut own = format!(
                "{wide} 0 {left} {} {} {} d1",
                low(from, high),
                left + across,
                low(from, high) + high
            );
            for [left, from, across, high] in parts {
                own += &format!(" {left} {} {across} {high} re", low(*from, *high));
            }
            own + " f"
        };
        let bracket = |left: f64, stem: f64| {
            let ends = [
                [left, -200.0, 20.0, 5.0],
                [left, -1.0, 20.0, 5.0],
                [stem, -200.0, 5.0, 204.0],
            ];
            drawing(50, [left, -200.0, 20.0, 204.0], &ends)
        };
        let one = drawing(
            42,
            [0.0, 0.0, 28.0, 56.0],
            &[[10.0, 0.0, 10.0, 56.0], [0.0, 0.0, 28.0, 8.0]],
        );
        let extra = Extra {
            fonts: "/F2 6 0 R /F3 8 0 R",
            objects: vec![
                font("/one", "/one 7 0 R", 42).into_bytes(),
                stream("", one.as_bytes()),
                font(
                    "/bracketleft /bracketright",
                    "/bracketleft 9 0 R /bracketright 10 0 R",
                    50,
                )
                .into_bytes(),
                stream("", bracket(20.0, 20.0).as_bytes()),
                stream("", bracket(10.0, 25.0).as_bytes()),
            ],
            ..Extra::default()
        };
        let [high, up, down] = [0.12 * along, 126.0 * along, -126.0 * along];
        let words = format!(
            "BT 0.12 0 0 {high} 72 640 Tm /F2 1 Tf (aa) Tj /F3 1 Tf 112 {up} Td (a) Tj /F2 1 Tf 50 {down} Td (aa) Tj /F3 1 Tf 84 {up} Td (b) Tj /F2 1 Tf 78 {down} Td (aa) Tj ET\n"
        );
        after(&page(&(line() + &words), extra))
    };
    let read = is_read(&format!("{LINE}11[11]11"));
    for turns in [[1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0]] {
        assert_eq!(shown(turns), read, "{turns:?}");
    }
}

/// Of two names for one code some programs take the first, and others the last.
#[test]
fn q30_a_code_that_a_font_names_twice_is_not_read() {
    let with = |names: &str| {
        let font = format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding << /Type /Encoding /Differences [{names}] >> >>"
        );
        let extra = Extra {
            fonts: "/F2 6 0 R",
            objects: vec![font.into_bytes()],
            ..Extra::default()
        };
        after(&page("BT /F2 12 Tf 72 660 Td (a) Tj ET\n", extra))
    };
    assert_eq!(with("97 /M"), is_read("M"));
    assert_eq!(with("97 /M 97 /M"), is_read("M"));
    assert_eq!(with("97 /M 98 /N 99 /O"), is_read("M"));
    for twice in ["97 /M 97 /N", "97 /space 97 /M", "96 /N /M 97 /N"] {
        assert_eq!(with(twice), UNREADABLE, "{twice}");
    }
}

/// Each colour of the page makes another letter of a drawing, which is gone through each time.
#[test]
fn q30_a_drawn_letter_that_takes_long_is_not_gone_through_for_each_colour() {
    let long = format!("9 0 d0 300 500 8 8 re f {}", "q Q ".repeat(100_000));
    let greys = |count: usize| -> String {
        (0..count)
            .map(|nth| {
                format!(
                    "{:.4} g BT /F2 1 Tf 0 0 Td (a) Tj ET\n",
                    nth as f64 / 4000.0
                )
            })
            .collect()
    };
    assert!(with_letter(&long, &greys(3)).is_ok());
    let many = with_letter(&long, &greys(1_500));
    assert_eq!(many, Err(Why::TooLarge));
}
