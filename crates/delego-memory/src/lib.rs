//! Curated memory with provenance, supersession and expiry (ADR-017; architecture.md §13.2).
//!
//! The record lives in the ledger (`delego_ledger::memory`): a model proposes, the person keeps,
//! rejects or corrects, and the ledger derives what expired or waits for a look again. This
//! crate holds the rule for what a run is told (M5 T5.7; Silviu, 21 Nov 2026): every item the
//! person kept and that holds now, of a data class at most the run's, newest kept first. Core
//! pins them when it creates the run, so a run keeps the same memory across restarts.

use delego_domain::{DataClass, Timestamp};

/// A kept item that holds now (not expired, not waiting for review), as Core reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub id: String,
    pub memory_id: String,
    pub version: u32,
    pub statement: String,
    pub data_class: DataClass,
    pub kept_at: Timestamp,
    pub proposed_by_run: Option<String>,
    pub origin_tainted: bool,
    /// The plan step's note it comes from, when the person proposed one (M6 T6.8).
    pub from_note: Option<FromNote>,
}

/// The note a kept item comes from (M6 T6.8): its plan run, its number there and its step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FromNote {
    pub plan_run_id: String,
    pub seq: i64,
    pub step: String,
}

/// The kept items a run of `run_class` is told, newest kept first.
///
/// Invariant: a run learns nothing through memory that it could not read itself: an item of a
/// higher data class than the run's is left out, and secret data never.
pub fn for_run(mut kept: Vec<Kept>, run_class: DataClass) -> Vec<Kept> {
    kept.retain(|item| item.data_class <= run_class && item.data_class != DataClass::Secret);
    kept.sort_by(|a, b| {
        b.kept_at
            .cmp(&a.kept_at)
            .then_with(|| a.memory_id.cmp(&b.memory_id))
    });
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(n: u32, class: DataClass, kept_at: i64) -> Kept {
        Kept {
            id: format!("i{n}"),
            memory_id: format!("m{n}"),
            version: 1,
            statement: format!("Fact {n}."),
            data_class: class,
            kept_at: Timestamp::from_unix_millis(kept_at),
            proposed_by_run: None,
            origin_tainted: false,
            from_note: None,
        }
    }

    #[test]
    fn a_run_is_told_what_it_could_read_newest_first() {
        let told = for_run(
            vec![
                item(1, DataClass::Public, 10),
                item(2, DataClass::Confidential, 30),
                item(3, DataClass::Internal, 20),
                item(4, DataClass::Secret, 40),
            ],
            DataClass::Internal,
        );
        let ids: Vec<&str> = told.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, ["i3", "i1"]);
        let confidential = for_run(
            vec![
                item(2, DataClass::Confidential, 30),
                item(4, DataClass::Secret, 40),
            ],
            DataClass::Secret,
        );
        assert_eq!(confidential.len(), 1, "secret data never");
    }
}
