//! Agent 账号资产视图的双模式投影守卫（#420）。
//!
//! 只验证「一条账号资产事实如何同时落成人类表格与稳定 JSON 载荷」，不触碰任何 I/O。

use super::*;
use agent_contracts::{
    DriverKind, PortablePath, ProviderCapabilities, ProviderHealthState, ProviderInstanceId,
    ProviderStatusSnapshot, UsageBalance,
};
use chrono::Utc;

fn instance_id(raw: &str) -> ProviderInstanceId {
    ProviderInstanceId::parse(raw).expect("valid instance id")
}

fn record() -> ProviderInstanceRecord {
    let mut config = ProviderInstanceConfig::new(instance_id("codex-work"), DriverKind::Codex);
    config.display_name = Some("Codex Work".to_string());
    config.account_identifier = Some("alice@example.com".to_string());
    config.storage_layout = StorageLayout::AuthOverlay;
    config.isolated_dir =
        PortablePath::parse("@local-data/provider-accounts/codex/codex-work").ok();
    config.shared_home_dir = PortablePath::parse("~/.codex").ok();
    config.auth_method = Some("oauth".to_string());
    config.role_notes = Some("team-a cost centre".to_string());
    config.import_source = Some("codex:abc123".to_string());
    ProviderInstanceRecord::new(config, Utc::now())
}

fn snapshot(probe_state: CapabilityProbeState) -> ProviderStatusSnapshot {
    let capabilities = ProviderCapabilities {
        supports_streaming: true,
        supports_ephemeral_session: true,
        probe_state,
        ..ProviderCapabilities::default()
    };
    ProviderStatusSnapshot {
        instance_id: instance_id("codex-work"),
        driver: DriverKind::Codex,
        display_name: Some("Codex Work".to_string()),
        enabled: true,
        installed: true,
        available: true,
        state: ProviderHealthState::Ready,
        auth_status: agent_contracts::ProviderAuthStatus::Authenticated,
        account_identifier: Some("alice@example.com".to_string()),
        version: Some("1.2.3".to_string()),
        probed_version: Some("1.2.3".to_string()),
        probed_config_fingerprint: None,
        capabilities,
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

fn usage_source() -> UsageSource {
    UsageSource::from_reported(
        instance_id("codex-work"),
        DriverKind::Codex,
        Some("Codex Work".to_string()),
        Some("ChatGPT Pro".to_string()),
        Some(&agent_contracts::UsageLimitsSnapshot {
            checked_at: Utc::now(),
            windows: vec![agent_contracts::UsageLimitWindow {
                id: "weekly".to_string(),
                kind: agent_contracts::UsageWindowKind::Weekly,
                label: "Weekly".to_string(),
                model_ids: Vec::new(),
                used_percent: 80.0,
                resets_at: None,
                window_duration_mins: None,
            }],
            zero_spend_cap: None,
            unavailable_reason: None,
            unavailable_message: None,
            plan_label: None,
        }),
        vec![UsageBalance {
            currency: "credits".to_string(),
            remaining: 12.5,
            total: Some(100.0),
            expires_at: None,
        }],
        Some(Utc::now()),
    )
}

#[test]
fn a_row_carries_identifier_layout_capabilities_quota_and_role_notes() {
    let row = AgentAccountRow::from_parts(
        &record(),
        Some(&snapshot(CapabilityProbeState::Confirmed)),
        Some(&usage_source()),
    );

    assert_eq!(row.instance_id, "codex-work");
    assert_eq!(row.engine, "codex");
    assert_eq!(row.account_identifier.as_deref(), Some("alice@example.com"));
    assert_eq!(row.storage_layout, "auth_overlay");
    assert_eq!(row.role_notes.as_deref(), Some("team-a cost centre"));
    assert_eq!(row.status, "ready");
    assert_eq!(row.auth_status, "authenticated");

    let capabilities = row.capabilities.to_json();
    assert_eq!(capabilities["probeState"], "confirmed");
    assert_eq!(capabilities["confirmed"], true);
    let supported = capabilities["supported"]
        .as_array()
        .expect("supported array");
    assert!(supported.iter().any(|item| item == "supports_streaming"));
    assert!(supported
        .iter()
        .any(|item| item == "supports_ephemeral_session"));

    let quota = row.quota.to_json();
    assert_eq!(quota["planLabel"], "ChatGPT Pro");
    assert_eq!(quota["quotaMode"], "subscription_windows");
    assert_eq!(quota["refreshPolicy"], "auto_with_cooldown");
    assert_eq!(quota["manualOnly"], false);
    assert_eq!(quota["tightestRemainingPercent"], 20.0);
    assert_eq!(quota["windows"][0]["kind"], "weekly");
    assert_eq!(quota["balances"][0]["currency"], "credits");
}

#[test]
fn an_unprobed_capability_row_never_reads_as_support() {
    let row = AgentAccountRow::from_parts(
        &record(),
        Some(&snapshot(CapabilityProbeState::Unprobed)),
        None,
    );

    assert_eq!(row.capabilities.probe_state, "unprobed");
    assert!(!row.capabilities.confirmed);
    assert!(row.capabilities.label().starts_with("unprobed"));
    assert_eq!(row.quota.quota_mode, "unsupported");
    assert_eq!(
        row.quota.unavailable_message.as_deref(),
        Some("no cached quota snapshot")
    );
}

#[test]
fn list_json_is_a_plain_array_and_human_mode_is_a_table() {
    let model = AgentAccountListViewModel {
        rows: vec![AgentAccountRow::from_parts(
            &record(),
            Some(&snapshot(CapabilityProbeState::Confirmed)),
            Some(&usage_source()),
        )],
    };

    let json = model.to_json_data();
    let rows = json.as_array().expect("list payload must stay an array");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["instanceId"], "codex-work");
    assert_eq!(rows[0]["roleNotes"], "team-a cost centre");

    let mut buffer = Vec::new();
    model
        .render_human(
            &mut buffer,
            &OutputContext::new(crate::args::OutputFormat::Table, false, false),
        )
        .expect("render the human table");
    let text = String::from_utf8(buffer).expect("utf8");
    assert!(text.contains("INSTANCE"), "{text}");
    assert!(text.contains("codex-work"), "{text}");
    assert!(text.contains("auth_overlay"), "{text}");
    assert!(text.contains("team-a cost centre"), "{text}");
    assert!(text.contains("Total: 1 Agent account assets"), "{text}");
}

#[test]
fn an_empty_list_says_so_instead_of_printing_an_empty_table() {
    let model = AgentAccountListViewModel::default();
    let mut buffer = Vec::new();
    model
        .render_human(
            &mut buffer,
            &OutputContext::new(crate::args::OutputFormat::Table, false, false),
        )
        .expect("render");
    let text = String::from_utf8(buffer).expect("utf8");
    assert!(text.contains("No Agent account assets matched."), "{text}");
    assert_eq!(model.to_json_data(), Value::Array(Vec::new()));
}

#[test]
fn a_manual_only_account_keeps_its_policy_visible_in_both_modes() {
    let mut source = usage_source();
    source.refresh_policy = RefreshPolicy::ManualOnly;
    let row = AgentAccountRow::from_parts(&record(), None, Some(&source));

    assert!(row.quota.manual_only);
    assert!(row.quota.label().contains("manual-only"));
    assert_eq!(row.quota.to_json()["refreshPolicy"], "manual_only");
}

#[test]
fn probe_payload_names_the_zero_session_mode() {
    let model = AgentAccountProbeViewModel::from_snapshot(&snapshot(
        CapabilityProbeState::VersionChangedNeedsRevalidation,
    ));

    let json = model.to_json_data();
    assert_eq!(json["mode"], "handshake");
    assert_eq!(json["instanceId"], "codex-work");
    assert_eq!(json["probedVersion"], "1.2.3");
    assert_eq!(
        json["capabilities"]["probeState"],
        "version_changed_needs_revalidation"
    );
    assert_eq!(json["capabilities"]["needsRevalidation"], true);
    assert_eq!(json["capabilities"]["confirmed"], false);
}

#[test]
fn quota_payload_distinguishes_cache_from_manual_refresh() {
    let model = AgentAccountQuotaViewModel {
        instance_id: "codex-work".to_string(),
        source: "cache".to_string(),
        outcome: "cache".to_string(),
        quota: AgentQuotaSummary::from_source(Some(&usage_source())),
    };

    let json = model.to_json_data();
    assert_eq!(json["source"], "cache");
    assert_eq!(json["outcome"], "cache");
    assert_eq!(json["quota"]["quotaMode"], "subscription_windows");

    let mut buffer = Vec::new();
    model
        .render_human(
            &mut buffer,
            &OutputContext::new(crate::args::OutputFormat::Table, false, false),
        )
        .expect("render");
    let text = String::from_utf8(buffer).expect("utf8");
    assert!(text.contains("Source"), "{text}");
    assert!(text.contains("cache"), "{text}");
}

#[test]
fn import_preview_and_apply_payloads_never_share_a_mode_key() {
    let preview = AccountImportPreviewViewModel {
        root: Some("/tmp/root".to_string()),
        root_origin: Some("default_directory".to_string()),
        items: vec![AccountImportItemView {
            instance_id: "codex-work".to_string(),
            engine: "codex".to_string(),
            source_kind: "codex".to_string(),
            display_name: None,
            account_identifier: Some("alice@example.com".to_string()),
            region: None,
            plan_label: Some("ChatGPT Pro".to_string()),
            source: "accounts.json".to_string(),
            status: "new".to_string(),
            message: None,
        }],
        unreadable: Vec::new(),
        new_count: 1,
        refreshable_count: 0,
        already_up_to_date_count: 0,
        conflict_count: 0,
    };
    assert_eq!(preview.to_json_data()["mode"], "preview");
    assert_eq!(preview.to_json_data()["items"][0]["status"], "new");

    let report = AccountImportReportViewModel {
        root: Some("/tmp/root".to_string()),
        root_origin: Some("default_directory".to_string()),
        imported: vec!["codex-work".to_string()],
        refreshed: Vec::new(),
        skipped: 0,
        failed: Vec::new(),
        probes: vec![AccountImportProbeView {
            instance_id: "codex-work".to_string(),
            status: "probed".to_string(),
            message: None,
        }],
        managed_streams: vec!["opencode-team".to_string()],
        managed_stream_port_injected: true,
    };
    let json = report.to_json_data();
    assert_eq!(json["mode"], "apply");
    assert_eq!(json["imported"][0], "codex-work");
    assert_eq!(json["probed"][0]["status"], "probed");
    assert_eq!(json["managedStreams"][0], "opencode-team");
    assert_eq!(json["managedStreamPortInjected"], true);
}
