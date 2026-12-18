use super::*;
use crate::backend::domain::{SourceKind, SourceOrigin, SourceScannerKind};
use crate::backend::store::Database;
use uuid::Uuid;

#[tokio::test]
async fn sqlx_source_repo_upserts_lists_and_filters_skill_sources() {
    let db_path =
        std::env::temp_dir().join(format!("assetiweave-source-sqlx-{}.sqlite", Uuid::new_v4()));
    let database = Database::open_async(&db_path).await.expect("open database");
    let regular_source = test_source("regular", SourceScannerKind::Mixed);
    let skill_source = test_source("skill", SourceScannerKind::Skill);

    upsert_source_sqlx(database.pool(), &regular_source)
        .await
        .expect("upsert regular source");
    upsert_source_sqlx(database.pool(), &skill_source)
        .await
        .expect("upsert skill source");
    let all_sources = load_sources_sqlx(database.pool())
        .await
        .expect("load all sources");
    let skill_sources = load_skill_sources_sqlx(database.pool())
        .await
        .expect("load skill sources");
    let loaded_skill_source = load_source_sqlx(database.pool(), &skill_source.id)
        .await
        .expect("load source");
    let missing_source = load_source_sqlx(database.pool(), "missing")
        .await
        .expect("load missing source");

    assert_eq!(all_sources.len(), 2);
    assert_eq!(skill_sources.len(), 2);
    assert_eq!(
        loaded_skill_source.expect("load source by id").id,
        skill_source.id
    );
    assert!(missing_source.is_none());
    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_source_repo_stores_and_loads_home_paths() {
    let db_path =
        std::env::temp_dir().join(format!("assetiweave-source-home-{}.sqlite", Uuid::new_v4()));
    let database = Database::open_async(&db_path).await.expect("open database");
    let mut source = test_source("home-source", SourceScannerKind::Skill);
    source.root_path = "~/portable-source-test".to_string();
    source.repo_root = Some("~/code-space".to_string());

    upsert_source_sqlx(database.pool(), &source)
        .await
        .expect("upsert source");
    let loaded = load_source_sqlx(database.pool(), &source.id)
        .await
        .expect("round trip source")
        .expect("stored source");

    assert_eq!(loaded.root_path, "~/portable-source-test");
    assert_eq!(loaded.repo_root.as_deref(), Some("~/code-space"));
    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_source_repo_decodes_source_row_and_detects_invalid_json() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-source-decode-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let mut source = test_source("json-test", SourceScannerKind::Mixed);
    source.include_globs = vec!["*.md".to_string(), "*.txt".to_string()];
    source.exclude_globs = vec!["node_modules/**".to_string()];

    upsert_source_sqlx(database.pool(), &source)
        .await
        .expect("upsert source");
    let loaded = load_source_sqlx(database.pool(), &source.id)
        .await
        .expect("load source")
        .expect("source exists");
    assert_eq!(loaded.include_globs, vec!["*.md", "*.txt"]);
    assert_eq!(loaded.exclude_globs, vec!["node_modules/**"]);
    assert_eq!(loaded.repo_root, None);

    // Now corrupt include_globs_json with invalid JSON
    sqlx::query("UPDATE skill_sources SET include_globs_json = '{not_valid_json' WHERE id = ?1")
        .bind(&source.id)
        .execute(database.pool())
        .await
        .expect("corrupt row");

    // Loading should return an error and NOT swallow it into an empty vec
    let err = load_source_sqlx(database.pool(), &source.id)
        .await
        .expect_err("should fail on invalid JSON");
    assert_eq!(err.code(), "storage_error");

    drop(database);
    cleanup_database(&db_path);
}

fn test_source(id: &str, scanner_kind: SourceScannerKind) -> Source {
    Source {
        id: id.to_string(),
        name: id.to_string(),
        kind: SourceKind::Local,
        root_path: format!("/tmp/{id}"),
        scanner_kind,
        source_origin: SourceOrigin::LocalFolder,
        repo_root: None,
        scan_root: String::new(),
        git_remote_url: None,
        git_branch: None,
        git_commit_sha: None,
        git_last_fetched_at: None,
        git_sync_status: None,
        origin_app_kind: None,
        origin_provider_id: None,
        include_globs: vec!["**/*".to_string()],
        exclude_globs: Vec::new(),
        default_kind: if matches!(scanner_kind, SourceScannerKind::Skill) {
            Some(AssetKind::Skill)
        } else {
            None
        },
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    }
}

fn cleanup_database(db_path: &std::path::Path) {
    let _ = std::fs::remove_file(db_path);
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
}
