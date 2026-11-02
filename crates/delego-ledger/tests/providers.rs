//! Providers and model profiles (M2 T2.8): user configuration written by Core, every change an
//! event on the workspace stream, endpoints fixed once added, model ids only as given.

use delego_domain::{Clock, EventId, Locality, SystemIds, Timestamp, WorkspaceId};
use delego_ledger::{
    LedgerError, NewProvider, ProviderAuth, StreamId, add_provider, create_workspace, enable_model,
    model_profile, model_profiles, provider, providers, set_provider_enabled, verify_chain,
};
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
    let first =
        enable_model(&database, workspace, "p", "model-x:8b", "1", event(), NOW).expect("enable");
    assert_eq!(
        (first.model_id.as_str(), first.version, first.enabled),
        ("model-x:8b", 1, true)
    );
    assert_eq!(first.adapter_version, "1");
    let again =
        enable_model(&database, workspace, "p", "model-x:8b", "1", event(), NOW).expect("again");
    assert_eq!(again, first, "enabling again changes nothing");
    enable_model(&database, workspace, "p", "model-y", "1", event(), NOW).expect("second");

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
        enable_model(&database, workspace, "absent", "m", "1", event(), NOW),
        Err(LedgerError::UnknownProvider)
    ));
    assert!(enable_model(&database, workspace, "p", "", "1", event(), NOW).is_err());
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
            "updated_at"
        ]
    );
}
