//! One XML part, read forwards once. The parser under it checks that every element closes; this
//! adds what a file from a stranger needs (ADR-037, 11): no document type, so no entity of the
//! file's own and nothing it names outside; at most 256 levels; one root, whole, with nothing
//! after it. Names count by their namespace and not by the letters a file chose for it.
//!
//! A part may hold one thing in two forms, for programs that know more and less. Whoever reads the
//! part meets only the form its program shows, as if that stood there alone: the elements around
//! the two are never seen here.

use super::names::Program;
use crate::{Read, refused};
use delego_domain::reading::{MAX_TEXT, Why};
use quick_xml::XmlVersion;
use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::{Namespace, QName, ResolveResult};
use quick_xml::reader::NsReader;
use std::borrow::Cow;

/// The deepest an element may stand (ADR-037, 11).
const MAX_NESTING: usize = 256;
/// How long the names may be together that count in one place: those of the vocabularies, and of
/// the elements around it that have a long one. Word's own need three thousand.
const MAX_NAMES: usize = 64 << 10;
const LONG_NAME: usize = 100;

/// The vocabularies Delego knows. Each has the name of the standard's first form, which every
/// program writes, and most that of its strict form too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    /// What each part of the archive is.
    Types,
    /// A part's relationships.
    Links,
    /// The names of relationships, inside a part.
    LinkIds,
    Sheet,
    /// What Excel added to its own later.
    SheetAdded,
    SheetDrawing,
    Word,
    /// What Word 2010 added about letters.
    WordLetters,
    /// What Word 2013 added about paragraphs.
    WordParagraphs,
    /// Where a drawing stands on a page.
    WordDrawing,
    /// The shapes, groups and text boxes Word has since 2010.
    Shapes,
    /// What drawings are made of in all of Office.
    Drawing,
    Picture,
    Equation,
    /// The drawings Office had before 2007, which files still hold.
    OldDrawing,
    OldOffice,
    /// How the text around such a drawing stands.
    OldWord,
    /// Two forms of one thing, for programs that know more and less.
    Choices,
    /// Any other, and none at all.
    Other,
}

fn space_of(name: &str) -> Space {
    match name {
        "http://schemas.openxmlformats.org/package/2006/content-types" => Space::Types,
        "http://schemas.openxmlformats.org/package/2006/relationships" => Space::Links,
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
        | "http://purl.oclc.org/ooxml/officeDocument/relationships" => Space::LinkIds,
        "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
        | "http://purl.oclc.org/ooxml/spreadsheetml/main" => Space::Sheet,
        "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"
        | "http://schemas.microsoft.com/office/excel/2006/main" => Space::SheetAdded,
        "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"
        | "http://purl.oclc.org/ooxml/drawingml/spreadsheetDrawing" => Space::SheetDrawing,
        "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
        | "http://purl.oclc.org/ooxml/wordprocessingml/main" => Space::Word,
        "http://schemas.microsoft.com/office/word/2010/wordml" => Space::WordLetters,
        "http://schemas.microsoft.com/office/word/2012/wordml" => Space::WordParagraphs,
        "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
        | "http://purl.oclc.org/ooxml/drawingml/wordprocessingDrawing"
        | "http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing" => {
            Space::WordDrawing
        }
        "http://schemas.microsoft.com/office/word/2010/wordprocessingShape"
        | "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup"
        | "http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas" => Space::Shapes,
        "http://schemas.openxmlformats.org/drawingml/2006/main"
        | "http://purl.oclc.org/ooxml/drawingml/main" => Space::Drawing,
        "http://schemas.openxmlformats.org/drawingml/2006/picture"
        | "http://purl.oclc.org/ooxml/drawingml/picture" => Space::Picture,
        "http://schemas.openxmlformats.org/officeDocument/2006/math"
        | "http://purl.oclc.org/ooxml/officeDocument/math" => Space::Equation,
        "urn:schemas-microsoft-com:vml" => Space::OldDrawing,
        "urn:schemas-microsoft-com:office:office" => Space::OldOffice,
        "urn:schemas-microsoft-com:office:word" => Space::OldWord,
        "http://schemas.openxmlformats.org/markup-compatibility/2006" => Space::Choices,
        _ => Space::Other,
    }
}

fn known(found: ResolveResult) -> Space {
    match found {
        ResolveResult::Bound(Namespace(name)) => space_of(name),
        _ => Space::Other,
    }
}

/// An element's start: its name, and its attributes until they are asked for.
pub struct Element<'a> {
    space: Space,
    start: BytesStart<'a>,
}

impl Element<'_> {
    pub fn is(&self, space: Space, name: &str) -> bool {
        self.space == space && self.name() == name
    }

    pub fn name(&self) -> &str {
        self.start.local_name().into_inner()
    }

    /// Its name with its vocabulary.
    pub fn named(&self) -> (Space, &str) {
        (self.space, self.name())
    }
}

/// What stands next inside an element.
pub enum Next<'a> {
    Child(Element<'a>),
    Text(Cow<'a, str>),
    /// The element ended, and the reader stands after it.
    End,
}

/// One step through the file, whatever it means.
enum Step<'a> {
    Start(BytesStart<'a>),
    Text(Cow<'a, str>),
    End,
    /// The part ended.
    Over,
}

/// A part being read. It stands inside one element at a time: [`Xml::next`] and [`Xml::child`]
/// step into the next child, and whoever stepped in reads it to its end, with them or with
/// [`Xml::skip`] or [`Xml::words`]. A copy of it looks ahead.
#[derive(Clone)]
pub struct Xml<'a> {
    reader: NsReader<&'a [u8]>,
    /// Whose file it is. `None` for the parts that only say what the archive holds, where no
    /// program looks for two forms.
    program: Option<Program>,
    /// How many elements it stands in, by those whoever reads was given, and by all of them.
    depth: usize,
    nesting: usize,
    /// The forms it stands in.
    forms: Vec<Opened>,
    /// The elements it stands in that name vocabularies: how deep each is, and how long the names
    /// are that it and those around it give.
    names: Vec<(usize, usize)>,
    /// The part has rules about what a program may look past.
    has_rules: bool,
}

/// One of the forms of a thing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    /// For a program that knows some vocabularies.
    Choice,
    /// For one that knows none of the others'. Nothing stands after it.
    Last,
}

/// A form that is being read, and the depth of the element it stands in for whoever reads.
#[derive(Clone, Copy)]
struct Opened {
    form: Form,
    depth: usize,
}

/// What a file may say of the elements a program does not know: to read what stands in them as if
/// they were not there, or not to read the file. No program writes either.
const RULES: [&str; 2] = ["ProcessContent", "MustUnderstand"];

impl<'a> Xml<'a> {
    pub fn new(text: &'a str, program: Option<Program>) -> Self {
        let mut reader = NsReader::from_str(text.strip_prefix('\u{FEFF}').unwrap_or(text));
        let config = reader.config_mut();
        config.expand_empty_elements = true;
        config.check_end_names = true;
        config.allow_dangling_amp = false;
        config.allow_unmatched_ends = false;
        Xml {
            reader,
            program,
            depth: 0,
            nesting: 0,
            forms: Vec::new(),
            names: Vec::new(),
            has_rules: RULES.iter().any(|rule| text.contains(rule)),
        }
    }

    /// How much of the part was read, in bytes.
    pub fn at(&self) -> u64 {
        self.reader.buffer_position()
    }

    /// Steps into the part's one root element, which must be this one.
    pub fn root(&mut self, space: Space, name: &str) -> Read<Element<'a>> {
        let root = loop {
            match self.next()? {
                Next::Child(root) => break root,
                Next::Text(text) if is_only_space(&text) => {}
                Next::Text(_) | Next::End => return Err(refused(Why::Damaged)),
            }
        };
        if root.is(space, name) {
            Ok(root)
        } else {
            Err(refused(Why::Damaged))
        }
    }

    /// After the root's end: nothing more may stand in the part.
    pub fn end(&mut self) -> Read<()> {
        loop {
            match self.next()? {
                Next::End => return Ok(()),
                Next::Text(text) if is_only_space(&text) => {}
                Next::Text(_) | Next::Child(_) => return Err(refused(Why::Damaged)),
            }
        }
    }

    /// The next child or text of the element the reader stands in.
    pub fn next(&mut self) -> Read<Next<'a>> {
        loop {
            match self.step()? {
                Step::Start(start) => {
                    let space = self.space_of(&start);
                    if self.has_rules {
                        self.check_no_rules(&start)?;
                    }
                    let element = Element { space, start };
                    if element.is(Space::Choices, "AlternateContent") {
                        self.step_into_shown_form()?;
                        continue;
                    }
                    self.depth += 1;
                    return Ok(Next::Child(element));
                }
                Step::Text(text) if !self.is_in_a_form() => return Ok(Next::Text(text)),
                // Forms are of elements. Word looks past letters in one, and no program writes any.
                Step::Text(text) if is_only_space(&text) => {}
                Step::Text(_) => return Err(refused(Why::Damaged)),
                Step::End if self.is_in_a_form() => self.leave_forms()?,
                Step::End => {
                    self.depth = self.depth.checked_sub(1).ok_or(refused(Why::Damaged))?;
                    return Ok(Next::End);
                }
                Step::Over => return Ok(Next::End),
            }
        }
    }

    fn step(&mut self) -> Read<Step<'a>> {
        loop {
            let damaged = |_| refused(Why::Damaged);
            match self.reader.read_event().map_err(damaged)? {
                Event::Start(start) => {
                    self.nesting += 1;
                    if self.nesting > MAX_NESTING {
                        return Err(refused(Why::TooLarge));
                    }
                    self.count_names(&start)?;
                    return Ok(Step::Start(start));
                }
                Event::End(_) => {
                    self.nesting = self.nesting.checked_sub(1).ok_or(refused(Why::Damaged))?;
                    self.names.pop_if(|(deep, _)| *deep > self.nesting);
                    return Ok(Step::End);
                }
                Event::Text(text) => return Ok(Step::Text(text.xml10_content())),
                Event::CData(text) => return Ok(Step::Text(text.xml10_content())),
                Event::GeneralRef(named) => {
                    let letter = named.resolve_char_ref().map_err(damaged)?;
                    let text = match letter {
                        Some(letter) => Cow::Owned(letter.to_string()),
                        None => resolve_predefined_entity(&named)
                            .map(Cow::Borrowed)
                            .ok_or(refused(Why::Damaged))?,
                    };
                    return Ok(Step::Text(text));
                }
                Event::DocType(_) => return Err(refused(Why::Damaged)),
                Event::Decl(declaration) => match declaration.encoding() {
                    None => {}
                    Some(Ok(name)) if is_utf8(&name) => {}
                    // Its letters would be others than the ones read here.
                    Some(_) => return Err(refused(Why::Damaged)),
                },
                Event::Comment(_) | Event::PI(_) => {}
                // With expanded elements there is no empty one; the parser's own setting.
                Event::Empty(_) => return Err(refused(Why::Damaged)),
                Event::Eof if self.nesting == 0 => return Ok(Step::Over),
                Event::Eof => return Err(refused(Why::Damaged)),
            }
        }
    }

    /// Counts the names an element gives vocabularies. Each is looked up among them, and a copy of
    /// the reader has them all.
    fn count_names(&mut self, start: &BytesStart) -> Read<()> {
        let name = start.name().as_ref().len();
        if name < LONG_NAME && !start.attributes_raw().contains("xmlns") {
            return Ok(());
        }
        let mut own = name;
        for attribute in start.attributes().with_checks(false).flatten() {
            let name = attribute.key.as_ref();
            if name.starts_with("xmlns") {
                own += name.len() + attribute.value.len();
            }
        }
        let around = self.names.last().map_or(0, |(_, long)| *long);
        let long = around + own;
        self.names.push((self.nesting, long));
        match long > MAX_NAMES {
            true => Err(refused(Why::TooLarge)),
            false => Ok(()),
        }
    }

    fn space_of(&self, start: &BytesStart) -> Space {
        known(self.reader.resolver().resolve_element(start.name()).0)
    }

    /// Whether what it stands in directly is a form, and not an element whoever reads was given.
    fn is_in_a_form(&self) -> bool {
        self.forms
            .last()
            .is_some_and(|opened| opened.depth == self.depth)
    }

    /// Standing before the forms of one thing: steps into the one the program shows, the first
    /// whose vocabularies it knows all of. When it shows none, they are passed.
    fn step_into_shown_form(&mut self) -> Read<()> {
        let program = self.program.filter(|_| self.depth > 0);
        let program = program.ok_or(refused(Why::Damaged))?;
        while let Some((form, needs)) = self.form()? {
            if form == Form::Last || self.knows_all(program, &needs)? {
                let depth = self.depth;
                self.forms.push(Opened { form, depth });
                return Ok(());
            }
            self.pass()?;
        }
        Ok(())
    }

    /// Standing after the form that was read: passes the others.
    fn leave_forms(&mut self) -> Read<()> {
        let mut read = self.forms.pop().map(|opened| opened.form);
        while let Some((form, _)) = self.form()? {
            if read == Some(Form::Last) {
                return Err(refused(Why::Damaged));
            }
            read = Some(form);
            self.pass()?;
        }
        Ok(())
    }

    /// Steps into the next form of a thing: which it is, and the vocabularies it needs. `None`
    /// when there are no more.
    fn form(&mut self) -> Read<Option<(Form, String)>> {
        let damaged = Err(refused(Why::Damaged));
        loop {
            match self.step()? {
                Step::Start(start) => {
                    let space = self.space_of(&start);
                    let form = Element { space, start };
                    let needs = self.value(&form, "Requires")?.unwrap_or_default();
                    return match form.named() {
                        (Space::Choices, "Choice") if !needs.trim().is_empty() => {
                            Ok(Some((Form::Choice, needs.into_owned())))
                        }
                        (Space::Choices, "Fallback") => Ok(Some((Form::Last, String::new()))),
                        _ => damaged,
                    };
                }
                Step::Text(text) if is_only_space(&text) => {}
                Step::End => return Ok(None),
                Step::Text(_) | Step::Over => return damaged,
            }
        }
    }

    /// Whether the program knows every vocabulary of these prefixes.
    fn knows_all(&self, program: Program, needs: &str) -> Read<bool> {
        let mut all = true;
        for prefix in needs.split_whitespace() {
            let name = format!("{prefix}:x");
            let known = match self.reader.resolver().resolve_element(QName(&name)).0 {
                ResolveResult::Bound(Namespace(name)) => program.knows(name),
                // A prefix that stands for nothing.
                _ => return Err(refused(Why::Damaged)),
            };
            // What a person sees would be a guess.
            all &= known.ok_or(refused(Why::UnreadableText))?;
        }
        Ok(all)
    }

    fn check_no_rules(&self, start: &BytesStart) -> Read<()> {
        let resolver = self.reader.resolver();
        let is_a_rule = |key: QName| {
            let (space, name) = resolver.resolve_attribute(key);
            RULES.contains(&name.into_inner()) && known(space) == Space::Choices
        };
        match attribute(start, is_a_rule)? {
            None => Ok(()),
            Some(_) => Err(refused(Why::UnreadableText)),
        }
    }

    /// The next child of the element the reader stands in, past any text between them. `None`
    /// when the element ended.
    pub fn child(&mut self) -> Read<Option<Element<'a>>> {
        loop {
            match self.next()? {
                Next::Child(child) => return Ok(Some(child)),
                Next::Text(_) => {}
                Next::End => return Ok(None),
            }
        }
    }

    /// Reads to the end of the element the reader stands in, and looks at nothing in it.
    pub fn skip(&mut self) -> Read<()> {
        let Some(outside) = self.depth.checked_sub(1) else {
            return Ok(());
        };
        // Also when it stands in a form inside that element, which ends with it. Each form it
        // stays in is two elements more than whoever reads was given.
        self.forms.retain(|opened| opened.depth <= outside);
        self.pass_to(outside + 2 * self.forms.len())?;
        self.depth = outside;
        Ok(())
    }

    /// Reads to the end of the innermost element it stands in, whatever that is.
    fn pass(&mut self) -> Read<()> {
        self.pass_to(self.nesting.saturating_sub(1))
    }

    fn pass_to(&mut self, nesting: usize) -> Read<()> {
        while self.nesting > nesting {
            self.step()?;
        }
        Ok(())
    }

    /// The text of the element, read to its end. One longer than all the text of a document may be
    /// is too large before it is copied. No program writes an element among its letters, and a
    /// person would see the letters in that.
    pub fn words(&mut self) -> Read<Cow<'a, str>> {
        let mut words = Cow::Borrowed("");
        loop {
            match self.next()? {
                Next::Text(more) if words.len() + more.len() > MAX_TEXT => {
                    return Err(refused(Why::TooLarge));
                }
                Next::Text(more) if words.is_empty() => words = more,
                Next::Text(more) => words.to_mut().push_str(&more),
                Next::Child(_) => return Err(refused(Why::Damaged)),
                Next::End => return Ok(words),
            }
        }
    }

    /// An attribute with no namespace. Attributes are asked for before the reader steps on.
    pub fn value<'e>(&self, element: &'e Element, name: &str) -> Read<Option<Cow<'e, str>>> {
        attribute(&element.start, |key| key.into_inner() == name)
    }

    /// An attribute of the element's own vocabulary, as each of Word's is.
    pub fn own<'e>(&self, element: &'e Element, name: &str) -> Read<Option<Cow<'e, str>>> {
        self.of(element, element.space, name)
    }

    /// An attribute of this vocabulary.
    pub fn of<'e>(
        &self,
        element: &'e Element,
        space: Space,
        name: &str,
    ) -> Read<Option<Cow<'e, str>>> {
        attribute(&element.start, |key| {
            let (own, local) = self.reader.resolver().resolve_attribute(key);
            local.into_inner() == name && known(own) == space
        })
    }

    /// Whether an element that is a yes or a no, as most of Word's looks are, says yes. It does by
    /// standing there.
    pub fn is_on(&self, element: &Element) -> Read<bool> {
        yes_or_no(self.own(element, "val")?.as_deref()).map(|said| said.unwrap_or(true))
    }

    /// The relationship an attribute names, as `r:id` does.
    pub fn link<'e>(&self, element: &'e Element, name: &str) -> Read<Option<Cow<'e, str>>> {
        self.of(element, Space::LinkIds, name)
    }

    /// A yes-or-no attribute, `false` when it is not there.
    pub fn flag(&self, element: &Element, name: &str) -> Read<bool> {
        yes_or_no(self.value(element, name)?.as_deref()).map(|said| said.unwrap_or(false))
    }

    /// The same of the element's own vocabulary.
    pub fn own_flag(&self, element: &Element, name: &str) -> Read<bool> {
        yes_or_no(self.own(element, name)?.as_deref()).map(|said| said.unwrap_or(false))
    }

    /// A number attribute.
    pub fn number<N: std::str::FromStr>(&self, element: &Element, name: &str) -> Read<Option<N>> {
        parsed(self.value(element, name)?)
    }

    /// A number attribute of the element's own vocabulary.
    pub fn own_number<N: std::str::FromStr>(
        &self,
        element: &Element,
        name: &str,
    ) -> Read<Option<N>> {
        parsed(self.own(element, name)?)
    }
}

fn parsed<N: std::str::FromStr>(value: Option<Cow<'_, str>>) -> Read<Option<N>> {
    match value.map(|value| value.trim().parse()) {
        None => Ok(None),
        Some(Ok(number)) => Ok(Some(number)),
        Some(Err(_)) => Err(refused(Why::Damaged)),
    }
}

fn yes_or_no(value: Option<&str>) -> Read<Option<bool>> {
    match value.map(str::trim) {
        None => Ok(None),
        Some("0" | "false" | "off") => Ok(Some(false)),
        Some("1" | "true" | "on") => Ok(Some(true)),
        Some(_) => Err(refused(Why::Damaged)),
    }
}

/// How many elements of a part are such.
pub fn count(text: &str, program: Program, is_one: impl Fn(&Element) -> bool) -> Read<usize> {
    let mut xml = Xml::new(text, Some(program));
    let mut count = 0;
    let mut depth = 0usize;
    loop {
        match xml.child()? {
            Some(element) => {
                count += usize::from(is_one(&element));
                depth += 1;
            }
            None if depth == 0 => return Ok(count),
            None => depth -= 1,
        }
    }
}

/// The value of the one attribute that is `wanted`. All of them are looked at: an element with one
/// that stands twice, or is broken, is damaged.
fn attribute<'e>(
    start: &'e BytesStart,
    wanted: impl Fn(QName) -> bool,
) -> Read<Option<Cow<'e, str>>> {
    let mut found = None;
    for attribute in start.attributes() {
        let attribute = attribute.map_err(|_| refused(Why::Damaged))?;
        if wanted(attribute.key) {
            let value = attribute.normalized_value(XmlVersion::Implicit1_0);
            found = Some(value.map_err(|_| refused(Why::Damaged))?);
        }
    }
    Ok(found)
}

fn is_only_space(text: &str) -> bool {
    text.chars().all(char::is_whitespace)
}

fn is_utf8(name: &str) -> bool {
    ["utf-8", "utf8", "us-ascii", "ascii"]
        .iter()
        .any(|known| name.eq_ignore_ascii_case(known))
}
