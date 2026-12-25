//! How shapes are turned and mirrored, alone and in groups, and where their text comes to stand
//! with that. Asked of Word 16 (`docs/sources.md`).

use super::places::Stand;

/// How something is turned: by so many degrees to the right, after its left and its right changed
/// places when it is mirrored. Upside down is that and a half turn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Turn {
    pub degrees: f64,
    pub is_mirrored: bool,
}

impl Turn {
    /// As a shape says it: which of its sides change places, across and down, and how far it is
    /// turned after that.
    pub fn new(degrees: f64, [across, down]: [bool; 2]) -> Turn {
        Turn {
            degrees: degrees + if down { 180.0 } else { 0.0 },
            is_mirrored: across != down,
        }
    }

    /// How something turned like this stands inside something turned like `outer`: a mirror turns
    /// it the other way.
    pub fn inside(self, outer: Turn) -> Turn {
        let own = if outer.is_mirrored {
            -self.degrees
        } else {
            self.degrees
        };
        Turn {
            degrees: outer.degrees + own,
            is_mirrored: outer.is_mirrored != self.is_mirrored,
        }
    }

    /// Where something comes to stand that is so far across and down from the middle of this.
    pub fn moves(self, [across, down]: [f64; 2]) -> [f64; 2] {
        turned(
            [if self.is_mirrored { -across } else { across }, down],
            self.degrees,
        )
    }
}

/// The nearest whole number of quarters to the right, and how many degrees more or less it is.
pub fn quarters(degrees: f64) -> (u32, f64) {
    let quarters = (degrees / 90.0).round();
    let more = degrees - quarters * 90.0;
    // Less than that moves nothing out of sight.
    let more = if more.abs() < 0.2 { 0.0 } else { more };
    (quarters.rem_euclid(4.0) as u32, more)
}

fn turned([across, down]: [f64; 2], degrees: f64) -> [f64; 2] {
    let (quarters, more) = quarters(degrees);
    let [across, down] = match quarters {
        1 => [-down, across],
        2 => [-across, -down],
        3 => [down, -across],
        _ => [across, down],
    };
    let (sin, cos) = more.to_radians().sin_cos();
    [across * cos - down * sin, across * sin + down * cos]
}

/// The room on the page something takes that is turned about this point, from edge to edge.
pub fn around(stands: [Stand; 2], degrees: f64, [x, y]: [f64; 2]) -> [Stand; 2] {
    let ([Some(left), Some(top)], [Some(wide), Some(high)]) =
        (stands.map(Stand::at), stands.map(|stand| stand.size))
    else {
        return stands;
    };
    if quarters(degrees) == (0, 0.0) {
        return stands;
    }
    let [across, down] = turned([left + wide / 2.0 - x, top + high / 2.0 - y], degrees);
    let [one, other] = [[wide, 0.0], [0.0, high]].map(|side| turned(side, degrees));
    let [wide, high] = [0, 1].map(|way| one[way].abs() + other[way].abs());
    let [mut beside, mut below] = stands;
    (beside.at, beside.aligned, beside.size) = (Some(x + across - wide / 2.0), None, Some(wide));
    (below.at, below.aligned, below.size) = (Some(y + down - high / 2.0), None, Some(high));
    [beside, below]
}

/// Where on its page text stands whose lines run neither across it nor down it.
#[derive(Clone, Copy, Debug)]
pub struct Tilt {
    /// Where its first line begins, and which way it runs.
    begins: [f64; 2],
    degrees: f64,
    /// Where the page begins and ends, counted as that is.
    page: [[f64; 2]; 2],
}

impl Tilt {
    /// Text whose room stands so before the turn, about this point. `page` is where the page begins
    /// and ends across and down, counted as they are. Its lines are turned in that room by so many
    /// quarters.
    pub fn new(
        room: [Stand; 2],
        lines_turn: u32,
        degrees: f64,
        about: [f64; 2],
        page: [[f64; 2]; 2],
    ) -> Option<Tilt> {
        let [left, top] = room.map(Stand::at);
        let [wide, high] = room.map(|stand| stand.size.unwrap_or(0.0));
        let (left, top) = (left? - about[0], top? - about[1]);
        // Lines that go down begin at the right end, and those that go up at the lower one.
        let corner = match lines_turn % 4 {
            1 => [left + wide, top],
            3 => [left, top + high],
            _ => [left, top],
        };
        let [across, down] = turned(corner, degrees);
        Some(Tilt {
            begins: [about[0] + across, about[1] + down],
            degrees: degrees + f64::from(lines_turn) * 90.0,
            page,
        })
    }

    /// How much is on the page of what stands so far along the lines and down from the first, as a
    /// share of it.
    pub fn shows(&self, [from, to]: [f64; 2], [top, bottom]: [f64; 2]) -> f64 {
        // Looked at in so many places each way.
        const LONG: u32 = 24;
        const HIGH: u32 = 8;
        let at = |[from, to]: [f64; 2], n: u32, of: u32| {
            from + (to - from) * (f64::from(n) + 0.5) / f64::from(of)
        };
        let mut seen = 0;
        for n in 0..LONG * HIGH {
            let along = at([from, to], n % LONG, LONG);
            let down = at([top, bottom], n / LONG, HIGH);
            let moved = turned([along, down], self.degrees);
            let is_on = |way: usize| {
                let [first, last] = self.page[way];
                (first..=last).contains(&(self.begins[way] + moved[way]))
            };
            seen += u32::from(is_on(0) && is_on(1));
        }
        f64::from(seen) / f64::from(LONG * HIGH)
    }
}
