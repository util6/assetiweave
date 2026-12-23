use crate::catalog::asset_repo::replace_source_assets_sqlx;
use crate::catalog::catalog_ops::validate_library_backup_root;
use crate::catalog::{Asset, AssetFormat, AssetKind};
use asset_core::contracts::StateDomain;
use asset_core::db::{load_state_revisions_sqlx, Database};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::Row;
use std::path::Path;
use uuid::Uuid;

#[tokio::test]
async fn migration_476_converges_legacy_tables_heals_library_and_drops_old_tables() {
    let test_root =
        std::env::temp_dir().join(format!("assetiweave-migration-476-{}", Uuid::new_v4()));
    let pre_migrations_dir = test_root.join("migrations_pre_476");
    std::fs::create_dir_all(&pre_migrations_dir).expect("create pre-migration dir");

    let source_migrations_dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../asset_core/migrations");
    for entry in std::fs::read_dir(&source_migrations_dir).expect("read migrations dir") {
        let entry = entry.expect("migration dir entry");
        let file_name = entry.file_name();
        let file_name_str = file_name.to_string_lossy();
        if file_name_str.ends_with(".sql") && !file_name_str.starts_with("20261218000001") {
            std::fs::copy(entry.path(), pre_migrations_dir.join(file_name))
                .expect("copy pre-476 migration");
        }
    }

    let db_path = test_root.join("legacy-476.sqlite");
    let options = SqliteConnectOptions::new()
        .filename(&db_path)
        .create_if_missing(true);
    let legacy_pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .expect("open pre-476 db");

    let pre_migrator = sqlx::migrate::Migrator::new(pre_migrations_dir.as_path())
        .await
        .expect("load pre-476 migrator");
    pre_migrator
        .run(&legacy_pool)
        .await
        .expect("run pre-476 migrations");

    // Seed legacy sources: git_repo, app_target, and temp-polluted library source.
    sqlx::query(
        "INSERT INTO sources (
            id, name, kind, root_path, scanner_kind, source_origin, repo_root, scan_root,
            origin_app_kind, include_globs, exclude_globs, default_kind, enabled, priority,
            last_scanned_at, last_scan_status, origin_provider_id
        ) VALUES
            ('src-git', 'Git Skills', 'local', '/Users/demo/skills-repo/sub', 'skill', 'git_repo', '/Users/demo/skills-repo', 'sub', NULL, '[\"**/SKILL.md\"]', '[\"**/.git/**\"]', 'skill', 1, 10, '2026-12-17T00:00:00Z', 'ok', NULL),
            ('src-app', 'Codex Local', 'local', '~/.codex/skills', 'skill', 'app_target', NULL, '', 'codex', '[\"**/SKILL.md\"]', '[]', 'skill', 1, 20, NULL, NULL, 'codex'),
            ('assetiweave-library-skills', 'AssetIWeave Library', 'local', '/var/folders/x6/abc/T/assetiweave-engine-new-backup-123/library', 'skill', 'assetiweave_library', NULL, '', NULL, '[\"**/SKILL.md\"]', '[]', 'skill', 1, 0, NULL, NULL, NULL)",
    )
    .execute(&legacy_pool)
    .await
    .expect("seed legacy sources");

    // Seed legacy assets: 1 valid skill, 1 non-skill prompt, 1 orphan skill.
    sqlx::query(
        "INSERT INTO assets (
            id, source_id, name, kind, format, relative_path, stored_path, entry_file,
            description, content_hash, discovered_at, updated_at, detector_id, detector_version
        ) VALUES
            ('skill-valid', 'src-git', 'my-skill', 'skill', 'directory', 'my-skill', '/Users/demo/skills-repo/sub/my-skill', 'SKILL.md', 'Valid skill', 'hash-1', '2026-12-17T00:00:00Z', '2026-12-17T01:00:00Z', 'builtin.skill', 1),
            ('prompt-ignored', 'src-git', 'my-prompt', 'prompt', 'markdown', 'prompts/a.md', '/Users/demo/skills-repo/sub/prompts/a.md', NULL, 'Prompt asset', NULL, '2026-12-17T00:00:00Z', '2026-12-17T00:00:00Z', 'legacy.classifier', 1),
            ('skill-orphan', 'missing-src', 'orphan', 'skill', 'directory', 'orphan', '/tmp/orphan', 'SKILL.md', NULL, NULL, '2026-12-17T00:00:00Z', '2026-12-17T00:00:00Z', 'builtin.skill', 1)",
    )
    .execute(&legacy_pool)
    .await
    .expect("seed legacy assets");

    // Seed legacy profiles + app_shortcut_items (1 matched + 1 orphan shortcut).
    let profile_payload = serde_json::json!({
        "id": "codex",
        "name": "Codex",
        "app_kind": "codex",
        "target_provider_id": "codex",
        "target_paths": ["~/.codex/skills"],
        "supported_kinds": ["skill"],
        "deployment_strategy": "symlink_to_source",
        "enabled": true,
        "include": {"kinds": ["skill"], "tags": [], "groups": [], "sources": [], "path_patterns": []},
        "exclude": {"kinds": [], "tags": [], "groups": [], "sources": [], "path_patterns": []},
        "safety": {"allow_remove": true, "allow_overwrite": false}
    })
    .to_string();
    sqlx::query("INSERT INTO profiles (id, payload) VALUES ('codex', ?1)")
        .bind(&profile_payload)
        .execute(&legacy_pool)
        .await
        .expect("seed legacy profile");

    sqlx::query(
        "INSERT INTO app_shortcut_items (profile_id, display_icon, icon_svg, accent_color, enabled, sort_order) VALUES
            ('codex', 'CX', '<svg/>', '#10b981', 1, 2),
            ('orphan-target', 'XX', NULL, '#000000', 1, 99)",
    )
    .execute(&legacy_pool)
    .await
    .expect("seed legacy shortcuts");

    // Seed asset_mounts (valid + orphan).
    sqlx::query(
        "INSERT INTO asset_mounts (asset_id, profile_id, enabled, strategy, created_at, updated_at) VALUES
            ('skill-valid', 'codex', 1, 'symlink_to_source', '2026-12-17T00:00:00Z', '2026-12-17T02:00:00Z'),
            ('skill-orphan', 'codex', 1, 'symlink_to_source', '2026-12-17T00:00:00Z', '2026-12-17T02:00:00Z')",
    )
    .execute(&legacy_pool)
    .await
    .expect("seed legacy mounts");

    // Seed asset_groups (1 skill + 1 prompt) and asset_group_members (valid + orphan).
    sqlx::query(
        "INSERT INTO asset_groups (id, name, description, color, asset_kind, display_icon, icon_svg, enabled, sort_order, rules_payload, created_at, updated_at) VALUES
            ('grp-skill', 'Core Skills', 'Important', '#10b981', 'skill', 'star', NULL, 1, 1, '{\"source_ids\":[]}', '2026-12-17T00:00:00Z', '2026-12-17T00:00:00Z'),
            ('grp-prompt', 'Prompt Group', NULL, '#6366f1', 'prompt', NULL, NULL, 1, 2, '{}', '2026-12-17T00:00:00Z', '2026-12-17T00:00:00Z')",
    )
    .execute(&legacy_pool)
    .await
    .expect("seed legacy groups");

    sqlx::query(
        "INSERT INTO asset_group_members (group_id, asset_id, created_at) VALUES
            ('grp-skill', 'skill-valid', '2026-12-17T00:00:00Z'),
            ('grp-skill', 'skill-orphan', '2026-12-17T00:00:00Z'),
            ('grp-prompt', 'skill-valid', '2026-12-17T00:00:00Z')",
    )
    .execute(&legacy_pool)
    .await
    .expect("seed legacy group members");

    // Seed skill_remote_sources (valid + orphan).
    sqlx::query(
        "INSERT INTO skill_remote_sources (asset_id, provider, source_url, repo_url, branch, path, acquired_at, status) VALUES
            ('skill-valid', 'github', 'https://github.com/org/repo/tree/main/my-skill', 'https://github.com/org/repo.git', 'main', 'my-skill', '2026-12-17T00:00:00Z', 'clean'),
            ('skill-orphan', 'github', 'https://github.com/org/repo/tree/main/orphan', 'https://github.com/org/repo.git', 'main', 'orphan', '2026-12-17T00:00:00Z', 'clean')",
    )
    .execute(&legacy_pool)
    .await
    .expect("seed legacy remote sources");

    // Seed legacy state_revisions row for 'asset_sources'.
    sqlx::query(
        "INSERT INTO state_revisions (domain, revision, updated_at)
         VALUES ('asset_sources', 7, '2026-12-17T03:00:00Z')
         ON CONFLICT(domain) DO UPDATE SET revision = 7, updated_at = '2026-12-17T03:00:00Z'",
    )
    .execute(&legacy_pool)
    .await
    .expect("seed state_revisions asset_sources");

    legacy_pool.close().await;

    // Open with modern Database::open_async to execute 20261218000001.
    let database = Database::open_async(&db_path)
        .await
        .expect("migrate legacy db to skill_* schema");
    let pool = database.pool();

    // 1. All 8 legacy tables must be dropped.
    for legacy_table in [
        "sources",
        "assets",
        "profiles",
        "app_shortcut_items",
        "asset_mounts",
        "asset_groups",
        "asset_group_members",
        "skill_remote_sources",
    ] {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        )
        .bind(legacy_table)
        .fetch_one(pool)
        .await
        .expect("check legacy table dropped");
        assert_eq!(count, 0, "legacy table {legacy_table} must be dropped");
    }

    // 2. Verify healed library path & mapped skill_sources fields.
    let library_root: String = sqlx::query_scalar(
        "SELECT root_path FROM skill_sources WHERE id = 'assetiweave-library-skills'",
    )
    .fetch_one(pool)
    .await
    .expect("load library source");
    assert_eq!(library_root, "~/.assetiweave/skills");

    let git_row = sqlx::query(
        "SELECT origin_type, repo_root, scan_subpath FROM skill_sources WHERE id = 'src-git'",
    )
    .fetch_one(pool)
    .await
    .expect("load git source");
    assert_eq!(git_row.get::<String, _>("origin_type"), "git_repo");
    assert_eq!(
        git_row.get::<Option<String>, _>("repo_root").as_deref(),
        Some("/Users/demo/skills-repo")
    );
    assert_eq!(git_row.get::<String, _>("scan_subpath"), "sub");

    let app_origin: String =
        sqlx::query_scalar("SELECT origin_type FROM skill_sources WHERE id = 'src-app'")
            .fetch_one(pool)
            .await
            .expect("load app source");
    assert_eq!(app_origin, "app_import");

    // 3. Only valid skill survived into `skills`.
    let skill_ids: Vec<String> = sqlx::query_scalar("SELECT id FROM skills ORDER BY id")
        .fetch_all(pool)
        .await
        .expect("load skills");
    assert_eq!(skill_ids, vec!["skill-valid".to_string()]);

    // 4. Unpacked `skill_mount_targets` merged shortcut fields & dropped orphan shortcut.
    let target_row = sqlx::query(
        "SELECT provider_id, strategy, target_dir, shortcut_enabled, display_icon, shortcut_sort_order
         FROM skill_mount_targets WHERE id = 'codex'",
    )
    .fetch_one(pool)
    .await
    .expect("load migrated target");
    assert_eq!(target_row.get::<String, _>("provider_id"), "codex");
    assert_eq!(target_row.get::<String, _>("strategy"), "symlink_to_source");
    assert_eq!(target_row.get::<String, _>("target_dir"), "~/.codex/skills");
    assert_eq!(target_row.get::<i64, _>("shortcut_enabled"), 1);
    assert_eq!(target_row.get::<String, _>("display_icon"), "CX");
    assert_eq!(target_row.get::<i64, _>("shortcut_sort_order"), 2);

    // 5. Child tables kept only non-orphan skill references.
    let mount_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM skill_mounts")
        .fetch_one(pool)
        .await
        .expect("count skill_mounts");
    let group_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM skill_groups")
        .fetch_one(pool)
        .await
        .expect("count skill_groups");
    let member_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM skill_group_members")
        .fetch_one(pool)
        .await
        .expect("count skill_group_members");
    let upstream_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM skill_upstreams")
        .fetch_one(pool)
        .await
        .expect("count skill_upstreams");
    assert_eq!(mount_count, 1);
    assert_eq!(group_count, 1);
    assert_eq!(member_count, 1);
    assert_eq!(upstream_count, 1);

    // 6. State revision domain renamed `asset_sources` -> `skills` with value 7.
    let revisions = load_state_revisions_sqlx(pool)
        .await
        .expect("load migrated revisions");
    assert_eq!(revisions.revision(StateDomain::Skills), 7);
    let legacy_rev_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM state_revisions WHERE domain = 'asset_sources'")
            .fetch_one(pool)
            .await
            .expect("check asset_sources removed");
    assert_eq!(legacy_rev_count, 0);

    drop(database);
    let _ = std::fs::remove_dir_all(&test_root);
}

#[tokio::test]
async fn rescan_preserves_retained_skill_relations_and_cascades_disappeared_skills() {
    let db_path =
        std::env::temp_dir().join(format!("assetiweave-476-cascade-{}.sqlite", Uuid::new_v4()));
    let database = Database::open_async(&db_path)
        .await
        .expect("open migrated database");
    let pool = database.pool();

    sqlx::query(
        "INSERT INTO skill_sources (id, name, origin_type, root_path, created_at, updated_at)
         VALUES ('src-1', 'Source 1', 'local_folder', '/tmp/src-1', '2026-12-18T00:00:00Z', '2026-12-18T00:00:00Z')",
    )
    .execute(pool)
    .await
    .expect("insert source");
    sqlx::query(
        "INSERT INTO skill_mount_targets (id, name, provider_id, strategy, target_dir, created_at, updated_at)
         VALUES ('tgt-1', 'Target 1', 'generic', 'symlink_to_source', '/tmp/tgt-1', '2026-12-18T00:00:00Z', '2026-12-18T00:00:00Z')",
    )
    .execute(pool)
    .await
    .expect("insert target");
    sqlx::query(
        "INSERT INTO skill_groups (id, name, color, created_at, updated_at)
         VALUES ('grp-1', 'Group 1', '#10b981', '2026-12-18T00:00:00Z', '2026-12-18T00:00:00Z')",
    )
    .execute(pool)
    .await
    .expect("insert group");

    let keep_skill = sample_skill("skill-keep", "src-1");
    let drop_skill = sample_skill("skill-drop", "src-1");
    replace_source_assets_sqlx(pool, "src-1", &[keep_skill.clone(), drop_skill])
        .await
        .expect("seed initial skills");

    for skill_id in ["skill-keep", "skill-drop"] {
        sqlx::query(
            "INSERT INTO skill_mounts (skill_id, target_id, enabled, created_at, updated_at)
             VALUES (?1, 'tgt-1', 1, '2026-12-18T00:00:00Z', '2026-12-18T00:00:00Z')",
        )
        .bind(skill_id)
        .execute(pool)
        .await
        .expect("seed skill mount");
        sqlx::query(
            "INSERT INTO skill_group_members (group_id, skill_id, created_at)
             VALUES ('grp-1', ?1, '2026-12-18T00:00:00Z')",
        )
        .bind(skill_id)
        .execute(pool)
        .await
        .expect("seed group member");
        sqlx::query(
            "INSERT INTO skill_upstreams (skill_id, provider, source_url, repo_url, branch, acquired_at, status)
             VALUES (?1, 'github', 'https://github.com/org/repo', 'https://github.com/org/repo.git', 'main', '2026-12-18T00:00:00Z', 'clean')",
        )
        .bind(skill_id)
        .execute(pool)
        .await
        .expect("seed upstream");
    }

    // Re-scan retaining only `skill-keep` with updated description.
    let mut updated_keep = keep_skill.clone();
    updated_keep.description = Some("Updated description".to_string());
    replace_source_assets_sqlx(pool, "src-1", &[updated_keep])
        .await
        .expect("rescan with retained skill");

    let remaining_mounts: Vec<String> =
        sqlx::query_scalar("SELECT skill_id FROM skill_mounts ORDER BY skill_id")
            .fetch_all(pool)
            .await
            .expect("query mounts after rescan");
    let remaining_members: Vec<String> =
        sqlx::query_scalar("SELECT skill_id FROM skill_group_members ORDER BY skill_id")
            .fetch_all(pool)
            .await
            .expect("query group members after rescan");
    let remaining_upstreams: Vec<String> =
        sqlx::query_scalar("SELECT skill_id FROM skill_upstreams ORDER BY skill_id")
            .fetch_all(pool)
            .await
            .expect("query upstreams after rescan");
    assert_eq!(remaining_mounts, vec!["skill-keep".to_string()]);
    assert_eq!(remaining_members, vec!["skill-keep".to_string()]);
    assert_eq!(remaining_upstreams, vec!["skill-keep".to_string()]);

    // Deleting `skill_sources` cascades through `skills` to all child tables.
    sqlx::query("DELETE FROM skill_sources WHERE id = 'src-1'")
        .execute(pool)
        .await
        .expect("delete parent skill_sources");
    for table in [
        "skills",
        "skill_mounts",
        "skill_group_members",
        "skill_upstreams",
    ] {
        let sql = format!("SELECT COUNT(*) FROM {table}");
        let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .fetch_one(pool)
            .await
            .expect("count after source delete");
        assert_eq!(count, 0, "cascade delete must clear {table}");
    }

    drop(database);
    let _ = std::fs::remove_file(&db_path);
}

#[test]
fn validate_library_backup_root_rejects_os_temp_dir_when_db_is_persistent() {
    let persistent_db = Path::new("/Users/demo/.assetiweave/app.db");
    let temp_target = Path::new("/var/folders/x6/abc/T/assetiweave-engine-new-backup-1/skills");
    assert!(validate_library_backup_root(persistent_db, temp_target).is_err());

    let linux_tmp = Path::new("/tmp/assetiweave-backup/skills");
    assert!(validate_library_backup_root(persistent_db, linux_tmp).is_err());

    let persistent_target = Path::new("/Users/demo/.assetiweave/skills");
    assert!(validate_library_backup_root(persistent_db, persistent_target).is_ok());

    // Isolated test DBs inside temp dir remain allowed so existing tests keep working.
    let temp_db = Path::new("/tmp/assetiweave-test/app.db");
    assert!(validate_library_backup_root(temp_db, linux_tmp).is_ok());
}

fn sample_skill(id: &str, source_id: &str) -> Asset {
    Asset {
        id: id.to_string(),
        source_id: source_id.to_string(),
        slug: id.to_string(),
        name: id.to_string(),
        kind: AssetKind::Skill,
        detector_id: "builtin.skill".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: id.to_string(),
        stored_path: format!("/tmp/src-1/{id}"),
        entry_file: Some("SKILL.md".to_string()),
        description: None,
        invocation_mode: Default::default(),
        content_hash: None,
        metadata: Default::default(),
        discovered_at: "2026-12-18T00:00:00Z".to_string(),
        updated_at: "2026-12-18T00:00:00Z".to_string(),
    }
}
