use super::*;
use crate::backend::{
    application::AppService,
    domain::{
        AppKind, AssetKind, ConversationAdapter, ConversationAdapterKind,
        ConversationAdapterPackage, ConversationAdapterPackageOrigin,
        ConversationAdapterPackageRecordKind, ConversationAdapterPackageVersion,
        ConversationAdapterRuntimeGateStatus, ConversationAdapterTrustState,
        ConversationPackageUpdatePolicy, DeploymentStrategy, ProfileSafety, RuleSet, TargetProfile,
    },
    infrastructure::runtime::RuntimeRole,
    store::Database,
};
use uuid::Uuid;

fn isolated_root(tag: &str) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("assetiweave-{tag}-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&root).expect("create isolated root");
    root
}

async fn find_profile(service: &AppService, profile_id: &str) -> TargetProfile {
    service
        .list_profiles()
        .await
        .expect("list profiles")
        .into_iter()
        .find(|profile| profile.id == profile_id)
        .unwrap_or_else(|| panic!("built-in profile {profile_id} must be seeded"))
}

fn profile_write_probe_statements() -> [&'static str; 6] {
    [
        "DROP TABLE IF EXISTS profiles_write_probe",
        "CREATE TABLE profiles_write_probe (writes INTEGER NOT NULL)",
        "INSERT INTO profiles_write_probe (writes) VALUES (0)",
        "CREATE TRIGGER profiles_write_probe_insert AFTER INSERT ON skill_mount_targets \
         BEGIN UPDATE profiles_write_probe SET writes = writes + 1; END",
        "CREATE TRIGGER profiles_write_probe_update AFTER UPDATE ON skill_mount_targets \
         BEGIN UPDATE profiles_write_probe SET writes = writes + 1; END",
        "CREATE TRIGGER profiles_write_probe_delete AFTER DELETE ON skill_mount_targets \
         BEGIN UPDATE profiles_write_probe SET writes = writes + 1; END",
    ]
}

async fn read_profile_write_probe(pool: &sqlx::SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT writes FROM profiles_write_probe")
        .fetch_one(pool)
        .await
        .expect("read profiles write probe")
}

/// #389：稳态启动零写入。
///
/// ADR-0020 要求存量路径收敛「幂等且零写入」。整个启动流程里还有别的
/// 每启动必写的小表（例如导航模型对账、来源 upsert），所以整库
/// `PRAGMA data_version` 分不清写入来自哪里；这里用挂在 `profiles` 表上的
/// 计数器触发器把观测精确收窄到「既有目标 Profile 是否被再次写库」，再配合
/// `asset_sources` 修订号断言「不推进版本」。
#[tokio::test]
async fn converged_restart_never_writes_existing_profiles() {
    let root = isolated_root("converged-restart-zero-write");
    let db_path = root.join("app.db");

    let runtime = AppService::bootstrap_runtime_isolated(db_path.clone(), RuntimeRole::Cli)
        .await
        .expect("seed a converged database");
    let service = AppService::from_runtime(&runtime);
    let asset_sources_before = service
        .state_revisions()
        .await
        .expect("read state revisions")
        .revision(crate::backend::domain::StateDomain::Skills);
    drop(service);
    drop(runtime);

    let probe_pool = crate::backend::store::open_migrated_pool(&db_path)
        .await
        .expect("open probe connection");
    for statement in profile_write_probe_statements() {
        sqlx::query(statement)
            .execute(&probe_pool)
            .await
            .expect("install profiles write probe");
    }
    probe_pool.close().await;

    let watcher = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(&db_path)
                .read_only(true),
        )
        .await
        .expect("open an independent read-only connection");

    let runtime = AppService::bootstrap_runtime_isolated(db_path.clone(), RuntimeRole::Cli)
        .await
        .expect("restart the converged runtime");
    let service = AppService::from_runtime(&runtime);
    let asset_sources_after = service
        .state_revisions()
        .await
        .expect("read state revisions")
        .revision(crate::backend::domain::StateDomain::Skills);

    assert_eq!(
        read_profile_write_probe(&watcher).await,
        0,
        "a steady-state bootstrap must not write any existing target profile"
    );
    assert_eq!(
        asset_sources_after, asset_sources_before,
        "a steady-state bootstrap must not bump the asset_sources revision"
    );

    // 探针自检：未改变内容时必须保持零写入；真实修改路径后必须被看见，否则上面的零写入断言就是空洞的。
    let unchanged = find_profile(&service, "opencode").await;
    service
        .update_profile(unchanged)
        .await
        .expect("re-save unchanged target profile");
    assert_eq!(
        read_profile_write_probe(&watcher).await,
        0,
        "an unchanged update_profile must not write the profiles table"
    );

    let mut changed = find_profile(&service, "opencode").await;
    changed.target_paths = vec!["~/.config/opencode/skills-probe".to_string()];
    service
        .update_profile(changed)
        .await
        .expect("write a modified target profile");
    assert!(
        read_profile_write_probe(&watcher).await > 0,
        "the write probe must observe a real target profile write"
    );

    drop(service);
    drop(runtime);
    watcher.close().await;
    let _ = std::fs::remove_dir_all(&root);
}

/// #389：空库启动仍然补种内置目标 Profile —— 每个内置描述符恰好一条，
/// 路径取描述符默认值（`ensure_default_profiles_sqlx` 的补种能力保留）。
#[tokio::test]
async fn fresh_database_seeds_one_builtin_profile_per_descriptor() {
    let root = isolated_root("fresh-profile-seeding");
    let db_path = root.join("app.db");

    let runtime = AppService::bootstrap_runtime_isolated(db_path.clone(), RuntimeRole::Cli)
        .await
        .expect("bootstrap an empty database");
    let catalog = runtime.target_catalog();
    let service = AppService::from_runtime(&runtime);
    let profiles = service.list_profiles().await.expect("list seeded profiles");

    for descriptor in catalog.descriptors() {
        let seeded = profiles
            .iter()
            .filter(|profile| profile.id == descriptor.id)
            .collect::<Vec<_>>();
        assert_eq!(
            seeded.len(),
            1,
            "exactly one built-in profile must be seeded for {}",
            descriptor.id
        );
        let expected = descriptor
            .default_targets
            .iter()
            .map(|target| target.path.clone())
            .collect::<Vec<_>>();
        assert_eq!(
            seeded[0].target_paths, expected,
            "seeded profile {} must use the built-in descriptor defaults",
            descriptor.id
        );
    }
    assert!(
        profiles.iter().any(|profile| profile.id == "opencode")
            && profiles.iter().any(|profile| profile.id == "cursor"),
        "the built-in opencode and cursor profiles must be seeded"
    );

    drop(service);
    drop(runtime);
    let _ = std::fs::remove_dir_all(&root);
}

/// #389：启动引导与目标目录刷新绝不覆写用户已保存的目标 Profile 路径。
///
/// 历史上的默认路径演进（含 macOS 上 `~/.config/opencode/skills` 这类
/// 曾被白名单强行改回 `@config/opencode/skills` 的取值）只能通过一次性
/// SQL 迁移完成；常驻启动路径必须原样保留用户配置。
#[tokio::test]
async fn restart_and_descriptor_refresh_never_overwrite_a_saved_profile_path() {
    for saved_path in [
        "~/.config/opencode/skills",
        "~/.opencode/skills",
        "/opt/assetiweave-custom-opencode-skills",
    ] {
        let root = isolated_root("profile-path-preservation");
        let db_path = root.join("app.db");

        let runtime = AppService::bootstrap_runtime_isolated(db_path.clone(), RuntimeRole::Cli)
            .await
            .expect("bootstrap isolated runtime");
        let service = AppService::from_runtime(&runtime);

        let mut saved = find_profile(&service, "opencode").await;
        saved.target_paths = vec![saved_path.to_string()];
        service
            .update_profile(saved)
            .await
            .expect("save user-chosen target path");
        drop(service);
        drop(runtime);

        let runtime = AppService::bootstrap_runtime_isolated(db_path.clone(), RuntimeRole::Cli)
            .await
            .expect("restart the runtime");
        let service = AppService::from_runtime(&runtime);
        service
            .refresh_target_profile_descriptors()
            .await
            .expect("refresh target descriptors");

        let reloaded = find_profile(&service, "opencode").await;
        assert_eq!(
            reloaded.target_paths,
            vec![saved_path.to_string()],
            "saved target path {saved_path} must survive a restart and descriptor refresh"
        );

        drop(service);
        drop(runtime);
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[tokio::test]
async fn normalize_existing_profiles_migrates_home_paths_before_store_upsert() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-bootstrap-profile-normalization-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let absolute_path = dirs::home_dir()
        .expect("home directory")
        .join(".codex")
        .join("skills")
        .to_string_lossy()
        .to_string();
    let profile = TargetProfile {
        id: "profile-home".to_string(),
        name: "Home profile".to_string(),
        app_kind: Some(AppKind::Codex),
        target_provider_id: "codex".to_string(),
        scope: crate::backend::domain::TargetScope::Global,
        workspace_root: None,
        target_paths: vec![absolute_path],
        display_target_paths: Vec::new(),
        supported_kinds: vec![AssetKind::Skill],
        deployment_strategy: DeploymentStrategy::SymlinkToSource,
        manifest_path: None,
        projection_path: None,
        last_reconciled_at: None,
        last_reconcile_status: None,
        enabled: true,
        include: empty_rules(),
        exclude: empty_rules(),
        safety: ProfileSafety {
            allow_remove: false,
            allow_overwrite: false,
        },
    };
    crate::backend::store::upsert_profile_sqlx(database.pool(), &profile)
        .await
        .expect("seed profile with an absolute path");

    normalize_existing_profiles_sqlx(database.pool())
        .await
        .expect("normalize existing profile paths");
    let persisted = crate::backend::store::load_profile_sqlx(database.pool(), &profile.id)
        .await
        .expect("load normalized profile")
        .expect("profile exists");

    assert_eq!(persisted.target_paths, vec!["~/.codex/skills"]);
    drop(database);
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
}

#[tokio::test]
async fn normalize_conversation_paths_migrates_legacy_paths_outside_store() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-bootstrap-conversation-paths-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let install_dir = crate::backend::infrastructure::host_paths::HostDirectories::current()
        .expect("host directories")
        .config
        .join("assetiweave")
        .join("conversation-adapters")
        .join("path-normalization-fixture");
    let install_dir = install_dir.to_string_lossy().to_string();
    let adapter = ConversationAdapter {
        id: "path-normalization-fixture".to_string(),
        name: "Path normalization fixture".to_string(),
        kind: ConversationAdapterKind::External,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: Some(format!("{install_dir}/conversation-adapter.json")),
        executable_path: Some(format!("{install_dir}/adapter.mjs")),
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: Vec::new(),
        input_kinds: Vec::new(),
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: "2026-09-23T00:00:00Z".to_string(),
        updated_at: "2026-09-23T00:00:00Z".to_string(),
    };
    let package = ConversationAdapterPackage {
        package_id: "path-normalization-fixture".to_string(),
        adapter_id: adapter.id.clone(),
        name: adapter.name.clone(),
        version: adapter.version.clone(),
        record_kind: ConversationAdapterPackageRecordKind::Session,
        install_dir: install_dir.clone(),
        manifest_path: format!("{install_dir}/conversation-adapter-package.json"),
        adapter_manifest_path: format!("{install_dir}/conversation-adapter.json"),
        runtime_protocol: "stdio-ndjson-v1".to_string(),
        runtime_ready: false,
        origin: ConversationAdapterPackageOrigin::ManagedRelease,
        source_url: None,
        git_ref: None,
        git_commit: None,
        catalog_url: None,
        update_policy: ConversationPackageUpdatePolicy::Manual,
        latest_version: None,
        last_checked_at: None,
        runtime_gate_status: ConversationAdapterRuntimeGateStatus::RuntimeMissing,
        runtime_validated_at: None,
        installed_content_hash: None,
        trusted_package_hash: None,
        error_message: None,
        created_at: "2026-09-23T00:00:00Z".to_string(),
        updated_at: "2026-09-23T00:00:00Z".to_string(),
    };
    let version = ConversationAdapterPackageVersion {
        package_id: package.package_id.clone(),
        version: package.version.clone(),
        install_dir: install_dir.clone(),
        artifact_hash: None,
        content_hash: "content-hash".to_string(),
        runtime_gate_status: ConversationAdapterRuntimeGateStatus::RuntimeMissing,
        installed_at: package.created_at.clone(),
    };
    crate::backend::store::activate_conversation_adapter_package_sqlx(
        database.pool(),
        &adapter,
        &package,
        &version,
    )
    .await
    .expect("seed legacy absolute paths");

    crate::backend::application::conversations::adapter_bootstrap::normalize_conversation_paths(
        database.pool(),
        "default",
    )
    .await
    .expect("normalize conversation paths during bootstrap");

    let expected_install_dir =
        "@config/assetiweave/conversation-adapters/path-normalization-fixture";
    let stored_adapter =
        crate::backend::store::load_conversation_adapter_sqlx(database.pool(), &adapter.id)
            .await
            .expect("load normalized adapter")
            .expect("adapter exists");
    let stored_package = crate::backend::store::load_conversation_adapter_package_sqlx(
        database.pool(),
        &package.package_id,
    )
    .await
    .expect("load normalized package")
    .expect("package exists");
    let stored_version = crate::backend::store::list_conversation_adapter_package_versions_sqlx(
        database.pool(),
        &package.package_id,
    )
    .await
    .expect("load normalized package version")
    .remove(0);
    assert_eq!(
        stored_adapter.manifest_path.as_deref(),
        Some("@config/assetiweave/conversation-adapters/path-normalization-fixture/conversation-adapter.json")
    );
    assert_eq!(stored_package.install_dir, expected_install_dir);
    assert_eq!(stored_version.install_dir, expected_install_dir);

    drop(database);
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
}

fn empty_rules() -> RuleSet {
    RuleSet {
        kinds: Vec::new(),
        tags: Vec::new(),
        groups: Vec::new(),
        sources: Vec::new(),
        path_patterns: Vec::new(),
    }
}
