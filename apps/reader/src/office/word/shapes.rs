//! The shapes of a story: pictures, which are counted, and text boxes, whose text a person sees
//! when the box is on the page and the text fits it (ADR-037, 6 and 7). Files hold them in two
//! forms: the one Word writes since 2010, and an older one.

use super::outline::{self, Old, Room, WHOLE};
use super::page::{Paper, twips};
use super::places::{
    Aligned, From, Group, PER_TWIP, Stand, looks_of, offset, old_length, old_pair, pair, size_of,
    word_ahead,
};
use super::sight::{Area, Column, Lay, Push, stands_by};
use super::story::{Block, Line, Story};
use super::turns::{self, Tilt, Turn, quarters};
use crate::gathered::one_of;
use crate::office::theme::Paint;
use crate::office::xml::{Element, Space, Xml};
use crate::{Read, refused};
use delego_domain::reading::{LeftOut, Why};

/// What the file says of a shape around what is read.
#[derive(Clone, Copy, Debug)]
struct Shape {
    is_hidden: bool,
    /// Across the page and down it.
    stands: [Stand; 2],
    is_a_group: bool,
    is_old: bool,
    /// A line of the older form. Word shows text in some of them, by points not followed here.
    is_a_line: bool,
    /// The group it stands in.
    group: Option<[Group; 2]>,
    /// How it is turned about its middle. The place the file gives is the one it has before that.
    turn: Turn,
    /// The same of its group, and where the middle of that is.
    turned_with: Option<(Turn, [f64; 2])>,
    /// By how many degrees its text is turned in it.
    text_turn: f64,
    /// Its size in the lengths its outline is drawn in, when the file says it.
    drawn_in: Option<[f64; 2]>,
    /// The room its outline leaves for its text.
    room: Room,
    old: Option<Old>,
    /// Its size as a share of the page or of a margin, by which Word goes when there is one.
    shares: [Option<f64>; 2],
    /// Its place is the simple one, and not the one after it.
    is_simple: bool,
    /// It stands in a line as a letter does.
    is_a_letter: bool,
    /// What a text box leaves empty at its left, top, right and bottom.
    empty: [Option<f64>; 4],
    /// It grows with its text.
    is_open: bool,
    /// How far down its room the text stands that leaves some of it empty.
    text_at: f64,
    /// Its text goes on in another box, when it does not fit it.
    goes_on: bool,
    /// How many quarters its lines are turned to the right in it: they go down, or up.
    lines_turn: u32,
    /// Its text is white where nothing in that says another colour.
    is_white: bool,
    /// Which of its sides text may stand at, when it does not stand over the text.
    sides: Option<Sides>,
    /// What is left empty around it, at its left, top, right and bottom.
    around: [f64; 4],
    /// It is counted down from its paragraph, or its line, and not from its place.
    is_of_the_paragraph: bool,
}

/// Where text may stand beside a shape: at its left, and at its right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sides(bool, bool);

impl Sides {
    /// By the words the file has for it, in either form.
    fn named(wraps: &str, at: &str) -> Option<Sides> {
        Some(match (wraps, at) {
            ("wrapNone" | "none", _) => return None,
            ("wrapTopAndBottom" | "topAndBottom", _) => Sides(false, false),
            (_, "left") => Sides(true, false),
            (_, "right") => Sides(false, true),
            _ => Sides(true, true),
        })
    }
}

impl Default for Shape {
    fn default() -> Shape {
        Shape {
            is_hidden: false,
            stands: [Stand::default(); 2],
            is_a_group: false,
            is_old: false,
            is_a_line: false,
            group: None,
            turn: Turn::default(),
            turned_with: None,
            text_turn: 0.0,
            drawn_in: None,
            room: WHOLE,
            old: None,
            shares: [None; 2],
            is_simple: false,
            is_a_letter: false,
            empty: [None; 4],
            is_open: false,
            text_at: 0.0,
            goes_on: false,
            lines_turn: 0,
            is_white: false,
            sides: None,
            around: [0.0; 4],
            is_of_the_paragraph: true,
        }
    }
}

/// What an anchor says is left empty around it.
const AROUND: [&str; 4] = ["distL", "distT", "distR", "distB"];

/// What is drawn at one place of a line.
struct Drawn {
    boxes: Vec<Block>,
    /// What a text box holds, until all is known of the box.
    inside: Vec<Block>,
    has_box: bool,
    hidden_boxes: usize,
    pictures: usize,
    is_hidden: bool,
    /// A line across the page, which says nothing.
    is_a_rule: bool,
    /// How wide and how high it is where it stands in the line as a letter does.
    size: [f64; 2],
    /// Whether it stands there so, where the file says it.
    is_a_letter: Option<bool>,
    /// Those that push lines down.
    pushes: Vec<Push>,
    /// The paragraph it stands in, and where that stands.
    lay: Lay,
    area: Area,
    paper: Paper,
}

impl Drawn {
    fn new(lay: Lay, area: Area, paper: Paper) -> Drawn {
        Drawn {
            boxes: Vec::new(),
            inside: Vec::new(),
            has_box: false,
            hidden_boxes: 0,
            pictures: 0,
            is_hidden: false,
            is_a_rule: false,
            size: [0.0; 2],
            is_a_letter: None,
            pushes: Vec::new(),
            lay,
            area,
            paper,
        }
    }

    /// Whether it stands in its line as a letter does.
    fn stand(&mut self, is_a_letter: bool) {
        self.is_a_letter = Some(is_a_letter || self.is_a_letter == Some(true));
    }

    fn see_picture(&mut self, is_out: bool) {
        self.pictures += one_of(!is_out);
        self.is_hidden |= is_out;
    }

    /// Where a shape of this size stands in the line, as a letter does.
    fn stands(&mut self, [wide, high]: [f64; 2]) -> [Stand; 2] {
        // One wider than its line has that for itself.
        let line = self.area.width.or(self.area.about).unwrap_or(f64::MAX);
        self.size = [self.size[0].max(wide.min(line)), self.size[1].max(high)];
        let across = Stand {
            from: self.text(),
            at: Some(self.area.shape_begins(&self.lay, wide)),
            size: Some(wide),
            ..Stand::default()
        };
        let down = Stand {
            size: Some(high),
            ..Stand::default()
        };
        [across, down]
    }

    /// How far the text around it begins from the left of the page, at least and at most, when
    /// the file says.
    fn text(&self) -> Option<[f64; 2]> {
        // How lines that go down the page and the shapes at them stand is not followed.
        if self.paper.is_turned && !self.area.cuts {
            return None;
        }
        let [left, right] = self.area.page;
        let last = if self.area.cuts {
            0.0
        } else {
            self.paper.last_column
        };
        left.is_finite()
            .then_some([self.paper.width - right, left + last])
    }

    /// The same for what a shape is counted from across the page.
    fn starts_across(&self, said: From) -> Option<[f64; 2]> {
        let [nearest, farthest] = self.text()?;
        let right = self.paper.width - self.paper.right;
        Some(match said {
            From::Letter => [nearest, farthest + self.lay.wide()],
            From::After if self.area.cuts => {
                let wide = self.area.about.unwrap_or(0.0);
                [nearest + wide, right.max(farthest + wide)]
            }
            From::After => [right; 2],
            From::Text => [nearest, farthest],
            // In a cell, all others are counted from it, too.
            _ if self.area.cuts => [nearest, farthest],
            From::Margin => self.paper.sides(),
            From::Page | From::Before => [0.0; 2],
        })
    }

    /// The same down the page.
    fn starts_down(&self, said: From) -> Option<[f64; 2]> {
        let from = match said {
            _ if self.area.cuts || self.area.page[0].is_infinite() => return None,
            From::Page | From::Before => 0.0,
            From::Margin => self.paper.top.abs(),
            From::After => self.paper.height - self.paper.bottom.abs(),
            From::Letter | From::Text => return None,
        };
        Some([from; 2])
    }

    /// The place a word gives. In a cell, all is counted from the cell, which Word may widen.
    fn aligned(&self, word: &str, from: From, way: usize) -> Option<Aligned> {
        let room = from.room(&self.paper, way);
        Aligned::named(word, room).filter(|_| !self.area.cuts && self.paper.last_column == 0.0)
    }

    fn starts(&self, said: From, way: usize) -> Option<[f64; 2]> {
        match way {
            0 => self.starts_across(said),
            _ => self.starts_down(said),
        }
    }
}

impl Story<'_, '_> {
    /// A picture, a shape or a text box. What a text box says stands after its paragraph.
    pub fn shape(&mut self, line: &mut Line, is_hidden: bool, is_a_file: bool) -> Read<()> {
        // A text box is a story of its own: a field does not reach into it or out of it, and no
        // table's style does.
        let own = self.fields.of_a_box();
        let fields = std::mem::replace(&mut self.fields, own);
        let (under, runs) = (self.under.take(), self.runs.take());
        let goes_leftward = std::mem::take(&mut self.goes_leftward);
        let (table, area) = (self.table.take(), self.area);
        let is_body = std::mem::take(&mut self.is_body);
        let mut drawn = Drawn::new(line.lay.clone(), line.lay.area(area), self.paper());
        let mut shape = Shape {
            is_hidden,
            ..Shape::default()
        };
        self.area = Area::OPEN;
        self.drawn(&mut drawn, &mut shape)?;
        self.close_box(&mut drawn, &shape)?;
        self.end()?;
        (self.fields, self.table, self.area) = (fields, table, area);
        (self.under, self.runs, self.is_body) = (under, runs, is_body);
        self.goes_leftward = goes_leftward;
        line.boxes.append(&mut drawn.boxes);
        if !is_hidden {
            if drawn.is_a_letter != Some(false) {
                line.turns_around();
            }
            match drawn.is_a_rule {
                true => line.lay.add_rule(drawn.size[1]),
                false => line.lay.add_shape(drawn.size),
            }
            line.pushes.append(&mut drawn.pushes);
        }
        // A shape with nothing in it that is known: a line, an arrow. A file inside this one is
        // counted by itself, and so is the picture it shows.
        let is_seen = !is_hidden && !drawn.is_hidden && !drawn.is_a_rule && !is_a_file;
        let is_bare = !drawn.has_box && drawn.pictures == 0;
        let pictures = drawn.pictures + one_of(is_bare && is_seen);
        self.gathered.leave_out(LeftOut::Picture, pictures);
        self.gathered
            .leave_out(LeftOut::HiddenText, drawn.hidden_boxes);
        Ok(())
    }

    /// The parts of a drawing Delego knows of, each only where Word looks for one. Letters
    /// anywhere else are not seen, and are said to be left out.
    fn drawn(&mut self, drawn: &mut Drawn, shape: &mut Shape) -> Read<()> {
        while let Some(child) = self.xml.child()? {
            match child.named() {
                (Space::WordDrawing, _) => self.placed(&child, drawn, shape)?,
                (Space::OldDrawing, _) => self.old_drawn(&child, drawn, shape)?,
                (Space::OldWord, "wrap") if shape.is_old => {
                    let wraps = self.xml.value(&child, "type")?.unwrap_or_default();
                    let at = self.xml.value(&child, "side")?.unwrap_or_default();
                    shape.sides = Sides::named(&wraps, &at);
                    self.other(&child)?;
                }
                (Space::Drawing, "graphic" | "graphicData")
                | (Space::Shapes | Space::Picture, "spPr" | "grpSpPr" | "nvPicPr") => {
                    self.drawn(drawn, shape)?;
                }
                (Space::Picture, "pic")
                | (Space::Shapes, "wsp" | "wgp" | "grpSp" | "wpc" | "graphicFrame") => {
                    let mut own = shape.inside();
                    own.is_a_group = matches!(child.name(), "wgp" | "grpSp");
                    if child.name() == "wpc" {
                        own.count(None, None);
                    }
                    self.drawn(drawn, &mut own)?;
                    self.close_shape(drawn, &own, child.is(Space::Picture, "pic"))?;
                }
                (_, "chart" | "relIds" | "model3d") => {
                    self.other(&child)?;
                    drawn.see_picture(self.is_out(shape));
                }
                (Space::Shapes | Space::Picture, "cNvPr") => {
                    shape.is_hidden |= self.xml.flag(&child, "hidden")?;
                    self.other(&child)?;
                }
                (Space::Drawing | Space::Shapes, "xfrm") => {
                    shape.read_place(&mut self.xml, &child)?;
                }
                (Space::Drawing, "prstGeom" | "custGeom") => {
                    let size = shape.size();
                    let drawn = shape.drawn_in.unwrap_or(size).map(|size| size * PER_TWIP);
                    shape.room = outline::read(&mut self.xml, &child, drawn, size)?;
                }
                (Space::Shapes, "txbx") => {
                    // The box after it has this one's name.
                    let is_named = self.xml.value(&child, "id")?.is_some();
                    shape.goes_on |= is_named && self.has_linked_boxes;
                    let mut ahead = self.xml.clone();
                    self.ahead(&mut ahead, |xml| shape.read_box_ahead(xml))?;
                    self.text_box(drawn, shape)?;
                }
                (Space::Shapes, "linkedTxbx") => {
                    drawn.has_box = true;
                    self.other(&child)?;
                }
                (Space::Shapes, "style") => self.read_style(drawn, shape)?,
                (Space::Shapes, "bodyPr") => {
                    shape.read_box(&self.xml, &child)?;
                    while let Some(look) = self.xml.child()? {
                        shape.is_open |= look.is(Space::Drawing, "spAutoFit");
                        self.other(&look)?;
                    }
                }
                _ => self.other(&child)?,
            }
        }
        Ok(())
    }

    /// The colour a shape's style has for its text, which every shape Word draws has.
    fn read_style(&mut self, drawn: &Drawn, shape: &mut Shape) -> Read<()> {
        if !drawn.inside.is_empty() {
            // It says so of text that was read. No program writes one there.
            return Err(refused(Why::Damaged));
        }
        while let Some(part) = self.xml.child()? {
            if !part.is(Space::Drawing, "fontRef") {
                self.other(&part)?;
                continue;
            }
            while let Some(colour) = self.xml.child()? {
                let paint = Paint::read(&mut self.xml, &colour, &self.file.known.theme)?;
                shape.is_white |= paint.is_some_and(|paint| paint.is_white());
            }
        }
        Ok(())
    }

    /// Where a drawing of the newer form stands, and how large it is.
    fn placed(&mut self, part: &Element, drawn: &mut Drawn, shape: &mut Shape) -> Read<()> {
        match part.name() {
            "inline" | "anchor" => {
                shape.is_a_letter = part.name() == "inline";
                drawn.stand(shape.is_a_letter);
                shape.is_simple = !shape.is_a_letter && self.xml.flag(part, "simplePos")?;
                if !shape.is_a_letter {
                    let mut ahead = self.xml.clone();
                    shape.shares = self.ahead(&mut ahead, |xml| shares_ahead(xml, &drawn.paper))?;
                    for (around, name) in AROUND.iter().enumerate() {
                        let own: Option<f64> = self.xml.number(part, name)?;
                        shape.around[around] = own.unwrap_or(0.0) / PER_TWIP;
                    }
                }
                self.drawn(drawn, shape)?;
                drawn.pushes.extend(shape.pushes(&drawn.area));
                return Ok(());
            }
            "simplePos" if shape.is_simple => {
                for (stand, name) in shape.stands.iter_mut().zip(["x", "y"]) {
                    let at: Option<f64> = self.xml.number(part, name)?;
                    stand.from = Some([0.0; 2]);
                    stand.at = at.map(|at| at / PER_TWIP);
                }
            }
            "positionH" | "positionV" if !shape.is_simple => {
                let way = usize::from(part.name() == "positionV");
                let from = self.xml.value(part, "relativeFrom")?.unwrap_or_default();
                let from = From::named(&from, way);
                let word = word_ahead(self.xml.clone())?;
                shape.is_of_the_paragraph &= way == 0 || from == From::Text;
                shape.stands[way].from = drawn.starts(from, way);
                shape.stands[way].aligned = word.and_then(|word| drawn.aligned(&word, from, way));
                shape.stands[way].at = offset(&mut self.xml, from.whole(&drawn.paper, way))?;
                return Ok(());
            }
            "wrapNone" | "wrapSquare" | "wrapTight" | "wrapThrough" | "wrapTopAndBottom" => {
                let at = self.xml.value(part, "wrapText")?.unwrap_or_default();
                shape.sides = Sides::named(part.name(), &at);
            }
            "extent" => {
                let size = pair(&self.xml, part, ["cx", "cy"])?;
                for (way, stand) in shape.stands.iter_mut().enumerate() {
                    stand.size = shape.shares[way].or(Some(size[way]));
                }
                if shape.is_a_letter {
                    shape.stands = drawn.stands(size);
                }
            }
            "docPr" => shape.is_hidden |= self.xml.flag(part, "hidden")?,
            _ => {}
        }
        self.other(part)
    }

    /// A part of a drawing of the older form.
    fn old_drawn(&mut self, part: &Element, drawn: &mut Drawn, shape: &mut Shape) -> Read<()> {
        match part.name() {
            "shape" | "rect" | "roundrect" | "oval" | "line" | "polyline" | "arc" | "curve"
            | "image" | "group" => {
                let mut own = shape.inside();
                own.is_old = true;
                own.is_a_line = matches!(part.name(), "line" | "polyline" | "arc" | "curve");
                own.is_a_letter = shape.group.is_none();
                let old = self.old_outline(part)?;
                (own.old, own.room) = (Some(old), old.room);
                own.read_old(&self.xml, part, drawn)?;
                if self.has_its_own_room(part)? {
                    let kind = self.xml.value(part, "type")?;
                    let kind = kind.as_deref().map(|kind| kind.trim_start_matches('#'));
                    let round = self.xml.value(part, "arcsize")?;
                    own.room = outline::older(part.name(), kind, round.as_deref(), own.size());
                    if let Some(old) = &mut own.old {
                        old.room = own.room;
                    }
                }
                drawn.is_a_rule |= self.xml.of(part, Space::OldOffice, "hr")?.is_some();
                self.drawn(drawn, &mut own)?;
                if shape.group.is_none() {
                    drawn.stand(own.is_a_letter);
                    drawn.pushes.extend(own.pushes(&drawn.area));
                }
                self.close_shape(drawn, &own, part.name() == "image")
            }
            "textbox" if shape.is_old => {
                shape.read_old_box(&self.xml, part)?;
                self.text_box(drawn, shape)
            }
            "path" if shape.is_old => {
                if let Some(old) = &mut shape.old {
                    old.read_path(&self.xml, part)?;
                    shape.room = old.room;
                }
                self.other(part)
            }
            "shapetype" => self.kind_of_shapes(part),
            "imagedata" | "textpath" if shape.is_old => {
                drawn.see_picture(self.is_out(shape));
                self.other(part)
            }
            _ => self.other(part),
        }
    }

    /// Reads the pattern of a kind of shapes, which is none that is drawn.
    fn kind_of_shapes(&mut self, kind: &Element) -> Read<()> {
        let mut own = Old::read(&self.xml, kind, None)?;
        let name = self.xml.value(kind, "id")?.unwrap_or_default().into_owned();
        while let Some(part) = self.xml.child()? {
            if part.is(Space::OldDrawing, "path") {
                own.read_path(&self.xml, &part)?;
            }
            self.other(&part)?;
        }
        self.keep(name.len())?;
        self.old_kinds.insert(name, own);
        Ok(())
    }

    /// What the older form says of the outline of a shape, over what its kind says.
    fn old_outline(&self, shape: &Element) -> Read<Old> {
        let kind = self.xml.value(shape, "type")?.unwrap_or_default();
        let kind = self.old_kinds.get(kind.trim_start_matches('#')).copied();
        Old::read(&self.xml, shape, kind)
    }

    /// Whether the file has no kind that says what room an older shape has.
    fn has_its_own_room(&self, shape: &Element) -> Read<bool> {
        let kind = self.xml.value(shape, "type")?.unwrap_or_default();
        Ok(!self.old_kinds.contains_key(kind.trim_start_matches('#')))
    }

    fn text_box(&mut self, drawn: &mut Drawn, shape: &Shape) -> Read<()> {
        drawn.has_box = true;
        while let Some(child) = self.xml.child()? {
            if !child.is(Space::Word, "txbxContent") {
                self.other(&child)?;
            } else if shape.is_a_line {
                if self.holds_letters()? {
                    return Err(refused(Why::UnreadableText));
                }
            } else if self.text_is_out(shape) {
                drawn.hidden_boxes += one_of(self.holds_letters()?);
            } else {
                let is_white = std::mem::replace(&mut self.is_white, shape.is_white);
                // A table in it has the room it gives. What else it cuts off is known when all of
                // its text is.
                let own = Area {
                    cuts: false,
                    ..shape.area(&drawn.paper)
                };
                let area = std::mem::replace(&mut self.area, own);
                self.blocks(&mut drawn.inside)?;
                (self.is_white, self.area) = (is_white, area);
            }
        }
        Ok(())
    }

    fn close_shape(&mut self, drawn: &mut Drawn, shape: &Shape, is_a_picture: bool) -> Read<()> {
        let is_out = self.is_out(shape);
        if is_a_picture {
            drawn.see_picture(is_out);
        }
        drawn.is_hidden |= is_out;
        self.close_box(drawn, shape)
    }

    /// Takes in what a text box holds, once all is known of the box.
    fn close_box(&mut self, drawn: &mut Drawn, shape: &Shape) -> Read<()> {
        let inside = std::mem::take(&mut drawn.inside);
        if inside.is_empty() {
            return Ok(());
        }
        let area = if self.text_is_out(shape) {
            Area::closed(None, Some(0.0))
        } else {
            shape.area(&drawn.paper)
        };
        if shape.goes_on && !fits(&inside, area) {
            return Err(refused(Why::UnreadableText));
        }
        for block in self.settle(inside, &mut Column::new(area))? {
            let block = Block {
                is_settled: true,
                ..block
            };
            drawn.boxes.push(block);
        }
        Ok(())
    }

    fn is_out(&self, shape: &Shape) -> bool {
        shape.is_hidden || self.is_off(shape.turned(shape.stands))
    }

    /// Whether nobody sees the text of a shape. One that is turned in its shape may be on the page
    /// where that is not.
    fn text_is_out(&self, shape: &Shape) -> bool {
        let is_out = match shape.text_turn == 0.0 {
            true => self.is_out(shape),
            false => shape.is_hidden,
        };
        is_out || self.is_off(shape.text_on_the_page()) || !shape.has_room()
    }

    fn is_off(&self, [across, down]: [Stand; 2]) -> bool {
        let paper = self.paper();
        across.is_off(paper.width, !paper.is_mirrored) || down.is_off(paper.height, true)
    }
}

impl Shape {
    /// One that stands in this one.
    fn inside(&self) -> Shape {
        Shape {
            is_hidden: self.is_hidden,
            stands: self.stands,
            group: self.group,
            turn: self.turn,
            turned_with: self.turned_with,
            ..Shape::default()
        }
    }

    /// Where it lets no text stand, when it stands in this place: above and below its sides, and
    /// beside it where there is less room than Word takes for enough.
    fn pushes(&self, area: &Area) -> Option<Push> {
        const ENOUGH: f64 = 500.0;
        let sides = self
            .sides
            .filter(|_| !self.is_a_letter && !self.is_hidden)?;
        let [wide, high] = self.size();
        let [left, top, right, bottom] = self.around;
        let has_room = area.width.or(area.about).is_none_or(|width| {
            let before = self.stands[0].at().unwrap_or(0.0);
            sides.0 && before - left >= ENOUGH || sides.1 && width - before - wide - right >= ENOUGH
        });
        if has_room && sides != Sides(false, false) {
            return None;
        }
        let at = self.stands[1].at().unwrap_or(0.0);
        Some(Push {
            from: at - top,
            to: at + high + bottom,
            is_of_the_paragraph: self.is_of_the_paragraph,
        })
    }

    /// Its size, or nothing where the file does not say it.
    fn size(&self) -> [f64; 2] {
        self.stands.map(|stand| stand.size.unwrap_or(0.0))
    }

    /// Whether its outline leaves its text more than a point of room each way.
    fn has_room(&self) -> bool {
        const POINT: f64 = 20.0;
        let has = |room: [f64; 4]| {
            [0, 1].iter().all(|way| {
                let taken = room[*way] + room[*way + 2];
                let size = self.stands[*way].size;
                taken < 1.0 && size.is_none_or(|size| taken == 0.0 || size * (1.0 - taken) > POINT)
            })
        };
        self.room.is_some_and(has)
    }

    /// Where its middle is, when the file says where it stands and how large it is.
    fn middle(&self) -> Option<[f64; 2]> {
        let [x, y] = self
            .stands
            .map(|stand| Some(stand.at()? + stand.size? / 2.0));
        Some([x?, y?])
    }

    /// Where on the page it stands once it is turned, from edge to edge.
    fn turned(&self, stands: [Stand; 2]) -> [Stand; 2] {
        match self.middle() {
            Some(middle) => turns::around(stands, self.turn.degrees, middle),
            None => stands,
        }
    }

    /// The same of its text, which is turned with it, and may be turned in it.
    fn text_on_the_page(&self) -> [Stand; 2] {
        let text = self.text_stands();
        match self.middle() {
            Some(middle) => turns::around(text, self.turn.degrees + self.text_turn, middle),
            None => text,
        }
    }

    /// Turns it to the nearest quarter, and none of its text: that stands level in it.
    fn stand_level(&mut self) {
        let (turns, _) = quarters(self.turn.degrees);
        self.turn = Turn {
            degrees: f64::from(turns) * 90.0,
            is_mirrored: false,
        };
        self.stands = self.turned(self.stands);
        if let Some(room) = &mut self.room {
            room.rotate_right(turns as usize);
        }
        self.turn = Turn::default();
    }

    /// Reads where a shape in a group stands, and how a group counts the places in it.
    fn read_place(&mut self, xml: &mut Xml, place: &Element) -> Read<()> {
        const DEGREE: f64 = 60_000.0;
        let degrees = xml.number(place, "rot")?.unwrap_or(0.0) / DEGREE;
        let flips = [xml.flag(place, "flipH")?, xml.flag(place, "flipV")?];
        let (mut at, mut size, mut from, mut whole) = (None, None, None, None);
        while let Some(part) = xml.child()? {
            match part.named() {
                (Space::Drawing, "off") => at = Some(pair(xml, &part, ["x", "y"])?),
                (Space::Drawing, "ext") => size = Some(pair(xml, &part, ["cx", "cy"])?),
                (Space::Drawing, "chOff") => from = Some(pair(xml, &part, ["x", "y"])?),
                (Space::Drawing, "chExt") => whole = Some(pair(xml, &part, ["cx", "cy"])?),
                _ => {}
            }
            xml.skip()?;
        }
        self.drawn_in = size;
        // What stands alone is where its anchor says.
        if let Some(group) = self.group {
            self.stand_in(group, at, size);
            self.turn_with_group();
        }
        self.turn = Turn::new(degrees, flips).inside(self.turn);
        if self.is_a_group {
            self.count(from, whole);
        }
        Ok(())
    }

    fn stand_in(&mut self, group: [Group; 2], at: Option<[f64; 2]>, size: Option<[f64; 2]>) {
        for way in 0..2 {
            let one = group[way].one;
            self.stands[way].aligned = None;
            self.stands[way].at = at.map(|at| group[way].begins + at[way] * one);
            self.stands[way].size = size.map(|size| size[way] * one);
        }
    }

    /// Moves it to where it stands once its group is turned, and turns it as the group is.
    fn turn_with_group(&mut self) {
        let (turn, about) = self.turned_with.unwrap_or_default();
        // Its middle goes around that of the group, and it keeps its size about its own.
        if turn != Turn::default()
            && let Some(own) = self.middle()
        {
            let moved = turn.moves([own[0] - about[0], own[1] - about[1]]);
            for way in 0..2 {
                let more = about[way] + moved[way] - own[way];
                self.stands[way].at = self.stands[way].at.map(|at| at + more);
            }
        }
        self.turn = turn;
    }

    /// Makes this the group of the shapes inside it, which count from `from` and for whom the
    /// whole of it is `whole`.
    fn count(&mut self, from: Option<[f64; 2]>, whole: Option<[f64; 2]>) {
        self.group = Some([0, 1].map(|way| {
            let whole = whole.map_or(0.0, |whole| whole[way]);
            let one = match self.stands[way].size {
                Some(size) if whole > 0.0 => size / whole,
                _ => 1.0,
            };
            let from = from.map_or(0.0, |from| from[way]);
            let at = self.stands[way].at();
            if at.is_none() {
                self.stands[way].from = None;
            }
            Group {
                begins: at.unwrap_or(0.0) - from * one,
                one,
            }
        }));
        // One whose place is not known turns what is in it about its beginning.
        self.turned_with = Some((self.turn, self.middle().unwrap_or_default()));
    }

    /// What a shape says of its text, which it does after that.
    fn read_box_ahead(&mut self, xml: &mut Xml) -> Read<()> {
        while xml.child()?.is_some() {
            xml.skip()?;
        }
        while let Some(part) = xml.child()? {
            if part.is(Space::Shapes, "bodyPr") {
                return self.read_box(xml, &part);
            }
            xml.skip()?;
        }
        Ok(())
    }

    fn read_box(&mut self, xml: &Xml, says: &Element) -> Read<()> {
        for (empty, name) in self.empty.iter_mut().zip(["lIns", "tIns", "rIns", "bIns"]) {
            let own: Option<f64> = xml.number(says, name)?;
            *empty = own.map(|own| own / PER_TWIP).or(*empty);
        }
        let way = xml.value(says, "vert")?;
        self.lines_turn = match way.as_deref() {
            None | Some("horz") => 0,
            Some("vert270") => 3,
            _ => 1,
        };
        self.text_at = stands_by(&xml.value(says, "anchor")?.unwrap_or_default());
        self.text_turn = xml.number(says, "rot")?.unwrap_or(0.0) / 60_000.0;
        if xml.flag(says, "upright")? {
            self.stand_level();
        }
        Ok(())
    }

    /// What the older form says of a shape.
    fn read_old(&mut self, xml: &Xml, element: &Element, drawn: &mut Drawn) -> Read<()> {
        let style = xml.value(element, "style")?.unwrap_or_default();
        let is_in_a_group = self.group.is_some();
        let length = |value: &str| match is_in_a_group {
            true => twips(value),
            false => old_length(value),
        };
        let (mut at, mut size) = ([None::<f64>; 2], [None; 2]);
        let (mut from, mut words) = ([From::Text; 2], [None, None]);
        let (mut share_at, mut size_from) = ([None::<f64>; 2], [From::Page; 2]);
        let mut share_size = [None::<f64>; 2];
        let (mut turned, mut flips) = (0.0, [false; 2]);
        for (name, value) in looks_of(&style) {
            let way = usize::from(
                name.contains("top") || name.contains("height") || name.contains("vertical"),
            );
            let share = || value.parse::<f64>().ok().map(|share| share / 1_000.0);
            match &*name {
                "visibility" => self.is_hidden |= value.starts_with("hidden"),
                "position" => self.is_a_letter &= !matches!(&*value, "absolute" | "relative"),
                "margin-left" | "left" | "margin-top" | "top" => {
                    at[way] = length(&value)
                        .map(|more| at[way].unwrap_or(0.0) + more)
                        .or(at[way]);
                }
                "width" | "height" => size[way] = length(&value),
                "mso-position-horizontal-relative" | "mso-position-vertical-relative" => {
                    from[way] = From::named(&value, way);
                }
                "mso-position-horizontal" | "mso-position-vertical" => {
                    words[way] = Some(value).filter(|value| *value != "absolute");
                }
                // Word writes what is less than nothing where there is none.
                "mso-left-percent" | "mso-top-percent" => {
                    share_at[way] = share().filter(|share| *share >= 0.0);
                }
                "mso-width-percent" | "mso-height-percent" => {
                    share_size[way] = share().filter(|share| *share > 0.0);
                }
                "v-text-anchor" => self.text_at = stands_by(&value),
                "rotation" => turned = degrees(&value).unwrap_or(0.0),
                "flip" => flips = ["x", "y"].map(|way| value.split(' ').any(|word| word == way)),
                "mso-wrap-distance-top" => self.around[1] = old_length(&value).unwrap_or(0.0),
                "mso-wrap-distance-bottom" => self.around[3] = old_length(&value).unwrap_or(0.0),
                "mso-width-relative" | "mso-height-relative" => {
                    size_from[way] = From::named(&value, way);
                }
                _ => {}
            }
        }
        match self.group {
            Some(group) => {
                self.stand_in(group, Some(at.map(|at| at.unwrap_or(0.0))), None);
                for way in 0..2 {
                    self.stands[way].size = size[way].map(|size| size * group[way].one);
                }
                self.turn_with_group();
            }
            None if self.is_a_letter => {
                self.stands = drawn.stands(size.map(|size| size.unwrap_or(0.0)));
            }
            None => {
                self.is_of_the_paragraph = from[1] == From::Text;
                for way in 0..2 {
                    let share = |share: f64, from: From| share * from.whole(&drawn.paper, way);
                    let by_share = share_at[way].map(|at| share(at, from[way]));
                    self.stands[way] = Stand {
                        from: drawn.starts(from[way], way),
                        at: by_share.or(at[way].filter(|_| words[way].is_none())),
                        aligned: words[way]
                            .as_ref()
                            .filter(|_| by_share.is_none())
                            .and_then(|word| drawn.aligned(word, from[way], way)),
                        size: share_size[way]
                            .map(|size| share(size, size_from[way]))
                            .or(size[way]),
                    };
                }
            }
        }
        // This form turns first and mirrors after that, and leaves the text level.
        let (first, then) = (Turn::new(turned, [false; 2]), Turn::new(0.0, flips));
        self.turn = first.inside(then).inside(self.turn);
        if element.name() == "group" {
            let from = old_pair(xml, element, "coordorigin", 0.0)?;
            let whole = old_pair(xml, element, "coordsize", 1_000.0)?;
            self.count(Some(from), Some(whole));
        } else {
            self.stand_level();
        }
        Ok(())
    }

    fn read_old_box(&mut self, xml: &Xml, element: &Element) -> Read<()> {
        let empty = xml.value(element, "inset")?.unwrap_or_default();
        for (own, empty) in self.empty.iter_mut().zip(empty.split(',')) {
            *own = old_length(empty).filter(|_| !empty.trim().is_empty());
        }
        let style = xml.value(element, "style")?.unwrap_or_default();
        for (name, value) in looks_of(&style) {
            self.is_open |= name == "mso-fit-shape-to-text" && value.starts_with('t');
            self.goes_on |= name == "mso-next-textbox" && !value.is_empty();
            match &*name {
                "layout-flow" if value.starts_with("vertical") => self.lines_turn = 1,
                "mso-layout-flow-alt" if value == "bottom-to-top" => self.lines_turn = 3,
                _ => {}
            }
        }
        Ok(())
    }

    /// What the box leaves empty at its left, top, right and bottom.
    fn empty(&self) -> [f64; 4] {
        let by_itself = [144.0, 72.0, 144.0, 72.0];
        let (room, size) = (self.room.unwrap_or_default(), self.size());
        [0, 1, 2, 3].map(|side| {
            let own = self.empty[side].unwrap_or(by_itself[side]);
            own + room[side] * size[side % 2]
        })
    }

    /// Where the text of the box stands, which may be past its edge.
    fn text_stands(&self) -> [Stand; 2] {
        let [left, top, right, bottom] = self.empty().map(|empty| empty.max(0.0));
        let within = |stand: Stand, before: f64, after: f64| Stand {
            at: stand.at().map(|at| at + before),
            aligned: None,
            size: stand.size.map(|size| (size - before - after).max(0.0)),
            ..stand
        };
        let [across, down] = self.stands;
        [within(across, left, right), within(down, top, bottom)]
    }

    /// How far the page reaches past the room for its text, at most: to the left of where its lines
    /// begin, above the first, past their end and below the last.
    fn page_around(&self, paper: &Paper) -> [f64; 4] {
        let text = self.text_on_the_page();
        let [across, down] =
            [(text[0], paper.width), (text[1], paper.height)].map(|(own, page)| {
                let begins = own.begins(page);
                begins.map_or([f64::INFINITY; 2], |[nearest, farthest]| {
                    let (first, last) = match paper.is_mirrored {
                        true => (nearest, farthest),
                        false => (farthest, nearest),
                    };
                    [first, page - last - own.size.unwrap_or(0.0)]
                })
            });
        let mut around = [across[0], down[0], across[1], down[1]];
        // The first line of one turned to the right begins at the top, and what is below it is to
        // its left.
        around.rotate_left((self.text_turns().0 + self.lines_turn) as usize % 4);
        around
    }

    /// By how many quarters its text is turned with it and in it, and by how many degrees more.
    fn text_turns(&self) -> (u32, f64) {
        quarters(self.turn.degrees + self.text_turn)
    }

    /// Where its text stands on the page when that is turned by no whole quarter.
    fn tilt(&self, paper: &Paper) -> Option<Tilt> {
        if self.text_turns().1 == 0.0 {
            return None;
        }
        let page = [(0, paper.width), (1, paper.height)].map(|(way, page)| {
            let [nearest, farthest] = self.stands[way].from.unwrap_or([0.0, page]);
            match paper.is_mirrored {
                true => [-nearest, page - farthest],
                false => [-farthest, page - nearest],
            }
        });
        let degrees = self.turn.degrees + self.text_turn;
        Tilt::new(
            self.text_stands(),
            self.lines_turn,
            degrees,
            self.middle()?,
            page,
        )
    }

    /// The room for the text of the box, as far as it is on the page.
    fn area(&self, paper: &Paper) -> Area {
        let [left, top, right, bottom] = self.empty();
        let mut wide = self.stands[0].size.map(|size| size - left - right);
        let mut high = self.stands[1].size.map(|size| size - top - bottom);
        let beside = match self.lines_turn {
            0 => (left, right),
            1 => (top, bottom),
            _ => (bottom, top),
        };
        if self.lines_turn != 0 {
            (wide, high) = (high, wide);
        }
        let area = Area {
            // What stands beside the text, in what is left empty there, is seen too.
            before: beside.0.max(0.0),
            after: wide.map_or(f64::MAX, |wide| wide + beside.1.max(0.0)),
            ..Area::closed(wide, high.filter(|_| !self.is_open))
        };
        let area = match wide {
            // Word draws the text of a box with no room beside it past the edge of the box.
            Some(wide) if wide <= 0.0 => Area {
                before: Area::OPEN.before,
                after: Area::OPEN.after,
                width: Some(0.0),
                ..area
            },
            _ => area,
        };
        let page = match (self.text_turns().0 + self.lines_turn) % 2 {
            0 => paper.height,
            _ => paper.width,
        };
        let tilt = self.tilt(paper);
        let [before, above, after, below] = match tilt {
            // What is on the page is looked for line by line.
            Some(_) => [f64::INFINITY; 4],
            None => self.page_around(paper),
        };
        let above = (-above).max(0.0);
        let [wide, high] = [wide, high].map(|size| size.unwrap_or(0.0).max(0.0));
        // It does not go on to the next page, and grows past the end of its own.
        let end = (below + high).min(page + above);
        let high = area.height.unwrap_or(f64::INFINITY).min(end);
        Area {
            before: area.before.min(before),
            after: area.after.min(after + wide),
            height: Some(high - above).filter(|high| high.is_finite()),
            above,
            // One that grows is as high as its text.
            room: area.height,
            stands: self.text_at,
            tilt,
            ..area
        }
    }
}

/// The size of a drawing as a share, which the file says after what is in the drawing.
fn shares_ahead(xml: &mut Xml, paper: &Paper) -> Read<[Option<f64>; 2]> {
    let mut shares = [None; 2];
    while let Some(part) = xml.child()? {
        let way = match part.named() {
            (Space::WordDrawing, "sizeRelH") => 0,
            (Space::WordDrawing, "sizeRelV") => 1,
            _ => {
                xml.skip()?;
                continue;
            }
        };
        let from = xml.value(&part, "relativeFrom")?.unwrap_or_default();
        shares[way] = size_of(xml, From::named(&from, way).whole(paper, way))?;
    }
    Ok(shares)
}

/// Whether all of this is seen in a box that would be if the box had no end.
fn fits(inside: &[Block], area: Area) -> bool {
    let mut own = Column::new(area);
    let mut open = Column::new(Area {
        height: None,
        ..area
    });
    let is_same = |block: &Block| own.looks_at(&block.lay) == open.looks_at(&block.lay);
    inside.iter().filter(|block| !block.is_settled).all(is_same)
}

/// An angle of the older form: degrees, or parts of them of which there are 65,536 to one.
fn degrees(value: &str) -> Option<f64> {
    let (number, one) = match value.strip_suffix("fd").or(value.strip_suffix('f')) {
        Some(parts) => (parts, 65_536.0),
        None => (value.trim_end_matches("deg"), 1.0),
    };
    let number: Option<f64> = number.trim().parse().ok();
    number
        .filter(|number| number.is_finite())
        .map(|number| number / one)
}
