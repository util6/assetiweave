//! Refresh write-back tests for the dynamic model cache.
//!
//! Everything here asserts through the highest public seams (`ProviderService`
//! refresh/hydrate entry points plus the fake adapter's call ledger), never
//! against private cache internals.

use std::{sync::Arc, time::Duration};

use agent_contracts::{
    DriverKind, ModelDescriptor, ProviderError, ProviderHealthState, ProviderOptionChoice,
    ProviderOptionDescriptor,
};

use crate::test_support::{model, FakeAdapter, TestService};

fn custom_model(slug: &str) -> ModelDescriptor {
    let mut descriptor = model(slug);
    descriptor.is_custom = true;
    descriptor
}

fn slugs(snapshot: &agent_contracts::ProviderStatusSnapshot) -> Vec<&str> {
    snapshot
        .models
        .iter()
        .map(|model| model.slug.as_str())
        .collect()
}

#[tokio::test]
async fn refresh_merges_discovered_manifest_and_custom_models_by_slug() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    // Probe snapshot carries the instance's custom supplement.
    adapter.set_models(vec![custom_model("team-custom")]);
    // Discovery carries one dynamic-only model plus one that the manifest also knows.
    adapter.set_discovered_models(vec![model("dynamic-model"), model("gpt-6-astra")]);
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts.create_instance("codex-work", DriverKind::Codex).await;

    let snapshot = ts
        .service
        .refresh_status(&record.config.instance_id, None)
        .await
        .expect("refresh");

    let merged = slugs(&snapshot);
    assert!(
        merged.contains(&"dynamic-model"),
        "dynamic discovery must survive write-back: {merged:?}"
    );
    assert!(
        merged.contains(&"team-custom"),
        "instance custom supplements must survive write-back: {merged:?}"
    );
    assert!(
        merged.contains(&"gpt-6-astra"),
        "manifest-enriched discovered model must survive write-back: {merged:?}"
    );
    assert!(
        !merged.contains(&"gpt-6-sol"),
        "unprobed static manifest entries must never be injected: {merged:?}"
    );
    let enriched = snapshot
        .models
        .iter()
        .find(|model| model.slug == "gpt-6-astra")
        .expect("gpt-6-astra present");
    assert!(
        enriched.context_window.is_some(),
        "manifest metadata must enrich matching probed slug"
    );
    assert_eq!(
        merged.iter().filter(|slug| **slug == "gpt-6-astra").count(),
        1,
        "duplicate slugs are merged once: {merged:?}"
    );
    assert!(!snapshot.models_retained);
    assert!(snapshot.error_code.is_none());
}

#[tokio::test]
async fn discovery_failure_retains_last_valid_catalog_and_records_error_summary() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    adapter.set_models(Vec::new());
    adapter.set_discovered_models(vec![model("dynamic-model")]);
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts.create_instance("codex-work", DriverKind::Codex).await;

    ts.service
        .refresh_status(&record.config.instance_id, None)
        .await
        .expect("first refresh");

    adapter.set_discover_error(ProviderError::Protocol {
        operation: "initialize".to_string(),
        message: "handshake failed".to_string(),
        retryable: false,
    });
    let degraded = ts
        .service
        .refresh_status(&record.config.instance_id, None)
        .await
        .expect("refresh stays Ok");

    assert_eq!(degraded.state, ProviderHealthState::Ready);
    assert!(
        slugs(&degraded).contains(&"dynamic-model"),
        "the last valid catalog must be retained: {:?}",
        slugs(&degraded)
    );
    assert!(degraded.models_retained);
    assert_eq!(degraded.error_code.as_deref(), Some("protocol_error"));
    assert!(
        degraded
            .message
            .as_deref()
            .unwrap_or_default()
            .contains("handshake failed"),
        "error summary should describe the discovery failure: {:?}",
        degraded.message
    );
}

#[tokio::test]
async fn empty_discovery_does_not_overwrite_the_retained_catalog() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    adapter.set_models(Vec::new());
    adapter.set_discovered_models(vec![model("dynamic-model")]);
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts.create_instance("codex-work", DriverKind::Codex).await;

    ts.service
        .refresh_status(&record.config.instance_id, None)
        .await
        .expect("first refresh");

    adapter.set_discover_empty();
    let degraded = ts
        .service
        .refresh_status(&record.config.instance_id, None)
        .await
        .expect("refresh stays Ok");

    assert!(
        slugs(&degraded).contains(&"dynamic-model"),
        "an empty discovery must not wipe the cached catalog: {:?}",
        slugs(&degraded)
    );
    assert!(degraded.models_retained);
    assert_eq!(degraded.error_code.as_deref(), Some("protocol_error"));
    assert!(
        degraded
            .message
            .as_deref()
            .unwrap_or_default()
            .contains("no models"),
        "error summary should flag the empty catalog: {:?}",
        degraded.message
    );
}

#[tokio::test]
async fn probe_failure_keeps_previously_discovered_models() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    adapter.set_models(Vec::new());
    adapter.set_discovered_models(vec![model("dynamic-model")]);
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts.create_instance("codex-work", DriverKind::Codex).await;

    ts.service
        .refresh_status(&record.config.instance_id, None)
        .await
        .expect("first refresh");

    adapter.set_probe_error(ProviderError::RuntimeUnavailable {
        message: "missing binary".to_string(),
    });
    let failed = ts
        .service
        .refresh_status(&record.config.instance_id, None)
        .await
        .expect("refresh");

    assert_eq!(failed.state, ProviderHealthState::Error);
    assert_eq!(failed.error_code.as_deref(), Some("runtime_unavailable"));
    assert!(
        slugs(&failed).contains(&"dynamic-model"),
        "a failed handshake must retain the last discovered models: {:?}",
        slugs(&failed)
    );
    assert!(failed.models_retained);
}

#[tokio::test]
async fn concurrent_refreshes_coalesce_into_a_single_discovery() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    adapter.set_models(Vec::new());
    adapter.set_discovered_models(vec![model("dynamic-model")]);
    adapter.set_discover_delay(Duration::from_millis(300));
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts.create_instance("codex-work", DriverKind::Codex).await;
    let instance_id = record.config.instance_id.clone().clone();
    let service = &ts.service;

    let (first, second, third) = tokio::join!(
        service.refresh_status(&instance_id, None),
        service.refresh_status(&instance_id, None),
        service.refresh_status(&instance_id, None),
    );

    assert!(first.is_ok() && second.is_ok() && third.is_ok());
    assert_eq!(
        adapter.discovery_count(),
        1,
        "three concurrent refreshes must coalesce into one discovery"
    );
    for result in [first, second, third] {
        let snapshot = result.expect("coalesced refresh snapshot");
        assert!(
            slugs(&snapshot).contains(&"dynamic-model"),
            "every coalesced caller must receive the freshly refreshed catalog: {:?}",
            slugs(&snapshot)
        );
    }
}

#[tokio::test]
async fn passive_hydrate_preserves_discovered_options_for_matching_manifest_slug() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    adapter.set_models(Vec::new());
    let mut dynamic = model("gpt-6-astra");
    dynamic.name = "GPT-6 Astra (Discovered)".to_string();
    dynamic.option_descriptors = vec![ProviderOptionDescriptor::Select {
        id: "effort".to_string(),
        label: "Effort".to_string(),
        description: None,
        options: vec![ProviderOptionChoice {
            id: "xhigh".to_string(),
            label: "Extra High".to_string(),
            description: None,
            is_default: true,
        }],
        current_value: Some("xhigh".to_string()),
        role: Some("reasoning".to_string()),
    }];
    adapter.set_discovered_models(vec![dynamic]);

    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts.create_instance("codex-work", DriverKind::Codex).await;

    ts.service
        .refresh_status(&record.config.instance_id, None)
        .await
        .expect("refresh");

    let hydrated = ts
        .service
        .status_snapshot(&record.config.instance_id)
        .await
        .expect("passive hydrate");
    let matching = hydrated
        .models
        .iter()
        .find(|candidate| candidate.slug == "gpt-6-astra")
        .expect("matching manifest slug present");
    assert_eq!(matching.name, "GPT-6 Astra (Discovered)");
    assert_eq!(matching.option_descriptors.len(), 1);
    match &matching.option_descriptors[0] {
        ProviderOptionDescriptor::Select { current_value, .. } => {
            assert_eq!(current_value.as_deref(), Some("xhigh"));
        }
        other => panic!("unexpected option descriptor: {other:?}"),
    }
}

#[tokio::test]
async fn passive_read_reuses_cached_models_without_discovering() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    adapter.set_models(vec![custom_model("team-custom")]);
    adapter.set_discovered_models(vec![model("dynamic-model")]);
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts.create_instance("codex-work", DriverKind::Codex).await;
    let instance_id = record.config.instance_id.clone().clone();

    ts.service
        .refresh_status(&instance_id, None)
        .await
        .expect("refresh");
    let discoveries_after_refresh = adapter.discovery_count();

    let listed = ts.service.list_status_snapshots().await.expect("list");
    let single = ts
        .service
        .status_snapshot(&instance_id)
        .await
        .expect("snap");

    assert_eq!(
        adapter.discovery_count(),
        discoveries_after_refresh,
        "opening the page must never trigger discovery"
    );
    assert_eq!(adapter.open_session_count(), 0);
    assert_eq!(
        adapter.probe_modes(),
        vec![agent_contracts::ProbeMode::ActiveRefresh],
        "passive reads must not re-probe the adapter"
    );
    for snapshot in [&listed[0], &single] {
        assert!(
            slugs(snapshot).contains(&"dynamic-model"),
            "passive read must project the cached dynamic catalog: {:?}",
            slugs(snapshot)
        );
        assert!(
            slugs(snapshot).contains(&"team-custom"),
            "passive read must keep the instance custom supplements: {:?}",
            slugs(snapshot)
        );
    }
}

#[tokio::test]
async fn probe_passive_and_active_preserve_custom_supplements() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    adapter.set_models(vec![custom_model("team-custom")]);
    adapter.set_discovered_models(vec![model("dynamic-model")]);
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts.create_instance("codex-work", DriverKind::Codex).await;
    let instance_id = record.config.instance_id.clone();

    ts.service
        .refresh_status(&instance_id, None)
        .await
        .expect("initial refresh writes dynamic + custom");

    // Simulate a subsequent passive/active probe whose adapter response has no models.
    adapter.set_models(Vec::new());
    let passive = ts
        .service
        .probe_passive(&instance_id)
        .await
        .expect("passive probe");
    assert!(
        slugs(&passive).contains(&"team-custom"),
        "passive probe must retain custom supplements: {:?}",
        slugs(&passive)
    );
    assert!(
        slugs(&passive).contains(&"dynamic-model"),
        "passive probe must retain previously discovered models when probe returns empty: {:?}",
        slugs(&passive)
    );

    let active = ts
        .service
        .probe_active(&instance_id)
        .await
        .expect("active probe");
    assert!(
        slugs(&active).contains(&"team-custom"),
        "active probe must retain custom supplements: {:?}",
        slugs(&active)
    );
    assert_eq!(
        adapter.probe_modes(),
        vec![
            agent_contracts::ProbeMode::ActiveRefresh,
            agent_contracts::ProbeMode::Passive,
            agent_contracts::ProbeMode::ActiveRefresh,
        ]
    );
}

// ---- capability truth: version-bound cache -------------------------------

fn runtime_record(driver: DriverKind, version: &str) -> crate::domain::ProviderRuntimeRecord {
    crate::domain::ProviderRuntimeRecord {
        driver,
        source: crate::domain::RuntimeSource::SystemPath,
        form: None,
        binary_path: Some("/usr/local/bin/agent".to_string()),
        managed_dir: None,
        version: Some(version.to_string()),
        launch_args: Vec::new(),
        env: Default::default(),
        updated_at: chrono::Utc::now(),
    }
}

fn confirmed_snapshot(
    instance_id: &agent_contracts::ProviderInstanceId,
    driver: DriverKind,
    probed_version: &str,
) -> agent_contracts::ProviderStatusSnapshot {
    agent_contracts::ProviderStatusSnapshot {
        instance_id: instance_id.clone(),
        driver,
        display_name: None,
        enabled: true,
        installed: true,
        available: true,
        state: ProviderHealthState::Ready,
        auth_status: agent_contracts::ProviderAuthStatus::Authenticated,
        account_identifier: None,
        version: Some(probed_version.to_string()),
        probed_version: Some(probed_version.to_string()),
        capabilities: agent_contracts::ProviderCapabilities {
            probe_state: agent_contracts::CapabilityProbeState::Confirmed,
            supports_text_generation: true,
            // A negative verdict: this agent could not run a traceless single turn.
            supports_ephemeral_session: false,
            ..agent_contracts::ProviderCapabilities::default()
        },
        models: Vec::new(),
        models_retained: false,
        usage_limits: None,
        checked_at: chrono::Utc::now(),
        error_code: None,
        message: None,
    }
}

#[tokio::test]
async fn an_upgraded_binary_marks_the_cached_capability_truth_for_revalidation() {
    let ts = TestService::new().await;
    let record = ts.create_instance("codex-work", DriverKind::Codex).await;
    ts.service
        .repository
        .upsert_status(&confirmed_snapshot(
            &record.config.instance_id,
            DriverKind::Codex,
            "1.0.0",
        ))
        .await
        .expect("seed status");
    ts.service
        .repository
        .upsert_runtime(&runtime_record(DriverKind::Codex, "2.0.0"))
        .await
        .expect("seed runtime");

    let snapshot = ts
        .service
        .status_snapshot(&record.config.instance_id)
        .await
        .expect("snapshot");

    assert_eq!(
        snapshot.capabilities.probe_state,
        agent_contracts::CapabilityProbeState::VersionChangedNeedsRevalidation,
        "an old negative verdict must not survive a binary upgrade"
    );
    let admission = agent_contracts::admission_for_purpose(
        agent_contracts::AgentExecutionPurpose::Translation,
        &snapshot.capabilities,
    );
    assert!(!admission.allowed);
    assert!(
        admission.unconfirmed,
        "the refusal reason must be「needs revalidation」, not a fabricated missing item"
    );
}

#[tokio::test]
async fn an_unchanged_binary_keeps_the_capability_truth_confirmed() {
    let ts = TestService::new().await;
    let record = ts.create_instance("codex-work", DriverKind::Codex).await;
    ts.service
        .repository
        .upsert_status(&confirmed_snapshot(
            &record.config.instance_id,
            DriverKind::Codex,
            "1.0.0",
        ))
        .await
        .expect("seed status");
    ts.service
        .repository
        .upsert_runtime(&runtime_record(DriverKind::Codex, "1.0.0"))
        .await
        .expect("seed runtime");

    let snapshot = ts
        .service
        .status_snapshot(&record.config.instance_id)
        .await
        .expect("snapshot");

    assert_eq!(
        snapshot.capabilities.probe_state,
        agent_contracts::CapabilityProbeState::Confirmed
    );
    assert_eq!(snapshot.probed_version.as_deref(), Some("1.0.0"));
}

#[tokio::test]
async fn a_passive_probe_never_erases_confirmed_capability_truth() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    // The scenario under test: a background health check that does not shake hands.
    adapter.set_capability_probe_state(agent_contracts::CapabilityProbeState::Unprobed);
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts.create_instance("codex-work", DriverKind::Codex).await;
    ts.service
        .repository
        .upsert_status(&confirmed_snapshot(
            &record.config.instance_id,
            DriverKind::Codex,
            "1.0.0",
        ))
        .await
        .expect("seed status");
    ts.service
        .repository
        .upsert_runtime(&runtime_record(DriverKind::Codex, "1.0.0"))
        .await
        .expect("seed runtime");

    let snapshot = ts
        .service
        .probe_passive(&record.config.instance_id)
        .await
        .expect("passive probe");

    assert_eq!(
        snapshot.capabilities.probe_state,
        agent_contracts::CapabilityProbeState::Confirmed,
        "a background health check must not downgrade confirmed truth back to unprobed"
    );
    assert_eq!(snapshot.probed_version.as_deref(), Some("1.0.0"));
}

#[tokio::test]
async fn a_passive_probe_persists_the_revalidation_flag_after_an_upgrade() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    // The scenario under test: a background health check that does not shake hands.
    adapter.set_capability_probe_state(agent_contracts::CapabilityProbeState::Unprobed);
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts.create_instance("codex-work", DriverKind::Codex).await;
    ts.service
        .repository
        .upsert_status(&confirmed_snapshot(
            &record.config.instance_id,
            DriverKind::Codex,
            "1.0.0",
        ))
        .await
        .expect("seed status");
    ts.service
        .repository
        .upsert_runtime(&runtime_record(DriverKind::Codex, "2.0.0"))
        .await
        .expect("seed runtime");

    ts.service
        .probe_passive(&record.config.instance_id)
        .await
        .expect("passive probe");

    let persisted = ts
        .service
        .cached_status(&record.config.instance_id)
        .await
        .expect("read back")
        .expect("row exists");
    assert_eq!(
        persisted.capabilities.probe_state,
        agent_contracts::CapabilityProbeState::VersionChangedNeedsRevalidation,
        "the flag must be written back so the providers domain refreshes"
    );
}

/// A freshly installed marketplace runtime or a freshly registered custom ACP instance must be
/// able to light up its capability matrix through the **zero-session** `initialize` handshake
/// (#405 AC3): no session may be created, and the confirmed truth plus `probed_version` must
/// survive a later read.
#[tokio::test]
async fn a_newly_registered_instance_lights_up_capabilities_without_creating_a_session() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::GenericAcp));
    adapter.set_capability_probe_state(agent_contracts::CapabilityProbeState::Unprobed);
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts
        .create_instance("acp-fresh", DriverKind::GenericAcp)
        .await;

    let snapshot = ts
        .service
        .handshake_capabilities(&record.config.instance_id)
        .await
        .expect("lightweight handshake");

    assert_eq!(adapter.capability_handshakes(), 1);
    assert_eq!(
        adapter.open_session_count(),
        0,
        "the lightweight handshake must never create a session"
    );
    assert_eq!(
        snapshot.capabilities.probe_state,
        agent_contracts::CapabilityProbeState::Confirmed
    );
    assert_eq!(snapshot.probed_version.as_deref(), Some("9.9.9"));

    // The write-back must survive a later read, not just the returned value.
    let reread = ts
        .service
        .cached_status(&record.config.instance_id)
        .await
        .expect("cached status")
        .expect("a persisted snapshot");
    assert_eq!(
        reread.capabilities.probe_state,
        agent_contracts::CapabilityProbeState::Confirmed
    );
    assert_eq!(reread.probed_version.as_deref(), Some("9.9.9"));
}

/// A handshake that cannot reach the agent must not erase what is already known, and must not
/// be reported as a confirmed snapshot.
#[tokio::test]
async fn a_failed_handshake_leaves_the_previous_snapshot_untouched() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::GenericAcp));
    adapter.set_capability_probe_state(agent_contracts::CapabilityProbeState::Unprobed);
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts
        .create_instance("acp-broken", DriverKind::GenericAcp)
        .await;
    ts.service
        .probe_passive(&record.config.instance_id)
        .await
        .expect("passive probe");

    adapter.set_probe_error(ProviderError::RuntimeUnavailable {
        message: "agent is not installed".to_string(),
    });
    let error = ts
        .service
        .handshake_capabilities(&record.config.instance_id)
        .await
        .expect_err("a broken agent must fail the handshake");
    assert!(error.to_string().contains("not installed"), "{error}");

    let reread = ts
        .service
        .cached_status(&record.config.instance_id)
        .await
        .expect("cached status")
        .expect("a persisted snapshot");
    assert!(
        !reread.capabilities.probe_state.is_confirmed(),
        "a failed handshake must never confirm anything"
    );
}

#[tokio::test]
async fn unprobed_snapshot_never_exposes_non_custom_models_on_hydrate() {
    let ts = TestService::new().await;
    let record = ts
        .create_instance("codex-unprobed", DriverKind::Codex)
        .await;
    let mut snapshot = confirmed_snapshot(&record.config.instance_id, DriverKind::Codex, "1.0.0");
    snapshot.capabilities.probe_state = agent_contracts::CapabilityProbeState::Unprobed;
    snapshot.models = vec![model("stale-static-model"), custom_model("user-custom")];
    snapshot.models_retained = true;
    ts.service
        .repository
        .upsert_status(&snapshot)
        .await
        .expect("seed unprobed snapshot");

    let hydrated = ts
        .service
        .status_snapshot(&record.config.instance_id)
        .await
        .expect("hydrate");
    assert_eq!(slugs(&hydrated), vec!["user-custom"]);
    assert!(!hydrated.models_retained);
}

#[tokio::test]
async fn refresh_skips_redundant_discover_models_when_active_probe_returned_models() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    adapter.set_models(vec![model("live-from-probe")]);
    adapter.set_discovered_models(vec![model("should-not-be-called")]);
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts.create_instance("codex-work", DriverKind::Codex).await;

    let snapshot = ts
        .service
        .refresh_status(&record.config.instance_id, None)
        .await
        .expect("refresh");

    assert_eq!(adapter.discovery_count(), 0);
    assert_eq!(slugs(&snapshot), vec!["live-from-probe"]);
    assert!(!snapshot.models_retained);
}

#[tokio::test]
async fn refresh_short_circuits_when_active_probe_returns_error_snapshot() {
    struct ErrorSnapshotAdapter {
        discover_calls: std::sync::atomic::AtomicUsize,
        usage_calls: std::sync::atomic::AtomicUsize,
        return_error: std::sync::atomic::AtomicBool,
    }

    #[async_trait::async_trait]
    impl agent_contracts::ProviderAdapter for ErrorSnapshotAdapter {
        fn driver_kind(&self) -> DriverKind {
            DriverKind::Codex
        }

        async fn capabilities(
            &self,
            _config: &agent_contracts::ProviderInstanceConfig,
        ) -> Result<agent_contracts::ProviderCapabilities, ProviderError> {
            Ok(agent_contracts::ProviderCapabilities::default())
        }

        async fn probe_status(
            &self,
            config: &agent_contracts::ProviderInstanceConfig,
            _mode: agent_contracts::ProbeMode,
        ) -> Result<agent_contracts::ProviderStatusSnapshot, ProviderError> {
            let err = self.return_error.load(std::sync::atomic::Ordering::SeqCst);
            Ok(agent_contracts::ProviderStatusSnapshot {
                instance_id: config.instance_id.clone(),
                driver: DriverKind::Codex,
                display_name: config.display_name.clone(),
                enabled: true,
                installed: true,
                available: !err,
                state: if err {
                    ProviderHealthState::Error
                } else {
                    ProviderHealthState::Ready
                },
                auth_status: if err {
                    agent_contracts::ProviderAuthStatus::Unauthenticated
                } else {
                    agent_contracts::ProviderAuthStatus::Authenticated
                },
                account_identifier: None,
                version: Some("1.0.0".to_string()),
                probed_version: Some("1.0.0".to_string()),
                capabilities: agent_contracts::ProviderCapabilities {
                    probe_state: if err {
                        agent_contracts::CapabilityProbeState::Unprobed
                    } else {
                        agent_contracts::CapabilityProbeState::Confirmed
                    },
                    ..agent_contracts::ProviderCapabilities::default()
                },
                models: if err {
                    Vec::new()
                } else {
                    vec![model("live-model")]
                },
                models_retained: false,
                usage_limits: None,
                checked_at: chrono::Utc::now(),
                error_code: err.then(|| "auth_required".to_string()),
                message: err.then(|| "Authentication required".to_string()),
            })
        }

        async fn discover_models(
            &self,
            _config: &agent_contracts::ProviderInstanceConfig,
        ) -> Result<Vec<ModelDescriptor>, ProviderError> {
            self.discover_calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(vec![model("must-not-run")])
        }

        async fn read_usage_limits(
            &self,
            _config: &agent_contracts::ProviderInstanceConfig,
            _permit: agent_contracts::UsageReadPermit,
        ) -> Result<Option<agent_contracts::UsageLimitsSnapshot>, ProviderError> {
            self.usage_calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(None)
        }

        async fn open_session(
            &self,
            _input: agent_contracts::OpenSessionRequest,
        ) -> Result<Box<dyn agent_contracts::ProviderSession>, ProviderError> {
            Err(ProviderError::UnsupportedCapability {
                capability: "session".to_string(),
                message: "unused".to_string(),
            })
        }
    }

    let adapter = Arc::new(ErrorSnapshotAdapter {
        discover_calls: std::sync::atomic::AtomicUsize::new(0),
        usage_calls: std::sync::atomic::AtomicUsize::new(0),
        return_error: std::sync::atomic::AtomicBool::new(false),
    });
    let ts = TestService::new().await;
    ts.service.register_adapter(adapter.clone());
    let record = ts.create_instance("codex-err", DriverKind::Codex).await;

    ts.service
        .refresh_status(&record.config.instance_id, None)
        .await
        .expect("initial live refresh");
    adapter
        .return_error
        .store(true, std::sync::atomic::Ordering::SeqCst);

    let failed = ts
        .service
        .refresh_status(&record.config.instance_id, None)
        .await
        .expect("returns reconciled error snapshot");

    assert_eq!(
        adapter
            .discover_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        0
    );
    assert_eq!(
        adapter
            .usage_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );
    assert_eq!(failed.state, ProviderHealthState::Error);
    assert_eq!(failed.error_code.as_deref(), Some("auth_required"));
    assert_eq!(failed.message.as_deref(), Some("Authentication required"));
    assert_eq!(
        failed.auth_status,
        agent_contracts::ProviderAuthStatus::Unauthenticated
    );
    assert!(failed.models_retained);
    assert_eq!(slugs(&failed), vec!["live-model"]);

    let hydrated = ts
        .service
        .status_snapshot(&record.config.instance_id)
        .await
        .expect("hydrate after failed refresh");
    assert_eq!(hydrated.state, ProviderHealthState::Error);
    assert_eq!(hydrated.error_code.as_deref(), Some("auth_required"));
    assert!(hydrated.models_retained);
    assert_eq!(slugs(&hydrated), vec!["live-model"]);
}
