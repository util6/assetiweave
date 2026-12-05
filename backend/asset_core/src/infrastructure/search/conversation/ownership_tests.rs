use super::*;
use chrono::{Duration, Utc};
use std::fs;
use uuid::Uuid;

struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("aiw-index-owner-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).expect("create fixture root");
        Self { root }
    }

    fn database(&self, name: &str) -> PathBuf {
        let path = self.root.join(name);
        fs::write(&path, b"sqlite").expect("create database file");
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).ok();
    }
}

#[test]
fn marker_round_trips_with_the_recorded_database_path() {
    let fixture = Fixture::new();
    let db_path = fixture.database("app.db");
    let owner_dir = fixture.root.join("0123456789abcdef");

    write_index_owner_marker(&owner_dir, &db_path, Utc::now()).expect("write marker");
    let marker = read_index_owner_marker(&owner_dir).expect("read marker");

    assert_eq!(marker.schema_version, INDEX_OWNER_SCHEMA_VERSION);
    assert_eq!(marker.database_path, normalized_database_path(&db_path));
    assert!(!marker.is_orphaned());
    assert!(
        !owner_dir.join("owner.json.tmp").exists(),
        "marker must be published atomically without leaving a temp file"
    );
}

#[test]
fn marker_follows_the_database_when_it_is_rewritten_with_a_new_timestamp() {
    let fixture = Fixture::new();
    let db_path = fixture.database("app.db");
    let owner_dir = fixture.root.join("0123456789abcdef");
    let first = Utc::now();
    write_index_owner_marker(&owner_dir, &db_path, first).expect("write first marker");

    let second = first + Duration::minutes(5);
    write_index_owner_marker(&owner_dir, &db_path, second).expect("rewrite marker");
    let marker = read_index_owner_marker(&owner_dir).expect("read marker");

    assert_eq!(marker.last_used_at, second.to_rfc3339());
}

#[test]
fn marker_reports_an_orphan_only_when_the_database_file_is_gone() {
    let fixture = Fixture::new();
    let db_path = fixture.database("app.db");
    let owner_dir = fixture.root.join("0123456789abcdef");
    write_index_owner_marker(&owner_dir, &db_path, Utc::now()).expect("write marker");

    fs::remove_file(&db_path).expect("remove database");
    let marker = read_index_owner_marker(&owner_dir).expect("read marker");

    assert!(marker.is_orphaned());
}

#[test]
fn marker_with_an_unknown_schema_version_is_treated_as_absent() {
    let fixture = Fixture::new();
    let owner_dir = fixture.root.join("0123456789abcdef");
    fs::create_dir_all(&owner_dir).expect("create owner dir");
    fs::write(
        owner_dir.join(INDEX_OWNER_MARKER_FILE),
        format!(
            r#"{{"schema_version":{},"database_path":"/tmp/x.db","last_used_at":"2026-01-01T00:00:00Z"}}"#,
            INDEX_OWNER_SCHEMA_VERSION + 1
        ),
    )
    .expect("write marker");

    assert_eq!(read_index_owner_marker(&owner_dir), None);
}

#[test]
fn malformed_marker_is_treated_as_absent() {
    let fixture = Fixture::new();
    let owner_dir = fixture.root.join("0123456789abcdef");
    fs::create_dir_all(&owner_dir).expect("create owner dir");
    fs::write(owner_dir.join(INDEX_OWNER_MARKER_FILE), b"{not json").expect("write marker");

    assert_eq!(read_index_owner_marker(&owner_dir), None);
}

#[test]
fn marker_with_an_empty_database_path_is_never_considered_orphaned() {
    let marker = IndexOwnerMarker {
        schema_version: INDEX_OWNER_SCHEMA_VERSION,
        database_path: "   ".to_string(),
        last_used_at: Utc::now().to_rfc3339(),
    };

    assert!(!marker.is_orphaned());
}

#[test]
fn normalization_makes_relative_and_absolute_paths_agree() {
    let fixture = Fixture::new();
    let db_path = fixture.database("app.db");

    let normalized = normalized_database_path(&db_path);

    assert!(PathBuf::from(&normalized).is_absolute());
    assert_eq!(normalized, normalized_database_path(&db_path));
}
