//! 视图与失败路径测试共用的领域样本构造器（`#[cfg(test)]`）。

use agent_contracts::{
    DriverKind, ModelDescriptor, ProviderAuthStatus, ProviderCapabilities, ProviderHealthState,
    ProviderInstanceConfig, ProviderInstanceId, ProviderStatusSnapshot,
};
use agent_providers::{
    AcpCatalogTier, AcpDistributionAvailability, AcpMarketCatalog, AcpMarketEntry,
    AcpMarketSourceState, ProviderInstanceRecord, ProviderRuntimeRecord, RuntimeForm,
    RuntimeSource,
};
use chrono::Utc;

pub fn instance(id: &str, driver: DriverKind, enabled: bool) -> ProviderInstanceRecord {
    let mut config =
        ProviderInstanceConfig::new(ProviderInstanceId::parse(id).expect("valid id"), driver);
    config.display_name = Some(id.to_string());
    config.enabled = enabled;
    ProviderInstanceRecord::new(config, Utc::now())
}

pub fn managed_runtime(
    driver: DriverKind,
    form: RuntimeForm,
    version: &str,
) -> ProviderRuntimeRecord {
    ProviderRuntimeRecord {
        driver,
        source: RuntimeSource::Managed,
        form: Some(form),
        binary_path: Some(format!("@local-data/runtimes/{version}/acp")),
        managed_dir: Some(format!("@local-data/runtimes/{version}")),
        version: Some(version.to_string()),
        launch_args: Vec::new(),
        env: Default::default(),
        updated_at: Utc::now(),
    }
}

pub fn snapshot(
    id: &str,
    driver: DriverKind,
    state: ProviderHealthState,
    enabled: bool,
) -> ProviderStatusSnapshot {
    ProviderStatusSnapshot {
        instance_id: ProviderInstanceId::parse(id).expect("valid id"),
        driver,
        display_name: Some(id.to_string()),
        enabled,
        installed: true,
        available: matches!(state, ProviderHealthState::Ready),
        state,
        auth_status: ProviderAuthStatus::Authenticated,
        account_identifier: Some("dev@example.test".to_string()),
        version: Some("1.0.0".to_string()),
        probed_version: None,
        probed_config_fingerprint: None,
        capabilities: ProviderCapabilities {
            supports_streaming: true,
            supports_text_generation: true,
            probe_state: if matches!(state, ProviderHealthState::Ready) {
                agent_contracts::CapabilityProbeState::Confirmed
            } else {
                agent_contracts::CapabilityProbeState::Unprobed
            },
            ..ProviderCapabilities::default()
        },
        models: vec![model("demo-model")],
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

pub fn model(slug: &str) -> ModelDescriptor {
    ModelDescriptor::simple(slug, format!("{slug} display"))
}

pub fn distribution(form: RuntimeForm, matched: bool) -> AcpDistributionAvailability {
    AcpDistributionAvailability {
        kind: form,
        platform: None,
        platform_matched: matched,
        available_platforms: if matched {
            vec!["darwin-aarch64".to_string()]
        } else {
            Vec::new()
        },
        package: if form == RuntimeForm::BinaryArchive {
            None
        } else {
            Some(format!("@demo/{form:?}"))
        },
        archive: if form == RuntimeForm::BinaryArchive {
            Some("https://127.0.0.1:9/demo.tgz".to_string())
        } else {
            None
        },
        command: if form == RuntimeForm::BinaryArchive {
            Some("acp".to_string())
        } else {
            None
        },
        sha256: None,
        size: None,
        args: Vec::new(),
        env: Default::default(),
    }
}

pub fn market_entry(id: &str, forms: Vec<AcpDistributionAvailability>) -> AcpMarketEntry {
    AcpMarketEntry {
        id: id.to_string(),
        name: format!("{id} display"),
        version: "1.2.0".to_string(),
        description: format!("{id} demo agent"),
        repository_url: None,
        website_url: None,
        authors: Vec::new(),
        license: None,
        license_url: None,
        icon_url: None,
        distributions: forms,
        catalog_tier: AcpCatalogTier::Registry,
        managed_install_supported: true,
        builtin_driver: None,
        install_guide_url: None,
        installed: false,
        managed: false,
        local_version: None,
        update: None,
    }
}

pub fn catalog(entries: Vec<AcpMarketEntry>, source: AcpMarketSourceState) -> AcpMarketCatalog {
    AcpMarketCatalog {
        source,
        fetched_at: Utc::now(),
        cached_at: None,
        entries,
        notice: None,
    }
}
