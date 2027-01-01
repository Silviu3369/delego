//! The worker (architecture.md §5.3): drives runs through the run engine.
//!
//! It connects to Core like any client (and checks Core like `ctl` does), announces itself, and
//! then looks for runs to drive whenever Core wakes it, whenever a run it drives stops, and at
//! least once a second. Runs that wait for reconciliation are retried every few seconds. Core
//! runs the worker in a kill-on-close job, so the worker never outlives Core; fencing guards
//! against a worker still finishing a request when its successor starts.
//!
//! Several runs at once (M5 T5.19, external audit F3): each run is driven as its own task on
//! the worker's one thread (a `LocalSet`), in one of two lanes ([`crate::lanes`]): up to four
//! runs doing their work, and, beside them, reconciliations and the closing of cancelled runs.
//! A run in a long model or tool call no longer holds up the others. The database keeps its one
//! writer; a run is driven by one task at a time, and its lease keeps any other worker out.
//!
//! Models (M2 T2.8): a run uses the provider model it was pinned to when Core created it, through
//! the model gateway, with the key from Credential Manager. If that provider or model is
//! disabled, or the adapter or profile no longer has the pinned version, the run waits with
//! PROVIDER_UNAVAILABLE; it never switches to another provider or model. Development builds
//! (`dev-fakes`) also accept a model script.

use crate::clock::SystemClock;
use crate::lanes::{Backoff, Lanes, Purpose};
use crate::paths::Paths;
use delego_client::wire::{read_envelope, request, write_envelope};
use delego_domain::{Clock, RunId, WaitingReason, WorkspaceId};
use delego_domain::{DataClass, Locality};
use delego_ledger::{self as ledger, ModelProfileRecord, ProviderRecord};
use delego_models::adapters::adapter_for;
use delego_models::egress::EgressRules;
use delego_models::gateway::{HttpGateway, egress_rules_for};
use delego_models::{EgressRecord, ModelError, ModelGateway, ModelRequest, StreamEvent};
use delego_policy::{InferenceDecision, decide_inference};
use delego_protocol::{Message, WorkerHello};
use delego_runtime::{Drive, Engine, ModelPin, RunConfig};
use delego_secrets::WindowsCredentials;
use delego_storage::Database;
use delego_tools::documents::ReadsDocuments;
use delego_tools::{Dispatcher, Limits};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Notify;

const LEASE_MS: i64 = 30_000;
const RECONCILE_EVERY: Duration = Duration::from_secs(5);

/// The model a run uses in this build.
enum WorkerModel {
    #[cfg(feature = "dev-fakes")]
    Script(delego_models::dev_fakes::TurnScript),
    /// The run's pinned provider model, and the identity it was qualified with.
    Provider {
        gateway: Box<HttpGateway>,
        database: Arc<Database>,
        pin: ModelPin,
        identity: Option<String>,
        /// The data policy's decision, recorded before every call.
        egress: EgressRecord,
    },
    /// The data policy allows the run's context to go nowhere this provider can be reached.
    EgressDenied(EgressRecord),
    /// The pinned provider or model cannot be used now: the run waits, never switches.
    Unavailable(String),
    Missing(String),
}

/// A development fake (M6 T6.6): in a run of a fan-out step's item, `{n}` in the scripted
/// model's script is the item's number, so one scripted step writes each item's own output.
#[cfg(feature = "dev-fakes")]
fn script_for_item(script: &serde_json::Value, config: &RunConfig) -> serde_json::Value {
    let Some(item) = config.plan.as_ref().and_then(|plan| plan.item.as_ref()) else {
        return script.clone();
    };
    let text = script
        .to_string()
        .replace(ledger::ITEM_MARK, &item.n.to_string());
    serde_json::from_str(&text).unwrap_or_else(|_| script.clone())
}

impl WorkerModel {
    fn for_run(
        config: &RunConfig,
        database: &Arc<Database>,
        workspace: WorkspaceId,
    ) -> WorkerModel {
        if let Some(pin) = &config.model {
            return WorkerModel::pinned(pin, database, workspace, &config.data_class);
        }
        match &config.model_script {
            #[cfg(feature = "dev-fakes")]
            Some(script) => match delego_models::dev_fakes::TurnScript::from_json(&script_for_item(
                script, config,
            )) {
                Ok(script) => WorkerModel::Script(script),
                Err(error) => WorkerModel::Missing(format!("invalid model script: {error}")),
            },
            #[cfg(not(feature = "dev-fakes"))]
            Some(_) => WorkerModel::Missing(
                "model scripts need a development build (dev-fakes)".to_string(),
            ),
            None => WorkerModel::Missing(
                "the run names no model (`model` in its configuration)".to_string(),
            ),
        }
    }

    /// The gateway of a pinned model, if the provider and model are still as pinned.
    fn pinned(
        pin: &ModelPin,
        database: &Arc<Database>,
        workspace: WorkspaceId,
        data_class: &str,
    ) -> WorkerModel {
        let (provider, profile) = match check_pin(pin, database) {
            Ok(found) => found,
            Err(PinProblem::Unavailable(reason)) => return WorkerModel::Unavailable(reason),
            Err(PinProblem::Missing(reason)) => return WorkerModel::Missing(reason),
        };
        // Inference is egress (security.md §3 rule 4, §9): the run's data class decides where
        // its context may go, and the client may connect only there.
        let Some(class) = DataClass::parse(data_class) else {
            return WorkerModel::Missing(format!("unknown data class `{data_class}`"));
        };
        let policy = match database
            .reader()
            .map_err(|error| error.to_string())
            .and_then(|reader| {
                ledger::data_policy(&reader, workspace).map_err(|error| error.to_string())
            }) {
            Ok(policy) => policy,
            Err(reason) => return WorkerModel::Unavailable(format!("data policy: {reason}")),
        };
        let endpoint = match egress_rules_for(&provider.base_url, provider.locality) {
            Ok(rules) => rules,
            Err(reason) => return WorkerModel::Missing(reason),
        };
        let names = |set: &BTreeSet<Locality>| -> Vec<&'static str> {
            set.iter().map(|locality| locality.as_str()).collect()
        };
        let mut detail = serde_json::json!({
            "provider": pin.provider,
            "base_url": provider.base_url,
            "data_class": class.as_str(),
            "policy": names(&policy.localities(class)),
            "endpoint": names(&endpoint.allowed),
        });
        let localities =
            match decide_inference(&policy, class, &endpoint.allowed, provider.locality) {
                InferenceDecision::Allow { localities } => localities,
                InferenceDecision::Deny { reason } => {
                    detail["refused"] = serde_json::json!(format!("{reason:?}"));
                    return WorkerModel::EgressDenied(EgressRecord {
                        allowed: false,
                        detail,
                    });
                }
            };
        detail["localities"] = serde_json::json!(names(&localities));
        let rules = EgressRules {
            allowed: localities,
            plain_http_to_loopback: endpoint.plain_http_to_loopback,
        };
        let identity = profile.capabilities["model_identity"]
            .as_str()
            .filter(|identity| *identity != "UNVERIFIABLE")
            .map(String::from);
        let credentials = Arc::new(WindowsCredentials);
        match crate::providers::gateway_with_rules(&provider, &pin.model, credentials, rules) {
            Ok(gateway) => WorkerModel::Provider {
                gateway: Box::new(gateway),
                database: database.clone(),
                pin: pin.clone(),
                identity,
                egress: EgressRecord {
                    allowed: true,
                    detail,
                },
            },
            Err(reason) => WorkerModel::Missing(reason),
        }
    }
}

/// Why a pinned model cannot be used now.
enum PinProblem {
    /// The run waits (`PROVIDER_UNAVAILABLE`) until it can be used again.
    Unavailable(String),
    /// The run cannot be served by this build at all.
    Missing(String),
}

/// The pinned provider and profile, if they are still exactly as pinned (architecture.md §8.2):
/// both enabled, and the same protocol, adapter version and profile version. Read before every
/// model call, so a change during a pass of the worker stops the run before its next call.
fn check_pin(
    pin: &ModelPin,
    database: &Database,
) -> Result<(ProviderRecord, ModelProfileRecord), PinProblem> {
    let unavailable = |what: &str, error: &dyn std::fmt::Display| {
        PinProblem::Unavailable(format!("{what}: {error}"))
    };
    let reader = database
        .reader()
        .map_err(|error| unavailable("database", &error))?;
    let provider = ledger::provider(&reader, &pin.provider)
        .map_err(|error| unavailable("provider", &error))?
        .ok_or_else(|| PinProblem::Missing(format!("no provider `{}`", pin.provider)))?;
    if !provider.enabled {
        return Err(PinProblem::Unavailable(format!(
            "the provider `{}` is disabled",
            pin.provider
        )));
    }
    let profile = ledger::model_profile(&reader, &pin.provider, &pin.model)
        .map_err(|error| unavailable("model profile", &error))?
        .filter(|profile| profile.enabled)
        .ok_or_else(|| {
            PinProblem::Unavailable(format!(
                "the model `{}` is not enabled for `{}`",
                pin.model, pin.provider
            ))
        })?;
    let adapter_version = adapter_for(&provider.protocol).map(|adapter| adapter.version());
    if pin.protocol.as_deref() != Some(provider.protocol.as_str())
        || pin.adapter_version.as_deref() != adapter_version
        || pin.profile_version != Some(profile.version)
    {
        return Err(PinProblem::Unavailable(format!(
            "the run was pinned to {}/{} with protocol {:?}, adapter {:?}, profile {:?}; now \
             protocol {}, adapter {:?}, profile {} (qualify the model again, or start a new run)",
            pin.provider,
            pin.model,
            pin.protocol,
            pin.adapter_version,
            pin.profile_version,
            provider.protocol,
            adapter_version,
            profile.version
        )));
    }
    Ok((provider, profile))
}

impl ModelGateway for WorkerModel {
    async fn call(&self, request: ModelRequest) -> Result<Vec<StreamEvent>, ModelError> {
        match self {
            #[cfg(feature = "dev-fakes")]
            WorkerModel::Script(script) => script.call(request).await,
            WorkerModel::Provider {
                gateway,
                database,
                pin,
                identity,
                ..
            } => {
                let reply = gateway.complete(&request).await?;
                // Another model answered than the one qualified (§5.1): the profile drops to
                // UNTESTED and its version rises, so the run waits before its next model call.
                if let (Some(expected), Some(reported)) = (identity, &reply.reported_model)
                    && expected != reported
                {
                    let changed = ledger::model_identity_changed(
                        database,
                        &pin.provider,
                        &pin.model,
                        expected,
                        reported,
                        delego_domain::EventId::new(&mut delego_domain::SystemIds),
                        SystemClock.now(),
                    );
                    if let Err(error) = changed {
                        tracing::warn!(%error, "model identity change not recorded");
                    }
                }
                Ok(reply.events)
            }
            WorkerModel::Unavailable(reason) | WorkerModel::Missing(reason) => {
                let _ = request;
                Err(ModelError::Unsupported(reason.clone()))
            }
            // The engine stops the run on the refused decision before it calls.
            WorkerModel::EgressDenied(_) => {
                let _ = request;
                Err(ModelError::Refused(
                    "refused by the data policy".to_string(),
                ))
            }
        }
    }

    fn availability(&self) -> Result<(), String> {
        match self {
            WorkerModel::Unavailable(reason) => Err(reason.clone()),
            WorkerModel::Provider { database, pin, .. } => match check_pin(pin, database) {
                Ok(_) => Ok(()),
                Err(PinProblem::Unavailable(reason) | PinProblem::Missing(reason)) => Err(reason),
            },
            _ => Ok(()),
        }
    }

    fn egress(&self) -> Option<EgressRecord> {
        match self {
            WorkerModel::Provider { egress, .. } | WorkerModel::EgressDenied(egress) => {
                Some(egress.clone())
            }
            _ => None,
        }
    }
}

pub async fn run(paths: Paths) -> Result<(), String> {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let database =
        Arc::new(Database::open(&paths.database(), clock.as_ref()).map_err(|e| e.to_string())?);
    let wake = Arc::new(Notify::new());
    let mut pipe = crate::ctl::connect(&paths).await?;
    write_envelope(
        &mut pipe,
        &request(Message::WorkerHello(WorkerHello {
            version: env!("CARGO_PKG_VERSION").to_string(),
        })),
    )
    .await
    .map_err(|e| e.to_string())?;
    let woken = wake.clone();
    tokio::spawn(async move {
        loop {
            match read_envelope(&mut pipe).await {
                Ok(Some(envelope)) if matches!(envelope.message, Message::WorkerWake(_)) => {
                    woken.notify_one()
                }
                Ok(Some(_)) => {}
                // Core is gone; its job stops this process, or it exits here.
                _ => std::process::exit(0),
            }
        }
    });
    let worker = format!("worker-{}", std::process::id());
    let reads =
        crate::reading::Reader::contained(&paths.data, crate::reading::AT_ONCE_IN_THE_WORKER);
    tracing::info!(%worker, "worker ready");
    let driver = Driver {
        database,
        clock,
        paths,
        reads,
        worker,
        lanes: Rc::new(RefCell::new(Lanes::default())),
        backoff: Rc::new(RefCell::new(Backoff::default())),
        wake,
    };
    tokio::task::LocalSet::new()
        .run_until(driver.drive_runs())
        .await
}

/// What every run's task needs, shared by the worker's tasks on its one thread.
#[derive(Clone)]
struct Driver {
    database: Arc<Database>,
    clock: Arc<dyn Clock>,
    paths: Paths,
    /// One for all the runs, so together they read so many files at once.
    reads: Arc<dyn ReadsDocuments>,
    worker: String,
    lanes: Rc<RefCell<Lanes>>,
    /// The runs whose last drive failed, and when each may be driven again.
    backoff: Rc<RefCell<Backoff>>,
    wake: Arc<Notify>,
}

impl Driver {
    /// Starts every run that may be driven and has room in its lane, then waits to look again.
    async fn drive_runs(self) -> Result<(), String> {
        let mut last_reconcile: Option<Instant> = None;
        loop {
            let reader = self.database.reader().map_err(|e| e.to_string())?;
            // Closing a cancelled run calls nothing: it goes in the checks lane.
            let closing: BTreeSet<String> = ledger::runs_to_close(&reader)
                .map_err(|e| e.to_string())?
                .into_iter()
                .collect();
            for run in ledger::runnable_runs(&reader).map_err(|e| e.to_string())? {
                let purpose = if closing.contains(&run) {
                    Purpose::Close
                } else {
                    Purpose::Work
                };
                self.start(run, purpose);
            }
            if last_reconcile.is_none_or(|at| at.elapsed() >= RECONCILE_EVERY) {
                for run in ledger::runs_waiting(&reader, WaitingReason::Reconciliation)
                    .map_err(|e| e.to_string())?
                {
                    self.start(run, Purpose::Reconcile);
                }
                last_reconcile = Some(Instant::now());
            }
            drop(reader);
            tokio::select! {
                _ = self.wake.notified() => {}
                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
            }
        }
    }

    /// Drives `run` for `purpose` as its own task, if no task drives it now, the purpose's lane
    /// has room and its last failed drive for that purpose has waited its pause; when it stops,
    /// its room is freed and the worker looks for runs again at once.
    fn start(&self, run: String, purpose: Purpose) {
        if !self.backoff.borrow().allows(&run, purpose, Instant::now()) {
            return;
        }
        if !self.lanes.borrow_mut().start(&run, purpose.lane()) {
            return;
        }
        let driver = self.clone();
        tokio::task::spawn_local(async move {
            // Frees the room however the task ends, a panic included, so the run is driven
            // again by the next look.
            let _driving = Driving {
                lanes: driver.lanes.clone(),
                run: run.clone(),
                wake: driver.wake.clone(),
            };
            let well = drive(
                &driver.database,
                &driver.clock,
                &driver.paths,
                &driver.reads,
                &driver.worker,
                &run,
                purpose == Purpose::Reconcile,
            )
            .await;
            driver
                .backoff
                .borrow_mut()
                .ended(&run, purpose, well, Instant::now());
        });
    }
}

/// A run being driven: dropped when its task ends, it frees the run's room and wakes the
/// worker to look for runs again.
struct Driving {
    lanes: Rc<RefCell<Lanes>>,
    run: String,
    wake: Arc<Notify>,
}

impl Drop for Driving {
    fn drop(&mut self) {
        self.lanes.borrow_mut().finish(&self.run);
        self.wake.notify_one();
    }
}

/// Drives `run` once; whether the drive ended well (`false`: it is driven again after a pause).
async fn drive(
    database: &Arc<Database>,
    clock: &Arc<dyn Clock>,
    paths: &Paths,
    reads: &Arc<dyn ReadsDocuments>,
    worker: &str,
    run: &str,
    reconcile: bool,
) -> bool {
    let Ok(id) = run.parse::<RunId>() else {
        tracing::error!(%run, "stored run id unreadable");
        return false;
    };
    let config = database
        .reader()
        .map_err(|e| e.to_string())
        .and_then(|reader| ledger::run(&reader, id).map_err(|e| e.to_string()))
        .and_then(|record| record.ok_or_else(|| "no such run".to_string()))
        .and_then(|record| {
            let workspace = record
                .workspace_id
                .parse::<WorkspaceId>()
                .map_err(|_| "workspace id unreadable".to_string())?;
            let config = serde_json::from_value::<RunConfig>(record.pinned_config)
                .map_err(|e| e.to_string())?;
            Ok((config, workspace, record.cancel_requested))
        });
    let (config, workspace, cancel_requested) = match config {
        Ok(found) => found,
        Err(error) => {
            tracing::error!(%run, %error, "run configuration unreadable");
            return false;
        }
    };
    let mut limits = Limits::default();
    if let Some(ttl) = config.approval_ttl_ms {
        limits.approval_ttl = Duration::from_millis(ttl);
    }
    // Ninth independent review, 30 Nov 2026: a run that uses a tool server's tool is not driven
    // while the approved tools cannot be read, before its lease is claimed: none of its calls is
    // refused, and none of its operations closed, for a tool that only looks gone. A run whose
    // cancellation was asked for is closed without them (tenth independent review): the flag is
    // never cleared once set, and the engine closes such a run before any step, so no call of
    // it reaches the dispatcher.
    let uses_mcp = !cancel_requested
        && config
            .tools
            .iter()
            .chain(config.tool_pins.iter().flatten().map(|pin| &pin.tool_id))
            .any(|tool| tool.starts_with(delego_tools::mcp::ID_PREFIX));
    let registry = match crate::tools::registry(paths, database, clock, reads, uses_mcp) {
        Ok(registry) => registry,
        Err(error) => {
            tracing::warn!(%run, %error, "run not driven");
            return false;
        }
    };
    let dispatcher = Dispatcher::new(
        database.clone(),
        registry,
        Arc::new(WindowsCredentials),
        clock.clone(),
        limits,
    );
    let engine = Engine::new(
        database.clone(),
        dispatcher,
        WorkerModel::for_run(&config, database, workspace),
        Arc::new(crate::sealer::DpapiSealer::for_data(paths)),
        clock.clone(),
        worker,
        LEASE_MS,
    );
    let result = if reconcile {
        engine.reconcile(id).await
    } else {
        engine.drive(id).await
    };
    match result {
        Ok(Drive::Busy) => true,
        Ok(outcome) => {
            tracing::info!(%run, ?outcome, "run driven");
            true
        }
        Err(error) => {
            tracing::warn!(%run, %error, "run not driven");
            false
        }
    }
}
