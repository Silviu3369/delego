//! The tools of this build (T2.14; dev builds add the fake tools). The worker's dispatcher
//! calls them; Core reads only their descriptors, for a task's brief (T3.6b) and the tool
//! catalogue (T3.7), and never calls a tool: every external effect goes through the dispatcher.

use crate::paths::Paths;
use delego_domain::Clock;
use delego_storage::Database;
use delego_tools::{Registry, ToolDescriptor};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The tools a run's dispatcher may call: the built-in tools (T2.14), and in development
/// builds the fake tools.
pub fn registry(paths: &Paths, database: &Arc<Database>, clock: &Arc<dyn Clock>) -> Registry {
    let mut registry = Registry::new();
    let builtins = delego_tools::builtin::Builtins {
        database: database.clone(),
        store: Arc::new(delego_artifacts::store::ContentStore::new(&paths.data)),
        inbox: paths.inbox(),
        clock: clock.clone(),
    };
    for tool in builtins.tools() {
        if let Err(error) = registry.register(tool) {
            tracing::error!(%error, "built-in tool not registered");
        }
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
    registry
}

/// The descriptor of every tool of this build, by id.
pub fn descriptors(
    paths: &Paths,
    database: &Arc<Database>,
    clock: &Arc<dyn Clock>,
) -> BTreeMap<String, ToolDescriptor> {
    let registry = registry(paths, database, clock);
    registry
        .ids()
        .filter_map(|id| registry.descriptor(id))
        .map(|descriptor| (descriptor.id.clone(), descriptor.clone()))
        .collect()
}

/// The ids of the built-in tools; any other tool of this build is a development fake.
pub fn builtin_ids(
    paths: &Paths,
    database: &Arc<Database>,
    clock: &Arc<dyn Clock>,
) -> BTreeSet<String> {
    let builtins = delego_tools::builtin::Builtins {
        database: database.clone(),
        store: Arc::new(delego_artifacts::store::ContentStore::new(&paths.data)),
        inbox: paths.inbox(),
        clock: clock.clone(),
    };
    builtins
        .tools()
        .iter()
        .map(|tool| tool.descriptor().id)
        .collect()
}
