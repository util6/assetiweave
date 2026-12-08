use super::*;
use crate::backend::application::mounting::types::TargetProfileInput;
use crate::backend::application::AppService;
use crate::backend::domain::{
    AppKind, AssetKind, DeploymentStrategy, ProfileSafety, RuleSet, StateDomain,
};
use crate::backend::store::Database;
use crate::backend::store::StoreError;
use std::path::PathBuf;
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

async fn open_isolated_service(label: &str) -> (AppService, PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-profile-revisions-{label}-{}",
        Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).expect("create isolated test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    (service, root)
}

fn profile_input(id: &str) -> TargetProfileInput {
    TargetProfileInput {
        id: Some(id.to_string()),
        name: format!("Profile {id}"),
        app_kind: Some(AppKind::Custom),
        target_provider_id: Some("custom".to_string()),
        target_paths: Some(vec![format!("/tmp/{id}/skills")]),
        supported_kinds: Some(vec![AssetKind::Skill]),
        deployment_strategy: Some(DeploymentStrategy::SymlinkToSource),
        enabled: Some(true),
        include: None,
        exclude: None,
        safety: None,
    }
}

/// ADR-0025: create / update / delete each commit the profile write together
/// with exactly one `asset_sources` revision bump, so a resident desktop window
/// refreshes after an external `aiwc` process mutates a target profile.
#[tokio::test(flavor = "multi_thread")]
async fn profile_create_update_delete_each_bump_asset_sources_once() {
    let (service, root) = open_isolated_service("lifecycle").await;
    let baseline = service.state_revisions().await.expect("read baseline");
    let asset_baseline = baseline.revision(StateDomain::AssetSources);

    let created = service
        .create_profile(profile_input("profile-bump"))
        .await
        .expect("create profile");
    let after_create = service.state_revisions().await.expect("read revisions");
    assert_eq!(
        after_create.revision(StateDomain::AssetSources),
        asset_baseline + 1,
        "create_profile advances asset_sources exactly once"
    );

    // Saving byte-identical content is a no-op: the stored row did not change,
    // so the revision must not move (idempotent save / startup normalization).
    service
        .update_profile(created.clone())
        .await
        .expect("re-save identical profile");
    let after_identical = service.state_revisions().await.expect("read revisions");
    assert_eq!(
        after_identical.revision(StateDomain::AssetSources),
        asset_baseline + 1,
        "an unchanged update must not advance asset_sources"
    );

    let mut renamed = created.clone();
    renamed.name = "Renamed profile".to_string();
    service
        .update_profile(renamed)
        .await
        .expect("update profile");
    let after_update = service.state_revisions().await.expect("read revisions");
    assert_eq!(
        after_update.revision(StateDomain::AssetSources),
        asset_baseline + 2,
        "a real content change advances asset_sources exactly once"
    );

    service
        .delete_profile(created.id.clone())
        .await
        .expect("delete profile");
    let after_delete = service.state_revisions().await.expect("read revisions");
    assert_eq!(
        after_delete.revision(StateDomain::AssetSources),
        asset_baseline + 3,
        "delete_profile advances asset_sources exactly once"
    );

    for domain in [
        StateDomain::Conversations,
        StateDomain::Adapters,
        StateDomain::Accounts,
        StateDomain::Settings,
        StateDomain::Tenants,
    ] {
        assert_eq!(
            after_delete.revision(domain),
            baseline.revision(domain),
            "domain {domain} must not move for target-profile writes"
        );
    }

    drop(service);
    std::fs::remove_dir_all(root).ok();
}

/// A rejected profile write never touches the transaction that carries the
/// bump, so `asset_sources` must stay put (ADR-0025 same-transaction contract).
#[tokio::test(flavor = "multi_thread")]
async fn failed_profile_write_leaves_asset_sources_revision_unchanged() {
    let (service, root) = open_isolated_service("failed-write").await;
    let baseline = service.state_revisions().await.expect("read baseline");

    let mut invalid = profile_input("profile-invalid");
    invalid.name = "   ".to_string();
    let validation_error = service
        .create_profile(invalid)
        .await
        .expect_err("an empty profile name must be rejected");
    assert!(
        validation_error
            .to_string()
            .contains("profile name is required"),
        "unexpected error: {validation_error}"
    );

    let mut missing = test_profile("profile-missing");
    missing.name = "Missing".to_string();
    let not_found_error = service
        .update_profile(missing)
        .await
        .expect_err("updating a missing profile must fail");
    assert!(
        not_found_error.to_string().contains("profile not found"),
        "unexpected error: {not_found_error}"
    );

    let after = service.state_revisions().await.expect("read revisions");
    assert_eq!(
        after.revision(StateDomain::AssetSources),
        baseline.revision(StateDomain::AssetSources),
        "a rejected profile write must not advance asset_sources"
    );

    drop(service);
    std::fs::remove_dir_all(root).ok();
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
