use super::*;
use crate::backend::domain::{
    AppKind, AssetKind, DeploymentStrategy, ProfileSafety, RuleSet, StateDomain,
};
use crate::backend::store::{load_state_revisions_sqlx, Database, StoreError};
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

    upsert_profile_sqlx(database.pool(), "default", &profile)
        .await
        .expect("upsert profile");
    sqlx::query(
        "INSERT INTO app_shortcut_items (
        profile_id, display_icon, accent_color, enabled, sort_order
    ) VALUES (?1, 'C', '#000000', 1, 0)",
    )
    .bind(&profile.id)
    .execute(database.pool())
    .await
    .expect("insert shortcut");
    let profiles = load_profiles_sqlx(database.pool(), "default")
        .await
        .expect("load profiles");
    let loaded_profile = load_profile_sqlx(database.pool(), "default", &profile.id)
        .await
        .expect("load profile");
    let missing_profile = load_profile_sqlx(database.pool(), "default", "missing")
        .await
        .expect("load missing profile");
    delete_profile_sqlx(database.pool(), "default", &profile.id)
        .await
        .expect("delete profile");
    let remaining_profiles = load_profiles_sqlx(database.pool(), "default")
        .await
        .expect("load remaining profiles");
    let shortcut_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM app_shortcut_items")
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
async fn sqlx_profile_repo_isolates_same_id_by_tenant() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-profile-tenant-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let mut default_profile = test_profile("profile-a");
    default_profile.name = "Default profile".to_string();
    let mut tenant_profile = test_profile("profile-a");
    tenant_profile.name = "Tenant profile".to_string();

    upsert_profile_sqlx(database.pool(), "default", &default_profile)
        .await
        .expect("upsert default profile");
    upsert_profile_sqlx(database.pool(), "tenant-a", &tenant_profile)
        .await
        .expect("upsert tenant profile");
    let default_loaded = load_profile_sqlx(database.pool(), "default", "profile-a")
        .await
        .expect("load default profile");
    let tenant_loaded = load_profile_sqlx(database.pool(), "tenant-a", "profile-a")
        .await
        .expect("load tenant profile");

    assert_eq!(
        default_loaded.expect("load default profile").name,
        "Default profile"
    );
    assert_eq!(
        tenant_loaded.expect("load tenant profile").name,
        "Tenant profile"
    );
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

    upsert_profile_sqlx(database.pool(), "default", &profile)
        .await
        .expect("upsert profile");
    let loaded = load_profile_sqlx(database.pool(), "default", &profile.id)
        .await
        .expect("round trip profile")
        .expect("stored profile");

    assert_eq!(loaded.target_paths, profile.target_paths);
    drop(database);
    cleanup_database(&db_path);
}

/// ADR-0025 + ADR-0020: pure store-level revision & zero-write invariants.
/// Insert/change/delete bump `asset_sources` once in the same transaction;
/// unchanged upserts (even with `display_target_paths`) and no-op deletes
/// neither write `profiles` nor move any domain revision.
#[tokio::test]
async fn sqlx_profile_repo_only_writes_and_bumps_asset_sources_on_real_changes() {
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
        "CREATE TRIGGER profiles_write_probe_insert AFTER INSERT ON profiles \
         BEGIN UPDATE profiles_write_probe SET writes = writes + 1; END",
    )
    .execute(database.pool())
    .await
    .expect("create insert trigger");
    sqlx::query(
        "CREATE TRIGGER profiles_write_probe_update AFTER UPDATE ON profiles \
         BEGIN UPDATE profiles_write_probe SET writes = writes + 1; END",
    )
    .execute(database.pool())
    .await
    .expect("create update trigger");

    let baseline = load_state_revisions_sqlx(database.pool(), "default")
        .await
        .expect("read baseline");
    let asset_baseline = baseline.revision(StateDomain::AssetSources);
    let profile = test_profile("profile-store-bump");

    upsert_profile_sqlx(database.pool(), "default", &profile)
        .await
        .expect("insert profile");
    let after_insert = load_state_revisions_sqlx(database.pool(), "default")
        .await
        .expect("read revisions after insert");
    let writes_after_insert: i64 = sqlx::query_scalar("SELECT writes FROM profiles_write_probe")
        .fetch_one(database.pool())
        .await
        .expect("read write count");
    assert_eq!(writes_after_insert, 1);
    assert_eq!(
        after_insert.revision(StateDomain::AssetSources),
        asset_baseline + 1
    );

    let mut round_tripped = profile.clone();
    round_tripped.display_target_paths = vec!["~/Library/Application Support/test".to_string()];
    upsert_profile_sqlx(database.pool(), "default", &round_tripped)
        .await
        .expect("unchanged upsert with display paths");
    let after_noop = load_state_revisions_sqlx(database.pool(), "default")
        .await
        .expect("read revisions after unchanged upsert");
    let writes_after_noop: i64 = sqlx::query_scalar("SELECT writes FROM profiles_write_probe")
        .fetch_one(database.pool())
        .await
        .expect("read write count");
    assert_eq!(
        writes_after_noop, 1,
        "unchanged profile upsert must not write to profiles table"
    );
    assert_eq!(
        after_noop.revision(StateDomain::AssetSources),
        asset_baseline + 1
    );

    let mut renamed = profile.clone();
    renamed.name = "Renamed store profile".to_string();
    upsert_profile_sqlx(database.pool(), "default", &renamed)
        .await
        .expect("update profile name");
    let after_update = load_state_revisions_sqlx(database.pool(), "default")
        .await
        .expect("read revisions after update");
    let writes_after_update: i64 = sqlx::query_scalar("SELECT writes FROM profiles_write_probe")
        .fetch_one(database.pool())
        .await
        .expect("read write count");
    assert_eq!(writes_after_update, 2);
    assert_eq!(
        after_update.revision(StateDomain::AssetSources),
        asset_baseline + 2
    );

    delete_profile_sqlx(database.pool(), "default", "non-existent-profile")
        .await
        .expect("delete missing profile");
    let after_noop_delete = load_state_revisions_sqlx(database.pool(), "default")
        .await
        .expect("read revisions after noop delete");
    assert_eq!(
        after_noop_delete.revision(StateDomain::AssetSources),
        asset_baseline + 2
    );

    delete_profile_sqlx(database.pool(), "default", &profile.id)
        .await
        .expect("delete existing profile");
    let after_delete = load_state_revisions_sqlx(database.pool(), "default")
        .await
        .expect("read revisions after delete");
    assert_eq!(
        after_delete.revision(StateDomain::AssetSources),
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
        target_paths: vec![format!("/tmp/{id}")],
        display_target_paths: Vec::new(),
        supported_kinds: vec![AssetKind::Skill],
        deployment_strategy: DeploymentStrategy::SymlinkToSource,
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
