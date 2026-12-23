//! Read-only stdio MCP bridge for Memory Recall Agents.

use asset_core::host::path_utils::app_db_path;
use asset_service::memory::{
    MemoryRecallContentReference, MemoryRecallSearchParams, MemoryRecallSessionGetParams,
    MemoryRecordKind,
};

/// Runs the session-scoped read-only MCP bridge for Recall Agents.
/// The bridge intentionally exposes search and locator reads only; mutation
/// commands are not part of this protocol surface.
// Explicit host/env/process entrypoint boundary (ADR-0029 T05).
#[allow(clippy::disallowed_methods)]
pub async fn run_memory_recall_mcp_stdio_async() -> Result<(), String> {
    let db_path = app_db_path()
        .map_err(|error| format!("failed to resolve Memory Recall MCP db path: {error}"))?;
    let runtime =
        asset_service::AppService::bootstrap_runtime(db_path, asset_service::RuntimeRole::Cli)
            .await
            .map_err(|error| format!("failed to initialize Memory Recall MCP runtime: {error}"))?;
    let service = asset_service::AppService::from_runtime(&runtime);
    let session_id = std::env::var("ASSETIWEAVE_MEMORY_RECALL_SESSION_ID").unwrap_or_default();
    if session_id.trim().is_empty() {
        return Err("Memory Recall MCP session is missing".to_string());
    }
    run_memory_recall_mcp_loop(&service, &session_id).await
}

async fn run_memory_recall_mcp_loop(
    service: &asset_service::AppService,
    session_id: &str,
) -> Result<(), String> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut stdout = tokio::io::BufWriter::new(tokio::io::stdout());
    while let Some(line) = lines.next_line().await.map_err(|error| error.to_string())? {
        if line.trim().is_empty() {
            continue;
        }
        let request: serde_json::Value =
            serde_json::from_str(&line).map_err(|error| error.to_string())?;
        let id = request.get("id").cloned();
        let method = request
            .get("method")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        if method.starts_with("notifications/") {
            continue;
        }
        let result = match method {
            "initialize" => Ok(memory_recall_mcp_initialize_result()),
            "tools/list" => Ok(memory_recall_mcp_tools_result()),
            "tools/call" => {
                memory_recall_mcp_call(
                    service,
                    session_id,
                    request.get("params").unwrap_or(&serde_json::Value::Null),
                )
                .await
            }
            _ => Err("unsupported Memory Recall MCP method".to_string()),
        };
        let response = match (id, result) {
            (Some(id), Ok(result)) => {
                serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": result })
            }
            (Some(id), Err(error)) => serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32001, "message": error }
            }),
            (None, _) => continue,
        };
        let encoded = serde_json::to_vec(&response).map_err(|error| error.to_string())?;
        stdout
            .write_all(&encoded)
            .await
            .map_err(|error| error.to_string())?;
        stdout
            .write_all(b"\n")
            .await
            .map_err(|error| error.to_string())?;
        stdout.flush().await.map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn memory_recall_mcp_initialize_result() -> serde_json::Value {
    serde_json::json!({
        "protocolVersion": "2025-06-18",
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "assetiweave-memory-recall", "version": env!("CARGO_PKG_VERSION") }
    })
}

pub(crate) fn memory_recall_mcp_tools_result() -> serde_json::Value {
    let object = |properties: serde_json::Value, required: &[&str]| {
        serde_json::json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false
        })
    };
    serde_json::json!({
        "tools": [
            {
                "name": "memory_recall_search",
                "description": "Search Conversation facts with the Recall scope. This tool is read-only.",
                "inputSchema": object(serde_json::json!({
                    "query": { "type": "string" },
                    "since": { "type": ["string", "null"] },
                    "until": { "type": ["string", "null"] },
                    "file": { "type": ["string", "null"] },
                    "command": { "type": ["string", "null"] },
                    "error": { "type": ["string", "null"] },
                    "limit": { "type": ["integer", "null"] }
                }), &["query"])
            },
            {
                "name": "memory_recall_block",
                "description": "Read one exact Conversation content locator returned by search. This tool is read-only.",
                "inputSchema": object(serde_json::json!({
                    "record_kind": { "type": "string", "enum": ["session", "web"] },
                    "session_id": { "type": "string" },
                    "turn_id": { "type": "string" },
                    "part_id": { "type": ["string", "null"] },
                    "block_id": { "type": "string" }
                }), &["record_kind", "session_id", "turn_id", "block_id"])
            }
        ]
    })
}

async fn memory_recall_mcp_call(
    service: &asset_service::AppService,
    recall_session_id: &str,
    params: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    let name = params
        .get("name")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    let session = service
        .memory()
        .get_memory_recall_session(MemoryRecallSessionGetParams {
            session_id: recall_session_id.to_string(),
        })
        .await
        .map_err(|error| error.view().message)?;
    let string = |key: &str| {
        arguments
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
    };
    let value = match name {
        "memory_recall_search" => serde_json::to_value(
            service
                .memory()
                .search_memory_recall(MemoryRecallSearchParams {
                    query: string("query").ok_or_else(|| "missing Recall query".to_string())?,
                    scope: session.scope.clone(),
                    since: string("since"),
                    until: string("until"),
                    file: string("file"),
                    command: string("command"),
                    error: string("error"),
                    limit: arguments
                        .get("limit")
                        .and_then(serde_json::Value::as_u64)
                        .map(|value| value as usize),
                    offset: Some(0),
                })
                .await
                .map_err(|error| error.view().message)?,
        )
        .map_err(|error| error.to_string())?,
        "memory_recall_block" => {
            let record_kind: MemoryRecordKind = serde_json::from_value(serde_json::json!(string(
                "record_kind"
            )
            .ok_or_else(|| "missing record_kind".to_string())?))
            .map_err(|error| error.to_string())?;
            let turn_id = string("turn_id").ok_or_else(|| "missing turn_id".to_string())?;
            let block_id = string("block_id").ok_or_else(|| "missing block_id".to_string())?;
            let reference = MemoryRecallContentReference {
                record_kind,
                session_id: string("session_id").unwrap_or_default(),
                turn_id,
                part_id: string("part_id"),
                block_id,
            };
            let block = service
                .memory()
                .load_memory_recall_block(&session.scope, &reference)
                .await
                .map_err(|error| error.view().message)?;
            serde_json::to_value(block).map_err(|error| error.to_string())?
        }
        _ => return Err(format!("unsupported Memory Recall MCP tool: {name}")),
    };
    Ok(serde_json::json!({
        "content": [{ "type": "text", "text": serde_json::to_string(&value).map_err(|error| error.to_string())? }]
    }))
}
