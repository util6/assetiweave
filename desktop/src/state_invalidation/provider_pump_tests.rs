use super::*;
use rusqlite::Connection;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Mutex,
};

fn temp_control_plane() -> (tempfile::TempDir, Connection, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("temp dir");
    let db_path = dir.path().join("control_plane.sqlite");
    let writer = Connection::open(&db_path).expect("open writer");
    writer
        .execute_batch("CREATE TABLE provider_instances (instance_id TEXT PRIMARY KEY);")
        .expect("create schema");
    (dir, writer, db_path)
}

#[tokio::test]
async fn emits_providers_and_runs_refresh_hook_when_another_connection_commits() {
    let (_dir, writer, db_path) = temp_control_plane();
    let bell = RevisionBell::open_read_only(&db_path).expect("open doorbell");

    let events: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));
    let hook_events = Arc::clone(&events);
    let hook_calls = Arc::new(AtomicUsize::new(0));
    let hook_calls_ref = Arc::clone(&hook_calls);
    let on_change: ProviderChangeHook = Box::new(move || {
        let hook_events = Arc::clone(&hook_events);
        let hook_calls_ref = Arc::clone(&hook_calls_ref);
        Box::pin(async move {
            hook_calls_ref.fetch_add(1, Ordering::SeqCst);
            hook_events.lock().expect("lock").push("refresh");
        })
    });

    let emitted: Arc<Mutex<Vec<StateInvalidatedPayload>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&emitted);
    let emit_events = Arc::clone(&events);
    let mut pump = ProviderPump::new(
        bell,
        Box::new(|| "tenant-a".to_string()),
        Box::new(|| true),
        Some(on_change),
        Box::new(move |payload| {
            emit_events.lock().expect("lock").push("emit");
            sink.lock().expect("lock").push(payload);
        }),
    )
    .expect("pump");

    // No external commit yet: an idle control plane stays silent.
    assert!(pump.check().await.is_none());
    assert!(emitted.lock().expect("lock").is_empty());
    assert_eq!(hook_calls.load(Ordering::SeqCst), 0);

    // Another connection commits provider state.
    writer
        .execute(
            "INSERT INTO provider_instances (instance_id) VALUES ('claude')",
            [],
        )
        .expect("write provider state");

    let payload = pump.check().await.expect("providers emitted");
    assert_eq!(payload.tenant_id, "tenant-a");
    assert_eq!(payload.domains, vec![PROVIDERS_DOMAIN_TOKEN.to_string()]);
    assert_eq!(emitted.lock().expect("lock").len(), 1);
    assert_eq!(hook_calls.load(Ordering::SeqCst), 1);
    assert_eq!(*events.lock().expect("lock"), vec!["refresh", "emit"]);

    // Subsequent checks without a new commit are silent.
    assert!(pump.check().await.is_none());
    assert_eq!(emitted.lock().expect("lock").len(), 1);
    assert_eq!(hook_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn seeds_data_version_so_startup_is_not_a_change() {
    let (_dir, _writer, db_path) = temp_control_plane();
    let bell = RevisionBell::open_read_only(&db_path).expect("open doorbell");
    let mut pump = ProviderPump::new(
        bell,
        Box::new(|| "tenant-a".to_string()),
        Box::new(|| true),
        None,
        Box::new(|_payload| panic!("startup must not emit")),
    )
    .expect("pump");

    assert!(pump.check().await.is_none());
}
