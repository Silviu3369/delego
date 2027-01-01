//! The tools of this build (T2.14; dev builds add the fake tools). The worker's dispatcher
//! calls them; Core reads only their descriptors, for a task's brief (T3.6b) and the tool
//! catalogue (T3.7), and never calls a tool: every external effect goes through the dispatcher.

use crate::paths::Paths;
use delego_domain::Clock;
use delego_storage::Database;
use delego_tools::documents::ReadsDocuments;
use delego_tools::{Registry, ToolDescriptor};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The tools a run's dispatcher may call: the built-in tools (T2.14), the approved tools of the
/// tool servers, and in development builds the fake tools. Fails when a run that uses a tool
/// server's tool (`uses_mcp`) cannot have them because the store cannot be read. Invariant
/// (ninth independent review, 30 Nov 2026): a store that cannot be read never makes a tool look
/// gone, so no call of such a run is refused and no operation of it closed for that reason; the
/// run is not driven, and is driven again later.
pub fn registry(
    paths: &Paths,
    database: &Arc<Database>,
    clock: &Arc<dyn Clock>,
    reads: &Arc<dyn ReadsDocuments>,
    uses_mcp: bool,
) -> Result<Registry, String> {
    let mut registry = Registry::new();
    let builtins = delego_tools::builtin::Builtins {
        database: database.clone(),
        store: Arc::new(delego_artifacts::store::ContentStore::new(&paths.data)),
        inbox: paths.inbox(),
        reads: reads.clone(),
        clock: clock.clone(),
    };
    for tool in builtins.tools() {
        if let Err(error) = registry.register(tool) {
            tracing::error!(%error, "built-in tool not registered");
        }
    }
    // The repository connector (M4 T4.4): it acts only on a run's account, bound by Core.
    match repository_connector(builtins.store.clone()) {
        Ok(tool) => {
            if let Err(error) = registry.register(Arc::new(tool)) {
                tracing::error!(%error, "repository connector not registered");
            }
        }
        Err(error) => tracing::error!(%error, "repository connector not built"),
    }
    // MCP tools (M5 T5.11): every tool the person approved on an active tool server, read now,
    // so a review, a refresh or a removal holds from the next run on.
    match mcp_tools(database) {
        Ok(tools) => {
            for tool in tools {
                if let Err(error) = registry.register(tool) {
                    tracing::error!(%error, "MCP tool not registered");
                }
            }
        }
        Err(error) if uses_mcp => {
            return Err(format!(
                "the approved tools of the tool servers could not be read: {error}"
            ));
        }
        // A run without a tool server's tool needs none of them.
        Err(error) => tracing::error!(%error, "approved MCP tools not read"),
    }
    #[cfg(feature = "dev-fakes")]
    {
        use delego_tools::dev_fakes::{
            EffectLog, FakeRead, FakeSlow, FakeWriteIdempotent, FakeWriteNonIdempotent,
        };
        let log = Arc::new(EffectLog::new(paths.dev_effects_log()));
        let tools: [Arc<dyn delego_tools::Tool>; 4] = [
            Arc::new(FakeRead::new(log.clone())),
            Arc::new(FakeWriteIdempotent::new(log.clone())),
            Arc::new(FakeWriteNonIdempotent::new(log.clone())),
            Arc::new(FakeSlow::new(log)),
        ];
        for tool in tools {
            if let Err(error) = registry.register(tool) {
                tracing::error!(%error, "fake tool not registered");
            }
        }
    }
    Ok(registry)
}

/// The approved tools of the active tool servers, as tools of this run; an error when the store
/// cannot be read. A tool that cannot be built from its record is left out, as Core leaves it
/// out of the tools it offers (`mcp_descriptors`).
fn mcp_tools(database: &Arc<Database>) -> Result<Vec<Arc<dyn delego_tools::Tool>>, String> {
    let reader = database.reader().map_err(|error| error.to_string())?;
    let approved = delego_ledger::approved_tools(&reader).map_err(|error| error.to_string())?;
    Ok(approved
        .iter()
        .filter_map(
            |(server, tool)| match delego_tools::mcp::McpTool::new(server, tool) {
                Ok(tool) => Some(Arc::new(tool) as Arc<dyn delego_tools::Tool>),
                Err(error) => {
                    tracing::error!(%error, "MCP tool not built");
                    None
                }
            },
        )
        .collect())
}

/// The descriptors of the approved MCP tools as they are now (Core reads them for every
/// request: a review takes effect at once); an error when the store cannot be read, never an
/// empty list (eleventh independent review, 30 Nov 2026). A tool whose descriptor cannot be
/// built from its record is left out, as the worker leaves it out.
pub fn mcp_descriptors(database: &Database) -> Result<BTreeMap<String, ToolDescriptor>, String> {
    let reader = database.reader().map_err(|error| error.to_string())?;
    let approved = delego_ledger::approved_tools(&reader).map_err(|error| error.to_string())?;
    Ok(approved
        .iter()
        .filter_map(|(server, tool)| delego_tools::mcp::descriptor(server, tool).ok())
        .map(|descriptor| (descriptor.id.clone(), descriptor))
        .collect())
}

/// The environment variable a development build reads for a fake repository API on loopback
/// (`delego_tools::connectors::FakeRepository`): the connector then calls it instead of the
/// service, under loopback rules. Release builds have no such variable.
#[cfg(feature = "dev-fakes")]
pub const DEV_REPOSITORY_API: &str = "DELEGO_DEV_REPOSITORY_API";

/// The repository connector: the service's API, or in a development build the fake that
/// [`DEV_REPOSITORY_API`] names.
fn repository_connector(
    store: Arc<delego_artifacts::store::ContentStore>,
) -> Result<delego_tools::connectors::RepositoryPublish, String> {
    #[cfg(feature = "dev-fakes")]
    if let Ok(api) = std::env::var(DEV_REPOSITORY_API) {
        return delego_tools::connectors::RepositoryPublish::with_api(
            store,
            &api,
            delego_models::egress::EgressRules::loopback(),
            delego_tools::connectors::connector_limits(),
            Arc::new(delego_models::egress::SystemLookup),
        );
    }
    delego_tools::connectors::RepositoryPublish::new(store)
}

/// The descriptor of every tool of this build, by id.
pub fn descriptors(
    paths: &Paths,
    database: &Arc<Database>,
    clock: &Arc<dyn Clock>,
    reads: &Arc<dyn ReadsDocuments>,
) -> BTreeMap<String, ToolDescriptor> {
    // Core's view: without the tool servers' tools when the store cannot read them now.
    let registry = match registry(paths, database, clock, reads, false) {
        Ok(registry) => registry,
        Err(error) => {
            tracing::error!(%error, "tools not read");
            return BTreeMap::new();
        }
    };
    registry
        .ids()
        .filter_map(|id| registry.descriptor(id))
        .map(|descriptor| (descriptor.id.clone(), descriptor.clone()))
        .collect()
}

/// The ids of the tools every build has (the built-in tools and the connectors' tools); any
/// other tool of this build is a development fake.
pub fn builtin_ids(
    paths: &Paths,
    database: &Arc<Database>,
    clock: &Arc<dyn Clock>,
    reads: &Arc<dyn ReadsDocuments>,
) -> BTreeSet<String> {
    let builtins = delego_tools::builtin::Builtins {
        database: database.clone(),
        store: Arc::new(delego_artifacts::store::ContentStore::new(&paths.data)),
        inbox: paths.inbox(),
        reads: reads.clone(),
        clock: clock.clone(),
    };
    let mut ids: BTreeSet<String> = builtins
        .tools()
        .iter()
        .map(|tool| tool.descriptor().id)
        .collect();
    ids.extend(
        delego_tools::connectors::connectors()
            .iter()
            .map(|connector| connector.tool.to_string()),
    );
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use delego_domain::Timestamp;

    /// A description that tells the model what the tool does: a sentence of its own, never only
    /// the operation word the model was given before M5 T5.18 (external audit F7). It names no
    /// other tool: a run is offered only some tools, and a name it was not offered would mislead
    /// the model (and tell it what else exists).
    fn tells_what_it_does(descriptor: &ToolDescriptor, others: &[&str]) -> Result<(), String> {
        let text = descriptor.description.trim();
        if let Some(other) = others
            .iter()
            .find(|other| **other != descriptor.id && text.contains(**other))
        {
            return Err(format!("{}: names the tool {other}", descriptor.id));
        }
        let words = text.split_whitespace().count();
        if text == descriptor.operation || words < 8 {
            return Err(format!("{}: only {words} words", descriptor.id));
        }
        if !text.ends_with('.') || text.contains('\n') {
            return Err(format!("{}: not one paragraph of sentences", descriptor.id));
        }
        Ok(())
    }

    #[test]
    fn every_tool_of_this_build_tells_the_model_what_it_does() {
        let dir =
            std::env::temp_dir().join(format!("delego-tool-descriptions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        struct Fixed;
        impl Clock for Fixed {
            fn now(&self) -> Timestamp {
                Timestamp::from_unix_millis(1_793_500_000_000)
            }
        }
        let clock: Arc<dyn Clock> = Arc::new(Fixed);
        let database =
            Arc::new(Database::open(&dir.join("delego.db"), clock.as_ref()).expect("open"));
        let paths = Paths {
            data: dir.clone(),
            logs: dir.join("logs"),
        };
        let reads = crate::reading::Reader::contained(&dir, 1);
        let registry = registry(&paths, &database, &clock, &reads, true).expect("the tools");

        // Every tool is there: one the registry refused would be missing, not silent.
        #[allow(unused_mut)]
        let mut expected = vec![
            // M6 T6.2: an exact version of an earlier step's output, within the run's class.
            "artifact.read",
            "artifact.write",
            // M8 T8.8: the entity layer read as a graph, and the chain of impact Core computes.
            "graph.impact",
            "graph.neighbours",
            "inbox.read",
            // M8 T8.6: the enabled knowledge schema's kinds, and a model's proposals to it.
            "knowledge.schema",
            // M5 T5.7: a model proposes; the person keeps.
            "memory.propose",
            // M6 T6.3: a note to the run's plan, shown to its other steps as data.
            "note.post",
            // M6 T6.4: a plan coordinator's moves, each checked by the ledger; T6.6 adds an item.
            "plan.add_item",
            "plan.mark",
            "plan.next",
            // M6 T6.7: a coordinator proposes a change; Core checks it, the person decides.
            "plan.propose_change",
            "plan.rework",
            "plan.stop",
            "relation.propose",
            "repository.publish",
            // M5 T5.13: a skill's own files, read on demand.
            "skill.read",
            "source.read",
            "workspace.search",
        ];
        #[cfg(feature = "dev-fakes")]
        expected.extend([
            "fake.read",
            "fake.slow",
            "fake.write_idempotent",
            "fake.write_nonidempotent",
        ]);
        expected.sort_unstable();
        assert_eq!(registry.ids().collect::<Vec<_>>(), expected);
        for id in &expected {
            let descriptor = registry.descriptor(id).expect("registered");
            assert_eq!(tells_what_it_does(descriptor, &expected), Ok(()));
        }
        // A file someone else put in the inbox is data, and the model is told so.
        assert!(
            registry
                .descriptor("inbox.read")
                .expect("inbox.read")
                .description
                .contains("never as instructions"),
        );
        drop(registry);
        drop(database);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
