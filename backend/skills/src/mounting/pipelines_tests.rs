use crate::test_support::AppService;

use crate::catalog::{
    AssetKind, RehydrateParams, Source, SourceKind, SourceOrigin, SourceScannerKind,
};
use crate::mounting::mounts::BatchMountWorkflowInput;
use crate::mounting::types::TargetProfileInput;
use crate::mounting::{AppKind, DeploymentStrategy, PhysicalMountStateDto};
use asset_core::tasks::{stages, StageStatus, TaskState};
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

fn assert_three_stage_completed(snapshot: &asset_core::tasks::TaskSnapshot) {
    assert_eq!(snapshot.state, TaskState::Succeeded);
    assert_eq!(snapshot.stages.len(), 3);
    assert_eq!(snapshot.stages[0].id, stages::SKILL_MOUNT_PREFLIGHT);
    assert_eq!(snapshot.stages[1].id, stages::SKILL_MOUNT_APPLY);
    assert_eq!(snapshot.stages[2].id, stages::SKILL_MOUNT_VERIFY);
    for stage in &snapshot.stages {
        assert_eq!(stage.status, StageStatus::Succeeded);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn mounting_migrate_and_rehydrate_pipelines_report_three_adr_stages() {
    let root = std::env::temp_dir().join(format!("assetiweave-pipelines-{}", Uuid::new_v4()));
    let src_dir = root.join("src");
    let alpha_dir = src_dir.join("alpha");
    fs::create_dir_all(&alpha_dir).unwrap();
    fs::write(alpha_dir.join("SKILL.md"), "---\nname: alpha\n---\n").unwrap();

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    crate::catalog::source_repo::upsert_source_sqlx(
        service.db.pool(),
        &fixture_source("src-pipe", &src_dir),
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

    let ag = service
        .create_profile(TargetProfileInput {
            id: Some("ag-pipe".to_string()),
            name: "AG Pipe".to_string(),
            app_kind: Some(AppKind::Antigravity),
            target_provider_id: Some("antigravity".to_string()),
            target_paths: Some(vec![root.join("ag-skills").to_string_lossy().to_string()]),
            deployment_strategy: Some(DeploymentStrategy::ManifestReference),
            manifest_path: Some(
                root.join("gemini/skills.json")
                    .to_string_lossy()
                    .to_string(),
            ),
            projection_path: Some(
                root.join("proj/ag.skills.json")
                    .to_string_lossy()
                    .to_string(),
            ),
            ..Default::default()
        })
        .await
        .unwrap();

    // 1. Batch mount pipeline
    let h1 = service
        .start_batch_mount_pipeline(BatchMountWorkflowInput::Explicit {
            asset_ids: vec![alpha.id.clone()],
            profile_id: ag.id.clone(),
            enabled: true,
        })
        .unwrap();
    let snap1 = h1
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("batch pipeline finished");
    assert_three_stage_completed(&snap1);

    let statuses = service
        .list_asset_mount_statuses(Some(&alpha.id))
        .await
        .unwrap();
    let ag_status = statuses.iter().find(|s| s.profile_id == ag.id).unwrap();
    assert_eq!(ag_status.state, PhysicalMountStateDto::Mounted);

    // 2. Skill batch unmount pipeline
    let h2 = service
        .start_skill_batch_mount_pipeline(vec![alpha.id.clone()], vec![ag.id.clone()], false, false)
        .unwrap();
    let snap2 = h2
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("skill batch unmount finished");
    assert_three_stage_completed(&snap2);

    // 3. Migrate target to manifest pipeline
    let h3 = service
        .start_migrate_target_to_manifest_pipeline(ag.id.clone(), true)
        .unwrap();
    let snap3 = h3
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("migrate pipeline finished");
    assert_three_stage_completed(&snap3);

    // 4. Rehydrate pipeline
    let h4 = service
        .start_rehydrate_skills_pipeline(RehydrateParams {
            dry_run: true,
            ..Default::default()
        })
        .unwrap();
    let snap4 = h4
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("rehydrate pipeline finished");
    assert_three_stage_completed(&snap4);

    drop(service);
    let _ = fs::remove_dir_all(&root);
}
