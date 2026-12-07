use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use agent_contracts::{
    AgentExecutionPort, DriverKind, ProbeMode, ProviderAuthStatus, ProviderHealthState,
    ProviderInstanceConfig, ProviderInstanceId, UsageWindowKind,
};
use chrono::Utc;
use serde_json::json;

use super::*;
use crate::{
    domain::RuntimeSource,
    runtime::{BinaryArchiveInstall, RuntimeForm, RuntimeProbe, SystemRuntimeProbe},
    test_support::{
        execution_request, model, sandbox_anchors, usage_snapshot, window, FakeAdapter, TestService,
    },
};

struct FixedProbe {
    path: PathBuf,
}

impl RuntimeProbe for FixedProbe {
    fn locate(&self, _driver: &DriverKind) -> Option<PathBuf> {
        Some(self.path.clone())
    }
}

fn config(id: &str, driver: DriverKind) -> ProviderInstanceConfig {
    let mut config =
        ProviderInstanceConfig::new(ProviderInstanceId::parse(id).expect("valid id"), driver);
    config.display_name = Some(id.to_string());
    config
}

fn write_json(path: &Path, value: serde_json::Value) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    std::fs::write(path, serde_json::to_vec_pretty(&value).expect("json")).expect("write");
}

#[tokio::test]
async fn create_update_delete_roundtrip_with_credentials() {
    let ts = TestService::new().await;
    let record = ts
        .service
        .create_instance(
            config("codex-work", DriverKind::Codex),
            Some(ProviderCredentialWrite::new(b"secret")),
        )
        .await
        .expect("create");
    assert_eq!(record.config.credential_ref.as_deref(), Some("codex-work"));
    let credential_path = ts.paths.credentials_dir.join("codex-work.json");
    assert!(credential_path.is_file());

    let mut updated = record.config.clone();
    updated.display_name = Some("Renamed".to_string());
    let updated = ts
        .service
        .update_instance(updated, Some(ProviderCredentialWrite::new(b"secret2")))
        .await
        .expect("update");
    assert_eq!(updated.config.display_name.as_deref(), Some("Renamed"));
    assert_eq!(
        std::fs::read(&credential_path).expect("credential"),
        b"secret2".to_vec()
    );

    ts.service
        .delete_instance(&updated.config.instance_id)
        .await
        .expect("delete");
    assert!(!credential_path.exists());
    assert!(ts.service.list_instances().await.expect("list").is_empty());
}

#[tokio::test]
async fn duplicate_create_does_not_clobber_existing_credential() {
    let ts = TestService::new().await;
    ts.service
        .create_instance(
            config("codex-work", DriverKind::Codex),
            Some(ProviderCredentialWrite::new(b"original")),
        )
        .await
        .expect("create");
    let error = ts
        .service
        .create_instance(
            config("codex-work", DriverKind::Codex),
            Some(ProviderCredentialWrite::new(b"replacement")),
        )
        .await
        .expect_err("duplicate");
    assert!(matches!(error, ProviderServiceError::AlreadyExists { .. }));
    assert_eq!(
        std::fs::read(ts.paths.credentials_dir.join("codex-work.json")).expect("credential"),
        b"original".to_vec()
    );
}

#[tokio::test]
async fn update_missing_instance_rolls_back_written_credential() {
    let ts = TestService::new().await;
    let error = ts
        .service
        .update_instance(
            config("ghost", DriverKind::Codex),
            Some(ProviderCredentialWrite::new(b"secret")),
        )
        .await
        .expect_err("missing");
    assert!(matches!(error, ProviderServiceError::NotFound { .. }));
    assert!(!ts.paths.credentials_dir.join("ghost.json").exists());
}

#[tokio::test]
async fn enable_disable_and_sign_out_transition_cached_status() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts
        .service
        .create_instance(
            config("codex-work", DriverKind::Codex),
            Some(ProviderCredentialWrite::new(b"secret")),
        )
        .await
        .expect("create");
    ts.service
        .probe_passive(&record.config.instance_id)
        .await
        .expect("probe");

    let disabled = ts
        .service
        .set_instance_enabled(&record.config.instance_id, false)
        .await
        .expect("disable");
    assert!(!disabled.config.enabled);
    let snapshot = ts
        .service
        .status_snapshot(&record.config.instance_id)
        .await
        .expect("status");
    assert_eq!(snapshot.state, ProviderHealthState::Disabled);
    assert!(!snapshot.available);

    let enabled = ts
        .service
        .set_instance_enabled(&record.config.instance_id, true)
        .await
        .expect("enable");
    assert!(enabled.config.enabled);

    let signed_out = ts
        .service
        .sign_out_instance(&record.config.instance_id)
        .await
        .expect("sign out");
    assert!(signed_out.config.credential_ref.is_none());
    assert!(!ts.paths.credentials_dir.join("codex-work.json").exists());
    let snapshot = ts
        .service
        .status_snapshot(&record.config.instance_id)
        .await
        .expect("status");
    assert_eq!(snapshot.auth_status, ProviderAuthStatus::Unauthenticated);
    assert_eq!(snapshot.state, ProviderHealthState::Warning);
}

#[tokio::test]
async fn hydration_is_offline_and_refresh_is_explicit() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    adapter.set_models(vec![crate::test_support::model("fresh-model")]);
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts
        .service
        .create_instance(config("codex-work", DriverKind::Codex), None)
        .await
        .expect("create");

    let snapshots = ts.service.list_status_snapshots().await.expect("hydrate");
    assert_eq!(snapshots.len(), 1);
    assert_eq!(adapter.open_session_count(), 0);
    assert!(adapter.probe_modes().is_empty());
    assert!(snapshots[0]
        .models
        .iter()
        .any(|model| model.slug == "gpt-6-astra"));

    let passive = ts
        .service
        .probe_passive(&record.config.instance_id)
        .await
        .expect("passive");
    assert!(passive.available);
    assert_eq!(adapter.probe_modes(), vec![ProbeMode::Passive]);
    assert_eq!(adapter.open_session_count(), 0);

    let refreshed = ts
        .service
        .refresh_status(&record.config.instance_id, None)
        .await
        .expect("refresh");
    assert_eq!(refreshed.state, ProviderHealthState::Ready);
    assert!(adapter.probe_modes().contains(&ProbeMode::ActiveRefresh));
    assert_eq!(adapter.open_session_count(), 0);
    assert!(refreshed
        .models
        .iter()
        .any(|model| model.slug == "fresh-model"));
    assert!(refreshed
        .models
        .iter()
        .any(|model| model.slug == "gpt-6-astra"));
}

#[tokio::test]
async fn failed_refresh_is_cached_as_error_snapshot_with_models_retained() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Claude));
    adapter.set_probe_error(agent_contracts::ProviderError::RuntimeUnavailable {
        message: "missing binary".to_string(),
    });
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts
        .service
        .create_instance(config("claude-work", DriverKind::Claude), None)
        .await
        .expect("create");
    let snapshot = ts
        .service
        .refresh_status(&record.config.instance_id, None)
        .await
        .expect("refresh");
    assert_eq!(snapshot.state, ProviderHealthState::Error);
    assert_eq!(snapshot.error_code.as_deref(), Some("runtime_unavailable"));
    assert!(!snapshot.models.is_empty());
    assert!(snapshot.models_retained);
}

#[tokio::test]
async fn runtime_discovery_install_and_uninstall_guard() {
    use sha2::{Digest, Sha256};

    let dir = tempfile::tempdir().expect("temp dir");
    let binary = dir.path().join("codex");
    std::fs::write(&binary, b"fake").expect("binary");
    let paths = ControlPlanePaths::rooted_at(dir.path().join("home"));
    let anchors = sandbox_anchors(dir.path());
    let service = ProviderService::open(ProviderServiceOptions {
        paths: Some(paths.clone()),
        anchors: Some(anchors.clone()),
        runtime_probe: Some(Arc::new(FixedProbe {
            path: binary.clone(),
        })),
        manifest_cache_path: Some(dir.path().join("manifest.json")),
        ..ProviderServiceOptions::default()
    })
    .await
    .expect("service");

    let discovered = service
        .discover_runtime(&DriverKind::Codex)
        .await
        .expect("discover")
        .expect("present");
    assert_eq!(discovered.source, RuntimeSource::SystemPath);

    let payload = b"#!/bin/sh\necho fake-agent\n".to_vec();
    let digest = hex(&Sha256::digest(&payload));
    let server = crate::test_support::MockRegistryServer::start({
        let payload = payload.clone();
        move |_| crate::test_support::MockRegistryReply::document(payload.clone(), "\"a\"")
    })
    .await;
    let installed = service
        .install_binary_runtime(
            &DriverKind::Codex,
            BinaryArchiveInstall {
                archive_url: server.url("codex"),
                sha256: Some(digest),
                size: Some(payload.len() as u64),
                command: "codex".to_string(),
                version: "9.9.9".to_string(),
                args: Vec::new(),
                env: Default::default(),
            },
            None,
        )
        .await
        .expect("install");
    assert_eq!(installed.source, RuntimeSource::Managed);
    assert_eq!(installed.form, Some(RuntimeForm::BinaryArchive));
    assert_eq!(installed.version.as_deref(), Some("9.9.9"));
    let managed_dir = service
        .anchors()
        .expand(installed.managed_dir.as_deref().expect("managed dir"));
    assert!(managed_dir.is_dir());

    let record = service
        .create_instance(config("codex-work", DriverKind::Codex), None)
        .await
        .expect("create");
    let error = service
        .uninstall_runtime(&DriverKind::Codex)
        .await
        .expect_err("in use");
    assert!(matches!(error, ProviderServiceError::RuntimeInUse { .. }));

    service
        .delete_instance(&record.config.instance_id)
        .await
        .expect("delete");
    service
        .uninstall_runtime(&DriverKind::Codex)
        .await
        .expect("uninstall");
    assert!(!managed_dir.exists());
    assert!(service
        .runtime_for(&DriverKind::Codex)
        .await
        .expect("runtime")
        .is_none());
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[tokio::test]
async fn cockpit_preview_apply_is_idempotent_and_materializes_credentials() {
    let ts = TestService::new().await;
    let state_dir = ts.dir.path().join("t3-userdata");
    write_json(
        &state_dir.join("settings.json"),
        json!({
            "providerInstances": {
                "codex": {
                    "driver": "codex",
                    "displayName": "Codex imported",
                    "config": { "authMethod": "oauth", "homePath": ts.anchors.home.join(".codex").to_string_lossy() }
                }
            }
        }),
    );
    let cockpit = ts.dir.path().join("cockpit");
    write_json(
        &cockpit.join("claude_accounts.json"),
        json!({"accounts":[{"id":"claude_acc","email":"claude@example.com"}]}),
    );
    write_json(
        &cockpit.join("claude_accounts/claude_acc.json"),
        json!({"id":"claude_acc","email":"claude@example.com","token":"secret"}),
    );
    let sources = CockpitImportPaths::new(Some(cockpit), Some(state_dir));

    let preview = ts
        .service
        .preview_cockpit_import(sources.clone())
        .await
        .expect("preview");
    assert_eq!(preview.new_count, 2);
    assert_eq!(preview.conflict_count, 0);

    let report = ts
        .service
        .apply_cockpit_import(sources.clone())
        .await
        .expect("apply");
    assert_eq!(report.imported.len(), 2);
    assert!(report.failed.is_empty());

    let codex = ts
        .service
        .get_instance(&ProviderInstanceId::parse("codex").expect("id"))
        .await
        .expect("codex");
    assert_eq!(
        codex
            .config
            .shared_home_dir
            .as_ref()
            .map(|path| path.as_str()),
        Some("~/.codex")
    );
    assert!(ts.paths.credentials_dir.join("claude_acc.json").is_file());

    let second = ts
        .service
        .apply_cockpit_import(sources)
        .await
        .expect("apply again");
    assert!(second.imported.is_empty());
    assert_eq!(second.skipped, 2);
}

#[tokio::test]
async fn usage_aggregate_uses_cached_driver_usage() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    adapter.set_usage(usage_snapshot(vec![window(
        "secondary",
        UsageWindowKind::Weekly,
        25.0,
        Some(std::time::Duration::from_secs(3600)),
    )]));
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts
        .service
        .create_instance(config("codex-work", DriverKind::Codex), None)
        .await
        .expect("create");
    ts.service
        .probe_passive(&record.config.instance_id)
        .await
        .expect("probe");
    let aggregate = ts
        .service
        .usage_aggregate(Utc::now())
        .await
        .expect("aggregate");
    assert_eq!(aggregate.accounts.len(), 1);
    assert_eq!(aggregate.pools.len(), 1);
    assert_eq!(aggregate.pools[0].remaining_percent, 75);
}

#[tokio::test]
async fn quota_source_config_requires_http_endpoint_and_existing_instance() {
    let ts = TestService::new().await;
    let record = ts
        .service
        .create_instance(config("codex-work", DriverKind::Codex), None)
        .await
        .expect("create");
    assert!(ts
        .service
        .upsert_quota_source(&record.config.instance_id, "ftp://example.com", "")
        .await
        .is_err());
    let source = ts
        .service
        .upsert_quota_source(
            &record.config.instance_id,
            "http://127.0.0.1:9/quota",
            "Local",
        )
        .await
        .expect("source");
    assert_eq!(source.label, "Local");
    assert_eq!(
        ts.service.list_quota_sources().await.expect("list").len(),
        1
    );
    ts.service
        .delete_quota_source(&record.config.instance_id)
        .await
        .expect("delete");
    assert!(ts
        .service
        .list_quota_sources()
        .await
        .expect("list")
        .is_empty());
}

#[tokio::test]
async fn update_instance_custom_models_replaces_supplements_and_keeps_discovered() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    adapter.set_models(vec![model("native-a"), model("native-b")]);
    let ts = TestService::with_adapter(Some(adapter)).await;
    ts.create_instance("codex-work", DriverKind::Codex).await;
    let id = ProviderInstanceId::parse("codex-work").expect("id");
    // Prime the cache so discovered models exist before any supplement is added.
    ts.service.refresh_status(&id, None).await.expect("refresh");

    let snapshot = ts
        .service
        .update_instance_custom_models(&id, vec![model("custom-x")])
        .await
        .expect("update custom models");
    assert!(
        snapshot
            .models
            .iter()
            .any(|entry| entry.slug == "native-a" && !entry.is_custom),
        "discovered models must be preserved"
    );
    let custom = snapshot
        .models
        .iter()
        .find(|entry| entry.slug == "custom-x")
        .expect("custom supplement persisted");
    assert!(custom.is_custom);

    // A second save replaces (not accumulates) the previous supplement set.
    let snapshot = ts
        .service
        .update_instance_custom_models(&id, vec![model("custom-y")])
        .await
        .expect("replace custom models");
    assert!(snapshot.models.iter().any(|entry| entry.slug == "custom-y"));
    assert!(!snapshot.models.iter().any(|entry| entry.slug == "custom-x"));

    // The write is visible to the passive reader without a new probe.
    let hydrated = ts.service.status_snapshot(&id).await.expect("hydrate");
    assert!(hydrated.models.iter().any(|entry| entry.slug == "custom-y"));
}

#[tokio::test]
async fn bridge_is_constructible_from_service() {
    let ts = TestService::new().await;
    let service = Arc::new(ts.service.clone());
    let bridge = service.execution_bridge();
    assert!(bridge.list_available_targets().is_empty());
    let _ = SystemRuntimeProbe;
    let _ = execution_request(
        agent_contracts::AgentExecutionTarget::for_instance(
            ProviderInstanceId::parse("missing").expect("id"),
        ),
        "prompt",
    );
}

#[tokio::test]
async fn effective_instance_config_attaches_managed_runtime_binary_without_persisting() {
    let ts = TestService::new().await;
    let fake_bin = ts
        .dir
        .path()
        .join("data/managed-runtimes/kiro/versions/1.0.0/bin/kiro");
    std::fs::create_dir_all(fake_bin.parent().expect("parent")).expect("mkdir");
    std::fs::write(&fake_bin, b"#!/bin/sh\nexit 0\n").expect("write");

    let portable_bin = ts.anchors.fold(&fake_bin);
    ts.service
        .repository()
        .upsert_runtime(&crate::domain::ProviderRuntimeRecord {
            driver: DriverKind::Custom("kiro".to_string()),
            source: RuntimeSource::Managed,
            form: Some(RuntimeForm::BinaryArchive),
            binary_path: Some(portable_bin),
            managed_dir: Some(ts.anchors.fold(fake_bin.parent().expect("parent"))),
            version: Some("1.0.0".to_string()),
            launch_args: vec!["acp".to_string()],
            env: Default::default(),
            updated_at: Utc::now(),
        })
        .await
        .expect("upsert runtime");

    let mut cfg = config("kiro-work", DriverKind::GenericAcp);
    cfg.driver_config = Some(json!({ "agent": "kiro" }));
    let record = ts.service.create_instance(cfg, None).await.expect("create");

    let effective = ts
        .service
        .effective_instance_config(&record)
        .await
        .expect("effective config");
    assert_eq!(
        effective
            .binary_override_path
            .as_ref()
            .map(|path| path.as_str()),
        Some(fake_bin.to_string_lossy().as_ref())
    );
    assert_eq!(effective.launch_args, vec!["acp".to_string()]);

    let persisted = ts
        .service
        .get_instance(record.instance_id())
        .await
        .expect("persisted");
    assert!(persisted.config.binary_override_path.is_none());
    assert!(persisted.config.launch_args.is_empty());
}

#[tokio::test]
async fn effective_instance_config_merges_the_runtime_environment_below_the_instance_overrides() {
    let ts = TestService::new().await;
    ts.service
        .repository()
        .upsert_runtime(&crate::domain::ProviderRuntimeRecord {
            driver: DriverKind::Custom("kiro".to_string()),
            source: RuntimeSource::Managed,
            form: Some(RuntimeForm::Npx),
            binary_path: Some(ts.anchors.fold(Path::new("/tmp/kiro-runner"))),
            managed_dir: None,
            version: Some("1.0.0".to_string()),
            launch_args: vec!["acp".to_string()],
            env: std::collections::BTreeMap::from([
                ("npm_config_prefix".to_string(), "/runner".to_string()),
                ("KIRO_HOME".to_string(), "/runner/home".to_string()),
            ]),
            updated_at: Utc::now(),
        })
        .await
        .expect("upsert runtime");

    let mut cfg = config("kiro-work", DriverKind::GenericAcp);
    cfg.driver_config = Some(json!({ "agent": "kiro" }));
    cfg.env_overrides.push(agent_contracts::ProviderEnvVar {
        name: "KIRO_HOME".to_string(),
        value: "/instance/home".to_string(),
        sensitive: false,
        secret_ref: None,
    });
    let record = ts.service.create_instance(cfg, None).await.expect("create");

    let effective = ts
        .service
        .effective_instance_config(&record)
        .await
        .expect("effective config");
    let value_of = |name: &str| {
        effective
            .env_overrides
            .iter()
            .find(|variable| variable.name == name)
            .map(|variable| variable.value.clone())
    };
    assert_eq!(value_of("npm_config_prefix").as_deref(), Some("/runner"));
    assert_eq!(
        value_of("KIRO_HOME").as_deref(),
        Some("/instance/home"),
        "an instance override always beats the ledger default"
    );
}

#[tokio::test]
async fn service_owns_registry_source_validation_save_and_reset() {
    let ts = TestService::new().await;
    let err = ts
        .service
        .set_acp_market_registry_source("http://insecure.example/registry.json")
        .await
        .expect_err("http must be rejected");
    assert!(matches!(err, ProviderServiceError::Invalid { .. }));

    let saved = ts
        .service
        .set_acp_market_registry_source("https://mirror.example.com/registry.json")
        .await
        .expect("save https source");
    assert_eq!(saved.source, "https://mirror.example.com/registry.json");
    assert_eq!(
        saved.origin,
        crate::acp_market::AcpRegistrySourceOrigin::Database
    );

    let read = ts
        .service
        .acp_market_registry_source()
        .await
        .expect("read source");
    assert_eq!(read, saved);

    let reset = ts
        .service
        .reset_acp_market_registry_source()
        .await
        .expect("reset source");
    assert_eq!(reset.source, crate::acp_market::ACP_REGISTRY_SOURCE);
    assert_eq!(
        reset.origin,
        crate::acp_market::AcpRegistrySourceOrigin::Default
    );
}
