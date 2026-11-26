use super::manifest::{WebPluginMode, WEB_PLUGIN_PROTOCOL_V2};
use crate::backend::domain::{
    AccountCredentialSnapshot, CredentialCookie, NormalizedConversationSession,
};
use crate::backend::infrastructure::error::{InfraError, InfraResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebPluginAction {
    Login,
    Whoami,
    Sync,
}

impl WebPluginAction {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Login => "login",
            Self::Whoami => "whoami",
            Self::Sync => "sync",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebPluginInteractiveReason {
    Challenge,
    LoginRequired,
}

impl WebPluginInteractiveReason {
    pub const fn account_error_code(self) -> &'static str {
        match self {
            Self::Challenge => "challenge_required",
            Self::LoginRequired => "session_expired",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebPluginResultStatus {
    Ok,
    Error,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct WebPluginCredentialsInput {
    #[serde(default)]
    pub cookies: Vec<CredentialCookie>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra: Option<Value>,
}

impl WebPluginCredentialsInput {
    pub fn from_snapshot(snapshot: &AccountCredentialSnapshot) -> Self {
        Self {
            cookies: snapshot
                .cookie_jar
                .as_ref()
                .map(|jar| jar.cookies.clone())
                .unwrap_or_default(),
            user_agent: snapshot.user_agent.clone(),
            extra: snapshot.extension.clone(),
        }
    }
}

impl fmt::Debug for WebPluginCredentialsInput {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WebPluginCredentialsInput")
            .field("cookie_count", &self.cookies.len())
            .field("has_user_agent", &self.user_agent.is_some())
            .field("has_extra", &self.extra.is_some())
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebPluginV2Request {
    pub protocol_version: u32,
    pub action: WebPluginAction,
    pub mode: WebPluginMode,
    pub account_id: String,
    pub site_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cdp_endpoint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credentials: Option<WebPluginCredentialsInput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<Value>,
    pub work_dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sdk_path: Option<String>,
}

impl WebPluginV2Request {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        action: WebPluginAction,
        mode: WebPluginMode,
        account_id: impl Into<String>,
        site_id: impl Into<String>,
        target_url: Option<String>,
        cdp_endpoint: Option<String>,
        credentials: Option<WebPluginCredentialsInput>,
        cursor: Option<Value>,
        work_dir: impl Into<String>,
        sdk_path: Option<String>,
    ) -> Self {
        Self {
            protocol_version: WEB_PLUGIN_PROTOCOL_V2,
            action,
            mode,
            account_id: account_id.into(),
            site_id: site_id.into(),
            target_url,
            cdp_endpoint,
            credentials,
            cursor,
            work_dir: work_dir.into(),
            sdk_path,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebPluginIdentityEvent {
    #[serde(default)]
    pub account_identifier: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub expires_at: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebPluginCredentialsUpdatedEvent {
    #[serde(default)]
    pub cookies: Vec<CredentialCookie>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub extra: Option<Value>,
}

impl fmt::Debug for WebPluginCredentialsUpdatedEvent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WebPluginCredentialsUpdatedEvent")
            .field("cookie_count", &self.cookies.len())
            .field("has_user_agent", &self.user_agent.is_some())
            .field("has_extra", &self.extra.is_some())
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebPluginNeedInteractiveEvent {
    pub reason: WebPluginInteractiveReason,
    #[serde(default)]
    pub target_url: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebPluginProgressEvent {
    #[serde(default)]
    pub stage: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub current: Option<u64>,
    #[serde(default)]
    pub total: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WebPluginResultEvent {
    pub status: WebPluginResultStatus,
    #[serde(default)]
    pub sessions: Option<Vec<NormalizedConversationSession>>,
    #[serde(default)]
    pub sessions_file: Option<String>,
    #[serde(default)]
    pub cursor: Option<Value>,
    #[serde(default)]
    pub error_code: Option<String>,
    #[serde(default)]
    pub error_message: Option<String>,
    #[serde(default)]
    pub diagnostics: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WebPluginV2Event {
    Identity(WebPluginIdentityEvent),
    CredentialsUpdated(WebPluginCredentialsUpdatedEvent),
    NeedInteractive(WebPluginNeedInteractiveEvent),
    Progress(WebPluginProgressEvent),
    Result(WebPluginResultEvent),
}

pub fn parse_web_plugin_v2_event_line(line: &str) -> InfraResult<WebPluginV2Event> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Err(InfraError::external("empty web plugin v2 NDJSON line"));
    }
    serde_json::from_str::<WebPluginV2Event>(trimmed).map_err(|error| {
        InfraError::external(format!("invalid web plugin v2 NDJSON event: {error}"))
    })
}

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;
