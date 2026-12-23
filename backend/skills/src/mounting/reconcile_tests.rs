use crate::test_support::AppService;

use crate::catalog::{
    Asset, AssetFormat, AssetKind, Source, SourceKind, SourceOrigin, SourceScannerKind,
};
use crate::mounting::types::TargetProfileInput;
use crate::mounting::{AppKind, DeploymentStrategy, PhysicalMountStateDto};
use serde_json::Value;
use std::fs;
use uuid::Uuid;

#[tokio::test(flavor = "multi_thread")]
async fn single_skill_mount_unmount_and_migration_work_for_antigravity_manifest_target() {
    let root = std::env::temp_dir().join(format!("assetiweave-reconcile-{}", Uuid::new_v4()));
    let src_dir = root.join("git-skills");
    let alpha_dir = src_dir.join("alpha");
    let beta_dir = src_dir.join("beta");
    let legacy_dir = root.join("legacy-skills");
    let target_dir = root.join("gemini-skills");
    let manifest_path = root.join("gemini-config/skills.json");
    let projection_path = root.join("projections/ag.skills.json");

    fs::create_dir_all(&alpha_dir).unwrap();
    fs::create_dir_all(&beta_dir).unwrap();
    fs::create_dir_all(&legacy_dir).unwrap();
    fs::create_dir_all(target_dir.join("manual-dir")).unwrap();
    fs::write(alpha_dir.join("SKILL.md"), "---\nname: alpha\n---\n").unwrap();
    fs::write(beta_dir.join("SKILL.md"), "---\nname: beta\n---\n").unwrap();

    let external_dir = root.join("external-unmanaged");
    fs::create_dir_all(&external_dir).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&alpha_dir, legacy_dir.join("alpha")).unwrap();
        std::os::unix::fs::symlink(&external_dir, target_dir.join("external-link")).unwrap();
    }

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");

    let source = Source {
        id: "src-git".to_string(),
        name: "Git Skills".to_string(),
        kind: SourceKind::Local,
        root_path: src_dir.to_string_lossy().to_string(),
        scanner_kind: SourceScannerKind::Skill,
        source_origin: SourceOrigin::GitRepo,
        repo_root: None,
        scan_root: String::new(),
        git_remote_url: None,
        git_branch: None,
        git_commit_sha: None,
        git_last_fetched_at: None,
        git_sync_status: None,
        origin_app_kind: None,
        origin_provider_id: None,
        include_globs: vec!["**/SKILL.md".to_string()],
        exclude_globs: vec![],
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    crate::catalog::source_repo::upsert_source_sqlx(service.db.pool(), &source)
        .await
        .unwrap();

    let alpha = Asset {
        id: "skill-alpha".to_string(),
        source_id: "src-git".to_string(),
        slug: "alpha".to_string(),
        name: "alpha".to_string(),
        kind: AssetKind::Skill,
        detector_id: "builtin.skill".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "alpha".to_string(),
        stored_path: alpha_dir.to_string_lossy().to_string(),
        entry_file: Some("SKILL.md".to_string()),
        description: None,
        invocation_mode: Default::default(),
        content_hash: None,
        metadata: Default::default(),
        discovered_at: "2026-12-18T00:00:00Z".to_string(),
        updated_at: "2026-12-18T00:00:00Z".to_string(),
    };
    let beta = Asset {
        id: "skill-beta".to_string(),
        source_id: "src-git".to_string(),
        slug: "beta".to_string(),
        name: "beta".to_string(),
        kind: AssetKind::Skill,
        detector_id: "builtin.skill".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "beta".to_string(),
        stored_path: beta_dir.to_string_lossy().to_string(),
        entry_file: Some("SKILL.md".to_string()),
        description: None,
        invocation_mode: Default::default(),
        content_hash: None,
        metadata: Default::default(),
        discovered_at: "2026-12-18T00:00:00Z".to_string(),
        updated_at: "2026-12-18T00:00:00Z".to_string(),
    };
    crate::catalog::asset_repo::replace_source_assets_sqlx(
        service.db.pool(),
        "src-git",
        &[alpha.clone(), beta.clone()],
    )
    .await
    .unwrap();

    // Seed an isolated Antigravity target starting in legacy symlink mode
    let target = service
        .create_profile(TargetProfileInput {
            id: Some("ag-test".to_string()),
            name: "Antigravity Test".to_string(),
            app_kind: Some(AppKind::Custom),
            target_provider_id: Some("custom".to_string()),
            target_paths: Some(vec![
                target_dir.to_string_lossy().to_string(),
                legacy_dir.to_string_lossy().to_string(),
            ]),
            deployment_strategy: Some(DeploymentStrategy::SymlinkToSource),
            manifest_path: Some(manifest_path.to_string_lossy().to_string()),
            projection_path: Some(projection_path.to_string_lossy().to_string()),
            enabled: Some(true),
            ..Default::default()
        })
        .await
        .unwrap();

    // Also ensure read-only inspection sees legacy symlink without writing files
    let statuses_before = service
        .list_asset_mount_statuses(Some(&alpha.id))
        .await
        .unwrap();
    let alpha_before = statuses_before
        .iter()
        .find(|s| s.profile_id == target.id)
        .unwrap();
    assert_eq!(alpha_before.state, PhysicalMountStateDto::NotMounted);
    assert!(!projection_path.exists());

    // Dry-run migration leaves symlinks intact and does not write manifest
    let dry = service
        .migrate_target_to_manifest(&target.id, true)
        .await
        .unwrap();
    assert!(dry.dry_run);
    assert!(!dry.verified);
    assert_eq!(dry.migrated_skills, vec!["skill-alpha".to_string()]);
    assert_eq!(dry.removed_symlinks.len(), 1);
    assert_eq!(dry.skipped_entries.len(), 2); // manual-dir + external-link
    assert!(!projection_path.exists());
    assert!(fs::symlink_metadata(legacy_dir.join("alpha")).is_ok());

    // Real migration writes & verifies manifest+inherits first, then cleans only managed symlink
    let migrated = service
        .migrate_target_to_manifest(&target.id, false)
        .await
        .unwrap();
    assert!(migrated.verified);
    assert_eq!(migrated.migrated_skills, vec!["skill-alpha".to_string()]);
    assert!(projection_path.is_file());
    assert!(manifest_path.is_file());
    assert!(fs::symlink_metadata(legacy_dir.join("alpha")).is_err());
    assert!(target_dir.join("manual-dir").is_dir());
    assert!(fs::symlink_metadata(target_dir.join("external-link")).is_ok());

    // Single-skill mount adds `beta` to include_only
    let mount_beta = service
        .mount_asset_by_id(&beta.id, &target.id)
        .await
        .unwrap();
    assert_eq!(mount_beta.status.state, PhysicalMountStateDto::Mounted);
    let proj_after_mount: Value =
        serde_json::from_str(&fs::read_to_string(&projection_path).unwrap()).unwrap();
    assert_eq!(
        proj_after_mount["entries"][0]["include_only"],
        serde_json::json!(["alpha", "beta"])
    );

    // Single-skill unmount removes `alpha` while keeping `beta`
    let unmount_alpha = service
        .unmount_asset_by_id(&alpha.id, &target.id)
        .await
        .unwrap();
    assert_eq!(
        unmount_alpha.status.state,
        PhysicalMountStateDto::NotMounted
    );
    let proj_after_unmount: Value =
        serde_json::from_str(&fs::read_to_string(&projection_path).unwrap()).unwrap();
    assert_eq!(
        proj_after_unmount["entries"][0]["include_only"],
        serde_json::json!(["beta"])
    );

    drop(service);
    let _ = fs::remove_dir_all(&root);
}
