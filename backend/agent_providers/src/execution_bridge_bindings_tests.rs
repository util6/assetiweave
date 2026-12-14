use std::sync::Arc;

use agent_contracts::{
    DriverKind, ProviderAuthStatus, StorageLayout, UsageRefreshTrigger, UsageWindowKind,
};

use super::*;
use crate::test_support::{usage_snapshot, window, FakeAdapter, TestService};

async fn bridge_with_instance() -> (
    tempfile::TempDir,
    Arc<crate::service::ProviderService>,
    Arc<FakeAdapter>,
    ProviderInstanceId,
) {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let mut config = ts.instance_config("codex-work", DriverKind::Codex);
    config.account_identifier = Some("work@example.com".to_string());
    config.storage_layout = StorageLayout::IsolatedData;
    config.plan_label = Some("ChatGPT Pro 100 Subscription".to_string());
    let record = ts
        .service
        .create_instance(config, None)
        .await
        .expect("create");
    let id = record.config.instance_id.clone();
    ts.service
        .probe_passive(&id)
        .await
        .expect("passive probe confirms the fake driver");
    let service = Arc::new(ts.service.clone());
    (ts.dir, service, adapter, id)
}

#[tokio::test]
async fn a_candidate_carries_the_account_metadata_the_net_list_renders() {
    let (_dir, service, _adapter, id) = bridge_with_instance().await;
    let bridge = service.execution_bridge();

    let candidates = bridge.binding_candidates().await;
    let candidate = candidates
        .iter()
        .find(|candidate| candidate.provider_instance_id.as_ref() == Some(&id))
        .expect("candidate present");

    assert_eq!(candidate.driver, DriverKind::Codex);
    assert_eq!(
        candidate.account_identifier.as_deref(),
        Some("work@example.com")
    );
    assert_eq!(candidate.storage_layout, StorageLayout::IsolatedData);
    // plan_label 是自由文本：原样透出，绝不被归一化成封闭枚举。
    assert_eq!(
        candidate.plan_label.as_deref(),
        Some("ChatGPT Pro 100 Subscription")
    );
    // 唯一启用的同引擎实例即解析出的默认账号。
    assert!(candidate.is_default_for_driver);
    assert!(candidate.enabled);
    assert!(candidate.available);
    assert!(candidate.connected);
}

#[tokio::test]
async fn a_signed_out_instance_is_reported_as_not_connected() {
    let (_dir, service, _adapter, id) = bridge_with_instance().await;
    service.sign_out_instance(&id).await.expect("sign out");
    let bridge = service.execution_bridge();

    let candidates = bridge.binding_candidates().await;
    let candidate = candidates
        .iter()
        .find(|candidate| candidate.provider_instance_id.as_ref() == Some(&id))
        .expect("candidate present");

    assert_eq!(
        service
            .cached_status(&id)
            .await
            .expect("status row")
            .expect("status present")
            .auth_status,
        ProviderAuthStatus::Unauthenticated
    );
    assert!(!candidate.connected);
}

#[tokio::test]
async fn the_quota_digest_reports_only_the_tightest_cached_window() {
    let (_dir, service, adapter, id) = bridge_with_instance().await;
    adapter.set_usage(usage_snapshot(vec![
        window("5 小时窗口", UsageWindowKind::Session, 12.0, None),
        window("周窗口", UsageWindowKind::Weekly, 82.4, None),
    ]));
    service
        .refresh_usage_source(&id, UsageRefreshTrigger::Manual)
        .await
        .expect("manual quota refresh");

    let bridge = service.execution_bridge();
    let candidates = bridge.binding_candidates().await;
    let candidate = candidates
        .iter()
        .find(|candidate| candidate.provider_instance_id.as_ref() == Some(&id))
        .expect("candidate present");

    let digest = candidate.quota_summary.as_ref().expect("quota digest");
    assert_eq!(digest.label, "周窗口");
    assert_eq!(digest.kind, UsageWindowKind::Weekly);
    assert_eq!(digest.used_percent, 82);
    assert_eq!(digest.remaining_percent, 18);
}

#[tokio::test]
async fn an_account_without_any_quota_window_has_no_digest() {
    let (_dir, service, _adapter, id) = bridge_with_instance().await;
    let bridge = service.execution_bridge();

    let candidates = bridge.binding_candidates().await;
    let candidate = candidates
        .iter()
        .find(|candidate| candidate.provider_instance_id.as_ref() == Some(&id))
        .expect("candidate present");

    // 纯 API-Key 账号没有任何窗口是正常状态，绝不能被读成错误。
    assert!(candidate.quota_summary.is_none());
}

#[tokio::test]
async fn an_acp_family_instance_that_never_reports_an_auth_status_stays_selectable() {
    // `generic_acp` / `opencode` / `codebuddy` have no auth-status assignment anywhere in this
    // workspace, so their snapshot keeps the control plane's `Unknown` default. A strict
    // `== Authenticated` verdict here would exclude them from the binding candidates forever.
    let adapter = Arc::new(FakeAdapter::new(DriverKind::GenericAcp));
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts
        .service
        .create_instance(
            ts.instance_config("acp-custom", DriverKind::GenericAcp),
            None,
        )
        .await
        .expect("create");
    let id = record.config.instance_id.clone();
    adapter.set_auth_status(ProviderAuthStatus::Unknown);
    ts.service
        .probe_passive(&id)
        .await
        .expect("passive probe confirms the fake driver");
    let service = Arc::new(ts.service.clone());
    let bridge = service.execution_bridge();

    let candidates = bridge.binding_candidates().await;
    let candidate = candidates
        .iter()
        .find(|candidate| candidate.provider_instance_id.as_ref() == Some(&id))
        .expect("candidate present");

    assert_eq!(
        service
            .cached_status(&id)
            .await
            .expect("status row")
            .expect("status present")
            .auth_status,
        ProviderAuthStatus::Unknown,
        "the fixture must really exercise the never-assigned auth status"
    );
    assert!(candidate.enabled && candidate.available);
    assert!(
        candidate.connected,
        "an ACP runtime that never reports an auth status must stay selectable"
    );

    // Only an explicit sign-out may take connectivity away.
    service.sign_out_instance(&id).await.expect("sign out");
    let candidates = bridge.binding_candidates().await;
    let candidate = candidates
        .iter()
        .find(|candidate| candidate.provider_instance_id.as_ref() == Some(&id))
        .expect("candidate present");
    assert!(!candidate.connected);
}
