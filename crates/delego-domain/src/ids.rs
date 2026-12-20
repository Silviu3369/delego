//! Typed ids over UUIDv7 (architecture.md §9: all ids are time-ordered UUIDv7).

use std::fmt;
use uuid::Uuid;

/// Where new ids come from. Production code uses [`SystemIds`]; tests inject a deterministic
/// source. Implementations must return version 7 UUIDs.
pub trait IdSource {
    /// Returns a new version 7 UUID.
    fn next_uuid(&mut self) -> Uuid;
}

/// UUIDv7 from the system clock and the operating system's random source. The only place in
/// this crate that reads either.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemIds;

impl IdSource for SystemIds {
    fn next_uuid(&mut self) -> Uuid {
        Uuid::now_v7()
    }
}

/// An id could not be built from a UUID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdError {
    /// Delego ids are UUIDv7; this UUID has another version.
    NotVersion7 { version: usize },
    /// The text is not a UUID in hyphenated form.
    NotAUuid,
}

impl fmt::Display for IdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IdError::NotVersion7 { version } => {
                write!(f, "expected a version 7 UUID, got version {version}")
            }
            IdError::NotAUuid => write!(f, "expected a hyphenated UUID"),
        }
    }
}

impl std::error::Error for IdError {}

/// Defines one id newtype. Every id has the same small surface: create from an [`IdSource`],
/// convert from a UUID only if it is version 7, read the UUID back, display it.
macro_rules! define_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(Uuid);

        impl $name {
            /// A new id from `ids`.
            ///
            /// # Panics
            /// If `ids` breaks its contract and returns a UUID that is not version 7.
            pub fn new(ids: &mut impl IdSource) -> Self {
                match Self::try_from_uuid(ids.next_uuid()) {
                    Ok(id) => id,
                    Err(error) => panic!("IdSource broke its contract: {error}"),
                }
            }

            /// Accepts only version 7 UUIDs, for example when an id is read back from storage.
            pub fn try_from_uuid(uuid: Uuid) -> Result<Self, IdError> {
                match uuid.get_version_num() {
                    7 => Ok(Self(uuid)),
                    version => Err(IdError::NotVersion7 { version }),
                }
            }

            /// The underlying UUID.
            pub const fn as_uuid(&self) -> Uuid {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0, f)
            }
        }

        /// Parses the stored form, the hyphenated UUID that `Display` writes; version 7 only.
        impl std::str::FromStr for $name {
            type Err = IdError;

            fn from_str(text: &str) -> Result<Self, IdError> {
                if text.len() != 36 {
                    return Err(IdError::NotAUuid);
                }
                let uuid = Uuid::try_parse(text).map_err(|_| IdError::NotAUuid)?;
                Self::try_from_uuid(uuid)
            }
        }
    };
}

define_id!(
    /// Isolation unit for data, grants, memory and provider data policy.
    WorkspaceId
);
define_id!(
    /// A requested outcome with acceptance criteria.
    TaskId
);
define_id!(
    /// One execution attempt of a task.
    RunId
);
define_id!(
    /// One durable interaction with a model or a tool.
    OperationId
);
define_id!(
    /// One physical try of an operation.
    AttemptId
);
define_id!(
    /// One durable event.
    EventId
);
define_id!(
    /// One decision about one exact canonical action.
    ApprovalId
);
define_id!(
    /// Standing, scoped, expiring authority.
    GrantId
);
define_id!(
    /// An immutable output version.
    ArtifactId
);
define_id!(
    /// A versioned knowledge source.
    SourceId
);
define_id!(
    /// A configured model endpoint.
    ProviderId
);
define_id!(
    /// One authenticated account or endpoint of an external application.
    ConnectionId
);
define_id!(
    /// A skill package.
    SkillId
);
define_id!(
    /// One version of a curated memory item (M5 T5.7).
    MemoryItemId
);
define_id!(
    /// A routine, across its versions (M5 T5.9).
    RoutineId
);
define_id!(
    /// A plan, across its versions (M6 T6.1, ADR-034).
    PlanId
);
define_id!(
    /// One run of a plan version: its steps' tasks and its own event stream (M6 T6.1).
    PlanRunId
);
define_id!(
    /// An entity of an organization's knowledge (M8 T8.4, ADR-035).
    EntityId
);
define_id!(
    /// One statement of an entity's name, by one source (M8 T8.4, ADR-035).
    EntityNameId
);
define_id!(
    /// One version of a relation between two entities (M8 T8.4, ADR-035).
    EntityRelationId
);
define_id!(
    /// The person's merge of one entity into another (M8 T8.4, ADR-035).
    EntityMergeId
);
define_id!(
    /// A run's proposal that two entities are one (M8 T8.6, ADR-035).
    MergeProposalId
);
define_id!(
    /// A source that syncs: one folder of one account's repository (M9 T9.5; ADR-036).
    SyncSourceId
);
define_id!(
    /// One sync of a source.
    SyncId
);
define_id!(
    /// One removal of a document whose file is gone from its source.
    DocumentRemovalId
);

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Builder;

    /// Deterministic UUIDv7 values: millisecond timestamps 1, 2, 3, …
    struct SequentialIds {
        next_millis: u64,
    }

    impl IdSource for SequentialIds {
        fn next_uuid(&mut self) -> Uuid {
            self.next_millis += 1;
            Builder::from_unix_timestamp_millis(self.next_millis, &[0; 10]).into_uuid()
        }
    }

    /// A source that breaks the contract by returning a version 4 UUID.
    struct WrongVersion;

    impl IdSource for WrongVersion {
        fn next_uuid(&mut self) -> Uuid {
            Builder::from_random_bytes([7; 16]).into_uuid()
        }
    }

    #[test]
    fn injected_source_gives_deterministic_time_ordered_ids() {
        let mut ids = SequentialIds { next_millis: 0 };
        let first = RunId::new(&mut ids);
        let second = RunId::new(&mut ids);
        assert!(first < second);
        assert_eq!(first.as_uuid().get_version_num(), 7);
        let mut again = SequentialIds { next_millis: 0 };
        assert_eq!(RunId::new(&mut again), first);
    }

    #[test]
    fn system_ids_are_version_7() {
        let id = OperationId::new(&mut SystemIds);
        assert_eq!(id.as_uuid().get_version_num(), 7);
    }

    #[test]
    fn try_from_uuid_rejects_other_versions() {
        let v4 = Builder::from_random_bytes([7; 16]).into_uuid();
        assert_eq!(
            WorkspaceId::try_from_uuid(v4),
            Err(IdError::NotVersion7 { version: 4 })
        );
        assert_eq!(
            WorkspaceId::try_from_uuid(Uuid::nil()),
            Err(IdError::NotVersion7 { version: 0 })
        );
    }

    #[test]
    fn try_from_uuid_round_trips_version_7() {
        let id = TaskId::new(&mut SystemIds);
        assert_eq!(TaskId::try_from_uuid(id.as_uuid()), Ok(id));
        assert_eq!(id.to_string(), id.as_uuid().to_string());
    }

    #[test]
    fn ids_parse_back_from_their_stored_form_only() {
        let id = GrantId::new(&mut SystemIds);
        assert_eq!(id.to_string().parse::<GrantId>(), Ok(id));
        let v4 = Builder::from_random_bytes([7; 16]).into_uuid().to_string();
        assert_eq!(
            v4.parse::<GrantId>(),
            Err(IdError::NotVersion7 { version: 4 })
        );
        let simple = id.as_uuid().simple().to_string();
        let braced = id.as_uuid().braced().to_string();
        for text in ["", "not-a-uuid", simple.as_str(), braced.as_str()] {
            assert_eq!(text.parse::<GrantId>(), Err(IdError::NotAUuid), "{text:?}");
        }
    }

    #[test]
    #[should_panic(expected = "IdSource broke its contract")]
    fn new_panics_when_the_source_breaks_its_contract() {
        let _ = ApprovalId::new(&mut WrongVersion);
    }
}
