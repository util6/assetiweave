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
    #[derive(Debug)]
    struct MatchingProbe;
    impl AiwcBinaryProbe for MatchingProbe {
        fn is_executable(&self, path: &Path) -> bool {
            path == Path::new("/opt/assetiweave/aiwc")
        }
        fn probe_version(&self, _path: &Path) -> Result<String, String> {
            Ok(env!("CARGO_PKG_VERSION").to_string())
        }
    }
    spec.binary_probe_override = Some(Arc::new(MatchingProbe));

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

#[tokio::test]
async fn channel_a_hook_soft_declines_three_times_then_aborts() {
    let registry = Arc::new(CliPolicyRegistry::new());
    let token = registry.issue(CliPolicyScope {
        capability_id: "memory.cognition".to_string(),
        allowed_commands: vec![CliCommandRule::read(&["conversation", "outline"])],
        max_output_bytes: DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES,
        expires_at_unix_secs: Some(chrono::Utc::now().timestamp() + 60),
    });
    let hook = PolicyCliApprovalHook::new(
        CapabilityId::parse("memory.cognition").expect("id"),
        token,
        registry,
        Arc::new(DefaultFollowAccountPolicy),
    )
    .with_aiwc_bin(PathBuf::from("/opt/assetiweave/aiwc"));

    assert_eq!(
        hook.handle_approval(&approval_event(
            RuntimeRequestKind::Command,
            Some("aiwc conversation outline s1")
        ))
        .await,
        Some(ApprovalHookAction::Accept(ApprovalDecision::Accept))
    );

    for attempt in 1..=3 {
        match hook
            .handle_approval(&approval_event(RuntimeRequestKind::Command, Some("pwd")))
            .await
        {
            Some(ApprovalHookAction::SoftDecline { feedback }) => {
                assert!(feedback.contains("aiwc"), "attempt {attempt}: {feedback}");
            }
            other => panic!("attempt {attempt} expected SoftDecline, got {other:?}"),
        }
    }

    match hook
        .handle_approval(&approval_event(RuntimeRequestKind::Command, Some("ls")))
        .await
    {
        Some(ApprovalHookAction::Abort { reason }) => {
            assert!(reason.contains("exceeded unauthorized command denial limit (3)"));
        }
        other => panic!("4th denial expected Abort, got {other:?}"),
    }
}

#[tokio::test]
async fn incompatible_aiwc_falls_back_to_channel_b_with_reason() {
    #[derive(Debug)]
    struct StaleProbe;
    impl AiwcBinaryProbe for StaleProbe {
        fn is_executable(&self, _path: &Path) -> bool {
            true
        }
        fn probe_version(&self, _path: &Path) -> Result<String, String> {
            Ok("0.1.0".to_string())
        }
    }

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
        vec![Ok(ok_resp(r#"{"action":"final","payload":{"ok":true}}"#))],
    );
    let (_dir, ctx) = test_ctx(
        port,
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
        Some("Explore".to_string()),
        "start",
        vec![CliCommandRule::read(&["conversation", "list"])],
        DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES,
    );
    spec.aiwc_bin_override = Some(PathBuf::from("/opt/stale/aiwc"));
    spec.binary_probe_override = Some(Arc::new(StaleProbe));

    let res = execute_exploration(
        &ctx,
        &sample_contract(),
        spec,
        |raw| match parse_json_payload::<serde_json::Value>(raw) {
            Ok(v) if v.get("ok").and_then(|b| b.as_bool()) == Some(true) => {
                VerificationOutcome::Valid(true)
            }
            _ => VerificationOutcome::NeedsRepair {
                diagnostics: vec!["expected ok=true".to_string()],
            },
        },
    )
    .await
    .expect("fallback succeeds");

    assert_eq!(res.channel, ExplorationChannel::InProcessProxyFallback);
    let reason = res
        .channel_fallback_reason
        .expect("fallback reason must be populated");
    assert!(reason.contains("aiwc_version_mismatch"), "reason: {reason}");
    assert!(reason.contains("0.1.0"), "reason: {reason}");
}

#[tokio::test]
async fn channel_b_supports_call_cli_batch_validation_and_shared_budget() {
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
                r#"{"action":"call_cli_batch","commands":[["conversation","list","--no-sync"],["memory","commit"],["conversation","list","--no-sync"]]}"#,
            )),
            Ok(ok_resp(
                r#"{"action":"call_cli_batch","commands":[["conversation","list","--no-sync"],["conversation","list","--no-sync"],["conversation","list","--no-sync"],["conversation","list","--no-sync"],["conversation","list","--no-sync"],["conversation","list","--no-sync"],["conversation","list","--no-sync"]]}"#,
            )),
            Ok(ok_resp(r#"{"action":"final","payload":{"done":true}}"#)),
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

    // Small shared budget (12 bytes) ensures 3rd allowed command hits OUTPUT_BUDGET_EXHAUSTED
    // after 1st command consumes the budget.
    let spec = ExplorationSpec::new(
        CapabilityId::parse("memory.cognition").expect("id"),
        AiBusinessSlot::MemoryCognition,
        Some("Explore via proxy".to_string()),
        "start",
        vec![CliCommandRule::read(&["conversation", "list"])],
        12,
    );
    let res = execute_exploration(
        &ctx,
        &sample_contract(),
        spec,
        |raw| match parse_json_payload::<serde_json::Value>(raw) {
            Ok(v) if v.get("done").and_then(|b| b.as_bool()) == Some(true) => {
                VerificationOutcome::Valid(true)
            }
            _ => VerificationOutcome::NeedsRepair {
                diagnostics: vec!["expected done=true".to_string()],
            },
        },
    )
    .await
    .expect("batch exploration succeeds");

    assert_eq!(res.steps_taken, 3);
    let captured = port.requests.lock().expect("lock");
    assert!(captured[1].prompt.contains("CLI_BATCH_RESULT:"));
    assert!(captured[1].prompt.contains("\"ok\":true"));
    assert!(captured[1].prompt.contains("POLICY_DENIED"));
    assert!(captured[1].prompt.contains("OUTPUT_BUDGET_EXHAUSTED"));
    assert!(captured[2].prompt.contains("CLI_BATCH_ERROR:"));
    assert!(captured[2].prompt.contains("INVALID_BATCH"));
}
