use crate::backend::domain::{Account, AccountStatus, WebSyncAccountConfig};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// 账号读模型：主记录 + 可选的网页同步扩展配置。
///
/// 路径字段保留 `*_stored_path` 命名，提醒消费方这是 ADR-0020 便携锚点，
/// 需要真实路径时必须经 `expand_path` 展开。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AccountView {
    pub account: Account,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_sync: Option<WebSyncAccountConfig>,
}

impl AccountView {
    pub fn new(account: Account, web_sync: Option<WebSyncAccountConfig>) -> Self {
        Self { account, web_sync }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AccountDeleteResult {
    pub account_id: String,
    pub purged_history: bool,
    pub removed_credentials: bool,
    pub removed_profile_directory: bool,
}

/// 单账号验证结果（Spec 1 只做凭据完整性与契约校验，Spec 2 接入运行时 `whoami`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AccountVerifyResult {
    pub account_id: String,
    pub status: AccountStatus,
    pub verified: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}
