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
        "bundled manifest models must survive write-back: {merged:?}"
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
