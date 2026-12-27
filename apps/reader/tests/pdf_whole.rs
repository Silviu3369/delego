//! A page whose instructions name something that is not as the format says (M10 T10.6, gate Q30).
//!
//! Edge, Windows or both stop drawing a page at such an instruction, and the PDF library goes on:
//! a person reads "Do not", and an agent would read "Do not pay 500 EUR". Each case here was drawn
//! with both programs. The wrong ones are refused, and the right ones beside them are read.

use delego_domain::reading::{Answer, Format, Mark, Reading, Why, check};
use delego_testkit::w7::{Extra, simple, stream, words};

const TINT: &str = "<< /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [0] /N 1 >>";
const WHITE: &str = "/WhitePoint [0.9505 1 1.089]";

/// A page that draws two texts, and something between them. Its objects are `6 0 R` and on.
fn page(between: &str, more: Extra) -> Result<Reading, Why> {
    let content = format!(
        "{}{between}\n{}",
        words(72, 700, 12, "Do not"),
        words(330, 700, 12, "pay 500 EUR")
    );
    let said = delego_reader::read(Format::Pdf, &simple(&content, more));
    match check(Format::Pdf, &said.to_bytes()).expect("Delego takes the answer") {
        Answer::Reading(reading) => Ok(reading),
        Answer::Refused(refusal) => Err(refusal.why),
    }
}

/// Whether the page is read whole. One that is not is refused.
fn is_whole(between: &str, resources: &str, objects: &[Vec<u8>]) -> bool {
    let more = Extra {
        resources,
        objects: objects.to_vec(),
        ..Extra::default()
    };
    match page(between, more) {
        Ok(reading) => {
            assert_eq!(
                reading.text(),
                "Do not\tpay 500 EUR",
                "{between} {resources}"
            );
            true
        }
        Err(why) => {
            let is_so = matches!(why, Why::Damaged | Why::UnreadableText);
            assert!(is_so, "{why:?}: {between} {resources}");
            false
        }
    }
}

fn instructions(right: &[&str], wrong: &[&str]) {
    for own in right {
        assert!(is_whole(own, "", &[]), "read: {own}");
    }
    for own in wrong {
        assert!(!is_whole(own, "", &[]), "refused: {own}");
    }
}

/// Something named `/X` of a kind, and an instruction that uses it.
fn named(kind: &str, uses: &str, objects: &[Vec<u8>], right: &[&str], wrong: &[&str]) {
    let own = |own: &str| is_whole(uses, &format!("/{kind} << /X {own} >>"), objects);
    for right in right {
        assert!(own(right), "read: {uses} {right}");
    }
    for wrong in wrong {
        assert!(!own(wrong), "refused: {uses} {wrong}");
    }
}

#[test]
fn q30_an_instruction_with_a_number_that_it_cannot_have_is_refused() {
    let right = [
        "0 J 1 J 2 J 0 j 1 j 2 j 0 w 0.5 w 1 M 10 M 0 i 100 i 1 w 1 M",
        "[] 0 d [3] 0 d [3 0] 1 d [0.5 2] -1 d [] 0 d",
        "q Q Q",
        "2147483647 w -2147483648 0 m n",
        "/Foo ri /RelativeColorimetric ri",
        "BX 5 J9 (a) /b fish EX BX EX",
        "/DeviceRGB cs 1 0 0 sc /DeviceCMYK CS 0 0 0 1 SCN 0 g 0 G",
        "/DeviceGray cs 5 sc 0 sc",
        "BT /F1 20000000 Tf 1000000 0 0 1000000 9 9 Tm ET",
        "BT 1000000 0 0 1000000 9 9 Tm ET BT /F1 12 Tf ( ) Tj ET",
    ];
    let wrong = [
        "3 J",
        "-1 J",
        "1.0 J",
        "1.5 J",
        "3 j",
        "2.0 j",
        "-1 w",
        "0 M",
        "0.99 M",
        "-1 i",
        "[0] 0 d",
        "[0 0] 0 d",
        "[-1] 0 d",
        "[3 -1] 0 d",
        "[/a] 0 d",
        "[(a)] 0 d",
        "[99999999999] 0 d",
        "q Q Q Q",
        "BT 1.0 Tr ET",
        "BT 8 Tr ET",
        "2147483648 w",
        "-2147483649 0 m n",
        "BX 9 J EX",
        "BX BX EX EX",
        "BX BX",
        "EX",
        "BX 5 cs EX",
        "/DeviceGray cs 0 0 sc",
        "/DeviceRGB cs 0 sc",
        "/DeviceRGB cs 0 0 0 0 sc",
        "/DeviceCMYK cs 0 0 0 sc",
        "/DeviceRGB CS 0 SC",
        "0 0 0 sc",
        "0 0 0 rg 0 sc",
        "0 0 0 1 k 0 sc",
        "0 0 0 1 K 0 SC",
        "0 0 0 RG 0 SC",
        "0 0 0 1 k 0 g 0 0 0 1 sc",
        "/Pattern cs 0 sc",
        "/Foo cs",
        "/CalGray cs",
        "/G cs",
        "/DeviceGray cs /X scn",
        // Letters larger than some programs can reckon with, and none beside them.
        "BT /F1 12 Tf 1000000 0 0 1000000 9 9 Tm ( ) Tj ET",
        "BT /F1 12 Tf 1 0 0 -1000000 9 9 Tm ( ) Tj ET",
        "BT /F1 20000000 Tf ( ) Tj ET",
        "BT /F1 -20000000 Tf ( ) Tj ET",
    ];
    instructions(&right, &wrong);
}

/// Each instruction is small, and all of them together make a drawing larger than some programs can
/// reckon with: they show nothing after it.
#[test]
fn q30_a_drawing_made_larger_and_larger_is_refused() {
    let larger = |times: usize| format!("q {} Q", "999 0 0 999 0 0 cm ".repeat(times));
    let [small, large, huge] = [2, 3, 12].map(larger);
    instructions(
        &[
            &small,
            // Larger, and as much smaller again.
            &format!(
                "q {} Q",
                "9999 0 0 9999 0 0 cm 0.0001 0 0 0.0001 0 0 cm ".repeat(9)
            ),
            // What was before `q` stands again after `Q`.
            &format!("{small} {small} {small}"),
        ],
        &[
            &large,
            &huge,
            "q 0 -20000000 0.001 0 0 0 cm Q",
            // Letters, by their size, by where they stand and by the page.
            "q 1000 0 0 1000 0 0 cm BT /F1 100 Tf 101 0 0 101 0 0 Tm ( ) Tj ET Q",
        ],
    );
    let form = |matrix: &str| {
        let form = format!("/Type /XObject /Subtype /Form /BBox [0 0 9 9] /Matrix [{matrix}]");
        let objects = [stream(&form, b"")];
        is_whole(
            "q 999 0 0 999 0 0 cm /X Do Q",
            "/XObject << /X 6 0 R >>",
            &objects,
        )
    };
    assert!(form("999 0 0 999 0 0"));
    assert!(!form("99999 0 0 99999 0 0"));
}

/// What printers' programs write for the tints of an ink: a table of many places, each a little
/// darker than the one before it.
#[test]
fn q29_a_tint_from_a_table_of_many_places_is_read() {
    let drawn = |inks: &str, uses: &str, sizes: &str, data: &[u8]| {
        let numbers = "0 1 ".repeat(inks.split(' ').count());
        let table = format!(
            "/FunctionType 0 /Domain [{numbers}] /Range [0 1] /Size [{sizes}] /BitsPerSample 8"
        );
        is_whole(
            &format!("q /X cs {uses} scn 200 5 9 9 re f Q"),
            &format!("/ColorSpace << /X [/DeviceN [{inks}] /DeviceGray 6 0 R] >>"),
            &[stream(&table, data)],
        )
    };
    let even = |place: usize, places: usize| (255 - place * 255 / (places - 1)) as u8;
    for places in [2, 17, 33, 255, 256, 1365] {
        let table: Vec<u8> = (0..places).map(|place| even(place, places)).collect();
        for tint in ["0.05", "0.3", "0.5", "0.75", "0.999"] {
            let is_read = drawn("/Day", tint, &places.to_string(), &table);
            assert!(is_read, "{tint} of {places}");
        }
    }
    let of_two: Vec<u8> = (0..33 * 33)
        .map(|place| even(place % 33, 33) / 2 + even(place / 33, 33) / 2)
        .collect();
    for tints in ["0.5 0.3", "0.31 0.77", "0.98 0.02"] {
        assert!(drawn("/Day /Night", tints, "33 33", &of_two), "{tints}");
    }
    // One that jumps, a little beside the tint and right at it.
    let jumps = |at: usize, places: usize| -> Vec<u8> {
        let place = |place: usize| if place < at { 255 } else { 0 };
        (0..places).map(place).collect()
    };
    for (at, is_read) in [(120, true), (127, true), (128, false), (129, true)] {
        assert_eq!(
            drawn("/Day", "0.5", "256", &jumps(at, 256)),
            is_read,
            "{at}"
        );
    }
    // Hardly to be seen in programs (0.96), and in the PDF library a grey that is (0.91).
    assert!(!drawn("/Day", "0.09", "257", &jumps(24, 257)));
}

/// Some programs stop at a filled shape that reaches much farther than any page does.
#[test]
fn q30_a_filled_shape_that_reaches_very_far_is_refused() {
    let far = "q 1000000 0 0 1000000 0 0 cm";
    instructions(
        &[
            "q 0 0 90000000 0.001 re f Q",
            &format!("{far} 0 0 90 0.000000001 re f Q"),
            // What is not filled may reach as far as it likes, and nothing is left of it after.
            "q 0 0 900000000 900000000 re W n 1 1 1 1 re f Q",
            &format!("{far} 0 0 900 900 re n 0 0 1 0.000000001 re f Q"),
        ],
        &[
            "q 0 0 900000000 0.001 re f Q",
            "q 0 0 0.001 -900000000 re f Q",
            "q 0 900000000 0.001 1 re f Q",
            "q 900000000 0 1 0.001 re f Q",
            "q 1 0 0 1 -900000000 0 cm 0 0 0.001 1 re f Q",
            "q 1 0 0 1 0 900000000 cm 0 0 0.001 1 re f Q",
            "q 1 0 0 1 90000000 0 cm 0 0 90000000 0.001 re f Q",
            "q 900000000 0 -900000000 0.001 re f Q",
            "q 0 0 m 900000000 0 l 900000000 0.001 l h f* Q",
            "q 0 0 m 1 1 1 1 1 900000000 c B Q",
            &format!("{far} 0 0 900 0.000000001 re b* Q"),
            &format!("{far} 0 0 900 0.000000001 re b Q"),
            &format!("{far} 0 0 0.000000001 900 re F Q"),
            "q 0 1 -1 0 0 0 cm 0 0 900000000 0.001 re f Q",
            "q 1 0 0 1 900000000 0 cm 0 0 1 1 re f Q",
        ],
    );
    let masked = |before: &str, more: &str, width: &str| {
        let mask = "/Type /XObject /Subtype /Form /BBox [0 0 600 800] /Group << /S /Transparency /CS /DeviceGray >>";
        let drawing = format!("1 g 0 0 {width} 0.001 re f");
        let objects = [stream(&format!("{mask} {more}"), drawing.as_bytes())];
        is_whole(
            &format!("q {before} /G gs 0 0 1 1 re f Q"),
            "/ExtGState << /G << /SMask << /S /Luminosity /G 6 0 R >> >> >>",
            &objects,
        )
    };
    assert!(masked("", "", "900"));
    assert!(!masked("", "", "900000000"));
    assert!(!masked("1000000 0 0 1 0 0 cm", "", "900"));
    assert!(!masked("", "/Matrix [1000000 0 0 1 0 0]", "900"));
    // The same mask again, now larger.
    let twice = "/G gs 1000000 0 0 1 0 0 cm";
    assert!(!masked(twice, "", "900"));
}

/// A colour space, and as many numbers as its colours have.
#[test]
fn q30_a_colour_of_a_space_that_is_not_whole_is_refused() {
    let table = stream("", &[0, 128, 255]);
    let two = stream("/FunctionType 4 /Domain [0 1 0 1] /Range [0 1]", b"{ pop }");
    let objects = [table, two];
    let own = |text: &str| text.replace("WP", WHITE).replace("TINT", TINT);
    let of = |uses: &str, right: &[&str], wrong: &[&str]| {
        let right: Vec<String> = right.iter().map(|text| own(text)).collect();
        let wrong: Vec<String> = wrong.iter().map(|text| own(text)).collect();
        let right: Vec<&str> = right.iter().map(String::as_str).collect();
        let wrong: Vec<&str> = wrong.iter().map(String::as_str).collect();
        named("ColorSpace", uses, &objects, &right, &wrong);
    };
    let one = "q /X cs 0 sc 0 scn Q";
    of(
        one,
        &[
            "/DeviceGray",
            "[/DeviceGray]",
            "[/CalGray << WP >>]",
            "[/CalGray << WP /Gamma 2.2 /BlackPoint [0 0 0] >>]",
            "[/Indexed /DeviceGray 2 6 0 R]",
            "[/Indexed /DeviceRGB 1 <000000FFFFFF>]",
            "[/Indexed [/Separation /Night /DeviceGray TINT] 1 <00FF>]",
            "[/Separation /Night /DeviceGray TINT]",
            "[/Separation /All /DeviceGray TINT]",
            "[/Separation /Night [/CalGray << WP >>] TINT]",
            "[/DeviceN [/Night] /DeviceGray TINT]",
        ],
        &[
            "/Foo",
            "/CalGray",
            "/G",
            "5",
            "(a)",
            "null",
            "<< >>",
            "[]",
            "[5]",
            "[/Foo]",
            "[/CalGray]",
            "[/CalGray 5]",
            "[/CalGray << >>]",
            "[/CalGray << WP >> 5]",
            "[/CalGray << /WhitePoint [0.95 0.9 1.09] >>]",
            "[/CalGray << /WhitePoint [0 1 0] >>]",
            "[/CalGray << /WhitePoint [0.95 1] >>]",
            "[/CalGray << /WhitePoint [/a 1 1] >>]",
            "[/CalGray << WP /Gamma 0 >>]",
            "[/CalGray << WP /Gamma 0.3 >>]",
            "[/CalGray << WP /Gamma 5 >>]",
            "[/CalGray << WP /Gamma /x >>]",
            "[/CalGray << WP /BlackPoint [0 0] >>]",
            "[/CalGray << WP /BlackPoint [0 -1 0] >>]",
            "[/Indexed /DeviceGray 2]",
            "[/Indexed /DeviceGray 3 6 0 R]",
            "[/Indexed /DeviceGray 256 6 0 R]",
            "[/Indexed /DeviceGray 1.0 <00FF>]",
            "[/Indexed /DeviceGray -1 <00FF>]",
            "[/Indexed /DeviceGray 1 <00>]",
            "[/Indexed /DeviceGray 1 5]",
            "[/Indexed /DeviceGray 1 <00FF> 5]",
            "[/Indexed /Pattern 1 <00FF>]",
            "[/Indexed [/Indexed /DeviceGray 1 <00FF>] 1 <00FF>]",
            "[/Indexed /DeviceRGB 1 <0000000000>]",
            "[/Separation /Night /DeviceGray]",
            "[/Separation (Night) /DeviceGray TINT]",
            "[/Separation /Night /DeviceRGB TINT]",
            "[/Separation /Night /Pattern TINT]",
            "[/Separation /Night /DeviceGray 7 0 R]",
            "[/Separation /Night [/Separation /Day /DeviceGray TINT] TINT]",
            "[/Separation /Night /DeviceGray TINT 5]",
            "[/DeviceN /Night /DeviceGray TINT]",
            "[/DeviceN [] /DeviceGray TINT]",
            "[/DeviceN [/Night 5] /DeviceGray 7 0 R]",
            "[/DeviceN [/All] /DeviceGray TINT]",
            "[/DeviceN [/Night] /DeviceGray TINT 5]",
            "[/DeviceN [/Night] /DeviceGray TINT << /Colorants 5 >>]",
            "[/DeviceN [/Night] /DeviceGray TINT << >> 5]",
            // The ink of all printers, which some programs show as black and some as this says.
            "[/Separation /All /DeviceGray << /FunctionType 2 /Domain [0 1] /N 1 >>]",
        ],
    );
    of(
        "q /X cs 1 sc Q",
        &["[/Indexed /DeviceGray 1 <00FF>]"],
        &["[/Indexed /DeviceGray 0 <00FF>]"],
    );
    of(
        "q /X cs 0.0 sc Q",
        &["/DeviceGray"],
        &["[/Indexed /DeviceGray 1 <00FF>]"],
    );
    let measured = |more: &str| format!("[/CalRGB << WP {more} >>]");
    of(
        "q /X cs 0 0 0 sc 1 0.5 0 scn Q",
        &[
            "/DeviceRGB",
            &measured(""),
            &measured(
                "/Gamma [2.2 2.2 2.2] /Matrix [0.4124 0.2126 0.0193 0.3576 0.7152 0.1192 0.1805 0.0722 0.9505]",
            ),
            "[/Lab << WP >>]",
            "[/Lab << WP /Range [-128 127 -128 127] >>]",
        ],
        &[
            &measured("/Gamma 2.2"),
            &measured("/Gamma [2.2 2.2 0]"),
            &measured("/Gamma [2.2 2.2 5]"),
            &measured("/Matrix [1 0 0]"),
            &measured("/Matrix [0 0 0 0 0 0 0 0 0]"),
            &measured("/Matrix [9 0 0 0 9 0 0 0 9]"),
            &measured("/Matrix [0.4324 0.2126 0.0193 0.3576 0.7152 0.1192 0.1605 0.0722 -0.0005]"),
            "[/Lab << >>]",
            "[/Lab << WP /Range [0 1] >>]",
            "[/Lab << WP /Range [1 0 0 1] >>]",
        ],
    );
    of(
        "q /X cs 0 1 sc Q",
        &[
            "[/DeviceN [/Night /Day] /DeviceGray 7 0 R]",
            "[/DeviceN [/Night /None] /DeviceGray 7 0 R << /Subtype /NChannel /Colorants << >> >>]",
        ],
        &[
            "[/DeviceN [/Night /Day] /DeviceGray TINT]",
            "[/DeviceN [/Night /All] /DeviceGray 7 0 R]",
        ],
    );
    // Ten inks are more than one of the programs takes.
    for (count, is_read) in [(9, true), (10, false)] {
        let inks: String = (0..count).map(|nth| format!("/I{nth} ")).collect();
        let takes = "0 1 ".repeat(count);
        let mixes = format!("{{ {}}}", "pop ".repeat(count - 1));
        let about = format!("/FunctionType 4 /Domain [{takes}] /Range [0 1]");
        let space = format!("/ColorSpace << /X [/DeviceN [{inks}] /DeviceGray 6 0 R] >>");
        let uses = format!("q /X cs {}sc Q", "0 ".repeat(count));
        let own = is_whole(&uses, &space, &[stream(&about, mixes.as_bytes())]);
        assert_eq!(own, is_read, "{count} inks");
    }
}

#[test]
fn q30_a_colour_mixed_by_a_function_that_is_not_whole_is_refused() {
    let mixed = |function: &str, data: Option<&[u8]>| {
        let (function, objects) = match data {
            Some(data) => ("6 0 R", vec![stream(function, data)]),
            None => (function, Vec::new()),
        };
        let space = format!("/ColorSpace << /X [/Separation /Night /DeviceGray {function}] >>");
        is_whole("q /X cs 0.5 sc Q", &space, &objects)
    };
    let power = "/FunctionType 2 /Domain [0 1] /N 1";
    let parts = format!("/FunctionType 3 /Domain [0 1] /Functions [{TINT} {TINT}]");
    for (function, is_read) in [
        (power.to_string(), true),
        (format!("{power} /C0 [1] /C1 [0] /Range [0 1]"), true),
        ("/FunctionType 2 /Domain [0.5 1] /N -1".into(), true),
        ("/FunctionType 2 /Domain [-1 1] /N 2".into(), true),
        ("/FunctionType 2 /N 1".into(), false),
        ("/FunctionType 2 /Domain [0 1]".into(), false),
        ("/FunctionType 2 /Domain [0] /N 1".into(), false),
        ("/FunctionType 2 /Domain [1 0] /N 1".into(), false),
        ("/FunctionType 2 /Domain [0 1 0 1] /N 1".into(), false),
        ("/FunctionType 2 /Domain [/a 1] /N 1".into(), false),
        ("/FunctionType 2 /Domain [0 1] /N /x".into(), false),
        ("/FunctionType 2 /Domain [0 1] /N -1".into(), false),
        ("/FunctionType 2 /Domain [-1 1] /N 0.5".into(), false),
        ("/FunctionType 2.0 /Domain [0 1] /N 1".into(), false),
        ("/FunctionType 1 /Domain [0 1] /N 1".into(), false),
        ("/FunctionType 4 /Domain [0 1] /Range [0 1]".into(), false),
        (format!("{power} /C0 [0 0]"), false),
        (format!("{power} /C0 [0 0] /C1 [1 1]"), false),
        (format!("{power} /C1 5"), false),
        (format!("{power} /Range [1 0]"), false),
        (format!("{power} /Range [0 1 0 1]"), false),
        (format!("{parts} /Bounds [0.5] /Encode [0 1 1 0]"), true),
        (format!("{parts} /Bounds [0.5] /Encode [0 0.5 0.5 1]"), true),
        (format!("{parts} /Bounds [1] /Encode [0 1 1 1]"), true),
        (format!("{parts} /Bounds [2] /Encode [0 1 0 1]"), false),
        (
            format!("{parts} /Bounds [0.2 0.5] /Encode [0 1 0 1]"),
            false,
        ),
        (format!("{parts} /Bounds [0.5] /Encode [0 1]"), false),
        (format!("{parts} /Bounds [0.5]"), false),
        (format!("{parts} /Encode [0 1 0 1]"), false),
        // Its two parts give one number and two.
        (
            format!(
                "/FunctionType 3 /Domain [0 1] /Functions [{TINT} << {power} /C0 [0 0] /C1 [1 1] >>] /Bounds [0.5] /Encode [0 1 0 1]"
            ),
            false,
        ),
        (
            "/FunctionType 3 /Domain [0 1] /Functions [] /Bounds [] /Encode []".into(),
            false,
        ),
        (
            "/FunctionType 3 /Domain [0 1] /Functions [5] /Bounds [] /Encode [0 1]".into(),
            false,
        ),
    ] {
        assert_eq!(
            mixed(&format!("<< {function} >>"), None),
            is_read,
            "{function}"
        );
    }
    let table = "/FunctionType 0 /Domain [0 1] /Range [0 1] /BitsPerSample 8";
    for (function, data, is_read) in [
        (format!("{table} /Size [2]"), 2, true),
        (
            format!("{table} /Size [2] /Order 3 /Encode [1 0] /Decode [1 0]"),
            2,
            true,
        ),
        (format!("{table} /Size [2]"), 1, false),
        (format!("{table} /Size [0]"), 2, false),
        (format!("{table} /Size [2.0]"), 2, false),
        (format!("{table} /Size 2"), 2, false),
        (format!("{table} /Size [1 2]"), 2, false),
        (format!("{table} /Size [2] /Order 7"), 2, false),
        (format!("{table} /Size [2] /Encode [0]"), 2, false),
        (format!("{table} /Size [2] /Decode [0 1 0 1]"), 2, false),
        (table.to_string(), 2, false),
        (
            "/FunctionType 0 /Domain [0 1] /Range [0 1] /BitsPerSample 3 /Size [2]".into(),
            2,
            false,
        ),
        (
            "/FunctionType 0 /Domain [0 1] /BitsPerSample 8 /Size [2]".into(),
            2,
            false,
        ),
    ] {
        assert_eq!(
            mixed(&function, Some(&vec![0; data])),
            is_read,
            "{function} {data}"
        );
    }
    let program = "/FunctionType 4 /Domain [0 1] /Range [0 1]";
    for (function, data, is_read) in [
        (program, "{ 1 exch sub }", true),
        (program, "{ dup 0.4 gt { pop 1 } if }", true),
        // At the very bound programs show grey, and the PDF library white.
        (program, "{ dup 0.5 gt { pop 1 } if }", false),
        (program, "{ pop -3 2 exp 8 gt { 1 } { 0 } ifelse }", true),
        (program, "{ pop 2147483647 1 add 0 mul }", false),
        (program, "{ pop -2147483648 -1 idiv 0 mul }", false),
        (program, "{ pop 2147483520.0 cvi 0 mul }", false),
        (program, "{ pop 100000000000000000000.0 0 mul }", false),
        (program, "{ pop 1 0 5 roll }", false),
        (program, "{ pop 0 0 atan }", false),
        (
            program,
            "{ pop 0.1 3 mul 0.3 eq { 1 } { 0 } ifelse }",
            false,
        ),
        (program, "{ foo }", false),
        (program, "{ 0.5 sub 1 exch div }", false),
        (program, "{ 0 }", false),
        (program, "{ pop }", false),
        (program, "pop 0", false),
        ("/FunctionType 4 /Domain [0 1]", "{ }", false),
        ("/FunctionType 2 /Domain [0 1] /N 1", "", false),
    ] {
        assert_eq!(
            mixed(function, Some(data.as_bytes())),
            is_read,
            "{function} {data}"
        );
    }
}

/// Where a colour goes over a bound, one program shows black and another white: some keep a number
/// in four bytes and others in eight, and the PDF library has 256 steps of a colour.
#[test]
fn q30_a_colour_that_programs_could_mix_otherwise_is_refused() {
    let first = |colour: &str| format!("<< /FunctionType 2 /Domain [0 1] {colour} /N 1 >>");
    let (black, white) = (first("/C0 [0] /C1 [0]"), first("/C0 [1] /C1 [1]"));
    let two = |domain: &str, bound: &str| {
        format!(
            "<< /FunctionType 3 /Domain [{domain}] /Functions [{black} {white}] /Bounds [{bound}] /Encode [0 1 0 1] >>"
        )
    };
    let in_ink = |function: &str, uses: &str, objects: &[Vec<u8>]| {
        let space = format!("/ColorSpace << /X [/Separation /Night /DeviceGray {function}] >>");
        is_whole(&format!("q /X cs {uses} Q"), &space, objects)
    };
    for (domain, bound, ink, is_read) in [
        ("0 1", "0.5", "0.2", true),
        ("0 1", "0.5", "0.8", true),
        ("0 1", "0.5", "0.5", false),
        ("0 1", "0.5", "0.499999", false),
        ("0 1", "0.3", "0.3", false),
        ("0 1", "0.301", "0.3005", false),
        ("0 1", "0.3", "0.31", true),
        // A first part that has no room: programs use it for the bound itself, or never.
        ("0 1", "0", "0", false),
        ("0 1", "0", "-1", false),
        ("0 1", "0", "0.5", true),
        ("0 1", "1", "1", false),
        ("0 1", "1", "0.5", false),
    ] {
        // A space begins with all of its ink, here on the white side of the bound or right at it.
        let is_so = in_ink(&two(domain, bound), &format!("{ink} sc"), &[]);
        assert_eq!(is_so, is_read, "{domain} {bound} {ink}");
    }

    // Two colours of which nobody can tell one from the other, and two that a person tells apart.
    let beside = |alternate: &str, colours: [&str; 2]| {
        let [one, other] = colours.map(|own| first(&format!("/C0 [{own}] /C1 [{own}]")));
        let function = format!(
            "<< /FunctionType 3 /Domain [0 1] /Functions [{one} {other}] /Bounds [0.5] /Encode [0 1 0 1] >>"
        );
        let space = format!("/ColorSpace << /X [/Separation /Night {alternate} {function}] >>");
        is_whole("q /X cs 0.5 sc Q", &space, &[])
    };
    let measured = format!("[/Lab << {WHITE} >>]");
    for (alternate, colours, is_read) in [
        ("/DeviceGray", ["0.5", "0.52"], true),
        ("/DeviceGray", ["0.5", "0.54"], false),
        (&measured, ["50 0 0", "52 0 0"], true),
        (&measured, ["50 0 0", "54 0 0"], false),
        (&measured, ["50 0 0", "50 0 4"], false),
    ] {
        assert_eq!(
            beside(alternate, colours),
            is_read,
            "{alternate} {colours:?}"
        );
    }

    let program = |program: &str| {
        let own = "/FunctionType 4 /Domain [0 1] /Range [0 1]";
        stream(own, program.as_bytes())
    };
    let choose = |what: &str| program(&format!("{{ {what} {{ 0 }} {{ 1 }} ifelse }}"));
    for (what, ink, is_read) in [
        ("0.4 gt", "0.5", true),
        ("0.4 gt", "0.4", false),
        ("0.301 gt", "0.3005", false),
        ("0.1 mul 3 mul 0.2 gt", "1", true),
        ("0.1 mul 3 mul 0.3 gt", "1", false),
        ("0.1 add 0.3 eq", "0.2", false),
        ("10000000 exp 0.5 gt", "0.9999999", false),
        ("pop 20000001 20000000 eq", "0", false),
        ("pop 1 1 add 2 eq", "0", true),
        ("pop 360000000 sin 0.001 gt", "0", false),
        ("pop 30 sin 0.4 gt", "0", true),
        ("pop -1 0 atan 180 gt", "0", false),
        ("pop 1 0 atan 80 gt", "0", true),
        ("pop -4.8 cvi -4 eq", "0", false),
        ("pop 4.8 cvi 4 eq", "0", true),
    ] {
        let is_so = in_ink("6 0 R", &format!("{ink} sc"), &[choose(what)]);
        assert_eq!(is_so, is_read, "{what} {ink}");
    }

    // A table of two inks: black with both of them, and white with one or none.
    let table = "/FunctionType 0 /Domain [0 1 0 1] /Range [0 1] /Size [2 2] /BitsPerSample 8";
    let table = stream(table, &[255, 255, 255, 0]);
    let of_two = |uses: &str| {
        let space = "/ColorSpace << /X [/DeviceN [/Day /Night] /DeviceGray 6 0 R] >>";
        let uses = format!("/X cs {uses} sc");
        let more = Extra {
            resources: space,
            objects: vec![table.clone()],
            ..Extra::default()
        };
        let reading = page(&uses, more).map(|reading| {
            assert_eq!(reading.text(), "Do not\tpay 500 EUR", "{uses}");
            reading
                .parts()
                .any(|part| part.marks.contains(&Mark::White))
        });
        reading.ok()
    };
    for (inks, is_white) in [
        ("0 0", true),
        ("1 0", true),
        ("0 1", true),
        ("0.1 0.3", true),
        ("1 1", false),
        ("0.9 0.9", false),
        ("0.7 0.7", false),
    ] {
        assert_eq!(of_two(inks), Some(is_white), "{inks}");
    }
    // Colours of a list, of which one is in doubt.
    let listed = |colours: &str, uses: &str| {
        let space = format!(
            "/ColorSpace << /X [/Indexed [/Separation /Night /DeviceGray 6 0 R] 1 <{colours}>] >>"
        );
        is_whole(&format!("q /X cs {uses} Q"), &space, &[choose("0.4 gt")])
    };
    assert!(listed("00FF", "1 sc"));
    assert!(!listed("0066", "1 sc"));
}

/// The parts of a colour profile, with their names.
fn profile(about: [&[u8; 4]; 3], parts: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let [kind, space, colours] = about;
    let mut head = vec![0; 128];
    head[8..12].copy_from_slice(&[2, 0x10, 0, 0]);
    head[12..16].copy_from_slice(kind);
    head[16..20].copy_from_slice(space);
    head[20..24].copy_from_slice(colours);
    head[36..40].copy_from_slice(b"acsp");
    let four = |number: usize| u32::try_from(number).expect("small").to_be_bytes();
    let mut list = four(parts.len()).to_vec();
    let mut data = Vec::new();
    let begins = 132 + 12 * parts.len();
    for (name, part) in parts {
        list.extend(*name);
        list.extend(four(begins + data.len()));
        list.extend(four(part.len()));
        data.extend(part);
        data.resize(data.len().next_multiple_of(4), 0);
    }
    head.extend(list);
    head.extend(data);
    head
}

/// A curve through these values, from 0 to 65535.
fn curve(values: &[u16]) -> Vec<u8> {
    let mut data = b"curv\0\0\0\0".to_vec();
    data.extend(u32::try_from(values.len()).expect("few").to_be_bytes());
    data.extend(values.iter().flat_map(|value| value.to_be_bytes()));
    data
}

/// A light, as it is measured.
fn light(parts: [f64; 3]) -> Vec<u8> {
    let parts = parts.map(|part| ((part * 65536.0) as i32).to_be_bytes());
    [&b"XYZ \0\0\0\0"[..], &parts.concat()].concat()
}

/// A table that gives how light each corner is, of as many inks or lights as it takes.
fn table(ins: u8, light: impl Fn(u32) -> u8) -> Vec<u8> {
    let mut data = b"mft1\0\0\0\0".to_vec();
    data.extend([ins, 3, 2, 0]);
    data.extend([0; 36]);
    let even: Vec<u8> = (0..=255).collect();
    data.extend(even.repeat(usize::from(ins)));
    for corner in 0..1 << ins {
        data.extend([light(corner), 128, 128]);
    }
    data.extend(even.repeat(3));
    data
}

/// The same table as newer programs write it, with two bytes for each value.
fn finer(table: &[u8]) -> Vec<u8> {
    let (head, values) = table.split_at(48);
    let wide = values.iter().flat_map(|value| [*value, *value]);
    let mut data = b"mft2".to_vec();
    data.extend(&head[4..]);
    data.extend([1, 0, 1, 0]);
    data.extend(wide);
    data
}

/// A curve of 256 places that goes straight from each of these points to the next.
fn through(points: &[(f64, f64)]) -> Vec<u8> {
    let value = |place: f64| {
        let two = points.windows(2).find(|two| place <= two[1].0);
        let [(from, low), (to, high)] = *two.expect("a place") else {
            unreachable!("two points");
        };
        low + (place - from) / (to - from) * (high - low)
    };
    let places = (0..256).map(|nth| f64::from(nth) / 255.0);
    places
        .map(|place| (value(place) * 255.0).round() as u8)
        .collect()
}

/// As light as paper with these inks is about: the first is blue, then red, yellow and black.
fn printed(inks: u32) -> u8 {
    [240, 0, 220, 0, 125, 0, 120, 0, 150, 0, 130, 0, 60, 0, 40, 0][inks as usize]
}

/// As light as a screen with these lights is about: the first is red, then green and blue.
fn lit(lights: u32) -> u8 {
    [0, 80, 220, 230, 135, 150, 245, 255][lights as usize]
}

#[test]
fn q30_a_colour_profile_that_programs_take_otherwise_is_refused() {
    let uses = |profile: Vec<u8>, about: &str, numbers: &str| {
        let space = "/ColorSpace << /X [/ICCBased 6 0 R] >>";
        is_whole(
            &format!("q /X cs {numbers} sc Q"),
            space,
            &[stream(about, &profile)],
        )
    };
    let raised = || curve(&[0x0233]);
    let grey = |own: Vec<u8>| profile([b"mntr", b"GRAY", b"XYZ "], &[(b"kTRC", own)]);
    let one = |own: Vec<u8>| uses(own, "/N 1", "0.5");
    assert!(one(grey(raised())), "a usual grey");
    assert!(one(grey(curve(&[]))), "grey as it is");
    assert!(one(grey(curve(&[0, 20000, 65535]))), "grey along a curve");
    for kind in [b"prtr", b"scnr", b"spac"] {
        let own = profile([kind, b"GRAY", b"Lab "], &[(b"kTRC", raised())]);
        assert!(one(own), "{kind:?}");
    }
    for (about, own) in [
        ("no curve", profile([b"mntr", b"GRAY", b"XYZ "], &[])),
        ("a curve the other way", grey(curve(&[65535, 0]))),
        ("a curve that is always light", grey(curve(&[65535, 65535]))),
        (
            "a curve that is light at once",
            grey(curve(&[0, 65535, 65535, 65535])),
        ),
        (
            "a curve that goes back",
            grey(curve(&[0, 40000, 20000, 65535])),
        ),
        ("a curve that is light from the start", grey(curve(&[1]))),
        (
            "a curve that is dark to the end",
            grey(curve(&[&[0; 300][..], &[65535]].concat())),
        ),
        (
            "a curve that is none",
            grey(b"fish\0\0\0\0\0\0\0\0".to_vec()),
        ),
        (
            "a curve that is cut",
            grey(curve(&[0, 65535])[..13].to_vec()),
        ),
        (
            "a profile of light",
            profile([b"mntr", b"RGB ", b"XYZ "], &[(b"kTRC", raised())]),
        ),
        (
            "a link",
            profile([b"link", b"GRAY", b"XYZ "], &[(b"kTRC", raised())]),
        ),
        ("no profile", b"fish".to_vec()),
        ("nothing", Vec::new()),
    ] {
        assert!(!one(own), "{about}");
    }
    let mut unsigned = grey(raised());
    unsigned[36] = b'z';
    assert!(!one(unsigned));
    for (about, is_read) in [
        ("/N 1 /Range [0 1] /Alternate /DeviceGray", true),
        ("/N 1 /Alternate /DeviceRGB", false),
        ("/N 1 /Alternate [/Separation /Night /DeviceGray 5]", false),
        ("/N 1 /Range [0 255]", false),
        ("/N 1.0", false),
        ("/N 2", false),
        ("", false),
    ] {
        assert_eq!(uses(grey(raised()), about, "0.5"), is_read, "{about}");
    }

    let (red, green, blue) = (
        [0.4361, 0.2225, 0.0139],
        [0.3851, 0.7169, 0.0971],
        [0.1431, 0.0606, 0.7141],
    );
    let lights = |kind: &[u8; 4], [one, two, three]: [[f64; 3]; 3], own: Vec<u8>| {
        profile(
            [kind, b"RGB ", b"XYZ "],
            &[
                (b"rXYZ", light(one)),
                (b"gXYZ", light(two)),
                (b"bXYZ", light(three)),
                (b"rTRC", own.clone()),
                (b"gTRC", own.clone()),
                (b"bTRC", own),
            ],
        )
    };
    let three = |own: Vec<u8>| uses(own, "/N 3", "0 0.5 1");
    let usual = [red, green, blue];
    assert!(three(lights(b"mntr", usual, raised())), "the usual lights");
    // As newer profiles write a curve: a power, and a line before it.
    let newer = |kind: u8, parts: &[f64]| {
        let parts = parts
            .iter()
            .map(|part| ((part * 65536.0) as i32).to_be_bytes());
        let parts: Vec<u8> = parts.flatten().collect();
        [&b"para\0\0\0\0"[..], &[0, kind, 0, 0], &parts].concat()
    };
    let screen = [2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045];
    for (kind, parts, is_read) in [
        (0, &[2.2][..], true),
        (3, &screen, true),
        (4, &[&screen[..], &[0.0, 0.0]].concat(), true),
        (3, &screen[..4], false),
        (0, &[0.01], false),
        (9, &screen, false),
    ] {
        assert_eq!(
            three(lights(b"mntr", usual, newer(kind, parts))),
            is_read,
            "{kind} {parts:?}"
        );
    }
    let half = usual.map(|light| light.map(|part| part / 2.0));
    for (about, own) in [
        ("a printer's", lights(b"prtr", usual, raised())),
        ("lights that make a grey", lights(b"mntr", half, raised())),
        (
            "lights that change places",
            lights(b"mntr", [green, red, blue], raised()),
        ),
        (
            "a curve the other way",
            lights(b"mntr", usual, curve(&[65535, 0])),
        ),
        (
            "no lights",
            profile([b"mntr", b"RGB ", b"XYZ "], &[(b"rTRC", raised())]),
        ),
    ] {
        assert!(!three(own), "{about}");
    }

    // Any ink is dark, or any light is not; black is the last of the inks.
    let printer =
        |name: &[u8; 4], own: Vec<u8>| profile([b"prtr", b"CMYK", b"Lab "], &[(name, own)]);
    let four = |own: Vec<u8>| uses(own, "/N 4", "0 0 0 1");
    assert!(four(printer(b"A2B0", table(4, printed))));
    assert!(four(printer(b"A2B1", table(4, printed))));
    assert!(four(printer(b"A2B2", finer(&table(4, printed)))));
    let mut cut = table(4, printed);
    cut.truncate(1100);
    let mut backwards = table(4, printed);
    backwards[48 + 3 * 256..48 + 4 * 256].reverse();
    // A ground of hardly any ink that some programs show black, and others light.
    let mut at_once = table(4, printed);
    at_once[48 + 3 * 256 + 10..48 + 4 * 256].fill(255);
    let mut at_last = table(4, printed);
    let light = at_last.len() - 3 * 256;
    at_last[light..light + 250].fill(0);
    let mut back = table(4, printed);
    back[light + 100] = 90;
    // Right with none, half and all of each ink, and as dark with a fifth of it as with half.
    let mut early = table(4, printed);
    let bent = [(0.0, 0.0), (0.2, 0.495), (0.5, 0.5), (1.0, 1.0)];
    early[48 + 3 * 256..48 + 4 * 256].copy_from_slice(&through(&bent));
    // As dark with hardly any of it as with a fifth.
    let mut hardly = table(4, printed);
    let bent = [(0.0, 0.0), (0.02, 0.4), (0.2, 0.41), (0.5, 0.5), (1.0, 1.0)];
    hardly[48 + 3 * 256..48 + 4 * 256].copy_from_slice(&through(&bent));
    for (about, own) in [
        ("no table", profile([b"prtr", b"CMYK", b"Lab "], &[])),
        (
            "a table the other way",
            printer(b"A2B0", table(4, |inks| 240 - printed(inks))),
        ),
        (
            "a table in which black is white",
            printer(b"A2B0", table(4, |inks| printed(inks & 0b1110))),
        ),
        (
            "a finer table the other way",
            printer(b"A2B0", finer(&table(4, |inks| 240 - printed(inks)))),
        ),
        ("a finer table that is cut", {
            let own = finer(&table(4, printed));
            printer(b"A2B0", own[..own.len() - 2].to_vec())
        }),
        ("a table of no kind", {
            let own = table(4, printed);
            printer(b"A2B0", [b"mft3", &own[4..]].concat())
        }),
        (
            "a table of three",
            printer(b"A2B0", table(3, |inks| printed(2 * inks))),
        ),
        ("a table that is cut", printer(b"A2B0", cut)),
        (
            "a black that is counted backwards",
            printer(b"A2B0", backwards),
        ),
        ("two tables that differ", {
            let two = [
                (b"A2B0", table(4, printed)),
                (b"A2B1", table(4, |inks| 240 - printed(inks))),
            ];
            profile([b"prtr", b"CMYK", b"Lab "], &two)
        }),
        (
            "a table in which any ink is black",
            printer(b"A2B0", table(4, |inks| if inks == 0 { 240 } else { 0 })),
        ),
        ("a black that is there at once", printer(b"A2B0", at_once)),
        ("a black that is there early", printer(b"A2B0", early)),
        (
            "a black that hardly any ink makes",
            printer(b"A2B0", hardly),
        ),
        ("a table that goes back once", printer(b"A2B0", back)),
        (
            "a light that is there at the end",
            printer(b"A2B0", at_last),
        ),
        ("a table of a newer kind too", {
            profile(
                [b"prtr", b"CMYK", b"Lab "],
                &[(b"A2B0", table(4, printed)), (b"D2B0", vec![0; 8])],
            )
        }),
        (
            "another measure",
            profile([b"prtr", b"CMYK", b"XYZ "], &[(b"A2B0", table(4, printed))]),
        ),
    ] {
        assert!(!four(own), "{about}");
    }
    let by_light = |own: Vec<u8>| three(profile([b"mntr", b"RGB ", b"Lab "], &[(b"A2B0", own)]));
    assert!(by_light(table(3, lit)));
    assert!(by_light(finer(&table(3, lit))));
    assert!(!by_light(table(3, |lights| 255 - lit(lights))));
    // Curves before the table: a light that is there at once, and one that comes at the end.
    let curved = |first: std::ops::Range<usize>, value: u8| {
        let mut own = table(3, lit);
        own[48 + first.start..48 + first.end].fill(value);
        by_light(own)
    };
    assert!(curved(0..10, 0));
    assert!(!curved(100..256, 255));
    assert!(!curved(0..200, 0));
    // As dark a table as may be, by itself and with lights that come late.
    let dim = |lights: u32| [0, 8, 90, 110, 45, 60, 165, 255][lights as usize];
    let bent = |bent: &[(f64, f64)]| {
        let mut own = table(3, dim);
        own[48..48 + 3 * 256].copy_from_slice(&through(bent).repeat(3));
        by_light(own)
    };
    assert!(bent(&[(0.0, 0.0), (1.0, 1.0)]));
    assert!(!bent(&[(0.0, 0.0), (0.5, 0.5), (0.8, 0.505), (1.0, 1.0)]));
    // Nearly as light with a hundredth of all light as with a tenth.
    assert!(!bent(&[(0.0, 0.0), (0.01, 0.58), (0.1, 0.6), (1.0, 1.0)]));
}

/// Programs show plain grey, light and ink as a page says that they are, and the PDF library does
/// not know of it: black letters would be white, and nothing would say so.
#[test]
fn q30_a_page_that_calls_black_another_colour_is_refused() {
    let light = "<< /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [1] /N 1 >>";
    for (default, is_read) in [
        ("/DefaultGray /DeviceGray".to_string(), true),
        (
            format!("/DefaultGray [/CalGray << {WHITE} /Gamma 2.2 >>]"),
            true,
        ),
        (format!("/DefaultRGB [/CalRGB << {WHITE} >>]"), true),
        ("/DefaultCMYK /DeviceCMYK".into(), true),
        ("/DefaultGray null".into(), true),
        (
            format!("/DefaultGray [/Separation /Night /DeviceGray {light}]"),
            false,
        ),
        (
            format!("/DefaultGray [/Separation /Night /DeviceGray {TINT}]"),
            false,
        ),
        (
            format!("/DefaultGray [/CalGray << {WHITE} /Gamma 0.001 >>]"),
            false,
        ),
        ("/DefaultGray /DeviceRGB".into(), false),
        ("/DefaultGray /Pattern".into(), false),
        ("/DefaultGray /Foo".into(), false),
        (
            format!("/DefaultRGB [/CalRGB << {WHITE} /Matrix [99 0 0 0 99 0 0 0 99] >>]"),
            false,
        ),
        (format!("/DefaultRGB [/Lab << {WHITE} >>]"), false),
        ("/DefaultRGB /DeviceGray".into(), false),
        ("/DefaultCMYK /DeviceRGB".into(), false),
    ] {
        let resources = format!("/ColorSpace << {default} >>");
        assert_eq!(is_whole("", &resources, &[]), is_read, "{default}");
    }
}

#[test]
fn q30_a_state_that_is_not_whole_is_refused() {
    let light = stream("/FunctionType 2 /Domain [0 1] /N 1", b"");
    named(
        "ExtGState",
        "q /X gs Q",
        &[light],
        &[
            "<< >>",
            "<< /Type /ExtGState /LW 0 /LC 2 /LJ 1 /ML 1 /D [[3 1] 0] /RI /Perceptual /FL 1 /SM 0.1 >>",
            "<< /OP true /op false /OPM 1 /SA true /AIS false /TK true /CA 1 /ca 1 /SMask /None >>",
            "<< /BM /Normal >>",
            "<< /BM [/Normal /Foo] >>",
            "<< /D [[] 0] >>",
            "<< /Fish 5 >>",
            "<< /TR /Identity /TR2 /Default >>",
            "<< /HT /Default /BG 5 >>",
        ],
        &[
            "5",
            "null",
            "[]",
            "6 0 R",
            "<< /LW -1 >>",
            "<< /LW /a >>",
            "<< /LW null >>",
            "<< /TR << /FunctionType 2 /Domain [0 1] /C0 [0 0] /C1 [1 1] /N 1 >> >>",
            "<< /LC 3 >>",
            "<< /LC 1.0 >>",
            "<< /LJ -1 >>",
            "<< /LJ 3 >>",
            "<< /ML 0 >>",
            "<< /ML 0.5 >>",
            "<< /D [3] >>",
            "<< /D [[0] 0] >>",
            "<< /D [[-1] 0] >>",
            "<< /D [3 0] >>",
            "<< /D [[3] /a] >>",
            "<< /D [[3] 0 0] >>",
            "<< /RI 5 >>",
            "<< /OP 5 >>",
            "<< /op 5 >>",
            "<< /OPM /a >>",
            "<< /SA 5 >>",
            "<< /AIS 5 >>",
            "<< /TK 5 >>",
            "<< /CA /a >>",
            "<< /ca /a >>",
            "<< /BM 5 >>",
            "<< /BM [] >>",
            "<< /BM (Normal) >>",
            "<< /TR /Foo >>",
            "<< /TR2 5 >>",
            "<< /TR [/Identity /Identity] >>",
            "<< /SMask /Foo >>",
            "<< /SMask 5 >>",
            "<< /SMask null >>",
            "<< /SMask << >> >>",
            "<< /Font [3 0 R 12] >>",
        ],
    );
}

#[test]
fn q30_a_mask_that_is_not_whole_is_refused() {
    let form = |group: &str| {
        let about = format!("/Type /XObject /Subtype /Form /BBox [0 0 600 800] {group}");
        stream(&about, b"1 g 0 0 600 800 re f")
    };
    let group = "/Group << /S /Transparency /CS /DeviceGray >>";
    for (group, mask, is_read) in [
        (group, "/S /Luminosity", true),
        (group, "/S /Luminosity /BC [0] /TR /Identity", true),
        ("/Group << /S /Transparency >>", "/S /Alpha", true),
        (group, "", false),
        (group, "/S /Foo", false),
        (group, "/S /Luminosity /BC [0 0]", false),
        (group, "/S /Luminosity /BC [/a]", false),
        (group, "/S /Luminosity /TR /Foo", false),
        (group, "/S /Luminosity /TR 5", false),
        ("", "/S /Luminosity", false),
        ("", "/S /Alpha", false),
        ("/Group 5", "/S /Luminosity", false),
        ("/Group << >>", "/S /Luminosity", false),
        (
            "/Group << /S /Foo /CS /DeviceGray >>",
            "/S /Luminosity",
            false,
        ),
        ("/Group << /S /Transparency >>", "/S /Luminosity", false),
        ("/Group << /S /Transparency /CS /Foo >>", "/S /Alpha", false),
        (
            "/Group << /S /Transparency /CS /Pattern >>",
            "/S /Alpha",
            false,
        ),
        (
            "/Group << /S /Transparency /CS /DeviceGray /I 5 >>",
            "/S /Alpha",
            false,
        ),
    ] {
        let state = format!("/ExtGState << /X << /SMask << {mask} /G 6 0 R >> >> >>");
        assert_eq!(
            is_whole("q /X gs Q", &state, &[form(group)]),
            is_read,
            "{group} {mask}"
        );
    }

    // Programs want more of the form of a mask than of one that is drawn.
    for (about, is_read) in [
        ("/BBox [0 0 600 800]", true),
        (
            "/BBox [600 800 0 0] /Matrix [1 0 0 1 0 0] /FormType 1",
            true,
        ),
        ("", false),
        ("/BBox null", false),
        ("/BBox [0 0 600]", false),
        ("/BBox [0 0 600 800 0]", false),
        ("/BBox [0 0 600 /a]", false),
        ("/BBox [0 0 0 0]", false),
        ("/BBox [0 0 600 0]", false),
        ("/BBox [5 0 5 800]", false),
        ("/BBox [0 0 600 800] /Matrix [1 0 0 1 0]", false),
        ("/BBox [0 0 600 800] /Matrix 5", false),
        ("/BBox [0 0 600 800] /FormType 2", false),
        ("/BBox [0 0 600 800] /FormType 1.0", false),
    ] {
        let about = format!("/Type /XObject /Subtype /Form {about} {group}");
        let drawn = stream(&about, b"1 g 0 0 600 800 re f");
        let state = "/ExtGState << /X << /SMask << /S /Luminosity /G 6 0 R >> >> >>";
        assert_eq!(is_whole("q /X gs Q", state, &[drawn]), is_read, "{about}");
    }

    // A function through which its light goes, and where it may not jump.
    for (program, is_read) in [
        ("{ 1 exch sub }", true),
        ("{ dup mul }", true),
        ("{ dup 0.5 gt { pop 0.5 } if }", true),
        ("{ 0.5 gt { 1 } { 0 } ifelse }", false),
        ("{ 0.9999 lt { 1 } { 0 } ifelse }", false),
        ("{ 20 mul truncate 20 div }", true),
        ("{ 2 mul truncate 2 div }", false),
    ] {
        let state = "/ExtGState << /X << /SMask << /S /Luminosity /G 6 0 R /TR 7 0 R >> >> >>";
        let program = stream(
            "/FunctionType 4 /Domain [0 1] /Range [0 1]",
            program.as_bytes(),
        );
        let is_so = is_whole("q /X gs Q", state, &[form(group), program.clone()]);
        assert_eq!(is_so, is_read, "{}", String::from_utf8_lossy(&program));
    }
}

#[test]
fn q30_a_pattern_or_a_shading_that_is_not_whole_is_refused() {
    let across = "/ShadingType 2 /ColorSpace /DeviceGray /Coords [200 0 210 0]";
    let around = "/ShadingType 3 /ColorSpace /DeviceGray /Coords [200 9 0 200 9 5]";
    let anywhere = "/ShadingType 1 /ColorSpace /DeviceGray";
    let plain = format!("{across} /Function {TINT}");
    let two = stream("/FunctionType 4 /Domain [0 1 0 1] /Range [0 1]", b"{ pop }");
    let right = [
        plain.clone(),
        format!(
            "{plain} /Extend [true false] /Background [1] /BBox [0 0 9 9] /AntiAlias true /Domain [0 1]"
        ),
        format!("{across} /Function [{TINT}]"),
        format!(
            "/ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 9 9] /Function [{TINT} {TINT} {TINT}]"
        ),
        format!("{around} /Function {TINT}"),
        format!("{anywhere} /Function 6 0 R /Matrix [1 0 0 1 0 0]"),
    ];
    let wrong = [
        across.to_string(),
        "/ShadingType 2".into(),
        format!("/ShadingType 2 /Coords [200 0 210 0] /Function {TINT}"),
        format!("/ShadingType 2 /ColorSpace /Foo /Coords [200 0 210 0] /Function {TINT}"),
        format!("/ShadingType 2 /ColorSpace /Pattern /Coords [200 0 210 0] /Function {TINT}"),
        format!("/ShadingType 2 /ColorSpace /DeviceRGB /Coords [200 0 210 0] /Function {TINT}"),
        format!("/ShadingType 2 /ColorSpace /DeviceGray /Function {TINT}"),
        format!("/ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 1] /Function {TINT}"),
        format!("/ShadingType 9 /ColorSpace /DeviceGray /Coords [200 0 210 0] /Function {TINT}"),
        format!("/ShadingType 4 /ColorSpace /DeviceGray /Coords [200 0 210 0] /Function {TINT}"),
        format!("{across} /Function 5"),
        format!("{across} /Function 6 0 R"),
        format!("{across} /Function [{TINT} {TINT}]"),
        format!("{plain} /Extend 5"),
        format!("{plain} /Extend [true]"),
        format!("{plain} /Background [1 1]"),
        format!("{plain} /BBox [0 0 9]"),
        format!("{plain} /AntiAlias 5"),
        format!("{plain} /Domain [1 0]"),
        format!("{plain} /Domain [0 1 0 1]"),
        format!(
            "/ShadingType 3 /ColorSpace /DeviceGray /Coords [200 9 -1 200 9 5] /Function {TINT}"
        ),
        format!("{anywhere} /Function {TINT}"),
        format!("{anywhere} /Function 6 0 R /Matrix [1 0 0 1]"),
    ];
    let shading = |own: &str| {
        let resources = format!("/Shading << /X << {own} >> >>");
        is_whole(
            "q 200 5 10 10 re W n /X sh Q",
            &resources,
            std::slice::from_ref(&two),
        )
    };
    let pattern = |own: &str| {
        let resources = format!("/Pattern << /X << /PatternType 2 {own} >> >>");
        let uses = "q /Pattern cs /X scn 200 5 10 10 re f Q";
        is_whole(uses, &resources, std::slice::from_ref(&two))
    };
    for own in &right {
        assert!(
            shading(own) && pattern(&format!("/Shading << {own} >>")),
            "read: {own}"
        );
    }
    for own in &wrong {
        assert!(
            !shading(own) && !pattern(&format!("/Shading << {own} >>")),
            "refused: {own}"
        );
    }
    let whole = format!("/Shading << {plain} >>");
    assert!(pattern(&format!(
        "{whole} /Matrix [1 0 0 1 0 0] /ExtGState << /LW 1 >>"
    )));
    assert!(!pattern(&format!("{whole} /Matrix [1 0]")));
    assert!(!pattern(&format!("{whole} /ExtGState << /LW -1 >>")));
    assert!(!pattern(""));

    // A shading whose places are in its data.
    let meshed = |about: &str| {
        let own = stream(&format!("/ColorSpace /DeviceGray {about}"), &[0; 12]);
        is_whole(
            "q 200 5 10 10 re W n /X sh Q",
            "/Shading << /X 6 0 R >>",
            &[own],
        )
    };
    let bits = "/BitsPerCoordinate 8 /BitsPerComponent 8";
    let decode = "/Decode [200 210 0 9 0 1]";
    assert!(meshed(&format!(
        "/ShadingType 4 {bits} /BitsPerFlag 8 {decode}"
    )));
    assert!(meshed(&format!(
        "/ShadingType 5 {bits} /VerticesPerRow 2 {decode}"
    )));
    for wrong in [
        format!("/ShadingType 4 {bits} {decode}"),
        format!("/ShadingType 4 {bits} /BitsPerFlag 3 {decode}"),
        format!("/ShadingType 4 {bits} /BitsPerFlag 8"),
        format!("/ShadingType 4 {bits} /BitsPerFlag 8 /Decode [200 210 0 9]"),
        format!("/ShadingType 4 /BitsPerCoordinate 9 /BitsPerComponent 8 /BitsPerFlag 8 {decode}"),
        format!("/ShadingType 4 /BitsPerCoordinate 8 /BitsPerComponent 32 /BitsPerFlag 8 {decode}"),
        format!("/ShadingType 5 {bits} /VerticesPerRow 1 {decode}"),
        format!("/ShadingType 2 {bits} /BitsPerFlag 8 {decode}"),
    ] {
        assert!(!meshed(&wrong), "refused: {wrong}");
    }

    // A drawing that is drawn over and over, in its own colours or in one that is given.
    let tiled = |about: &str, uses: &str| {
        let resources = "/Pattern << /X 6 0 R >> /ColorSpace << /P [/Pattern /DeviceRGB] >>";
        is_whole(
            &format!("q {uses} 200 5 10 10 re f Q"),
            resources,
            &[stream(about, b"0 0 2 2 re f")],
        )
    };
    let steps = "/PatternType 1 /TilingType 1 /BBox [0 0 5 5] /XStep 5 /YStep 5 /Resources << >>";
    let (own, given) = (
        format!("{steps} /PaintType 1"),
        format!("{steps} /PaintType 2"),
    );
    assert!(tiled(&own, "/Pattern cs /X scn"));
    assert!(tiled(&own, "/P cs /X scn"));
    let nameless = own.replace("/Resources << >>", "");
    assert!(tiled(&nameless, "/Pattern cs /X scn"));
    assert!(tiled(&given, "/P cs 1 0 0 /X scn"));
    for step in ["/XStep .004", "/XStep -.004"] {
        let small = own.replace("/XStep 5", step);
        assert!(tiled(&small, "/Pattern cs /X scn"), "read: {step}");
    }
    // Given in a tint that programs may mix otherwise, right where it changes at once.
    let part =
        |grey: u8| format!("<< /FunctionType 2 /Domain [0 1] /C0 [{grey}] /C1 [{grey}] /N 1 >>");
    let night = format!(
        "[/Separation /Night /DeviceGray << /FunctionType 3 /Domain [0 1] /Functions [{} {}] /Bounds [0.5] /Encode [0 1 0 1] >>]",
        part(0),
        part(1)
    );
    for (ink, is_read) in [("0.2", true), ("0.5", false)] {
        let is_so = is_whole(
            &format!("q /P cs {ink} /X scn 200 5 10 10 re f Q"),
            &format!("/Pattern << /X 6 0 R >> /ColorSpace << /P [/Pattern {night}] >>"),
            &[stream(&given, b"0 0 2 2 re f")],
        );
        assert_eq!(is_so, is_read, "{ink}");
    }
    for (about, uses) in [
        (&given, "/Pattern cs /X scn"),
        (&given, "/P cs /X scn"),
        (&given, "/P cs 1 /X scn"),
        (&own, "/Pattern cs 1 /X scn"),
        (&own, "/X scn"),
        (&own, "/DeviceRGB cs /X scn"),
        (&own, "/Pattern cs /Y scn"),
        (&steps.to_string(), "/Pattern cs /X scn"),
        (
            &own.replace("/PatternType 1", "/PatternType 3"),
            "/Pattern cs /X scn",
        ),
        (&own.replace("/PatternType 1", ""), "/Pattern cs /X scn"),
        (
            &own.replace("/TilingType 1", "/TilingType 4"),
            "/Pattern cs /X scn",
        ),
        (&own.replace("/XStep 5", "/XStep 0"), "/Pattern cs /X scn"),
        (&own.replace("/YStep 5", ""), "/Pattern cs /X scn"),
        // The PDF library takes such a step for none, and draws nothing.
        (
            &own.replace("/XStep 5", "/XStep .00390625"),
            "/Pattern cs /X scn",
        ),
        (
            &own.replace("/YStep 5", "/YStep -.0039"),
            "/Pattern cs /X scn",
        ),
        // Nor has it room for the last digits of these.
        (
            &own.replace("/YStep 5", "/YStep -.0039062501"),
            "/Pattern cs /X scn",
        ),
        (
            &own.replace("/BBox [0 0 5 5]", "/BBox [100000 0 100000.003 5]"),
            "/Pattern cs /X scn",
        ),
        (
            &own.replace("/BBox [0 0 5 5]", "/BBox [0 100000 5 100000.003]"),
            "/Pattern cs /X scn",
        ),
        (
            &own.replace("/BBox [0 0 5 5]", "/BBox [0 0 5 0]"),
            "/Pattern cs /X scn",
        ),
        (
            &own.replace("/BBox [0 0 5 5]", "/BBox [5 0 5 5]"),
            "/Pattern cs /X scn",
        ),
        (&own.replace("/BBox [0 0 5 5]", ""), "/Pattern cs /X scn"),
        (
            &own.replace("/Resources << >>", "/Resources 5"),
            "/Pattern cs /X scn",
        ),
        (&format!("{own} /Matrix [1]"), "/Pattern cs /X scn"),
    ] {
        assert!(!tiled(about, uses), "refused: {uses} {about}");
    }
}

#[test]
fn q30_a_picture_between_instructions_that_is_not_whole_is_refused() {
    let own = |about: &str| {
        let between = format!("q 20 0 0 20 200 5 cm BI /W 1 /H 1 {about} ID a EI Q");
        is_whole(&between, "/ColorSpace << /X /DeviceGray >>", &[])
    };
    for right in [
        "/BPC 8 /CS /G",
        "/BPC 8 /CS /DeviceGray /D [1 0] /I true",
        "/BPC 1 /CS /X",
        "/IM true",
        "/IM true /D [1 0] /BPC 1",
        "/BPC 8 /CS [/I /G 1 <00FF>]",
        "/IM false /BPC 8 /CS /G",
        "/BitsPerComponent 8 /ColorSpace /DeviceGray /Interpolate false",
    ] {
        assert!(own(right), "read: {right}");
    }
    for wrong in [
        "/BPC 8 /CS /Foo",
        "/BPC 8",
        "/CS /G",
        "/BPC 3 /CS /G",
        "/BPC 8 /CS /G /D [1]",
        "/BPC 8 /CS /G /D [/a 1]",
        "/BPC 8 /CS /G /I 5",
        "/BPC 8 /CS /G /IM 5",
        "/BPC 8 /CS /Pattern",
        "/BPC 8 /CS [/I /G 1 <00>]",
        "/BPC 8 /CS [/I /Foo 1 <00FF>]",
        "/BPC 8 /CS 5",
        "/IM true /D [1 0 1]",
    ] {
        assert!(!own(wrong), "refused: {wrong}");
    }
}

/// What a page says of itself, and a form of itself.
#[test]
fn q30_a_page_or_a_form_that_is_not_whole_is_refused() {
    for (about, is_read) in [
        ("/Rotate 0 /CropBox [0 0 612 792]", true),
        (
            "/Rotate 360 /Group << /S /Transparency /CS /DeviceRGB /I true /K false >>",
            true,
        ),
        ("/Rotate null", true),
        ("/Rotate 45", false),
        ("/Rotate /x", false),
        ("/CropBox 5", false),
        ("/CropBox [0 0 612]", false),
        ("/Group 5", false),
        ("/Group << /S /Transparency /CS /Foo >>", false),
        ("/Group << /S /Transparency /CS 5 >>", false),
    ] {
        let more = Extra {
            page: about,
            ..Extra::default()
        };
        assert_eq!(page("", more).is_ok(), is_read, "{about}");
    }
    for kind in [
        "ColorSpace",
        "ExtGState",
        "XObject",
        "Pattern",
        "Shading",
        "Properties",
    ] {
        assert!(is_whole("", &format!("/{kind} << >>"), &[]), "{kind}");
        assert!(!is_whole("", &format!("/{kind} 5"), &[]), "{kind}");
    }
    for (about, is_read) in [
        ("", true),
        ("/Resources << >>", true),
        ("/Group << /S /Transparency >>", true),
        ("/Resources 5", false),
        ("/Resources null", true),
        ("/Group 5", false),
        ("/Group << /S /Transparency /CS /Pattern >>", false),
    ] {
        let about = format!("/Type /XObject /Subtype /Form /BBox [0 0 9 9] {about}");
        let own = is_whole(
            "/X Do",
            "/XObject << /X 6 0 R >>",
            &[stream(&about, b"0 0 2 2 re f")],
        );
        assert_eq!(own, is_read, "{about}");
    }
    // Programs go on with a path that stands around a form, and the library loses it.
    for (drawn, is_read) in [
        ("1 0 0 rg 0 0 m 5 5 l 5 0 l f /X Do", true),
        ("0 0 m 5 5 l 5 0 l n /X Do", true),
        ("0 0 m 5 5 l 5 0 l /X Do f", false),
        ("0 0 5 5 re /X Do f", false),
        ("5 5 l /X Do", true),
    ] {
        let form = stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 9 9]",
            b"0 0 2 2 re f",
        );
        let own = is_whole(drawn, "/XObject << /X 6 0 R >>", &[form]);
        assert_eq!(own, is_read, "{drawn}");
    }
    for (about, is_read) in [("<< /MCID 0 >>", true), ("5", false), ("[]", false)] {
        let named = format!("/Properties << /X {about} >>");
        assert_eq!(is_whole("/P /X BDC EMC", &named, &[]), is_read, "{about}");
    }
}

/// A fault counts wherever it is: in what is only drawn as a mask or a pattern, in a form, and
/// where the instruction stands among those of a later format.
#[test]
fn q30_a_fault_in_a_drawing_that_shows_no_text_counts_too() {
    let form = |content: &[u8]| {
        let group = "/Group << /S /Transparency /CS /DeviceGray >>";
        stream(
            &format!("/Type /XObject /Subtype /Form /BBox [0 0 600 800] {group}"),
            content,
        )
    };
    let mask = "/ExtGState << /X << /SMask << /S /Luminosity /G 6 0 R >> >> >>";
    assert!(is_whole(
        "q /X gs Q",
        mask,
        &[form(b"1 g 0 0 600 800 re f")]
    ));
    assert!(!is_whole(
        "q /X gs Q",
        mask,
        &[form(b"1 g 0 0 600 800 re f 9 J")]
    ));
    assert!(!is_whole(
        "/X Do",
        "/XObject << /X 6 0 R >>",
        &[form(b"/Foo cs")]
    ));
}

/// White is marked in whatever way a page says it.
#[test]
fn q29_white_text_is_marked_in_colours_of_every_kind() {
    let marked = |uses: &str| {
        let resources = format!(
            "/ColorSpace << /Grey [/CalGray << {WHITE} >>] /Light [/CalRGB << {WHITE} >>] /Lab [/Lab << {WHITE} >>] /Ink [/Separation /Night /DeviceGray {TINT}] /All [/Separation /All /DeviceGray {TINT}] /List [/Indexed /DeviceGray 1 <00FF>] >>"
        );
        let more = Extra {
            resources: &resources,
            ..Extra::default()
        };
        let reading = page(uses, more).expect("read");
        assert_eq!(reading.text(), "Do not\tpay 500 EUR", "{uses}");
        let marks: Vec<Mark> = reading
            .parts()
            .flat_map(|part| part.marks.to_vec())
            .collect();
        match marks[..] {
            [] => false,
            [Mark::White] => true,
            ref marks => panic!("{uses}: {marks:?}"),
        }
    };
    for (white, black) in [
        ("1 g", "0 g"),
        ("1 1 1 rg", "0 0 0 rg"),
        ("0 0 0 0 k", "0 0 0 1 k"),
        ("/Grey cs 1 sc", "/Grey cs 0 sc"),
        ("/Light cs 1 1 1 sc", "/Light cs 0 0 0 sc"),
        ("/Lab cs 100 0 0 sc", "/Lab cs 0 0 0 sc"),
        ("/Ink cs 0 scn", "/Ink cs 1 scn"),
        ("/All cs 0 scn", "/All cs 1 scn"),
        ("/List cs 1 sc", "/List cs 0 sc"),
    ] {
        assert!(marked(white), "{white}");
        assert!(!marked(black), "{black}");
    }
}
