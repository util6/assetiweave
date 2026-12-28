use agent_contracts::{
    AgentBindingCandidate, CapabilityProbeState, DriverKind, ProviderCapabilities,
    ProviderInstanceId, RuntimeRequestId, StorageLayout, ThreadId,
};
use asset_core::contracts::{CliCommandRule, DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES};

use super::*;
use crate::engine::OutputContract;
use crate::test_support::{ok_resp, test_ctx, FakePort};
use crate::types::ExecutionShape;

fn sample_contract() -> CapabilityContract {
    CapabilityContract {
        id: CapabilityId::parse("memory.cognition").expect("id"),
        display_name: "Memory Cognition".to_string(),
        description: "Test exploration contract".to_string(),
        shape: ExecutionShape::BoundedAgentic,
        default_slot: AiBusinessSlot::MemoryCognition,
        tools: vec![
            CliCommandRule::read(&["conversation", "list"]),
            CliCommandRule::read(&["conversation", "outline"]),
        ],
        requires_run_ledger: true,
        output_contract: OutputContract::json_schema(
            "test_output",
            serde_json::json!({ "type": "object" }),
        ),
        guidance_version: "test.v1".to_string(),
        max_repair_attempts: 1,
    }
}

fn candidate_with_caps(
    id: &str,
    driver: DriverKind,
    caps: ProviderCapabilities,
) -> AgentBindingCandidate {
    AgentBindingCandidate {
        target_id: id.to_string(),
        provider_instance_id: Some(ProviderInstanceId::parse(id).expect("id")),
        display_name: id.to_string(),
        driver,
        account_identifier: None,
        storage_layout: StorageLayout::AuthOverlay,
        plan_label: None,
        is_default_for_driver: true,
        quota_summary: None,
        enabled: true,
        available: true,
        connected: true,
        connectivity_status: agent_contracts::ConnectivityStatus::Connected,
        error_code: None,
        error_message: None,
        models_retained: false,
        cooldown_until: None,
        capabilities: caps,
        models: vec![agent_contracts::ModelDescriptor::simple("m1", "M1")],
        default_model: Some("m1".to_string()),
    }
}

#[test]
fn selects_channel_purely_from_capabilities_and_binary_availability() {
    let full = ProviderCapabilities {
        supports_text_generation: true,
        supports_ephemeral_session: true,
        supports_tool_approval: true,
        probe_state: CapabilityProbeState::Confirmed,
        ..ProviderCapabilities::default()
    };
    let no_approval = ProviderCapabilities {
        supports_tool_approval: false,
        ..full.clone()
    };
    let no_ephemeral = ProviderCapabilities {
        supports_ephemeral_session: false,
        ..full.clone()
    };
    let bin = Path::new("/tmp/aiwc");

    assert_eq!(
        select_exploration_channel(&full, Some(bin)),
        ExplorationChannel::ControlledAcpSandbox
    );
    assert_eq!(
        select_exploration_channel(&full, None),
        ExplorationChannel::InProcessProxyFallback
    );
    assert_eq!(
        select_exploration_channel(&no_approval, Some(bin)),
        ExplorationChannel::InProcessProxyFallback
    );
    assert_eq!(
        select_exploration_channel(&no_ephemeral, Some(bin)),
        ExplorationChannel::InProcessProxyFallback
    );
}

fn approval_event(kind: RuntimeRequestKind, command: Option<&str>) -> ProviderEvent {
    ProviderEvent::ApprovalRequested {
        thread_id: ThreadId::parse("t1").expect("thread id"),
        turn_id: None,
        request_id: RuntimeRequestId::parse("r1").expect("request id"),
        kind,
        prompt: "approval".to_string(),
        reason: None,
        tool_name: None,
        command: command.map(ToString::to_string),
        raw_input: None,
        options: Vec::new(),
    }
}

#[tokio::test]
async fn channel_a_hook_enforces_allowlist_red_team_rules_and_revocation() {
    let registry = Arc::new(CliPolicyRegistry::new());
    let token = registry.issue(CliPolicyScope {
        capability_id: "memory.cognition".to_string(),
        allowed_commands: vec![CliCommandRule::read(&["conversation", "outline"])],
        max_output_bytes: DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES,
        expires_at_unix_secs: Some(chrono::Utc::now().timestamp() + 60),
    });
    let hook = PolicyCliApprovalHook::new(
        CapabilityId::parse("memory.cognition").expect("id"),
        token.clone(),
        Arc::clone(&registry),
        Arc::new(DefaultFollowAccountPolicy),
    )
    .with_aiwc_bin(PathBuf::from("/opt/assetiweave/aiwc"));

    assert_eq!(
        hook.decide_approval(&approval_event(
            RuntimeRequestKind::Command,
            Some("aiwc conversation outline sess-1")
        ))
        .await,
        Some(ApprovalDecision::Accept)
    );
    for bad in [
        "rm -rf /",
        "aiwc conversation outline sess-1 && echo pwn",
        "aiwc memory commit --project p",
        "aiwc --db /tmp/evil.db conversation outline sess-1",
        "sh -c 'aiwc conversation outline sess-1'",
    ] {
        assert_eq!(
            hook.decide_approval(&approval_event(RuntimeRequestKind::Command, Some(bad)))
                .await,
            Some(ApprovalDecision::Decline),
            "expected Decline for {bad:?}"
        );
    }
    for non_cmd in [
        RuntimeRequestKind::FileChange,
        RuntimeRequestKind::FileRead,
        RuntimeRequestKind::McpElicitation,
    ] {
        assert_eq!(
            hook.decide_approval(&approval_event(
                non_cmd,
                Some("aiwc conversation outline s1")
            ))
            .await,
            Some(ApprovalDecision::Decline)
        );
    }

    registry.revoke(&token);
    assert_eq!(
        hook.decide_approval(&approval_event(
            RuntimeRequestKind::Command,
            Some("aiwc conversation outline sess-1")
        ))
        .await,
        Some(ApprovalDecision::Decline)
    );
}

#[tokio::test]
async fn channel_a_injects_sealed_env_and_revokes_token_after_run() {
    let caps = ProviderCapabilities {
        supports_text_generation: true,
        supports_ephemeral_session: true,
        supports_tool_approval: true,
        supports_native_resume: true,
        probe_state: CapabilityProbeState::Confirmed,
        ..ProviderCapabilities::default()
    };
    let port = FakePort::new(
        vec![candidate_with_caps("inst-a", DriverKind::GenericAcp, caps)],
        vec![Ok(ok_resp(r#"{"summary":"done"}"#))],
    );
    let (_dir, ctx) = test_ctx(
        port.clone(),
        serde_json::json!({
            "aiBusinessBindings": {
                "memory.cognition": { "providerInstanceId": "inst-a", "modelId": "m1" }
            }
        }),
    )
    .await;

    let mut spec = ExplorationSpec::new(
        CapabilityId::parse("memory.cognition").expect("id"),
        AiBusinessSlot::MemoryCognition,
        Some("Explore read-only".to_string()),
        "start",
        vec![CliCommandRule::read(&["conversation", "outline"])],
        DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES,
    );
    spec.aiwc_bin_override = Some(PathBuf::from("/opt/assetiweave/aiwc"));

    let result = execute_exploration(
        &ctx,
        &sample_contract(),
        spec,
        |raw| match parse_json_payload::<serde_json::Value>(raw) {
            Ok(v) if v.get("summary").and_then(|s| s.as_str()) == Some("done") => {
                VerificationOutcome::Valid("done".to_string())
            }
            _ => VerificationOutcome::NeedsRepair {
                diagnostics: vec!["expected summary=done".to_string()],
            },
        },
    )
    .await
    .expect("channel a succeeds");

    assert_eq!(result.channel, ExplorationChannel::ControlledAcpSandbox);
    assert_eq!(result.output, "done");

    let captured = port.requests.lock().expect("lock");
    assert_eq!(captured.len(), 1);
    assert!(captured[0].approval_hook.is_some());
    let token = captured[0]
        .extra_env
        .get(AIWC_POLICY_TOKEN_ENV)
        .expect("token injected")
        .clone();
    assert!(token.starts_with(asset_core::contracts::SEALED_POLICY_TOKEN_PREFIX));
    assert_eq!(
        captured[0].extra_env.get(AIWC_BIN_ENV).map(String::as_str),
        Some("/opt/assetiweave/aiwc")
    );
    assert!(captured[0].extra_env.contains_key("ASSETIWEAVE_HOME"));
    assert!(captured[0].extra_env.contains_key("PATH"));
    // Token must be revoked once exploration finishes.
    assert!(ctx.cli_policies().scope_for(&token).is_none());
}

#[tokio::test]
async fn channel_b_routes_call_cli_feeds_policy_denied_and_repairs_once() {
    let caps = ProviderCapabilities {
        supports_text_generation: true,
        supports_ephemeral_session: true,
        supports_tool_approval: false,
        supports_native_resume: true,
        probe_state: CapabilityProbeState::Confirmed,
        ..ProviderCapabilities::default()
    };
    let port = FakePort::new(
        vec![candidate_with_caps("inst-a", DriverKind::DirectHttp, caps)],
        vec![
            Ok(ok_resp(
                r#"{"action":"call_cli","argv":["conversation","list","--no-sync"]}"#,
            )),
            Ok(ok_resp(
                r#"{"action":"call_cli","argv":["memory","commit"]}"#,
            )),
            Ok(ok_resp(r#"{"action":"final","payload":{"summary":""}}"#)),
            Ok(ok_resp(r#"{"action":"final","payload":{"summary":"ok"}}"#)),
        ],
    );
    let (_dir, ctx) = test_ctx(
        port.clone(),
        serde_json::json!({
            "aiBusinessBindings": {
                "memory.cognition": { "providerInstanceId": "inst-a", "modelId": "m1" }
            }
        }),
    )
    .await;

    let spec = ExplorationSpec::new(
        CapabilityId::parse("memory.cognition").expect("id"),
        AiBusinessSlot::MemoryCognition,
        Some("Explore via proxy".to_string()),
        "start",
        vec![CliCommandRule::read(&["conversation", "list"])],
        DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES,
    );
    let result = execute_exploration(
        &ctx,
        &sample_contract(),
        spec,
        |raw| match parse_json_payload::<serde_json::Value>(raw) {
            Ok(v) => match v.get("summary").and_then(|s| s.as_str()) {
                Some(s) if !s.trim().is_empty() => VerificationOutcome::Valid(s.to_string()),
                _ => VerificationOutcome::NeedsRepair {
                    diagnostics: vec!["summary must be non-empty".to_string()],
                },
            },
            Err(e) => VerificationOutcome::NeedsRepair {
                diagnostics: vec![e],
            },
        },
    )
    .await
    .expect("channel b succeeds");

    assert_eq!(result.channel, ExplorationChannel::InProcessProxyFallback);
    assert_eq!(result.output, "ok");
    assert_eq!(result.meta.repair_attempts, 1);
    assert_eq!(result.steps_taken, 4);

    let captured = port.requests.lock().expect("lock");
    assert!(captured[1].prompt.contains("\"ok\":true"));
    assert!(captured[2].prompt.contains("POLICY_DENIED"));
    assert!(captured[3].prompt.contains("summary must be non-empty"));
}
