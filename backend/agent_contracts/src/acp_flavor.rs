//! Optional, extremely thin dialect hooks for the generic ACP runtime.
//!
//! The generic ACP core must stay vendor-neutral: it never branches on provider names. A handful
//! of agents still emit non-standard extension traffic (for example a rate-limit/retry frame) or
//! benefit from a negotiated preference that has no standard ACP primitive. [`AcpFlavorHook`] is
//! the single, deliberately narrow seam for those cases. Every method is a no-op by default, and
//! the runtime treats a missing hook exactly like an injected empty one, so unwired deployments
//! behave identically to the pre-hook engine.
//!
//! Only three seams exist:
//! 1. [`AcpFlavorHook::supplement_capabilities`] — adjust negotiated capability metadata.
//! 2. [`AcpFlavorHook::convert_extension_notification`] — translate one non-standard
//!    notification frame into a standard [`ProviderEvent`].
//! 3. [`AcpFlavorHook::preferred_mcp_transport`] — express a preferred MCP transport.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    events::ProviderEvent,
    ids::{ProviderInstanceId, ThreadId, TurnId},
    provider::ProviderCapabilities,
};

/// MCP transport families a negotiated ACP agent may accept from the host.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AcpMcpTransport {
    /// Child-process stdio transport (every ACP agent supports it).
    Stdio,
    /// Streamable HTTP transport.
    Http,
    /// Legacy server-sent-events transport.
    Sse,
}

/// Context available to a flavor-hook seam for one notification frame.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct AcpFlavorContext {
    /// Application thread the frame belongs to.
    pub thread_id: ThreadId,
    /// Active turn, when the frame arrived during a prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<TurnId>,
    /// Owning provider instance (routing key for instance-scoped events).
    pub instance_id: ProviderInstanceId,
}

/// A notification frame the generic core could not translate on its own.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct AcpExtensionNotification {
    /// JSON-RPC method name (for example `session/update`).
    pub method: String,
    /// Raw JSON-RPC params, untouched and un-reshaped by the generic core.
    pub params: serde_json::Value,
}

/// Optional dialect hook. All three seams are no-ops by default.
pub trait AcpFlavorHook: Send + Sync {
    /// Seam 1: supplement or override negotiated capability metadata after `initialize`.
    ///
    /// `negotiated` is the agent's raw `agentCapabilities` JSON. The default keeps `capabilities`
    /// unchanged.
    fn supplement_capabilities(
        &self,
        _capabilities: &mut ProviderCapabilities,
        _negotiated: &serde_json::Value,
    ) {
    }

    /// Seam 2: translate one non-standard notification into a standard [`ProviderEvent`].
    ///
    /// Returning `None` (the default) leaves the frame unobserved, matching the pre-hook engine.
    fn convert_extension_notification(
        &self,
        _notification: &AcpExtensionNotification,
        _context: &AcpFlavorContext,
    ) -> Option<ProviderEvent> {
        None
    }

    /// Seam 3: express a preferred MCP transport among the transports the agent offers.
    ///
    /// Returning `None` (the default) keeps the host-configured server order untouched.
    fn preferred_mcp_transport(&self, _offered: &[AcpMcpTransport]) -> Option<AcpMcpTransport> {
        None
    }
}

/// Zero-sized no-op hook, for callers that prefer an explicit value over `None`.
#[derive(Clone, Copy, Debug, Default)]
pub struct EmptyAcpFlavorHook;

impl AcpFlavorHook for EmptyAcpFlavorHook {}

#[cfg(test)]
#[path = "acp_flavor_tests.rs"]
mod tests;
