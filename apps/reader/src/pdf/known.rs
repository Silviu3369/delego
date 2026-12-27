//! The letters of a font that is not in the file (M10 T10.6; ADR-037, 8). Every program draws it in
//! shapes of its own, by the encoding the file names. The list of letters that a file may have
//! besides is not drawn by anyone, so it may not say something else.
//!
//! The library knows the names of all signs, but tells the letter of the list where there is one.
//! So it is asked with a file of one page that has the same font without its list.

use super::frame::File;
use super::tokens::{Dict, Value, damaged};
use super::unreadable;
use crate::Read;
use hayro_interpret::font::GlyphRun;
use hayro_interpret::hayro_cmap::BfString;
use hayro_interpret::hayro_syntax::Pdf;
use hayro_interpret::kurbo::{Affine, BezPath, Rect};
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, SoftMask, interpret_page,
};
use std::fmt::Write as _;

/// What each code of a font shows. `None` where its encoding names nothing.
pub fn letters_of(file: &File, dict: &Dict) -> Read<Vec<Option<String>>> {
    let mut font = String::from("/Type /Font");
    for part in ["Subtype", "BaseFont"] {
        if let Some(name) = file.get(dict, part)?.name() {
            let _ = write!(font, " /{part} {}", written(name));
        }
    }
    let encoding = file.get(dict, "Encoding")?;
    let _ = match (encoding.name(), encoding.dict()) {
        (Some(name), _) => write!(font, " /Encoding {}", written(name)),
        (_, Some(own)) => write!(font, " /Encoding << {} >>", changes(file, own)?),
        _ => Ok(()),
    };
    let codes: String = (0..=255).map(|code| format!("{code:02x}")).collect();
    let content = format!("BT /F 1 Tf <{codes}> Tj ET");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Contents 4 0 R /Resources << /Font << /F 5 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        format!("<< {font} >>"),
    ];
    let library = Pdf::new(whole(&objects)).map_err(|_| unreadable())?;
    let page = library.pages().first().ok_or_else(unreadable)?;
    let cache = InterpreterCache::new();
    let nowhere = Rect::new(0.0, 0.0, 9.0, 9.0);
    let settings = InterpreterSettings::default();
    let mut context = Context::new(Affine::IDENTITY, nowhere, &cache, page.xref(), settings);
    let mut letters = Letters(Vec::new());
    interpret_page(page, &mut context, &mut letters);
    match letters.0.len() {
        256 => Ok(letters.0),
        _ => Err(unreadable()),
    }
}

/// What an encoding of the file's own is made of.
fn changes(file: &File, own: &Dict) -> Read<String> {
    let mut text = String::new();
    if let Some(name) = file.get(own, "BaseEncoding")?.name() {
        let _ = write!(text, "/BaseEncoding {} ", written(name));
    }
    text.push_str("/Differences [");
    let changes = file.get(own, "Differences")?;
    for change in changes.list().unwrap_or_default() {
        let _ = match file.at(change)? {
            Value::Name(name) => write!(text, " {}", written(&name)),
            number => write!(text, " {}", number.count().ok_or_else(damaged)?),
        };
    }
    text.push(']');
    Ok(text)
}

/// A name, each byte of it by its number.
fn written(name: &[u8]) -> String {
    name.iter().fold(String::from("/"), |mut text, byte| {
        let _ = write!(text, "#{byte:02x}");
        text
    })
}

fn whole(objects: &[String]) -> Vec<u8> {
    let mut out = String::from("%PDF-1.7\n");
    let mut table = String::from("0000000000 65535 f \n");
    for (nth, object) in objects.iter().enumerate() {
        let _ = writeln!(table, "{:010} 00000 n ", out.len());
        let _ = write!(out, "{} 0 obj\n{object}\nendobj\n", nth + 1);
    }
    let (at, size) = (out.len(), objects.len() + 1);
    let _ = write!(
        out,
        "xref\n0 {size}\n{table}trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{at}\n%%EOF\n"
    );
    out.into_bytes()
}

/// Whether what a file says of a code is what is drawn for it. Signs that look alike are one: many
/// programs say a hyphen for a minus.
pub fn is_shown(said: &str, shown: Option<&str>) -> bool {
    let is_blank = |text: &str| text.chars().all(delego_domain::text::is_blank);
    match shown {
        Some(shown) => said.chars().map(plain).eq(shown.chars().map(plain)),
        None => is_blank(said),
    }
}

fn plain(letter: char) -> char {
    match letter {
        _ if delego_domain::text::is_blank(letter) => ' ',
        '\u{AD}' | '\u{2010}' | '\u{2011}' | '\u{2212}' => '-',
        '’' | '‘' | '`' | '\u{2B9}' | '\u{2BC}' | '′' => '\'',
        '“' | '”' | '″' => '"',
        '\u{B5}' => '\u{3BC}',
        '\u{2126}' => '\u{3A9}',
        '\u{2206}' => '\u{394}',
        '\u{2044}' | '\u{2215}' => '/',
        '\u{2219}' | '\u{22C5}' => '\u{B7}',
        letter => letter,
    }
}

/// Notes the letters of the one text it is given.
struct Letters(Vec<Option<String>>);

impl<'a> Device<'a> for Letters {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, _: DrawProps<'a>, _: &DrawMode) {
        self.0.extend(run.glyphs().iter().map(|glyph| {
            glyph.as_unicode().map(|letters| match letters {
                BfString::Char(letter) => letter.to_string(),
                BfString::String(text) => text,
            })
        }));
    }

    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}
