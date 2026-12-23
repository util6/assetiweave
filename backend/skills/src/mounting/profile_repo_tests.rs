use super::*;
use crate::catalog::AssetKind;
use crate::mounting::{AppKind, DeploymentStrategy, ProfileSafety, RuleSet};
use asset_core::contracts::StateDomain;
use asset_core::db::{load_state_revisions_sqlx, Database, StoreError};
use uuid::Uuid;

#[test]
fn legacy_profile_payload_derives_a_provider_id_and_round_trips() {
    let legacy = serde_json::json!({
        "id": "codex",
        "name": "Codex",
        "app_kind": "codex",
        "target_paths": ["~/.codex/skills"],
        "supported_kinds": ["skill"],
        "deployment_strategy": "symlink_to_source",
        "enabled": true,
        "include": { "kinds": ["skill"], "tags": [], "groups": [], "sources": [], "path_patterns": [] },
        "exclude": { "kinds": ["unclassified"], "tags": [], "groups": [], "sources": [], "path_patterns": [] },
        "safety": { "allow_remove": false, "allow_overwrite": false }
    });
    let profile: TargetProfile = serde_json::from_value(legacy).expect("decode legacy profile");

    let migrated = normalize_legacy_profile_provider_id(profile);
    assert_eq!(migrated.target_provider_id, "codex");
    let encoded = serde_json::to_string(&migrated).expect("encode migrated profile");
    let decoded: TargetProfile = serde_json::from_str(&encoded).expect("decode migrated profile");
    assert_eq!(decoded.target_provider_id, "codex");
}

/// #389: payloads written before `display_target_paths` existed must still
/// decode; serde `default` yields the empty (read-only) projection.
#[test]
fn profile_payload_without_display_target_paths_still_decodes() {
    let legacy = serde_json::json!({
        "id": "custom-app",
        "name": "Custom App",
        "app_kind": "custom",
        "target_provider_id": "custom",
        "target_paths": ["@config/CustomApp/skills"],
        "supported_kinds": ["skill"],
        "deployment_strategy": "symlink_to_source",
        "enabled": true,
        "include": { "kinds": ["skill"], "tags": [], "groups": [], "sources": [], "path_patterns": [] },
        "exclude": { "kinds": ["unclassified"], "tags": [], "groups": [], "sources": [], "path_patterns": [] },
        "safety": { "allow_remove": false, "allow_overwrite": false }
    });
    let profile: TargetProfile = serde_json::from_value(legacy).expect("decode pre-#389 payload");

    assert!(profile.display_target_paths.is_empty());
    assert_eq!(profile.target_paths, vec!["@config/CustomApp/skills"]);
}

#[tokio::test]
async fn sqlx_profile_repo_round_trips_and_deletes_related_rows() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-profile-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let profile = test_profile("profile-a");

    upsert_profile_sqlx(database.pool(), &profile)
        .await
        .expect("upsert profile");
    sqlx::query(
        "UPDATE skill_mount_targets
         SET shortcut_enabled = 1,
             display_icon = 'C',
             accent_color = '#000000',
             shortcut_sort_order = 0
         WHERE id = ?1",
    )
    .bind(&profile.id)
    .execute(database.pool())
    .await
    .expect("update shortcut metadata");
    let profiles = load_profiles_sqlx(database.pool())
        .await
        .expect("load profiles");
    let loaded_profile = load_profile_sqlx(database.pool(), &profile.id)
        .await
        .expect("load profile");
    let missing_profile = load_profile_sqlx(database.pool(), "missing")
        .await
        .expect("load missing profile");
    delete_profile_sqlx(database.pool(), &profile.id)
        .await
        .expect("delete profile");
    let remaining_profiles = load_profiles_sqlx(database.pool())
        .await
        .expect("load remaining profiles");
    let shortcut_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM skill_mount_targets WHERE shortcut_enabled = 1")
            .fetch_one(database.pool())
            .await
            .map_err(StoreError::external)
            .expect("count shortcuts");

    assert_eq!(profiles, vec![profile.clone()]);
    assert_eq!(loaded_profile.expect("load profile by id").id, profile.id);
    assert!(missing_profile.is_none());
    assert!(remaining_profiles.is_empty());
    assert_eq!(shortcut_count, 0);
    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_profile_repo_preserves_target_paths_without_host_normalization() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-profile-home-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let mut profile = test_profile("profile-home");
    profile.target_paths = vec![dirs::home_dir()
        .expect("home directory")
        .join(".codex")
        .join("skills")
        .to_string_lossy()
        .to_string()];

    upsert_profile_sqlx(database.pool(), &profile)
        .await
        .expect("upsert profile");
    let loaded = load_profile_sqlx(database.pool(), &profile.id)
        .await
        .expect("round trip profile")
        .expect("stored profile");

    assert_eq!(loaded.target_paths, profile.target_paths);
    drop(database);
    cleanup_database(&db_path);
}

/// ADR-0025 + ADR-0020 + ADR-0028: pure store-level revision & zero-write invariants.
/// Insert/change/delete bump `skills` once in the same transaction;
/// unchanged upserts (even with `display_target_paths`) and no-op deletes
/// neither write `skill_mount_targets` nor move any domain revision.
#[tokio::test]
async fn sqlx_profile_repo_only_writes_and_bumps_skills_on_real_changes() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-profile-repo-revisions-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    sqlx::query("CREATE TABLE profiles_write_probe (writes INTEGER NOT NULL)")
        .execute(database.pool())
        .await
        .expect("create probe table");
    sqlx::query("INSERT INTO profiles_write_probe (writes) VALUES (0)")
        .execute(database.pool())
        .await
        .expect("init probe count");
    sqlx::query(
        "CREATE TRIGGER profiles_write_probe_insert AFTER INSERT ON skill_mount_targets \
         BEGIN UPDATE profiles_write_probe SET writes = writes + 1; END",
    )
    .execute(database.pool())
    .await
    .expect("create insert trigger");
    sqlx::query(
        "CREATE TRIGGER profiles_write_probe_update AFTER UPDATE ON skill_mount_targets \
         BEGIN UPDATE profiles_write_probe SET writes = writes + 1; END",
    )
    .execute(database.pool())
    .await
    .expect("create update trigger");

    let baseline = load_state_revisions_sqlx(database.pool())
        .await
        .expect("read baseline");
    let asset_baseline = baseline.revision(StateDomain::Skills);
    let profile = test_profile("profile-store-bump");

    upsert_profile_sqlx(database.pool(), &profile)
        .await
        .expect("insert profile");
    let after_insert = load_state_revisions_sqlx(database.pool())
        .await
        .expect("read revisions after insert");
    let writes_after_insert: i64 = sqlx::query_scalar("SELECT writes FROM profiles_write_probe")
        .fetch_one(database.pool())
        .await
        .expect("read write count");
    assert_eq!(writes_after_insert, 1);
    assert_eq!(
        after_insert.revision(StateDomain::Skills),
        asset_baseline + 1
    );

    let mut round_tripped = profile.clone();
    round_tripped.display_target_paths = vec!["~/Library/Application Support/test".to_string()];
    upsert_profile_sqlx(database.pool(), &round_tripped)
        .await
        .expect("unchanged upsert with display paths");
    let after_noop = load_state_revisions_sqlx(database.pool())
        .await
        .expect("read revisions after unchanged upsert");
    let writes_after_noop: i64 = sqlx::query_scalar("SELECT writes FROM profiles_write_probe")
        .fetch_one(database.pool())
        .await
        .expect("read write count");
    assert_eq!(
        writes_after_noop, 1,
        "unchanged profile upsert must not write to skill_mount_targets table"
    );
    assert_eq!(after_noop.revision(StateDomain::Skills), asset_baseline + 1);

    let mut renamed = profile.clone();
    renamed.name = "Renamed store profile".to_string();
    upsert_profile_sqlx(database.pool(), &renamed)
        .await
        .expect("update profile name");
    let after_update = load_state_revisions_sqlx(database.pool())
        .await
        .expect("read revisions after update");
    let writes_after_update: i64 = sqlx::query_scalar("SELECT writes FROM profiles_write_probe")
        .fetch_one(database.pool())
        .await
        .expect("read write count");
    assert_eq!(writes_after_update, 2);
    assert_eq!(
        after_update.revision(StateDomain::Skills),
        asset_baseline + 2
    );

    delete_profile_sqlx(database.pool(), "non-existent-profile")
        .await
        .expect("delete missing profile");
    let after_noop_delete = load_state_revisions_sqlx(database.pool())
        .await
        .expect("read revisions after noop delete");
    assert_eq!(
        after_noop_delete.revision(StateDomain::Skills),
        asset_baseline + 2
    );

    delete_profile_sqlx(database.pool(), &profile.id)
        .await
        .expect("delete existing profile");
    let after_delete = load_state_revisions_sqlx(database.pool())
        .await
        .expect("read revisions after delete");
    assert_eq!(
        after_delete.revision(StateDomain::Skills),
        asset_baseline + 3
    );

    drop(database);
    cleanup_database(&db_path);
}

fn test_profile(id: &str) -> TargetProfile {
    TargetProfile {
        id: id.to_string(),
        name: id.to_string(),
        app_kind: Some(AppKind::Codex),
        target_provider_id: "codex".to_string(),
        scope: TargetScope::Global,
        workspace_root: None,
        target_paths: vec![format!("/tmp/{id}")],
        display_target_paths: Vec::new(),
        supported_kinds: vec![AssetKind::Skill],
        deployment_strategy: DeploymentStrategy::SymlinkToSource,
        manifest_path: None,
        projection_path: None,
        last_reconciled_at: None,
        last_reconcile_status: None,
        enabled: true,
        include: empty_rules(),
        exclude: empty_rules(),
        safety: ProfileSafety {
            allow_remove: false,
            allow_overwrite: false,
        },
    }
}

fn empty_rules() -> RuleSet {
    RuleSet {
        kinds: Vec::new(),
        tags: Vec::new(),
        groups: Vec::new(),
        sources: Vec::new(),
        path_patterns: Vec::new(),
    }
}

fn cleanup_database(db_path: &std::path::Path) {
    let _ = std::fs::remove_file(db_path);
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
}
