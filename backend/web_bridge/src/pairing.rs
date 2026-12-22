//! 桥接配对、鉴权与状态查询（#410）。
//!
//! 所有写操作都经 `WebBridgeService` 收口：配对码只在进程内存活，令牌明文只在
//! `/v1/pair` 响应出现一次，库内只保存 SHA-256 十六进制摘要。

use super::origin::is_valid_extension_origin;
use super::pairing_code::PairingCodeError;
use super::protocol::{PairRequest, PairResponse};
use super::service::WebBridgeService;
use super::state::WebBridgeState;
use super::store::{
    delete_web_companion_pairing_sqlx, find_web_companion_pairing_by_token_sha256_sqlx,
    insert_web_companion_pairing_sqlx, list_web_companion_pairings_sqlx,
    touch_web_companion_pairing_sqlx, WebCompanionPairing,
};
use super::token::{generate_bearer_token, sha256_hex};
use asset_core::application::{AppError, AppResult};
use chrono::{DateTime, Duration, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// 伴侣实例「在线」的活跃窗口。
pub const COMPANION_ONLINE_WINDOW_SECONDS: i64 = 90;

/// 桥接服务状态快照。
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct WebBridgeStatusView {
    pub server_id: String,
    pub running: bool,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extension_dir: Option<String>,
    pub paired_instance_count: usize,
    pub online_instance_count: usize,
    pub pairing_code_pending: bool,
}

/// 一次配对码生成结果。
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct WebBridgePairingCodeView {
    /// 展示形态 `1234-5678`。
    pub code: String,
    pub expires_in_seconds: u64,
}

/// 一个已配对的伴侣实例（绝不含令牌或其摘要）。
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct WebCompanionInstanceView {
    pub instance_id: String,
    pub browser: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_label: Option<String>,
    pub extension_version: String,
    pub paired_at: String,
    pub last_seen_at: String,
    pub online: bool,
}

/// 鉴权失败原因；路由层据此精确映射 401 / 403。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeAuthError {
    /// 缺少或无效的 Bearer 令牌。
    Unauthorized(String),
    /// `Origin` 非法或与配对时锁定的值不一致。
    Forbidden(String),
}

impl BridgeAuthError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unauthorized(_) => "unauthorized",
            Self::Forbidden(_) => "forbidden",
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Unauthorized(message) | Self::Forbidden(message) => message,
        }
    }
}

impl WebBridgeService {
    fn bridge_state(&self) -> std::sync::Arc<WebBridgeState> {
        self.web_bridge.state()
    }

    /// 返回当前常驻桥接实例 ID（供 `/v1/hello` 经 `WebBridgeService` 读取）。
    pub fn local_web_bridge_server_id(&self) -> String {
        self.bridge_state().server_id().to_string()
    }

    /// 桥接状态查询（桌面端 / Engine 唯一入口）。
    pub async fn local_web_bridge_status(&self) -> AppResult<WebBridgeStatusView> {
        let state = self.bridge_state();
        let listener = state.listener_status();
        let pairings = list_web_companion_pairings_sqlx(self.kernel.pool())
            .await
            .map_err(AppError::Store)?;
        let online = pairings
            .iter()
            .filter(|pairing| is_online(&pairing.last_seen_at))
            .count();
        let port = if listener.port != 0 {
            listener.port
        } else {
            super::server::configured_bridge_port(&self.kernel)
        };
        Ok(WebBridgeStatusView {
            server_id: state.server_id().to_string(),
            running: listener.running,
            port,
            diagnostic: listener.diagnostic,
            extension_dir: resolve_web_companion_extension_dir(),
            paired_instance_count: pairings.len(),
            online_instance_count: online,
            pairing_code_pending: state.has_pending_pairing_code(),
        })
    }

    /// 生成一个内存存活、5 分钟有效、单次消费的 8 位数字配对码。
    pub fn generate_local_web_bridge_pairing_code(&self) -> WebBridgePairingCodeView {
        let (code, expires_in_seconds) = self.bridge_state().issue_pairing_code();
        WebBridgePairingCodeView {
            code,
            expires_in_seconds,
        }
    }

    /// 列出全部已配对实例（不含令牌摘要）。
    pub async fn list_web_companion_instances(&self) -> AppResult<Vec<WebCompanionInstanceView>> {
        let pairings = list_web_companion_pairings_sqlx(self.kernel.pool())
            .await
            .map_err(AppError::Store)?;
        Ok(pairings
            .into_iter()
            .map(|pairing| WebCompanionInstanceView {
                online: is_online(&pairing.last_seen_at),
                instance_id: pairing.instance_id,
                browser: pairing.browser,
                profile_label: pairing.profile_label,
                extension_version: pairing.extension_version,
                paired_at: pairing.paired_at,
                last_seen_at: pairing.last_seen_at,
            })
            .collect())
    }

    /// 按实例独立撤销（解绑）一个已配对伴侣。
    pub async fn revoke_web_companion_instance(&self, instance_id: &str) -> AppResult<bool> {
        let trimmed = instance_id.trim();
        if trimmed.is_empty() {
            return Err(AppError::Validation(
                "instance_id must not be empty".to_string(),
            ));
        }
        delete_web_companion_pairing_sqlx(self.kernel.pool(), trimmed)
            .await
            .map_err(AppError::Store)
    }

    /// `/v1/pair`：消费配对码并签发 32 字节随机 `base64url` Bearer 令牌。
    pub async fn pair_web_companion(
        &self,
        request: &PairRequest,
        origin: &str,
    ) -> Result<PairResponse, BridgeAuthError> {
        if !is_valid_extension_origin(origin) {
            return Err(BridgeAuthError::Forbidden(
                "origin is not a valid browser extension origin".to_string(),
            ));
        }
        let browser = request.browser.trim();
        if browser.is_empty() {
            return Err(BridgeAuthError::Forbidden(
                "browser must not be empty".to_string(),
            ));
        }
        let outcome = self.bridge_state().consume_pairing_code(&request.code);
        if let Err(error) = outcome {
            return Err(BridgeAuthError::Unauthorized(pairing_error_message(error)));
        }
        let token = generate_bearer_token();
        let now = Utc::now().to_rfc3339();
        let pairing = WebCompanionPairing {
            instance_id: Uuid::new_v4().to_string(),
            token_sha256: sha256_hex(&token),
            locked_origin: origin.to_string(),
            browser: browser.to_string(),
            profile_label: request
                .profile_label
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            extension_version: request.extension_version.trim().to_string(),
            paired_at: now.clone(),
            last_seen_at: now,
        };
        insert_web_companion_pairing_sqlx(self.kernel.pool(), &pairing)
            .await
            .map_err(|error| BridgeAuthError::Unauthorized(error.to_string()))?;
        Ok(PairResponse {
            instance_id: pairing.instance_id,
            token,
            server_id: self.bridge_state().server_id().to_string(),
        })
    }

    /// `/v1/ext/*` 的强制鉴权：Bearer SHA-256 命中 + `Origin` 与锁定值逐字节一致。
    pub async fn authenticate_web_companion(
        &self,
        token: Option<&str>,
        origin: Option<&str>,
    ) -> Result<WebCompanionPairing, BridgeAuthError> {
        let token = token
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| BridgeAuthError::Unauthorized("missing bearer token".to_string()))?;
        let origin = origin
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| BridgeAuthError::Forbidden("missing origin header".to_string()))?;
        if !is_valid_extension_origin(origin) {
            return Err(BridgeAuthError::Forbidden(
                "origin is not a valid browser extension origin".to_string(),
            ));
        }
        let pairing =
            find_web_companion_pairing_by_token_sha256_sqlx(self.kernel.pool(), &sha256_hex(token))
                .await
                .map_err(|error| BridgeAuthError::Unauthorized(error.to_string()))?
                .ok_or_else(|| BridgeAuthError::Unauthorized("unknown bearer token".to_string()))?;
        if pairing.locked_origin != origin {
            return Err(BridgeAuthError::Forbidden(
                "origin does not match the paired origin".to_string(),
            ));
        }
        let now = Utc::now().to_rfc3339();
        let _ =
            touch_web_companion_pairing_sqlx(self.kernel.pool(), &pairing.instance_id, &now).await;
        Ok(pairing)
    }

    /// 某实例是否在 90 秒活跃窗口内（供状态查询与 `companion_offline` 判定复用）。
    pub async fn has_online_web_companion(&self) -> AppResult<bool> {
        let pairings = list_web_companion_pairings_sqlx(self.kernel.pool())
            .await
            .map_err(AppError::Store)?;
        Ok(pairings
            .iter()
            .any(|pairing| is_online(&pairing.last_seen_at)))
    }
}

fn pairing_error_message(error: PairingCodeError) -> String {
    match error {
        PairingCodeError::Missing => "no pairing code is pending".to_string(),
        PairingCodeError::Expired => "pairing code expired".to_string(),
        PairingCodeError::Invalid => "pairing code does not match".to_string(),
        PairingCodeError::Locked => "pairing code invalidated by too many failures".to_string(),
    }
}

fn is_online(last_seen_at: &str) -> bool {
    let Ok(parsed) = DateTime::parse_from_rfc3339(last_seen_at) else {
        return false;
    };
    let elapsed = Utc::now().signed_duration_since(parsed.with_timezone(&Utc));
    elapsed >= Duration::zero() && elapsed <= Duration::seconds(COMPANION_ONLINE_WINDOW_SECONDS)
}

fn resolve_web_companion_extension_dir() -> Option<String> {
    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        roots.push(exe);
    }
    if let Some(manifest_dir) = option_env!("CARGO_MANIFEST_DIR") {
        roots.push(std::path::PathBuf::from(manifest_dir));
    }

    for root in &roots {
        for ancestor in root.ancestors() {
            let dist = ancestor.join("extensions/web-companion/dist");
            if dist.join("manifest.json").is_file() {
                return Some(dist.to_string_lossy().into_owned());
            }
        }
    }
    for root in &roots {
        for ancestor in root.ancestors() {
            let source = ancestor.join("extensions/web-companion");
            if source.join("manifest.json").is_file() {
                return Some(source.to_string_lossy().into_owned());
            }
        }
    }
    None
}

#[cfg(test)]
#[path = "pairing_tests.rs"]
mod tests;
