use super::*;
use std::time::Instant;

#[test]
fn readonly_cli_on_uninitialized_home_errors_without_creating_files() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("fresh-home");
    let db_path = home.join("app.db");
    let cp_path = home.join("control_plane.sqlite");

    Command::cargo_bin("aiwc")
        .expect("aiwc binary")
        .env("HOME", tmp.path())
        .env("ASSETIWEAVE_HOME", &home)
        .env("ASSETIWEAVE_DB_PATH", &db_path)
        .args(["conversation", "list", "--no-sync", "--format", "json"])
        .assert()
        .failure();

    assert!(!db_path.exists(), "read-only CLI must not create app.db");
    assert!(
        !cp_path.exists(),
        "read-only CLI must not create control_plane.sqlite"
    );
}

#[test]
fn readonly_cli_commands_succeed_under_external_write_lock_without_control_plane() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).expect("create home");
    let db_path = home.join("app.db");
    let cp_path = home.join("control_plane.sqlite");

    // Initialize DB once via a writable command (`doctor`).
    Command::cargo_bin("aiwc")
        .expect("aiwc binary")
        .env("HOME", tmp.path())
        .env("ASSETIWEAVE_HOME", &home)
        .env("ASSETIWEAVE_DB_PATH", &db_path)
        .args(["doctor", "--format", "json"])
        .assert()
        .success();

    // Ensure no control plane sqlite exists before running read-only commands.
    for suffix in ["", "-wal", "-shm"] {
        let p = home.join(format!("control_plane.sqlite{suffix}"));
        let _ = std::fs::remove_file(p);
    }

    // Hold an exclusive SQLite write lock in another connection using `asset_core::store`.
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build tokio runtime");
    let (locker_db, held_tx) = rt.block_on(async {
        let db = asset_core::db::open_migrated_database(
            &db_path,
            asset_core::db::DatabasePoolProfile::Cli,
        )
        .await
        .expect("open locker db");
        let tx = db.begin_write().await.expect("begin immediate lock");
        (db, tx)
    });

    for args in [
        &["overview", "--format", "json"][..],
        &["conversation", "list", "--no-sync", "--format", "json"][..],
        &["memory", "recent", "get", "--format", "json"][..],
        &["settings", "show", "--format", "json"][..],
    ] {
        let t0 = Instant::now();
        let assert = Command::cargo_bin("aiwc")
            .expect("aiwc binary")
            .env("HOME", tmp.path())
            .env("ASSETIWEAVE_HOME", &home)
            .env("ASSETIWEAVE_DB_PATH", &db_path)
            .args(args)
            .assert()
            .success();
        let elapsed = t0.elapsed();
        assert!(
            elapsed.as_millis() < 2_000,
            "read-only command {args:?} blocked under write lock: {elapsed:?}"
        );
        let out = String::from_utf8(assert.get_output().stdout.clone()).expect("utf8");
        let parsed: Value = serde_json::from_str(&out).expect("json");
        assert_eq!(parsed["ok"], true, "expected ok for {args:?}: {out}");
    }

    rt.block_on(async {
        held_tx.rollback().await.expect("release lock");
        locker_db.read_pool().close().await;
        locker_db.write_pool().expect("write pool").close().await;
    });
    assert!(
        !cp_path.exists(),
        "read-only commands must not create control_plane.sqlite"
    );
}

#[test]
fn static_ai_capability_commands_succeed_without_database_or_panic() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("fresh-home");
    let db_path = home.join("app.db");
    let cp_path = home.join("control_plane.sqlite");

    let list_assert = Command::cargo_bin("aiwc")
        .expect("aiwc binary")
        .env("HOME", tmp.path())
        .env("ASSETIWEAVE_HOME", &home)
        .env("ASSETIWEAVE_DB_PATH", &db_path)
        .args(["ai", "capability", "list", "--format", "json"])
        .assert()
        .success();
    let list_out = String::from_utf8(list_assert.get_output().stdout.clone()).expect("utf8");
    let list_json: Value = serde_json::from_str(&list_out).expect("list json");
    let list_items = list_json.as_array().expect("capability list array");
    assert!(
        list_items
            .iter()
            .any(|item| item["id"] == "memory.cognition"),
        "expected memory.cognition in static capability list: {list_out}"
    );

    let schema_assert = Command::cargo_bin("aiwc")
        .expect("aiwc binary")
        .env("HOME", tmp.path())
        .env("ASSETIWEAVE_HOME", &home)
        .env("ASSETIWEAVE_DB_PATH", &db_path)
        .args([
            "ai",
            "capability",
            "schema",
            "memory.cognition",
            "--format",
            "json",
        ])
        .assert()
        .success();
    let schema_out = String::from_utf8(schema_assert.get_output().stdout.clone()).expect("utf8");
    let schema_json: Value = serde_json::from_str(&schema_out).expect("schema json");
    assert_eq!(schema_json["capabilityId"], "memory.cognition");
    assert_eq!(schema_json["inputSchema"]["type"], "object");

    assert!(
        !db_path.exists(),
        "static ai capability commands must not create app.db"
    );
    assert!(
        !cp_path.exists(),
        "static ai capability commands must not create control_plane.sqlite"
    );
}
