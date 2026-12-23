use super::*;
use crate::mounting::{DeploymentStrategy, ProfileSafety, RuleSet};
use crate::test_support::AppService;
use asset_core::contracts::StateDomain;
use asset_core::db::Database;
use std::path::PathBuf;
use uuid::Uuid;

#[test]
fn target_profile_input_normalizes_absolute_home_paths_before_returning() {
    let home_target = dirs::home_dir()
        .expect("home directory")
        .join(".codex")
        .join("skills")
        .to_string_lossy()
        .to_string();

    let profile = target_profile_from_input(TargetProfileInput {
        id: Some("custom-home".to_string()),
        name: "Custom Home".to_string(),
        app_kind: Some(AppKind::Custom),
        target_provider_id: None,
        target_paths: Some(vec![home_target]),
        supported_kinds: None,
        deployment_strategy: None,
        enabled: None,
        include: None,
        exclude: None,
        safety: None,
        ..Default::default()
    })
    .expect("build target profile");

    assert_eq!(profile.target_paths, vec!["~/.codex/skills"]);
}

#[tokio::test]
async fn application_profile_persistence_normalizes_paths_around_store_access() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-app-profile-normalization-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let home_target = dirs::home_dir()
        .expect("home directory")
        .join(".codex")
        .join("skills")
        .to_string_lossy()
        .to_string();
    let mut profile = TargetProfile {
        id: "profile-home".to_string(),
        name: "Home profile".to_string(),
        app_kind: Some(AppKind::Codex),
        target_provider_id: "codex".to_string(),
        scope: crate::mounting::TargetScope::Global,
        workspace_root: None,
        target_paths: vec![home_target.clone()],
        display_target_paths: Vec::new(),
        supported_kinds: vec![AssetKind::Skill],
        deployment_strategy: DeploymentStrategy::SymlinkToSource,
        manifest_path: None,
        projection_path: None,
        last_reconciled_at: None,
        last_reconcile_status: None,
        enabled: true,
        include: RuleSet {
            kinds: Vec::new(),
            tags: Vec::new(),
            groups: Vec::new(),
            sources: Vec::new(),
            path_patterns: Vec::new(),
        },
        exclude: RuleSet {
            kinds: Vec::new(),
            tags: Vec::new(),
            groups: Vec::new(),
            sources: Vec::new(),
            path_patterns: Vec::new(),
        },
        safety: ProfileSafety {
            allow_remove: false,
            allow_overwrite: false,
        },
    };

    crate::mounting::profile_repo::upsert_profile_sqlx(database.pool(), &profile)
        .await
        .expect("seed an existing profile with an absolute path");
    let loaded = load_target_profile_sqlx(database.pool(), &profile.id)
        .await
        .expect("load profile through application")
        .expect("profile exists");
    assert_eq!(loaded.target_paths, vec!["~/.codex/skills"]);

    profile.target_paths = vec![home_target];
    upsert_target_profile_sqlx(database.pool(), &profile)
        .await
        .expect("upsert profile through application");
    let persisted = crate::mounting::profile_repo::load_profile_sqlx(database.pool(), &profile.id)
        .await
        .expect("load raw persisted profile")
        .expect("profile exists");
    assert_eq!(persisted.target_paths, vec!["~/.codex/skills"]);

    drop(database);
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
}

async fn open_isolated_service(label: &str) -> (AppService, PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-profile-display-{label}-{}",
        Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).expect("create isolated test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    (service, root)
}

fn display_profile_input(id: &str, target_paths: Vec<&str>) -> TargetProfileInput {
    TargetProfileInput {
        id: Some(id.to_string()),
        name: format!("Profile {id}"),
        app_kind: Some(AppKind::Custom),
        target_provider_id: Some("custom".to_string()),
        target_paths: Some(target_paths.into_iter().map(str::to_string).collect()),
        supported_kinds: None,
        deployment_strategy: None,
        enabled: None,
        include: None,
        exclude: None,
        safety: None,
        ..Default::default()
    }
}

/// #389 (ADR-0020): `list_profiles` is a read/output boundary. It must expose a
/// host-readable `display_target_paths` derived from the stored anchors while
/// leaving `target_paths` itself untouched.
#[tokio::test(flavor = "multi_thread")]
async fn list_profiles_exposes_host_readable_display_target_paths() {
    let (service, root) = open_isolated_service("list").await;
    service
        .create_profile(display_profile_input(
            "custom-app",
            vec!["@config/CustomApp/skills"],
        ))
        .await
        .expect("create anchored profile");
    service
        .create_profile(display_profile_input(
            "opencode-like",
            vec!["~/.config/opencode/skills"],
        ))
        .await
        .expect("create opencode-like profile");

    let profiles = service.list_profiles().await.expect("list profiles");
    let anchored = profiles
        .iter()
        .find(|profile| profile.id == "custom-app")
        .expect("anchored profile listed");
    let portable = profiles
        .iter()
        .find(|profile| profile.id == "opencode-like")
        .expect("portable profile listed");

    assert_eq!(anchored.target_paths, vec!["@config/CustomApp/skills"]);
    assert_eq!(
        anchored.display_target_paths.len(),
        1,
        "display projection must mirror target_paths"
    );
    let display = &anchored.display_target_paths[0];
    assert_ne!(
        display, "@config/CustomApp/skills",
        "display path must be resolved, never the raw anchor"
    );
    assert!(
        display.starts_with("~/"),
        "expected a home-abbreviated host path, got {display}"
    );
    assert!(
        display.ends_with("/CustomApp/skills"),
        "display path must keep the trailing segments, got {display}"
    );

    // `~/.config/opencode/skills` already lives in the home directory, so its
    // display form is the same portable string — a known-good literal from
    // ADR-0020, not a recomputation of the implementation.
    assert_eq!(portable.target_paths, vec!["~/.config/opencode/skills"]);
    assert_eq!(
        portable.display_target_paths,
        vec!["~/.config/opencode/skills"]
    );

    drop(service);
    std::fs::remove_dir_all(root).ok();
}

/// The UI must render the display path immediately after a save, so both
/// `create_profile` and `update_profile` return a populated projection.
#[tokio::test(flavor = "multi_thread")]
async fn create_and_update_profile_return_display_target_paths() {
    let (service, root) = open_isolated_service("returns").await;
    let created = service
        .create_profile(display_profile_input(
            "custom-app",
            vec!["@config/CustomApp/skills"],
        ))
        .await
        .expect("create profile");
    assert_eq!(created.display_target_paths.len(), 1);
    assert_ne!(created.display_target_paths[0], "@config/CustomApp/skills");

    let mut renamed = created.clone();
    renamed.name = "Renamed profile".to_string();
    let updated = service
        .update_profile(renamed)
        .await
        .expect("update profile");
    assert_eq!(updated.display_target_paths, created.display_target_paths);

    drop(service);
    std::fs::remove_dir_all(root).ok();
}

/// #389 / ADR-0020: the frontend round-trips `display_target_paths` back into
/// `update_profile`. Host-specific absolute paths must never reach
/// `profiles.payload`.
#[tokio::test(flavor = "multi_thread")]
async fn update_profile_never_persists_display_target_paths() {
    let (service, root) = open_isolated_service("no-leak").await;
    let created = service
        .create_profile(display_profile_input(
            "custom-app",
            vec!["@config/CustomApp/skills"],
        ))
        .await
        .expect("create profile");

    let host_display_path = dirs::home_dir()
        .expect("home directory")
        .join("host-only-display")
        .join("skills")
        .to_string_lossy()
        .to_string();
    let mut round_tripped = created.clone();
    round_tripped.name = "Renamed Custom App".to_string();
    round_tripped.display_target_paths = vec![host_display_path.clone()];
    service
        .update_profile(round_tripped)
        .await
        .expect("save round-tripped profile");

    let payload: String =
        sqlx::query_scalar("SELECT config_json FROM skill_mount_targets WHERE id = ?1")
            .bind("custom-app")
            .fetch_one(service.db.pool())
            .await
            .expect("read raw target config_json");

    assert!(
        !payload.contains("display_target_paths"),
        "derived display paths must not be persisted: {payload}"
    );
    assert!(
        !payload.contains(&host_display_path),
        "host-specific display path leaked into profiles.payload: {payload}"
    );
    assert!(
        payload.contains("@config/CustomApp/skills"),
        "the stored portable anchor must survive: {payload}"
    );

    drop(service);
    std::fs::remove_dir_all(root).ok();
}

/// The exact frontend round-trip: an otherwise unchanged save that carries a
/// derived display path must not bump `asset_sources`.
#[tokio::test(flavor = "multi_thread")]
async fn unchanged_profile_with_display_paths_does_not_bump_asset_sources() {
    let (service, root) = open_isolated_service("revisions").await;
    let created = service
        .create_profile(display_profile_input(
            "custom-app",
            vec!["@config/CustomApp/skills"],
        ))
        .await
        .expect("create profile");
    let baseline = service.state_revisions().await.expect("read baseline");

    let mut round_tripped = created.clone();
    round_tripped.display_target_paths =
        vec!["~/Library/Application Support/CustomApp/skills".to_string()];
    service
        .update_profile(round_tripped)
        .await
        .expect("save identical profile with display paths");
    let after = service.state_revisions().await.expect("read revisions");

    assert_eq!(
        after.revision(StateDomain::Skills),
        baseline.revision(StateDomain::Skills),
        "an unchanged save carrying a derived display path must not advance skills"
    );

    drop(service);
    std::fs::remove_dir_all(root).ok();
}

/// ADR-0025: create / update / delete each commit the profile write together
/// with exactly one `asset_sources` revision bump, so a resident desktop window
/// refreshes after an external `aiwc` process mutates a target profile.
#[tokio::test(flavor = "multi_thread")]
async fn profile_create_update_delete_each_bump_asset_sources_once() {
    let (service, root) = open_isolated_service("lifecycle").await;
    let baseline = service.state_revisions().await.expect("read baseline");
    let asset_baseline = baseline.revision(StateDomain::Skills);

    let created = service
        .create_profile(display_profile_input(
            "profile-bump",
            vec!["/tmp/profile-bump/skills"],
        ))
        .await
        .expect("create profile");
    let after_create = service.state_revisions().await.expect("read revisions");
    assert_eq!(
        after_create.revision(StateDomain::Skills),
        asset_baseline + 1,
        "create_profile advances skills exactly once"
    );

    // Saving byte-identical content is a no-op: the stored row did not change,
    // so the revision must not move (idempotent save / startup normalization).
    service
        .update_profile(created.clone())
        .await
        .expect("re-save identical profile");
    let after_identical = service.state_revisions().await.expect("read revisions");
    assert_eq!(
        after_identical.revision(StateDomain::Skills),
        asset_baseline + 1,
        "an unchanged update must not advance skills"
    );

    let mut renamed = created.clone();
    renamed.name = "Renamed profile".to_string();
    service
        .update_profile(renamed)
        .await
        .expect("update profile");
    let after_update = service.state_revisions().await.expect("read revisions");
    assert_eq!(
        after_update.revision(StateDomain::Skills),
        asset_baseline + 2,
        "a real content change advances skills exactly once"
    );

    service
        .delete_profile(created.id.clone())
        .await
        .expect("delete profile");
    let after_delete = service.state_revisions().await.expect("read revisions");
    assert_eq!(
        after_delete.revision(StateDomain::Skills),
        asset_baseline + 3,
        "delete_profile advances skills exactly once"
    );

    for domain in [
        StateDomain::Conversations,
        StateDomain::Adapters,
        StateDomain::Accounts,
        StateDomain::Settings,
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

    let mut invalid = display_profile_input("profile-invalid", vec!["/tmp/profile-invalid/skills"]);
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

    let mut missing = target_profile_from_input(display_profile_input(
        "profile-missing",
        vec!["/tmp/missing"],
    ))
    .expect("build missing profile");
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
        after.revision(StateDomain::Skills),
        baseline.revision(StateDomain::Skills),
        "a rejected profile write must not advance skills"
    );

    drop(service);
    std::fs::remove_dir_all(root).ok();
}

#[tokio::test]
async fn ensure_profile_can_be_deleted_allows_unmounted_profile() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-profile-delete-unmounted-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");

    // Deleting default profile should be rejected:
    let default_err = ensure_profile_can_be_deleted_sqlx(database.pool(), "codex")
        .await
        .expect_err("default profile cannot be deleted");
    assert!(default_err
        .to_string()
        .contains("default app cannot be deleted"));

    // Deleting custom unmounted profile should succeed:
    let result = ensure_profile_can_be_deleted_sqlx(database.pool(), "custom-profile").await;
    assert!(
        result.is_ok(),
        "unmounted profile must be allowed to be deleted"
    );

    drop(database);
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
}
