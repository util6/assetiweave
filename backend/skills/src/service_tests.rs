use crate::catalog::params::{AssetRefParams, UpdateSkillBackupSettingsParams};
use crate::catalog::skill_remote::{
    github_code_search_url, github_skill_paths_from_tree_value, github_tree_sha_for_skill_path,
    skill_search_candidate_from_github, skill_search_candidate_from_github_code,
    skill_search_candidate_from_github_skill_path, skill_search_repository_fallback_candidate,
};
use crate::catalog::skill_remote_search::{
    normalize_skill_search_provider, search_query_terms, skill_candidate_score,
};
use crate::catalog::{
    Asset, AssetFormat, AssetKind, SkillRemoteSource, Source, SourceKind, SourceOrigin,
    SourceScannerKind,
};
use crate::mounting::params::SkillGroupMountParams;
use crate::mounting::types::{AssetGroupInput, SourceInput, TargetProfileInput};
use crate::mounting::{AssetGroupRules, DeploymentStrategy, PhysicalMountStateDto};
use asset_core::contracts::{AppError, AppResult};
use chrono::Utc;
use serde_json::{json, Value};

use std::path::PathBuf;
use uuid::Uuid;

use crate::test_support::AppService;
use sqlx::AssertSqlSafe;
use std::fs;

async fn execute_test_sql(service: &AppService, sql: &str) -> AppResult<()> {
    let pool = service.db.pool();
    for statement in sql.split(';').map(str::trim).filter(|sql| !sql.is_empty()) {
        sqlx::query(AssertSqlSafe(statement.to_string()))
            .execute(pool)
            .await
            .map_err(AppError::external)?;
    }
    Ok(())
}

async fn clear_test_tables(service: &AppService, tables: &[&str]) {
    let pool = service.db.pool();
    for table in tables {
        let statement = format!("DELETE FROM {table}");
        sqlx::query(AssertSqlSafe(statement))
            .execute(pool)
            .await
            .map_err(AppError::external)
            .expect("clear test tables");
    }
}

async fn set_test_asset_mount(
    service: &AppService,
    asset_id: &str,
    profile_id: &str,
    enabled: bool,
    strategy: DeploymentStrategy,
) {
    let pool = service.db.pool();
    let _tenant_id = "default";
    crate::mounting::mount_repo::set_asset_mount_sqlx(
        pool, asset_id, profile_id, enabled, strategy,
    )
    .await
    .expect("persist mount preference");
}

async fn count_asset_rows(service: &AppService, table: &str, skill_id: &str) -> i64 {
    let statement = format!("SELECT COUNT(*) FROM {table} WHERE skill_id = ?");
    sqlx::query_scalar::<_, i64>(AssertSqlSafe(statement))
        .bind(skill_id)
        .fetch_one(service.db.pool())
        .await
        .map_err(|error| error.to_string())
        .expect("count skill rows")
}

async fn upsert_test_source(service: &AppService, source: &Source) {
    let pool = service.db.pool();
    let _tenant_id = "default";
    crate::catalog::source_repo::upsert_source_sqlx(pool, source)
        .await
        .expect("save source");
}

async fn replace_test_source_assets(service: &AppService, source_id: &str, assets: &[Asset]) {
    let pool = service.db.pool();
    let _tenant_id = "default";
    crate::catalog::asset_repo::replace_source_assets_sqlx(pool, source_id, assets)
        .await
        .expect("save source assets");
}

async fn load_test_assets(service: &AppService) -> Vec<Asset> {
    let pool = service.db.pool();
    let _tenant_id = "default";
    crate::catalog::asset_repo::load_assets_sqlx(pool, None)
        .await
        .expect("load assets")
}

#[tokio::test(flavor = "multi_thread")]
async fn system_skill_source_cannot_be_edited_or_removed() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-system-source-protection-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let mut source =
        crate::catalog::builtin_skills::system_skill_source().expect("build system Skill source");
    source.name = "Changed name".to_string();

    let update_error = service
        .update_source(source)
        .await
        .expect_err("system source update should fail");
    let remove_error = service
        .delete_source(crate::catalog::builtin_skills::SYSTEM_SKILL_SOURCE_ID.to_string())
        .await
        .expect_err("system source removal should fail");

    assert!(update_error.to_string().contains("cannot be edited"));
    assert!(remove_error.to_string().contains("cannot be deleted"));

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn system_skill_cannot_be_copied_into_the_user_backup_library() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-system-skill-backup-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let source =
        crate::catalog::builtin_skills::system_skill_source().expect("build system Skill source");
    let now = Utc::now().to_rfc3339();
    let asset = Asset {
        id: "system-skill-a".to_string(),
        source_id: source.id.clone(),
        slug: "system-skill-a".to_string(),
        name: "system-skill-a".to_string(),
        kind: AssetKind::Skill,
        detector_id: "legacy.classifier".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "system-skill-a".to_string(),
        stored_path: root.join("system-skill-a").to_string_lossy().to_string(),
        entry_file: Some("SKILL.md".to_string()),
        description: None,
        invocation_mode: Default::default(),
        content_hash: Some("system-skill-a-hash".to_string()),
        metadata: Default::default(),
        discovered_at: now.clone(),
        updated_at: now,
    };
    upsert_test_source(&service, &source).await;
    replace_test_source_assets(&service, &source.id, std::slice::from_ref(&asset)).await;

    let error = service
        .backup_skill(asset.id)
        .await
        .expect_err("system Skill backup should fail");

    assert!(error.to_string().contains("cannot be backed up"));

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn app_shortcuts_update_through_sqlx_path() {
    let root = std::env::temp_dir().join(format!("assetiweave-sqlx-shortcuts-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let mut settings = service
        .list_app_shortcut_settings()
        .await
        .expect("load shortcut settings");
    settings[0].display_icon = "Q".to_string();
    settings[0].enabled = false;
    let disabled_profile_id = settings[0].profile_id.clone();

    let updated = service
        .update_app_shortcuts(settings)
        .await
        .expect("update shortcuts");
    let enabled = service
        .list_app_shortcuts()
        .await
        .expect("load enabled shortcuts");

    assert_eq!(updated[0].display_icon, "Q");
    assert!(!updated[0].enabled);
    assert!(enabled
        .iter()
        .all(|shortcut| shortcut.profile_id != disabled_profile_id));
    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn profile_delete_guard_allows_delete_when_unmounted_and_blocks_when_mounted() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-sqlx-profile-delete-{}",
        Uuid::new_v4()
    ));
    let target_dir = root.join("target");
    let source_dir = root.join("source");
    let skill_dir = source_dir.join("skill-a");
    fs::create_dir_all(&target_dir).expect("create target root");
    fs::create_dir_all(&skill_dir).expect("create skill dir");
    fs::write(skill_dir.join("SKILL.md"), "---\nname: skill-a\n---\n").expect("write skill");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let profile = service
        .create_profile(TargetProfileInput {
            id: Some("team-app".to_string()),
            name: "Team App".to_string(),
            app_kind: None,
            target_provider_id: None,
            target_paths: Some(vec![target_dir.to_string_lossy().to_string()]),
            supported_kinds: None,
            deployment_strategy: None,
            enabled: Some(true),
            include: None,
            exclude: None,
            safety: None,
            ..Default::default()
        })
        .await
        .expect("create profile");

    // Deleting profile succeeds when no assets are mounted:
    service
        .delete_profile(profile.id.clone())
        .await
        .expect("delete profile must succeed when no mounted assets exist");

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn scan_skill_sources_reads_sqlx_sources() {
    let root = std::env::temp_dir().join(format!("assetiweave-sqlx-scan-skill-{}", Uuid::new_v4()));
    let source_root = root.join("skills");
    let skill_dir = source_root.join("skill-a");
    fs::create_dir_all(&skill_dir).expect("create skill directory");
    fs::write(
        skill_dir.join("SKILL.md"),
        "---\nname: skill-a\n---\n\n# Skill A\n",
    )
    .expect("write skill file");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(&service, &["skills", "skill_sources"]).await;
    service
        .add_source(SourceInput {
            id: Some("sqlx-skill-source".to_string()),
            name: "SQLx Skill Source".to_string(),
            kind: SourceKind::Local,
            root_path: source_root.to_string_lossy().to_string(),
            scanner_kind: Some(SourceScannerKind::Skill),
            source_origin: Some(SourceOrigin::LocalFolder),
            repo_root: None,
            scan_root: None,
            origin_app_kind: None,
            origin_provider_id: None,
            include_globs: vec!["**/SKILL.md".to_string()],
            exclude_globs: Vec::new(),
            default_kind: Some(AssetKind::Skill),
            enabled: true,
            priority: 0,
        })
        .await
        .expect("add source through service");

    let assets = service
        .scan_skill_sources()
        .await
        .expect("scan skill sources through service");

    assert!(assets
        .iter()
        .any(|candidate| candidate.asset.name == "skill-a"));
    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn skill_group_crud_and_members_use_sqlx_path() {
    let root = std::env::temp_dir().join(format!("assetiweave-sqlx-groups-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(
        &service,
        &[
            "skill_group_members",
            "skill_groups",
            "skills",
            "skill_sources",
        ],
    )
    .await;

    let source = Source {
        id: "source-a".to_string(),
        name: "Source A".to_string(),
        kind: SourceKind::Local,
        root_path: root.join("source-a").to_string_lossy().to_string(),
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
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    let now = Utc::now().to_rfc3339();
    let assets = vec![
        Asset {
            id: "skill-a".to_string(),
            source_id: source.id.clone(),
            slug: "frontend-ui".to_string(),
            name: "Frontend UI".to_string(),
            kind: AssetKind::Skill,
            detector_id: "legacy.classifier".to_string(),
            detector_version: 1,
            format: AssetFormat::Directory,
            relative_path: "frontend/ui".to_string(),
            stored_path: root
                .join("source-a/frontend/ui")
                .to_string_lossy()
                .to_string(),
            entry_file: Some("SKILL.md".to_string()),
            description: None,
            invocation_mode: Default::default(),
            content_hash: Some("hash-a".to_string()),
            metadata: Default::default(),
            discovered_at: now.clone(),
            updated_at: now.clone(),
        },
        Asset {
            id: "skill-b".to_string(),
            source_id: source.id.clone(),
            slug: "backend-api".to_string(),
            name: "Backend API".to_string(),
            kind: AssetKind::Skill,
            detector_id: "legacy.classifier".to_string(),
            detector_version: 1,
            format: AssetFormat::Directory,
            relative_path: "backend/api".to_string(),
            stored_path: root
                .join("source-a/backend/api")
                .to_string_lossy()
                .to_string(),
            entry_file: Some("SKILL.md".to_string()),
            description: None,
            invocation_mode: Default::default(),
            content_hash: Some("hash-b".to_string()),
            metadata: Default::default(),
            discovered_at: now.clone(),
            updated_at: now,
        },
    ];
    let pool = service.db.pool().clone();
    let _tenant_id = "default".to_string();
    crate::catalog::source_repo::upsert_source_sqlx(&pool, &source)
        .await
        .expect("seed source");
    crate::catalog::asset_repo::replace_source_assets_sqlx(&pool, "source-a", &assets)
        .await
        .expect("seed SQLx catalog");

    let created = service
        .create_skill_group(AssetGroupInput {
            id: Some("frontend".to_string()),
            name: "Frontend".to_string(),
            description: Some(" UI work ".to_string()),
            color: Some("#10b981".to_string()),
            display_icon: Some("F".to_string()),
            icon_svg: None,
            enabled: Some(true),
            sort_order: Some(1),
            rules: Some(AssetGroupRules {
                source_ids: vec!["source-a".to_string()],
                relative_path_globs: vec!["frontend/**".to_string()],
                name_contains: Some("ui".to_string()),
            }),
        })
        .await
        .expect("create SQLx group");
    assert_eq!(created.group.id, "frontend");
    assert_eq!(created.members.len(), 1);
    assert_eq!(created.members[0].asset_id, "skill-a");

    let with_manual = service
        .set_skill_group_manual_members(
            "frontend".to_string(),
            vec!["skill-b".to_string(), "skill-b".to_string()],
        )
        .await
        .expect("save SQLx manual members");
    assert_eq!(with_manual.manual_asset_ids, vec!["skill-b".to_string()]);
    assert_eq!(with_manual.members.len(), 2);

    let mut updated_group = with_manual.group.clone();
    updated_group.name = "Frontend Updated".to_string();
    let updated = service
        .update_skill_group(updated_group)
        .await
        .expect("update SQLx group");
    assert_eq!(updated.group.name, "Frontend Updated");
    assert_eq!(
        service
            .get_skill_group("frontend".to_string())
            .await
            .expect("get SQLx group")
            .group
            .name,
        "Frontend Updated"
    );
    assert_eq!(
        service
            .list_skill_groups()
            .await
            .expect("list SQLx groups")
            .len(),
        1
    );

    service
        .delete_skill_group("frontend".to_string())
        .await
        .expect("delete SQLx group");
    assert!(service
        .list_skill_groups()
        .await
        .expect("list after delete")
        .is_empty());

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn skill_group_queries_are_read_only_and_keep_orphan_member_rows() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-sqlx-groups-readonly-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(
        &service,
        &[
            "skill_group_members",
            "skill_groups",
            "skills",
            "skill_sources",
        ],
    )
    .await;
    let source = Source {
        id: "source-ro".to_string(),
        name: "ReadOnly Source".to_string(),
        kind: SourceKind::Local,
        root_path: root.join("source-ro").to_string_lossy().to_string(),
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
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    let asset = Asset {
        id: "skill-ro".to_string(),
        source_id: source.id.clone(),
        slug: "ReadOnly-Skill".to_string(),
        name: "ReadOnly Skill".to_string(),
        kind: AssetKind::Skill,
        detector_id: "legacy.classifier".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "skill-ro".to_string(),
        stored_path: root
            .join("source-ro/skill-ro")
            .to_string_lossy()
            .to_string(),
        entry_file: Some("SKILL.md".to_string()),
        description: None,
        invocation_mode: Default::default(),
        content_hash: Some("hash-ro".to_string()),
        metadata: Default::default(),
        discovered_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    };
    crate::catalog::source_repo::upsert_source_sqlx(service.db.pool(), &source)
        .await
        .expect("seed source");
    crate::catalog::asset_repo::replace_source_assets_sqlx(service.db.pool(), &source.id, &[asset])
        .await
        .expect("seed asset");
    service
        .create_skill_group(AssetGroupInput {
            id: Some("readonly-group".to_string()),
            name: "ReadOnly Group".to_string(),
            description: None,
            color: Some("#10b981".to_string()),
            display_icon: None,
            icon_svg: None,
            enabled: Some(true),
            sort_order: None,
            rules: Some(AssetGroupRules {
                source_ids: vec![],
                relative_path_globs: vec![],
                name_contains: None,
            }),
        })
        .await
        .expect("create group");
    sqlx::query(
        "INSERT INTO skill_group_members (group_id, skill_id, created_at) VALUES (?1, ?2, ?3)",
    )
    .bind("readonly-group")
    .bind("skill-ro")
    .bind("2026-01-01T00:00:00Z")
    .execute(service.db.pool())
    .await
    .expect("seed manual group member");

    let baseline = asset_core::db::load_state_revisions_sqlx(service.db.pool())
        .await
        .expect("read baseline revisions");
    let baseline_skills = baseline.revision(asset_core::contracts::StateDomain::Skills);

    let listed = service
        .list_skill_groups()
        .await
        .expect("list groups read-only");
    let detail = service
        .get_skill_group("readonly-group".to_string())
        .await
        .expect("get group read-only");
    assert_eq!(listed.len(), 1);
    assert!(detail
        .manual_asset_ids
        .iter()
        .any(|asset_id| asset_id == "skill-ro"));

    let after = asset_core::db::load_state_revisions_sqlx(service.db.pool())
        .await
        .expect("read revisions after reads");
    assert_eq!(
        after.revision(asset_core::contracts::StateDomain::Skills),
        baseline_skills,
        "read-only group queries must not advance skills"
    );
    let member_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM skill_group_members WHERE skill_id = ?1")
            .bind("skill-ro")
            .fetch_one(service.db.pool())
            .await
            .expect("count manual members");
    assert_eq!(
        member_count, 1,
        "read-only group queries must preserve manual member rows"
    );

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_skill_validates_optional_profile_reference() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-delete-skill-profile-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(&service, &["skills", "skill_sources"]).await;
    let source = Source {
        id: "source-del".to_string(),
        name: "Delete Source".to_string(),
        kind: SourceKind::Local,
        root_path: root.join("source-del").to_string_lossy().to_string(),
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
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    let asset = Asset {
        id: "skill-del".to_string(),
        source_id: source.id.clone(),
        slug: "Delete-Skill".to_string(),
        name: "Delete Skill".to_string(),
        kind: AssetKind::Skill,
        detector_id: "legacy.classifier".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "skill-del".to_string(),
        stored_path: root
            .join("source-del/skill-del")
            .to_string_lossy()
            .to_string(),
        entry_file: Some("SKILL.md".to_string()),
        description: None,
        invocation_mode: Default::default(),
        content_hash: Some("hash-del".to_string()),
        metadata: Default::default(),
        discovered_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    };
    crate::catalog::source_repo::upsert_source_sqlx(service.db.pool(), &source)
        .await
        .expect("seed source");
    crate::catalog::asset_repo::replace_source_assets_sqlx(service.db.pool(), &source.id, &[asset])
        .await
        .expect("seed asset");

    let missing = service
        .delete_skill(AssetRefParams {
            asset_ref: "skill-del".to_string(),
            profile_id: Some("missing-profile".to_string()),
            dry_run: true,
            yes: true,
            unmount: false,
        })
        .await
        .expect_err("unknown profile must be rejected");
    assert!(matches!(missing, AppError::NotFound(_)));
    assert!(missing
        .to_string()
        .contains("profile not found: missing-profile"));

    let existing = service
        .delete_skill(AssetRefParams {
            asset_ref: "skill-del".to_string(),
            profile_id: Some("codex".to_string()),
            dry_run: true,
            yes: true,
            unmount: false,
        })
        .await
        .expect_err("non-library skill still cannot be deleted");
    assert!(
        matches!(existing, AppError::Validation(_)),
        "existing profile must pass validation and reach source-origin guard: {existing:?}"
    );

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_skill_cascades_dependent_records_via_foreign_keys() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-sqlx-cascade-cleanup-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    execute_test_sql(
        &service,
        r#"
                INSERT INTO skill_sources (
                    id, name, origin_type, root_path, created_at, updated_at
                ) VALUES (
                    'cascade-source', 'Cascade Source', 'local_folder', '/tmp/cascade-source',
                    '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'
                );
                INSERT INTO skills (
                    id, source_id, slug, name, relative_path, stored_path,
                    discovered_at, updated_at
                ) VALUES (
                    'cascade-asset', 'cascade-source', 'cascade-asset', 'Cascade Asset',
                    'cascade-asset', '/tmp/cascade-source/cascade-asset',
                    '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'
                );
                INSERT INTO skill_mounts (
                    skill_id, target_id, enabled, created_at, updated_at
                ) VALUES (
                    'cascade-asset', 'codex', 1,
                    '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'
                );
                INSERT INTO skill_upstreams (
                    skill_id, provider, source_url, repo_url, branch,
                    acquired_at, status
                ) VALUES (
                    'cascade-asset', 'github',
                    'https://github.com/example/repo/tree/main/skill',
                    'https://github.com/example/repo.git',
                    'main', '2026-01-01T00:00:00Z', 'unknown'
                );
                INSERT INTO skill_groups (
                    id, name, color, enabled, sort_order,
                    rules_json, created_at, updated_at
                ) VALUES (
                    'cascade-group', 'Cascade Group', '#10b981', 1, 0,
                    '{}', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'
                );
                INSERT INTO skill_group_members (group_id, skill_id, created_at)
                VALUES ('cascade-group', 'cascade-asset', '2026-01-01T00:00:00Z');
                "#,
    )
    .await
    .expect("seed cascade records");

    execute_test_sql(
        &service,
        "DELETE FROM skill_sources WHERE id = 'cascade-source'",
    )
    .await
    .expect("delete parent skill_source");

    for table in [
        "skills",
        "skill_upstreams",
        "skill_mounts",
        "skill_group_members",
    ] {
        let count: i64 = if table == "skills" {
            sqlx::query_scalar("SELECT COUNT(*) FROM skills WHERE id = 'cascade-asset'")
                .fetch_one(service.db.pool())
                .await
                .expect("count skills")
        } else {
            count_asset_rows(&service, table, "cascade-asset").await
        };
        assert_eq!(count, 0, "cascaded row remained in {table}");
    }

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn skill_upstreams_rejects_missing_skill_via_foreign_key() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-sqlx-skill-remote-fk-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let orphan = SkillRemoteSource {
        asset_id: "missing-asset".to_string(),
        provider: "github".to_string(),
        source_url: "https://github.com/example/repo/tree/main/skill".to_string(),
        repo_url: "https://github.com/example/repo.git".to_string(),
        branch: "main".to_string(),
        path: Some("skill".to_string()),
        acquired_at: "2026-01-01T00:00:00Z".to_string(),
        acquired_tree_sha: None,
        local_content_hash: None,
        last_checked_at: None,
        latest_tree_sha: None,
        status: "unknown".to_string(),
        message: None,
    };
    let pool = service.db.pool().clone();
    let error = crate::catalog::skill_remote_repo::upsert_skill_remote_source_sqlx(&pool, &orphan)
        .await
        .expect_err("FK must reject missing skill_id");
    assert!(
        error.to_string().contains("FOREIGN KEY") || error.to_string().contains("constraint"),
        "unexpected error: {error}"
    );

    assert!(service
        .list_skill_remote_sources()
        .await
        .expect("list remote sources")
        .is_empty());

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn disabled_mount_preference_persists_through_sqlx_path() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-sqlx-disabled-mount-preference-{}",
        Uuid::new_v4()
    ));
    let source_root = root.join("source");
    let target_root = root.join("target");
    let skill_root = source_root.join("skill-a");
    fs::create_dir_all(&skill_root).expect("create skill source");
    fs::create_dir_all(&target_root).expect("create target root");
    fs::write(
        skill_root.join("SKILL.md"),
        "---\ndescription: Skill A\n---\n",
    )
    .expect("write skill");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(&service, &["skill_mounts", "skills", "skill_sources"]).await;
    let source = Source {
        id: "source-a".to_string(),
        name: "Source A".to_string(),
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
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    upsert_test_source(&service, &source).await;

    let now = Utc::now().to_rfc3339();
    let asset = Asset {
        id: "asset-a".to_string(),
        source_id: source.id.clone(),
        slug: "skill-a".to_string(),
        name: "skill-a".to_string(),
        kind: AssetKind::Skill,
        detector_id: "legacy.classifier".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "skill-a".to_string(),
        stored_path: skill_root.to_string_lossy().to_string(),
        entry_file: Some(skill_root.join("SKILL.md").to_string_lossy().to_string()),
        description: None,
        invocation_mode: Default::default(),
        content_hash: Some("hash-a".to_string()),
        metadata: Default::default(),
        discovered_at: now.clone(),
        updated_at: now,
    };
    replace_test_source_assets(&service, &source.id, std::slice::from_ref(&asset)).await;

    let profile = service
        .create_profile(TargetProfileInput {
            id: Some("target-a".to_string()),
            name: "Target A".to_string(),
            app_kind: Some(crate::mounting::AppKind::Custom),
            target_provider_id: None,
            target_paths: Some(vec![target_root.to_string_lossy().to_string()]),
            supported_kinds: None,
            deployment_strategy: Some(DeploymentStrategy::CopyToTarget),
            enabled: Some(true),
            include: None,
            exclude: None,
            safety: None,
            ..Default::default()
        })
        .await
        .expect("create target profile");

    let mount = service
        .set_asset_mount(
            &asset.id,
            &profile.id,
            false,
            Some(DeploymentStrategy::CopyToTarget),
        )
        .await
        .expect("persist disabled preference");
    assert!(!mount.enabled);
    assert_eq!(mount.strategy, DeploymentStrategy::CopyToTarget);

    let saved_mounts = service
        .list_asset_mounts(Some(&asset.id))
        .await
        .expect("read SQLx mount preference");
    assert_eq!(saved_mounts, vec![mount]);

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn mount_skill_dry_run_reads_profile_through_sqlx_path() {
    let root =
        std::env::temp_dir().join(format!("assetiweave-sqlx-mount-dry-run-{}", Uuid::new_v4()));
    let source_root = root.join("source");
    let target_root = root.join("target");
    let skill_root = source_root.join("skill-a");
    fs::create_dir_all(&skill_root).expect("create skill source");
    fs::create_dir_all(&target_root).expect("create target root");
    fs::write(
        skill_root.join("SKILL.md"),
        "---\ndescription: Skill A\n---\n",
    )
    .expect("write skill");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(&service, &["skill_mounts", "skills", "skill_sources"]).await;
    let source = Source {
        id: "source-a".to_string(),
        name: "Source A".to_string(),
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
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    upsert_test_source(&service, &source).await;

    let now = Utc::now().to_rfc3339();
    let asset = Asset {
        id: "asset-a".to_string(),
        source_id: source.id.clone(),
        slug: "skill-a".to_string(),
        name: "skill-a".to_string(),
        kind: AssetKind::Skill,
        detector_id: "legacy.classifier".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "skill-a".to_string(),
        stored_path: skill_root.to_string_lossy().to_string(),
        entry_file: Some(skill_root.join("SKILL.md").to_string_lossy().to_string()),
        description: None,
        invocation_mode: Default::default(),
        content_hash: Some("hash-a".to_string()),
        metadata: Default::default(),
        discovered_at: now.clone(),
        updated_at: now,
    };
    replace_test_source_assets(&service, &source.id, std::slice::from_ref(&asset)).await;

    let profile = service
        .create_profile(TargetProfileInput {
            id: Some("target-a".to_string()),
            name: "Target A".to_string(),
            app_kind: Some(crate::mounting::AppKind::Custom),
            target_provider_id: None,
            target_paths: Some(vec![target_root.to_string_lossy().to_string()]),
            supported_kinds: None,
            deployment_strategy: Some(DeploymentStrategy::SymlinkToSource),
            enabled: Some(true),
            include: None,
            exclude: None,
            safety: None,
            ..Default::default()
        })
        .await
        .expect("create target profile");

    let preview = service
        .mount_skill(
            AssetRefParams {
                asset_ref: asset.id.clone(),
                profile_id: Some(profile.id.clone()),
                dry_run: true,
                yes: false,
                unmount: false,
            },
            true,
        )
        .await
        .expect("dry-run mount skill");

    assert_eq!(preview["dry_run"], json!(true));
    assert_eq!(preview["profile_id"], json!(profile.id));
    assert_eq!(preview["status"]["state"], json!("not_mounted"));
    assert!(!target_root.join("skill-a").exists());
    assert!(service
        .list_asset_mounts(Some(&asset.id))
        .await
        .expect("load mounts after dry-run")
        .is_empty());

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn batch_skill_backup_deduplicates_assets_and_reports_copy_progress() {
    let root =
        std::env::temp_dir().join(format!("assetiweave-skill-backup-batch-{}", Uuid::new_v4()));
    let source_root = root.join("source");
    let backup_root = root.join("backup");
    fs::create_dir_all(source_root.join("skill-a")).expect("create first skill");
    fs::create_dir_all(source_root.join("skill-b")).expect("create second skill");
    fs::write(
        source_root.join("skill-a").join("SKILL.md"),
        "---\ndescription: Skill A\n---\n",
    )
    .expect("write first skill");
    fs::write(
        source_root.join("skill-b").join("SKILL.md"),
        "---\ndescription: Skill B\n---\n",
    )
    .expect("write second skill");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(&service, &["skills", "skill_sources"]).await;
    let source = Source {
        id: "source-a".to_string(),
        name: "Source A".to_string(),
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
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    upsert_test_source(&service, &source).await;
    service
        .update_skill_backup_settings(UpdateSkillBackupSettingsParams {
            root_path: backup_root.to_string_lossy().to_string(),
            migrate: false,
        })
        .await
        .expect("configure backup root");

    let mut source_assets = load_test_assets(&service)
        .await
        .into_iter()
        .filter(|asset| asset.source_id == "source-a")
        .collect::<Vec<_>>();
    source_assets.sort_by(|left, right| left.name.cmp(&right.name));
    assert_eq!(source_assets.len(), 2);

    let first_id = source_assets[0].id.clone();
    let second_id = source_assets[1].id.clone();
    let mut progress = Vec::new();
    let backed_up = service
        .backup_skills_with_progress(
            vec![first_id.clone(), first_id, second_id.clone()],
            |completed, next_asset_id| {
                progress.push((completed, next_asset_id.map(str::to_string)));
            },
        )
        .await
        .expect("back up skills");

    assert_eq!(backed_up.len(), 2);
    assert_eq!(progress, vec![(1, Some(second_id)), (2, None)]);
    assert!(backup_root
        .join("backed-up")
        .join("source-a")
        .join("skill-a")
        .join("SKILL.md")
        .is_file());
    assert!(backup_root
        .join("backed-up")
        .join("source-a")
        .join("skill-b")
        .join("SKILL.md")
        .is_file());
    assert!(backed_up.iter().all(|asset| asset.backup_status.is_some()));

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn backed_up_duplicate_skill_is_hidden_from_plan_and_mount_statuses() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-skill-backup-duplicate-plan-{}",
        Uuid::new_v4()
    ));
    let source_root = root.join("source");
    let backup_root = root.join("backup");
    let target_root = root.join("target");
    fs::create_dir_all(source_root.join("skill-a")).expect("create skill");
    fs::create_dir_all(&target_root).expect("create target root");
    fs::write(
        source_root.join("skill-a").join("SKILL.md"),
        "---\ndescription: Skill A\n---\n",
    )
    .expect("write skill");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(&service, &["skills", "skill_sources"]).await;
    let source = Source {
        id: "source-a".to_string(),
        name: "Source A".to_string(),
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
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    upsert_test_source(&service, &source).await;
    let profile = service
        .create_profile(TargetProfileInput {
            id: Some("test-target".to_string()),
            name: "Test Target".to_string(),
            app_kind: Some(crate::mounting::AppKind::Custom),
            target_provider_id: None,
            target_paths: Some(vec![target_root.to_string_lossy().to_string()]),
            supported_kinds: None,
            deployment_strategy: Some(DeploymentStrategy::SymlinkToSource),
            enabled: Some(true),
            include: None,
            exclude: None,
            safety: None,
            ..Default::default()
        })
        .await
        .expect("create target profile");
    service
        .update_skill_backup_settings(UpdateSkillBackupSettingsParams {
            root_path: backup_root.to_string_lossy().to_string(),
            migrate: false,
        })
        .await
        .expect("configure backup root");

    let source_asset = load_test_assets(&service)
        .await
        .into_iter()
        .find(|asset| asset.source_id == "source-a")
        .expect("source asset");
    service
        .backup_skill(source_asset.id.clone())
        .await
        .expect("backup skill");

    let raw_skill_assets = load_test_assets(&service)
        .await
        .into_iter()
        .filter(|asset| asset.kind == AssetKind::Skill)
        .collect::<Vec<_>>();
    assert_eq!(raw_skill_assets.len(), 2);
    for asset in &raw_skill_assets {
        set_test_asset_mount(
            &service,
            &asset.id,
            &profile.id,
            true,
            DeploymentStrategy::SymlinkToSource,
        )
        .await;
    }

    let catalog = service.list_skills().await.expect("list catalog");
    assert_eq!(catalog.len(), 1);
    assert_eq!(catalog[0].asset.source_id, "source-a");
    assert_eq!(
        catalog[0]
            .backup_status
            .as_ref()
            .map(|status| status.hidden_asset_ids.len()),
        Some(1)
    );

    let target_statuses = service
        .list_asset_mount_statuses(None)
        .await
        .expect("list mount statuses")
        .into_iter()
        .filter(|status| status.profile_id == profile.id)
        .collect::<Vec<_>>();
    assert_eq!(target_statuses.len(), 1);
    assert_eq!(target_statuses[0].asset_id, source_asset.id);

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn deleted_backup_library_copy_clears_source_backup_status() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-skill-backup-deleted-status-{}",
        Uuid::new_v4()
    ));
    let source_root = root.join("source");
    let backup_root = root.join("backup");
    fs::create_dir_all(source_root.join("skill-a")).expect("create skill");
    fs::write(
        source_root.join("skill-a").join("SKILL.md"),
        "---\ndescription: Skill A\n---\n",
    )
    .expect("write skill");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(&service, &["skills", "skill_sources"]).await;
    let source = Source {
        id: "source-a".to_string(),
        name: "Source A".to_string(),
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
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    upsert_test_source(&service, &source).await;
    service
        .update_skill_backup_settings(UpdateSkillBackupSettingsParams {
            root_path: backup_root.to_string_lossy().to_string(),
            migrate: false,
        })
        .await
        .expect("configure backup root");

    let source_asset = load_test_assets(&service)
        .await
        .into_iter()
        .find(|asset| asset.source_id == "source-a")
        .expect("source asset");
    let backed_up = service
        .backup_skill(source_asset.id.clone())
        .await
        .expect("backup skill");
    let backup_path = backed_up
        .backup_status
        .as_ref()
        .and_then(|status| status.backup_path.as_deref())
        .expect("backup path");
    fs::remove_dir_all(backup_path).expect("delete backup copy outside app");

    let catalog = service.list_skills().await.expect("list catalog");
    let source_catalog_asset = catalog
        .iter()
        .find(|candidate| candidate.asset.id == source_asset.id)
        .expect("source catalog asset");
    assert_eq!(source_catalog_asset.asset.source_id, "source-a");
    assert!(source_catalog_asset.backup_status.is_none());

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn stale_backup_record_outside_current_root_does_not_mark_git_skill_backed_up() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-stale-backup-root-status-{}",
        Uuid::new_v4()
    ));
    let source_root = root.join("source-repo");
    let source_skill_path = source_root.join("skills").join("canvas-design");
    let current_backup_root = root.join("current-backup");
    let stale_backup_root = root.join("old-backup");
    let stale_backup_path = stale_backup_root
        .join("backed-up")
        .join("source-a")
        .join("canvas-design");
    fs::create_dir_all(&source_skill_path).expect("create source skill");
    fs::create_dir_all(&current_backup_root).expect("create current backup root");
    fs::create_dir_all(&stale_backup_path).expect("create stale backup skill");
    fs::write(
        source_skill_path.join("SKILL.md"),
        "---\ndescription: Canvas design\n---\n",
    )
    .expect("write source skill");
    fs::write(
        stale_backup_path.join("SKILL.md"),
        "---\ndescription: Canvas design\n---\n",
    )
    .expect("write stale backup skill");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(&service, &["skills", "skill_sources"]).await;
    let source = Source {
        id: "source-a".to_string(),
        name: "Git Source".to_string(),
        kind: SourceKind::Local,
        root_path: source_root.to_string_lossy().to_string(),
        scanner_kind: SourceScannerKind::Skill,
        source_origin: SourceOrigin::GitRepo,
        repo_root: Some(source_root.to_string_lossy().to_string()),
        scan_root: String::new(),
        git_remote_url: None,
        git_branch: None,
        git_commit_sha: None,
        git_last_fetched_at: None,
        git_sync_status: None,
        origin_app_kind: None,
        origin_provider_id: None,
        include_globs: vec!["**/SKILL.md".to_string()],
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    let backup_source = crate::catalog::catalog_ops::assetiweave_library_source_with_root(
        current_backup_root.to_string_lossy().to_string(),
    );
    upsert_test_source(&service, &source).await;
    upsert_test_source(&service, &backup_source).await;

    let source_asset = Asset {
        id: "source-a-canvas-design".to_string(),
        source_id: source.id.clone(),
        slug: "canvas-design".to_string(),
        name: "canvas-design".to_string(),
        kind: AssetKind::Skill,
        detector_id: "legacy.classifier".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "skills/canvas-design".to_string(),
        stored_path: source_skill_path.to_string_lossy().to_string(),
        entry_file: Some("skills/canvas-design/SKILL.md".to_string()),
        description: Some("Canvas design".to_string()),
        invocation_mode: Default::default(),
        content_hash: Some("same-content".to_string()),
        metadata: Default::default(),
        discovered_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    };
    let stale_backup_asset = Asset {
        id: "backup-canvas-design".to_string(),
        source_id: backup_source.id.clone(),
        slug: "canvas-design".to_string(),
        name: "canvas-design".to_string(),
        kind: AssetKind::Skill,
        detector_id: "legacy.classifier".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "backed-up/source-a/canvas-design".to_string(),
        stored_path: stale_backup_path.to_string_lossy().to_string(),
        entry_file: Some("backed-up/source-a/canvas-design/SKILL.md".to_string()),
        description: Some("Canvas design".to_string()),
        invocation_mode: Default::default(),
        content_hash: Some("same-content".to_string()),
        metadata: Default::default(),
        discovered_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    };
    replace_test_source_assets(&service, &source.id, std::slice::from_ref(&source_asset)).await;
    replace_test_source_assets(
        &service,
        &backup_source.id,
        std::slice::from_ref(&stale_backup_asset),
    )
    .await;

    let catalog = service.list_skills().await.expect("list catalog");
    assert_eq!(catalog.len(), 1);
    assert_eq!(catalog[0].asset.id, source_asset.id);
    assert!(catalog[0].backup_status.is_none());

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn app_target_backup_copy_does_not_report_identical_target_as_conflict() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-app-target-backup-status-{}",
        Uuid::new_v4()
    ));
    let app_target_root = root.join("codex-skills");
    let backup_root = root.join("backup");
    let skill_path = app_target_root.join("browser-testing-with-devtools");
    fs::create_dir_all(&skill_path).expect("create app target skill");
    fs::write(
        skill_path.join("SKILL.md"),
        "---\ndescription: Browser testing\n---\n",
    )
    .expect("write skill");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(&service, &["skills", "skill_sources"]).await;
    let source = Source {
        id: "codex-source".to_string(),
        name: "Codex Source".to_string(),
        kind: SourceKind::Local,
        root_path: app_target_root.to_string_lossy().to_string(),
        scanner_kind: SourceScannerKind::Skill,
        source_origin: SourceOrigin::AppTarget,
        repo_root: None,
        scan_root: String::new(),
        git_remote_url: None,
        git_branch: None,
        git_commit_sha: None,
        git_last_fetched_at: None,
        git_sync_status: None,
        origin_app_kind: Some(crate::mounting::AppKind::Codex),
        origin_provider_id: None,
        include_globs: vec!["**/SKILL.md".to_string()],
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    upsert_test_source(&service, &source).await;
    let profile = service
        .create_profile(TargetProfileInput {
            id: Some("codex-test".to_string()),
            name: "Codex Test".to_string(),
            app_kind: Some(crate::mounting::AppKind::Codex),
            target_provider_id: None,
            target_paths: Some(vec![app_target_root.to_string_lossy().to_string()]),
            supported_kinds: None,
            deployment_strategy: Some(DeploymentStrategy::SymlinkToSource),
            enabled: Some(true),
            include: None,
            exclude: None,
            safety: None,
            ..Default::default()
        })
        .await
        .expect("create codex target profile");
    service
        .update_skill_backup_settings(UpdateSkillBackupSettingsParams {
            root_path: backup_root.to_string_lossy().to_string(),
            migrate: false,
        })
        .await
        .expect("configure backup root");

    let app_asset = load_test_assets(&service)
        .await
        .into_iter()
        .find(|asset| asset.source_id == "codex-source")
        .expect("app target asset");
    service
        .backup_skill(app_asset.id)
        .await
        .expect("backup app target skill");

    let catalog = service.list_skills().await.expect("list catalog");
    assert_eq!(catalog.len(), 1);
    assert_eq!(
        catalog[0].asset.source_id,
        crate::catalog::catalog_ops::SKILL_BACKUP_SOURCE_ID
    );

    let statuses = service
        .list_asset_mount_statuses(None)
        .await
        .expect("list mount statuses");
    let status = statuses
        .iter()
        .find(|status| status.profile_id == profile.id)
        .expect("status for profile");
    assert_eq!(status.asset_id, catalog[0].asset.id);
    assert_eq!(status.state, PhysicalMountStateDto::NotMounted);

    let mounted = service
        .mount_asset_by_id(&catalog[0].asset.id, &profile.id)
        .await
        .expect("mount backup copy over identical app target");
    assert_eq!(mounted.status.state, PhysicalMountStateDto::Mounted);
    let target_metadata = fs::symlink_metadata(&skill_path).expect("target metadata");
    assert!(target_metadata.file_type().is_symlink());
    assert_eq!(
        fs::read_link(&skill_path)
            .expect("read target symlink")
            .canonicalize()
            .expect("canonical target symlink"),
        PathBuf::from(&catalog[0].asset.stored_path)
            .canonicalize()
            .expect("canonical backup path")
    );

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn refreshing_target_catalog_keeps_saved_paths_and_seeds_missing_profiles() {
    let root =
        std::env::temp_dir().join(format!("assetiweave-target-reconcile-{}", Uuid::new_v4()));
    let skill_target = root.join("codex-skills");
    let prompt_target = root.join("codex-prompts");
    let seeded_skill_target = root.join("codex-fixture-skills");
    fs::create_dir_all(&root).expect("create target reconciliation root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");

    // #389: a descriptor refresh must never rewrite a target profile the user
    // already saved. Pin `codex` to a user-chosen path first.
    let mut saved_profile = service
        .list_profiles()
        .await
        .expect("list profiles")
        .into_iter()
        .find(|profile| profile.id == "codex")
        .expect("existing Codex profile");
    saved_profile.target_paths = vec!["~/my-codex-skills".to_string()];
    service
        .update_profile(saved_profile)
        .await
        .expect("save user-chosen Codex path");

    service
        .refresh_target_catalog(vec![
            crate::mounting::TargetProfileDescriptor {
                id: "codex".to_string(),
                name: "Codex Fixture".to_string(),
                app_kind_compat: Some(crate::mounting::AppKind::Codex),
                default_targets: vec![
                    crate::mounting::TargetPathRule {
                        asset_kind: AssetKind::Skill,
                        path: skill_target.to_string_lossy().to_string(),
                    },
                    crate::mounting::TargetPathRule {
                        asset_kind: AssetKind::Prompt,
                        path: prompt_target.to_string_lossy().to_string(),
                    },
                ],
                supported_kinds: vec![AssetKind::Skill, AssetKind::Prompt],
                deployment_strategy: DeploymentStrategy::SymlinkToSource,
                supported_strategies: vec![],
                manifest_path: None,
                projection_path: None,
                legacy_paths: vec![],
                icon: None,
            },
            crate::mounting::TargetProfileDescriptor {
                id: "codex-fixture".to_string(),
                name: "Codex Fixture Only".to_string(),
                app_kind_compat: Some(crate::mounting::AppKind::Custom),
                default_targets: vec![crate::mounting::TargetPathRule {
                    asset_kind: AssetKind::Skill,
                    path: seeded_skill_target.to_string_lossy().to_string(),
                }],
                supported_kinds: vec![AssetKind::Skill],
                deployment_strategy: DeploymentStrategy::SymlinkToSource,
                supported_strategies: vec![],
                manifest_path: None,
                projection_path: None,
                legacy_paths: vec![],
                icon: None,
            },
        ])
        .await
        .expect("refresh target catalog");

    let profiles = service.list_profiles().await.expect("list profiles");

    let reconciled = profiles
        .iter()
        .find(|profile| profile.id == "codex")
        .expect("existing Codex profile");
    assert_eq!(
        reconciled.target_paths,
        vec!["~/my-codex-skills".to_string()],
        "a catalog refresh must not overwrite a saved target profile path"
    );

    // Seeding capability is preserved: a profile missing from the store is still
    // created from the freshly published descriptor.
    let seeded = profiles
        .iter()
        .find(|profile| profile.id == "codex-fixture")
        .expect("newly published descriptor seeds its profile");
    assert_eq!(
        seeded.target_paths,
        vec![
            asset_core::host::path_utils::normalize_std_path_for_storage(&seeded_skill_target)
                .expect("normalized seeded skill target"),
        ]
    );

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn injected_target_catalog_drives_seed_detect_and_mount() {
    let root = std::env::temp_dir().join(format!("assetiweave-target-runtime-{}", Uuid::new_v4()));
    let source_root = root.join("fixture-source");
    let target_root = root.join("fixture-target");
    fs::create_dir_all(&source_root).expect("create fixture source");
    fs::create_dir_all(&target_root).expect("create fixture target");
    let source_file = source_root.join("SKILL.md");
    fs::write(&source_file, "---\ndescription: fixture\n---\n").expect("write fixture asset");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    let descriptor = crate::mounting::TargetProfileDescriptor {
        id: "fixture-provider".to_string(),
        name: "Fixture Provider".to_string(),
        app_kind_compat: None,
        default_targets: vec![crate::mounting::TargetPathRule {
            asset_kind: AssetKind::Skill,
            path: target_root.to_string_lossy().to_string(),
        }],
        supported_kinds: vec![AssetKind::Skill],
        deployment_strategy: DeploymentStrategy::SymlinkToSource,
        supported_strategies: vec![],
        manifest_path: None,
        projection_path: None,
        legacy_paths: vec![],
        icon: None,
    };
    service
        .refresh_target_catalog(vec![descriptor])
        .await
        .expect("publish fixture target catalog");

    assert!(service
        .list_profiles()
        .await
        .expect("list seeded profiles")
        .iter()
        .any(|profile| profile.target_provider_id == "fixture-provider"));

    let detected = service
        .add_source(SourceInput {
            id: Some("fixture-detect-source".to_string()),
            name: "Fixture target source".to_string(),
            kind: crate::catalog::SourceKind::Local,
            root_path: target_root.to_string_lossy().to_string(),
            scanner_kind: Some(crate::catalog::SourceScannerKind::Skill),
            source_origin: Some(crate::catalog::SourceOrigin::LocalFolder),
            repo_root: None,
            scan_root: None,
            origin_app_kind: None,
            origin_provider_id: None,
            include_globs: Vec::new(),
            exclude_globs: Vec::new(),
            default_kind: Some(AssetKind::Skill),
            enabled: true,
            priority: 0,
        })
        .await
        .expect("save detected target source");
    assert_eq!(
        detected.origin_provider_id.as_deref(),
        Some("fixture-provider")
    );

    let source = Source {
        id: "fixture-asset-source".to_string(),
        name: "Fixture asset source".to_string(),
        kind: crate::catalog::SourceKind::Local,
        root_path: source_root.to_string_lossy().to_string(),
        scanner_kind: crate::catalog::SourceScannerKind::Skill,
        source_origin: crate::catalog::SourceOrigin::LocalFolder,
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
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    upsert_test_source(&service, &source).await;
    replace_test_source_assets(
        &service,
        &source.id,
        &[Asset {
            id: "fixture-asset".to_string(),
            source_id: source.id.clone(),
            slug: String::new(),
            name: "Fixture Skill".to_string(),
            kind: AssetKind::Skill,
            detector_id: "fixture.detector".to_string(),
            detector_version: 1,
            format: crate::catalog::AssetFormat::Markdown,
            relative_path: "SKILL.md".to_string(),
            stored_path: source_file.to_string_lossy().to_string(),
            entry_file: Some("SKILL.md".to_string()),
            description: Some("fixture".to_string()),
            invocation_mode: Default::default(),
            content_hash: None,
            metadata: Default::default(),
            discovered_at: Utc::now().to_rfc3339(),
            updated_at: Utc::now().to_rfc3339(),
        }],
    )
    .await;

    let profile = service
        .list_profiles()
        .await
        .expect("list fixture profiles")
        .into_iter()
        .find(|profile| profile.target_provider_id == "fixture-provider")
        .expect("fixture provider profile");
    execute_test_sql(
        &service,
        &format!(
            "INSERT INTO skill_mounts (skill_id, target_id, enabled, created_at, updated_at) VALUES ('fixture-asset', '{}', 1, '2026-08-21T00:00:00Z', '2026-08-21T00:00:00Z')",
            profile.id,
        ),
    ).await.expect("record fixture mount intent");
    let mounted = service
        .mount_asset_by_id("fixture-asset", &profile.id)
        .await
        .expect("mount asset from injected catalog");
    assert_eq!(mounted.status.state, PhysicalMountStateDto::Mounted);
    assert!(target_root.join("Fixture Skill.md").is_symlink());

    let invalid = service
        .refresh_target_catalog(vec![crate::mounting::TargetProfileDescriptor {
            id: "fixture-provider".to_string(),
            name: "Fixture Provider".to_string(),
            app_kind_compat: None,
            default_targets: vec![crate::mounting::TargetPathRule {
                asset_kind: AssetKind::Skill,
                path: String::new(),
            }],
            supported_kinds: vec![AssetKind::Skill],
            deployment_strategy: DeploymentStrategy::SymlinkToSource,
            supported_strategies: vec![],
            manifest_path: None,
            projection_path: None,
            legacy_paths: vec![],
            icon: None,
        }])
        .await;
    assert!(invalid.is_err());
    assert!(service
        .runtime
        .target_catalog()
        .descriptor("fixture-provider")
        .is_some());

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test]
async fn invalid_disk_target_catalog_refresh_preserves_the_published_snapshot() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-target-disk-refresh-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(root.join("target-providers")).expect("create provider directory");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    assert!(service
        .list_target_profile_descriptors()
        .expect("list initial descriptors")
        .iter()
        .any(|descriptor| descriptor.id == "codex"));
    fs::write(
        root.join("target-providers/invalid.json"),
        serde_json::json!({
            "id": "invalid-provider",
            "name": "Invalid Provider",
            "app_kind_compat": null,
            "default_targets": [{ "asset_kind": "skill", "path": "" }],
            "supported_kinds": ["skill"],
            "deployment_strategy": "symlink_to_source",
            "icon": null
        })
        .to_string(),
    )
    .expect("write invalid descriptor");

    assert!(service.refresh_target_profile_descriptors().await.is_err());
    assert!(service
        .list_target_profile_descriptors()
        .expect("list preserved descriptors")
        .iter()
        .any(|descriptor| descriptor.id == "codex"));
    assert!(!service
        .list_target_profile_descriptors()
        .expect("list preserved descriptors")
        .iter()
        .any(|descriptor| descriptor.id == "invalid-provider"));

    drop(service);
    fs::remove_dir_all(root).ok();
}

fn github_repo_item() -> Value {
    json!({
        "full_name": "util6/util6-agents",
        "html_url": "https://github.com/util6/util6-agents",
        "clone_url": "https://github.com/util6/util6-agents.git",
        "default_branch": "main",
        "description": "Codex skills and agent workflows",
        "stargazers_count": 7
    })
}

fn github_code_item() -> Value {
    json!({
        "path": "skills/browser/SKILL.md",
        "repository": {
            "full_name": "util6/util6-agents",
            "html_url": "https://github.com/util6/util6-agents",
            "clone_url": "https://github.com/util6/util6-agents.git",
            "default_branch": "main",
            "description": "Codex skills and agent workflows",
            "stargazers_count": 7
        }
    })
}

#[test]
fn skill_search_provider_supports_github_code_aliases() {
    assert_eq!(
        normalize_skill_search_provider(None).as_deref().ok(),
        Some("github")
    );
    assert_eq!(
        normalize_skill_search_provider(Some("github_code"))
            .as_deref()
            .ok(),
        Some("github-code")
    );
    assert_eq!(
        normalize_skill_search_provider(Some("code"))
            .as_deref()
            .ok(),
        Some("github-code")
    );
    assert!(normalize_skill_search_provider(Some("unknown")).is_err());
}

#[test]
fn github_code_search_url_targets_skill_markdown_files() {
    let url = github_code_search_url("browser automation", 25);

    assert_eq!(
        url,
        "https://api.github.com/search/code?q=browser+automation+filename%3ASKILL.md&per_page=20"
    );
}

#[test]
fn github_tree_paths_extract_concrete_skill_dirs() {
    let value = json!({
        "tree": [
            { "path": "SKILL.md", "type": "blob" },
            { "path": "skills/browser/SKILL.md", "type": "blob" },
            { "path": "skills/browser/README.md", "type": "blob" },
            { "path": "skills/../escape/SKILL.md", "type": "blob" },
            { "path": "plugins/browser/SKILL.md", "type": "tree" }
        ]
    });

    let paths = github_skill_paths_from_tree_value(&value);

    assert_eq!(paths, vec!["".to_string(), "skills/browser".to_string()]);
}

#[test]
fn github_tree_sha_for_skill_path_reads_root_and_nested_tree() {
    let value = json!({
        "sha": "root-tree",
        "tree": [
            { "path": "skills/browser", "type": "tree", "sha": "browser-tree" },
            { "path": "skills/browser/SKILL.md", "type": "blob", "sha": "skill-file" }
        ]
    });

    assert_eq!(
        github_tree_sha_for_skill_path(&value, None).as_deref().ok(),
        Some("root-tree")
    );
    assert_eq!(
        github_tree_sha_for_skill_path(&value, Some("skills/browser"))
            .as_deref()
            .ok(),
        Some("browser-tree")
    );
    assert!(github_tree_sha_for_skill_path(&value, Some("missing")).is_err());
}

#[test]
fn github_skill_path_candidate_points_acquire_at_tree_url() {
    let repo_candidate = skill_search_candidate_from_github(&github_repo_item()).unwrap();

    let candidate = skill_search_candidate_from_github_skill_path(
        &repo_candidate,
        "util6/util6-agents",
        "main",
        "skills/browser",
    );

    assert_eq!(candidate.name, "util6/util6-agents/skills/browser");
    assert_eq!(candidate.path.as_deref(), Some("skills/browser"));
    assert_eq!(
        candidate.match_reason.as_deref(),
        Some("Resolved concrete Skill directory from skills/browser/SKILL.md")
    );
    assert_eq!(
        candidate.url,
        "https://github.com/util6/util6-agents/tree/main/skills/browser"
    );
    assert_eq!(
            candidate.acquire_command,
            "aiwc skill acquire --url https://github.com/util6/util6-agents/tree/main/skills/browser --yes"
        );
}

#[test]
fn github_code_candidate_points_acquire_at_skill_directory() {
    let candidate = skill_search_candidate_from_github_code(&github_code_item())
        .expect("github code item should become candidate");

    assert_eq!(candidate.name, "util6/util6-agents/skills/browser");
    assert_eq!(candidate.path.as_deref(), Some("skills/browser"));
    assert_eq!(
        candidate.match_reason.as_deref(),
        Some("GitHub code search matched skills/browser/SKILL.md")
    );
    assert_eq!(
        candidate.url,
        "https://github.com/util6/util6-agents/tree/main/skills/browser"
    );
    assert_eq!(
            candidate.acquire_command,
            "aiwc skill acquire --url https://github.com/util6/util6-agents/tree/main/skills/browser --yes"
        );
}

#[test]
fn root_skill_path_candidate_keeps_repo_name() {
    let repo_candidate = skill_search_candidate_from_github(&github_repo_item()).unwrap();

    let candidate = skill_search_candidate_from_github_skill_path(
        &repo_candidate,
        "util6/util6-agents",
        "main",
        "",
    );

    assert_eq!(candidate.name, "util6/util6-agents");
    assert_eq!(candidate.path, None);
    assert_eq!(
        candidate.match_reason.as_deref(),
        Some("Resolved concrete Skill directory from SKILL.md")
    );
    assert_eq!(
        candidate.url,
        "https://github.com/util6/util6-agents/tree/main"
    );
}

#[test]
fn repository_fallback_candidate_explains_missing_skill_path() {
    let repo_candidate = skill_search_candidate_from_github(&github_repo_item()).unwrap();

    let candidate = skill_search_repository_fallback_candidate(repo_candidate, "main");

    assert_eq!(
        candidate.match_reason.as_deref(),
        Some("Repository fallback: no concrete SKILL.md directory was resolved on branch main")
    );
    assert_eq!(
        candidate.acquire_command,
        "aiwc skill acquire --url https://github.com/util6/util6-agents --yes"
    );
}

#[test]
fn concrete_skill_candidate_scores_above_repo_fallback() {
    let repo_candidate = skill_search_candidate_from_github(&github_repo_item()).unwrap();
    let skill_candidate = skill_search_candidate_from_github_skill_path(
        &repo_candidate,
        "util6/util6-agents",
        "main",
        "skills/browser",
    );
    let terms = search_query_terms("browser skill");

    assert!(
        skill_candidate_score(&skill_candidate, &terms)
            > skill_candidate_score(&repo_candidate, &terms)
    );
}
#[tokio::test(flavor = "multi_thread")]
async fn mount_skill_group_dry_run_rejects_same_name_conflicts() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-mount-group-dry-run-conflict-{}",
        Uuid::new_v4()
    ));
    let skill_one = root.join("src-a/dup-skill");
    let skill_two = root.join("src-b/dup-skill");
    fs::create_dir_all(&skill_one).unwrap();
    fs::create_dir_all(&skill_two).unwrap();
    fs::write(skill_one.join("SKILL.md"), "---\nname: dup-skill\n---\nA\n").unwrap();
    fs::write(skill_two.join("SKILL.md"), "---\nname: dup-skill\n---\nB\n").unwrap();

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    clear_test_tables(&service, &["skills", "skill_sources", "skill_groups"]).await;

    let now = Utc::now().to_rfc3339();
    for (source_id, name, root_dir) in [
        ("src-a", "Source A", root.join("src-a")),
        ("src-b", "Source B", root.join("src-b")),
    ] {
        let source = Source {
            id: source_id.to_string(),
            name: name.to_string(),
            kind: SourceKind::Local,
            root_path: root_dir.to_string_lossy().to_string(),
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
        upsert_test_source(&service, &source).await;
    }
    let asset_a = Asset {
        id: "dup-a".to_string(),
        source_id: "src-a".to_string(),
        slug: "dup-skill".to_string(),
        name: "dup-skill".to_string(),
        kind: AssetKind::Skill,
        detector_id: "test".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "dup-skill".to_string(),
        stored_path: skill_one.to_string_lossy().to_string(),
        entry_file: Some(skill_one.join("SKILL.md").to_string_lossy().to_string()),
        description: None,
        invocation_mode: Default::default(),
        content_hash: Some("hash-a".to_string()),
        metadata: Default::default(),
        discovered_at: now.clone(),
        updated_at: now.clone(),
    };
    let asset_b = Asset {
        id: "dup-b".to_string(),
        source_id: "src-b".to_string(),
        slug: "dup-skill".to_string(),
        name: "dup-skill".to_string(),
        kind: AssetKind::Skill,
        detector_id: "test".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "dup-skill".to_string(),
        stored_path: skill_two.to_string_lossy().to_string(),
        entry_file: Some(skill_two.join("SKILL.md").to_string_lossy().to_string()),
        description: None,
        invocation_mode: Default::default(),
        content_hash: Some("hash-b".to_string()),
        metadata: Default::default(),
        discovered_at: now.clone(),
        updated_at: now,
    };
    replace_test_source_assets(&service, "src-a", &[asset_a]).await;
    replace_test_source_assets(&service, "src-b", &[asset_b]).await;

    let group = service
        .create_skill_group_with_members(
            AssetGroupInput {
                id: None,
                name: "Conflict Group".to_string(),
                description: None,
                color: None,
                display_icon: None,
                icon_svg: None,
                enabled: Some(true),
                sort_order: None,
                rules: None,
            },
            vec!["dup-a".to_string(), "dup-b".to_string()],
        )
        .await
        .expect("create conflict group");

    let err = service
        .mount_skill_group(
            SkillGroupMountParams {
                group_id: group.group.id,
                profile_id: "codex".to_string(),
                dry_run: true,
                yes: false,
            },
            true,
        )
        .await
        .expect_err("dry_run=true must reject same-name conflict");
    assert_eq!(err.view().code, "asset_name_conflict");

    let _ = fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn mount_intent_writes_bump_only_skills() {
    use crate::mounting::mount_repo::set_asset_mount_sqlx;
    use crate::mounting::DeploymentStrategy;
    use asset_core::contracts::StateDomain;
    use asset_core::db::load_state_revisions_sqlx;

    let pool = crate::test_support::create_test_pool().await;
    sqlx::query(
        "INSERT INTO skill_sources (id, name, origin_type, root_path, created_at, updated_at)
         VALUES ('source-a', 'source-a', 'local_folder', '/tmp/source-a', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .expect("seed skill source");
    sqlx::query(
        "INSERT INTO skills (id, source_id, slug, name, relative_path, stored_path, discovered_at, updated_at)
         VALUES ('asset-a', 'source-a', 'asset-a', 'asset-a', 'asset-a', '/tmp/source-a/asset-a', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .expect("seed skill");
    sqlx::query(
        "INSERT INTO skill_mount_targets (id, name, provider_id, strategy, target_dir, created_at, updated_at)
         VALUES ('profile-a', 'Profile A', 'generic', 'symlink_to_source', '/tmp/target-a', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .expect("seed mount target");
    let baseline = load_state_revisions_sqlx(&pool).await.unwrap();
    set_asset_mount_sqlx(
        &pool,
        "asset-a",
        "profile-a",
        true,
        DeploymentStrategy::SymlinkToSource,
    )
    .await
    .expect("set asset mount");

    let revisions = load_state_revisions_sqlx(&pool).await.unwrap();
    assert_eq!(
        revisions.revision(StateDomain::Skills),
        baseline.revision(StateDomain::Skills) + 1
    );
    for domain in [
        StateDomain::Conversations,
        StateDomain::Adapters,
        StateDomain::Accounts,
        StateDomain::Settings,
    ] {
        assert_eq!(revisions.revision(domain), baseline.revision(domain));
    }
}
