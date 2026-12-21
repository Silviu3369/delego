//! Connectors (M4): the tools that act on an account the person added, each in a module of its
//! own. A connector's module is the only place its service is named (ADR-027 amendment, 13 Nov
//! 2026); everywhere else a connector is known by its id and what it does, and the person sees
//! the label it gives.
//!
//! Each connector gives Core what it needs to add an account for it (its id, its label and the
//! check of the one destination an account may write to, T4.2) and its tool (T4.3): the
//! repository connector's is [`RepositoryPublish`], `repository.publish`. The repository
//! connector also reads a source's folder for a sync (M9 T9.6): [`RepositoryReader`], which only
//! Core uses, never a tool. What a source keeps of a listing is decided in [`listing`], which
//! names no service.

mod base64;
mod github;
pub mod listing;

#[cfg(feature = "dev-fakes")]
pub use github::{FakeChange, FakeRepository, Lies, RepositoryFault, SeenRequest};
pub use github::{
    FileRead, FolderTree, Head, HeadAt, ReadStop, Reading, RepositoryPublish, RepositoryReader,
    TOOL_ID as REPOSITORY_PUBLISH, TREE_ANSWER_BYTES, connector_limits, reader_limits,
};

/// What Core and the window know about a connector.
#[derive(Clone, Copy, Debug)]
pub struct ConnectorInfo {
    /// Stable, recorded with every account.
    pub id: &'static str,
    /// What the person sees: the service and what Delego does there.
    pub label: &'static str,
    /// What an account's one destination is, as the person types it.
    pub destination_label: &'static str,
    /// The tool that acts on an account of this connector; Core binds it only to such an
    /// account (M4 T4.4).
    pub tool: &'static str,
    /// Checks a destination the person gives; the reason says what is accepted.
    pub check_destination: fn(&str) -> Result<(), String>,
    /// Whether a source may sync a folder of an account's destination through
    /// [`RepositoryReader`] (M9 T9.7, ADR-036): Core refuses a source of any other account.
    pub syncs_folders: bool,
}

/// Every connector of this build, by id.
pub fn connectors() -> &'static [ConnectorInfo] {
    &[github::CONNECTOR]
}

/// The connector with this id, if this build has it.
pub fn connector(id: &str) -> Option<&'static ConnectorInfo> {
    connectors().iter().find(|info| info.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connector_ids_are_unique_and_found() {
        let all = connectors();
        for (n, info) in all.iter().enumerate() {
            assert!(all[n + 1..].iter().all(|other| other.id != info.id));
            assert_eq!(connector(info.id).map(|found| found.id), Some(info.id));
        }
        assert!(connector("no-such-connector").is_none());
    }
}
