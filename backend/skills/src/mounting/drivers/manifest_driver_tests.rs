use super::*;
use crate::catalog::{AssetFormat, AssetKind, SourceKind, SourceOrigin, SourceScannerKind};
use crate::mounting::{AppKind, DeploymentStrategy, ProfileSafety, RuleSet, TargetScope};
use std::fs;
use uuid::Uuid;

fn test_target(root: &Path) -> TargetProfile {
    TargetProfile {
        id: "antigravity".to_string(),
        name: "Antigravity".to_string(),
        app_kind: Some(AppKind::Antigravity),
        target_provider_id: "antigravity".to_string(),
        scope: TargetScope::Global,
        workspace_root: None,
        target_paths: vec![root.join("config/skills").to_string_lossy().to_string()],
        display_target_paths: Vec::new(),
        supported_kinds: vec![AssetKind::Skill],
        deployment_strategy: DeploymentStrategy::ManifestReference,
        manifest_path: Some(
            root.join("config/skills.json")
                .to_string_lossy()
                .to_string(),
        ),
        projection_path: Some(
            root.join("projections/antigravity.skills.json")
                .to_string_lossy()
                .to_string(),
        ),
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

fn test_skill(id: &str, source_id: &str, dir: &Path) -> Asset {
    let name = dir
        .file_name()
        .and_then(|v| v.to_str())
        .unwrap_or(id)
        .to_string();
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("SKILL.md"), format!("---\nname: {name}\n---\n")).unwrap();
    Asset {
        id: id.to_string(),
        source_id: source_id.to_string(),
        slug: name.clone(),
        name,
        kind: AssetKind::Skill,
        detector_id: "builtin.skill".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: id.to_string(),
        stored_path: dir.to_string_lossy().to_string(),
        entry_file: Some("SKILL.md".to_string()),
        description: None,
        invocation_mode: Default::default(),
        content_hash: None,
        metadata: Default::default(),
        discovered_at: "2026-12-18T00:00:00Z".to_string(),
        updated_at: "2026-12-18T00:00:00Z".to_string(),
    }
}

fn test_source(id: &str, root: &Path) -> Source {
    Source {
        id: id.to_string(),
        name: id.to_string(),
        kind: SourceKind::Local,
        root_path: root.to_string_lossy().to_string(),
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
    }
}

#[test]
fn manifest_driver_aggregates_include_only_preserves_user_entries_and_removes_last_skill() {
    let root = std::env::temp_dir().join(format!("assetiweave-manifest-drv-{}", Uuid::new_v4()));
    let target = test_target(&root);
    let src_dir = root.join("repo-a/skills");
    let alpha = test_skill("s-alpha", "src-a", &src_dir.join("alpha"));
    let beta = test_skill("s-beta", "src-a", &src_dir.join("beta"));
    let source = test_source("src-a", &root.join("repo-a"));

    // Pre-existing user config in ~/.gemini/config/skills.json
    let manifest_file = root.join("config/skills.json");
    fs::create_dir_all(manifest_file.parent().unwrap()).unwrap();
    fs::write(
        &manifest_file,
        serde_json::to_string_pretty(&serde_json::json!({
            "entries": [{ "path": "/user/custom/skills", "include_only": ["my-handwritten"] }],
            "inherits": ["/user/other-projection.json"],
            "custom_flag": true
        }))
        .unwrap(),
    )
    .unwrap();

    // Pre-existing legacy symlink for alpha should be reported as residual drift, zero writes on inspect
    let target_dir = root.join("config/skills");
    fs::create_dir_all(&target_dir).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(src_dir.join("alpha"), target_dir.join("alpha")).unwrap();

    let driver = AntigravityManifestDriver;
    let pre_inspect = driver.inspect_skill(&target, &alpha, &[]).unwrap();
    assert_eq!(pre_inspect.state, PhysicalMountState::NotMounted);
    assert_eq!(
        pre_inspect.drift_reason.as_deref(),
        Some("legacy_symlink_residual")
    );
    // Pure read-only inspect did not create projection file
    assert!(!root.join("projections/antigravity.skills.json").exists());

    // Mount both alpha & beta -> projection has 1 entry with include_only: ["alpha", "beta"]
    let res = driver
        .reconcile_target(
            &target,
            &[beta.clone(), alpha.clone()],
            std::slice::from_ref(&source),
            false,
        )
        .unwrap();
    assert!(res.changed);
    assert_eq!(res.applied_count, 2);

    let proj: Value = serde_json::from_str(
        &fs::read_to_string(root.join("projections/antigravity.skills.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(proj["entries"].as_array().unwrap().len(), 1);
    assert_eq!(
        proj["entries"][0]["include_only"],
        serde_json::json!(["alpha", "beta"])
    );

    // Entry manifest preserves user entries, other inherits, and custom_flag verbatim + adds projection once
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(&manifest_file).unwrap()).unwrap();
    assert_eq!(manifest["custom_flag"], serde_json::json!(true));
    assert_eq!(
        manifest["entries"][0]["include_only"],
        serde_json::json!(["my-handwritten"])
    );
    let inherits = manifest["inherits"].as_array().unwrap();
    assert_eq!(inherits.len(), 2);
    assert_eq!(inherits[0], "/user/other-projection.json");

    // Re-running reconcile is idempotent (changed == false)
    let idem = driver
        .reconcile_target(
            &target,
            &[alpha.clone(), beta.clone()],
            std::slice::from_ref(&source),
            false,
        )
        .unwrap();
    assert!(!idem.changed);

    // Removing projection's `inherits` externally surfaces `missing_inherits`
    fs::write(&manifest_file, r#"{"entries": [], "inherits": []}"#).unwrap();
    let broken = driver.inspect_skill(&target, &alpha, &[]).unwrap();
    assert_eq!(broken.state, PhysicalMountState::Broken);
    assert_eq!(broken.drift_reason.as_deref(), Some("missing_inherits"));

    // Re-reconcile with empty asset list removes the directory entry cleanly
    let empty_res = driver
        .reconcile_target(&target, &[], &[source], false)
        .unwrap();
    assert!(empty_res.changed);
    let empty_proj: Value = serde_json::from_str(
        &fs::read_to_string(root.join("projections/antigravity.skills.json")).unwrap(),
    )
    .unwrap();
    assert!(empty_proj["entries"].as_array().unwrap().is_empty());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn manifest_driver_blocks_cross_source_slug_conflict_without_touching_disk() {
    let root = std::env::temp_dir().join(format!("assetiweave-manifest-conf-{}", Uuid::new_v4()));
    let target = test_target(&root);
    let alpha = test_skill("s-a", "src-a", &root.join("repo-a/shared"));
    let beta = test_skill("s-b", "src-b", &root.join("repo-b/shared"));
    let sources = [
        test_source("src-a", &root.join("repo-a")),
        test_source("src-b", &root.join("repo-b")),
    ];

    let err = AntigravityManifestDriver
        .reconcile_target(&target, &[alpha, beta], &sources, false)
        .expect_err("same slug across two sources must fail conflict preflight");
    assert!(err.to_string().contains("asset name conflict"));
    assert!(!root.join("projections/antigravity.skills.json").exists());
    assert!(!root.join("config/skills.json").exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn manifest_driver_refuses_to_write_under_host_home_in_tests() {
    let Some(home) = dirs::home_dir() else {
        return;
    };
    let probe_dir = home.join(format!(".assetiweave-guard-probe-{}", Uuid::new_v4()));
    let manifest_file = probe_dir.join("skills.json");
    let projection_file = probe_dir.join("antigravity.skills.json");
    let mut target = test_target(&probe_dir);
    target.manifest_path = Some(manifest_file.to_string_lossy().to_string());
    target.projection_path = Some(projection_file.to_string_lossy().to_string());

    let err = AntigravityManifestDriver
        .reconcile_target(&target, &[], &[], false)
        .expect_err("test process must refuse writing manifest or projection into host $HOME");
    assert!(
        err.to_string()
            .contains("refusing to mutate host home path"),
        "unexpected error: {err}"
    );
    assert!(
        !probe_dir.exists(),
        "guard must abort before creating any directory in host $HOME"
    );
}
