//! What the numbers of a page's colours mean (M10 T10.6).
//!
//! A program that finds a fault in the space of a colour stops drawing the page there, and the PDF
//! library goes on in the colour it had. So a space is taken when it is written as the format says,
//! part by part, and not otherwise.

use super::frame::File;
use super::functions::{Functions, all_numbers};
use super::profiles::{self, darkness};
use super::tokens::{Dict, Id, Value, damaged};
use super::unreadable;
use crate::Read;
use std::collections::{HashMap, HashSet};

/// How deep spaces may stand in one another.
const MAX_DEPTH: usize = 8;
/// The most inks one colour may be mixed of. The format has 32, and not all programs do.
const MAX_INKS: usize = 9;
/// The most colours that are kept in mind, so as not to mix them twice.
const MAX_KEPT: usize = 10_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Grey, light or the inks of a printer, or as a profile says them.
    Plain,
    /// Lightness, and two numbers for the colour.
    Lab,
    /// Inks that have a name.
    Inks,
    /// The colours of a list, up to this one.
    Listed(usize),
    /// Patterns, which may be coloured by as many numbers as the space has parts.
    Pattern,
}

#[derive(Clone, Copy, Debug)]
pub struct Space {
    pub kind: Kind,
    /// How many numbers say one colour.
    pub parts: usize,
    /// Whether anything is drawn in it. There is an ink called `None`.
    pub has_ink: bool,
    /// How a colour of inks is mixed, by its number in `Spaces`.
    mix: Option<usize>,
}

/// How the colours of inks are mixed out of those a screen has.
struct Mix {
    function: Value,
    /// How far apart two colours may be that are still about the same. The tints of real inks stay
    /// well below it.
    near: f64,
}

impl Space {
    pub const GREY: Space = Space::plain(1);
    pub const LIGHT: Space = Space::plain(3);
    pub const PRINT: Space = Space::plain(4);

    const fn plain(parts: usize) -> Space {
        Space {
            kind: Kind::Plain,
            parts,
            has_ink: true,
            mix: None,
        }
    }
}

/// A space that needs nothing but its name.
fn by_name(name: &[u8]) -> Option<Space> {
    Some(match name {
        b"DeviceGray" => Space::GREY,
        b"DeviceRGB" => Space::LIGHT,
        b"DeviceCMYK" => Space::PRINT,
        b"Pattern" => Space {
            kind: Kind::Pattern,
            ..Space::plain(0)
        },
        _ => return None,
    })
}

#[derive(Default)]
pub struct Spaces {
    pub functions: Functions,
    known: HashMap<Id, Space>,
    mixes: Vec<Mix>,
    /// Colours that all programs mix alike: how, and of which numbers.
    sure: HashSet<(usize, Vec<u64>)>,
    /// Profiles that are plain ones, for so many numbers.
    profiles: HashSet<(Id, usize)>,
}

impl Spaces {
    /// The space that an instruction names.
    pub fn named(&mut self, file: &File, name: &[u8], names: &Dict) -> Read<Space> {
        match by_name(name) {
            Some(space) => Ok(space),
            None => self.of(file, names.get(name)),
        }
    }

    pub fn of(&mut self, file: &File, space: &Value) -> Read<Space> {
        self.within(file, space, 0)
    }

    fn within(&mut self, file: &File, space: &Value, depth: usize) -> Read<Space> {
        if let Value::Link(id) = space
            && let Some(known) = self.known.get(id)
        {
            return Ok(*known);
        }
        if depth > MAX_DEPTH {
            return Err(damaged());
        }
        let own = match file.at(space)? {
            Value::Name(name) => by_name(&name).ok_or_else(damaged)?,
            Value::List(list) => self.listed(file, &list, depth)?,
            _ => return Err(damaged()),
        };
        if let Value::Link(id) = space {
            self.known.insert(*id, own);
        }
        Ok(own)
    }

    fn listed(&mut self, file: &File, list: &[Value], depth: usize) -> Read<Space> {
        self.functions.spend(10 + list.len())?;
        let kind = file.at(list.first().ok_or_else(damaged)?)?;
        let kind = kind.name().ok_or_else(damaged)?;
        match (kind, &list[1..]) {
            (name, []) => by_name(name).ok_or_else(damaged),
            (b"CalGray", [about]) => {
                calibrated(file, about, 1)?;
                Ok(Space::GREY)
            }
            (b"CalRGB", [about]) => {
                calibrated(file, about, 3)?;
                Ok(Space::LIGHT)
            }
            (b"Lab", [about]) => {
                let about = file.at(about)?;
                let Value::Dict(about) = &about else {
                    return Err(damaged());
                };
                white(file, about)?;
                let range = file.get(about, "Range")?;
                if !range.is_nothing() {
                    let range = all_numbers(file, &range)?;
                    let &[a, b, c, d] = &range[..] else {
                        return Err(damaged());
                    };
                    if a > b || c > d {
                        return Err(damaged());
                    }
                }
                Ok(Space {
                    kind: Kind::Lab,
                    ..Space::LIGHT
                })
            }
            (b"ICCBased", [profile]) => self.profiled(file, profile, depth),
            (b"Indexed", [base, last, colours]) => {
                let base = self.within(file, base, depth + 1)?;
                let last = file.at(last)?.whole().filter(|last| *last <= 255);
                let last = last.ok_or_else(damaged)?;
                if matches!(base.kind, Kind::Listed(_) | Kind::Pattern) {
                    return Err(damaged());
                }
                let size = (last + 1) * base.parts;
                let colours = match file.at(colours)? {
                    Value::Text(colours) => colours.get(..size).map(<[u8]>::to_vec),
                    Value::Stream(colours) => file.data(&colours)?.get(..size).map(<[u8]>::to_vec),
                    _ => return Err(damaged()),
                };
                let colours = colours.ok_or_else(damaged)?;
                let are_sure = colours.chunks(base.parts).all(|colour| {
                    let numbers: Vec<f64> =
                        colour.iter().map(|byte| f64::from(*byte) / 255.0).collect();
                    self.is_sure(file, base, &numbers).is_ok()
                });
                Ok(Space {
                    kind: Kind::Listed(last),
                    parts: 1,
                    // Pictures may have such colours, though one of them is in doubt.
                    mix: base.mix.filter(|_| !are_sure),
                    ..base
                })
            }
            (b"Separation", [ink, alternate, function]) => {
                let ink = file.at(ink)?;
                let ink = ink.name().ok_or_else(damaged)?;
                let (mixed, mix) = self.mixed(file, 1, alternate, function, depth)?;
                if ink == b"All" {
                    self.is_all_inks(file, mixed, function)?;
                }
                Ok(Space {
                    kind: Kind::Inks,
                    parts: 1,
                    has_ink: ink != b"None",
                    mix: Some(mix),
                })
            }
            (b"DeviceN", [inks, alternate, function, about @ ..]) if about.len() <= 1 => {
                self.of_inks(file, [inks, alternate, function], about.first(), depth)
            }
            (b"Pattern", [base]) => {
                let base = self.within(file, base, depth + 1)?;
                if base.kind == Kind::Pattern {
                    return Err(damaged());
                }
                Ok(Space {
                    kind: Kind::Pattern,
                    ..base
                })
            }
            _ => Err(damaged()),
        }
    }

    /// Several inks at once.
    fn of_inks(
        &mut self,
        file: &File,
        [inks, alternate, function]: [&Value; 3],
        about: Option<&Value>,
        depth: usize,
    ) -> Read<Space> {
        let inks = file.at(inks)?;
        let inks = inks.list().ok_or_else(damaged)?;
        if !(1..=MAX_INKS).contains(&inks.len()) {
            return Err(damaged());
        }
        let mut has_ink = false;
        for ink in inks {
            let ink = file.at(ink)?;
            match ink.name().ok_or_else(damaged)? {
                b"None" => {}
                // Of this one alone programs know what to make.
                b"All" => return Err(unreadable()),
                _ => has_ink = true,
            }
        }
        let (_, mix) = self.mixed(file, inks.len(), alternate, function, depth)?;
        if let Some(about) = about {
            let about = file.at(about)?;
            let Value::Dict(about) = &about else {
                return Err(damaged());
            };
            let inks = file.get(about, "Colorants")?;
            if !matches!(inks, Value::Nothing | Value::Dict(_)) {
                return Err(damaged());
            }
        }
        Ok(Space {
            kind: Kind::Inks,
            parts: inks.len(),
            has_ink,
            mix: Some(mix),
        })
    }

    /// The space in which inks are shown that a screen does not have, and the function that says
    /// how.
    fn mixed(
        &mut self,
        file: &File,
        inks: usize,
        alternate: &Value,
        function: &Value,
        depth: usize,
    ) -> Read<(Space, usize)> {
        let alternate = self.within(file, alternate, depth + 1)?;
        let own = self.functions.of(file, function)?;
        let is_whole = matches!(alternate.kind, Kind::Plain | Kind::Lab)
            && own.takes.len() == inks
            && own.gives.len() == alternate.parts
            && !own.has_gap;
        is_whole.then_some(()).ok_or_else(damaged)?;
        self.mixes.push(Mix {
            function: function.clone(),
            near: if alternate.kind == Kind::Lab {
                3.0
            } else {
                0.03
            },
        });
        Ok((alternate, self.mixes.len() - 1))
    }

    /// Whether all programs mix about the same colour of these numbers. The PDF library may mix
    /// another one, so black in every program would be read as white, or white as black.
    pub fn is_sure(&mut self, file: &File, space: Space, numbers: &[f64]) -> Read<()> {
        let Some(mix) = space.mix else {
            return Ok(());
        };
        if matches!(space.kind, Kind::Listed(_)) {
            return Err(unreadable());
        }
        let colour = (mix, numbers.iter().map(|one| one.to_bits()).collect());
        if self.sure.contains(&colour) {
            return Ok(());
        }
        let Mix { function, near } = &self.mixes[mix];
        let gives = self.functions.at(file, function, numbers)?;
        if gives.iter().any(|own| own.width() > *near) {
            return Err(unreadable());
        }
        if self.sure.len() < MAX_KEPT {
            self.sure.insert(colour);
        }
        Ok(())
    }

    /// The colour that a space begins with, before one is said.
    pub fn begins(&mut self, file: &File, space: Space) -> Read<()> {
        match space.kind {
            Kind::Pattern => Ok(()),
            _ => self.is_sure(file, space, &vec![1.0; space.parts]),
        }
    }

    /// The ink called `All` is all inks of the printer: no ink is white, and all of it is black.
    /// Some programs show it so, others as its function says. It must say about the same.
    fn is_all_inks(&mut self, file: &File, alternate: Space, function: &Value) -> Read<()> {
        let mut dark = |ink: f64| {
            let colour = self.functions.at(file, function, &[ink])?;
            let colour: Vec<f64> = colour.iter().map(|own| own.from).collect();
            Ok(match (alternate.kind, &colour[..]) {
                (Kind::Lab, [light, ..]) => 1.0 - light / 100.0,
                (_, colour) => darkness(colour),
            })
        };
        match dark(0.0)? < 0.1 && dark(1.0)? > 0.5 {
            true => Ok(()),
            false => Err(unreadable()),
        }
    }

    /// A space that a colour profile describes.
    fn profiled(&mut self, file: &File, profile: &Value, depth: usize) -> Read<Space> {
        let Value::Stream(profile) = file.at(profile)? else {
            return Err(damaged());
        };
        let parts = file.get(&profile.dict, "N")?.whole();
        let own = match parts {
            Some(1) => Space::GREY,
            Some(3) => Space::LIGHT,
            Some(4) => Space::PRINT,
            _ => return Err(damaged()),
        };
        if self.profiles.contains(&(profile.id, own.parts)) {
            return Ok(own);
        }
        let alternate = profile.dict.get(b"Alternate");
        if !alternate.is_nothing() {
            let alternate = self.within(file, alternate, depth + 1)?;
            if alternate.kind != Kind::Plain || alternate.parts != own.parts {
                return Err(damaged());
            }
        }
        let range = file.get(&profile.dict, "Range")?;
        if !range.is_nothing() && all_numbers(file, &range)? != [0.0, 1.0].repeat(own.parts) {
            return Err(damaged());
        }
        let data = file.data(&profile)?;
        self.functions.spend(data.len())?;
        if !profiles::is_plain(&data, own.parts) {
            return Err(damaged());
        }
        self.profiles.insert((profile.id, own.parts));
        Ok(own)
    }

    /// What a stream says that grey, light and the inks of a printer are, all the time. The PDF
    /// library does not follow it, so these must be about what they are without it.
    pub fn defaults(&mut self, file: &File, names: &Dict) -> Read<()> {
        for (name, parts) in [("DefaultGray", 1), ("DefaultRGB", 3), ("DefaultCMYK", 4)] {
            let default = names.get(name.as_bytes());
            if file.at(default)?.is_nothing() {
                continue;
            }
            let default = self.of(file, default)?;
            if default.kind != Kind::Plain || default.parts != parts {
                return Err(unreadable());
            }
        }
        Ok(())
    }
}

/// The white of a space, which must be a white.
fn white(file: &File, about: &Dict) -> Read<[f64; 3]> {
    let white = all_numbers(file, &file.get(about, "WhitePoint")?)?;
    let black = file.get(about, "BlackPoint")?;
    let is_black = match black.is_nothing() {
        true => true,
        false => {
            let black = all_numbers(file, &black)?;
            black.len() == 3 && black.iter().all(|part| (0.0..0.2).contains(part))
        }
    };
    let &[x, y, z] = &white[..] else {
        return Err(damaged());
    };
    let is_white = y == 1.0 && (0.8..1.3).contains(&x) && (0.2..1.6).contains(&z);
    (is_black && is_white)
        .then_some([x, y, z])
        .ok_or_else(damaged)
}

/// Grey or light as it was measured: how its numbers grow, and which red, green and blue it has.
fn calibrated(file: &File, about: &Value, parts: usize) -> Read<()> {
    let about = file.at(about)?;
    let Value::Dict(about) = &about else {
        return Err(damaged());
    };
    let white = white(file, about)?;
    let raise = match file.get(about, "Gamma")? {
        Value::Nothing => vec![1.0; parts],
        one if parts == 1 => vec![one.number().ok_or_else(damaged)?],
        list => all_numbers(file, &list)?,
    };
    let is_usual = raise.len() == parts
        && raise
            .iter()
            .all(|one| *one > 0.0 && profiles::is_usual(&profiles::raised(*one)));
    let matrix = file.get(about, "Matrix")?;
    let has_lights = match matrix.is_nothing() || parts == 1 {
        true => true,
        false => {
            let matrix = all_numbers(file, &matrix)?;
            let lights = matrix.as_chunks::<3>().0;
            let lights: Option<&[[f64; 3]; 3]> = lights.try_into().ok();
            matrix.len() == 9
                && matrix.iter().all(|part| *part >= 0.0)
                && lights.is_some_and(|lights| profiles::make_white(lights, white))
        }
    };
    (is_usual && has_lights).then_some(()).ok_or_else(damaged)
}
