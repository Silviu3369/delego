//! Colours as Office files write them, as far as a reading needs them: whether letters are white,
//! or so close to it that they are not seen on white (ADR-037, 7).

/// Red, green and blue, each from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colour([f64; 3]);

impl Colour {
    pub const BLACK: Colour = Colour([0.0; 3]);
    pub const WHITE: Colour = Colour([1.0; 3]);

    pub fn new(parts: [f64; 3]) -> Colour {
        Colour(parts.map(|part| part.clamp(0.0, 1.0)))
    }

    /// By its parts as a file writes them: six digits, or eight of which the first two say how
    /// clear it is. `None` when they are none.
    pub fn of_parts(text: &str) -> Option<Colour> {
        let text = text.trim();
        if !text.bytes().all(|digit| digit.is_ascii_hexdigit()) || text.len() > 8 {
            return None;
        }
        u32::from_str_radix(text, 16).ok().map(Colour::of_number)
    }

    /// The same, as a number.
    pub fn of_number(parts: u32) -> Colour {
        Colour([16, 8, 0].map(|at| f64::from(parts >> at & 0xFF) / 255.0))
    }

    /// Whether it is not seen on white: each part is 0xF0 or more.
    pub fn is_white(self) -> bool {
        self.0.iter().all(|part| part * 255.0 >= 239.5)
    }

    /// The same colour, lighter or darker: `change` gives its new lightness for its own, from 0,
    /// which is black, to 1, which is white. That is how Office counts all of its shades.
    pub fn with_light(self, change: impl Fn(f64) -> f64) -> Colour {
        let [red, green, blue] = self.0;
        let (most, least) = (red.max(green).max(blue), red.min(green).min(blue));
        let light = (most + least) / 2.0;
        let new = change(light).clamp(0.0, 1.0);
        let room = |light: f64| 1.0 - (2.0 * light - 1.0).abs();
        let much = if room(light) > 0.0 {
            room(new) / room(light)
        } else {
            0.0
        };
        Colour::new(self.0.map(|part| new + (part - light) * much))
    }

    /// With this part of itself, and the rest white.
    pub fn tinted(self, part: f64) -> Colour {
        self.with_light(|light| light * part + (1.0 - part))
    }

    /// With this part of its light.
    pub fn shaded(self, part: f64) -> Colour {
        self.with_light(|light| light * part)
    }

    /// With this much white over it, from 0 to 1.
    pub fn with_white(self, much: f64) -> Colour {
        Colour::new(self.0.map(|part| part + (1.0 - part) * much))
    }

    /// Each part turned into what it lacks.
    pub fn inverted(self) -> Colour {
        Colour(self.0.map(|part| 1.0 - part))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_close_to_white_is_white() {
        for (parts, white) in [
            ("FFFFFF", true),
            ("F0F0F0", true),
            ("EFFFFF", false),
            ("FFFFEF", false),
            ("00FFFFFF", true),
            ("FF000000", false),
            ("4472C4", false),
        ] {
            let colour = Colour::of_parts(parts).expect("a colour");
            assert_eq!(colour.is_white(), white, "{parts}");
        }
        for none in ["", "white", "+FFFFF", "FFFFFFFFF", "FF FF"] {
            assert_eq!(Colour::of_parts(none), None, "{none}");
        }
    }

    #[test]
    fn a_shade_of_a_colour_is_as_office_counts_it() {
        let blue = Colour::of_parts("4472C4").expect("a colour");
        // The lighter 80% and the darker 25% of that blue, as Office 16 writes them beside it.
        let near = |own: Colour, parts: &str| {
            let other = Colour::of_parts(parts).expect("a colour").0;
            let apart = own
                .0
                .iter()
                .zip(other)
                .map(|(one, other)| (one - other).abs());
            apart.fold(0.0, f64::max) < 0.012
        };
        assert!(near(blue.tinted(0.2), "DAE2F3"), "{:?}", blue.tinted(0.2));
        assert!(near(blue.shaded(0.75), "2F5496"), "{:?}", blue.shaded(0.75));
        assert!(Colour::BLACK.tinted(0.0).is_white());
        assert!(!Colour::WHITE.shaded(0.5).is_white());
        assert!(Colour::WHITE.shaded(0.95).is_white());
        assert!(Colour::BLACK.inverted().is_white());
    }
}
