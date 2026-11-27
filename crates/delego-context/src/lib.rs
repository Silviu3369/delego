//! Context builder and the context manifest written for every model call (architecture.md §5.7,
//! §13.3; M2 T2.11).
//!
//! The builder takes items, each with an id, a version (a content hash when nothing better
//! exists), provenance, taint and data class, and puts them in the slots of §5.7 in order.
//! Each slot and the whole call have a token budget. Required items are never dropped: if they
//! do not fit, building fails (the caller must shrink the context, and records it). Optional
//! items that do not fit are dropped, and the manifest says which and why.
//!
//! Two rules from the providers shape what the builder may do: some providers require the
//! system prompt, the tools and earlier messages to stay unchanged between calls (thinking
//! blocks are refused otherwise; model-gateway.md §2.1), so no slot holds text that changes
//! from call to call, and the run's history keeps its order, never reordered or cut by the
//! builder (shortening it is compaction, a later task).

use delego_domain::DataClass;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// The slots of architecture.md §5.7, in the order they are filled. `History` (the run's own
/// turns so far) stands where the compact run summary will stand once compaction exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Slot {
    PlatformRules,
    Task,
    RunConstraints,
    Workspace,
    Agent,
    Skills,
    Memory,
    /// The work board of the run's plan (M6 T6.3, ADR-034 §6): written by Delego from the
    /// plan's record when the step started; names, versions and statuses only.
    Board,
    /// What the run's tools retrieved and the person authorised for it.
    Retrieved,
    Tools,
    History,
    /// Untrusted content, fenced and labelled as data by the adapters.
    Untrusted,
}

impl Slot {
    pub const fn as_str(self) -> &'static str {
        match self {
            Slot::PlatformRules => "platform_rules",
            Slot::Task => "task",
            Slot::RunConstraints => "run_constraints",
            Slot::Workspace => "workspace",
            Slot::Agent => "agent",
            Slot::Skills => "skills",
            Slot::Memory => "memory",
            Slot::Board => "board",
            Slot::Retrieved => "retrieved",
            Slot::Tools => "tools",
            Slot::History => "history",
            Slot::Untrusted => "untrusted",
        }
    }
}

/// One piece of context.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    /// A version, or the content hash of [`content_version`].
    pub version: String,
    pub slot: Slot,
    /// Where it came from: `run configuration`, `user`, `model`, `tool fake.read`, ...
    pub provenance: String,
    pub taint: bool,
    pub data_class: DataClass,
    /// The text as it will be sent, for the token estimate.
    pub text: String,
    /// Never dropped: the call is refused instead.
    pub required: bool,
}

/// The version of content that has none of its own: the start of its SHA-256.
pub fn content_version(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    let hex: String = digest
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("sha256:{hex}")
}

/// A token estimate without a tokenizer: about four bytes a token, rounded up. Budgets use it
/// before a call; the provider's reported usage counts after it.
pub fn estimate_tokens(text: &str) -> u64 {
    (text.len() as u64).div_ceil(4)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Budgets {
    /// For the whole call, in estimated tokens.
    pub total: u64,
    /// For single slots; a slot without one is limited by the total only.
    pub slots: BTreeMap<Slot, u64>,
}

impl Default for Budgets {
    fn default() -> Self {
        Budgets {
            total: 120_000,
            slots: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Included,
    Dropped { reason: String },
}

/// One line of the manifest: an item and what the builder did with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub version: String,
    pub slot: Slot,
    pub provenance: String,
    pub taint: bool,
    pub data_class: DataClass,
    pub tokens: u64,
    pub decision: Decision,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Context {
    /// The included items, in slot order and, within a slot, in the order given.
    pub items: Vec<Item>,
    /// Every item, included or dropped, in the same order.
    pub manifest: Vec<Entry>,
    pub tokens: u64,
    /// The highest data class included, if any item is.
    pub data_class: Option<DataClass>,
    pub tainted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContextError {
    /// The required items alone exceed a budget.
    TooLong {
        slot: Option<Slot>,
        tokens: u64,
        budget: u64,
    },
}

/// Builds the context of one call.
pub fn build(mut items: Vec<Item>, budgets: &Budgets) -> Result<Context, ContextError> {
    // Stable: items of one slot keep the order they were given in.
    items.sort_by_key(|item| item.slot);
    let mut included = vec![true; items.len()];
    let mut reasons: BTreeMap<usize, String> = BTreeMap::new();

    // Slot budgets: required items first, then optional ones in order while they fit.
    for (slot, budget) in &budgets.slots {
        let in_slot: Vec<usize> = (0..items.len())
            .filter(|i| items[*i].slot == *slot)
            .collect();
        let required: u64 = in_slot
            .iter()
            .filter(|i| items[**i].required)
            .map(|i| estimate_tokens(&items[*i].text))
            .sum();
        if required > *budget {
            return Err(ContextError::TooLong {
                slot: Some(*slot),
                tokens: required,
                budget: *budget,
            });
        }
        let mut used = required;
        for i in in_slot.into_iter().filter(|i| !items[*i].required) {
            let tokens = estimate_tokens(&items[i].text);
            if used + tokens <= *budget {
                used += tokens;
            } else {
                included[i] = false;
                reasons.insert(i, format!("over the {} budget", slot.as_str()));
            }
        }
    }

    // The total: required items must fit; optional items go from the last slot backwards.
    let required: u64 = (0..items.len())
        .filter(|i| items[*i].required)
        .map(|i| estimate_tokens(&items[i].text))
        .sum();
    if required > budgets.total {
        return Err(ContextError::TooLong {
            slot: None,
            tokens: required,
            budget: budgets.total,
        });
    }
    let mut total: u64 = (0..items.len())
        .filter(|i| included[*i])
        .map(|i| estimate_tokens(&items[i].text))
        .sum();
    for i in (0..items.len()).rev() {
        if total <= budgets.total {
            break;
        }
        if included[i] && !items[i].required {
            included[i] = false;
            total -= estimate_tokens(&items[i].text);
            reasons.insert(i, "over the total budget".to_string());
        }
    }

    let manifest = items
        .iter()
        .enumerate()
        .map(|(i, item)| Entry {
            id: item.id.clone(),
            version: item.version.clone(),
            slot: item.slot,
            provenance: item.provenance.clone(),
            taint: item.taint,
            data_class: item.data_class,
            tokens: estimate_tokens(&item.text),
            decision: match reasons.remove(&i) {
                Some(reason) => Decision::Dropped { reason },
                None => Decision::Included,
            },
        })
        .collect();
    let items: Vec<Item> = items
        .into_iter()
        .zip(included)
        .filter_map(|(item, keep)| keep.then_some(item))
        .collect();
    Ok(Context {
        data_class: items.iter().map(|item| item.data_class).max(),
        tainted: items.iter().any(|item| item.taint),
        tokens: total,
        items,
        manifest,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, slot: Slot, text: &str, required: bool) -> Item {
        Item {
            id: id.to_string(),
            version: content_version(text),
            slot,
            provenance: "test".to_string(),
            taint: false,
            data_class: DataClass::Internal,
            text: text.to_string(),
            required,
        }
    }

    fn ids(context: &Context) -> Vec<&str> {
        context.items.iter().map(|item| item.id.as_str()).collect()
    }

    #[test]
    fn items_go_in_slot_order_and_keep_their_order_within_a_slot() {
        let context = build(
            vec![
                item("turn-1", Slot::History, "a", true),
                item("data", Slot::Untrusted, "d", false),
                item("tool", Slot::Tools, "t", true),
                item("turn-2", Slot::History, "b", true),
                item("goal", Slot::Task, "g", true),
                item("agent", Slot::Agent, "s", true),
                item("rules", Slot::PlatformRules, "r", true),
            ],
            &Budgets::default(),
        )
        .expect("built");
        assert_eq!(
            ids(&context),
            ["rules", "goal", "agent", "tool", "turn-1", "turn-2", "data"]
        );
        assert_eq!(context.manifest.len(), 7);
        assert!(
            context
                .manifest
                .iter()
                .all(|entry| entry.decision == Decision::Included)
        );
    }

    #[test]
    fn a_slot_budget_drops_optional_items_that_do_not_fit_and_says_why() {
        let budgets = Budgets {
            total: 1_000,
            slots: BTreeMap::from([(Slot::Retrieved, 5)]),
        };
        let context = build(
            vec![
                item("passage-1", Slot::Retrieved, "twelve chars", false),
                item("passage-2", Slot::Retrieved, "1234567890123456", false),
                item("passage-3", Slot::Retrieved, "1234", false),
            ],
            &budgets,
        )
        .expect("built");
        assert_eq!(
            ids(&context),
            ["passage-1", "passage-3"],
            "3 + 1 tokens fit in 5"
        );
        assert_eq!(
            context.manifest[1].decision,
            Decision::Dropped {
                reason: "over the retrieved budget".to_string()
            }
        );
    }

    #[test]
    fn the_total_budget_drops_from_the_last_slot_backwards_and_never_a_required_item() {
        // 2 + 1 + 1 estimated tokens against 3.
        let budgets = Budgets {
            total: 3,
            slots: BTreeMap::new(),
        };
        let context = build(
            vec![
                item("goal", Slot::Task, "12345678", true),
                item("memory", Slot::Memory, "1234", false),
                item("data", Slot::Untrusted, "1234", false),
            ],
            &budgets,
        )
        .expect("built");
        assert_eq!(
            ids(&context),
            ["goal", "memory"],
            "the untrusted data goes first"
        );
        assert_eq!(context.tokens, 3);
        assert_eq!(
            context.manifest[2].decision,
            Decision::Dropped {
                reason: "over the total budget".to_string()
            }
        );
    }

    #[test]
    fn required_items_that_do_not_fit_fail_the_build() {
        let tight = Budgets {
            total: 1,
            slots: BTreeMap::new(),
        };
        assert_eq!(
            build(vec![item("goal", Slot::Task, "123456789", true)], &tight),
            Err(ContextError::TooLong {
                slot: None,
                tokens: 3,
                budget: 1
            })
        );
        let slot = Budgets {
            total: 100,
            slots: BTreeMap::from([(Slot::History, 1)]),
        };
        assert!(matches!(
            build(vec![item("turn", Slot::History, "123456789", true)], &slot),
            Err(ContextError::TooLong {
                slot: Some(Slot::History),
                ..
            })
        ));
    }

    #[test]
    fn the_context_reports_its_highest_data_class_and_taint() {
        let mut secret_ish = item("doc", Slot::Retrieved, "x", false);
        secret_ish.data_class = DataClass::Confidential;
        let mut tool_output = item("result", Slot::History, "y", true);
        tool_output.taint = true;
        let context = build(
            vec![item("goal", Slot::Task, "g", true), secret_ish, tool_output],
            &Budgets::default(),
        )
        .expect("built");
        assert_eq!(context.data_class, Some(DataClass::Confidential));
        assert!(context.tainted);
        let empty = build(Vec::new(), &Budgets::default()).expect("built");
        assert_eq!((empty.data_class, empty.tainted), (None, false));
    }

    #[test]
    fn content_versions_change_with_the_content_and_tokens_round_up() {
        assert_eq!(content_version("a"), content_version("a"));
        assert_ne!(content_version("a"), content_version("b"));
        assert!(content_version("a").starts_with("sha256:"));
        assert_eq!(content_version("a").len(), "sha256:".len() + 16);
        assert_eq!(
            (
                estimate_tokens(""),
                estimate_tokens("a"),
                estimate_tokens("abcde")
            ),
            (0, 1, 2)
        );
    }
}
