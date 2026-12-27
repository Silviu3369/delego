//! A page's instructions, read a first time to know which letters it shows (M10 T10.6).
//!
//! The PDF library ends a page at an instruction it cannot read, and goes without a font, a form or
//! a picture it does not find, and says nothing. So Delego cuts each page into its instructions
//! itself, in step with the library, and refuses a page the two do not read alike. What comes out is
//! the list of all texts the page shows. The library must then draw exactly these
//! (`super::letters`).

use super::around::{Around, Settings, Standing};
use super::boxes::{Boxes, Path};
use super::fonts::{Drawing, Font, Named, box_of};
use super::frame::{File, name_of};
use super::layers::{Layers, part_of};
use super::opens;
use super::pictures::{self, Inside};
use super::shapes::Left;
use super::spaces::{self, Space};
use super::tokens::{Cut, Dict, Id, Next, Stream, Value, damaged};
use super::unpack::MAX_ONE;
use super::unreadable;
use super::whole::{self, Whole};
use crate::{Read, refused};
use delego_domain::reading::{MAX_PAGES, Why};
use hayro_interpret::hayro_syntax::content::UntypedIter;
use hayro_interpret::hayro_syntax::object::{self, Name};
use hayro_interpret::hayro_syntax::page::Resources;
use hayro_interpret::kurbo::Affine;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// The most instructions of one file, each time they are followed: some seconds.
const MAX_INSTRUCTIONS: usize = 30_000_000;
/// The most corners of one drawing. The library keeps each until the drawing is painted, and in
/// about 200 bytes.
const MAX_DRAWING: usize = 1_000_000;
/// What it takes to begin a form, in instructions. Forms that each draw the next one twice are
/// very many from a small file.
const COST_OF_FORM: usize = 100;
/// The most letters one page may show.
const MAX_LETTERS: usize = 1_000_000;
/// How deep forms may stand in one another. The library stops at fifty and says nothing.
const MAX_FORMS: usize = 40;
/// The most states a page may keep at once, and parts it may have begun and not ended. The library
/// keeps them too.
const MAX_OPEN: usize = 100_000;
/// How deep a list of pages may stand in others.
const MAX_LISTS: usize = 64;
/// The most values one instruction may have.
const MAX_OPERANDS: usize = 33;

/// Names a stream's instructions use, and what they stand for: as Delego reads them, and as the
/// library does.
#[derive(Clone)]
pub struct Names<'f> {
    own: Rc<Dict>,
    theirs: Rc<Resources<'f>>,
    /// Whether an instruction used one of them.
    are_used: Rc<Cell<bool>>,
}

impl<'f> Names<'f> {
    fn of(own: Rc<Dict>, theirs: Resources<'f>) -> Names<'f> {
        Names {
            own,
            theirs: Rc::new(theirs),
            are_used: Rc::default(),
        }
    }

    /// The same for something that has none of its own.
    fn around(&self) -> Names<'f> {
        Names {
            are_used: Rc::default(),
            ..self.clone()
        }
    }

    /// The names of what is around, if one of them was used.
    fn taken(&self) -> Taken {
        self.are_used.get().then(|| self.own.clone())
    }

    /// The names of one kind, of which an instruction uses one.
    fn part(&self, file: &File, kind: &str) -> Read<Rc<Dict>> {
        self.are_used.set(true);
        part_of(file, &self.own, kind)
    }
}

/// The names that a drawing took from what is around it, having none of its own.
type Taken = Option<Rc<Dict>>;

pub struct Page<'f> {
    pub own: Rc<Dict>,
    pub names: Names<'f>,
}

impl Page<'_> {
    /// How large a unit of the page is, in points.
    pub fn unit(&self, file: &File) -> Read<f64> {
        match file.get(&self.own, "UserUnit")? {
            Value::Nothing => Ok(1.0),
            unit => unit.number().filter(|unit| *unit > 0.0).ok_or_else(damaged),
        }
    }
}

/// A text that a page shows.
pub struct Show {
    /// One for each of its letters.
    pub codes: Vec<u32>,
    pub font: Rc<Font>,
    /// How it is drawn: 0 to 2 as it is seen, 3 not at all, 4 to 6 and cutting out what follows.
    pub mode: usize,
    /// Whether its layer is on. One that is not is not drawn.
    pub is_on: bool,
    /// Whether it belongs to a comment, which is not read.
    pub is_comment: bool,
    /// What its letters take from the page, when they are drawings.
    pub around: Option<Rc<Around>>,
    pub said: Said,
}

/// What the file says beside a text that its letters are (`ActualText`). Nobody sees it, so it is
/// only heard where the letters drawn say nothing by themselves.
#[derive(Clone, Default)]
pub enum Said {
    #[default]
    Nothing,
    /// Of one letter alone.
    One(Rc<str>),
    /// Of two letters: the last one of the text, and the one before it.
    Two(Rc<str>),
    /// Of it and others.
    Several,
}

/// A part of a page's instructions that has a name.
#[derive(Default)]
struct Part {
    /// Whether it is drawn, with those around it.
    is_on: bool,
    says: Option<Rc<[u8]>>,
    /// Whether it or one around it says what its letters are.
    has_said: bool,
    /// How many texts were shown before it.
    from: usize,
}

/// The largest a letter may be, and how many times larger a page may make a drawing. Some programs
/// stop at what is larger.
const LARGEST: f64 = 1e7;
/// How far from where a page begins a filled shape may reach. A program that counts the points of a
/// screen in four bytes stops at sixteen times as much.
const FARTHEST: f64 = 1e8;

/// What of the state a page draws in matters to its texts.
#[derive(Clone)]
pub struct State {
    font: Option<Rc<Font>>,
    mode: usize,
    /// What the numbers of a colour mean: of what is filled, and of what is drawn as lines.
    spaces: [Space; 2],
    /// How large its letters are by their font, and how many times larger by where they stand.
    size: f64,
    turned: f64,
    /// Where drawings stand by all that was said of it so far.
    stands: Affine,
    /// What letters that are drawings begin with.
    standing: Standing,
    /// Whether that is a pattern of which it is not said yet which: what is filled, and what is
    /// drawn as lines. Some programs stop at the first that is drawn so, and others do not.
    lacks: [bool; 2],
}

impl State {
    /// Puts what is drawn from here on somewhere else, or in another size.
    fn stand(&mut self, matrix: [f64; 6]) -> Read<()> {
        self.stands *= Affine::new(matrix);
        (self.largest() <= LARGEST)
            .then_some(())
            .ok_or_else(damaged)
    }

    /// Says that something is drawn that is filled, or has lines, or both.
    fn paints(&self, own: [bool; 2]) -> Read<()> {
        let lacks = |nth: usize| own[nth] && self.lacks[nth];
        match lacks(0) || lacks(1) {
            true => Err(unreadable()),
            false => Ok(()),
        }
    }

    /// Notes in which space the colours are from here on that are said for one of the two.
    fn take(&mut self, nth: usize, space: Space) {
        self.spaces[nth] = space;
        self.lacks[nth] = matches!(space.kind, spaces::Kind::Pattern);
    }

    /// How many times larger something is drawn than it says, at most.
    fn largest(&self) -> f64 {
        let [a, b, c, d, ..] = self.stands.as_coeffs();
        [a, b, c, d].map(f64::abs).into_iter().fold(0.0, f64::max)
    }

    /// How far away the points of an instruction that draws may be, at most.
    fn reach(&self, word: &[u8], operands: &[Value]) -> f64 {
        let mut at = [0.0; 6];
        for (at, value) in at.iter_mut().zip(operands) {
            *at = value.number().map_or(f64::INFINITY, f64::abs);
        }
        if word == b"re" {
            at = [at[0] + at[2], at[1] + at[3], 0.0, 0.0, 0.0, 0.0];
        }
        let [a, b, c, d, right, up] = self.stands.as_coeffs().map(f64::abs);
        let far = |[x, y]: &[f64; 2]| (a * x + c * y + right).max(b * x + d * y + up);
        at.as_chunks::<2>().0.iter().map(far).fold(0.0, f64::max)
    }
}

impl Default for State {
    fn default() -> Self {
        State {
            font: None,
            mode: 0,
            spaces: [Space::GREY; 2],
            size: 0.0,
            turned: 1.0,
            stands: Affine::IDENTITY,
            standing: Standing::default(),
            lacks: [false; 2],
        }
    }
}

/// What is known of a drawing that was gone through.
#[derive(Clone)]
struct Quiet {
    /// How many times larger it was.
    largest: f64,
    /// What it took from the page, and which names from what is around it.
    uses: Settings,
    taken: Taken,
    drawing: Drawing,
}

pub struct Walk<'f, 'b> {
    pub file: &'f File<'b>,
    pub layers: Layers,
    /// Whether the fields of the file are drawn anew by the program that shows them.
    pub draws_fields: bool,
    fonts: HashMap<Id, (Rc<Font>, Taken)>,
    /// For the shapes of all of them.
    left_to_keep: Left,
    /// Drawings that show no text, which the library would not tell of, and whether each is a
    /// letter.
    quiet: HashMap<(Id, bool), Quiet>,
    /// What the letters gone through took from the page.
    uses: Settings,
    /// What the letter that is being gone through says of itself.
    drawing: Drawing,
    /// Streams that the library unpacks to the same bytes.
    alike: HashSet<Id>,
    /// Whether what the instructions name is as the format says.
    whole: Whole,
    left: usize,
    pub shows: Vec<Show>,
    letters: usize,
    /// The forms that are being drawn, one inside the other.
    forms: Vec<Id>,
    /// How many states are kept now, by all of these together.
    kept: usize,
    /// What the library takes for boxes so far and is not quite one.
    pub boxes: Rc<RefCell<Boxes>>,
    /// The parts that were begun, each in the one before.
    parts: Vec<Part>,
    /// How many forms around this place are not drawn at all.
    pub off: usize,
    pub is_comment: bool,
}

/// The pages of a file in their order. The library goes without the ones it cannot read, and takes
/// what is no page for one: it must find the same.
pub fn pages<'f>(file: &'f File, catalog: &Dict) -> Read<Vec<Page<'f>>> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let above = Inherited::default();
    look_for_pages(
        file,
        catalog.get(b"Pages"),
        &above,
        &mut seen,
        &mut found,
        0,
    )?;
    let theirs = file.library()?.pages();
    if theirs.len() != found.len() {
        return Err(damaged());
    }
    let mut pages = Vec::new();
    for (page, (id, own, names)) in theirs.iter().zip(found) {
        if page.raw().obj_id() != Some(name_of(id)) {
            return Err(damaged());
        }
        let names = Names::of(names, page.resources().clone());
        pages.push(Page { own, names });
    }
    Ok(pages)
}

/// What a page has from the lists it stands in.
#[derive(Clone, Default)]
struct Inherited {
    names: Rc<Dict>,
    has_size: bool,
}

type Found = (Id, Rc<Dict>, Rc<Dict>);

/// Notes the pages below a node of the tree, and gives how many they are. Programs show as many as
/// each list says, so none may say another number.
fn look_for_pages(
    file: &File,
    node: &Value,
    above: &Inherited,
    seen: &mut HashSet<Id>,
    found: &mut Vec<Found>,
    depth: usize,
) -> Read<usize> {
    let Value::Link(id) = node else {
        return Err(damaged());
    };
    let node = file.at(node)?;
    let Value::Dict(node) = node else {
        return Err(damaged());
    };
    let mut own = above.clone();
    match file.get(&node, "Resources")? {
        Value::Nothing => {}
        Value::Dict(names) => own.names = names,
        _ => return Err(damaged()),
    }
    match file.get(&node, "CropBox")? {
        Value::Nothing => {}
        size => {
            numbers::<4>(file, &size)?;
        }
    }
    let turn = file.get(&node, "Rotate")?;
    if !turn.is_nothing() && turn.number().is_none_or(|turn| turn % 90.0 != 0.0) {
        return Err(damaged());
    }
    match file.get(&node, "MediaBox")? {
        Value::Nothing => {}
        size => {
            numbers::<4>(file, &size)?;
            own.has_size = true;
        }
    }
    match file.get(&node, "Type")?.name() {
        Some(b"Page") if own.has_size => {
            found.push((*id, node, own.names));
            match found.len() > MAX_PAGES as usize {
                true => Err(refused(Why::TooLarge)),
                false => Ok(1),
            }
        }
        Some(b"Pages") if seen.insert(*id) && depth < MAX_LISTS => {
            let kids = file.get(&node, "Kids")?;
            let mut pages = 0;
            for kid in kids.list().ok_or_else(damaged)? {
                pages += look_for_pages(file, kid, &own, seen, found, depth + 1)?;
            }
            match file.get(&node, "Count")?.count() == Some(pages) {
                true => Ok(pages),
                false => Err(damaged()),
            }
        }
        _ => Err(damaged()),
    }
}

/// A list of so many numbers.
pub fn numbers<const N: usize>(file: &File, list: &Value) -> Read<[f64; N]> {
    let list = list.list().ok_or_else(damaged)?;
    let numbers = list
        .iter()
        .map(|value| file.at(value)?.number().ok_or_else(damaged));
    let numbers = numbers.collect::<Read<Vec<f64>>>()?;
    numbers.try_into().map_err(|_| damaged())
}

/// The values each instruction takes: numbers `n`, names `N`, texts `t`, lists `l`, and `p` for
/// what a page says about a part of itself. `None` for one the format does not have.
fn takes(word: &[u8]) -> Option<&'static str> {
    Some(match word {
        b"q" | b"Q" | b"h" | b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*"
        | b"n" | b"W" | b"W*" | b"BT" | b"ET" | b"T*" | b"EMC" | b"BX" | b"EX" | b"BI" => "",
        b"w" | b"J" | b"j" | b"M" | b"i" | b"Tc" | b"Tw" | b"Tz" | b"TL" | b"Tr" | b"Ts" | b"g"
        | b"G" => "n",
        b"m" | b"l" | b"Td" | b"TD" | b"d0" => "nn",
        b"rg" | b"RG" => "nnn",
        b"v" | b"y" | b"re" | b"k" | b"K" => "nnnn",
        b"cm" | b"c" | b"Tm" | b"d1" => "nnnnnn",
        b"d" => "ln",
        b"Tj" | b"'" => "t",
        b"\"" => "nnt",
        b"TJ" => "l",
        b"Tf" => "Nn",
        b"gs" | b"cs" | b"CS" | b"sh" | b"Do" | b"ri" | b"MP" | b"BMC" => "N",
        b"DP" | b"BDC" => "Np",
        b"sc" | b"SC" | b"scn" | b"SCN" => "colour",
        _ => return None,
    })
}

/// Whether an instruction has the values it takes, no more and no fewer.
fn is_whole(word: &[u8], operands: &[Value]) -> bool {
    let Some(kinds) = takes(word) else {
        return false;
    };
    let is_number = |value: &Value| value.number().is_some();
    if kinds == "colour" {
        let (last, before) = match operands {
            [before @ .., Value::Name(_)] if word.ends_with(b"n") || word.ends_with(b"N") => {
                (true, before)
            }
            all => (false, all),
        };
        return (last || !before.is_empty()) && before.iter().all(is_number);
    }
    kinds.len() == operands.len()
        && kinds.bytes().zip(operands).all(|(kind, value)| match kind {
            b'n' => is_number(value),
            b'N' => matches!(value, Value::Name(_)),
            b't' => matches!(value, Value::Text(_)),
            b'l' => matches!(value, Value::List(_)),
            _ => matches!(value, Value::Name(_) | Value::Dict(_)),
        })
}

impl<'f, 'b> Walk<'f, 'b> {
    pub fn new(file: &'f File<'b>, catalog: &Dict) -> Read<Walk<'f, 'b>> {
        let form = match file.get(catalog, "AcroForm")? {
            Value::Nothing => Rc::default(),
            form => form.dict().cloned().ok_or_else(damaged)?,
        };
        let is_so = |value: Value| matches!(value, Value::Truth(true));
        // A form whose pages stand in another language, and are only made by the program.
        let is_made = is_so(file.get(catalog, "NeedsRendering")?);
        if is_made && !file.get(&form, "XFA")?.is_nothing() {
            return Err(unreadable());
        }
        opens::file_is_quiet(file, catalog)?;
        Ok(Walk {
            file,
            layers: Layers::of(file, catalog)?,
            draws_fields: is_so(file.get(&form, "NeedAppearances")?),
            fonts: HashMap::new(),
            left_to_keep: Left::default(),
            quiet: HashMap::new(),
            uses: 0,
            drawing: Drawing::NOTHING,
            alike: HashSet::new(),
            whole: Whole::default(),
            left: MAX_INSTRUCTIONS,
            shows: Vec::new(),
            letters: 0,
            forms: Vec::new(),
            kept: 0,
            boxes: Rc::default(),
            parts: Vec::new(),
            off: 0,
            is_comment: false,
        })
    }

    /// What a page draws itself: its instructions, and the texts they show.
    pub fn content(&mut self, page: &Page<'f>) -> Read<(Vec<u8>, Vec<Show>)> {
        let mut content = Vec::new();
        let held = page.own.get(b"Contents");
        match self.file.at(held)? {
            Value::Nothing if held.is_nothing() => {}
            Value::Stream(stream) => content = self.file.data(&stream)?.to_vec(),
            Value::List(parts) => {
                for part in parts.iter() {
                    let Value::Stream(part) = self.file.at(part)? else {
                        return Err(damaged());
                    };
                    let data = self.file.data(&part)?;
                    // One part may stand in the list many times over.
                    if content.len() + data.len() > MAX_ONE {
                        return Err(refused(Why::TooLarge));
                    }
                    content.extend_from_slice(&data);
                    // Two words in two parts are never one.
                    content.push(b'\n');
                }
            }
            _ => return Err(damaged()),
        }
        self.begin();
        self.whole.group(self.file, &page.own)?;
        self.stream(&content, &page.names, State::default(), false)?;
        Ok((content, std::mem::take(&mut self.shows)))
    }

    pub fn begin(&mut self) {
        self.parts.clear();
        self.letters = 0;
    }

    /// Goes through instructions one by one, beside the library.
    fn stream(
        &mut self,
        data: &[u8],
        names: &Names<'f>,
        mut state: State,
        is_quiet: bool,
    ) -> Read<()> {
        let mut cut = Cut::instructions(data);
        let mut theirs = UntypedIter::new(data);
        let mut operands: Vec<Value> = Vec::new();
        let mut saved: Vec<State> = Vec::new();
        let mut is_in_text = false;
        // Where a page may use instructions of a later format.
        let mut is_open = false;
        let mut path = Path::default();
        let mut corners = 0_usize;
        let mut reach = 0.0_f64;
        // States that were taken back and never kept. Programs forgive one.
        let mut lost = 0_usize;
        self.whole.names(self.file, &names.own)?;
        loop {
            let word = match cut.next()? {
                Next::Value(value) if operands.len() < MAX_OPERANDS => {
                    operands.push(value);
                    continue;
                }
                Next::Word(word) => word,
                Next::End if operands.is_empty() => break,
                _ => return Err(damaged()),
            };
            self.spend(1)?;
            // Some programs show nothing more of a form then.
            if lost != 0 && !self.forms.is_empty() {
                return Err(unreadable());
            }
            let is_known = is_whole(word, &operands);
            if !is_known && (!is_open || takes(word).is_some()) {
                return Err(damaged());
            }
            if is_known {
                whole::instruction(word, &operands)?;
            }
            let picture = match word {
                b"BI" => {
                    let (dict, own) = pictures::inside(self.file, &mut cut, data, &names.own)?;
                    let spaces = part_of(self.file, &names.own, "ColorSpace")?;
                    if pictures::names_colours(self.file, &dict)? {
                        names.are_used.set(true);
                    }
                    self.whole.picture(self.file, &dict, &spaces)?;
                    let is_shape = pictures::is_mask(self.file, &dict)?;
                    state.paints([is_shape, false])?;
                    self.uses |= state.standing.picture(is_shape)?;
                    Some(own)
                }
                _ => None,
            };
            let their = theirs.next().ok_or_else(damaged)?;
            let is_alike = match (&picture, their.operands().last()) {
                (Some(picture), Some(object::Object::Stream(own))) => is_cut_so(picture, own),
                (Some(_), _) => false,
                (None, _) => their.operands().count() == operands.len(),
            };
            if !is_alike || their.operator.as_ref() != word {
                return Err(damaged());
            }
            self.uses |= state.standing.follow(word, &operands, self.left)?;
            if matches!(word, b"d0" | b"d1") {
                let wide = operands[0].number().ok_or_else(damaged)?;
                self.drawing.wide = wide.abs();
            }
            if word == b"d1" {
                let [_, _, bounds @ ..] =
                    numbers::<6>(self.file, &Value::List(operands[..].into()))?;
                self.drawing.shape = Some(box_of(bounds));
            }
            match word {
                // The library loses the path, and programs do not.
                b"Do" if path.is_begun() => return Err(damaged()),
                b"m" | b"l" | b"c" | b"v" | b"y" | b"h" | b"re" => {
                    path.go_on(word, &operands);
                    corners += if word == b"re" { 5 } else { 1 };
                    if corners > MAX_DRAWING {
                        return Err(refused(Why::TooLarge));
                    }
                    reach = reach.max(state.reach(word, &operands));
                }
                b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" if reach > FARTHEST => {
                    return Err(damaged());
                }
                b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"S" | b"s" | b"n" => {
                    let has_lines = matches!(word, b"B" | b"B*" | b"b" | b"b*" | b"S" | b"s");
                    state.paints([!matches!(word, b"S" | b"s" | b"n"), has_lines])?;
                    self.draw(word, std::mem::take(&mut path));
                    corners = 0;
                    reach = 0.0;
                }
                // Some programs stop at a second one inside the first.
                b"BX" | b"EX" if is_open == (word == b"BX") => return Err(damaged()),
                b"BX" | b"EX" => is_open = !is_open,
                // Whether the place of a text is kept with the rest differs from program to program.
                b"q" | b"Q" if is_in_text => return Err(damaged()),
                b"q" if self.kept == MAX_OPEN => return Err(refused(Why::TooLarge)),
                b"q" => {
                    self.kept += 1;
                    saved.push(state.clone());
                }
                b"Q" => match saved.pop() {
                    Some(kept) => {
                        self.kept -= 1;
                        state = kept;
                    }
                    None if lost == 0 => lost = 1,
                    None => return Err(damaged()),
                },
                b"BT" | b"ET" if is_in_text == (word == b"BT") => return Err(damaged()),
                b"BT" | b"ET" => {
                    is_in_text = !is_in_text;
                    state.turned = 1.0;
                }
                b"Tj" | b"'" | b"\"" | b"TJ" if !is_in_text => return Err(damaged()),
                b"Tj" | b"'" | b"\"" | b"TJ" if is_quiet => return Err(unreadable()),
                b"Tj" | b"'" | b"\"" => self.show(&operands[operands.len() - 1..], &state)?,
                b"TJ" => self.show(operands[0].list().unwrap_or_default(), &state)?,
                _ if is_known => self.change(word, &operands, names, &mut state, is_quiet)?,
                _ => {}
            }
            operands.clear();
        }
        self.kept -= saved.len();
        match !is_open && !is_in_text && theirs.next().is_none() {
            true => Ok(()),
            false => Err(damaged()),
        }
    }

    /// Looks at a path that is drawn. The library takes some for a box that are none.
    fn draw(&mut self, word: &[u8], mut path: Path) {
        if matches!(word, b"s" | b"b" | b"b*") {
            path.go_on(b"h", &[]);
        }
        if let Some((own, mut taken)) = path.taken().filter(|_| word != b"n") {
            taken.is_open &= matches!(word, b"S" | b"B" | b"B*");
            self.boxes.borrow_mut().note(own, taken);
        }
    }

    /// Counts what is done for the file.
    pub fn spend(&mut self, steps: usize) -> Read<()> {
        let left = self.left.checked_sub(steps);
        self.left = left.ok_or(refused(Why::TooLarge))?;
        Ok(())
    }

    /// Follows an instruction that shows no text itself.
    fn change(
        &mut self,
        word: &[u8],
        operands: &[Value],
        names: &Names<'f>,
        state: &mut State,
        is_quiet: bool,
    ) -> Read<()> {
        let name = operands.iter().find_map(Value::name).unwrap_or_default();
        match word {
            b"Tf" => {
                state.font = Some(self.font(name, names)?);
                state.size = operands[1].number().ok_or_else(damaged)?.abs();
            }
            b"Tm" => {
                let sides = operands[..4].iter().filter_map(Value::number);
                state.turned = sides.map(f64::abs).fold(0.0, f64::max);
            }
            b"cm" => {
                let matrix: Option<Vec<f64>> = operands.iter().map(Value::number).collect();
                let matrix = matrix.and_then(|matrix| matrix.try_into().ok());
                state.stand(matrix.ok_or_else(damaged)?)?;
            }
            b"Tr" => state.mode = operands[0].whole().ok_or_else(damaged)?,
            b"g" => state.take(0, Space::GREY),
            b"G" => state.take(1, Space::GREY),
            b"rg" => state.take(0, Space::LIGHT),
            b"RG" => state.take(1, Space::LIGHT),
            b"k" => state.take(0, Space::PRINT),
            b"K" => state.take(1, Space::PRINT),
            b"cs" | b"CS" => {
                let spaces = names.part(self.file, "ColorSpace")?;
                let space = self.whole.spaces.named(self.file, name, &spaces)?;
                self.whole.spaces.begins(self.file, space)?;
                state.take(usize::from(word == b"CS"), space);
            }
            b"sc" | b"scn" | b"SC" | b"SCN" => {
                let nth = usize::from(word[0] == b'S');
                let space = state.spaces[nth];
                let Some((Value::Name(name), numbers)) = operands.split_last() else {
                    return self.whole.colour(self.file, space, operands);
                };
                let patterns = names.part(self.file, "Pattern")?;
                let pattern = patterns.get(name);
                let drawn = self.whole.pattern(self.file, pattern, space, numbers)?;
                if let Some(drawn) = drawn {
                    self.quiet(&drawn, names, State::default())?;
                }
                state.lacks[nth] = false;
            }
            b"sh" => {
                let shadings = names.part(self.file, "Shading")?;
                self.whole.shading(self.file, shadings.get(name))?;
            }
            b"gs" => {
                let states = names.part(self.file, "ExtGState")?;
                let states = states.get(name);
                self.whole.state(self.file, states)?;
                let states = self.file.at(states)?;
                let states = states.dict().ok_or_else(damaged)?;
                // A font without a name, which no program is known to write.
                if !states.get(b"Font").is_nothing() {
                    return Err(unreadable());
                }
                self.uses |= state.standing.state(self.file, states, self.left)?;
                if let Some(mask) = self.whole.mask(self.file, states)? {
                    let mut own = State {
                        stands: state.stands,
                        ..State::default()
                    };
                    self.move_by_own(&mask, &mut own)?;
                    self.quiet(&mask, names, own)?;
                }
            }
            b"Do" => match self.named("XObject", name, names)? {
                Value::Stream(drawn) => self.drawn(&drawn, names, state, is_quiet)?,
                _ => return Err(damaged()),
            },
            b"BMC" => self.begin_part(true, None)?,
            b"BDC" => {
                let is_a_layer = name == b"OC";
                let about = match &operands[1] {
                    Value::Name(name) => names.part(self.file, "Properties")?.get(name).clone(),
                    _ if is_a_layer => return Err(damaged()),
                    _ => Value::Nothing,
                };
                let is_on = self.layers.is_on(self.file, &about, is_a_layer)?;
                let about = match &operands[1] {
                    Value::Name(_) => self.file.at(&about)?,
                    here => here.clone(),
                };
                if !matches!(about, Value::Nothing | Value::Dict(_)) {
                    return Err(damaged());
                }
                let says = match about.dict() {
                    Some(about) => match self.file.get(about, "ActualText")? {
                        Value::Text(text) => Some(text),
                        _ => None,
                    },
                    None => None,
                };
                self.begin_part(is_on, says)?;
            }
            b"EMC" => self.end_part(),
            _ => {}
        }
        Ok(())
    }

    fn is_visible(&self) -> bool {
        self.off == 0 && self.parts.last().is_none_or(|part| part.is_on)
    }

    fn begin_part(&mut self, is_on: bool, says: Option<Rc<[u8]>>) -> Read<()> {
        if self.parts.len() == MAX_OPEN {
            return Err(refused(Why::TooLarge));
        }
        let around = self.parts.last();
        self.parts.push(Part {
            is_on: is_on && around.is_none_or(|part| part.is_on),
            has_said: says.is_some() || around.is_some_and(|part| part.has_said),
            says,
            from: self.shows.len(),
        });
        Ok(())
    }

    fn end_part(&mut self) {
        let Some(part) = self.parts.pop() else {
            return;
        };
        let (Some(says), Some(shows)) = (part.says, self.shows.get_mut(part.from..)) else {
            return;
        };
        let many = shows.iter().map(|show| show.codes.len()).sum::<usize>();
        let last = shows.last_mut();
        let Some(show) = last.filter(|show| !matches!(show.said, Said::One(_) | Said::Two(_)))
        else {
            return;
        };
        match many {
            1 => show.said = Said::One(super::opens::text_of(&says).into()),
            2 => show.said = Said::Two(super::opens::text_of(&says).into()),
            _ => {}
        }
    }

    /// What a name stands for. The library goes without what is not there.
    fn named(&self, kind: &str, name: &[u8], names: &Names) -> Read<Value> {
        let value = self.file.at(names.part(self.file, kind)?.get(name))?;
        match value {
            Value::Nothing => Err(damaged()),
            value => Ok(value),
        }
    }

    fn font(&mut self, name: &[u8], names: &Names<'f>) -> Read<Rc<Font>> {
        let fonts = names.part(self.file, "Font")?;
        let own = fonts.get(name);
        let id = match own {
            Value::Link(id) => Some(*id),
            _ => None,
        };
        if let Some((known, taken)) = id.and_then(|id| self.fonts.get(&id)) {
            let (known, taken) = (known.clone(), taken.clone());
            self.is_the_same(&taken, names)?;
            return Ok(known);
        }
        let own = self.file.at(own)?;
        let own = own.dict().ok_or_else(damaged)?;
        let theirs = &names.theirs;
        let named = Named { name, theirs };
        let font = Rc::new(Font::of(
            self.file,
            own,
            &named,
            self.left_to_keep.for_font(),
        )?);
        let taken = match font.is_drawn() {
            true => self.drawings(name, own, names, &font)?,
            false => None,
        };
        if let Some(id) = id {
            self.fonts.insert(id, (font.clone(), taken));
        }
        Ok(font)
    }

    /// Whether a drawing that took names from what is around it would take the same here. It is
    /// looked at once, by the library too, and may be another one with other names.
    fn is_the_same(&mut self, taken: &Taken, names: &Names<'f>) -> Read<()> {
        let Some(taken) = taken else {
            return Ok(());
        };
        names.are_used.set(true);
        if Rc::ptr_eq(taken, &names.own) {
            return Ok(());
        }
        self.spend(taken.size())?;
        match **taken == *names.own {
            true => Ok(()),
            false => Err(unreadable()),
        }
    }

    /// Goes through the drawings that are the letters of a font, and notes what they take.
    fn drawings(
        &mut self,
        name: &[u8],
        dict: &Dict,
        around: &Names<'f>,
        font: &Font,
    ) -> Read<Taken> {
        let theirs = around.theirs.get_font(&Name::new_unescaped(name));
        let around = around.around();
        let names = self.names_of(dict, &theirs.ok_or_else(damaged)?, &around)?;
        let drawings = part_of(self.file, dict, "CharProcs")?;
        let uses = std::mem::take(&mut self.uses);
        let mut known = HashMap::new();
        for (name, drawing) in drawings.entries() {
            let Value::Stream(drawing) = self.file.at(drawing)? else {
                return Err(damaged());
            };
            let state = State {
                standing: Standing::letter(),
                ..State::default()
            };
            let own = self.quiet(&drawing, &names, state)?;
            known.insert(name.into(), own);
        }
        font.set_drawings(&known, std::mem::replace(&mut self.uses, uses));
        Ok(around.taken())
    }

    /// The names of a stream or a font of its own, or of what it stands in.
    fn names_of(
        &self,
        own: &Dict,
        theirs: &object::Dict<'f>,
        around: &Names<'f>,
    ) -> Read<Names<'f>> {
        let own = self.file.get(own, "Resources")?;
        match (own, theirs.get::<object::Dict<'f>>(b"Resources")) {
            (Value::Dict(own), Some(theirs)) => Ok(Names::of(own, Resources::new(theirs))),
            (Value::Nothing, None) => Ok(around.clone()),
            _ => Err(damaged()),
        }
    }

    /// A stream's data, which must be the same to the library, and the names it uses.
    fn both(&mut self, stream: &Stream, around: &Names<'f>) -> Read<(Rc<[u8]>, Names<'f>)> {
        let data = self.file.data(stream)?;
        let xref = self.file.library()?.xref();
        let theirs = xref.get::<object::Stream<'f>>(name_of(stream.id));
        let theirs = theirs.ok_or_else(damaged)?;
        if !self.alike.contains(&stream.id) {
            let is_alike = theirs.decoded_data().is_ok_and(|theirs| *theirs == *data);
            if !is_alike {
                return Err(damaged());
            }
            self.alike.insert(stream.id);
        }
        let names = self.names_of(&stream.dict, theirs.dict(), around)?;
        Ok((data, names))
    }

    /// Goes through a drawing of which the library would not tell that it shows a text.
    /// Says what is known of it.
    fn quiet(&mut self, drawing: &Stream, names: &Names<'f>, state: State) -> Read<Drawing> {
        let largest = state.largest();
        let own = (drawing.id, state.standing.is_letter());
        if let Some(known) = self.quiet.get(&own).cloned() {
            self.is_the_same(&known.taken, names)?;
            if largest <= known.largest {
                self.uses |= known.uses;
                return Ok(known.drawing);
            }
        }
        let parts = std::mem::take(&mut self.parts);
        let around = names.around();
        let (before, left) = (std::mem::take(&mut self.uses), self.left);
        let outer = std::mem::replace(&mut self.drawing, Drawing::NOTHING);
        self.inside(drawing, &around, state, true)?;
        self.parts = parts;
        let drawing = Drawing {
            steps: left - self.left,
            ..std::mem::replace(&mut self.drawing, outer)
        };
        let uses = std::mem::replace(&mut self.uses, before);
        self.uses |= uses;
        let taken = around.taken();
        if taken.is_some() {
            names.are_used.set(true);
        }
        let known = Quiet {
            largest,
            uses,
            taken,
            drawing,
        };
        self.quiet.insert(own, known);
        Ok(drawing)
    }

    /// A drawing may say itself where it stands in what draws it.
    fn move_by_own(&self, drawing: &Stream, state: &mut State) -> Read<()> {
        match self.file.get(&drawing.dict, "Matrix")? {
            Value::Nothing => Ok(()),
            matrix => state.stand(numbers(self.file, &matrix)?),
        }
    }

    fn inside(
        &mut self,
        stream: &Stream,
        names: &Names<'f>,
        state: State,
        is_quiet: bool,
    ) -> Read<()> {
        if self.forms.contains(&stream.id) {
            return Err(damaged());
        }
        if self.forms.len() >= MAX_FORMS {
            return Err(refused(Why::TooLarge));
        }
        self.spend(COST_OF_FORM)?;
        let (data, names) = self.both(stream, names)?;
        self.forms.push(stream.id);
        self.stream(&data, &names, state, is_quiet)?;
        self.forms.pop();
        Ok(())
    }

    /// A picture or a form that a page draws.
    fn drawn(
        &mut self,
        drawn: &Stream,
        names: &Names<'f>,
        state: &State,
        is_quiet: bool,
    ) -> Read<()> {
        match self.file.get(&drawn.dict, "Subtype")?.name() {
            Some(b"Image") => {
                let is_shape = pictures::is_mask(self.file, &drawn.dict)?;
                state.paints([is_shape, false])?;
                self.uses |= state.standing.picture(is_shape)?;
                pictures::size_of(self.file, &drawn.dict).map(|_| ())
            }
            Some(b"Form") => self.form(drawn, names, state.clone(), is_quiet),
            _ => Err(damaged()),
        }
    }

    pub fn form(
        &mut self,
        form: &Stream,
        names: &Names<'f>,
        mut state: State,
        is_quiet: bool,
    ) -> Read<()> {
        numbers::<4>(self.file, &self.file.get(&form.dict, "BBox")?)?;
        self.move_by_own(form, &mut state)?;
        self.whole.group(self.file, &form.dict)?;
        if !self.file.get(&form.dict, "Group")?.is_nothing() {
            self.uses |= state.standing.group()?;
        }
        let layer = form.dict.get(b"OC");
        let has_layer = !layer.is_nothing();
        let is_on = !has_layer || self.layers.is_on(self.file, layer, true)?;
        if !is_on || !self.is_visible() {
            // The library does not go into it, so what it leaves open stays in it.
            let around = std::mem::take(&mut self.parts);
            self.off += 1;
            self.inside(form, names, state, is_quiet)?;
            self.off -= 1;
            self.parts = around;
            return Ok(());
        }
        if has_layer {
            self.begin_part(true, None)?;
        }
        self.inside(form, names, state, is_quiet)?;
        if has_layer {
            self.end_part();
        }
        Ok(())
    }

    fn show(&mut self, parts: &[Value], state: &State) -> Read<()> {
        let font = state.font.clone().ok_or_else(damaged)?;
        let mut codes = Vec::new();
        for part in parts {
            match part {
                // One code is four bytes long at most, and what is here is kept until it is read.
                Value::Text(text) if text.len() > 4 * MAX_LETTERS => {
                    return Err(refused(Why::TooLarge));
                }
                Value::Text(text) => codes.extend(font.codes(text)?),
                Value::Number(_) | Value::Real(_) => {}
                _ => return Err(damaged()),
            }
        }
        self.letters += codes.len();
        if self.letters > MAX_LETTERS {
            return Err(refused(Why::TooLarge));
        }
        let mode = match state.mode {
            // Around a drawn letter no program draws a line. It is as if it were only filled.
            2 if font.is_drawn() => 0,
            mode => mode,
        };
        // Letters that only cut out what is drawn after them, or have no ink.
        let [fills, lines] = state.spaces.map(|space| space.has_ink);
        let (is_seen, paints) = match mode {
            0 | 4 => (fills, [true, false]),
            1 | 5 => (lines, [false, true]),
            2 | 6 => (fills || lines, [true; 2]),
            mode => (mode == 3, [false; 2]),
        };
        if codes.is_empty() {
            return Ok(());
        }
        // Letters that are drawings may take either, whatever is said of how they are drawn.
        state.paints(if font.is_drawn() { [true; 2] } else { paints })?;
        if state.size * state.turned * state.largest() > LARGEST {
            return Err(damaged());
        }
        if !is_seen {
            return Err(unreadable());
        }
        let is_on = self.is_visible();
        let around = match font.is_drawn() && is_on {
            true => state.standing.for_text(font.takes.get())?,
            false => None,
        };
        self.shows.push(Show {
            codes,
            around,
            mode,
            font,
            is_on,
            is_comment: self.is_comment,
            said: match self.parts.last() {
                Some(part) if part.has_said => Said::Several,
                _ => Said::Nothing,
            },
        });
        Ok(())
    }
}

/// Whether the library cuts a picture between instructions where Delego does.
fn is_cut_so(own: &Inside, theirs: &object::Stream) -> bool {
    theirs.raw_data().len() == own.size
}
