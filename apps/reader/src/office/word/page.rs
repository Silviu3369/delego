//! The sections of a Word file: how large the paper of each is, so that what stands off it is not
//! read, and the headers and footers it names. Lengths are in twips, twenty to a point.

use super::sight::Area;
use super::story::{goes_around_blocks, goes_around_letters};
use crate::office::names::Program;
use crate::office::xml::{Element, Space, Xml};
use crate::{Read, refused};
use delego_domain::reading::Why;

/// The most sections a file may have.
const MAX_SECTIONS: usize = 100_000;

#[derive(Clone, Copy, Debug)]
pub struct Paper {
    pub width: f64,
    pub height: f64,
    pub left: f64,
    pub right: f64,
    pub top: f64,
    pub bottom: f64,
    /// How far from the left of its text the last of its columns begins, and how wide that is.
    pub last_column: f64,
    pub last_wide: f64,
    /// On its even pages the left margin and the right one change places.
    pub is_mirrored: bool,
    /// Its lines go down or up the page, and not across it.
    pub is_turned: bool,
    /// How far its headers begin from its top, and its footers from its end.
    pub edges: [f64; 2],
}

impl Paper {
    /// Where the text of a page stands. How long a text is does not matter: it goes on, on the
    /// next page.
    ///
    /// Which page a text comes to stand on is not known, nor in which of its columns. What it says
    /// of itself is seen when each of them would show it.
    pub fn area(&self) -> Area {
        let top = self.top.abs();
        // How long its lines are, and how far they begin and end from its edges.
        let (long, [first, last], [above, down]) = match self.is_turned {
            // Word lets those that go up begin at the top, too.
            true => (self.height, [top; 2], [self.right, self.width]),
            false => (self.width, self.sides(), [top, self.height]),
        };
        Area {
            before: first,
            after: long - last - self.last_column,
            width: Some(self.last_wide),
            height: None,
            about: None,
            grows: None,
            is_fixed: false,
            cuts: false,
            is_a_cell: false,
            page: [last, long - first],
            page_down: [above, down - above],
            above: 0.0,
            room: None,
            stands: 0.0,
            tilt: None,
        }
    }

    /// How far its text begins from its left, at least and at most.
    pub fn sides(&self) -> [f64; 2] {
        match self.is_mirrored {
            true => [self.left.min(self.right), self.left.max(self.right)],
            false => [self.left; 2],
        }
    }

    /// How long its lines are together, and how far down they go.
    fn text(&self) -> [f64; 2] {
        let across = self.width - self.left - self.right;
        let down = self.height - self.top.abs() - self.bottom.abs();
        match self.is_turned {
            true => [down, across],
            false => [across, down],
        }
    }

    /// How much text fits a page, as far down as a column of it would go that has all of it.
    pub fn room(&self) -> f64 {
        let [across, down] = self.text();
        down * (across / self.last_wide).max(1.0)
    }

    /// Where the text of a header or a footer stands. Neither goes on to the next page: what does
    /// not fit is not seen. Word gives a header all but the last line of the text's room, and a
    /// footer less than four fifths of the page. A header that is to begin above the page it does
    /// not show, and it moves such a footer up, to the top of the page.
    pub fn edge(&self, edge: Edge) -> Area {
        const LINE: f64 = 300.0;
        let high = match edge {
            Edge::Header if self.edges[0] < 0.0 => 0.0,
            Edge::Header => self.height - self.bottom.abs() - self.edges[0] - LINE,
            Edge::Footer => self.height * 0.78,
        };
        // Where a footer begins rests on how high it is.
        let above = match edge {
            Edge::Header => self.edges[0],
            Edge::Footer => f64::INFINITY,
        };
        Area {
            height: Some(high),
            page_down: [above, f64::INFINITY],
            ..self.whole().area()
        }
    }

    /// As its headers and footers see it, which have one column and turn with nothing.
    fn whole(&self) -> Paper {
        Paper {
            last_column: 0.0,
            last_wide: self.width - self.left - self.right,
            is_turned: false,
            ..*self
        }
    }
}

impl Default for Paper {
    /// What Word takes when the file does not say.
    fn default() -> Paper {
        Paper {
            width: 12_240.0,
            height: 15_840.0,
            left: 1_440.0,
            right: 1_440.0,
            top: 1_440.0,
            bottom: 1_440.0,
            last_column: 0.0,
            last_wide: 9_360.0,
            is_mirrored: false,
            is_turned: false,
            edges: [720.0; 2],
        }
    }
}

/// A header or a footer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Edge {
    Header,
    Footer,
}

/// The pages a header is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pages {
    First,
    All,
    Even,
}

/// What the settings of a file say of the margins of all its sections.
#[derive(Clone, Copy, Debug, Default)]
pub struct Margins {
    pub are_mirrored: bool,
    pub gutter_at_top: bool,
}

/// Where the room for a binding is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gutter {
    Left,
    Right,
    Top,
}

/// Where a section begins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Begins {
    /// On a page of its own, which may have to be an odd one or an even one.
    #[default]
    Page,
    OddPage,
    EvenPage,
    /// Where the one before it ends.
    There,
}

#[derive(Debug, Default)]
pub struct Section {
    pub paper: Paper,
    pub begins: Begins,
    /// The number of its first page, when it does not go on from the one before it.
    pub first_number: Option<u32>,
    pub first_is_other: bool,
    /// The headers and footers it names, each by its relationship.
    pub edges: Vec<(Edge, Pages, String)>,
}

/// The sections of the document, in order. Each stands at its end, so they are read before the
/// text, by the same steps: a section Word does not see is not one here either.
pub fn sections(text: &str, margins: Margins) -> Read<Vec<Section>> {
    let mut xml = Xml::new(text, Some(Program::Word));
    let mut sections = Vec::new();
    let mut last = None;
    xml.root(Space::Word, "document")?;
    while let Some(part) = xml.child()? {
        if !part.is(Space::Word, "body") {
            xml.skip()?;
            continue;
        }
        while let Some(child) = xml.child()? {
            if child.is(Space::Word, "sectPr") {
                last = Some(Section::read(&mut xml, margins)?);
            } else {
                in_a_block(&mut xml, &child, margins, &mut sections)?;
            }
        }
    }
    let paper = Paper {
        is_mirrored: margins.are_mirrored,
        ..Paper::default()
    };
    sections.push(last.unwrap_or(Section {
        paper,
        ..Section::default()
    }));
    Ok(sections)
}

/// The sections that end in a block of the body, or in those inside it. None ends in a table.
fn in_a_block(
    xml: &mut Xml,
    block: &Element,
    margins: Margins,
    sections: &mut Vec<Section>,
) -> Read<()> {
    if goes_around_blocks(block) {
        while let Some(child) = xml.child()? {
            in_a_block(xml, &child, margins, sections)?;
        }
        return Ok(());
    }
    if !block.is(Space::Word, "p") {
        return xml.skip();
    }
    let mut begun = false;
    while let Some(child) = xml.child()? {
        if !child.is(Space::Word, "pPr") || begun {
            begun |= holds_a_run(xml, &child)?;
            continue;
        }
        while let Some(look) = xml.child()? {
            if !look.is(Space::Word, "sectPr") {
                xml.skip()?;
            } else if sections.len() < MAX_SECTIONS {
                sections.push(Section::read(xml, margins)?);
            } else {
                return Err(refused(Why::TooLarge));
            }
        }
    }
    Ok(())
}

/// Reads what stands in a paragraph to its end, and says whether letters may stand in it.
fn holds_a_run(xml: &mut Xml, element: &Element) -> Read<bool> {
    let mut holds = element.is(Space::Word, "r");
    if goes_around_letters(element) {
        while let Some(child) = xml.child()? {
            holds |= holds_a_run(xml, &child)?;
        }
    } else {
        xml.skip()?;
    }
    Ok(holds)
}

impl Section {
    fn read(xml: &mut Xml, margins: Margins) -> Read<Section> {
        let mut section = Section::default();
        let (mut edge, mut columns) = ([0.0, 720.0, 720.0], None);
        let mut gutter_at = match margins.gutter_at_top {
            true => Gutter::Top,
            false => Gutter::Left,
        };
        while let Some(part) = xml.child()? {
            let paper = &mut section.paper;
            match part.named() {
                (Space::Word, "pgSz") => {
                    length(xml, &part, "w", &mut paper.width)?;
                    length(xml, &part, "h", &mut paper.height)?;
                }
                (Space::Word, "pgMar") => {
                    length(xml, &part, "left", &mut paper.left)?;
                    length(xml, &part, "right", &mut paper.right)?;
                    length(xml, &part, "top", &mut paper.top)?;
                    length(xml, &part, "bottom", &mut paper.bottom)?;
                    for (name, to) in ["gutter", "header", "footer"].iter().zip(&mut edge) {
                        length(xml, &part, name, to)?;
                    }
                }
                (Space::Word, "cols") => {
                    columns = Some(read_columns(xml, &part)?);
                    continue;
                }
                (Space::Word, "type") => {
                    section.begins = match xml.own(&part, "val")?.as_deref() {
                        Some("continuous") => Begins::There,
                        Some("oddPage") => Begins::OddPage,
                        Some("evenPage") => Begins::EvenPage,
                        _ => Begins::Page,
                    };
                }
                (Space::Word, "pgNumType") => {
                    section.first_number = xml.own_number(&part, "start")?;
                }
                (Space::Word, "rtlGutter") => {
                    if xml.is_on(&part)? && gutter_at == Gutter::Left {
                        gutter_at = Gutter::Right;
                    }
                }
                (Space::Word, "textDirection") => {
                    paper.is_turned = goes_down(xml.own(&part, "val")?.as_deref());
                }
                (Space::Word, "titlePg") => section.first_is_other = xml.is_on(&part)?,
                (Space::Word, "headerReference") => section.name(xml, &part, Edge::Header)?,
                (Space::Word, "footerReference") => section.name(xml, &part, Edge::Footer)?,
                _ => {}
            }
            xml.skip()?;
        }
        let [gutter, header, footer] = edge;
        let paper = &mut section.paper;
        match gutter_at {
            Gutter::Left => paper.left += gutter,
            Gutter::Right => paper.right += gutter,
            Gutter::Top => paper.top += gutter.copysign(paper.top),
        }
        paper.is_mirrored = margins.are_mirrored;
        let [across, _] = paper.text();
        let [begins, wide] = columns.map_or([0.0, across], |own: Columns| own.last(across));
        (paper.last_column, paper.last_wide) = (begins, wide);
        paper.edges = [header, footer];
        let past_its_end = match paper.is_turned {
            true => paper.height - paper.top.abs(),
            false => paper.width - paper.left,
        };
        // Word cannot show a page with no room for its text, and what stands past its end is not
        // seen. No program writes one.
        if paper.left + paper.right >= paper.width
            || begins >= past_its_end
            || paper.top.abs() + paper.bottom.abs() >= paper.height
            || header.max(footer) >= paper.height
        {
            return Err(refused(Why::Damaged));
        }
        Ok(section)
    }

    fn name(&mut self, xml: &Xml, reference: &Element, edge: Edge) -> Read<()> {
        let pages = match xml.own(reference, "type")?.as_deref() {
            Some("first") => Pages::First,
            Some("even") => Pages::Even,
            None | Some("default") => Pages::All,
            Some(_) => return Err(refused(Why::Damaged)),
        };
        let part = xml.link(reference, "id")?.ok_or(refused(Why::Damaged))?;
        self.edges.push((edge, pages, part.into_owned()));
        Ok(())
    }
}

/// The columns of a page.
#[derive(Clone, Copy, Debug)]
struct Columns {
    number: f64,
    between: f64,
    /// Where the last of those the file lists begins, and how wide it is.
    listed: Option<[f64; 2]>,
}

impl Columns {
    /// Where the last of them begins, and how wide it is, where they are so wide together.
    fn last(&self, across: f64) -> [f64; 2] {
        let before = (self.number - 1.0).max(0.0);
        let wide = (across - before * self.between) / (before + 1.0);
        self.listed
            .unwrap_or([before * (wide + self.between), wide.max(1.0)])
    }
}

fn read_columns(xml: &mut Xml, columns: &Element) -> Read<Columns> {
    let mut all = Columns {
        number: 1.0,
        between: 720.0,
        listed: None,
    };
    length(xml, columns, "num", &mut all.number)?;
    length(xml, columns, "space", &mut all.between)?;
    // Word goes by those listed only when the file says that they are not all as wide.
    let are_equal = xml.own(columns, "equalWidth")?;
    let are_listed = matches!(are_equal.as_deref(), Some("0" | "false" | "off"));
    let mut next = 0.0;
    while let Some(column) = xml.child()? {
        if column.is(Space::Word, "col") && are_listed {
            let (mut wide, mut between) = (0.0, 0.0);
            length(xml, &column, "w", &mut wide)?;
            length(xml, &column, "space", &mut between)?;
            all.listed = Some([next, wide.max(1.0)]);
            next += wide + between;
        }
        xml.skip()?;
    }
    Ok(all)
}

/// Whether lines of this direction go down or up, and not from side to side.
pub fn goes_down(direction: Option<&str>) -> bool {
    !matches!(direction, Some("lrTb" | "tb" | "lrTbV" | "tbV"))
}

fn length(xml: &Xml, element: &Element, name: &str, to: &mut f64) -> Read<()> {
    if let Some(value) = xml.own(element, name)? {
        *to = twips(&value).ok_or(refused(Why::Damaged))?;
    }
    Ok(())
}

/// A length as a file writes it: in twips, or with its unit.
pub fn twips(value: &str) -> Option<f64> {
    let value = value.trim();
    let digits = value.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%');
    let number: f64 = digits.trim().parse().ok()?;
    let one = match &value[digits.len()..] {
        "" => 1.0,
        "pt" => 20.0,
        "in" => 1_440.0,
        "cm" => 1_440.0 / 2.54,
        "mm" => 144.0 / 2.54,
        "pc" | "pi" => 240.0,
        "px" => 15.0,
        _ => return None,
    };
    let length = number * one;
    length.is_finite().then_some(length)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_is_in_twips_or_has_its_unit() {
        for (value, length) in [
            ("720", 720.0),
            (" -720 ", -720.0),
            ("36pt", 720.0),
            ("0.5in", 720.0),
            ("1.27cm", 720.0),
            ("12.7mm", 720.0),
            ("3pc", 720.0),
            ("3pi", 720.0),
            ("48px", 720.0),
        ] {
            let got = twips(value).expect(value);
            assert!((got - length).abs() < 0.001, "{value} is {got}");
        }
        for none in ["", "wide", "50%", "12em", "1e999", "NaN", "inf"] {
            assert_eq!(twips(none), None, "{none}");
        }
    }
}
