use super::*;
use crate::test_harness::open_migrated_pool;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::fs;
use std::path::{Path, PathBuf};

const LEGACY_ID: &str = "io.github.util6.codex-session";
const BRAND_ID: &str = "com.assetiweave.codex-session";
const MIGRATION_SQL: &str =
    include_str!("../../../asset_core/migrations/20261204000001_migrate_legacy_plugin_ids.sql");

fn temp_root(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-legacy-plugin-ids-{tag}-{}",
        uuid::Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create isolated root");
    root
}

async fn test_pool(root: &Path) -> SqlitePool {
    open_migrated_pool(&root.join("app.db"))
        .await
        .expect("open migrated pool")
}

fn packages_root(root: &Path) -> PathBuf {
    root.join("conversation-adapters").join("packages")
}

/// Stages `<packages>/<id>/versions/<version>/manifest.json` on disk and returns
/// the version directory, mirroring what the installer writes.
fn stage_version_dir(root: &Path, id: &str, version: &str) -> PathBuf {
    let dir = packages_root(root).join(id).join("versions").join(version);
    fs::create_dir_all(&dir).expect("create version dir");
    fs::write(dir.join("manifest.json"), "{\"id\":\"codex\"}\n").expect("write manifest");
    dir
}

fn capability_meta_json(manifest_path: &str, source_url: &str, catalog_url: &str) -> String {
    serde_json::json!({
        "record_kind": "session",
        "manifest_path": manifest_path,
        "adapter_manifest_path": format!("{manifest_path}-adapter"),
        "runtime_protocol": "stdio-ndjson-v1",
        "runtime_ready": true,
        "origin": "managed_release",
        "source_url": source_url,
        "catalog_url": catalog_url,
        "update_policy": "manual",
        "runtime_gate_status": "ready",
    })
    .to_string()
}

struct Seed<'a> {
    extension_id: &'a str,
    target_id: &'a str,
    install_dir: &'a str,
    meta: String,
}

async fn insert_package(pool: &SqlitePool, seed: Seed<'_>) {
    sqlx::query(
        r#"
        INSERT INTO app_extensions (
            extension_id, capability_kind, target_id, display_name, active_version,
            distribution_type, install_dir, enabled, installation_status, runtime_status,
            installed_at, updated_at, capability_meta_json
        ) VALUES (?1, 'conversation.adapter', ?2, ?3, '1.0.0', 'archive', ?4, 1, 'ready',
                  'ready', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', ?5)
        "#,
    )
    .bind(seed.extension_id)
    .bind(seed.target_id)
    .bind(seed.target_id)
    .bind(seed.install_dir)
    .bind(seed.meta)
    .execute(pool)
    .await
    .expect("insert app_extensions");
}

async fn insert_version(pool: &SqlitePool, extension_id: &str, version: &str, install_dir: &str) {
    sqlx::query(
        r#"
        INSERT INTO app_extension_versions (
            extension_id, version, install_dir, content_hash, verification_status, installed_at
        ) VALUES (?1, ?2, ?3, 'hash', 'ready', '2026-01-01T00:00:00Z')
        "#,
    )
    .bind(extension_id)
    .bind(version)
    .bind(install_dir)
    .execute(pool)
    .await
    .expect("insert app_extension_versions");
}

async fn insert_release(pool: &SqlitePool, extension_id: &str, target_id: &str) {
    sqlx::query(
        r#"
        INSERT INTO app_extension_catalog_releases (
            catalog_source, extension_id, version, capability_kind, target_id, display_name,
            publisher, channel, artifact_url, release_meta_json, fetched_at
        ) VALUES ('official', ?1, '1.0.0', 'conversation.adapter', ?2, ?2, 'util6', 'stable',
                  'https://example.test/pkg.tar.gz', '{}', '2026-01-01T00:00:00Z')
        "#,
    )
    .bind(extension_id)
    .bind(target_id)
    .execute(pool)
    .await
    .expect("insert app_extension_catalog_releases");
}

fn legacy_source_url(id: &str) -> String {
    format!("https://github.com/util6/assetiweave/releases/download/v1/{id}-1.0.0.tar.gz")
}

fn legacy_catalog_url(id: &str) -> String {
    format!("https://example.test/{id}/index.json")
}

async fn count(pool: &SqlitePool, sql: &'static str) -> i64 {
    sqlx::query_scalar::<_, i64>(sql)
        .fetch_one(pool)
        .await
        .expect("count")
}

/// Applies the #338 file the way `sqlx::Migrator` does: inside one transaction,
/// so the deferred foreign key check resolves at COMMIT.
async fn apply_migration(pool: &SqlitePool) {
    let mut transaction = pool.begin().await.expect("begin migration transaction");
    sqlx::raw_sql(MIGRATION_SQL)
        .execute(&mut *transaction)
        .await
        .expect("apply #338 id migration");
    transaction.commit().await.expect("commit migration");
}

fn parse_meta(meta: &str) -> serde_json::Value {
    serde_json::from_str(meta)
        .unwrap_or_else(|error| panic!("capability_meta_json must stay valid JSON: {error} {meta}"))
}

// ---------------------------------------------------------------------------
// 1. SQL migration: the three id surfaces and the catalog urls.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn sql_migration_rewrites_all_three_id_surfaces_and_catalog_urls() {
    let root = temp_root("sql-happy");
    let pool = test_pool(&root).await;
    insert_package(
        &pool,
        Seed {
            extension_id: LEGACY_ID,
            target_id: "codex",
            install_dir: "~/conversation-adapters/packages/io.github.util6.codex-session/versions/1.0.0",
            meta: capability_meta_json(
                "~/conversation-adapters/packages/io.github.util6.codex-session/versions/1.0.0/manifest.json",
                &legacy_source_url(LEGACY_ID),
                &legacy_catalog_url(LEGACY_ID),
            ),
        },
    )
    .await;
    insert_version(
        &pool,
        LEGACY_ID,
        "1.0.0",
        "~/conversation-adapters/packages/io.github.util6.codex-session/versions/1.0.0",
    )
    .await;
    insert_release(&pool, LEGACY_ID, "codex").await;

    apply_migration(&pool).await;

    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM app_extensions WHERE extension_id LIKE 'io.github.util6.%'"
        )
        .await,
        0,
        "no legacy id may survive in app_extensions"
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM app_extension_versions WHERE extension_id LIKE 'io.github.util6.%'"
        )
        .await,
        0,
        "installed versions must follow the renamed parent"
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM app_extension_catalog_releases WHERE extension_id LIKE 'io.github.util6.%'"
        )
        .await,
        0,
        "catalog releases must be renamed"
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM app_extension_versions WHERE extension_id = 'com.assetiweave.codex-session'"
        )
        .await,
        1,
        "the installed version row must survive the rename"
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM app_extension_catalog_releases WHERE extension_id = 'com.assetiweave.codex-session'"
        )
        .await,
        1
    );

    let meta: String = sqlx::query_scalar(
        "SELECT capability_meta_json FROM app_extensions WHERE extension_id = ?1",
    )
    .bind(BRAND_ID)
    .fetch_one(&pool)
    .await
    .expect("read meta");
    let meta = parse_meta(&meta);
    assert_eq!(
        meta["source_url"].as_str(),
        Some(
            legacy_source_url(LEGACY_ID)
                .replace(LEGACY_ID, BRAND_ID)
                .as_str()
        )
    );
    assert_eq!(
        meta["catalog_url"].as_str(),
        Some(
            legacy_catalog_url(LEGACY_ID)
                .replace(LEGACY_ID, BRAND_ID)
                .as_str()
        )
    );
    // Local paths are the startup step's business; the SQL layer must not
    // rewrite them (that would point at a directory before it exists).
    assert_eq!(
        meta["manifest_path"].as_str(),
        Some("~/conversation-adapters/packages/io.github.util6.codex-session/versions/1.0.0/manifest.json")
    );

    pool.close().await;
}

#[tokio::test]
async fn sql_migration_leaves_unrelated_publishers_and_rows_untouched() {
    let root = temp_root("sql-unrelated");
    let pool = test_pool(&root).await;
    // A look-alike publisher must not be rewritten, nor its urls.
    for (id, target) in [
        ("io.github.util6x.agent", "lookalike"),
        ("com.example.agent", "third-party"),
    ] {
        insert_package(
            &pool,
            Seed {
                extension_id: id,
                target_id: target,
                install_dir: "/opt/packages",
                meta: capability_meta_json(
                    "/opt/packages/manifest.json",
                    &legacy_source_url(id),
                    &legacy_catalog_url(id),
                ),
            },
        )
        .await;
    }

    apply_migration(&pool).await;

    for (id, target) in [
        ("io.github.util6x.agent", "lookalike"),
        ("com.example.agent", "third-party"),
    ] {
        let meta: String = sqlx::query_scalar(
            "SELECT capability_meta_json FROM app_extensions WHERE extension_id = ?1 AND target_id = ?2",
        )
        .bind(id)
        .bind(target)
        .fetch_one(&pool)
        .await
        .expect("unrelated row must survive");
        let meta = parse_meta(&meta);
        assert_eq!(
            meta["source_url"].as_str(),
            Some(legacy_source_url(id).as_str())
        );
    }

    pool.close().await;
}

#[tokio::test]
async fn sql_migration_is_idempotent() {
    let root = temp_root("sql-idempotent");
    let pool = test_pool(&root).await;
    insert_package(
        &pool,
        Seed {
            extension_id: LEGACY_ID,
            target_id: "codex",
            install_dir: "/opt/packages",
            meta: capability_meta_json(
                "/opt/packages/manifest.json",
                &legacy_source_url(LEGACY_ID),
                &legacy_catalog_url(LEGACY_ID),
            ),
        },
    )
    .await;

    apply_migration(&pool).await;
    let after_first: String = sqlx::query_scalar(
        "SELECT capability_meta_json FROM app_extensions WHERE extension_id = ?1",
    )
    .bind(BRAND_ID)
    .fetch_one(&pool)
    .await
    .expect("read meta after first apply");

    apply_migration(&pool).await;
    let after_second: String = sqlx::query_scalar(
        "SELECT capability_meta_json FROM app_extensions WHERE extension_id = ?1",
    )
    .bind(BRAND_ID)
    .fetch_one(&pool)
    .await
    .expect("read meta after second apply");

    assert_eq!(
        after_first, after_second,
        "second apply must change nothing"
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM app_extensions").await, 1);

    pool.close().await;
}

#[tokio::test]
async fn sql_migration_keeps_branded_row_when_both_spellings_exist() {
    let root = temp_root("sql-duplicate");
    let pool = test_pool(&root).await;
    // Different target ids so the unique (kind, target) index allows both rows;
    // this models an install that already moved to the brand id while a legacy
    // row lingers behind.
    insert_package(
        &pool,
        Seed {
            extension_id: BRAND_ID,
            target_id: "codex",
            install_dir: "/new",
            meta: capability_meta_json(
                "/new/manifest.json",
                &legacy_source_url(BRAND_ID),
                &legacy_catalog_url(BRAND_ID),
            ),
        },
    )
    .await;
    insert_package(
        &pool,
        Seed {
            extension_id: LEGACY_ID,
            target_id: "codex-legacy",
            install_dir: "/old",
            meta: capability_meta_json("/old/manifest.json", "https://example.test/old.tar.gz", ""),
        },
    )
    .await;

    apply_migration(&pool).await;

    assert_eq!(
        count(&pool, "SELECT count(*) FROM app_extensions").await,
        2,
        "neither row may be dropped"
    );
    let branded_install_dir: String =
        sqlx::query_scalar("SELECT install_dir FROM app_extensions WHERE target_id = 'codex'")
            .fetch_one(&pool)
            .await
            .expect("branded row");
    assert_eq!(branded_install_dir, "/new");

    pool.close().await;
}

// ---------------------------------------------------------------------------
// 2. Startup step: disk rename + path rewrite + plugins.json.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn startup_renames_package_directory_and_keeps_active_version_loadable() {
    let root = temp_root("disk-rename");
    let pool = test_pool(&root).await;
    let legacy_dir = stage_version_dir(&root, LEGACY_ID, "1.0.0");
    insert_package(
        &pool,
        Seed {
            extension_id: BRAND_ID,
            target_id: "codex",
            install_dir: legacy_dir.to_str().expect("utf-8 path"),
            meta: capability_meta_json(
                legacy_dir
                    .join("manifest.json")
                    .to_str()
                    .expect("utf-8 path"),
                &legacy_source_url(LEGACY_ID),
                &legacy_catalog_url(LEGACY_ID),
            ),
        },
    )
    .await;
    insert_version(
        &pool,
        BRAND_ID,
        "1.0.0",
        legacy_dir.to_str().expect("utf-8 path"),
    )
    .await;

    let report = migrate_legacy_plugin_ids(&pool, &root, &packages_root(&root))
        .await
        .expect("startup migration");

    let branded_dir = packages_root(&root).join(BRAND_ID).join("versions/1.0.0");
    assert_eq!(report.renamed_directories, 1);
    assert_eq!(report.rewritten_package_rows, 1);
    assert_eq!(report.rewritten_version_rows, 1);
    assert!(!legacy_dir.exists(), "legacy directory must be gone");
    assert!(
        branded_dir.join("manifest.json").exists(),
        "the active version must still be loadable at the branded path"
    );

    let package =
        crate::adapters::packages::load_conversation_adapter_package_sqlx(&pool, BRAND_ID)
            .await
            .expect("load package")
            .expect("migrated package row");
    assert_eq!(
        package.install_dir,
        branded_dir.to_str().expect("utf-8 path")
    );
    assert_eq!(
        package.manifest_path,
        branded_dir
            .join("manifest.json")
            .to_str()
            .expect("utf-8 path")
    );

    let version_install_dir: String = sqlx::query_scalar(
        "SELECT install_dir FROM app_extension_versions WHERE extension_id = ?1 AND version = '1.0.0'",
    )
    .bind(BRAND_ID)
    .fetch_one(&pool)
    .await
    .expect("version row");
    assert_eq!(
        version_install_dir,
        branded_dir.to_str().expect("utf-8 path")
    );

    pool.close().await;
}

#[tokio::test]
async fn startup_rewrites_portable_paths_inside_capability_meta_json() {
    let root = temp_root("disk-portable");
    let pool = test_pool(&root).await;
    stage_version_dir(&root, LEGACY_ID, "1.0.0");
    // Portable anchor form, as `normalize_path_for_storage` persists it.
    let stored = format!("~/conversation-adapters/packages/{LEGACY_ID}/versions/1.0.0");
    insert_package(
        &pool,
        Seed {
            extension_id: BRAND_ID,
            target_id: "codex",
            install_dir: &stored,
            meta: capability_meta_json(
                &format!("{stored}/manifest.json"),
                "https://example.test/local.tar.gz",
                "https://example.test/index.json",
            ),
        },
    )
    .await;

    migrate_legacy_plugin_ids(&pool, &root, &packages_root(&root))
        .await
        .expect("startup migration");

    assert!(packages_root(&root)
        .join(BRAND_ID)
        .join("versions/1.0.0/manifest.json")
        .exists());
    let meta: String = sqlx::query_scalar(
        "SELECT capability_meta_json FROM app_extensions WHERE extension_id = ?1",
    )
    .bind(BRAND_ID)
    .fetch_one(&pool)
    .await
    .expect("meta");
    let meta = parse_meta(&meta);
    assert_eq!(
        meta["manifest_path"].as_str(),
        Some(
            format!("~/conversation-adapters/packages/{BRAND_ID}/versions/1.0.0/manifest.json")
                .as_str()
        )
    );

    pool.close().await;
}

#[tokio::test]
async fn startup_merges_versions_when_the_branded_directory_already_exists() {
    let root = temp_root("disk-merge");
    let pool = test_pool(&root).await;
    stage_version_dir(&root, LEGACY_ID, "1.0.0");
    stage_version_dir(&root, BRAND_ID, "2.0.0");

    let report = migrate_legacy_plugin_ids(&pool, &root, &packages_root(&root))
        .await
        .expect("startup migration");

    assert_eq!(report.renamed_directories, 0);
    assert_eq!(report.merged_directories, 1);
    assert!(!packages_root(&root).join(LEGACY_ID).exists());
    let versions = packages_root(&root).join(BRAND_ID).join("versions");
    for version in ["1.0.0", "2.0.0"] {
        assert!(
            versions.join(version).join("manifest.json").exists(),
            "version {version} must survive the merge"
        );
    }

    pool.close().await;
}

#[tokio::test]
async fn startup_leaves_lookalike_directories_alone() {
    let root = temp_root("disk-lookalike");
    let pool = test_pool(&root).await;
    let lookalike = stage_version_dir(&root, "io.github.util6x.agent", "1.0.0");

    let report = migrate_legacy_plugin_ids(&pool, &root, &packages_root(&root))
        .await
        .expect("startup migration");

    assert!(report.is_noop());
    assert!(lookalike.exists());

    pool.close().await;
}

#[tokio::test]
async fn startup_normalizes_plugins_json_only_when_it_changed() {
    let root = temp_root("plugins-json");
    let pool = test_pool(&root).await;
    let plugins_path = root.join("plugins.json");
    fs::write(
        &plugins_path,
        r#"{"schemaVersion":1,"enabledPlugins":["io.github.util6.codex-session","com.assetiweave.zcode-session"]}"#,
    )
    .expect("seed plugins.json");

    let report = migrate_legacy_plugin_ids(&pool, &root, &packages_root(&root))
        .await
        .expect("startup migration");

    assert!(report.plugins_json_rewritten);
    let parsed: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&plugins_path).expect("read plugins.json"))
            .expect("plugins.json stays valid");
    assert_eq!(
        parsed["enabledPlugins"],
        serde_json::json!([
            "com.assetiweave.codex-session",
            "com.assetiweave.zcode-session"
        ])
    );

    // A second run finds nothing left to normalize.
    let second = migrate_legacy_plugin_ids(&pool, &root, &packages_root(&root))
        .await
        .expect("second startup migration");
    assert!(!second.plugins_json_rewritten);
    assert!(second.is_noop());

    pool.close().await;
}

#[tokio::test]
async fn second_startup_is_a_total_no_op() {
    let root = temp_root("disk-idempotent");
    let pool = test_pool(&root).await;
    let legacy_dir = stage_version_dir(&root, LEGACY_ID, "1.0.0");
    fs::write(
        root.join("plugins.json"),
        r#"{"schemaVersion":1,"enabledPlugins":["io.github.util6.codex-session"]}"#,
    )
    .expect("seed plugins.json");
    insert_package(
        &pool,
        Seed {
            extension_id: BRAND_ID,
            target_id: "codex",
            install_dir: legacy_dir.to_str().expect("utf-8 path"),
            meta: capability_meta_json(
                legacy_dir
                    .join("manifest.json")
                    .to_str()
                    .expect("utf-8 path"),
                "https://example.test/a.tar.gz",
                "https://example.test/index.json",
            ),
        },
    )
    .await;

    migrate_legacy_plugin_ids(&pool, &root, &packages_root(&root))
        .await
        .expect("first startup migration");
    let plugins_after_first = fs::read_to_string(root.join("plugins.json")).expect("read plugins");
    let meta_after_first: String = sqlx::query_scalar(
        "SELECT capability_meta_json FROM app_extensions WHERE extension_id = ?1",
    )
    .bind(BRAND_ID)
    .fetch_one(&pool)
    .await
    .expect("meta");

    let report = migrate_legacy_plugin_ids(&pool, &root, &packages_root(&root))
        .await
        .expect("second startup migration");

    assert!(
        report.is_noop(),
        "second run must report no work: {report:?}"
    );
    assert_eq!(
        fs::read_to_string(root.join("plugins.json")).expect("read plugins"),
        plugins_after_first,
        "a no-op run must not rewrite plugins.json"
    );
    let meta_after_second: String = sqlx::query_scalar(
        "SELECT capability_meta_json FROM app_extensions WHERE extension_id = ?1",
    )
    .bind(BRAND_ID)
    .fetch_one(&pool)
    .await
    .expect("meta");
    assert_eq!(meta_after_first, meta_after_second);

    pool.close().await;
}

// ---------------------------------------------------------------------------
// 3. Failure protection: never leave the app pointing at a missing directory.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn failed_rename_rolls_back_every_directory_and_keeps_paths_legacy() {
    let root = temp_root("disk-rollback");
    let pool = test_pool(&root).await;
    let healthy_legacy_dir = stage_version_dir(&root, "io.github.util6.aaa-session", "1.0.0");
    let blocked_legacy_dir = stage_version_dir(&root, LEGACY_ID, "1.0.0");
    // A file squatting on the branded path makes the merge step fail with
    // `NotADirectory` after the healthy directory has already been renamed.
    fs::write(packages_root(&root).join(BRAND_ID), "squatter").expect("block branded path");
    insert_package(
        &pool,
        Seed {
            extension_id: "com.assetiweave.aaa-session",
            target_id: "aaa",
            install_dir: healthy_legacy_dir.to_str().expect("utf-8 path"),
            meta: capability_meta_json(
                healthy_legacy_dir
                    .join("manifest.json")
                    .to_str()
                    .expect("utf-8 path"),
                "https://example.test/z.tar.gz",
                "https://example.test/index.json",
            ),
        },
    )
    .await;

    let error = migrate_legacy_plugin_ids(&pool, &root, &packages_root(&root))
        .await
        .expect_err("a blocked rename must surface an error");

    assert!(
        error.to_string().contains("package"),
        "the error must name the failed surface: {error}"
    );
    assert!(
        healthy_legacy_dir.join("manifest.json").exists(),
        "the renamed directory must be rolled back to the legacy path"
    );
    assert!(
        !packages_root(&root)
            .join("com.assetiweave.aaa-session")
            .exists(),
        "no half-migrated branded directory may be left behind"
    );
    assert!(blocked_legacy_dir.join("manifest.json").exists());
    let install_dir: String =
        sqlx::query_scalar("SELECT install_dir FROM app_extensions WHERE target_id = 'aaa'")
            .fetch_one(&pool)
            .await
            .expect("package row");
    assert_eq!(
        install_dir,
        healthy_legacy_dir.to_str().expect("utf-8 path"),
        "database paths must still point at the directory that exists"
    );

    pool.close().await;
}

#[tokio::test]
async fn database_failure_after_rename_rolls_back_the_directories() {
    let root = temp_root("db-rollback");
    let db_path = root.join("app.db");
    let legacy_dir = stage_version_dir(&root, LEGACY_ID, "1.0.0");

    let writable = test_pool(&root).await;
    insert_package(
        &writable,
        Seed {
            extension_id: BRAND_ID,
            target_id: "codex",
            install_dir: legacy_dir.to_str().expect("utf-8 path"),
            meta: capability_meta_json(
                legacy_dir
                    .join("manifest.json")
                    .to_str()
                    .expect("utf-8 path"),
                "https://example.test/a.tar.gz",
                "https://example.test/index.json",
            ),
        },
    )
    .await;
    writable.close().await;

    // Reads succeed, writes fail: the rename succeeds, then the path rewrite
    // fails and must be undone.
    let read_only = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(&db_path)
                .read_only(true),
        )
        .await
        .expect("open read-only pool");

    let error = migrate_legacy_plugin_ids(&read_only, &root, &packages_root(&root))
        .await
        .expect_err("a read-only database must surface an error");

    assert!(
        error.to_string().contains("database"),
        "the error must name the failed surface: {error}"
    );
    assert!(
        legacy_dir.join("manifest.json").exists(),
        "the renamed directory must be rolled back when the database update fails"
    );
    assert!(
        !packages_root(&root).join(BRAND_ID).exists(),
        "no directory may stay at the branded path"
    );

    read_only.close().await;
}
