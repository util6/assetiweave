use std::path::PathBuf;

use agent_client_protocol::schema::v1::{
    AgentCapabilities, McpServer, McpServerHttp, McpServerSse, McpServerStdio,
};

use super::McpBridge;

fn stdio() -> McpServer {
    McpServer::Stdio(McpServerStdio::new(
        "memory",
        PathBuf::from("/usr/bin/server"),
    ))
}

fn http() -> McpServer {
    McpServer::Http(McpServerHttp::new("http", "https://example.test/mcp"))
}

fn sse() -> McpServer {
    McpServer::Sse(McpServerSse::new("sse", "https://example.test/sse"))
}

#[test]
fn always_forwards_stdio_servers() {
    let bridge = McpBridge::new(vec![stdio()]);
    let servers = bridge.for_agent(&AgentCapabilities::default());
    assert_eq!(servers.len(), 1);
}

#[test]
fn drops_http_and_sse_when_not_advertised() {
    let bridge = McpBridge::new(vec![stdio(), http(), sse()]);
    let servers = bridge.for_agent(&AgentCapabilities::default());
    assert_eq!(servers.len(), 1);
    assert!(matches!(servers[0], McpServer::Stdio(_)));
}

#[test]
fn forwards_advertised_transports() {
    let bridge = McpBridge::new(vec![stdio(), http(), sse()]);
    let mut capabilities = AgentCapabilities::default();
    capabilities.mcp_capabilities.http = true;
    capabilities.mcp_capabilities.sse = true;
    assert_eq!(bridge.for_agent(&capabilities).len(), 3);
}
