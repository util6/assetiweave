use crate::test_support::AppService;

use crate::catalog::{
    AssetKind, GitSyncStatus, Source, SourceKind, SourceOrigin, SourceScannerKind,
};
use crate::mounting::types::TargetProfileInput;
use crate::mounting::{AppKind, DeploymentStrategy};
use asset_core::contracts::StateDomain;
use std::fs;
use uuid::Uuid;

fn fixture_source(id: &str, root: &std::path::Path, origin: SourceOrigin) -> Source {
    Source {
        id: id.to_string(),
        name: id.to_string(),
        kind: SourceKind::Local,
        root_path: root.to_string_lossy().to_string(),
        scanner_kind: SourceScannerKind::Skill,
        source_origin: origin,
        repo_root: None,
        scan_root: String::new(),
        git_remote_url: Some("https://github.com/example/skills.git".to_string()),
        git_branch: Some("main".to_string()),
        git_commit_sha: Some("deadbeef".to_string()),
        git_last_fetched_at: None,
        git_sync_status: Some(GitSyncStatus::Clean),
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
async fn doctor_detects_all_issue_categories_and_performs_zero_writes() {
    let root = std::env::temp_dir().join(format!("assetiweave-doctor-{}", Uuid::new_v4()));
    let git_dir = root.join("git-skills");
    let alpha_dir = git_dir.join("alpha");
    let legacy_dir = root.join("legacy-skills");
    let app_dir = root.join("app-import-skills");
    let loose_dir = app_dir.join("loose-skill");
    fs::create_dir_all(&alpha_dir).unwrap();
    fs::create_dir_all(&legacy_dir).unwrap();
    fs::create_dir_all(&loose_dir).unwrap();
    fs::write(alpha_dir.join("SKILL.md"), "---\nname: alpha\n---\n").unwrap();
    fs::write(loose_dir.join("SKILL.md"), "---\nname: loose-skill\n---\n").unwrap();

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");

    crate::catalog::source_repo::upsert_source_sqlx(
        service.db.pool(),
        &fixture_source("src-git", &git_dir, SourceOrigin::GitRepo),
    )
    .await
    .unwrap();
    crate::catalog::source_repo::upsert_source_sqlx(
        service.db.pool(),
        &fixture_source("src-app", &app_dir, SourceOrigin::AppTarget),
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

    let manifest_path = root.join("gemini/skills.json");
    let projection_path = root.join("proj/ag.skills.json");
    let ag = service
        .create_profile(TargetProfileInput {
            id: Some("ag-doc".to_string()),
            name: "AG Doc".to_string(),
            app_kind: Some(AppKind::Antigravity),
            target_provider_id: Some("antigravity".to_string()),
            target_paths: Some(vec![legacy_dir.to_string_lossy().to_string()]),
            deployment_strategy: Some(DeploymentStrategy::ManifestReference),
            manifest_path: Some(manifest_path.to_string_lossy().to_string()),
            projection_path: Some(projection_path.to_string_lossy().to_string()),
            ..Default::default()
        })
        .await
        .unwrap();

    service
        .set_asset_mount(&alpha.id, &ag.id, true, None)
        .await
        .unwrap();

    // 1. Corrupt manifest_path by stripping `inherits` -> missing_inherits
    fs::write(&manifest_path, r#"{"entries": [], "inherits": []}"#).unwrap();

    // 2. Place residual legacy symlink inside target dir -> legacy_symlink_residual
    #[cfg(unix)]
    std::os::unix::fs::symlink(&alpha_dir, legacy_dir.join("alpha-legacy")).unwrap();

    // 3. Delete git checkout & mark missing_local -> missing_local_git_source
    let mut git_src = crate::catalog::source_repo::load_source_sqlx(service.db.pool(), "src-git")
        .await
        .unwrap()
        .unwrap();
    git_src.git_sync_status = Some(GitSyncStatus::MissingLocal);
    crate::catalog::source_repo::upsert_source_sqlx(service.db.pool(), &git_src)
        .await
        .unwrap();

    let rev_before = asset_core::db::load_state_revisions_sqlx(service.db.pool())
        .await
        .unwrap()
        .revision(StateDomain::Skills);

    let report = service.diagnose_skill_health().await.expect("doctor");

    let rev_after = asset_core::db::load_state_revisions_sqlx(service.db.pool())
        .await
        .unwrap()
        .revision(StateDomain::Skills);

    assert_eq!(rev_before, rev_after, "doctor must perform zero DB writes");
    assert!(!report.healthy);
    let categories: Vec<&str> = report.issues.iter().map(|i| i.category.as_str()).collect();
    assert!(
        categories.contains(&"missing_local_git_source"),
        "{categories:?}"
    );
    assert!(
        categories.contains(&"unmanaged_app_import"),
        "{categories:?}"
    );
    assert!(categories.contains(&"missing_inherits"), "{categories:?}");
    assert!(
        categories.contains(&"legacy_symlink_residual"),
        "{categories:?}"
    );

    // 4. Delete projection_path after restoring inherits -> broken_mount must still report unhealthy
    service.reconcile_target(&ag.id, false).await.unwrap();
    let _ = fs::remove_file(legacy_dir.join("alpha-legacy"));
    let reconciled_report = service
        .diagnose_skill_health()
        .await
        .expect("reconciled doctor");
    assert!(
        !reconciled_report
            .issues
            .iter()
            .any(|i| i.target_id.as_deref() == Some(ag.id.as_str())),
        "{reconciled_report:?}"
    );
    fs::remove_file(&projection_path).unwrap();
    let missing_proj = service
        .diagnose_skill_health()
        .await
        .expect("missing proj doctor");
    assert!(!missing_proj.healthy, "{missing_proj:?}");
    assert!(missing_proj.issues.iter().any(|i| {
        i.target_id.as_deref() == Some(ag.id.as_str()) && i.category == "broken_mount"
    }));

    drop(service);
    let _ = fs::remove_dir_all(&root);
}
