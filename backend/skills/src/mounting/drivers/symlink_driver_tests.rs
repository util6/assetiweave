use super::*;
use crate::catalog::{AssetFormat, AssetKind, SourceKind, SourceOrigin, SourceScannerKind};
use crate::mounting::{AppKind, DeploymentStrategy, ProfileSafety, RuleSet, TargetScope};
use std::fs;
use std::path::Path;
use uuid::Uuid;

fn fixture_target(target_root: &Path) -> TargetProfile {
    TargetProfile {
        id: "codex".to_string(),
        name: "Codex".to_string(),
        app_kind: Some(AppKind::Codex),
        target_provider_id: "codex".to_string(),
        scope: TargetScope::Global,
        workspace_root: None,
        target_paths: vec![target_root.to_string_lossy().to_string()],
        display_target_paths: Vec::new(),
        supported_kinds: vec![AssetKind::Skill],
        deployment_strategy: DeploymentStrategy::SymlinkToSource,
        manifest_path: None,
        projection_path: None,
        last_reconciled_at: None,
        last_reconcile_status: None,
        enabled: true,
        include: RuleSet {
            kinds: vec![AssetKind::Skill],
            tags: vec![],
            groups: vec![],
            sources: vec![],
            path_patterns: vec![],
        },
        exclude: RuleSet {
            kinds: vec![],
            tags: vec![],
            groups: vec![],
            sources: vec![],
            path_patterns: vec![],
        },
        safety: ProfileSafety {
            allow_remove: false,
            allow_overwrite: false,
        },
    }
}

#[test]
fn symlink_driver_reconciles_and_removes_only_managed_symlinks() {
    let root = std::env::temp_dir().join(format!("assetiweave-symlink-drv-{}", Uuid::new_v4()));
    let source_root = root.join("sources");
    let target_root = root.join("target");
    fs::create_dir_all(source_root.join("alpha")).unwrap();
    fs::create_dir_all(source_root.join("beta")).unwrap();
    fs::create_dir_all(&target_root).unwrap();
    fs::write(source_root.join("alpha/SKILL.md"), "alpha").unwrap();
    fs::write(source_root.join("beta/SKILL.md"), "beta").unwrap();

    // User manual directory must never be touched
    fs::create_dir_all(target_root.join("user-handwritten")).unwrap();
    // Stale managed symlink pointing to beta should be removed when only alpha is enabled
    #[cfg(unix)]
    std::os::unix::fs::symlink(source_root.join("beta"), target_root.join("beta")).unwrap();

    let source = Source {
        id: "src-1".to_string(),
        name: "src-1".to_string(),
        kind: SourceKind::Local,
        root_path: source_root.to_string_lossy().to_string(),
        scanner_kind: SourceScannerKind::Skill,
        source_origin: SourceOrigin::LocalFolder,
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

    let alpha = Asset {
        id: "a-alpha".to_string(),
        source_id: "src-1".to_string(),
        slug: "alpha".to_string(),
        name: "alpha".to_string(),
        kind: AssetKind::Skill,
        detector_id: "builtin.skill".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "alpha".to_string(),
        stored_path: source_root.join("alpha").to_string_lossy().to_string(),
        entry_file: Some("SKILL.md".to_string()),
        description: None,
        invocation_mode: Default::default(),
        content_hash: None,
        metadata: Default::default(),
        discovered_at: "2026-12-18T00:00:00Z".to_string(),
        updated_at: "2026-12-18T00:00:00Z".to_string(),
    };

    let target = fixture_target(&target_root);
    let preview = SymlinkMountDriver
        .reconcile_target(
            &target,
            std::slice::from_ref(&alpha),
            std::slice::from_ref(&source),
            true,
        )
        .unwrap();
    assert!(preview.changed);
    assert_eq!(preview.applied_count, 1);
    assert_eq!(preview.removed_count, 1);
    assert!(!target_root.join("alpha").exists());

    let applied = SymlinkMountDriver
        .reconcile_target(&target, &[alpha], &[source], false)
        .unwrap();
    assert!(applied.changed);
    assert!(target_root.join("alpha").is_symlink());
    assert!(fs::symlink_metadata(target_root.join("beta")).is_err());
    assert!(target_root.join("user-handwritten").is_dir());

    let _ = fs::remove_dir_all(&root);
}
