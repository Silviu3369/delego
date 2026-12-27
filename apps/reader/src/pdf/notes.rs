//! The notes on a page, its fields among them (M10 T10.6; ADR-037, 6 to 8): the texts they show,
//! and what a program draws for those that bring no drawing of their own.

use super::opens;
use super::tokens::{Cut, Dict, Stream, Value, damaged};
use super::unreadable;
use super::veils::{Cover, Hides};
use super::walk::{Page, Show, State, Walk, numbers};
use crate::{Read, refused};
use delego_domain::reading::Why;
use hayro_interpret::BlendMode;
use hayro_interpret::kurbo::{Point, Rect};
use std::rc::Rc;

/// What stands on a page besides what it draws itself.
#[derive(Default)]
pub struct Notes {
    pub comments: usize,
    pub drawn_by_program: Vec<Drawing>,
    /// Where notes stand whose drawings some programs show and others do not.
    pub drawn_by_some: Vec<Rect>,
}

/// Something that a program draws by itself, each in its own way, for a note that brings no
/// drawing.
pub struct Drawing {
    pub place: Rect,
    pub cover: Cover<'static>,
}

/// What draws a note, and whether every program takes that.
struct Look {
    drawing: Option<Rc<Stream>>,
    is_sure: bool,
}

impl Look {
    fn new(drawing: Option<Rc<Stream>>, is_sure: bool) -> Look {
        Look { drawing, is_sure }
    }
}

/// How far up a field may stand in others.
const MAX_PARENTS: usize = 32;
/// A line around a link that is no wider, in units of the page, hides nothing.
const THIN: f64 = 2.0;
/// The most numbers of the places one note is drawn at.
const MAX_PLACES: usize = 100_000;
/// The field is a button that is pushed, and keeps nothing.
const IS_PUSHED: usize = 1 << 16;
/// The field shows one choice, and the others only while it is open.
const IS_CLOSED: usize = 1 << 17;

impl<'f> Walk<'f, '_> {
    /// The notes on a page, and the texts they show.
    pub fn notes(&mut self, page: &Page<'f>) -> Read<(Notes, Vec<Show>)> {
        self.begin();
        opens::is_quiet(self.file, &self.file.get(&page.own, "AA")?, &["O"])?;
        let mut notes = Notes::default();
        let list = self.file.get(&page.own, "Annots")?;
        let list = match &list {
            Value::Nothing => &[],
            list => list.list().ok_or_else(damaged)?,
        };
        for note in list {
            let note = self.file.at(note)?;
            if note.is_nothing() {
                continue;
            }
            self.note(note.dict().ok_or_else(damaged)?, page, &mut notes)?;
        }
        Ok((notes, std::mem::take(&mut self.shows)))
    }

    fn note(&mut self, note: &Rc<Dict>, page: &Page<'f>, notes: &mut Notes) -> Read<()> {
        const HIDDEN: usize = 2 | 32;
        /// Programs differ in which notes are not shown with it.
        const INVISIBLE: usize = 1;
        let file = self.file;
        let kind = file.get(note, "Subtype")?;
        let kind = kind.name().ok_or_else(damaged)?;
        let flags = match file.get(note, "F")? {
            Value::Nothing => 0,
            flags => flags.count().ok_or_else(damaged)?,
        };
        let has_words = has_text(&file.get(note, "Contents")?);
        let is_hidden = flags & HIDDEN != 0;
        let is_comment = is_a_comment(kind);
        let is_a_choice = self.of_field(note, "FT")?.name() == Some(b"Ch");
        for own in self.field(note)? {
            let actions = file.get(&own, "AA")?;
            opens::is_quiet(file, &actions, &["PO", "PV"])?;
            opens::is_only_a_format(file, &actions, is_a_choice)?;
        }
        let before = self.shows.len();
        let look = self.appearance(note, kind)?;
        if !is_hidden && !look.is_sure {
            return Err(unreadable());
        }
        // Some programs draw a field themselves whose drawing holds nothing.
        let is_drawn = match &look.drawing {
            Some(drawing) => self.draws(drawing)?,
            None => false,
        };
        if let Some(drawing) = look.drawing.filter(|_| is_drawn) {
            if flags & INVISIBLE != 0 && !is_hidden {
                return Err(unreadable());
            }
            numbers::<4>(file, &file.get(note, "Rect")?)?;
            // The library does not ask which layer a note is in.
            let layer = note.get(b"OC");
            if !layer.is_nothing() && !self.layers.is_on(file, layer, true)? {
                return Err(unreadable());
            }
            self.is_comment = is_comment;
            self.off += usize::from(is_hidden);
            self.form(&drawing, &page.names, State::default(), false)?;
            self.off -= usize::from(is_hidden);
            self.is_comment = false;
            // The words of a button that is on or off are a sign, which stays.
            let has_shown = self.shows[before..].iter().any(|show| show.is_on);
            let shows_words = has_shown && (self.holds_words(note)? || self.is_pushed(note)?);
            if !is_hidden && (!is_drawn_by_all(kind) || self.is_an_answer(note)?) {
                if has_shown && !is_comment {
                    return Err(unreadable());
                }
                notes.drawn_by_some.push(self.place_of(note)?);
            }
            let has_words = shows_words || self.has_value(note)? || self.is_marked(note)?;
            if self.draws_fields && !is_hidden && has_words {
                return Err(unreadable());
            }
        } else if !is_hidden {
            // Its words are not in the file as they are seen: the program draws them.
            let is_drawn_by_program = match kind {
                b"Widget" => self.has_value(note)? || self.is_marked(note)?,
                b"FreeText" => has_words,
                b"Stamp" => true,
                _ => false,
            };
            if is_drawn_by_program {
                return Err(unreadable());
            }
            if let Some(cover) = self.cover_of(note, kind)? {
                let place = self.place_of(note)?;
                notes.drawn_by_program.push(Drawing { place, cover });
            }
        }
        // The words of the others are the ones they show, or what they do.
        let is_said_elsewhere = matches!(kind, b"FreeText" | b"Widget" | b"Link" | b"Popup");
        let has_shown = is_comment && self.shows[before..].iter().any(|show| show.is_on);
        notes.comments += usize::from(has_words && !is_said_elsewhere || has_shown);
        Ok(())
    }

    /// How a program lays what it draws for a note without a drawing over what is below it. `None`
    /// when that hides nothing.
    fn cover_of(&self, note: &Dict, kind: &[u8]) -> Read<Option<Cover<'static>>> {
        let file = self.file;
        let may_hide = match kind {
            // Lines under or through words, and small signs beside them.
            b"Underline" | b"StrikeOut" | b"Squiggly" => false,
            b"Text" | b"Caret" | b"Sound" | b"FileAttachment" | b"Popup" => false,
            b"Highlight" => match light_of(&file.get(note, "C")?) {
                Some(colour) if colour.iter().sum::<f64>() >= 1.0 => {
                    return Ok(Some(Cover {
                        // Some programs mix it with what is below, and some lay it over that.
                        hides: Hides::Mixed(1.0),
                        colour,
                        blend: BlendMode::Multiply,
                    }));
                }
                _ => true,
            },
            b"Link" => self.border_of(note)? > THIN,
            b"Widget" => {
                let looks = super::layers::part_of(file, note, "MK")?;
                let has_border = has_text(&file.get(&looks, "BC")?);
                has_text(&file.get(&looks, "BG")?) || has_border && self.border_of(note)? > THIN
            }
            _ => true,
        };
        Ok(may_hide.then_some(Cover::UNKNOWN))
    }

    /// Where a program draws a note: its own place, and all others it names.
    fn place_of(&self, note: &Dict) -> Read<Rect> {
        let file = self.file;
        let [x0, y0, x1, y1] = numbers::<4>(file, &file.get(note, "Rect")?)?;
        let mut place = Rect::new(x0, y0, x1, y1).abs();
        let mut more: Option<Rect> = None;
        let mut left = MAX_PLACES;
        for name in ["QuadPoints", "InkList", "L", "Vertices", "CL"] {
            let mut to_see = vec![file.get(note, name)?];
            while let Some(places) = to_see.pop() {
                let mut at = Vec::new();
                for part in places.list().unwrap_or_default() {
                    left = left.checked_sub(1).ok_or(refused(Why::TooLarge))?;
                    match file.at(part)? {
                        Value::Number(number) | Value::Real(number) => at.push(number),
                        list => to_see.push(list),
                    }
                }
                for [x, y] in at.as_chunks().0 {
                    let point = Point::new(*x, *y);
                    let own = Rect::from_points(point, point);
                    more = Some(more.map_or(own, |all| all.union(own)));
                }
            }
        }
        if let Some(more) = more {
            let wide = self.border_of(note)?.abs();
            place = place.union(more.inflate(wide, wide));
        }
        Ok(place)
    }

    /// How wide the line around a note is.
    fn border_of(&self, note: &Dict) -> Read<f64> {
        let file = self.file;
        let style = super::layers::part_of(file, note, "BS")?;
        let width = match file.get(&style, "W")? {
            Value::Nothing => match file.get(note, "Border")?.list() {
                Some(border) => file.at(border.get(2).unwrap_or(&Value::Nothing))?,
                None => Value::Nothing,
            },
            width => width,
        };
        Ok(width.number().unwrap_or(1.0))
    }

    /// What draws a note as the file opens. Nobody can say it for a note that has one drawing where
    /// its kind has one for each state, or the other way round, or for a state without a drawing.
    fn appearance(&mut self, note: &Rc<Dict>, kind: &[u8]) -> Read<Look> {
        let file = self.file;
        let has_states = self.has_states(note, kind)?;
        let drawings = super::layers::part_of(file, note, "AP")?;
        let states = match file.get(&drawings, "N")? {
            Value::Dict(states) => states,
            Value::Stream(drawing) => {
                let is_plain = has_states == Some(false) && self.is_plain(note, kind, &drawing)?;
                let is_sure = is_plain || !self.draws(&drawing)?;
                return Ok(Look::new(Some(drawing), is_sure));
            }
            _ => return Ok(Look::new(None, true)),
        };
        // Many notes may have the same states, and each goes through all of them.
        self.spend(10 * states.entries().count())?;
        let mut drawings = Vec::new();
        for (state, drawing) in states.entries() {
            if let Value::Stream(drawing) = file.at(drawing)? {
                drawings.push((state, drawing));
            }
        }
        let of = |state: &[u8]| {
            let own = drawings.iter().find(|(own, _)| *own == state);
            own.map(|(_, drawing)| drawing.clone())
        };
        let state = file.get(note, "AS")?;
        let state = state.name().unwrap_or(b"Off");
        let (own, off) = (of(state), of(b"Off"));
        let is_known = own.is_some() || state == b"Off" || off.is_some() && drawings.len() > 1;
        let mut is_sure = is_known && has_states == Some(true);
        if let Some(drawing) = own.as_ref().or(off.as_ref()) {
            is_sure &= self.is_plain(note, kind, drawing)?;
        }
        if !is_sure {
            is_sure = true;
            for (_, drawing) in &drawings {
                is_sure &= !self.draws(drawing)?;
            }
        }
        Ok(Look::new(own.or(off), is_sure))
    }

    /// Whether nothing about a note keeps some program from its drawing.
    fn is_plain(&self, note: &Rc<Dict>, kind: &[u8], drawing: &Stream) -> Read<bool> {
        let file = self.file;
        let is_plain = match file.get(&drawing.dict, "FormType")? {
            Value::Nothing => true,
            own => own.count() == Some(1),
        };
        if kind != b"Widget" {
            return Ok(is_plain);
        }
        let is_seen = matches!(
            file.get(note, "CA")?,
            Value::Nothing | Value::Number(_) | Value::Real(_)
        );
        // A field below others is one of them, and one that has others below it is drawn by some.
        let fields = self.field(note)?;
        let mut kinds = Vec::new();
        for own in &fields {
            let above = file.get(own, "Parent")?;
            if !matches!(above, Value::Nothing | Value::Dict(_)) {
                return Ok(false);
            }
            kinds.extend(file.get(own, "FT")?.name().map(<[u8]>::to_vec));
        }
        let is_alone = fields.len() < MAX_PARENTS && file.get(note, "Kids")?.list().is_none();
        let is_of_text = kinds.first().is_some_and(|own| own == b"Tx");
        let holds_no_text = is_of_text && matches!(self.of_field(note, "V")?, Value::Dict(_));
        kinds.dedup();
        Ok(is_plain && is_seen && is_alone && !holds_no_text && kinds.len() < 2)
    }

    /// Whether a note answers another one: some programs list it there, and do not draw it.
    fn is_an_answer(&self, note: &Dict) -> Read<bool> {
        let is_one = !note.get(b"IRT").is_nothing();
        Ok(is_one && self.file.get(note, "RT")?.name() != Some(b"Group"))
    }

    /// Whether there is an instruction in a drawing.
    fn draws(&self, drawing: &Rc<Stream>) -> Read<bool> {
        Ok(!Cut::instructions(&self.file.data(drawing)?).is_at_end())
    }

    /// Whether a note has a drawing for each of its states, as a button does that is on or off. A
    /// field that does not say what it is for is none that programs know.
    fn has_states(&self, note: &Rc<Dict>, kind: &[u8]) -> Read<Option<bool>> {
        if kind != b"Widget" {
            return Ok(Some(false));
        }
        Ok(match self.of_field(note, "FT")?.name() {
            Some(b"Btn") => Some(!self.is_pushed(note)?),
            Some(b"Tx" | b"Ch" | b"Sig") => Some(false),
            _ => None,
        })
    }

    /// A field, and those it stands in.
    fn field(&self, field: &Rc<Dict>) -> Read<Vec<Rc<Dict>>> {
        let mut all = vec![field.clone()];
        while all.len() < MAX_PARENTS {
            let above = self.file.get(&all[all.len() - 1], "Parent")?;
            match above.dict() {
                Some(above) => all.push(above.clone()),
                None => break,
            }
        }
        Ok(all)
    }

    /// What a field has under a name, or what those have that it stands in.
    fn of_field(&self, field: &Rc<Dict>, name: &str) -> Read<Value> {
        for own in self.field(field)? {
            match self.file.get(&own, name)? {
                Value::Nothing => {}
                value => return Ok(value),
            }
        }
        Ok(Value::Nothing)
    }

    /// Whether a field is one for a text or a choice.
    fn holds_words(&self, field: &Rc<Dict>) -> Read<bool> {
        let kind = self.of_field(field, "FT")?;
        Ok(matches!(kind.name(), Some(b"Tx" | b"Ch")))
    }

    /// Whether a field for a text or a choice has words to show.
    fn has_value(&self, field: &Rc<Dict>) -> Read<bool> {
        if !self.holds_words(field)? {
            return Ok(false);
        }
        let has = |name: &str| Ok(has_text(&self.of_field(field, name)?));
        // One that is open shows all there is to choose from.
        let is_open = self.kind_of(field)? & IS_CLOSED == 0;
        Ok(has("V")? || has("I")? || is_open && has("Opt")?)
    }

    fn kind_of(&self, field: &Rc<Dict>) -> Read<usize> {
        Ok(self.of_field(field, "Ff")?.count().unwrap_or(0))
    }

    fn is_pushed(&self, field: &Rc<Dict>) -> Read<bool> {
        let is_a_button = self.of_field(field, "FT")?.name() == Some(b"Btn");
        Ok(is_a_button && self.kind_of(field)? & IS_PUSHED != 0)
    }

    /// Whether a button has a name on it, or is on and has no drawing for that.
    fn is_marked(&self, field: &Rc<Dict>) -> Read<bool> {
        let file = self.file;
        if self.is_pushed(field)? {
            let looks = super::layers::part_of(file, field, "MK")?;
            return Ok(has_text(&file.get(&looks, "CA")?));
        }
        let drawings = super::layers::part_of(file, field, "AP")?;
        let is_a_button = self.of_field(field, "FT")?.name() == Some(b"Btn");
        if !is_a_button || !file.get(&drawings, "N")?.is_nothing() {
            return Ok(false);
        }
        let is_on = |value: Value| !matches!(value.name(), None | Some(b"Off"));
        Ok(is_on(self.of_field(field, "V")?) || is_on(file.get(field, "AS")?))
    }
}

fn has_text(value: &Value) -> bool {
    match value {
        Value::Nothing => false,
        Value::Text(text) => !text.is_empty(),
        Value::List(list) => !list.is_empty(),
        _ => true,
    }
}

/// A colour as a note says one: red, green and blue. Without one it is yellow.
fn light_of(colour: &Value) -> Option<[f64; 3]> {
    let parts = colour.list().unwrap_or_default().iter();
    let parts: Vec<f64> = parts.map(|part| part.number().unwrap_or(0.0)).collect();
    let light = match parts[..] {
        [] => [1.0, 1.0, 0.0],
        [grey] => [grey; 3],
        [red, green, blue] => [red, green, blue],
        [cyan, magenta, yellow, black] => {
            [cyan, magenta, yellow].map(|ink| (1.0 - ink) * (1.0 - black))
        }
        _ => return None,
    };
    Some(light.map(|part| part.clamp(0.0, 1.0)))
}

/// Whether every program shows the drawing that a note of this kind brings. The others are drawn by
/// some, and by some not at all.
fn is_drawn_by_all(kind: &[u8]) -> bool {
    matches!(
        kind,
        b"Widget"
            | b"FreeText"
            | b"Stamp"
            | b"Watermark"
            | b"Link"
            | b"Highlight"
            | b"Underline"
            | b"Squiggly"
            | b"StrikeOut"
            | b"Caret"
            | b"Ink"
            | b"Line"
            | b"Square"
            | b"Circle"
            | b"Polygon"
            | b"PolyLine"
            | b"FileAttachment"
    )
}

/// Whether a note is a remark about the page, and not a part of it.
fn is_a_comment(kind: &[u8]) -> bool {
    matches!(
        kind,
        b"Text"
            | b"Highlight"
            | b"Underline"
            | b"Squiggly"
            | b"StrikeOut"
            | b"Caret"
            | b"Ink"
            | b"Line"
            | b"Square"
            | b"Circle"
            | b"Polygon"
            | b"PolyLine"
            | b"Popup"
            | b"Sound"
            | b"FileAttachment"
            | b"Redact"
            | b"Projection"
    )
}
