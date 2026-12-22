use agent_contracts::{
    DriverKind, ProviderAuthStatus, ProviderHealthState, ProviderInstanceConfig,
    ProviderInstanceId, ProviderStatusSnapshot,
};
use chrono::Utc;

use super::*;
use crate::{
    db::open_control_plane_pool,
    domain::{
        ProviderInstanceRecord, ProviderQuotaSource, ProviderRuntimeRecord, RuntimeForm,
        RuntimeSource,
    },
};

async fn repository() -> (tempfile::TempDir, ProviderRepository) {
    let dir = tempfile::tempdir().expect("temp dir");
    let pool = open_control_plane_pool(&dir.path().join("control_plane.sqlite"))
        .await
        .expect("open");
    (dir, ProviderRepository::new(pool))
}

fn instance(id: &str, driver: DriverKind) -> ProviderInstanceRecord {
    let now = Utc::now();
    let config =
        ProviderInstanceConfig::new(ProviderInstanceId::parse(id).expect("valid id"), driver);
    ProviderInstanceRecord::new(config, now)
}

fn snapshot(id: &ProviderInstanceId, driver: DriverKind) -> ProviderStatusSnapshot {
    ProviderStatusSnapshot {
        instance_id: id.clone(),
        driver,
        display_name: Some("Work".to_string()),
        enabled: true,
        installed: true,
        available: true,
        state: ProviderHealthState::Ready,
        auth_status: ProviderAuthStatus::Authenticated,
        account_identifier: Some("user@example.com".to_string()),
        version: Some("1.0.0".to_string()),
        probed_version: None,
        probed_config_fingerprint: None,
        capabilities: Default::default(),
        models: Vec::new(),
        models_retained: false,
        usage_limits: None,
        checked_at: Utc::now(),
        error_code: None,
        message: None,
        retryable: None,
        cooldown_until: None,
        model_verifications: Default::default(),
        last_probe_session: None,
    }
}

#[tokio::test]
async fn instance_crud_roundtrips_all_columns() {
    let (_dir, repository) = repository().await;
    let mut config = instance("codex-work", DriverKind::Codex);
    config.config.display_name = Some("Codex Work".to_string());
    config.config.account_identifier = Some("user@example.com".to_string());
    config.config.default_model = Some("gpt-6-astra".to_string());
    config.config.launch_args = vec!["--verbose".to_string()];
    config.config.storage_layout = agent_contracts::StorageLayout::NativePrimary;
    repository.insert_instance(&config).await.expect("insert");

    let loaded = repository
        .get_instance(&config.config.instance_id)
        .await
        .expect("get")
        .expect("present");
    assert_eq!(loaded.config.display_name.as_deref(), Some("Codex Work"));
    assert_eq!(
        loaded.config.account_identifier.as_deref(),
        Some("user@example.com")
    );
    assert_eq!(loaded.config.launch_args, vec!["--verbose"]);
    assert_eq!(
        loaded.config.storage_layout,
        agent_contracts::StorageLayout::NativePrimary
    );

    let mut updated = loaded.clone();
    updated.config.display_name = Some("Renamed".to_string());
    assert!(repository.update_instance(&updated).await.expect("update"));
    let reloaded = repository
        .get_instance(&config.config.instance_id)
        .await
        .expect("get")
        .expect("present");
    assert_eq!(reloaded.config.display_name.as_deref(), Some("Renamed"));
    assert_eq!(repository.list_instances().await.expect("list").len(), 1);
    assert!(repository
        .delete_instance(&config.config.instance_id)
        .await
        .expect("delete"));
    assert!(repository
        .get_instance(&config.config.instance_id)
        .await
        .expect("get")
        .is_none());
}

#[tokio::test]
async fn duplicate_instance_is_reported_as_already_exists() {
    let (_dir, repository) = repository().await;
    let record = instance("codex-work", DriverKind::Codex);
    repository.insert_instance(&record).await.expect("insert");
    let error = repository
        .insert_instance(&record)
        .await
        .expect_err("duplicate");
    assert!(matches!(error, ProviderServiceError::AlreadyExists { .. }));
}

#[tokio::test]
async fn deleting_instance_cascades_status_and_quota_rows() {
    let (_dir, repository) = repository().await;
    let record = instance("claude-work", DriverKind::Claude);
    repository.insert_instance(&record).await.expect("insert");
    repository
        .upsert_status(&snapshot(&record.config.instance_id, DriverKind::Claude))
        .await
        .expect("status");
    repository
        .upsert_quota_source(&ProviderQuotaSource {
            instance_id: record.config.instance_id.clone(),
            endpoint: "http://127.0.0.1/quota".to_string(),
            label: "local".to_string(),
            updated_at: Utc::now(),
        })
        .await
        .expect("quota");

    repository
        .delete_instance(&record.config.instance_id)
        .await
        .expect("delete");
    assert!(repository
        .get_status(&record.config.instance_id)
        .await
        .expect("status")
        .is_none());
    assert!(repository
        .get_quota_source(&record.config.instance_id)
        .await
        .expect("quota")
        .is_none());
}

#[tokio::test]
async fn runtime_upsert_delete_and_instance_count() {
    let (_dir, repository) = repository().await;
    let runtime = ProviderRuntimeRecord {
        driver: DriverKind::Codex,
        source: RuntimeSource::Managed,
        form: Some(RuntimeForm::BinaryArchive),
        binary_path: Some("~/runtimes/codex/codex".to_string()),
        managed_dir: Some("~/runtimes/codex".to_string()),
        version: Some("1.2.3".to_string()),
        launch_args: vec!["--acp".to_string()],
        env: std::collections::BTreeMap::from([("MODE".to_string(), "acp".to_string())]),
        updated_at: Utc::now(),
    };
    repository.upsert_runtime(&runtime).await.expect("upsert");
    let loaded = repository
        .get_runtime(&DriverKind::Codex)
        .await
        .expect("get")
        .expect("present");
    assert_eq!(loaded.version.as_deref(), Some("1.2.3"));
    assert_eq!(loaded.source, RuntimeSource::Managed);

    repository
        .insert_instance(&instance("codex-a", DriverKind::Codex))
        .await
        .expect("insert a");
    repository
        .insert_instance(&instance("codex-b", DriverKind::Codex))
        .await
        .expect("insert b");
    repository
        .insert_instance(&instance("claude-a", DriverKind::Claude))
        .await
        .expect("insert claude");
    assert_eq!(
        repository
            .count_instances_for_driver(&DriverKind::Codex)
            .await
            .expect("count"),
        2
    );
    assert!(repository
        .delete_runtime(&DriverKind::Codex)
        .await
        .expect("delete"));
    assert!(repository
        .get_runtime(&DriverKind::Codex)
        .await
        .expect("get")
        .is_none());
}

#[tokio::test]
async fn settings_round_trip_upsert_and_delete() {
    let (_dir, repository) = repository().await;
    const KEY: &str = "acp_market.registry_source";

    assert_eq!(repository.get_setting(KEY).await.expect("get"), None);
    assert!(!repository
        .delete_setting(KEY)
        .await
        .expect("delete missing"));

    repository
        .put_setting(KEY, "https://mirror.example/registry.json")
        .await
        .expect("put");
    assert_eq!(
        repository.get_setting(KEY).await.expect("get"),
        Some("https://mirror.example/registry.json".to_string())
    );

    repository
        .put_setting(KEY, "/opt/acp/index.json")
        .await
        .expect("overwrite");
    assert_eq!(
        repository.get_setting(KEY).await.expect("get"),
        Some("/opt/acp/index.json".to_string()),
        "upsert replaces the value instead of duplicating the key"
    );

    assert!(repository.delete_setting(KEY).await.expect("delete"));
    assert_eq!(repository.get_setting(KEY).await.expect("get"), None);
}

#[tokio::test]
async fn plan_label_and_driver_defaults_round_trip_and_cascade_on_delete() {
    let (_dir, repository) = repository().await;
    let mut record = instance("codex-pro", DriverKind::Codex);
    record.config.plan_label = Some("plus".to_string());
    record.config.plan_label_source = Some("import".to_string());
    repository.insert_instance(&record).await.expect("insert");

    let loaded = repository
        .get_instance(&record.config.instance_id)
        .await
        .expect("get")
        .expect("present");
    assert_eq!(loaded.config.plan_label.as_deref(), Some("plus"));
    assert_eq!(loaded.config.plan_label_source.as_deref(), Some("import"));

    repository
        .set_driver_default_instance(&DriverKind::Codex, &record.config.instance_id)
        .await
        .expect("set default");
    assert_eq!(
        repository
            .get_driver_default_instance(&DriverKind::Codex)
            .await
            .expect("get default"),
        Some(record.config.instance_id.clone())
    );
    let defaults = repository
        .list_driver_default_instances()
        .await
        .expect("list defaults");
    assert_eq!(
        defaults.get(&DriverKind::Codex),
        Some(&record.config.instance_id)
    );

    repository
        .delete_instance(&record.config.instance_id)
        .await
        .expect("delete");
    assert_eq!(
        repository
            .get_driver_default_instance(&DriverKind::Codex)
            .await
            .expect("cascaded"),
        None
    );
}
