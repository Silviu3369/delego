//! The worker (architecture.md §5.3): drives runs through the run engine.
//!
//! It connects to Core like any client (and checks Core like `ctl` does), announces itself, and
//! then drives every runnable run whenever Core wakes it and at least once a second. Runs that
//! wait for reconciliation are retried every few seconds. Core runs the worker in a kill-on-close
//! job, so the worker never outlives Core; fencing guards against a worker still finishing a
//! request when its successor starts.
//!
//! Models: providers arrive in M2. Until then a run can only use a model script, and only in
//! development builds (`dev-fakes`); any other run fails with `model_error_unsupported`.

use crate::clock::SystemClock;
use crate::paths::Paths;
use crate::wire::{read_envelope, request, write_envelope};
use delego_domain::{Clock, RunId, WaitingReason};
use delego_ledger as ledger;
use delego_models::{ModelError, ModelGateway, ModelRequest, StreamEvent};
use delego_protocol::{Message, WorkerHello};
use delego_runtime::{Drive, Engine, RunConfig};
use delego_secrets::WindowsCredentials;
use delego_storage::Database;
use delego_tools::{Dispatcher, Limits, Registry};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Notify;

const LEASE_MS: i64 = 30_000;
const RECONCILE_EVERY: Duration = Duration::from_secs(5);

/// The model a run uses in this build.
enum WorkerModel {
    #[cfg(feature = "dev-fakes")]
    Script(delego_models::dev_fakes::TurnScript),
    Missing(String),
}

impl WorkerModel {
    fn for_run(config: &RunConfig) -> WorkerModel {
        match &config.model_script {
            #[cfg(feature = "dev-fakes")]
            Some(script) => match delego_models::dev_fakes::TurnScript::from_json(script) {
                Ok(script) => WorkerModel::Script(script),
                Err(error) => WorkerModel::Missing(format!("invalid model script: {error}")),
            },
            #[cfg(not(feature = "dev-fakes"))]
            Some(_) => WorkerModel::Missing(
                "model scripts need a development build (dev-fakes)".to_string(),
            ),
            None => WorkerModel::Missing(
                "no model provider is configured (providers arrive in M2)".to_string(),
            ),
        }
    }
}

impl ModelGateway for WorkerModel {
    async fn call(&self, request: ModelRequest) -> Result<Vec<StreamEvent>, ModelError> {
        match self {
            #[cfg(feature = "dev-fakes")]
            WorkerModel::Script(script) => script.call(request).await,
            WorkerModel::Missing(reason) => {
                let _ = request;
                Err(ModelError::Unsupported(reason.clone()))
            }
        }
    }
}

fn registry(paths: &Paths) -> Registry {
    #[allow(unused_mut)]
    let mut registry = Registry::new();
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
    #[cfg(not(feature = "dev-fakes"))]
    let _ = paths;
    registry
}

pub async fn run(paths: Paths) -> Result<(), String> {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let database =
        Arc::new(Database::open(&paths.database(), clock.as_ref()).map_err(|e| e.to_string())?);
    let wake = Arc::new(Notify::new());
    let mut pipe = crate::ctl::connect(&paths).await?;
    write_envelope(&mut pipe, &request(Message::WorkerHello(WorkerHello {})))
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
    tracing::info!(%worker, "worker ready");
    let mut last_reconcile: Option<Instant> = None;
    loop {
        let reader = database.reader().map_err(|e| e.to_string())?;
        for run in ledger::runnable_runs(&reader).map_err(|e| e.to_string())? {
            drive(&database, &clock, &paths, &worker, &run, false).await;
        }
        if last_reconcile.is_none_or(|at| at.elapsed() >= RECONCILE_EVERY) {
            for run in ledger::runs_waiting(&reader, WaitingReason::Reconciliation)
                .map_err(|e| e.to_string())?
            {
                drive(&database, &clock, &paths, &worker, &run, true).await;
            }
            last_reconcile = Some(Instant::now());
        }
        drop(reader);
        tokio::select! {
            _ = wake.notified() => {}
            _ = tokio::time::sleep(Duration::from_secs(1)) => {}
        }
    }
}

async fn drive(
    database: &Arc<Database>,
    clock: &Arc<dyn Clock>,
    paths: &Paths,
    worker: &str,
    run: &str,
    reconcile: bool,
) {
    let Ok(id) = run.parse::<RunId>() else {
        tracing::error!(%run, "stored run id unreadable");
        return;
    };
    let config = database
        .reader()
        .map_err(|e| e.to_string())
        .and_then(|reader| ledger::run(&reader, id).map_err(|e| e.to_string()))
        .and_then(|record| record.ok_or_else(|| "no such run".to_string()))
        .and_then(|record| {
            serde_json::from_value::<RunConfig>(record.pinned_config).map_err(|e| e.to_string())
        });
    let config = match config {
        Ok(config) => config,
        Err(error) => {
            tracing::error!(%run, %error, "run configuration unreadable");
            return;
        }
    };
    let mut limits = Limits::default();
    if let Some(ttl) = config.approval_ttl_ms {
        limits.approval_ttl = Duration::from_millis(ttl);
    }
    let dispatcher = Dispatcher::new(
        database.clone(),
        registry(paths),
        Arc::new(WindowsCredentials),
        clock.clone(),
        limits,
    );
    let engine = Engine::new(
        database.clone(),
        dispatcher,
        WorkerModel::for_run(&config),
        Arc::new(crate::sealer::DpapiSealer),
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
        Ok(Drive::Busy) => {}
        Ok(outcome) => tracing::info!(%run, ?outcome, "run driven"),
        Err(error) => tracing::warn!(%run, %error, "run not driven"),
    }
}
