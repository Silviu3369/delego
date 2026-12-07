//! When a routine fires (M5 T5.9; architecture.md §14). Pure: no clock, no storage, no system
//! time zone. Core's scheduler (`routines`) asks it which scheduled instants came due and what
//! each one becomes.
//!
//! Invariants:
//! - A trigger is a local time of day, every day or on one weekday, in an IANA time zone the
//!   routine names (the database embedded in `jiff`). Instants are UTC milliseconds.
//! - A local time that does not exist (a spring-forward gap) fires once, at the time after the
//!   gap; a local time that occurs twice (a fall-back fold) fires once, at the earlier one
//!   (`jiff`'s `compatible`, recorded at T5.0 in `sources.md`). So every day has at most one
//!   instant for a trigger.
//! - Of the instants that came due together, only the latest can create a task: the earlier ones
//!   were missed. The latest is on time within [`GRACE_MS`]; later than that it was missed too,
//!   unless the routine asked to run its latest missed firing once (no hidden catch-up).

use jiff::Timestamp;
use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;
use serde_json::{Value, json};

/// How late a firing may be seen and still be on time: Core ticks every second, so only a
/// stopped or sleeping PC makes it later.
pub const GRACE_MS: i64 = 10 * 60 * 1000;

/// The longest stretch of time one look covers, in days. A PC off for longer than that records
/// the missed firings of the last [`MAX_DAYS`] days only.
pub const MAX_DAYS: i64 = 400;

const DAY_MS: i64 = 86_400_000;

/// How often a trigger falls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Every {
    Day,
    Week(Weekday),
}

/// A local time of day, every day or on one weekday.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trigger {
    pub every: Every,
    pub hour: i8,
    pub minute: i8,
}

const WEEKDAYS: [(&str, Weekday); 7] = [
    ("monday", Weekday::Monday),
    ("tuesday", Weekday::Tuesday),
    ("wednesday", Weekday::Wednesday),
    ("thursday", Weekday::Thursday),
    ("friday", Weekday::Friday),
    ("saturday", Weekday::Saturday),
    ("sunday", Weekday::Sunday),
];

/// `HH:MM`, two digits each, 00:00 to 23:59.
fn parse_at(text: &str) -> Result<(i8, i8), String> {
    let wrong = || format!("`at` is a local time `HH:MM` (00:00 to 23:59), not `{text}`");
    let (hours, minutes) = text.split_once(':').ok_or_else(wrong)?;
    if hours.len() != 2
        || minutes.len() != 2
        || !hours
            .bytes()
            .chain(minutes.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return Err(wrong());
    }
    let hour: i8 = hours.parse().map_err(|_| wrong())?;
    let minute: i8 = minutes.parse().map_err(|_| wrong())?;
    if hour > 23 || minute > 59 {
        return Err(wrong());
    }
    Ok((hour, minute))
}

impl Trigger {
    /// The form clients send and the ledger stores: `{"every": "day", "at": "09:00"}` or
    /// `{"every": "week", "on": "monday", "at": "09:00"}`. Nothing else is accepted.
    pub fn parse(value: &Value) -> Result<Trigger, String> {
        let fields = value
            .as_object()
            .ok_or("a trigger is an object: `every`, `at` and, weekly, `on`")?;
        if let Some(extra) = fields
            .keys()
            .find(|key| !["every", "on", "at"].contains(&key.as_str()))
        {
            return Err(format!("a trigger has no field `{extra}`"));
        }
        let text = |name: &str| fields.get(name).and_then(Value::as_str);
        let (hour, minute) = parse_at(text("at").ok_or("a trigger names its time `at`")?)?;
        let every = match (text("every"), text("on")) {
            (Some("day"), None) => Every::Day,
            (Some("day"), Some(_)) => return Err("a daily trigger names no weekday".to_string()),
            (Some("week"), Some(day)) => {
                let (_, weekday) =
                    WEEKDAYS
                        .iter()
                        .find(|(name, _)| *name == day)
                        .ok_or_else(|| {
                            format!("`on` is a weekday in English, lower case, not `{day}`")
                        })?;
                Every::Week(*weekday)
            }
            (Some("week"), None) => {
                return Err("a weekly trigger names its weekday `on`".to_string());
            }
            _ => return Err("`every` is `day` or `week`".to_string()),
        };
        Ok(Trigger {
            every,
            hour,
            minute,
        })
    }

    /// The stored form, as [`Trigger::parse`] reads it.
    pub fn to_json(self) -> Value {
        let at = format!("{:02}:{:02}", self.hour, self.minute);
        match self.every {
            Every::Day => json!({"every": "day", "at": at}),
            Every::Week(weekday) => {
                let name = WEEKDAYS
                    .iter()
                    .find(|(_, day)| *day == weekday)
                    .map_or("monday", |(name, _)| name);
                json!({"every": "week", "on": name, "at": at})
            }
        }
    }

    fn falls_on(self, date: Date) -> bool {
        match self.every {
            Every::Day => true,
            Every::Week(weekday) => date.weekday() == weekday,
        }
    }
}

/// A time zone of the embedded IANA database, with the name it is stored under (the database's
/// own spelling of the name the person gave).
pub fn zone(name: &str) -> Result<(TimeZone, String), String> {
    let unknown =
        || format!("`{name}` is not a time zone of the IANA database (as `Europe/Brussels`)");
    if name.trim().is_empty() || name.len() > 64 {
        return Err(unknown());
    }
    let zone = TimeZone::get(name).map_err(|_| unknown())?;
    let stored = zone.iana_name().unwrap_or(name).to_string();
    Ok((zone, stored))
}

fn timestamp(ms: i64) -> Result<Timestamp, String> {
    Timestamp::from_millisecond(ms).map_err(|error| format!("instant {ms}: {error}"))
}

/// The instant `trigger` falls at on local `date` in `zone`, if it falls on that date.
fn instant_on(trigger: Trigger, zone: &TimeZone, date: Date) -> Result<Option<i64>, String> {
    if !trigger.falls_on(date) {
        return Ok(None);
    }
    let local = date.at(trigger.hour, trigger.minute, 0, 0);
    let instant = zone
        .to_ambiguous_timestamp(local)
        .compatible()
        .map_err(|error| format!("{local}: {error}"))?;
    Ok(Some(instant.as_millisecond()))
}

/// The instants in `(after_ms, until_ms]` at which `trigger` falls in `zone`, oldest first. A
/// stretch longer than [`MAX_DAYS`] is cut to its last [`MAX_DAYS`] days.
pub fn instants(
    trigger: Trigger,
    zone: &TimeZone,
    after_ms: i64,
    until_ms: i64,
) -> Result<Vec<i64>, String> {
    if until_ms <= after_ms {
        return Ok(Vec::new());
    }
    let after_ms = after_ms.max(until_ms - MAX_DAYS * DAY_MS);
    // A day before and after: a time shifted past a gap can cross midnight.
    let first = zone.to_datetime(timestamp(after_ms)?).date();
    let last = zone.to_datetime(timestamp(until_ms)?).date();
    let mut date = first.yesterday().map_err(|error| error.to_string())?;
    let end = last.tomorrow().map_err(|error| error.to_string())?;
    let mut found = Vec::new();
    while date <= end {
        if let Some(instant) = instant_on(trigger, zone, date)?
            && instant > after_ms
            && instant <= until_ms
        {
            found.push(instant);
        }
        date = date.tomorrow().map_err(|error| error.to_string())?;
    }
    Ok(found)
}

/// The first instant after `after_ms` at which `trigger` falls in `zone`.
pub fn next(trigger: Trigger, zone: &TimeZone, after_ms: i64) -> Result<i64, String> {
    // Within eight days for a weekly trigger, one more for a shift across midnight.
    instants(trigger, zone, after_ms, after_ms + 9 * DAY_MS)?
        .first()
        .copied()
        .ok_or_else(|| "no firing within nine days".to_string())
}

/// An instant as the routine's zone shows it, RFC 9557: `2027-03-28T03:30:00+02:00[Europe/Brussels]`.
pub fn local_text(zone: &TimeZone, ms: i64) -> String {
    match timestamp(ms) {
        Ok(instant) => instant.to_zoned_datetime(zone.clone()).to_string(),
        Err(error) => error,
    }
}

/// What a routine does with a firing it saw too late.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissedPolicy {
    /// Records it as missed (the default).
    Skip,
    /// Runs the latest missed firing once, late; earlier ones stay missed.
    LatestOnce,
}

/// What one scheduled instant becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    OnTime,
    Late,
    Missed,
}

/// Decides each instant of `due` (oldest first, all at or before `now_ms`): every one but the
/// latest was missed; the latest is on time within [`GRACE_MS`], late under
/// [`MissedPolicy::LatestOnce`], else missed.
pub fn decide(due: &[i64], now_ms: i64, missed: MissedPolicy) -> Vec<(i64, Decision)> {
    let Some((latest, earlier)) = due.split_last() else {
        return Vec::new();
    };
    let mut decided: Vec<(i64, Decision)> = earlier
        .iter()
        .map(|instant| (*instant, Decision::Missed))
        .collect();
    let last = if now_ms - latest <= GRACE_MS {
        Decision::OnTime
    } else if missed == MissedPolicy::LatestOnce {
        Decision::Late
    } else {
        Decision::Missed
    };
    decided.push((*latest, last));
    decided
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(text: &str) -> i64 {
        text.parse::<Timestamp>()
            .expect("an instant")
            .as_millisecond()
    }

    fn daily(at: &str) -> Trigger {
        Trigger::parse(&json!({"every": "day", "at": at})).expect("a trigger")
    }

    fn brussels() -> TimeZone {
        zone("Europe/Brussels").expect("the zone").0
    }

    #[test]
    fn a_trigger_is_parsed_strictly_and_stored_as_given() {
        let weekly = json!({"every": "week", "on": "monday", "at": "09:00"});
        let trigger = Trigger::parse(&weekly).expect("weekly");
        assert_eq!(trigger.every, Every::Week(Weekday::Monday));
        assert_eq!(trigger.to_json(), weekly);
        assert_eq!(
            daily("23:59").to_json(),
            json!({"every": "day", "at": "23:59"})
        );
        for wrong in [
            json!({"every": "day", "at": "9:00"}),
            json!({"every": "day", "at": "24:00"}),
            json!({"every": "day", "at": "09:60"}),
            json!({"every": "day", "at": "+9:00"}),
            json!({"every": "day", "on": "monday", "at": "09:00"}),
            json!({"every": "week", "at": "09:00"}),
            json!({"every": "week", "on": "Monday", "at": "09:00"}),
            json!({"every": "hour", "at": "09:00"}),
            json!({"every": "day", "at": "09:00", "catch_up": true}),
            json!("every day"),
        ] {
            assert!(Trigger::parse(&wrong).is_err(), "{wrong} accepted");
        }
    }

    #[test]
    fn a_zone_is_one_of_the_iana_database() {
        assert_eq!(zone("Europe/Brussels").expect("known").1, "Europe/Brussels");
        for wrong in [
            "",
            "Brussels",
            "Europe/Atlantis",
            "W. Europe Standard Time",
            "+01:00",
        ] {
            assert!(zone(wrong).is_err(), "`{wrong}` accepted");
        }
    }

    #[test]
    fn a_weekly_trigger_falls_on_its_weekday_in_its_zone() {
        let monday = Trigger::parse(&json!({"every": "week", "on": "monday", "at": "09:00"}))
            .expect("weekly");
        // Wednesday 25 Nov 2026, noon UTC: the next Monday 09:00 in Brussels is 08:00 UTC.
        let next = next(monday, &brussels(), ms("2026-11-25T12:00:00Z")).expect("next");
        assert_eq!(next, ms("2026-11-30T08:00:00Z"));
        assert_eq!(
            local_text(&brussels(), next),
            "2026-11-30T09:00:00+01:00[Europe/Brussels]"
        );
        // From that instant itself, the next one is a week later.
        assert_eq!(
            super::next(monday, &brussels(), next).expect("after"),
            ms("2026-12-07T08:00:00Z")
        );
    }

    #[test]
    fn a_time_in_the_spring_forward_gap_fires_once_after_the_gap() {
        // 28 Mar 2027 in Brussels: 02:00 becomes 03:00, so 02:30 does not exist.
        let found = instants(
            daily("02:30"),
            &brussels(),
            ms("2027-03-26T12:00:00Z"),
            ms("2027-03-29T12:00:00Z"),
        )
        .expect("instants");
        assert_eq!(
            found,
            vec![
                ms("2027-03-27T01:30:00Z"),
                ms("2027-03-28T01:30:00Z"),
                ms("2027-03-29T00:30:00Z"),
            ]
        );
        assert_eq!(
            local_text(&brussels(), found[1]),
            "2027-03-28T03:30:00+02:00[Europe/Brussels]"
        );
    }

    #[test]
    fn a_time_repeated_by_the_fall_back_fold_fires_once_at_the_earlier() {
        // 31 Oct 2027 in Brussels: 03:00 becomes 02:00, so 02:30 occurs twice.
        let found = instants(
            daily("02:30"),
            &brussels(),
            ms("2027-10-29T12:00:00Z"),
            ms("2027-11-01T12:00:00Z"),
        )
        .expect("instants");
        assert_eq!(
            found,
            vec![
                ms("2027-10-30T00:30:00Z"),
                ms("2027-10-31T00:30:00Z"),
                ms("2027-11-01T01:30:00Z"),
            ]
        );
        assert_eq!(
            local_text(&brussels(), found[1]),
            "2027-10-31T02:30:00+02:00[Europe/Brussels]"
        );
        // The second 02:30 (01:30 UTC) is no firing.
        assert!(
            instants(
                daily("02:30"),
                &brussels(),
                ms("2027-10-31T00:30:00Z"),
                ms("2027-10-31T23:00:00Z"),
            )
            .expect("instants")
            .is_empty()
        );
    }

    #[test]
    fn instants_are_those_after_the_start_up_to_the_end_included() {
        let at = ms("2026-11-30T08:00:00Z");
        let nine = daily("09:00");
        assert_eq!(
            instants(nine, &brussels(), at - 1, at).expect("ok"),
            vec![at]
        );
        assert!(
            instants(nine, &brussels(), at, at + 1)
                .expect("ok")
                .is_empty()
        );
        assert!(instants(nine, &brussels(), at, at).expect("ok").is_empty());
        assert!(
            instants(nine, &brussels(), at, at - DAY_MS)
                .expect("ok")
                .is_empty()
        );
    }

    #[test]
    fn a_stretch_longer_than_the_limit_keeps_its_last_days() {
        let until = ms("2027-06-01T12:00:00Z");
        let found = instants(daily("09:00"), &brussels(), 0, until).expect("instants");
        assert_eq!(found.len(), usize::try_from(MAX_DAYS).expect("days"));
        assert_eq!(found.last().copied(), Some(ms("2027-06-01T07:00:00Z")));
    }

    #[test]
    fn of_instants_due_together_only_the_latest_may_create_a_task() {
        let at = ms("2026-11-30T08:00:00Z");
        let skip = MissedPolicy::Skip;
        let once = MissedPolicy::LatestOnce;
        assert!(decide(&[], at, skip).is_empty());
        assert_eq!(decide(&[at], at, skip), vec![(at, Decision::OnTime)]);
        assert_eq!(
            decide(&[at], at + GRACE_MS, skip),
            vec![(at, Decision::OnTime)]
        );
        assert_eq!(
            decide(&[at], at + GRACE_MS + 1, skip),
            vec![(at, Decision::Missed)]
        );
        assert_eq!(
            decide(&[at], at + GRACE_MS + 1, once),
            vec![(at, Decision::Late)]
        );
        let three = [at - 2 * DAY_MS, at - DAY_MS, at];
        assert_eq!(
            decide(&three, at + DAY_MS, once),
            vec![
                (three[0], Decision::Missed),
                (three[1], Decision::Missed),
                (three[2], Decision::Late),
            ]
        );
        assert_eq!(
            decide(&three, at + 1, skip),
            vec![
                (three[0], Decision::Missed),
                (three[1], Decision::Missed),
                (three[2], Decision::OnTime),
            ]
        );
    }
}
