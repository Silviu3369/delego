//! Excel files (ADR-037, 6 to 8): each visible sheet as a table, each cell as the value the file
//! keeps. Nothing is computed, and nothing outside the file is looked at.

mod layout;
mod rich;
mod rules;
mod sheet;
mod strings;
mod styles;
mod value;

use super::leave_out_files;
use super::package::{Link, Package};
use super::theme::Theme;
use super::xml::{Space, Xml, count};
use crate::gathered::Gathered;
use crate::office::names::Program;
use crate::seen::shows_nothing;
use crate::symbols::is_private;
use crate::{Read, refused, standing};
use delego_domain::reading::{At, LeftOut, MAX_SHEET_NAME, MAX_SHEETS, Why, said};
use rich::unescaped;
use sheet::Numbers;
use strings::{Strings, one_line};
use styles::Styles;

/// What the sheets of a workbook share.
struct Book {
    strings: Strings,
    styles: Styles,
    /// Whether each window of the workbook is shown.
    windows: Vec<bool>,
    /// Dates are counted from 1904 and not from 1900.
    from_1904: bool,
    /// The file says of itself that its formulas are still to be computed.
    results_are_stale: bool,
    behind_errors: Behind,
    known_beside: Beside,
}

/// What cells hold that are kept as an error with more to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Behind {
    /// Nothing else, or errors Excel had no name for when the format was made.
    Errors,
    Pictures,
    /// Things of other kinds, as a country, or of several.
    Others,
}

/// How many things the file knows beside the values of its cells and the cells themselves. A cell
/// names one by its number.
#[derive(Clone, Copy, Debug, Default)]
struct Beside {
    values: u32,
    cells: u32,
}

/// A sheet as the workbook lists it.
struct Listed {
    name: String,
    /// Its name also held letters that show nothing.
    name_hides_letters: bool,
    /// Its words are seen in another order.
    name_is_turned: bool,
    hidden: bool,
    link: String,
}

pub fn read(package: &mut Package, main: &str) -> Read<said::Reading> {
    let links = package.links(main)?;
    let text = package.named(main)?;
    let workbook = Workbook::read(&text)?;
    drop(text);
    let book = workbook.shared(package, &links)?;
    let mut gathered = Gathered::default();
    for (at, listed) in (1..).zip(&workbook.sheets) {
        read_sheet(package, &links, &book, listed, at, &mut gathered).map_err(|refusal| {
            // A limit is the whole file's, whichever sheet goes past it.
            match refusal.why {
                Why::TooLarge => refusal,
                _ => standing(refusal, At::Sheet(at)),
            }
        })?;
    }
    Ok(gathered.reading())
}

fn read_sheet(
    package: &mut Package,
    links: &[Link],
    book: &Book,
    listed: &Listed,
    at: u32,
    gathered: &mut Gathered,
) -> Read<()> {
    let link = links.iter().find(|link| link.id == listed.link);
    let link = link.ok_or(refused(Why::Damaged))?;
    match (link.kind.as_str(), &link.part) {
        ("worksheet", _) if listed.hidden => gathered.leave_out(LeftOut::HiddenSheet, 1),
        ("chartsheet", _) if listed.hidden => gathered.leave_out(LeftOut::HiddenSheet, 1),
        // A sheet that is only a chart.
        ("chartsheet", _) => gathered.leave_out(LeftOut::Picture, 1),
        ("worksheet", Some(part)) => {
            gathered.name_sheet(&listed.name)?;
            gathered.leave_out(LeftOut::HiddenText, usize::from(listed.name_hides_letters));
            if listed.name_is_turned {
                return Err(standing(refused(Why::UnreadableText), At::Sheet(at)));
            }
            let among_read = u32::try_from(gathered.sheets.len()).unwrap_or(u32::MAX);
            let numbers = Numbers {
                in_the_file: at,
                among_read,
            };
            let text = package.named(part)?;
            sheet::read(&text, book, numbers, gathered)?;
            drop(text);
            leave_out_around(package, part, gathered)?;
        }
        ("worksheet", None) => return Err(refused(Why::Damaged)),
        // The macros Excel had before VBA, and the windows they opened.
        _ => return Err(refused(Why::Macros)),
    }
    Ok(())
}

/// What stands on a sheet beside its cells: comments, pictures, charts and shapes, and files.
fn leave_out_around(package: &mut Package, sheet: &str, gathered: &mut Gathered) -> Read<()> {
    let links = package.links(sheet)?;
    let has_comments = links.iter().any(|link| link.kind == "comments");
    for link in &links {
        let Some(part) = &link.part else {
            continue;
        };
        match link.kind.as_str() {
            "comments" => {
                let count = count(&package.named(part)?, Program::Excel, |e| {
                    e.is(Space::Sheet, "comment")
                })?;
                gathered.leave_out(LeftOut::Comment, count);
            }
            // Excel writes a conversation as an old comment too.
            "threadedComment" if !has_comments => {
                let count = count(&package.named(part)?, Program::Excel, |e| {
                    e.name() == "threadedComment"
                })?;
                gathered.leave_out(LeftOut::Comment, count);
            }
            "drawing" => {
                let count = count(&package.named(part)?, Program::Excel, |e| {
                    ["pic", "sp", "graphicFrame"]
                        .iter()
                        .any(|name| e.is(Space::SheetDrawing, name))
                })?;
                gathered.leave_out(LeftOut::Picture, count);
            }
            _ => {}
        }
    }
    leave_out_files(&links, gathered);
    Ok(())
}

struct Workbook {
    sheets: Vec<Listed>,
    from_1904: bool,
    results_are_stale: bool,
    /// Whether each of its windows is shown.
    windows: Vec<bool>,
}

impl Workbook {
    fn read(text: &str) -> Read<Workbook> {
        let mut workbook = Workbook {
            sheets: Vec::new(),
            from_1904: false,
            results_are_stale: false,
            windows: Vec::new(),
        };
        let mut xml = Xml::new(text, Some(Program::Excel));
        xml.root(Space::Sheet, "workbook")?;
        while let Some(part) = xml.child()? {
            if part.is(Space::Sheet, "bookViews") {
                if !workbook.windows.is_empty() {
                    return Err(refused(Why::Damaged));
                }
                workbook.windows = read_windows(&mut xml)?;
                continue;
            }
            if part.is(Space::Sheet, "sheets") {
                workbook.read_sheets(&mut xml)?;
                continue;
            }
            if part.is(Space::Sheet, "workbookPr") {
                workbook.from_1904 = xml.flag(&part, "date1904")?;
            } else if part.is(Space::Sheet, "calcPr") {
                // Some programs save 0 for every formula, and this with it.
                let to_compute = xml.flag(&part, "fullCalcOnLoad")?;
                let computed = xml.value(&part, "calcCompleted")?.is_none()
                    || xml.flag(&part, "calcCompleted")?;
                workbook.results_are_stale = to_compute || !computed;
            }
            xml.skip()?;
        }
        xml.end()?;
        if workbook.windows.is_empty() {
            // Excel gives such a file a window of its own.
            workbook.windows.push(true);
        }
        let has_a_window = workbook.windows.contains(&true);
        for sheet in &mut workbook.sheets {
            sheet.hidden |= !has_a_window;
        }
        Ok(workbook)
    }

    fn read_sheets(&mut self, xml: &mut Xml) -> Read<()> {
        let damaged = refused(Why::Damaged);
        while let Some(sheet) = xml.child()? {
            if sheet.is(Space::Sheet, "sheet") {
                if self.sheets.len() >= MAX_SHEETS as usize {
                    return Err(refused(Why::TooLarge));
                }
                let name = xml.value(&sheet, "name")?.unwrap_or_default();
                let name = unescaped(&name);
                let name_is_turned = strings::is_turned(&name);
                let name = one_line(&name)?;
                self.sheets.push(Listed {
                    name_is_turned,
                    name: name.text.trim().to_string(),
                    name_hides_letters: name.hides_letters,
                    hidden: match xml.value(&sheet, "state")?.as_deref() {
                        None | Some("visible") => false,
                        Some("hidden" | "veryHidden") => true,
                        Some(_) => return Err(damaged),
                    },
                    link: xml.link(&sheet, "id")?.ok_or(damaged)?.into_owned(),
                });
            }
            xml.skip()?;
        }
        Ok(())
    }

    fn shared(&self, package: &mut Package, links: &[Link]) -> Read<Book> {
        // Excel opens no file that names one of these and does not have it, but to repair it.
        let mut named = |kind: &str| -> Read<Option<String>> {
            let link = links.iter().find(|link| link.kind == kind);
            link.map(|link| package.named(link.part.as_deref().unwrap_or_default()))
                .transpose()
        };
        let (strings, styles) = (named("sharedStrings")?, named("styles")?);
        let theme = part_of(package, links, "theme")?;
        let theme = theme.map(|text| Theme::read(&text)).transpose()?;
        let styles = Styles::read(styles.as_deref(), theme.unwrap_or_default())?;
        let strings = match strings {
            Some(text) => Strings::read(&text, &styles.palette, styles.have_symbols())?,
            None => Strings::default(),
        };
        Ok(Book {
            strings,
            styles,
            windows: self.windows.clone(),
            from_1904: self.from_1904,
            results_are_stale: self.results_are_stale,
            behind_errors: Behind::read(package, links)?,
            known_beside: Beside::read(package, links)?,
        })
    }
}

/// Whether each of a workbook's windows is shown. Excel shows one that is said to be `veryHidden`.
fn read_windows(xml: &mut Xml) -> Read<Vec<bool>> {
    let mut windows = Vec::new();
    while let Some(window) = xml.child()? {
        if window.is(Space::Sheet, "workbookView") {
            let hides = xml.value(&window, "visibility")?.as_deref() == Some("hidden");
            windows.push(!hides);
        }
        xml.skip()?;
    }
    Ok(windows)
}

/// The part a relationship of this kind names, when the file has it.
fn part_of(package: &mut Package, links: &[Link], kind: &str) -> Read<Option<String>> {
    let link = links.iter().find(|link| link.kind == kind);
    match link.and_then(|link| link.part.as_deref()) {
        Some(part) => package.text(part),
        None => Ok(None),
    }
}

impl Beside {
    fn read(package: &mut Package, links: &[Link]) -> Read<Beside> {
        let mut beside = Beside::default();
        let Some(text) = part_of(package, links, "sheetMetadata")? else {
            return Ok(beside);
        };
        let mut xml = Xml::new(&text, Some(Program::Excel));
        xml.root(Space::Sheet, "metadata")?;
        while let Some(list) = xml.child()? {
            let count = match list.named() {
                (Space::Sheet, "valueMetadata") => &mut beside.values,
                (Space::Sheet, "cellMetadata") => &mut beside.cells,
                _ => {
                    xml.skip()?;
                    continue;
                }
            };
            while let Some(entry) = xml.child()? {
                *count += u32::from(entry.is(Space::Sheet, "bk"));
                xml.skip()?;
            }
        }
        xml.end()?;
        Ok(beside)
    }
}

impl Behind {
    fn read(package: &mut Package, links: &[Link]) -> Read<Behind> {
        let Some(text) = part_of(package, links, "rdRichValueStructure")? else {
            // Only pictures have relationships of their own.
            let has_pictures = links.iter().any(|link| link.kind == "richValueRel");
            return Ok(if has_pictures {
                Behind::Pictures
            } else {
                Behind::Errors
            });
        };
        let mut behind = None;
        let mut xml = Xml::new(&text, None);
        xml.child()?;
        while let Some(kind) = xml.child()? {
            if kind.name() == "s" {
                let own = match xml.value(&kind, "t")?.as_deref() {
                    Some("_localImage" | "_webimage") => Behind::Pictures,
                    Some("_error") => Behind::Errors,
                    _ => Behind::Others,
                };
                let is_the_same = behind.is_none_or(|before| before == own);
                behind = Some(if is_the_same { own } else { Behind::Others });
            }
            xml.skip()?;
        }
        Ok(behind.unwrap_or(Behind::Errors))
    }
}

impl Gathered {
    /// Adds a sheet's name. It is how a sheet is chosen and cited, so it shows something, and two
    /// that a person cannot tell apart are a reason to refuse.
    fn name_sheet(&mut self, name: &str) -> Read<()> {
        if shows_nothing(name) {
            return Err(refused(Why::Damaged));
        }
        if name.chars().count() > MAX_SHEET_NAME {
            return Err(refused(Why::TooLarge));
        }
        if name.chars().any(is_private) {
            return Err(refused(Why::UnreadableText));
        }
        if self.sheets.iter().any(|other| look_alike(other, name)) {
            return Err(refused(Why::SameSheetNames));
        }
        self.sheets.push(name.to_string());
        Ok(())
    }
}

/// Whether a person cannot tell two names of sheets apart. An accented letter may be written as one
/// character or as two: when one name has any of the second kind, all accented letters are taken to
/// be the same. Letters of two alphabets that look alike are not known here.
fn look_alike(one: &str, other: &str) -> bool {
    let is_an_accent = |letter: char| {
        matches!(u32::from(letter),
            0x300..=0x36F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
    };
    let has_accents = one.chars().chain(other.chars()).any(is_an_accent);
    let words = |name: &str| -> Vec<String> {
        let mut letters = String::new();
        for letter in name.chars() {
            if has_accents && is_an_accent(letter) {
                letters.pop();
            }
            let is_accented = has_accents && !letter.is_ascii() && !letter.is_whitespace();
            letters.push(if is_accented { '\u{301}' } else { letter });
        }
        letters.split_whitespace().map(str::to_string).collect()
    };
    words(one) == words(other)
}
