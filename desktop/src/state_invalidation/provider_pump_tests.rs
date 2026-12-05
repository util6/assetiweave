use super::*;
use crate::state_invalidation::pump::Trigger;
use rusqlite::Connection;
use std::sync::{Arc, Mutex};

fn temp_control_plane() -> (tempfile::TempDir, Connection, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("temp dir");
    let db_path = dir.path().join("control_plane.sqlite");
    let writer = Connection::open(&db_path).expect("open writer");
    writer
        .execute_batch("CREATE TABLE provider_instances (instance_id TEXT PRIMARY KEY);")
        .expect("create schema");
    (dir, writer, db_path)
}

#[test]
fn emits_providers_when_another_connection_commits() {
    let (_dir, writer, db_path) = temp_control_plane();
    let bell = RevisionBell::open_read_only(&db_path).expect("open doorbell");

    let emitted: Arc<Mutex<Vec<StateInvalidatedPayload>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&emitted);
    let mut pump = ProviderPump::new(
        bell,
        Box::new(|| "tenant-a".to_string()),
        Box::new(|| true),
        Box::new(move |payload| sink.lock().expect("lock").push(payload)),
    )
    .expect("pump");

    // No external commit yet: an idle control plane stays silent.
    assert!(pump.check(Trigger::Tick).is_none());
    assert!(emitted.lock().expect("lock").is_empty());

    // Another connection commits provider state.
    writer
        .execute(
            "INSERT INTO provider_instances (instance_id) VALUES ('claude')",
            [],
        )
        .expect("write provider state");

    let payload = pump.check(Trigger::Tick).expect("providers emitted");
    assert_eq!(payload.tenant_id, "tenant-a");
    assert_eq!(payload.domains, vec!["providers".to_string()]);
    assert_eq!(emitted.lock().expect("lock").len(), 1);

    // Subsequent checks without a new commit are silent on both triggers.
    assert!(pump.check(Trigger::Tick).is_none());
    assert!(pump.check(Trigger::Focus).is_none());
    assert_eq!(emitted.lock().expect("lock").len(), 1);
}

#[test]
fn seeds_data_version_so_startup_is_not_a_change() {
    let (_dir, _writer, db_path) = temp_control_plane();
    let bell = RevisionBell::open_read_only(&db_path).expect("open doorbell");
    let mut pump = ProviderPump::new(
        bell,
        Box::new(|| "tenant-a".to_string()),
        Box::new(|| true),
        Box::new(|_payload| panic!("startup must not emit")),
    )
    .expect("pump");

    assert!(pump.check(Trigger::Focus).is_none());
}
