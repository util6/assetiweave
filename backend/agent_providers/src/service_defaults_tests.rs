use std::sync::Arc;

use agent_contracts::{
    DriverKind, ProviderInstanceConfig, ProviderInstanceId, StorageLayout, UsageLimitsSnapshot,
    UsageRefreshTrigger, UsageWindowKind,
};
use chrono::Utc;

use super::*;
use crate::test_support::{usage_snapshot, window, FakeAdapter, TestService};

fn make_config(id: &str, driver: DriverKind, layout: StorageLayout) -> ProviderInstanceConfig {
    let mut config =
        ProviderInstanceConfig::new(ProviderInstanceId::parse(id).expect("id"), driver);
    config.storage_layout = layout;
    config
}

fn probed_limits_with_plan(plan: &str) -> UsageLimitsSnapshot {
    let mut snapshot = usage_snapshot(vec![window(
        "five_hour",
        UsageWindowKind::Session,
        15.0,
        Some(std::time::Duration::from_secs(3_600)),
    )]);
    snapshot.plan_label = Some(plan.to_string());
    snapshot.checked_at = Utc::now();
    snapshot
}

#[tokio::test]
async fn set_driver_default_switches_active_default_without_mutating_native_primary() {
    let ts = TestService::new().await;
    let primary = ts
        .service
        .create_instance(
            make_config(
                "codex-native",
                DriverKind::Codex,
                StorageLayout::NativePrimary,
            ),
            None,
        )
        .await
        .expect("native");
    let work = ts
        .service
        .create_instance(
            make_config("codex-work", DriverKind::Codex, StorageLayout::AuthOverlay),
            None,
        )
        .await
        .expect("work");

    assert_eq!(
        ts.service
            .resolve_driver_default_instance_id(&DriverKind::Codex)
            .await
            .expect("resolve"),
        Some(primary.config.instance_id.clone())
    );

    ts.service
        .set_driver_default_instance(&DriverKind::Codex, &work.config.instance_id)
        .await
        .expect("set default");

    assert_eq!(
        ts.service
            .resolve_driver_default_instance_id(&DriverKind::Codex)
            .await
            .expect("resolve"),
        Some(work.config.instance_id.clone())
    );
    let defaults = ts
        .service
        .list_resolved_driver_defaults()
        .await
        .expect("list defaults");
    assert_eq!(
        defaults.get(&DriverKind::Codex),
        Some(&work.config.instance_id)
    );

    let reloaded_primary = ts
        .service
        .get_instance(&primary.config.instance_id)
        .await
        .expect("primary");
    assert_eq!(
        reloaded_primary.config.storage_layout,
        StorageLayout::NativePrimary
    );
    let reloaded_work = ts
        .service
        .get_instance(&work.config.instance_id)
        .await
        .expect("work");
    assert_eq!(
        reloaded_work.config.storage_layout,
        StorageLayout::AuthOverlay
    );
}

#[tokio::test]
async fn default_rejects_disabled_and_wrong_driver_and_falls_back_cleanly() {
    let ts = TestService::new().await;
    let primary = ts
        .service
        .create_instance(
            make_config(
                "codex-native",
                DriverKind::Codex,
                StorageLayout::NativePrimary,
            ),
            None,
        )
        .await
        .expect("native");
    let work = ts
        .service
        .create_instance(
            make_config("codex-work", DriverKind::Codex, StorageLayout::AuthOverlay),
            None,
        )
        .await
        .expect("work");
    let personal = ts
        .service
        .create_instance(
            make_config(
                "codex-personal",
                DriverKind::Codex,
                StorageLayout::AuthOverlay,
            ),
            None,
        )
        .await
        .expect("personal");
    let claude = ts
        .service
        .create_instance(
            make_config(
                "claude-work",
                DriverKind::Claude,
                StorageLayout::AuthOverlay,
            ),
            None,
        )
        .await
        .expect("claude");

    // Wrong driver rejected.
    let err = ts
        .service
        .set_driver_default_instance(&DriverKind::Codex, &claude.config.instance_id)
        .await
        .expect_err("wrong driver");
    assert!(matches!(err, ProviderServiceError::Invalid { .. }));

    // Disabled instance rejected.
    ts.service
        .set_instance_enabled(&work.config.instance_id, false)
        .await
        .expect("disable");
    let err = ts
        .service
        .set_driver_default_instance(&DriverKind::Codex, &work.config.instance_id)
        .await
        .expect_err("disabled");
    assert!(matches!(err, ProviderServiceError::Invalid { .. }));

    // Explicit default falls back to NativePrimary when disabled, then to remaining enabled, then None.
    ts.service
        .set_driver_default_instance(&DriverKind::Codex, &personal.config.instance_id)
        .await
        .expect("set personal");
    ts.service
        .set_instance_enabled(&personal.config.instance_id, false)
        .await
        .expect("disable personal");
    assert_eq!(
        ts.service
            .resolve_driver_default_instance_id(&DriverKind::Codex)
            .await
            .expect("resolve fallback"),
        Some(primary.config.instance_id.clone())
    );

    // Re-enable personal, make it default, disable primary, then delete personal -> falls back to remaining or None.
    ts.service
        .set_instance_enabled(&primary.config.instance_id, false)
        .await
        .expect("disable primary");
    assert_eq!(
        ts.service
            .resolve_driver_default_instance_id(&DriverKind::Codex)
            .await
            .expect("no enabled codex"),
        None
    );

    ts.service
        .set_instance_enabled(&personal.config.instance_id, true)
        .await
        .expect("enable personal");
    ts.service
        .set_driver_default_instance(&DriverKind::Codex, &personal.config.instance_id)
        .await
        .expect("default personal");
    ts.service
        .set_instance_enabled(&work.config.instance_id, true)
        .await
        .expect("enable work");
    ts.service
        .delete_instance(&personal.config.instance_id)
        .await
        .expect("delete personal");
    assert_eq!(
        ts.service
            .resolve_driver_default_instance_id(&DriverKind::Codex)
            .await
            .expect("fallback to remaining enabled"),
        Some(work.config.instance_id)
    );
}

#[tokio::test]
async fn plan_label_respects_probe_over_manual_over_import_precedence_and_free_text() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    adapter.set_usage(probed_limits_with_plan("Team Plus 2026"));
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let id = ProviderInstanceId::parse("codex-team").expect("id");

    let mut cfg = make_config("codex-team", DriverKind::Codex, StorageLayout::AuthOverlay);
    apply_imported_plan_label(&mut cfg, Some("  starter  "));
    assert_eq!(cfg.plan_label.as_deref(), Some("starter"));
    assert_eq!(cfg.plan_label_source.as_deref(), Some("import"));

    // Manual overrides import; subsequent import does not overwrite manual.
    apply_manual_plan_label(&mut cfg, Some("Custom Tier A"));
    assert_eq!(cfg.plan_label.as_deref(), Some("Custom Tier A"));
    assert_eq!(cfg.plan_label_source.as_deref(), Some("manual"));
    apply_imported_plan_label(&mut cfg, Some("starter-v2"));
    assert_eq!(cfg.plan_label.as_deref(), Some("Custom Tier A"));
    assert_eq!(cfg.plan_label_source.as_deref(), Some("manual"));

    ts.service
        .create_instance(cfg, None)
        .await
        .expect("create instance");

    // Live usage probe overwrites manual with "probe".
    let outcome = ts
        .service
        .refresh_usage_source(&id, UsageRefreshTrigger::Manual)
        .await
        .expect("usage refresh");
    match outcome {
        crate::usage_source::UsageRefreshOutcome::Refreshed(source) => {
            assert_eq!(source.plan_label.as_deref(), Some("Team Plus 2026"));
        }
        other => panic!("unexpected usage refresh outcome: {other:?}"),
    }

    let persisted = ts.service.get_instance(&id).await.expect("reloaded");
    assert_eq!(
        persisted.config.plan_label.as_deref(),
        Some("Team Plus 2026")
    );
    assert_eq!(persisted.config.plan_label_source.as_deref(), Some("probe"));

    // Re-import must never overwrite "probe".
    let mut cfg_after_probe = persisted.config.clone();
    apply_imported_plan_label(&mut cfg_after_probe, Some("old-import-tier"));
    assert_eq!(
        cfg_after_probe.plan_label.as_deref(),
        Some("Team Plus 2026")
    );
    assert_eq!(cfg_after_probe.plan_label_source.as_deref(), Some("probe"));

    // Explicit manual clear removes both label and source.
    apply_manual_plan_label(&mut cfg_after_probe, Some("   "));
    assert!(cfg_after_probe.plan_label.is_none());
    assert!(cfg_after_probe.plan_label_source.is_none());
}
