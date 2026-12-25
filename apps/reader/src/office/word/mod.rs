//! Word files (ADR-037, 6 to 8): the paragraphs and the rows of tables a person sees, then the
//! notes, the headers and the footers. No field, link or outside reference is followed.

mod fields;
mod heights;
mod known;
mod lists;
mod outline;
mod page;
mod pages;
mod parts;
mod places;
mod rooms;
mod shapes;
mod sight;
mod story;
mod styles;
mod tables;
mod turns;

use super::leave_out_files;
use super::package::{Link, Package};
use super::theme::Theme;
use super::xml::{Space, Xml, count};
use crate::gathered::{Gathered, one_of};
use crate::office::names::Program;
use crate::seen::Looks;
use crate::{Read, refused};
use delego_domain::reading::{LeftOut, Place, Why, said};
use known::Known;
use lists::Lists;
use page::{Edge, Pages, Paper, Section, sections};
use pages::{Count, Shown};
use sight::{Area, Column};
use std::collections::{BTreeMap, BTreeSet};
use story::{Named, Story};
use styles::Styles;

/// What every story of the file needs.
pub struct File {
    known: Known,
    styles: Styles,
    lists: Lists,
    sections: Vec<Section>,
}

impl File {
    /// The paper of a section.
    pub fn paper(&self, section: usize) -> Paper {
        let section = self.sections.get(section);
        section.map(|section| section.paper).unwrap_or_default()
    }
}

pub fn read(package: &mut Package, main: &str) -> Read<said::Reading> {
    let links = package.links(main)?;
    let text = package.named(main)?;
    let known = read_known(package, &links)?;
    let styles = linked(package, &links, "styles")?.map(|text| Styles::read(&text, &known));
    let lists = linked(package, &links, "numbering")?.map(|text| Lists::read(&text, &known));
    let mut styles = styles.transpose()?.unwrap_or_else(Styles::none);
    let mut lists = lists.transpose()?.unwrap_or_default();
    lists.follow(&styles);
    styles.put_together(&lists);
    let sections = sections(&text, known.margins)?;
    let file = File {
        known,
        styles,
        lists,
        sections,
    };
    let mut gathered = Gathered::default();
    let (named, shown) = read_body(&text, &file, &mut gathered)?;
    drop(text);
    read_notes(package, &links, &file, &named, &mut gathered)?;
    read_edges(package, &links, &file, &shown, &mut gathered)?;
    if let Some(text) = linked(package, &links, "comments")? {
        let comments = count(&text, Program::Word, |element| {
            element.is(Space::Word, "comment")
        })?;
        gathered.leave_out(LeftOut::Comment, comments);
    }
    leave_out_files(&links, &mut gathered);
    Ok(gathered.reading())
}

fn read_known(package: &mut Package, links: &[Link]) -> Read<Known> {
    let mut known = Known::default();
    if let Some(text) = linked(package, links, "theme")? {
        known.theme = Theme::read(&text)?;
    }
    if let Some(text) = linked(package, links, "settings")? {
        known.read_settings(&text)?;
    }
    if let Some(text) = linked(package, links, "fontTable")? {
        known.read_fonts(&text)?;
    }
    Ok(known)
}

/// The part of this kind the document names, when it names one.
fn linked(package: &mut Package, links: &[Link], kind: &str) -> Read<Option<String>> {
    let mut parts = links.iter().filter(|link| link.kind == kind);
    match parts.find_map(|link| link.part.as_deref()) {
        Some(part) => package.named(part).map(Some),
        None => Ok(None),
    }
}

/// Reads the body. Gives the notes it names, and the kinds of pages each section has.
fn read_body(text: &str, file: &File, gathered: &mut Gathered) -> Read<(Named, Vec<Shown>)> {
    let mut story = Story::new(text, file, gathered);
    story.xml.root(Space::Word, "document")?;
    story.is_body = true;
    let mut pages = Count::new(&file.sections);
    let (mut number, mut title) = (0, None);
    while let Some(part) = story.xml.child()? {
        if !part.is(Space::Word, "body") {
            story.other(&part)?;
            continue;
        }
        // Each is given as it is read, so that a long document is not kept twice.
        let mut column = Column::new(Area::OPEN);
        while let Some(child) = story.xml.child()? {
            story.area = story.paper().area();
            let mut blocks = Vec::new();
            story.block(&child, &mut blocks)?;
            for block in blocks {
                let (section, breaks) = (block.section, block.breaks);
                if pages.begins(section, breaks) {
                    column.begin_a_page();
                }
                let top = column.height();
                if !block.is_settled {
                    column.area = file.paper(section).area();
                }
                // Text in a box is no title of what stands after the box.
                let is_in_a_box = block.is_settled;
                for block in story.settle(vec![block], &mut column)? {
                    number += 1;
                    let under = if block.is_title { None } else { title };
                    let place = Place::Paragraph(number, under);
                    let marks = block.looks.marks();
                    story.gathered.add(&block.text, place, marks)?;
                    if block.is_title && !is_in_a_box {
                        title = Some(number);
                    }
                }
                pages.add(section, breaks, column.height() - top);
            }
        }
    }
    story.xml.end()?;
    story.end()?;
    // Read twice by the same steps, the sections are the same ones.
    if story.section + 1 != file.sections.len() {
        return Err(refused(Why::Damaged));
    }
    Ok((story.named, pages.end()))
}

/// The footnotes and then the endnotes, each in the order the text names them.
fn read_notes(
    package: &mut Package,
    links: &[Link],
    file: &File,
    named: &Named,
    gathered: &mut Gathered,
) -> Read<()> {
    let mut before = 0;
    for (part, note, numbers) in [
        ("footnotes", "footnote", &named.footnotes),
        ("endnotes", "endnote", &named.endnotes),
    ] {
        let mut read = BTreeMap::new();
        for link in links.iter().filter(|link| link.kind == part) {
            if let Some(part) = &link.part {
                leave_out_files(&package.links(part)?, gathered);
            }
        }
        if let Some(text) = linked(package, links, part)? {
            let mut story = Story::new(&text, file, gathered);
            story.xml.root(Space::Word, part)?;
            while let Some(element) = story.xml.child()? {
                let kind = story.xml.own(&element, "type")?;
                let is_a_note = matches!(kind.as_deref(), None | Some("normal"));
                // Also the line that sets the notes apart from the text.
                if !element.is(Space::Word, note) || !is_a_note {
                    story.other(&element)?;
                    continue;
                }
                let id = story.xml.own(&element, "id")?.unwrap_or_default();
                let id: i64 = id.trim().parse().map_err(|_| refused(Why::Damaged))?;
                if let Some(note) = numbers.get(&id).filter(|note| note.is_seen) {
                    story.section = note.section;
                    let area = story.paper().area();
                    if read
                        .insert(note.number, one_block(&mut story, area)?)
                        .is_some()
                    {
                        return Err(refused(Why::Damaged));
                    }
                } else {
                    // No text a person sees names it, so no page shows it.
                    story.other(&element)?;
                    let named = numbers.get(&id).map(|note| read.insert(note.number, None));
                    if named.flatten().is_some() {
                        return Err(refused(Why::Damaged));
                    }
                }
            }
            story.xml.end()?;
        }
        if read.len() != numbers.len() {
            return Err(refused(Why::Damaged));
        }
        for (number, block) in read {
            if let Some((text, looks)) = block {
                gathered.add(&text, Place::Footnote(before + number), looks.marks())?;
            }
        }
        before += u32::try_from(numbers.len()).unwrap_or(u32::MAX);
    }
    Ok(())
}

/// The whole of a note, a header or a footer, with a line for each paragraph.
fn one_block(story: &mut Story, area: Area) -> Read<Option<(String, Looks)>> {
    story.area = area;
    let mut blocks = Vec::new();
    story.blocks(&mut blocks)?;
    story.end()?;
    let blocks = story.settle(blocks, &mut Column::new(story.area))?;
    let mut looks = Looks::default();
    let mut lines = Vec::new();
    for block in &blocks {
        looks = looks.with(block.looks);
        lines.push(block.text.trim());
    }
    Ok((!lines.is_empty()).then(|| (lines.join("\n"), looks)))
}

/// Each header, and then each footer, that some page shows, once for each different text.
fn read_edges(
    package: &mut Package,
    links: &[Link],
    file: &File,
    shown: &[Shown],
    gathered: &mut Gathered,
) -> Read<()> {
    let even_are_other = match linked(package, links, "settings")? {
        Some(text) => even_pages_are_other(&text)?,
        None => false,
    };
    for (edge, kind, root) in [
        (Edge::Header, "header", "hdr"),
        (Edge::Footer, "footer", "ftr"),
    ] {
        let mut texts: Vec<(String, Looks)> = Vec::new();
        let mut read = BTreeSet::new();
        let of_this_kind = links.iter().filter(|link| link.kind == kind);
        let by_id: BTreeMap<&str, &Link> =
            of_this_kind.rev().map(|link| (&*link.id, link)).collect();
        for (id, section) in shown_edges(&file.sections, shown, edge, even_are_other) {
            let link = by_id.get(id);
            let part = link.and_then(|link| link.part.as_deref());
            let part = part.ok_or(refused(Why::Damaged))?;
            if !read.insert(part) {
                continue;
            }
            let text = package.named(part)?;
            let mut story = Story::new(&text, file, gathered);
            story.xml.root(Space::Word, root)?;
            story.section = section;
            story.fields.is_in_an_edge = true;
            let area = story.paper().edge(edge);
            let block = one_block(&mut story, area)?;
            story.xml.end()?;
            if let Some((text, looks)) = block
                && !texts.iter().any(|(other, _)| *other == text)
            {
                texts.push((text, looks));
            }
        }
        for (number, (text, looks)) in (1..).zip(texts) {
            let place = match edge {
                Edge::Header => Place::Header(number),
                Edge::Footer => Place::Footer(number),
            };
            gathered.add(&text, place, looks.marks())?;
        }
        let all = links.iter().filter(|link| link.kind == kind);
        for part in all.filter_map(|link| link.part.as_deref()) {
            leave_out_files(&package.links(part)?, gathered);
            if read.insert(part) {
                let text = package.named(part)?;
                let mut story = Story::new(&text, file, gathered);
                story.xml.root(Space::Word, root)?;
                let holds = story.holds_letters()?;
                gathered.leave_out(LeftOut::HiddenText, one_of(holds));
            }
        }
    }
    Ok(())
}

/// The headers, or the footers, some page shows, in the order of the sections, each with the first
/// that shows it. A section that names none for some of its pages has the one of the section before
/// it.
fn shown_edges<'s>(
    sections: &'s [Section],
    shown: &[Shown],
    edge: Edge,
    even_are_other: bool,
) -> Vec<(&'s str, usize)> {
    let mut has: BTreeMap<Pages, &str> = BTreeMap::new();
    let mut edges = Vec::new();
    let mut met = BTreeSet::new();
    for (at, (section, shown)) in sections.iter().zip(shown).enumerate() {
        for (_, pages, id) in section.edges.iter().filter(|(own, _, _)| *own == edge) {
            has.insert(*pages, id);
        }
        for (pages, id) in &has {
            let is_shown = match pages {
                Pages::First => shown.first,
                Pages::All => shown.odd || shown.even && !even_are_other,
                Pages::Even => shown.even && even_are_other,
            };
            if is_shown && met.insert(*id) {
                edges.push((*id, at));
            }
        }
    }
    edges
}

fn even_pages_are_other(settings: &str) -> Read<bool> {
    let mut xml = Xml::new(settings, Some(Program::Word));
    xml.root(Space::Word, "settings")?;
    let mut other = false;
    while let Some(setting) = xml.child()? {
        if setting.is(Space::Word, "evenAndOddHeaders") {
            other = xml.is_on(&setting)?;
        }
        xml.skip()?;
    }
    xml.end()?;
    Ok(other)
}
