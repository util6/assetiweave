use super::*;
use crate::{ProviderInstanceId, ThreadId, TurnId};

fn context() -> AcpFlavorContext {
    AcpFlavorContext {
        thread_id: ThreadId::parse("thread-1").expect("thread"),
        turn_id: Some(TurnId::parse("turn-1").expect("turn")),
        instance_id: ProviderInstanceId::parse("generic").expect("instance"),
    }
}

#[test]
fn empty_hook_is_a_no_op_on_every_seam() {
    let hook = EmptyAcpFlavorHook;
    let base = ProviderCapabilities::default();

    let mut supplemented = base.clone();
    hook.supplement_capabilities(&mut supplemented, &serde_json::json!({"loadSession": true}));
    assert_eq!(supplemented, base);

    let frame = AcpExtensionNotification {
        method: "session/update".to_string(),
        params: serde_json::json!({"sessionUpdate": "usage_update"}),
    };
    assert_eq!(
        hook.convert_extension_notification(&frame, &context()),
        None
    );
    assert_eq!(
        hook.preferred_mcp_transport(&[AcpMcpTransport::Stdio, AcpMcpTransport::Http]),
        None
    );
}

struct RecordingHook;

impl AcpFlavorHook for RecordingHook {
    fn supplement_capabilities(
        &self,
        capabilities: &mut ProviderCapabilities,
        negotiated: &serde_json::Value,
    ) {
        capabilities.supports_usage_query = negotiated
            .get("loadSession")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
    }

    fn preferred_mcp_transport(&self, offered: &[AcpMcpTransport]) -> Option<AcpMcpTransport> {
        offered
            .contains(&AcpMcpTransport::Http)
            .then_some(AcpMcpTransport::Http)
    }
}

#[test]
fn injected_hook_supplements_capabilities_from_negotiated_metadata() {
    let hook = RecordingHook;
    let mut capabilities = ProviderCapabilities::default();
    hook.supplement_capabilities(&mut capabilities, &serde_json::json!({"loadSession": true}));
    assert!(capabilities.supports_usage_query);
    assert!(!capabilities.supports_streaming);
}

#[test]
fn injected_hook_returns_a_preference_only_when_offered() {
    let hook = RecordingHook;
    assert_eq!(
        hook.preferred_mcp_transport(&[AcpMcpTransport::Stdio, AcpMcpTransport::Http]),
        Some(AcpMcpTransport::Http)
    );
    assert_eq!(
        hook.preferred_mcp_transport(&[AcpMcpTransport::Stdio]),
        None
    );
}
