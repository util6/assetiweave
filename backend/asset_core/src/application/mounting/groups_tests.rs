use super::*;
use crate::backend::domain::catalog::{
    Asset, AssetFormat, AssetKind, Source, SourceKind, SourceOrigin, SourceScannerKind,
};
use crate::backend::domain::mounting::{
    AssetGroupRules, DeploymentStrategy, ProfileSafety, RuleSet, TargetProfile,
};
use crate::backend::store::Database;
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

fn fixture_asset() -> Asset {
    Asset {
        id: "asset-1".to_string(),
        source_id: "missing-source".to_string(),
        slug: "fixture".to_string(),
        kind: AssetKind::Skill,
        name: "fixture".to_string(),
        detector_id: "fixture".to_string(),
        detector_version: 1,
        format: crate::backend::domain::AssetFormat::Directory,
        relative_path: "fixture".to_string(),
        stored_path: "/fixture".to_string(),
        entry_file: None,
        description: None,
        invocation_mode: Default::default(),
        content_hash: None,
        metadata: Default::default(),
        discovered_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    }
}

fn fixture_profile() -> TargetProfile {
    TargetProfile {
        id: "profile-1".to_string(),
        name: "fixture".to_string(),
        app_kind: None,
        target_provider_id: "fixture".to_string(),
        scope: crate::backend::domain::TargetScope::Global,
        workspace_root: None,
        target_paths: vec![],
        display_target_paths: Vec::new(),
        supported_kinds: vec![AssetKind::Skill],
        deployment_strategy: DeploymentStrategy::SymlinkToSource,
        manifest_path: None,
        projection_path: None,
        last_reconciled_at: None,
        last_reconcile_status: None,
        enabled: true,
        include: crate::backend::domain::RuleSet {
            kinds: vec![AssetKind::Skill],
            tags: vec![],
            groups: vec![],
            sources: vec![],
            path_patterns: vec![],
        },
        exclude: crate::backend::domain::RuleSet {
            kinds: vec![],
            tags: vec![],
            groups: vec![],
            sources: vec![],
            path_patterns: vec![],
        },
        safety: crate::backend::domain::ProfileSafety {
            allow_remove: false,
            allow_overwrite: false,
        },
    }
}

#[test]
fn exclusive_mount_candidate_reports_missing_source_as_typed_not_found() {
    let error =
        validate_exclusive_mount_candidate(&fixture_asset(), &fixture_profile(), &HashMap::new())
            .expect_err("missing source must fail");

    assert!(matches!(error, AppError::NotFound(_)));
}

fn unique_temp_dir(prefix: &str) -> PathBuf {
    std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()))
}

fn cleanup_dir(path: &Path) {
    let _ = fs::remove_dir_all(path);
}

#[tokio::test]
async fn exclusive_mount_cleans_unmanaged_physical_symlinks_and_skips_conflicts() {
    let test_root = unique_temp_dir("assetiweave-exclusive-mount-test");
    let sources_dir = test_root.join("sources");
    let target_dir = test_root.join("target");
    let db_path = test_root.join("test.sqlite");

    fs::create_dir_all(&sources_dir).expect("create sources dir");
    fs::create_dir_all(&target_dir).expect("create target dir");

    let skill_a_dir = sources_dir.join("skill-a");
    let skill_b_dir = sources_dir.join("skill-b");
    let skill_c_dir = sources_dir.join("skill-c");

    fs::create_dir_all(&skill_a_dir).expect("create skill a");
    fs::create_dir_all(&skill_b_dir).expect("create skill b");
    fs::create_dir_all(&skill_c_dir).expect("create skill c");

    fs::write(skill_a_dir.join("SKILL.md"), "skill a").expect("write skill a");
    fs::write(skill_b_dir.join("SKILL.md"), "skill b").expect("write skill b");
    fs::write(skill_c_dir.join("SKILL.md"), "skill c").expect("write skill c");

    let database = Database::open_async(&db_path).await.expect("open db");

    let profile = TargetProfile {
        id: "profile-test".to_string(),
        name: "Test Profile".to_string(),
        app_kind: None,
        target_provider_id: "test".to_string(),
        scope: crate::backend::domain::TargetScope::Global,
        workspace_root: None,
        target_paths: vec![target_dir.to_string_lossy().to_string()],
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
            allow_remove: true,
            allow_overwrite: true,
        },
    };
    crate::backend::store::upsert_profile_sqlx(database.pool(), &profile)
        .await
        .expect("upsert profile");

    let source = Source {
        id: "source-test".to_string(),
        name: "Source Test".to_string(),
        kind: SourceKind::Local,
        root_path: sources_dir.to_string_lossy().to_string(),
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
        include_globs: vec!["**/*".to_string()],
        exclude_globs: vec![],
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    crate::backend::store::upsert_source_sqlx(database.pool(), &source)
        .await
        .expect("upsert source");

    let make_asset = |id: &str, dir: &Path| Asset {
        id: id.to_string(),
        source_id: source.id.clone(),
        slug: id.to_string(),
        name: id.to_string(),
        kind: AssetKind::Skill,
        detector_id: "test".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: id.to_string(),
        stored_path: dir.to_string_lossy().to_string(),
        entry_file: Some(format!("{id}/SKILL.md")),
        description: None,
        invocation_mode: Default::default(),
        content_hash: None,
        metadata: Default::default(),
        discovered_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    };

    let asset_a = make_asset("skill-a", &skill_a_dir);
    let asset_b = make_asset("skill-b", &skill_b_dir);
    let asset_c = make_asset("skill-c", &skill_c_dir);

    crate::backend::store::replace_source_assets_sqlx(
        database.pool(),
        &source.id,
        &[asset_a.clone(), asset_b.clone(), asset_c.clone()],
    )
    .await
    .expect("replace source assets");

    let group = AssetGroup {
        id: "group-a".to_string(),
        name: "Group A".to_string(),
        description: None,
        color: "#10b981".to_string(),
        asset_kind: AssetKind::Skill,
        display_icon: None,
        icon_svg: None,
        enabled: true,
        sort_order: 0,
        rules: AssetGroupRules {
            source_ids: vec![],
            relative_path_globs: vec![],
            name_contains: None,
        },
        created_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    };
    crate::backend::store::upsert_asset_group_sqlx(database.pool(), &group)
        .await
        .expect("upsert asset group");

    crate::backend::store::replace_asset_group_members_sqlx(
        database.pool(),
        &group.id,
        std::slice::from_ref(&asset_a.id),
        &[asset_a.clone(), asset_b.clone(), asset_c.clone()],
    )
    .await
    .expect("replace group members");

    // Physical filesystem setup:
    // 1. skill-a: not mounted in target_dir yet
    // 2. skill-b: external manual symlink pointing to real source skill-b (NOT registered in asset_mounts)
    let target_b_path = target_dir.join("skill-b");
    crate::backend::infrastructure::host_filesystem::HostFilesystem::current()
        .create_symlink(&skill_b_dir, &target_b_path)
        .expect("create manual symlink for skill-b");

    // 3. skill-c: conflict ordinary file occupying target path
    let target_c_path = target_dir.join("skill-c");
    fs::write(&target_c_path, "conflicting ordinary file").expect("write conflicting file");

    let input = SkillGroupExclusiveMountInput {
        group_ids: vec![group.id.clone()],
        profile_id: profile.id.clone(),
        mount_selected: true,
        dry_run: false,
    };

    // 1. Preview exclusive mount
    let preview = build_skill_group_exclusive_mount_preview_sqlx(database.pool(), &input)
        .await
        .expect("preview exclusive mount");

    assert_eq!(preview.mount.len(), 1);
    assert_eq!(preview.mount[0].asset_id, "skill-a");

    // Unmanaged physical symlink for skill-b MUST be included in unmount list!
    assert_eq!(preview.unmount.len(), 1);
    assert_eq!(preview.unmount[0].asset_id, "skill-b");

    // Conflicting non-symlink target for skill-c MUST be skipped!
    assert_eq!(preview.skipped.len(), 1);
    assert_eq!(preview.skipped[0].asset_id, "skill-c");
    assert!(
        preview.skipped[0]
            .reason
            .contains("target path is occupied"),
        "expected occupied conflict reason, got: {}",
        preview.skipped[0].reason
    );

    // 2. Apply exclusive mount
    let result = apply_skill_group_exclusive_mount_record(database.pool(), &input)
        .await
        .expect("apply exclusive mount");

    assert!(
        result.errors.is_empty(),
        "apply errors: {:?}",
        result.errors
    );

    // Verify filesystem:
    // skill-a: symlink created
    let target_a_path = target_dir.join("skill-a");
    assert!(
        fs::symlink_metadata(&target_a_path)
            .expect("target_a symlink metadata")
            .file_type()
            .is_symlink(),
        "target_a should be a symlink"
    );

    // skill-b: external symlink has been safely unmounted/removed!
    assert!(
        fs::symlink_metadata(&target_b_path).is_err(),
        "target_b symlink must be removed"
    );

    // skill-c: conflict file is untouched
    assert!(
        target_c_path.is_file(),
        "target_c conflicting file must be preserved"
    );

    // Verify database asset_mounts:
    let mounts = crate::backend::store::load_asset_mounts_sqlx(database.pool(), None)
        .await
        .expect("load asset mounts");
    let mount_a = mounts
        .iter()
        .find(|m| m.asset_id == "skill-a")
        .expect("mount a");
    assert!(mount_a.enabled, "skill-a mount should be enabled");
    let mount_b = mounts
        .iter()
        .find(|m| m.asset_id == "skill-b")
        .expect("mount b");
    assert!(!mount_b.enabled, "skill-b mount should be disabled");

    // 3. Second preview: context is now completely clean
    let second_preview = build_skill_group_exclusive_mount_preview_sqlx(database.pool(), &input)
        .await
        .expect("second preview");

    assert_eq!(second_preview.keep.len(), 1);
    assert_eq!(second_preview.keep[0].asset_id, "skill-a");
    assert_eq!(second_preview.mount.len(), 0);
    assert_eq!(second_preview.unmount.len(), 0);
    assert_eq!(second_preview.skipped.len(), 1);
    assert_eq!(second_preview.skipped[0].asset_id, "skill-c");

    drop(database);
    cleanup_dir(&test_root);
}

struct AutoMountTestCtx {
    root: PathBuf,
    sources_dir: PathBuf,
    app_local_dir: PathBuf,
    target_symlink_1: PathBuf,
    target_symlink_2: PathBuf,
    manifest_path: PathBuf,
    projection_path: PathBuf,
    service: crate::backend::application::AppService,
    profile_1: TargetProfile,
    profile_2: TargetProfile,
    profile_manifest: TargetProfile,
    source_local: Source,
    source_dup: Source,
    source_app_local: Source,
    asset_a: Asset,
    asset_b: Asset,
    asset_c: Asset,
    asset_dup_b: Asset,
    asset_app_local: Asset,
}

impl AutoMountTestCtx {
    async fn setup(label: &str) -> Self {
        let root = unique_temp_dir(&format!("assetiweave-group-auto-mount-{label}"));
        let sources_dir = root.join("sources");
        let dup_dir = root.join("dup-sources");
        let app_local_dir = root.join("app-local");
        let target_symlink_1 = root.join("target-1");
        let target_symlink_2 = root.join("target-2");
        let target_manifest_dir = root.join("target-manifest");
        let manifest_path = target_manifest_dir.join("skills.json");
        let projection_path = root.join("projections").join("manifest.skills.json");
        let db_path = root.join("app.db");

        for dir in [
            &sources_dir,
            &dup_dir,
            &app_local_dir,
            &target_symlink_1,
            &target_symlink_2,
            &target_manifest_dir,
            projection_path.parent().expect("projection parent"),
        ] {
            fs::create_dir_all(dir).expect("create test dir");
        }

        let make_skill = |base: &Path, source_id: &str, id: &str, name: &str| {
            let dir = base.join(name);
            fs::create_dir_all(&dir).expect("create skill dir");
            fs::write(dir.join("SKILL.md"), format!("# {id}\n")).expect("write SKILL.md");
            Asset {
                id: id.to_string(),
                source_id: source_id.to_string(),
                slug: name.to_string(),
                name: name.to_string(),
                kind: AssetKind::Skill,
                detector_id: "test".to_string(),
                detector_version: 1,
                format: AssetFormat::Directory,
                relative_path: name.to_string(),
                stored_path: dir.to_string_lossy().to_string(),
                entry_file: Some(format!("{name}/SKILL.md")),
                description: None,
                invocation_mode: Default::default(),
                content_hash: Some(format!("hash-{id}")),
                metadata: Default::default(),
                discovered_at: "2026-01-01T00:00:00Z".to_string(),
                updated_at: "2026-01-01T00:00:00Z".to_string(),
            }
        };

        let make_source = |id: &str, name: &str, root_path: &Path, origin: SourceOrigin| Source {
            id: id.to_string(),
            name: name.to_string(),
            kind: SourceKind::Local,
            root_path: root_path.to_string_lossy().to_string(),
            scanner_kind: SourceScannerKind::Skill,
            source_origin: origin,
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

        let service = crate::backend::application::AppService::open_with_db_path(db_path)
            .await
            .expect("open app service");

        let make_symlink_profile = |id: &str, target_dir: &Path| TargetProfile {
            id: id.to_string(),
            name: id.to_string(),
            app_kind: None,
            target_provider_id: "custom".to_string(),
            scope: crate::backend::domain::TargetScope::Global,
            workspace_root: None,
            target_paths: vec![target_dir.to_string_lossy().to_string()],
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
                allow_remove: true,
                allow_overwrite: true,
            },
        };

        let profile_1 = make_symlink_profile("profile-1", &target_symlink_1);
        let profile_2 = make_symlink_profile("profile-2", &target_symlink_2);
        let profile_manifest = TargetProfile {
            id: "profile-manifest".to_string(),
            name: "profile-manifest".to_string(),
            app_kind: Some(crate::backend::domain::AppKind::Antigravity),
            target_provider_id: "antigravity".to_string(),
            scope: crate::backend::domain::TargetScope::Global,
            workspace_root: None,
            target_paths: vec![target_manifest_dir.to_string_lossy().to_string()],
            display_target_paths: Vec::new(),
            supported_kinds: vec![AssetKind::Skill],
            deployment_strategy: DeploymentStrategy::ManifestReference,
            manifest_path: Some(manifest_path.to_string_lossy().to_string()),
            projection_path: Some(projection_path.to_string_lossy().to_string()),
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
                allow_remove: true,
                allow_overwrite: true,
            },
        };

        for profile in [&profile_1, &profile_2, &profile_manifest] {
            crate::backend::store::upsert_profile_sqlx(service.db.pool(), profile)
                .await
                .expect("upsert profile");
        }

        let source_local = make_source(
            "source-local",
            "Local",
            &sources_dir,
            SourceOrigin::LocalFolder,
        );
        let source_dup = make_source("source-dup", "Dup", &dup_dir, SourceOrigin::LocalFolder);
        let source_app_local = make_source(
            "source-app-local",
            "AppLocal",
            &app_local_dir,
            SourceOrigin::AppLocal,
        );

        for source in [&source_local, &source_dup, &source_app_local] {
            crate::backend::store::upsert_source_sqlx(service.db.pool(), source)
                .await
                .expect("upsert source");
        }

        let asset_a = make_skill(&sources_dir, &source_local.id, "skill-a", "skill-a");
        let asset_b = make_skill(&sources_dir, &source_local.id, "skill-b", "skill-b");
        let asset_c = make_skill(&sources_dir, &source_local.id, "skill-c", "skill-c-rule");
        let asset_dup_b = make_skill(&dup_dir, &source_dup.id, "skill-b-dup", "skill-b");
        let asset_app_local = make_skill(
            &app_local_dir,
            &source_app_local.id,
            "skill-app",
            "skill-app",
        );

        crate::backend::store::replace_source_assets_sqlx(
            service.db.pool(),
            &source_local.id,
            &[asset_a.clone(), asset_b.clone(), asset_c.clone()],
        )
        .await
        .expect("seed local assets");
        crate::backend::store::replace_source_assets_sqlx(
            service.db.pool(),
            &source_dup.id,
            std::slice::from_ref(&asset_dup_b),
        )
        .await
        .expect("seed dup assets");
        crate::backend::store::replace_source_assets_sqlx(
            service.db.pool(),
            &source_app_local.id,
            std::slice::from_ref(&asset_app_local),
        )
        .await
        .expect("seed app-local assets");

        Self {
            root,
            sources_dir,
            app_local_dir,
            target_symlink_1,
            target_symlink_2,
            manifest_path,
            projection_path,
            service,
            profile_1,
            profile_2,
            profile_manifest,
            source_local,
            source_dup,
            source_app_local,
            asset_a,
            asset_b,
            asset_c,
            asset_dup_b,
            asset_app_local,
        }
    }

    async fn create_group(&self, id: &str, enabled: bool, rules: AssetGroupRules) -> AssetGroup {
        let group = AssetGroup {
            id: id.to_string(),
            name: id.to_string(),
            description: None,
            color: "#10b981".to_string(),
            asset_kind: AssetKind::Skill,
            display_icon: None,
            icon_svg: None,
            enabled,
            sort_order: 0,
            rules,
            created_at: "2026-01-01T00:00:00Z".to_string(),
            updated_at: "2026-01-01T00:00:00Z".to_string(),
        };
        crate::backend::store::upsert_asset_group_sqlx(self.service.db.pool(), &group)
            .await
            .expect("upsert group");
        group
    }

    async fn is_mount_enabled(&self, asset_id: &str, profile_id: &str) -> bool {
        crate::backend::store::load_enabled_asset_mounts_sqlx(
            self.service.db.pool(),
            Some(profile_id),
        )
        .await
        .expect("load enabled mounts")
        .iter()
        .any(|mount| mount.asset_id == asset_id && mount.enabled)
    }

    fn cleanup(self) {
        let root = self.root;
        drop(self.service);
        cleanup_dir(&root);
    }
}

fn empty_rules() -> AssetGroupRules {
    AssetGroupRules {
        source_ids: vec![],
        relative_path_globs: vec![],
        name_contains: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn auto_mounts_added_manual_member_only_to_mounted_profiles() {
    let ctx = AutoMountTestCtx::setup("symlink-single").await;
    let _ = (
        &ctx.sources_dir,
        &ctx.app_local_dir,
        &ctx.manifest_path,
        &ctx.source_local,
        &ctx.source_dup,
        &ctx.source_app_local,
        &ctx.asset_c,
        &ctx.asset_dup_b,
        &ctx.asset_app_local,
    );
    let group = ctx.create_group("grp-1", true, empty_rules()).await;

    ctx.service
        .set_skill_group_manual_members(group.id.clone(), vec![ctx.asset_a.id.clone()])
        .await
        .expect("seed group member");

    // Mount group only on profile-1.
    let res = ctx
        .service
        .apply_skill_group_mount(&group.id, &ctx.profile_1.id, true)
        .await
        .expect("mount group");
    assert_eq!(res.error_count, 0);

    // Add skill-b to the mounted group.
    ctx.service
        .set_skill_group_manual_members(
            group.id.clone(),
            vec![ctx.asset_a.id.clone(), ctx.asset_b.id.clone()],
        )
        .await
        .expect("add member to mounted group");

    assert!(fs::symlink_metadata(ctx.target_symlink_1.join("skill-b")).is_ok());
    assert!(
        ctx.is_mount_enabled(&ctx.asset_b.id, &ctx.profile_1.id)
            .await
    );
    assert!(fs::symlink_metadata(ctx.target_symlink_2.join("skill-b")).is_err());
    assert!(
        !ctx.is_mount_enabled(&ctx.asset_b.id, &ctx.profile_2.id)
            .await
    );

    ctx.cleanup();
}

#[tokio::test(flavor = "multi_thread")]
async fn auto_mounts_added_member_across_symlink_and_manifest_profiles() {
    let ctx = AutoMountTestCtx::setup("multi-driver").await;
    let group = ctx.create_group("grp-multi", true, empty_rules()).await;

    ctx.service
        .set_skill_group_manual_members(group.id.clone(), vec![ctx.asset_a.id.clone()])
        .await
        .expect("seed group member");

    ctx.service
        .apply_skill_group_mount(&group.id, &ctx.profile_1.id, true)
        .await
        .expect("mount symlink profile");
    ctx.service
        .apply_skill_group_mount(&group.id, &ctx.profile_manifest.id, true)
        .await
        .expect("mount manifest profile");

    ctx.service
        .set_skill_group_manual_members(
            group.id.clone(),
            vec![ctx.asset_a.id.clone(), ctx.asset_b.id.clone()],
        )
        .await
        .expect("add skill-b");

    assert!(fs::symlink_metadata(ctx.target_symlink_1.join("skill-b")).is_ok());
    assert!(
        ctx.is_mount_enabled(&ctx.asset_b.id, &ctx.profile_1.id)
            .await
    );
    assert!(
        ctx.is_mount_enabled(&ctx.asset_b.id, &ctx.profile_manifest.id)
            .await
    );
    let projection = fs::read_to_string(&ctx.projection_path).expect("read projection json");
    assert!(
        projection.contains("skill-b"),
        "projection should include newly added skill-b: {projection}"
    );
    let manifest = fs::read_to_string(&ctx.manifest_path).expect("read manifest json");
    assert!(manifest.contains("manifest.skills.json"));

    ctx.cleanup();
}

#[tokio::test(flavor = "multi_thread")]
async fn auto_mounts_added_rule_member_when_group_rules_expand() {
    let ctx = AutoMountTestCtx::setup("rule-update").await;
    let mut group = ctx.create_group("grp-rule", true, empty_rules()).await;

    ctx.service
        .set_skill_group_manual_members(group.id.clone(), vec![ctx.asset_a.id.clone()])
        .await
        .expect("seed manual member");
    ctx.service
        .apply_skill_group_mount(&group.id, &ctx.profile_1.id, true)
        .await
        .expect("mount group");

    group.rules = AssetGroupRules {
        source_ids: vec![ctx.source_local.id.clone()],
        relative_path_globs: vec![],
        name_contains: Some("rule".to_string()),
    };
    ctx.service
        .update_skill_group(group)
        .await
        .expect("expand group rules");

    assert!(fs::symlink_metadata(ctx.target_symlink_1.join("skill-c-rule")).is_ok());
    assert!(
        ctx.is_mount_enabled(&ctx.asset_c.id, &ctx.profile_1.id)
            .await
    );

    ctx.cleanup();
}

#[tokio::test(flavor = "multi_thread")]
async fn does_not_auto_mount_for_empty_partial_unmounted_disabled_or_removed_groups() {
    let ctx = AutoMountTestCtx::setup("negative-cases").await;

    // 1. Empty group: adding first member must not auto-mount.
    let empty_group = ctx.create_group("grp-empty", true, empty_rules()).await;
    ctx.service
        .set_skill_group_manual_members(empty_group.id.clone(), vec![ctx.asset_a.id.clone()])
        .await
        .expect("add to empty group");
    assert!(
        !ctx.is_mount_enabled(&ctx.asset_a.id, &ctx.profile_1.id)
            .await
    );

    // 2. Partial mount: group has [a, b], only a is mounted; adding c must not auto-mount.
    let partial_group = ctx.create_group("grp-partial", true, empty_rules()).await;
    ctx.service
        .set_skill_group_manual_members(
            partial_group.id.clone(),
            vec![ctx.asset_a.id.clone(), ctx.asset_b.id.clone()],
        )
        .await
        .expect("seed partial group");
    ctx.service
        .mount_asset_by_id(&ctx.asset_a.id, &ctx.profile_1.id)
        .await
        .expect("mount only skill-a");
    ctx.service
        .set_skill_group_manual_members(
            partial_group.id.clone(),
            vec![
                ctx.asset_a.id.clone(),
                ctx.asset_b.id.clone(),
                ctx.asset_c.id.clone(),
            ],
        )
        .await
        .expect("add skill-c to partial group");
    assert!(
        !ctx.is_mount_enabled(&ctx.asset_c.id, &ctx.profile_1.id)
            .await
    );

    // 3. Unmounted group: after unmounting, adding a member must not auto-mount.
    let mounted_group = ctx.create_group("grp-unmounted", true, empty_rules()).await;
    ctx.service
        .set_skill_group_manual_members(mounted_group.id.clone(), vec![ctx.asset_a.id.clone()])
        .await
        .expect("seed group");
    ctx.service
        .apply_skill_group_mount(&mounted_group.id, &ctx.profile_2.id, true)
        .await
        .expect("mount group on profile-2");
    ctx.service
        .apply_skill_group_mount(&mounted_group.id, &ctx.profile_2.id, false)
        .await
        .expect("unmount group on profile-2");
    ctx.service
        .set_skill_group_manual_members(
            mounted_group.id.clone(),
            vec![ctx.asset_a.id.clone(), ctx.asset_b.id.clone()],
        )
        .await
        .expect("add skill-b after unmount");
    assert!(
        !ctx.is_mount_enabled(&ctx.asset_b.id, &ctx.profile_2.id)
            .await
    );

    // 4. Disabled group: adding a member must not auto-mount even if previous members are mounted.
    // Mount skill-a on profile-2 first so this assertion directly verifies disabled groups do not trigger.
    let disabled_group = ctx.create_group("grp-disabled", false, empty_rules()).await;
    ctx.service
        .set_skill_group_manual_members(disabled_group.id.clone(), vec![ctx.asset_a.id.clone()])
        .await
        .expect("seed disabled group");
    ctx.service
        .mount_asset_by_id(&ctx.asset_a.id, &ctx.profile_2.id)
        .await
        .expect("mount skill-a on profile-2");
    ctx.service
        .set_skill_group_manual_members(
            disabled_group.id.clone(),
            vec![ctx.asset_a.id.clone(), ctx.asset_b.id.clone()],
        )
        .await
        .expect("add skill-b to disabled group");
    assert!(
        !ctx.is_mount_enabled(&ctx.asset_b.id, &ctx.profile_2.id)
            .await
    );

    // 5. Removing a member must not unmount remaining members.
    let remove_group = ctx.create_group("grp-remove", true, empty_rules()).await;
    ctx.service
        .set_skill_group_manual_members(
            remove_group.id.clone(),
            vec![ctx.asset_a.id.clone(), ctx.asset_b.id.clone()],
        )
        .await
        .expect("seed remove group");
    ctx.service
        .apply_skill_group_mount(&remove_group.id, &ctx.profile_2.id, true)
        .await
        .expect("mount remove group");
    ctx.service
        .set_skill_group_manual_members(remove_group.id.clone(), vec![ctx.asset_a.id.clone()])
        .await
        .expect("remove skill-b");
    assert!(
        ctx.is_mount_enabled(&ctx.asset_a.id, &ctx.profile_2.id)
            .await
    );
    assert!(
        ctx.is_mount_enabled(&ctx.asset_b.id, &ctx.profile_2.id)
            .await
    );

    ctx.cleanup();
}

#[tokio::test(flavor = "multi_thread")]
async fn auto_mount_skips_app_local_and_conflicting_skills_without_blocking_valid_members() {
    let ctx = AutoMountTestCtx::setup("best-effort").await;
    let group = ctx.create_group("grp-mixed", true, empty_rules()).await;

    ctx.service
        .set_skill_group_manual_members(group.id.clone(), vec![ctx.asset_a.id.clone()])
        .await
        .expect("seed group");
    ctx.service
        .apply_skill_group_mount(&group.id, &ctx.profile_manifest.id, true)
        .await
        .expect("mount on manifest profile");

    // Pre-mount skill-b directly so asset_dup_b conflicts on link_name == "skill-b".
    ctx.service
        .mount_asset_by_id(&ctx.asset_b.id, &ctx.profile_manifest.id)
        .await
        .expect("pre-mount skill-b");

    let saved = ctx
        .service
        .set_skill_group_manual_members(
            group.id.clone(),
            vec![
                ctx.asset_a.id.clone(),
                ctx.asset_app_local.id.clone(),
                ctx.asset_dup_b.id.clone(),
                ctx.asset_c.id.clone(),
            ],
        )
        .await
        .expect("group save must succeed despite skipped auto-mounts");

    // All members are saved to the group.
    assert_eq!(saved.manual_asset_ids.len(), 4);
    // Conflicting dup and app-local are skipped; valid skill-c-rule is auto-mounted.
    assert!(
        !ctx.is_mount_enabled(&ctx.asset_app_local.id, &ctx.profile_manifest.id)
            .await
    );
    assert!(
        !ctx.is_mount_enabled(&ctx.asset_dup_b.id, &ctx.profile_manifest.id)
            .await
    );
    assert!(
        ctx.is_mount_enabled(&ctx.asset_c.id, &ctx.profile_manifest.id)
            .await
    );
    let projection = fs::read_to_string(&ctx.projection_path).expect("read projection json");
    assert!(projection.contains("skill-c-rule"));

    ctx.cleanup();
}
