//! Providers and model profiles (M2 T2.8, T2.9): user configuration written by Core, every change
//! an event on the workspace stream, endpoints fixed once added, model ids only as given;
//! qualifications and identity changes raise the profile version.

use delego_domain::{Clock, EventId, Locality, RunId, SystemIds, TaskId, Timestamp, WorkspaceId};
use delego_ledger::{
    LedgerError, NewProvider, NewRun, ProviderAuth, StreamId, add_provider, create_run,
    create_workspace, enable_model, model_identity_changed, model_profile, model_profiles,
    provider, providers, record_qualification, remove_provider, set_provider_enabled, verify_chain,
};
use delego_ledger::{data_policy, set_data_policy};
use delego_policy::DataPolicy;
use delego_storage::Database;
use delego_storage::rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const NOW: Timestamp = Timestamp::from_unix_millis(1_793_500_000_000);

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        NOW
    }
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

fn workspace(name: &str) -> (Database, PathBuf, WorkspaceId) {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "providers-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("delego.db");
    let database = Database::open(&path, &FixedClock).expect("open");
    let workspace = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, workspace, "w", event(), NOW).expect("workspace");
    (database, path, workspace)
}

fn hosted(id: &str) -> NewProvider {
    NewProvider {
        id: id.to_string(),
        protocol: "family-a".to_string(),
        base_url: "https://models.example.test/v1".to_string(),
        auth: ProviderAuth::Bearer,
        credential_ref: Some(format!("delego/provider/{id}")),
        locality: None,
    }
}

fn event_kinds(path: &Path, workspace: WorkspaceId) -> Vec<String> {
    let raw = Connection::open(path).expect("raw");
    let mut statement = raw
        .prepare("SELECT kind FROM events WHERE stream_id = ?1 ORDER BY seq")
        .expect("query");
    statement
        .query_map([workspace.to_string()], |r| r.get(0))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("kinds")
}

#[test]
fn a_provider_is_added_listed_and_recorded_as_an_event() {
    let (database, path, workspace) = workspace("add");
    add_provider(&database, workspace, hosted("hosted"), event(), NOW).expect("add");
    let local = NewProvider {
        id: "local".to_string(),
        protocol: "family-b".to_string(),
        base_url: "http://127.0.0.1:11434/v1".to_string(),
        auth: ProviderAuth::None,
        credential_ref: None,
        locality: Some(Locality::Local),
    };
    add_provider(&database, workspace, local, event(), NOW).expect("add local");

    let reader = database.reader().expect("reader");
    let all = providers(&reader).expect("list");
    let ids: Vec<&str> = all.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["hosted", "local"]);
    let hosted = provider(&reader, "hosted").expect("read").expect("present");
    assert_eq!(hosted.auth, ProviderAuth::Bearer);
    assert_eq!(
        hosted.credential_ref.as_deref(),
        Some("delego/provider/hosted")
    );
    assert!(hosted.enabled, "a new provider is enabled");
    assert_eq!(
        provider(&reader, "local")
            .expect("read")
            .expect("present")
            .locality,
        Some(Locality::Local)
    );
    assert!(provider(&reader, "absent").expect("read").is_none());
    assert_eq!(
        event_kinds(&path, workspace),
        ["workspace.created", "provider.added", "provider.added"]
    );
    let chain = verify_chain(&reader, &StreamId::Workspace(workspace)).expect("verify");
    assert_eq!((chain.events, chain.broken), (3, None));
}

#[test]
fn a_provider_id_is_taken_once_and_its_endpoint_never_changes() {
    let (database, _, workspace) = workspace("unique");
    add_provider(&database, workspace, hosted("p"), event(), NOW).expect("add");
    let mut elsewhere = hosted("p");
    elsewhere.base_url = "https://elsewhere.example.test/v1".to_string();
    assert!(matches!(
        add_provider(&database, workspace, elsewhere, event(), NOW),
        Err(LedgerError::ProviderExists)
    ));
    let reader = database.reader().expect("reader");
    assert_eq!(
        provider(&reader, "p")
            .expect("read")
            .expect("present")
            .base_url,
        "https://models.example.test/v1"
    );
}

#[test]
fn a_key_is_named_exactly_when_the_provider_authenticates() {
    let (database, _, workspace) = workspace("auth");
    let mut no_reference = hosted("a");
    no_reference.credential_ref = None;
    assert!(matches!(
        add_provider(&database, workspace, no_reference, event(), NOW),
        Err(LedgerError::InvalidOperation(_))
    ));
    let mut reference_without_auth = hosted("b");
    reference_without_auth.auth = ProviderAuth::None;
    assert!(matches!(
        add_provider(&database, workspace, reference_without_auth, event(), NOW),
        Err(LedgerError::InvalidOperation(_))
    ));
    let mut empty_id = hosted("c");
    empty_id.id = String::new();
    assert!(add_provider(&database, workspace, empty_id, event(), NOW).is_err());
    let reader = database.reader().expect("reader");
    assert!(
        providers(&reader).expect("list").is_empty(),
        "nothing half-added"
    );
}

#[test]
fn disabling_and_enabling_are_events_and_repeating_one_changes_nothing() {
    let (database, path, workspace) = workspace("enable");
    add_provider(&database, workspace, hosted("p"), event(), NOW).expect("add");
    set_provider_enabled(&database, workspace, "p", false, event(), NOW).expect("disable");
    set_provider_enabled(&database, workspace, "p", false, event(), NOW).expect("again");
    let reader = database.reader().expect("reader");
    assert!(
        !provider(&reader, "p")
            .expect("read")
            .expect("present")
            .enabled
    );
    set_provider_enabled(&database, workspace, "p", true, event(), NOW).expect("enable");
    assert_eq!(
        event_kinds(&path, workspace),
        [
            "workspace.created",
            "provider.added",
            "provider.disabled",
            "provider.enabled"
        ]
    );
    assert!(matches!(
        set_provider_enabled(&database, workspace, "absent", true, event(), NOW),
        Err(LedgerError::UnknownProvider)
    ));
}

#[test]
fn a_model_is_enabled_once_with_profile_version_one() {
    let (database, path, workspace) = workspace("model");
    add_provider(&database, workspace, hosted("p"), event(), NOW).expect("add");
    let first = enable_model(
        &database,
        workspace,
        "p",
        "model-x:8b",
        "1",
        None,
        event(),
        NOW,
    )
    .expect("enable");
    assert_eq!(
        (first.model_id.as_str(), first.version, first.enabled),
        ("model-x:8b", 1, true)
    );
    assert_eq!(first.adapter_version, "1");
    let again = enable_model(
        &database,
        workspace,
        "p",
        "model-x:8b",
        "1",
        None,
        event(),
        NOW,
    )
    .expect("again");
    assert_eq!(again, first, "enabling again changes nothing");
    enable_model(
        &database,
        workspace,
        "p",
        "model-y",
        "1",
        None,
        event(),
        NOW,
    )
    .expect("second");

    let reader = database.reader().expect("reader");
    let models: Vec<String> = model_profiles(&reader, "p")
        .expect("list")
        .into_iter()
        .map(|profile| profile.model_id)
        .collect();
    assert_eq!(models, ["model-x:8b", "model-y"]);
    assert!(
        model_profile(&reader, "p", "model-z")
            .expect("read")
            .is_none()
    );
    assert_eq!(
        event_kinds(&path, workspace),
        [
            "workspace.created",
            "provider.added",
            "model.enabled",
            "model.enabled"
        ]
    );
    assert!(matches!(
        enable_model(&database, workspace, "absent", "m", "1", None, event(), NOW),
        Err(LedgerError::UnknownProvider)
    ));
    assert!(enable_model(&database, workspace, "p", "", "1", None, event(), NOW).is_err());
}

#[test]
fn no_secret_or_credential_value_is_ever_stored() {
    // The table has no column that could hold a key: only the reference's name.
    let (database, _, _) = workspace("columns");
    let reader = database.reader().expect("reader");
    let mut statement = reader
        .prepare("SELECT name FROM pragma_table_info('providers')")
        .expect("columns");
    let columns: Vec<String> = statement
        .query_map([], |r| r.get(0))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("names");
    assert_eq!(
        columns,
        [
            "id",
            "workspace_id",
            "protocol",
            "base_url",
            "auth",
            "credential_ref",
            "locality",
            "enabled",
            "created_at",
            "updated_at",
            // M5 T5.20: when the provider was removed, a time.
            "removed_at"
        ]
    );
}

#[test]
fn a_qualification_raises_the_profile_version_and_keeps_its_report() {
    let (database, path, workspace) = workspace("qualified");
    add_provider(&database, workspace, hosted("p"), event(), NOW).expect("add");
    enable_model(&database, workspace, "p", "m", "1", None, event(), NOW).expect("enable");
    let report = serde_json::json!({"model_identity": "m-2026",
        "capabilities": {"tool_calling": {"level": "NATIVE", "passed": 40, "runs": 40}}});
    let profile =
        record_qualification(&database, "p", "m", &report, event(), NOW).expect("recorded");
    assert_eq!(profile.version, 2, "runs pinned to version 1 now wait");
    assert_eq!(profile.capabilities, report);
    assert!(matches!(
        record_qualification(&database, "p", "absent", &report, event(), NOW),
        Err(LedgerError::InvalidOperation(_))
    ));
    let kinds = event_kinds(&path, workspace);
    assert_eq!(kinds.last().map(String::as_str), Some("model.qualified"));
    let raw = Connection::open(&path).expect("raw");
    let stored: String = raw
        .query_row(
            "SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.kind = 'model.qualified'",
            [],
            |r| r.get(0),
        )
        .expect("payload");
    assert!(
        stored.contains("m-2026"),
        "the report is the event's payload"
    );
}

#[test]
fn a_changed_model_identity_drops_every_capability_to_untested() {
    let (database, path, workspace) = workspace("identity");
    add_provider(&database, workspace, hosted("p"), event(), NOW).expect("add");
    enable_model(&database, workspace, "p", "m", "1", None, event(), NOW).expect("enable");
    let report = serde_json::json!({"model_identity": "m-2026",
        "capabilities": {"tool_calling": {"level": "NATIVE", "passed": 40, "runs": 40}}});
    record_qualification(&database, "p", "m", &report, event(), NOW).expect("recorded");

    let changed = model_identity_changed(&database, "p", "m", "m-2026", "m-2027", event(), NOW)
        .expect("changed");
    assert_eq!(changed.version, 3);
    assert_eq!(changed.capabilities["capabilities"], serde_json::json!({}));
    assert_eq!(
        changed.capabilities["identity_changed"]["reported"],
        "m-2027"
    );
    // Reported again by another call of the same run: nothing more changes.
    let again = model_identity_changed(&database, "p", "m", "m-2026", "m-2027", event(), NOW)
        .expect("again");
    assert_eq!(again.version, 3);
    let kinds = event_kinds(&path, workspace);
    assert_eq!(
        kinds
            .iter()
            .filter(|k| *k == "model.identity_changed")
            .count(),
        1
    );
}

#[test]
fn a_workspace_has_the_default_data_policy_until_it_sets_one() {
    let (database, path, workspace) = workspace("data-policy");
    let reader = database.reader().expect("reader");
    assert_eq!(
        data_policy(&reader, workspace).expect("read"),
        DataPolicy::default()
    );
    let lan = DataPolicy::default()
        .with(
            delego_domain::DataClass::Confidential,
            [Locality::Local, Locality::Lan].into(),
        )
        .expect("policy");
    set_data_policy(&database, workspace, &lan, event(), NOW).expect("set");
    set_data_policy(&database, workspace, &lan, event(), NOW).expect("set again");
    assert_eq!(data_policy(&reader, workspace).expect("read"), lan);
    let kinds = event_kinds(&path, workspace);
    assert_eq!(kinds.iter().filter(|k| *k == "data_policy.set").count(), 2);
}

/// M5 T5.20: removing a provider takes it from use for good and keeps it in the record. Its id
/// is never taken again, and a provider that a run not yet finished pinned is not removed.
#[test]
fn a_removed_provider_is_gone_for_use_but_kept_in_the_record() {
    let (database, path, workspace) = workspace("removed");
    add_provider(&database, workspace, hosted("p"), event(), NOW).expect("add");
    add_provider(&database, workspace, hosted("q"), event(), NOW).expect("add");
    enable_model(&database, workspace, "p", "m", "1", None, event(), NOW).expect("model");

    let run = RunId::new(&mut SystemIds);
    create_run(
        &database,
        NewRun {
            workspace,
            task: TaskId::new(&mut SystemIds),
            run,
            owner: "silviu".to_string(),
            goal: "g".to_string(),
            acceptance: serde_json::json!({}),
            pinned_config: serde_json::json!({"model": {"provider": "p", "model": "m"}}),
            deadline_at: None,
            follows: None,
        },
        event(),
        NOW,
    )
    .expect("run");
    let refused = remove_provider(&database, workspace, "p", event(), NOW);
    assert!(
        matches!(&refused, Err(LedgerError::ProviderInUse(runs)) if runs == &vec![run.to_string()]),
        "a run not yet finished uses it: {refused:?}"
    );
    Connection::open(&path)
        .expect("raw")
        .execute(
            "UPDATE runs SET status = 'SUCCEEDED' WHERE id = ?1",
            [run.to_string()],
        )
        .expect("finished");

    let removed = remove_provider(&database, workspace, "p", event(), NOW).expect("remove");
    assert_eq!(removed.credential_ref.as_deref(), Some("delego/provider/p"));
    let reader = database.reader().expect("reader");
    let listed: Vec<String> = providers(&reader)
        .expect("list")
        .into_iter()
        .map(|record| record.id)
        .collect();
    assert_eq!(listed, ["q"], "gone from the list");
    assert!(
        provider(&reader, "p").expect("read").is_none(),
        "gone for use"
    );
    assert!(
        !model_profile(&reader, "p", "m")
            .expect("read")
            .expect("kept")
            .enabled,
        "its models are disabled"
    );
    drop(reader);

    assert!(matches!(
        set_provider_enabled(&database, workspace, "p", true, event(), NOW),
        Err(LedgerError::UnknownProvider)
    ));
    assert!(matches!(
        enable_model(&database, workspace, "p", "m", "1", None, event(), NOW),
        Err(LedgerError::UnknownProvider)
    ));
    assert!(
        matches!(
            add_provider(&database, workspace, hosted("p"), event(), NOW),
            Err(LedgerError::ProviderExists)
        ),
        "its id is never taken again"
    );
    assert!(matches!(
        remove_provider(&database, workspace, "p", event(), NOW),
        Err(LedgerError::UnknownProvider)
    ));

    // In the record: the endpoint, when it was removed, and the event.
    let raw = Connection::open(&path).expect("raw");
    let (base_url, removed_at): (String, Option<i64>) = raw
        .query_row(
            "SELECT base_url, removed_at FROM providers WHERE id = 'p'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("kept");
    assert_eq!(base_url, "https://models.example.test/v1");
    assert_eq!(removed_at, Some(NOW.unix_millis()));
    assert_eq!(
        event_kinds(&path, workspace)
            .iter()
            .filter(|kind| kind.as_str() == "provider.removed")
            .count(),
        1
    );
    let check = verify_chain(&raw, &StreamId::Workspace(workspace)).expect("verify");
    assert!(check.broken.is_none());
}

/// M5 T5.5 (external audit F5): a model's context window is set when it is enabled, changed by
/// enabling it again with another one, and kept when enabled without one.
#[test]
fn a_models_context_window_is_set_when_it_is_enabled() {
    let (database, path, workspace) = workspace("window");
    add_provider(&database, workspace, hosted("p"), event(), NOW).expect("add");
    let profile = enable_model(
        &database,
        workspace,
        "p",
        "m",
        "1",
        Some(64_000),
        event(),
        NOW,
    )
    .expect("enable");
    assert_eq!(profile.context_window, Some(64_000));
    let again =
        enable_model(&database, workspace, "p", "m", "1", None, event(), NOW).expect("again");
    assert_eq!(again.context_window, Some(64_000), "kept without a new one");
    let changed = enable_model(
        &database,
        workspace,
        "p",
        "m",
        "1",
        Some(128_000),
        event(),
        NOW,
    )
    .expect("changed");
    assert_eq!(changed.context_window, Some(128_000));
    assert_eq!(
        changed.version, profile.version,
        "a run pins the window itself"
    );
    let kinds = event_kinds(&path, workspace);
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| kind.as_str() == "model.context_window_set")
            .count(),
        1
    );
    let unset =
        enable_model(&database, workspace, "p", "n", "1", None, event(), NOW).expect("another");
    assert_eq!(unset.context_window, None, "the engine's default applies");
}
