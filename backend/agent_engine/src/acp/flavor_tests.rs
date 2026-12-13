//! Engine-side flavor hook seams and the zero-vendor-branch static guard.

use std::path::{Path, PathBuf};

use agent_client_protocol::schema::v1::{
    AgentCapabilities, McpServer, McpServerHttp, McpServerSse, McpServerStdio,
};
use agent_contracts::{
    AcpFlavorHook, AcpMcpTransport, ProviderCapabilities, ProviderEvent, ProviderInstanceId,
    ThreadId, TurnId, UsageLimitWindow, UsageLimitsSnapshot, UsageWindowKind,
};

use super::*;

fn capabilities_from(json: serde_json::Value) -> AgentCapabilities {
    serde_json::from_value(json).expect("agent capabilities")
}

fn http_server(name: &str) -> McpServer {
    McpServer::Http(McpServerHttp::new(name, format!("http://127.0.0.1/{name}")))
}

fn sse_server(name: &str) -> McpServer {
    McpServer::Sse(McpServerSse::new(name, format!("http://127.0.0.1/{name}")))
}

fn stdio_server(name: &str) -> McpServer {
    McpServer::Stdio(McpServerStdio::new(name, "/bin/true"))
}

#[test]
fn offered_transports_always_include_stdio_and_follow_negotiated_capabilities() {
    let none = capabilities_from(serde_json::json!({}));
    assert_eq!(offered_mcp_transports(&none), vec![AcpMcpTransport::Stdio]);

    let both = capabilities_from(serde_json::json!({
        "mcpCapabilities": {"http": true, "sse": true}
    }));
    assert_eq!(
        offered_mcp_transports(&both),
        vec![
            AcpMcpTransport::Stdio,
            AcpMcpTransport::Http,
            AcpMcpTransport::Sse
        ]
    );
}

#[test]
fn order_mcp_servers_puts_preferred_transport_first_without_dropping_others() {
    let servers = vec![
        stdio_server("stdio"),
        http_server("http"),
        sse_server("sse"),
    ];

    assert_eq!(order_mcp_servers(&servers, None), servers);
    assert_eq!(
        order_mcp_servers(&servers, Some(AcpMcpTransport::Http)),
        vec![
            http_server("http"),
            stdio_server("stdio"),
            sse_server("sse")
        ]
    );
}

#[test]
fn supplement_capabilities_is_unchanged_without_hook() {
    let base = ProviderCapabilities::default();
    let negotiated = serde_json::json!({"loadSession": true});
    assert_eq!(
        supplement_capabilities(None, base.clone(), &negotiated),
        base
    );
}

#[test]
fn extension_events_are_empty_without_hook() {
    let events = extension_events(
        None,
        "session/update",
        serde_json::json!({"sessionUpdate": "usage_update"}),
        &ThreadId::parse("thread-1").expect("thread"),
        None,
        &ProviderInstanceId::parse("generic").expect("instance"),
    );
    assert!(events.is_empty());
}

struct UsageLimitHook;

impl AcpFlavorHook for UsageLimitHook {
    fn convert_extension_notification(
        &self,
        notification: &agent_contracts::AcpExtensionNotification,
        context: &agent_contracts::AcpFlavorContext,
    ) -> Option<ProviderEvent> {
        let update = notification.params.get("update")?;
        if update
            .get("sessionUpdate")
            .and_then(serde_json::Value::as_str)
            != Some("usage_update")
        {
            return None;
        }
        let resets_at = update
            .get("_meta")
            .and_then(|meta| meta.get("retryAfterSeconds"))
            .and_then(serde_json::Value::as_u64)?;
        let limits = UsageLimitsSnapshot {
            checked_at: chrono::Utc::now(),
            windows: vec![UsageLimitWindow {
                id: "rate-limit".to_string(),
                kind: UsageWindowKind::Session,
                label: format!("retry in {resets_at}s"),
                model_ids: Vec::new(),
                used_percent: 100.0,
                resets_at: None,
                window_duration_mins: None,
            }],
            zero_spend_cap: None,
            unavailable_reason: None,
            unavailable_message: None,
            plan_label: None,
        };
        Some(ProviderEvent::UsageLimitsUpdated {
            instance_id: context.instance_id.clone(),
            limits,
        })
    }
}

#[test]
fn converting_hook_turns_extension_frame_into_standard_event() {
    let events = extension_events(
        Some(&UsageLimitHook),
        "session/update",
        serde_json::json!({
            "update": {"sessionUpdate": "usage_update", "_meta": {"retryAfterSeconds": 42}}
        }),
        &ThreadId::parse("thread-1").expect("thread"),
        Some(&TurnId::parse("turn-1").expect("turn")),
        &ProviderInstanceId::parse("generic").expect("instance"),
    );
    assert_eq!(events.len(), 1);
    match &events[0] {
        ProviderEvent::UsageLimitsUpdated {
            instance_id,
            limits,
        } => {
            assert_eq!(instance_id.as_str(), "generic");
            assert_eq!(limits.windows[0].id, "rate-limit");
            assert_eq!(limits.windows[0].label, "retry in 42s");
        }
        other => panic!("unexpected event {other:?}"),
    }
}

const VENDOR_TOKENS: &[&str] = &[
    "claude",
    "anthropic",
    "codex",
    "openai",
    "antigravity",
    "gemini",
    "opencode",
    "qwen",
    "zhipu",
];

fn rust_sources(dir: &Path) -> Vec<PathBuf> {
    let mut sources = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return sources;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("rs") {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name.ends_with("_tests.rs") {
            continue;
        }
        sources.push(path);
    }
    sources
}

#[test]
fn generic_acp_core_has_no_vendor_name_branches() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut offenders = Vec::new();
    for dir in [root.join("acp"), root.join("drivers/generic_acp")] {
        for path in rust_sources(&dir) {
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let lower = text.to_ascii_lowercase();
            for token in VENDOR_TOKENS {
                if lower.contains(token) {
                    offenders.push(format!("{} contains '{token}'", path.display()));
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "generic ACP core must stay vendor-neutral, leaked vendor names: {offenders:?}"
    );
}
