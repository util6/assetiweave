//! 跨端 HTTP 线级协议契约（#410）。
//!
//! 本文件是与伴侣浏览器扩展工单共享的**逐字段**契约，任何字段名或可空性都不得
//! 单方面改动。统一 JSON 信封：
//!
//! ```text
//! { "ok": true,  "data": T }
//! { "ok": false, "error": { "code": string, "message": string } }
//! ```
//!
//! HTTP 204（长轮询超时空闲）是唯一不带信封的响应。

use crate::backend::domain::NormalizedConversationSession;
use crate::backend::infrastructure::web_bridge::{CompanionSiteReport, CompanionSyncTask};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// 协议版本号；与伴侣扩展锁定的常量。
pub const BRIDGE_PROTOCOL_VERSION: u32 = 1;

/// 服务端版本标识（随应用版本，不参与协议协商）。
pub const BRIDGE_SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 成功信封。
pub fn envelope_ok<T: Serialize>(data: T) -> Value {
    json!({ "ok": true, "data": data })
}

/// 失败信封。
pub fn envelope_err(code: &str, message: impl Into<String>) -> Value {
    json!({
        "ok": false,
        "error": { "code": code, "message": message.into() }
    })
}

#[derive(Debug, Clone, Deserialize)]
pub struct HelloRequest {
    pub client: String,
    pub extension_version: String,
    pub protocol_version: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct HelloResponse {
    pub server_id: String,
    pub server_version: String,
    pub protocol_version: u32,
    pub paired: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PairRequest {
    pub code: String,
    pub browser: String,
    #[serde(default)]
    pub profile_label: Option<String>,
    pub extension_version: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PairResponse {
    pub instance_id: String,
    /// 明文 Bearer 令牌，只在本次响应出现一次。
    pub token: String,
    pub server_id: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DiscoveredAccount {
    pub site_id: String,
    pub account_identifier: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PollRequest {
    #[serde(default)]
    pub poll_mode: Option<String>,
    #[serde(default)]
    pub supported_sites: Vec<String>,
    #[serde(default)]
    pub inflight_task_ids: Vec<String>,
    #[serde(default)]
    pub discovered_accounts: Option<Vec<DiscoveredAccount>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DisabledAccountRef {
    pub site_id: String,
    pub account_identifier: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CursorRef {
    pub site_id: String,
    pub account_identifier: String,
    pub cursor: Option<Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SyncConfig {
    pub enabled_sites: Vec<String>,
    pub disabled_accounts: Vec<DisabledAccountRef>,
    pub cursors: Vec<CursorRef>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PollResponse {
    pub sync_config: SyncConfig,
    pub task: Option<CompanionSyncTask>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct IngestAccount {
    pub account_identifier: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct IngestRequest {
    #[serde(default)]
    pub task_id: Option<String>,
    pub site_id: String,
    pub account: IngestAccount,
    #[serde(default)]
    pub sessions: Vec<NormalizedConversationSession>,
    #[serde(default)]
    pub cursor: Option<Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct IngestResponse {
    pub account_id: String,
    pub imported_sessions: usize,
    pub changed_sessions: usize,
    pub skipped_sessions: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TaskResultRequest {
    pub status: String,
    #[serde(default)]
    pub site_reports: Vec<CompanionSiteReport>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskResultResponse {
    pub settled: bool,
}
