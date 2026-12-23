use crate::mounting::types::{AssetGroupInput, SourceInput};
use crate::test_support::AppService;

use crate::catalog::{
    AssetKind, GitSyncStatus, RehydrateMode, RehydrateParams, SkillRemoteSource, Source,
    SourceKind, SourceOrigin, SourceScannerKind,
};
use crate::mounting::types::TargetProfileInput;
use crate::mounting::{AppKind, DeploymentStrategy, PhysicalMountStateDto};
use asset_core::contracts::StateDomain;
use std::fs;
use std::path::Path;
use std::process::Command;
use uuid::Uuid;

fn run_git(dir: Option<&Path>, args: &[&str]) -> String {
    let mut cmd = Command::new("git");
    cmd.args(args)
        .env("GIT_AUTHOR_NAME", "Test User")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test User")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .env("GIT_TERMINAL_PROMPT", "0");
    if let Some(cwd) = dir {
        cmd.current_dir(cwd);
    }
    let output = cmd.output().expect("execute git");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn init_bare_repo_with_monorepo_skills(
    root: &Path,
) -> (std::path::PathBuf, std::path::PathBuf, String) {
    let bare = root.join("remote.git");
    let seed = root.join("seed-work");
    fs::create_dir_all(&bare).unwrap();
    run_git(Some(&bare), &["init", "--bare"]);
    run_git(
        None,
        &["clone", &bare.to_string_lossy(), &seed.to_string_lossy()],
    );
    run_git(Some(&seed), &["checkout", "-b", "main"]);

    let alpha = seed.join("packages/skills/alpha");
    let beta = seed.join("packages/skills/beta");
    fs::create_dir_all(&alpha).unwrap();
    fs::create_dir_all(&beta).unwrap();
    fs::write(
        alpha.join("SKILL.md"),
        "---\nname: alpha\ndescription: alpha v1\n---\n",
    )
    .unwrap();
    fs::write(
        beta.join("SKILL.md"),
        "---\nname: beta\ndescription: beta v1\n---\n",
    )
    .unwrap();

    run_git(Some(&seed), &["add", "."]);
    run_git(Some(&seed), &["commit", "-m", "initial skills"]);
    run_git(Some(&seed), &["push", "-u", "origin", "main"]);
    let sha1 = run_git(Some(&seed), &["rev-parse", "HEAD"]);

    let checkout = root.join("local-checkout");
    run_git(
        None,
        &[
            "clone",
            "--branch",
            "main",
            &bare.to_string_lossy(),
            &checkout.to_string_lossy(),
        ],
    );

    (bare, checkout, sha1)
}

#[tokio::test(flavor = "multi_thread")]
async fn git_repo_metadata_persisted_backfilled_and_idempotent() {
    let root = std::env::temp_dir().join(format!("assetiweave-git-meta-{}", Uuid::new_v4()));
    let (bare, checkout, sha1) = init_bare_repo_with_monorepo_skills(&root);
    let subpath = checkout.join("packages/skills");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");

    let source = service
        .add_source(SourceInput {
            id: Some("git-mono".to_string()),
            name: "Monorepo Skills".to_string(),
            kind: SourceKind::Import,
            root_path: subpath.to_string_lossy().to_string(),
            scanner_kind: Some(SourceScannerKind::Skill),
            source_origin: None,
            repo_root: None,
            scan_root: None,
            origin_app_kind: None,
            origin_provider_id: None,
            include_globs: vec!["**/SKILL.md".to_string()],
            exclude_globs: vec![],
            default_kind: Some(AssetKind::Skill),
            enabled: true,
            priority: 0,
        })
        .await
        .expect("add source");

    assert_eq!(source.source_origin, SourceOrigin::GitRepo);
    assert_eq!(source.scan_root, "packages/skills");
    assert_eq!(
        source.git_remote_url.as_deref(),
        Some(bare.to_string_lossy().as_ref())
    );
    assert_eq!(source.git_branch.as_deref(), Some("main"));
    assert_eq!(source.git_commit_sha.as_deref(), Some(sha1.as_str()));
    assert_eq!(source.git_sync_status, Some(GitSyncStatus::Clean));

    service.scan_skill_sources().await.expect("scan");

    // Simulate an older DB row that lacks git_* columns and verify startup backfill
    sqlx::query(
        "UPDATE skill_sources SET git_remote_url = NULL, git_branch = NULL, git_commit_sha = NULL, git_sync_status = NULL WHERE id = 'git-mono'",
    )
    .execute(service.db.pool())
    .await
    .unwrap();

    let catalog = service.runtime.target_catalog();
    crate::defaults::defaults::seed_skill_defaults_with_catalog(
        service.db.pool(),
        catalog.as_ref(),
    )
    .await
    .expect("first startup backfill");

    let backfilled = crate::catalog::source_repo::load_source_sqlx(service.db.pool(), "git-mono")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        backfilled.git_remote_url.as_deref(),
        Some(bare.to_string_lossy().as_ref())
    );
    assert_eq!(backfilled.git_branch.as_deref(), Some("main"));
    assert_eq!(backfilled.git_commit_sha.as_deref(), Some(sha1.as_str()));

    let rev_before = asset_core::db::load_state_revisions_sqlx(service.db.pool())
        .await
        .unwrap()
        .revision(StateDomain::Skills);
    crate::defaults::defaults::seed_skill_defaults_with_catalog(
        service.db.pool(),
        catalog.as_ref(),
    )
    .await
    .expect("second startup zero-write");
    let rev_after = asset_core::db::load_state_revisions_sqlx(service.db.pool())
        .await
        .unwrap()
        .revision(StateDomain::Skills);
    assert_eq!(rev_before, rev_after);

    drop(service);
    let _ = fs::remove_dir_all(&root);
}

async fn isolate_rehydrate_test_db(service: &AppService) {
    sqlx::query("UPDATE skill_mount_targets SET enabled = 0")
        .execute(service.db.pool())
        .await
        .expect("disable seeded default host targets in isolated rehydrate test");
    sqlx::query("DELETE FROM skill_sources")
        .execute(service.db.pool())
        .await
        .expect("clear seeded default host sources in isolated rehydrate test");
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_local_preserves_intents_and_rehydrate_restores_ids_and_targets() {
    let root = std::env::temp_dir().join(format!("assetiweave-rehydrate-{}", Uuid::new_v4()));
    let (bare, checkout, sha1) = init_bare_repo_with_monorepo_skills(&root);
    let subpath = checkout.join("packages/skills");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    isolate_rehydrate_test_db(&service).await;

    let _source = service
        .add_source(SourceInput {
            id: Some("git-mono".to_string()),
            name: "Monorepo Skills".to_string(),
            kind: SourceKind::Import,
            root_path: subpath.to_string_lossy().to_string(),
            scanner_kind: Some(SourceScannerKind::Skill),
            source_origin: Some(SourceOrigin::GitRepo),
            repo_root: None,
            scan_root: None,
            origin_app_kind: None,
            origin_provider_id: None,
            include_globs: vec!["**/SKILL.md".to_string()],
            exclude_globs: vec![],
            default_kind: Some(AssetKind::Skill),
            enabled: true,
            priority: 0,
        })
        .await
        .expect("add source");

    let assets = service.scan_skill_sources().await.expect("scan");
    let alpha = assets
        .iter()
        .find(|item| item.asset.effective_slug() == "alpha")
        .expect("alpha skill")
        .asset
        .clone();
    let beta = assets
        .iter()
        .find(|item| item.asset.effective_slug() == "beta")
        .expect("beta skill")
        .asset
        .clone();

    let group = service
        .create_skill_group(AssetGroupInput {
            id: Some("grp-1".to_string()),
            name: "Core".to_string(),
            description: None,
            color: None,
            display_icon: None,
            icon_svg: None,
            enabled: Some(true),
            sort_order: Some(0),
            rules: None,
        })
        .await
        .unwrap();
    service
        .set_skill_group_manual_members(group.group.id.clone(), vec![alpha.id.clone()])
        .await
        .unwrap();

    // Configure manifest + symlink targets and mount alpha on both
    let ag_target = service
        .create_profile(TargetProfileInput {
            id: Some("ag-test".to_string()),
            name: "AG Test".to_string(),
            app_kind: Some(AppKind::Antigravity),
            target_provider_id: Some("antigravity".to_string()),
            target_paths: Some(vec![root.join("ag-skills").to_string_lossy().to_string()]),
            deployment_strategy: Some(DeploymentStrategy::ManifestReference),
            manifest_path: Some(
                root.join("ag-cfg/skills.json")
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
    let codex_target = service
        .create_profile(TargetProfileInput {
            id: Some("codex-test".to_string()),
            name: "Codex Test".to_string(),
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

    service
        .set_asset_mount(&alpha.id, &ag_target.id, true, None)
        .await
        .unwrap();
    service
        .set_asset_mount(&alpha.id, &codex_target.id, true, None)
        .await
        .unwrap();

    // Push commit 2 from seed-work onto remote
    let seed = root.join("seed-work");
    fs::write(
        seed.join("packages/skills/alpha/SKILL.md"),
        "---\nname: alpha\ndescription: alpha v2\n---\n",
    )
    .unwrap();
    run_git(Some(&seed), &["add", "."]);
    run_git(Some(&seed), &["commit", "-m", "v2"]);
    run_git(Some(&seed), &["push", "origin", "main"]);
    let sha2 = run_git(Some(&seed), &["rev-parse", "HEAD"]);
    assert_ne!(sha1, sha2);

    // Simulate local machine checkout loss
    fs::remove_dir_all(&checkout).unwrap();
    fs::remove_dir_all(root.join("codex-skills")).unwrap();
    fs::remove_file(root.join("proj/ag.skills.json")).unwrap();

    // Full scan & refresh must NOT delete source/skills/mounts/groups; marks missing_local
    service
        .scan_skill_sources()
        .await
        .expect("scan with missing_local");
    service.refresh_recorded_assets().await.expect("refresh");

    let missing_source =
        crate::catalog::source_repo::load_source_sqlx(service.db.pool(), "git-mono")
            .await
            .unwrap()
            .expect("source must remain");
    assert_eq!(
        missing_source.git_sync_status,
        Some(GitSyncStatus::MissingLocal)
    );
    assert_eq!(
        missing_source.git_remote_url.as_deref(),
        Some(bare.to_string_lossy().as_ref())
    );

    let preserved_assets = crate::catalog::asset_repo::load_assets_sqlx(service.db.pool(), None)
        .await
        .unwrap();
    assert!(preserved_assets.iter().any(|a| a.id == alpha.id));
    assert!(preserved_assets.iter().any(|a| a.id == beta.id));
    let preserved_mounts =
        crate::mounting::mount_repo::load_enabled_asset_mounts_sqlx(service.db.pool(), None)
            .await
            .unwrap();
    assert_eq!(preserved_mounts.len(), 2);
    let group_detail = service
        .get_skill_group(group.group.id.clone())
        .await
        .unwrap();
    assert_eq!(group_detail.members.len(), 1);
    assert_eq!(group_detail.members[0].asset_id, alpha.id);

    // 1) Rehydrate in CommitSha mode -> exact sha1 checkout, IDs preserved, both targets Mounted
    let res_sha = service
        .rehydrate_skills(RehydrateParams {
            source_id: Some("git-mono".to_string()),
            mode: RehydrateMode::CommitSha,
            dry_run: false,
            reconcile: true,
        })
        .await
        .expect("rehydrate commit sha");
    assert_eq!(res_sha.sources.len(), 1);
    assert_eq!(res_sha.sources[0].action, "cloned");
    assert_eq!(
        res_sha.sources[0].checked_out_sha.as_deref(),
        Some(sha1.as_str())
    );
    assert_eq!(run_git(Some(&checkout), &["rev-parse", "HEAD"]), sha1);

    let after_sha_assets = service.scan_skill_sources().await.unwrap();
    assert!(after_sha_assets.iter().any(|a| a.asset.id == alpha.id));
    assert!(after_sha_assets.iter().any(|a| a.asset.id == beta.id));

    let statuses = service
        .list_asset_mount_statuses(Some(&alpha.id))
        .await
        .unwrap();
    for target_id in [&ag_target.id, &codex_target.id] {
        let status = statuses
            .iter()
            .find(|s| s.profile_id == *target_id)
            .expect("target status");
        assert_eq!(
            status.state,
            PhysicalMountStateDto::Mounted,
            "target {target_id} should be Mounted after rehydrate"
        );
    }

    // 2) Delete checkout again & rehydrate in Branch mode -> gets sha2
    fs::remove_dir_all(&checkout).unwrap();
    let res_branch = service
        .rehydrate_skills(RehydrateParams {
            source_id: Some("git-mono".to_string()),
            mode: RehydrateMode::Branch,
            dry_run: false,
            reconcile: true,
        })
        .await
        .expect("rehydrate branch");
    assert_eq!(res_branch.sources[0].action, "cloned");
    assert_eq!(
        res_branch.sources[0].checked_out_sha.as_deref(),
        Some(sha2.as_str())
    );
    assert_eq!(run_git(Some(&checkout), &["rev-parse", "HEAD"]), sha2);

    drop(service);
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn rehydrate_restores_missing_loose_skill_upstream_and_mounts() {
    let root =
        std::env::temp_dir().join(format!("assetiweave-upstream-rehydrate-{}", Uuid::new_v4()));
    let bare = root.join("gamma.git");
    let seed = root.join("gamma-seed");
    fs::create_dir_all(&bare).unwrap();
    run_git(Some(&bare), &["init", "--bare"]);
    run_git(
        None,
        &["clone", &bare.to_string_lossy(), &seed.to_string_lossy()],
    );
    run_git(Some(&seed), &["checkout", "-b", "main"]);
    fs::create_dir_all(seed.join("skills/gamma")).unwrap();
    fs::write(
        seed.join("skills/gamma/SKILL.md"),
        "---\nname: gamma\ndescription: loose remote skill\n---\n",
    )
    .unwrap();
    run_git(Some(&seed), &["add", "."]);
    run_git(Some(&seed), &["commit", "-m", "gamma"]);
    run_git(Some(&seed), &["push", "-u", "origin", "main"]);

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    isolate_rehydrate_test_db(&service).await;

    let lib_root = root.join("lib-skills");
    let gamma_dir = lib_root.join("downloaded/gamma");
    fs::create_dir_all(&gamma_dir).unwrap();
    fs::write(
        gamma_dir.join("SKILL.md"),
        "---\nname: gamma\ndescription: loose remote skill\n---\n",
    )
    .unwrap();

    let lib_source = Source {
        id: "assetiweave-library-skills".to_string(),
        name: "AssetIWeave Library".to_string(),
        kind: SourceKind::Local,
        root_path: lib_root.to_string_lossy().to_string(),
        scanner_kind: SourceScannerKind::Skill,
        source_origin: SourceOrigin::AssetiweaveLibrary,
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
        priority: -100,
        last_scanned_at: None,
        last_scan_status: None,
    };
    crate::catalog::source_repo::upsert_source_sqlx(service.db.pool(), &lib_source)
        .await
        .unwrap();

    let scanned = service.scan_skill_sources().await.expect("scan lib");
    let gamma_asset = scanned
        .into_iter()
        .find(|item| {
            item.asset.source_id == lib_source.id && item.asset.effective_slug() == "gamma"
        })
        .expect("scanned gamma skill")
        .asset;
    crate::catalog::skill_remote_repo::upsert_skill_remote_source_sqlx(
        service.db.pool(),
        &SkillRemoteSource {
            asset_id: gamma_asset.id.clone(),
            provider: "git".to_string(),
            source_url: bare.to_string_lossy().to_string(),
            repo_url: bare.to_string_lossy().to_string(),
            branch: "main".to_string(),
            path: Some("skills/gamma".to_string()),
            acquired_at: "2026-12-18T00:00:00Z".to_string(),
            acquired_tree_sha: None,
            local_content_hash: None,
            last_checked_at: None,
            latest_tree_sha: None,
            status: "synced".to_string(),
            message: None,
        },
    )
    .await
    .unwrap();

    let codex_target = service
        .create_profile(TargetProfileInput {
            id: Some("codex-upstream".to_string()),
            name: "Codex".to_string(),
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
    service
        .set_asset_mount(&gamma_asset.id, &codex_target.id, true, None)
        .await
        .unwrap();

    // Remove downloaded gamma skill & mounted symlink
    fs::remove_dir_all(&gamma_dir).unwrap();
    fs::remove_dir_all(root.join("codex-skills")).unwrap();

    let result = service
        .rehydrate_skills(RehydrateParams::default())
        .await
        .expect("rehydrate upstream");
    assert_eq!(result.upstreams.len(), 1);
    assert_eq!(result.upstreams[0].action, "reacquired");
    assert!(gamma_dir.join("SKILL.md").is_file());

    let statuses = service
        .list_asset_mount_statuses(Some(&gamma_asset.id))
        .await
        .unwrap();
    let codex_status = statuses
        .iter()
        .find(|s| s.profile_id == codex_target.id)
        .unwrap();
    assert_eq!(codex_status.state, PhysicalMountStateDto::Mounted);

    drop(service);
    let _ = fs::remove_dir_all(&root);
}
