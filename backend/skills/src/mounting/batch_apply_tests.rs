use crate::catalog::Asset;
use crate::mounting::types::{AssetGroupInput, SkillGroupExclusiveMountInput};
use crate::test_support::AppService;

use crate::catalog::{AssetKind, Source, SourceKind, SourceOrigin, SourceScannerKind};
use crate::mounting::types::TargetProfileInput;
use crate::mounting::{AppKind, DeploymentStrategy, PhysicalMountStateDto, TargetScope};
use asset_core::contracts::StateDomain;
use serde_json::Value;
use std::fs;
use uuid::Uuid;

fn fixture_source(id: &str, root: &std::path::Path) -> Source {
    Source {
        id: id.to_string(),
        name: id.to_string(),
        kind: SourceKind::Local,
        root_path: root.to_string_lossy().to_string(),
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
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn batch_mount_25_skills_and_exclusive_switch_use_single_tx_and_single_reconcile() {
    let root = std::env::temp_dir().join(format!("assetiweave-batch-tx-{}", Uuid::new_v4()));
    let src_dir = root.join("skills-src");
    let src_alt_dir = root.join("skills-src-alt");
    for i in 0..25 {
        let dir = src_dir.join(format!("skill-{i:02}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("SKILL.md"),
            format!("---\nname: skill-{i:02}\ndescription: skill {i}\n---\n"),
        )
        .unwrap();
    }
    let alt_dir = src_alt_dir.join("skill-00");
    fs::create_dir_all(&alt_dir).unwrap();
    fs::write(
        alt_dir.join("SKILL.md"),
        "---\nname: skill-00\ndescription: alt skill 0\n---\n",
    )
    .unwrap();

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    crate::catalog::source_repo::upsert_source_sqlx(
        service.db.pool(),
        &fixture_source("src-main", &src_dir),
    )
    .await
    .unwrap();
    crate::catalog::source_repo::upsert_source_sqlx(
        service.db.pool(),
        &fixture_source("src-alt", &src_alt_dir),
    )
    .await
    .unwrap();

    let catalog = service.scan_skill_sources().await.unwrap();
    let main_assets: Vec<Asset> = catalog
        .iter()
        .filter(|c| c.asset.source_id == "src-main")
        .map(|c| c.asset.clone())
        .collect();
    assert_eq!(main_assets.len(), 25);
    let alt_asset = catalog
        .iter()
        .find(|c| c.asset.source_id == "src-alt")
        .expect("alt skill")
        .asset
        .clone();

    let projection_path = root.join("projections/ag.skills.json");
    let manifest_path = root.join("gemini/skills.json");
    let ag = service
        .create_profile(TargetProfileInput {
            id: Some("ag-batch".to_string()),
            name: "AG Batch".to_string(),
            app_kind: Some(AppKind::Antigravity),
            target_provider_id: Some("antigravity".to_string()),
            target_paths: Some(vec![root.join("ag-skills").to_string_lossy().to_string()]),
            deployment_strategy: Some(DeploymentStrategy::ManifestReference),
            manifest_path: Some(manifest_path.to_string_lossy().to_string()),
            projection_path: Some(projection_path.to_string_lossy().to_string()),
            ..Default::default()
        })
        .await
        .unwrap();
    let codex = service
        .create_profile(TargetProfileInput {
            id: Some("codex-batch".to_string()),
            name: "Codex Batch".to_string(),
            app_kind: Some(AppKind::Codex),
            target_provider_id: Some("codex".to_string()),
            target_paths: Some(vec![root
                .join("codex-skills")
                .to_string_lossy()
                .to_string()]),
            deployment_strategy: Some(DeploymentStrategy::SymlinkToSource),
            ..Default::default()
        })
        .await
        .unwrap();

    let all_25_ids: Vec<String> = main_assets.iter().map(|a| a.id.clone()).collect();
    let rev_before = asset_core::db::load_state_revisions_sqlx(service.db.pool())
        .await
        .unwrap()
        .revision(StateDomain::Skills);

    let batch_out = service
        .apply_skill_batch_mount(
            all_25_ids.clone(),
            vec![ag.id.clone(), codex.id.clone()],
            true,
            false,
        )
        .await
        .expect("batch mount 25 skills");

    let rev_after = asset_core::db::load_state_revisions_sqlx(service.db.pool())
        .await
        .unwrap()
        .revision(StateDomain::Skills);
    assert_eq!(batch_out.error_count, 0);
    assert_eq!(batch_out.updated_count, 50);
    assert_eq!(
        rev_after - rev_before,
        1,
        "mounting 25 skills across 2 targets must bump skills revision exactly once"
    );

    let proj_json: Value =
        serde_json::from_str(&fs::read_to_string(&projection_path).unwrap()).unwrap();
    assert_eq!(
        proj_json["entries"][0]["include_only"]
            .as_array()
            .unwrap()
            .len(),
        25
    );

    // Exclusive switch on AG from group A to group B (cross-source replacement + subset)
    let group_b_ids = vec![
        alt_asset.id.clone(),
        main_assets[1].id.clone(),
        main_assets[2].id.clone(),
    ];
    let grp_b = service
        .create_skill_group_with_members(
            AssetGroupInput {
                id: Some("grp-b".to_string()),
                name: "Group B".to_string(),
                description: None,
                color: None,
                display_icon: None,
                icon_svg: None,
                enabled: Some(true),
                sort_order: Some(0),
                rules: None,
            },
            group_b_ids,
        )
        .await
        .unwrap();

    let rev_before_switch = asset_core::db::load_state_revisions_sqlx(service.db.pool())
        .await
        .unwrap()
        .revision(StateDomain::Skills);
    let switch_res = service
        .apply_skill_group_exclusive_mount(SkillGroupExclusiveMountInput {
            group_ids: vec![grp_b.group.id.clone()],
            profile_id: ag.id.clone(),
            mount_selected: true,
            dry_run: false,
        })
        .await
        .expect("exclusive switch");
    let rev_after_switch = asset_core::db::load_state_revisions_sqlx(service.db.pool())
        .await
        .unwrap()
        .revision(StateDomain::Skills);

    assert!(switch_res.errors.is_empty());
    assert_eq!(
        rev_after_switch - rev_before_switch,
        1,
        "exclusive switch replacing 23 skills must bump skills revision exactly once"
    );

    let proj_after: Value =
        serde_json::from_str(&fs::read_to_string(&projection_path).unwrap()).unwrap();
    let entries = proj_after["entries"].as_array().unwrap();
    let total_included: usize = entries
        .iter()
        .map(|entry| entry["include_only"].as_array().unwrap().len())
        .sum();
    assert_eq!(total_included, 3);

    drop(service);
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn workspace_scoped_targets_mount_and_clean_unmount() {
    let root = std::env::temp_dir().join(format!("assetiweave-workspace-{}", Uuid::new_v4()));
    let src_dir = root.join("src");
    let alpha_dir = src_dir.join("alpha");
    fs::create_dir_all(&alpha_dir).unwrap();
    fs::write(alpha_dir.join("SKILL.md"), "---\nname: alpha\n---\n").unwrap();

    let ws_manifest_dir = root.join("project-manifest");
    let ws_symlink_dir = root.join("project-symlink");
    let global_dir = root.join("global-codex-skills");
    fs::create_dir_all(&ws_manifest_dir).unwrap();
    fs::create_dir_all(&ws_symlink_dir).unwrap();

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    crate::catalog::source_repo::upsert_source_sqlx(
        service.db.pool(),
        &fixture_source("src-ws", &src_dir),
    )
    .await
    .unwrap();
    let catalog = service.scan_skill_sources().await.unwrap();
    let alpha = catalog
        .iter()
        .find(|c| c.asset.effective_slug() == "alpha")
        .unwrap()
        .asset
        .clone();

    let global_target = service
        .create_profile(TargetProfileInput {
            id: Some("global-codex".to_string()),
            name: "Global Codex".to_string(),
            app_kind: Some(AppKind::Codex),
            target_provider_id: Some("codex".to_string()),
            target_paths: Some(vec![global_dir.to_string_lossy().to_string()]),
            deployment_strategy: Some(DeploymentStrategy::SymlinkToSource),
            ..Default::default()
        })
        .await
        .unwrap();

    let ws_manifest_proj = root.join("proj/ws-manifest.skills.json");
    let ws_manifest_target = service
        .create_profile(TargetProfileInput {
            id: Some("ws-manifest".to_string()),
            name: "Workspace Manifest".to_string(),
            scope: Some(TargetScope::Workspace),
            workspace_root: Some(ws_manifest_dir.to_string_lossy().to_string()),
            deployment_strategy: Some(DeploymentStrategy::ManifestReference),
            projection_path: Some(ws_manifest_proj.to_string_lossy().to_string()),
            ..Default::default()
        })
        .await
        .unwrap();

    let ws_symlink_target = service
        .create_profile(TargetProfileInput {
            id: Some("ws-symlink".to_string()),
            name: "Workspace Symlink".to_string(),
            scope: Some(TargetScope::Workspace),
            workspace_root: Some(ws_symlink_dir.to_string_lossy().to_string()),
            deployment_strategy: Some(DeploymentStrategy::SymlinkToSource),
            ..Default::default()
        })
        .await
        .unwrap();

    // Missing workspace_root on workspace target is rejected
    let missing_ws_err = service
        .create_profile(TargetProfileInput {
            id: Some("ws-invalid".to_string()),
            name: "Invalid WS".to_string(),
            scope: Some(TargetScope::Workspace),
            ..Default::default()
        })
        .await
        .unwrap_err();
    assert!(missing_ws_err
        .to_string()
        .contains("workspace_root is required"));

    // Mount alpha to global + both workspace targets
    service
        .apply_skill_batch_mount(
            vec![alpha.id.clone()],
            vec![
                global_target.id.clone(),
                ws_manifest_target.id.clone(),
                ws_symlink_target.id.clone(),
            ],
            true,
            false,
        )
        .await
        .unwrap();

    assert!(ws_manifest_dir.join(".agents/skills.json").is_file());
    assert!(ws_manifest_proj.is_file());
    assert!(ws_symlink_dir.join(".agents/skills/alpha").is_symlink());
    assert!(global_dir.join("alpha").is_symlink());

    // Unmount all from workspace targets -> project dirs become clean, global untouched
    service
        .unmount_all_managed_skill_mounts(
            vec![ws_manifest_target.id.clone(), ws_symlink_target.id.clone()],
            false,
            true,
        )
        .await
        .unwrap();

    assert!(!ws_manifest_dir.join(".agents/skills.json").exists());
    assert!(!ws_manifest_dir.join(".agents").exists());
    assert!(ws_manifest_dir.is_dir());
    assert!(!ws_manifest_proj.exists());

    assert!(!ws_symlink_dir.join(".agents/skills/alpha").exists());
    assert!(!ws_symlink_dir.join(".agents/skills").exists());
    assert!(!ws_symlink_dir.join(".agents").exists());
    assert!(ws_symlink_dir.is_dir());

    let statuses = service
        .list_asset_mount_statuses(Some(&alpha.id))
        .await
        .unwrap();
    let global_status = statuses
        .iter()
        .find(|s| s.profile_id == global_target.id)
        .unwrap();
    assert_eq!(global_status.state, PhysicalMountStateDto::Mounted);

    drop(service);
    let _ = fs::remove_dir_all(&root);
}
