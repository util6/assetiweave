use super::*;
use sqlx::Row;

/// Version of the self-heal migration under test; everything below it is the "old" schema.
const M003: i64 = 20261203000001;

#[tokio::test]
async fn opens_database_with_wal_foreign_keys_and_m001_tables() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("control_plane.sqlite");
    let pool = open_control_plane_pool(&path).await.expect("open");

    let journal: String = sqlx::query_scalar("PRAGMA journal_mode")
        .fetch_one(&pool)
        .await
        .expect("journal mode");
    assert_eq!(journal.to_ascii_lowercase(), "wal");
    let foreign_keys: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
        .fetch_one(&pool)
        .await
        .expect("foreign keys");
    assert_eq!(foreign_keys, 1);

    let rows = sqlx::query("SELECT name FROM sqlite_master WHERE type = 'table'")
        .fetch_all(&pool)
        .await
        .expect("tables");
    let names: Vec<String> = rows
        .iter()
        .map(|row| row.get::<String, _>("name"))
        .collect();
    for table in [
        "provider_runtimes",
        "provider_instances",
        "provider_status_cache",
        "provider_quota_sources",
    ] {
        assert!(names.contains(&table.to_string()), "missing {table}");
    }
    pool.close().await;
}

#[tokio::test]
async fn reopening_the_same_database_is_idempotent() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("control_plane.sqlite");
    let first = open_control_plane_pool(&path).await.expect("first open");
    first.close().await;
    let second = open_control_plane_pool(&path).await.expect("second open");
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'provider_instances'",
    )
    .fetch_one(&second)
    .await
    .expect("count");
    assert_eq!(count, 1);
    second.close().await;
}

/// Opens a pool without running the migration set, so a test can replay an older schema.
async fn raw_pool(path: &std::path::Path) -> SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .foreign_keys(true),
        )
        .await
        .expect("raw pool")
}

/// Applies every migration that shipped before `M003`.
async fn migrate_to_m002(pool: &SqlitePool) {
    let previous: Vec<_> = MIGRATOR
        .migrations
        .iter()
        .filter(|migration| migration.version < M003)
        .cloned()
        .collect();
    assert!(!previous.is_empty(), "the pre-M003 schema must exist");
    let legacy = Migrator {
        migrations: std::borrow::Cow::Owned(previous),
        ..Migrator::DEFAULT
    };
    legacy.run(pool).await.expect("legacy migrations");
}

async fn insert_legacy_instance(pool: &SqlitePool, id: &str, driver: &str, launch_args: &str) {
    sqlx::query(
        "INSERT INTO provider_instances (
             instance_id, driver_kind, display_name, enabled, storage_layout,
             launch_args_json, env_overrides_json, created_at, updated_at
         ) VALUES (?, ?, ?, 1, 't3_isolated', ?, '[]', 'now', 'now')",
    )
    .bind(id)
    .bind(driver)
    .bind(driver)
    .bind(launch_args)
    .execute(pool)
    .await
    .expect("legacy instance");
}

async fn insert_error_snapshot(pool: &SqlitePool, id: &str) {
    sqlx::query(
        "INSERT INTO provider_status_cache (
             instance_id, snapshot_json, state, auth_status, checked_at, error_code, error_message
         ) VALUES (?, '{}', 'error', 'unknown', 'now', 'runtime_unavailable', 'probe failed')",
    )
    .bind(id)
    .execute(pool)
    .await
    .expect("error snapshot");
}

async fn layout_of(pool: &SqlitePool, id: &str) -> String {
    sqlx::query_scalar("SELECT storage_layout FROM provider_instances WHERE instance_id = ?")
        .bind(id)
        .fetch_one(pool)
        .await
        .expect("layout")
}

async fn error_snapshot_exists(pool: &SqlitePool, id: &str) -> bool {
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM provider_status_cache WHERE instance_id = ?")
            .bind(id)
            .fetch_one(pool)
            .await
            .expect("count");
    count > 0
}

#[tokio::test]
async fn m003_self_heals_only_the_untouched_default_primary_instance() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("control_plane.sqlite");
    let pool = raw_pool(&path).await;
    migrate_to_m002(&pool).await;

    // The untouched built-in default: default id, empty isolation, no customisation.
    insert_legacy_instance(&pool, "codex", "codex", "[]").await;
    insert_error_snapshot(&pool, "codex").await;

    // A user-customised instance of the same driver: different id.
    insert_legacy_instance(&pool, "codex-work", "codex", "[]").await;
    insert_error_snapshot(&pool, "codex-work").await;

    // A row that keeps the default id but carries launch args the user added.
    insert_legacy_instance(&pool, "claude", "claude", "[\"--verbose\"]").await;
    insert_error_snapshot(&pool, "claude").await;

    MIGRATOR.run(&pool).await.expect("run m003 and later");

    assert_eq!(layout_of(&pool, "codex").await, "native_primary");
    assert!(
        !error_snapshot_exists(&pool, "codex").await,
        "the stale error snapshot of the repaired default must be cleared"
    );

    assert_eq!(
        layout_of(&pool, "codex-work").await,
        "auth_overlay",
        "M003 leaves a user-configured instance alone; M006 then maps the retired wire value \
         onto the managed default"
    );
    assert!(
        error_snapshot_exists(&pool, "codex-work").await,
        "a user-configured instance keeps its own snapshot"
    );

    assert_eq!(
        layout_of(&pool, "claude").await,
        "auth_overlay",
        "launch args count as user customisation, so M003 skips the row and M006 maps it"
    );
    assert!(
        error_snapshot_exists(&pool, "claude").await,
        "a customised default id keeps its snapshot"
    );

    pool.close().await;
}

fn decode_hex(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|idx| u8::from_str_radix(&hex[idx..idx + 2], 16).expect("valid hex byte"))
        .collect()
}

#[tokio::test]
async fn open_control_plane_pool_repairs_known_superseded_m003_and_m005_checksums() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("control_plane.sqlite");
    let initial = open_control_plane_pool(&path).await.expect("initial open");

    for entry in SUPERSEDED_MIGRATIONS {
        sqlx::query("UPDATE _sqlx_migrations SET checksum = ?1 WHERE version = ?2")
            .bind(decode_hex(entry.legacy_checksum))
            .bind(entry.version)
            .execute(&initial)
            .await
            .expect("seed legacy checksum");
    }
    initial.close().await;

    let reopened = open_control_plane_pool(&path)
        .await
        .expect("reopen should realign known superseded checksums");

    for entry in SUPERSEDED_MIGRATIONS {
        let expected = MIGRATOR
            .iter()
            .find(|migration| migration.version == entry.version)
            .expect("migration in MIGRATOR");
        let stored: Vec<u8> =
            sqlx::query_scalar("SELECT checksum FROM _sqlx_migrations WHERE version = ?1")
                .bind(entry.version)
                .fetch_one(&reopened)
                .await
                .expect("stored checksum");
        assert_eq!(
            stored.as_slice(),
            expected.checksum.as_ref(),
            "checksum for migration {} should be aligned",
            entry.version
        );
    }
    reopened.close().await;
}

#[tokio::test]
async fn open_control_plane_pool_still_rejects_unknown_modified_checksums() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("control_plane.sqlite");
    let initial = open_control_plane_pool(&path).await.expect("initial open");

    sqlx::query("UPDATE _sqlx_migrations SET checksum = ?1 WHERE version = 20261203000001")
        .bind(vec![0xAAu8; 48])
        .execute(&initial)
        .await
        .expect("seed unknown checksum");
    initial.close().await;

    let err = open_control_plane_pool(&path)
        .await
        .expect_err("unknown checksum must not be masked");
    assert!(
        matches!(err, ProviderServiceError::Migration(_)),
        "expected Migration error, got {err:?}"
    );
}

// --- M006: account-asset layout upgrade ---------------------------------------------

/// Version of the account-asset migration under test.
const M006: i64 = 20261211000001;

/// Applies every migration that shipped before `M006`.
async fn migrate_to_m005(pool: &SqlitePool) {
    let previous: Vec<_> = MIGRATOR
        .migrations
        .iter()
        .filter(|migration| migration.version < M006)
        .cloned()
        .collect();
    assert!(!previous.is_empty(), "the pre-M006 schema must exist");
    let legacy = Migrator {
        migrations: std::borrow::Cow::Owned(previous),
        ..Migrator::DEFAULT
    };
    legacy.run(pool).await.expect("legacy migrations");
}

#[allow(clippy::too_many_arguments)]
async fn insert_full_instance(
    pool: &SqlitePool,
    id: &str,
    driver: &str,
    layout: &str,
    display_name: &str,
    account: &str,
    isolated_dir: &str,
    shared_home: &str,
    launch_args: &str,
) {
    sqlx::query(
        "INSERT INTO provider_instances (
             instance_id, driver_kind, display_name, enabled, storage_layout, auth_method,
             account_identifier, isolated_dir, shared_home_dir, binary_override_path,
             launch_args_json, env_overrides_json, default_model, credential_ref, accent_color,
             driver_config_json, created_at, updated_at
         ) VALUES (?1, ?2, ?3, 1, ?4, 'oauth', ?5, ?6, ?7, NULL, ?8, '[]', 'gpt-x',
                   'cred-ref', '#fff', '{\"agent\":\"x\"}', '2026-01-01T00:00:00.000Z',
                   '2026-01-02T00:00:00.000Z')",
    )
    .bind(id)
    .bind(driver)
    .bind(display_name)
    .bind(layout)
    .bind(account)
    .bind(isolated_dir)
    .bind(shared_home)
    .bind(launch_args)
    .execute(pool)
    .await
    .expect("full instance");
}

async fn child_counts(pool: &SqlitePool) -> (i64, i64, i64) {
    let status: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM provider_status_cache")
        .fetch_one(pool)
        .await
        .expect("status count");
    let quota: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM provider_quota_sources")
        .fetch_one(pool)
        .await
        .expect("quota count");
    let prefs: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM provider_model_preferences")
        .fetch_one(pool)
        .await
        .expect("preferences count");
    (status, quota, prefs)
}

#[tokio::test]
async fn m006_preserves_every_row_and_every_child_row_across_the_rebuild() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("control_plane.sqlite");
    let pool = raw_pool(&path).await;
    migrate_to_m005(&pool).await;

    insert_full_instance(
        &pool,
        "codex",
        "codex",
        "native_primary",
        "Codex native",
        "native@example.com",
        "~/.assetiweave/local-data/a",
        "~/.codex",
        "[]",
    )
    .await;
    insert_full_instance(
        &pool,
        "codex-work",
        "codex",
        "t3_isolated",
        "Codex Work",
        "work@example.com",
        "~/.assetiweave/local-data/b",
        "~/.codex",
        "[\"--verbose\"]",
    )
    .await;
    insert_full_instance(
        &pool,
        "opencode-work",
        "opencode",
        "t3_isolated",
        "OpenCode Work",
        "oc@example.com",
        "~/.assetiweave/local-data/c",
        "~/.config",
        "[]",
    )
    .await;

    for id in ["codex", "codex-work", "opencode-work"] {
        sqlx::query(
            "INSERT INTO provider_status_cache (
                 instance_id, snapshot_json, state, auth_status, checked_at
             ) VALUES (?1, '{\"k\":1}', 'ready', 'authenticated', 'now')",
        )
        .bind(id)
        .execute(&pool)
        .await
        .expect("status row");
        sqlx::query(
            "INSERT INTO provider_quota_sources (instance_id, endpoint, label, updated_at)
             VALUES (?1, 'https://example.com/quota', 'q', 'now')",
        )
        .bind(id)
        .execute(&pool)
        .await
        .expect("quota row");
        sqlx::query(
            "INSERT INTO provider_model_preferences (instance_id, preferences_json, updated_at)
             VALUES (?1, '{\"models\":[]}', 'now')",
        )
        .bind(id)
        .execute(&pool)
        .await
        .expect("preferences row");
    }

    let before = child_counts(&pool).await;
    assert_eq!(before, (3, 3, 3));

    MIGRATOR.run(&pool).await.expect("run m006");

    // Parent rows survive with every pre-existing column value intact.
    let rows = sqlx::query("SELECT * FROM provider_instances ORDER BY instance_id ASC")
        .fetch_all(&pool)
        .await
        .expect("instances");
    assert_eq!(rows.len(), 3, "the rebuild must not drop or duplicate rows");

    let by_id = |id: &str| {
        rows.iter()
            .find(|row| row.get::<String, _>("instance_id") == id)
            .unwrap_or_else(|| panic!("missing {id}"))
    };

    let codex = by_id("codex");
    assert_eq!(codex.get::<String, _>("display_name"), "Codex native");
    assert_eq!(
        codex.get::<String, _>("account_identifier"),
        "native@example.com"
    );
    assert_eq!(
        codex.get::<String, _>("isolated_dir"),
        "~/.assetiweave/local-data/a"
    );
    assert_eq!(codex.get::<String, _>("shared_home_dir"), "~/.codex");
    assert_eq!(codex.get::<String, _>("auth_method"), "oauth");
    assert_eq!(codex.get::<String, _>("default_model"), "gpt-x");
    assert_eq!(codex.get::<String, _>("credential_ref"), "cred-ref");
    assert_eq!(codex.get::<String, _>("accent_color"), "#fff");
    assert_eq!(
        codex.get::<String, _>("created_at"),
        "2026-01-01T00:00:00.000Z"
    );
    assert_eq!(
        codex.get::<String, _>("updated_at"),
        "2026-01-02T00:00:00.000Z"
    );
    assert_eq!(codex.get::<i64, _>("enabled"), 1);

    // The retired wire value maps onto its replacement, per engine.
    assert_eq!(codex.get::<String, _>("storage_layout"), "native_primary");
    assert_eq!(
        by_id("codex-work").get::<String, _>("storage_layout"),
        "auth_overlay",
        "a managed non-OpenCode account becomes an auth overlay"
    );
    assert_eq!(
        by_id("opencode-work").get::<String, _>("storage_layout"),
        "isolated_data",
        "a managed OpenCode account is isolated-data by construction"
    );
    assert_eq!(
        by_id("codex-work").get::<String, _>("launch_args_json"),
        "[\"--verbose\"]"
    );

    // The four new columns exist and default to NULL.
    for column in [
        "role_notes",
        "gateway_template_id",
        "import_source",
        "region",
    ] {
        assert!(
            by_id("codex").get::<Option<String>, _>(column).is_none(),
            "{column} must start NULL"
        );
    }

    // The cascade children are restored in full.
    assert_eq!(child_counts(&pool).await, before);

    // And the schema is referentially clean.
    let violations: Vec<(String, Option<i64>, String, i64)> =
        sqlx::query_as("PRAGMA foreign_key_check")
            .fetch_all(&pool)
            .await
            .expect("fk check");
    assert!(violations.is_empty(), "dangling references: {violations:?}");

    pool.close().await;
}

#[tokio::test]
async fn m006_rejects_the_retired_layout_value_on_new_writes() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("control_plane.sqlite");
    let pool = open_control_plane_pool(&path).await.expect("open");

    let result = sqlx::query(
        "INSERT INTO provider_instances (
             instance_id, driver_kind, enabled, storage_layout, launch_args_json,
             env_overrides_json, created_at, updated_at
         ) VALUES ('x', 'codex', 1, 't3_isolated', '[]', '[]', 'now', 'now')",
    )
    .execute(&pool)
    .await;
    assert!(
        result.is_err(),
        "the new CHECK must refuse the retired wire value"
    );

    pool.close().await;
}

#[tokio::test]
async fn verify_foreign_key_integrity_reports_child_and_parent_table_names() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("control_plane.sqlite");
    let pool = open_control_plane_pool(&path).await.expect("open");
    pool.close().await;

    let raw = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(&path)
                .foreign_keys(false),
        )
        .await
        .expect("raw pool");
    sqlx::query(
        "INSERT INTO provider_status_cache (
             instance_id, snapshot_json, state, auth_status, checked_at
         ) VALUES ('orphan-id', '{}', 'ready', 'authenticated', 'now')",
    )
    .execute(&raw)
    .await
    .expect("orphan insert");

    let error = verify_foreign_key_integrity(&raw)
        .await
        .expect_err("dangling foreign key must fail");
    let message = error.to_string();
    assert!(
        message.contains("provider_status_cache")
            && message.contains("missing row in provider_instances"),
        "expected child and parent table names, got: {message}"
    );
    raw.close().await;
}

#[tokio::test]
async fn m008_adds_plan_label_columns_and_driver_defaults_table() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("control_plane.sqlite");
    let pool = open_control_plane_pool(&path).await.expect("open");

    let columns: Vec<String> = sqlx::query("PRAGMA table_info(provider_instances)")
        .fetch_all(&pool)
        .await
        .expect("table info")
        .iter()
        .map(|row| row.get::<String, _>("name"))
        .collect();
    assert!(columns.contains(&"plan_label".to_string()));
    assert!(columns.contains(&"plan_label_source".to_string()));

    let table_exists: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'provider_driver_defaults'",
    )
    .fetch_optional(&pool)
    .await
    .expect("table check");
    assert!(table_exists.is_some());
    pool.close().await;
}

#[tokio::test]
async fn control_plane_pool_applies_compact_single_writer_budget_and_begin_immediate() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("control_plane.sqlite");
    let pool = open_control_plane_pool(&path).await.expect("open");

    assert_eq!(pool.options().get_max_connections(), 1);
    let cache_size: i64 = sqlx::query_scalar("PRAGMA cache_size")
        .fetch_one(&pool)
        .await
        .expect("cache_size");
    assert_eq!(cache_size, -1000);
    let mmap_size: i64 = sqlx::query_scalar("PRAGMA mmap_size")
        .fetch_one(&pool)
        .await
        .expect("mmap_size");
    assert_eq!(mmap_size, 0);

    let mut tx = begin_immediate(&pool).await.expect("begin immediate");
    sqlx::query(
        "INSERT INTO provider_instances (
             instance_id, driver_kind, enabled, storage_layout, launch_args_json,
             env_overrides_json, created_at, updated_at
         ) VALUES ('tx-test', 'codex', 1, 'native_primary', '[]', '[]', 'now', 'now')",
    )
    .execute(&mut *tx)
    .await
    .expect("insert inside tx");
    tx.commit().await.expect("commit tx");

    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM provider_instances WHERE instance_id = 'tx-test'")
            .fetch_one(&pool)
            .await
            .expect("verify row");
    assert_eq!(count, 1);
    pool.close().await;
}

#[tokio::test]
async fn m009_purges_unprobed_and_legacy_static_models_while_preserving_custom_and_live_rows() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("control_plane.sqlite");
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(&path)
                .create_if_missing(true)
                .foreign_keys(true),
        )
        .await
        .expect("raw pool");

    for migration in MIGRATOR.iter().filter(|m| m.version < 20261221000001) {
        sqlx::raw_sql(migration.sql.as_ref())
            .execute(&pool)
            .await
            .expect("apply pre-m009 migration");
    }

    for (id, driver) in [
        ("codex-unprobed", "codex"),
        ("agy-legacy", "antigravity"),
        ("agy-live", "antigravity"),
        ("codex-live", "codex"),
    ] {
        sqlx::query(
            "INSERT INTO provider_instances (
                 instance_id, driver_kind, enabled, storage_layout, launch_args_json,
                 env_overrides_json, created_at, updated_at
             ) VALUES (?1, ?2, 1, 'auth_overlay', '[]', '[]', 'now', 'now')",
        )
        .bind(id)
        .bind(driver)
        .execute(&pool)
        .await
        .expect("insert instance");
    }

    let codex_unprobed = serde_json::json!({
        "instance_id": "codex-unprobed",
        "driver": "codex",
        "capabilities": { "probe_state": "unprobed" },
        "models_retained": false,
        "models": [
            { "slug": "gpt-6-astra", "name": "GPT-6 Astra", "is_custom": false },
            { "slug": "my-private-model", "name": "Private", "is_custom": true }
        ]
    });
    let agy_legacy = serde_json::json!({
        "instance_id": "agy-legacy",
        "driver": "antigravity",
        "capabilities": { "probe_state": "confirmed" },
        "models_retained": true,
        "models": [
            { "slug": "gemini-3.8-flash-high", "name": "Gemini 3.8 Flash (High)", "is_custom": false },
            { "slug": "gemini-4-carbon", "name": "Gemini 4 Carbon", "is_custom": false },
            { "slug": "agy-custom", "name": "Custom", "is_custom": true }
        ]
    });
    let agy_live = serde_json::json!({
        "instance_id": "agy-live",
        "driver": "antigravity",
        "capabilities": { "probe_state": "confirmed" },
        "models_retained": false,
        "models": [
            { "slug": "gemini-4-neon", "name": "Gemini 4 Neon", "is_custom": false }
        ]
    });
    let codex_live = serde_json::json!({
        "instance_id": "codex-live",
        "driver": "codex",
        "capabilities": { "probe_state": "confirmed" },
        "models_retained": true,
        "models": [
            { "slug": "live-codex-model", "name": "Live Codex", "is_custom": false }
        ]
    });

    for (id, payload) in [
        ("codex-unprobed", codex_unprobed),
        ("agy-legacy", agy_legacy),
        ("agy-live", agy_live),
        ("codex-live", codex_live),
    ] {
        sqlx::query(
            "INSERT INTO provider_status_cache (
                 instance_id, snapshot_json, state, auth_status, checked_at
             ) VALUES (?1, ?2, 'ready', 'authenticated', 'now')",
        )
        .bind(id)
        .bind(payload.to_string())
        .execute(&pool)
        .await
        .expect("insert status");
    }

    let m009 = MIGRATOR
        .iter()
        .find(|m| m.version == 20261221000001)
        .expect("m009 exists");
    sqlx::raw_sql(m009.sql.as_ref())
        .execute(&pool)
        .await
        .expect("apply m009");

    let fetch = |id: &'static str| {
        let pool = pool.clone();
        async move {
            let raw: String = sqlx::query_scalar(
                "SELECT snapshot_json FROM provider_status_cache WHERE instance_id = ?1",
            )
            .bind(id)
            .fetch_one(&pool)
            .await
            .expect("fetch");
            serde_json::from_str::<serde_json::Value>(&raw).expect("json")
        }
    };

    let cu = fetch("codex-unprobed").await;
    assert_eq!(cu["models"].as_array().unwrap().len(), 1);
    assert_eq!(cu["models"][0]["slug"], "my-private-model");
    assert_eq!(cu["models_retained"], false);

    let al = fetch("agy-legacy").await;
    assert_eq!(al["models"].as_array().unwrap().len(), 1);
    assert_eq!(al["models"][0]["slug"], "agy-custom");
    assert_eq!(al["models_retained"], false);
    assert_eq!(al["capabilities"]["probe_state"], "unprobed");

    let alive = fetch("agy-live").await;
    assert_eq!(alive["models"].as_array().unwrap().len(), 1);
    assert_eq!(alive["models"][0]["slug"], "gemini-4-neon");
    assert_eq!(alive["capabilities"]["probe_state"], "confirmed");

    let clive = fetch("codex-live").await;
    assert_eq!(clive["models"].as_array().unwrap().len(), 1);
    assert_eq!(clive["models"][0]["slug"], "live-codex-model");
    assert_eq!(clive["models_retained"], true);

    pool.close().await;
}
