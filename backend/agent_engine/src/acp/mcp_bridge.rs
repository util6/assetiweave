//! MCP server injection bridge.
//!
//! Host-injected MCP servers are forwarded on every `session/new`, `session/load`, and
//! `session/resume`. Transports the negotiated agent does not advertise are dropped instead of
//! failing the session, which keeps generic ACP drivers interoperable across implementations.

use agent_client_protocol::schema::v1::{AgentCapabilities, McpServer};

/// Curated MCP servers to attach to ACP sessions.
#[derive(Clone, Debug, Default)]
pub struct McpBridge {
    servers: Vec<McpServer>,
}

impl McpBridge {
    /// Creates a bridge from host-provided server definitions.
    pub fn new(servers: Vec<McpServer>) -> Self {
        Self { servers }
    }

    /// Returns all configured servers.
    pub fn servers(&self) -> &[McpServer] {
        &self.servers
    }

    /// Filters configured servers by the agent's negotiated MCP capabilities.
    pub fn for_agent(&self, capabilities: &AgentCapabilities) -> Vec<McpServer> {
        self.servers
            .iter()
            .filter(|server| match server {
                McpServer::Stdio(_) => true,
                McpServer::Http(_) => capabilities.mcp_capabilities.http,
                McpServer::Sse(_) => capabilities.mcp_capabilities.sse,
                _ => false,
            })
            .cloned()
            .collect()
    }
}

#[cfg(test)]
#[path = "mcp_bridge_tests.rs"]
mod tests;
