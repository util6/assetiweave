//! Engine-side wiring for the optional [`AcpFlavorHook`] seams.
//!
//! Each helper here implements exactly one narrow seam and is a pure no-op when no hook is
//! injected, so the generic ACP core keeps its vendor-neutral behavior by construction.

use std::sync::Arc;

use agent_client_protocol::schema::v1::{AgentCapabilities, McpServer};
use agent_contracts::{
    AcpExtensionNotification, AcpFlavorContext, AcpFlavorHook, AcpMcpTransport,
    ProviderCapabilities, ProviderEvent, ProviderInstanceId, ThreadId, TurnId,
};

/// Shared handle to an injected dialect hook.
pub type SharedAcpFlavorHook = Arc<dyn AcpFlavorHook>;

/// Seam 1: apply an optional capability supplement and return the resulting capabilities.
pub fn supplement_capabilities(
    hook: Option<&dyn AcpFlavorHook>,
    mut capabilities: ProviderCapabilities,
    negotiated: &serde_json::Value,
) -> ProviderCapabilities {
    if let Some(hook) = hook {
        hook.supplement_capabilities(&mut capabilities, negotiated);
    }
    capabilities
}

/// Seam 2: give an optional hook one chance to translate a non-standard notification frame.
pub fn extension_events(
    hook: Option<&dyn AcpFlavorHook>,
    method: &str,
    params: serde_json::Value,
    thread_id: &ThreadId,
    turn_id: Option<&TurnId>,
    instance_id: &ProviderInstanceId,
) -> Vec<ProviderEvent> {
    let Some(hook) = hook else {
        return Vec::new();
    };
    let notification = AcpExtensionNotification {
        method: method.to_string(),
        params,
    };
    let context = AcpFlavorContext {
        thread_id: thread_id.clone(),
        turn_id: turn_id.cloned(),
        instance_id: instance_id.clone(),
    };
    hook.convert_extension_notification(&notification, &context)
        .into_iter()
        .collect()
}

/// Seam 3: transports the negotiated agent offers (stdio is mandatory in ACP).
pub fn offered_mcp_transports(capabilities: &AgentCapabilities) -> Vec<AcpMcpTransport> {
    let mut offered = vec![AcpMcpTransport::Stdio];
    if capabilities.mcp_capabilities.http {
        offered.push(AcpMcpTransport::Http);
    }
    if capabilities.mcp_capabilities.sse {
        offered.push(AcpMcpTransport::Sse);
    }
    offered
}

/// Seam 3: stable-order servers so the preferred transport leads, keeping every other server.
pub fn order_mcp_servers(
    servers: &[McpServer],
    preferred: Option<AcpMcpTransport>,
) -> Vec<McpServer> {
    let Some(preferred) = preferred else {
        return servers.to_vec();
    };
    let mut ordered = Vec::with_capacity(servers.len());
    ordered.extend(
        servers
            .iter()
            .filter(|server| transport_of(server) == Some(preferred))
            .cloned(),
    );
    ordered.extend(
        servers
            .iter()
            .filter(|server| transport_of(server) != Some(preferred))
            .cloned(),
    );
    ordered
}

fn transport_of(server: &McpServer) -> Option<AcpMcpTransport> {
    match server {
        McpServer::Stdio(_) => Some(AcpMcpTransport::Stdio),
        McpServer::Http(_) => Some(AcpMcpTransport::Http),
        McpServer::Sse(_) => Some(AcpMcpTransport::Sse),
        _ => None,
    }
}

#[cfg(test)]
#[path = "flavor_tests.rs"]
mod tests;
