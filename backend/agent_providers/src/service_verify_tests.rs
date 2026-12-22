use std::sync::Arc;

use agent_contracts::{
    DriverKind, ItemId, ProviderEvent, ProviderInstanceConfig, ProviderInstanceId, ThreadId,
    ToolCallKind, TurnId,
};

use super::*;
use crate::test_support::{FakeAdapter, TestService};

fn make_config(id: &str, driver: DriverKind) -> ProviderInstanceConfig {
    ProviderInstanceConfig::new(ProviderInstanceId::parse(id).expect("id"), driver)
}

#[tokio::test]
async fn prepare_rejects_disabled_instance_and_unresolvable_default_model() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts
        .service
        .create_instance(make_config("codex-work", DriverKind::Codex), None)
        .await
        .expect("create");

    // A blank model now means「follow the instance default model」. With no configured default
    // and no probed catalog there is nothing to verify, so the request must be refused.
    adapter.set_models(Vec::new());
    let empty_err = ts
        .service
        .prepare_model_verification(&record.config.instance_id, "   ")
        .await
        .expect_err("unresolvable default model rejected");
    assert!(matches!(empty_err, ProviderServiceError::Invalid { .. }));

    ts.service
        .set_instance_enabled(&record.config.instance_id, false)
        .await
        .expect("disable");
    let disabled_err = ts
        .service
        .prepare_model_verification(&record.config.instance_id, "gpt-6-astra")
        .await
        .expect_err("disabled instance rejected");
    assert!(matches!(disabled_err, ProviderServiceError::Invalid { .. }));
}

#[tokio::test]
async fn a_blank_model_resolves_the_instance_default_and_echoes_it_back() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let mut config = make_config("codex-work", DriverKind::Codex);
    config.default_model = Some("gpt-6-astra".to_string());
    let record = ts
        .service
        .create_instance(config, None)
        .await
        .expect("create");

    let service = Arc::new(ts.service);
    let prepared = service
        .prepare_model_verification(&record.config.instance_id, "")
        .await
        .expect("default model resolves");
    assert_eq!(prepared.requested_model, "gpt-6-astra");

    adapter.set_response_text("OK");
    let result = service.execute_model_verification(prepared).await;
    assert!(result.verified);
    // requested_model 必须如实回填解析后的模型，而不是空串。
    assert_eq!(result.requested_model, "gpt-6-astra");
}

#[tokio::test]
async fn execute_model_verification_runs_isolated_one_shot_and_reports_cleanup() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    adapter.set_response_text("OK");
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts
        .service
        .create_instance(make_config("codex-work", DriverKind::Codex), None)
        .await
        .expect("create");

    let service = Arc::new(ts.service);
    let prepared = service
        .prepare_model_verification(&record.config.instance_id, "gpt-6-astra")
        .await
        .expect("prepare");
    // Unprobed instance must not report static traceless capabilities as confirmed.
    assert!(!prepared.supports_ephemeral_session);
    assert!(!prepared.supports_native_session_delete);
    let result = service.execute_model_verification(prepared).await;

    assert!(result.verified);
    assert_eq!(result.instance_id, "codex-work");
    assert_eq!(result.requested_model, "gpt-6-astra");
    assert_eq!(result.response_preview.as_deref(), Some("OK"));
    assert_eq!(result.session_deleted, Some(true));
    assert!(result.native_session_id.is_some());
    assert!(result.error_code.is_none());
    assert!(result.diagnostic.is_none());

    // Verification outcome and session receipt are persisted on the status snapshot.
    let snapshot = service
        .status_snapshot(&record.config.instance_id)
        .await
        .expect("snapshot");
    let persisted = snapshot
        .model_verifications
        .get("gpt-6-astra")
        .expect("persisted verification record");
    assert!(persisted.verified);
    assert_eq!(persisted.session_deleted, Some(true));
    let receipt = snapshot.last_probe_session.expect("probe session receipt");
    assert_eq!(receipt.origin, "model_verification");
    assert!(receipt.session_deleted);

    let open_req = adapter.last_open_request().expect("opened session");
    assert_eq!(
        open_req.model_selection.as_ref().map(|m| m.model.as_str()),
        Some("gpt-6-astra")
    );
    assert_eq!(
        open_req.execution_mode,
        Some(agent_contracts::AgentExecutionMode::OneShot)
    );
    assert_eq!(adapter.teardown_order(), vec!["delete", "close", "wait"]);
}

#[tokio::test]
async fn execute_model_verification_denies_tool_calls_and_still_tears_down() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    adapter.set_injected_events(vec![ProviderEvent::ToolCallStarted {
        thread_id: ThreadId::parse("thread-verify").expect("thread"),
        turn_id: TurnId::parse("turn-verify").expect("turn"),
        item_id: ItemId::parse("item-verify").expect("item"),
        tool_name: "shell".to_string(),
        kind: ToolCallKind::CommandExecution,
        input: None,
    }]);
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts
        .service
        .create_instance(make_config("codex-work", DriverKind::Codex), None)
        .await
        .expect("create");

    let service = Arc::new(ts.service);
    let prepared = service
        .prepare_model_verification(&record.config.instance_id, "gpt-6-astra")
        .await
        .expect("prepare");
    let result = service.execute_model_verification(prepared).await;

    assert!(!result.verified);
    assert_eq!(result.error_code.as_deref(), Some("tool_call_denied"));
    assert!(result.diagnostic.is_some());
    assert_eq!(result.session_deleted, Some(true));
    assert!(adapter.interrupts() >= 1);
    assert_eq!(
        adapter.teardown_order(),
        vec!["cancel", "cancel", "delete", "close", "wait"]
    );
}
