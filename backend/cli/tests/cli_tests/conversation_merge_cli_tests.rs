use asset_service::AppService;
use std::path::Path;

use assert_cmd::Command;
use asset_service::conversations::{
    import_conversation_sessions_sqlx, upsert_conversation_stream_sqlx,
};
use asset_service::conversations::{
    ConversationSourceKind, ConversationStream, NormalizedConversationSession,
    NormalizedConversationTurn,
};
use asset_service::RuntimeRole;
use serde_json::Value;
use tempfile::TempDir;

fn aiwc(home: &Path) -> Command {
    let mut command = Command::cargo_bin("aiwc").expect("aiwc binary is built");
    command
        .env("HOME", home)
        .env("ASSETIWEAVE_HOME", home)
        .env("ASSETIWEAVE_DB_PATH", home.join("app.db"))
        .env("ASSETIWEAVE_MEMORY_ROOT", home.join("memories"));
    command
}

async fn seed_device(home: &Path, source_id: &str, ext_id: &str, keyword: &str) {
    let runtime = AppService::bootstrap_runtime(home.join("app.db"), RuntimeRole::Cli)
        .await
        .expect("bootstrap runtime");
    let service = AppService::from_runtime(&runtime);
    let now = "2026-12-20T00:00:00Z".to_string();
    let stream = ConversationStream {
        id: source_id.to_string(),
        adapter_id: "codex".to_string(),
        name: "merge cli test".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "/tmp/merge-cli-src".to_string(),
        config_json: None,
        created_at: now.clone(),
        updated_at: now,
    };
    upsert_conversation_stream_sqlx(service.pool(), &stream)
        .await
        .unwrap();
    let session = NormalizedConversationSession {
        external_id: ext_id.to_string(),
        title: Some(format!("CLI Merge {keyword}")),
        turns: vec![NormalizedConversationTurn {
            turn_index: 0,
            prompt: format!("Investigate {keyword} merge flow"),
            ..Default::default()
        }],
        ..Default::default()
    };
    import_conversation_sessions_sqlx(service.pool(), &stream, &[session], false)
        .await
        .unwrap();
    service
        .conversation_search()
        .rebuild_conversation_search_index()
        .await
        .expect("build tantivy index");
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_data_merge_dry_run_apply_search_and_idempotency() {
    let target_home = TempDir::new().unwrap();
    let peer_home = TempDir::new().unwrap();
    seed_device(
        target_home.path(),
        "codex-live",
        "target-s1",
        "localbase493",
    )
    .await;
    seed_device(peer_home.path(), "codex-live", "peer-s1", "equinoxmerge493").await;
    let peer_db = peer_home.path().join("app.db");
    let peer_db_str = peer_db.to_string_lossy().to_string();

    // 1. Default dry-run: zero writes.
    let preview_out = aiwc(target_home.path())
        .args([
            "conversation",
            "data",
            "merge",
            &peer_db_str,
            "--format",
            "json",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let preview: Value = serde_json::from_slice(&preview_out).unwrap();
    assert_eq!(preview["ok"], true);
    assert_eq!(preview["data"]["dry_run"], true);
    assert_eq!(preview["data"]["conversations"]["sessions_inserted"], 1);
    assert_eq!(preview["data"]["state_revision_bumped"], false);
    assert_eq!(preview["data"]["index_status"], "dry_run");

    // 2. Apply with --yes: inserts session and advances Tantivy synchronously.
    let apply_out = aiwc(target_home.path())
        .args([
            "conversation",
            "data",
            "merge",
            &peer_db_str,
            "--yes",
            "--format",
            "json",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let applied: Value = serde_json::from_slice(&apply_out).unwrap();
    assert_eq!(applied["ok"], true);
    assert_eq!(applied["data"]["dry_run"], false);
    assert_eq!(applied["data"]["conversations"]["sessions_inserted"], 1);
    assert_eq!(applied["data"]["state_revision_bumped"], true);
    assert_eq!(applied["data"]["index_status"], "ready");

    // 3. Follow-up Tantivy search hits the newly merged peer session.
    let search_out = aiwc(target_home.path())
        .args([
            "conversation",
            "search",
            "--query",
            "equinoxmerge493",
            "--format",
            "json",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let search_json: Value = serde_json::from_slice(&search_out).unwrap();
    assert_eq!(search_json["ok"], true);
    let hits = search_json["data"]["hits"]
        .as_array()
        .expect("search hits array");
    assert!(
        !hits.is_empty(),
        "search must hit merged peer session: {search_json}"
    );

    // 4. Repeat merge is strictly idempotent with zero churn.
    let repeat_out = aiwc(target_home.path())
        .args([
            "conversation",
            "data",
            "merge",
            &peer_db_str,
            "--yes",
            "--format",
            "json",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let repeat: Value = serde_json::from_slice(&repeat_out).unwrap();
    assert_eq!(repeat["ok"], true);
    assert_eq!(repeat["data"]["conversations"]["sessions_inserted"], 0);
    assert_eq!(repeat["data"]["conversations"]["sessions_replaced"], 0);
    assert_eq!(repeat["data"]["state_revision_bumped"], false);
    assert_eq!(repeat["data"]["index_status"], "noop");
}

#[test]
fn cli_data_merge_help_all_is_zero_side_effect() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("app.db");
    let out = aiwc(temp.path())
        .args(["conversation", "data", "merge", "--help-all"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let stdout = String::from_utf8(out).unwrap();
    assert!(stdout.contains("aiwc conversation data merge"));
    assert!(stdout.contains("PEER_DB_PATH"));
    assert!(!db.exists(), "--help-all must not create SQLite database");
}
