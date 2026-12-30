use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::adapter_types::ConversationSourceKind;
use super::links::ConversationContentCardDescriptor;
use crate::pricing::usage::TurnUsage;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationPartRole {
    User,
    Assistant,
    Tool,
    System,
}

impl ConversationPartRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
            Self::Tool => "tool",
            Self::System => "system",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationPartKind {
    Text,
    CodeBlock,
    Command,
    Tool,
    FileChange,
    Subagent,
    Metadata,
}

impl ConversationPartKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::CodeBlock => "code",
            Self::Command => "command",
            Self::Tool => "tool",
            Self::FileChange => "file_change",
            Self::Subagent => "subagent",
            Self::Metadata => "metadata",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationSyncStatus {
    Running,
    #[default]
    Completed,
    PartialSuccess,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionSyncFailure {
    pub session_external_id: String,
    pub stage: String,
    pub error_code: String,
    pub error_message: String,
    pub retryable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionSyncWarning {
    pub session_external_id: Option<String>,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConversationStream {
    pub id: String,
    pub adapter_id: String,
    pub name: String,
    pub kind: ConversationSourceKind,
    pub location: String,
    pub config_json: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConversationSession {
    pub id: String,
    pub source_id: String,
    pub adapter_id: String,
    pub external_id: String,
    pub title: String,
    pub project_path: Option<String>,
    pub started_at: Option<String>,
    pub updated_at: Option<String>,
    pub source_locator: Option<String>,
    pub source_fingerprint: Option<String>,
    pub missing: bool,
    pub created_at: String,
    pub imported_at: String,
    #[serde(default = "default_execution_origin")]
    pub execution_origin: String,
    #[serde(default)]
    pub execution_purpose: Option<String>,
    #[serde(default = "default_user_visible")]
    pub user_visible: bool,
    #[serde(default)]
    pub last_cwd: Option<String>,
}

fn default_execution_origin() -> String {
    "user".to_string()
}

fn default_user_visible() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct ConversationTurn {
    pub id: String,
    pub session_id: String,
    pub turn_index: i64,
    #[serde(alias = "user_text")]
    pub prompt: String,
    pub title: Option<String>,
    /// 该轮交互真实发生的时刻。
    ///
    /// 落库强制非空：回滚重聊后总轮数可能不增反减，消费方只能靠时间戳
    /// 分辨哪些轮次是回滚后新产生的。
    pub started_at: String,
    pub ended_at: Option<String>,
    pub imported_at: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub process: Option<String>,
    #[serde(default)]
    pub response: Option<String>,
    #[serde(default, alias = "execution_origin")]
    pub turn_kind: Option<String>,
    #[serde(default, alias = "subagent_name")]
    pub agent_role: Option<String>,
    #[serde(default)]
    pub parent_turn_id: Option<String>,
    /// 当轮 Token 用量事实（紧凑落 `conversation_turns.usage_json`；网页记录恒为 `None`）。
    #[serde(default)]
    pub usage: Option<TurnUsage>,
    /// 系统触发轮标记：当前唯一合法非空值 `"system"`，普通轮次缺省。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_kind: Option<String>,
    /// 系统触发的根标签名（如 `"task-notification"`），仅在系统轮时附带。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_tag: Option<String>,
}

impl ConversationTurn {
    pub fn user_text(&self) -> &str {
        &self.prompt
    }

    pub fn is_subagent(&self) -> bool {
        matches!(self.turn_kind.as_deref(), Some("subagent") | Some("agent"))
    }

    pub fn is_continuation(&self) -> bool {
        matches!(
            self.turn_kind.as_deref(),
            Some("continuation") | Some("main_continuation")
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConversationPart {
    pub id: String,
    pub turn_id: String,
    pub part_index: i64,
    pub role: ConversationPartRole,
    pub kind: ConversationPartKind,
    pub text: Option<String>,
    pub language: Option<String>,
    pub command: Option<String>,
    pub cwd: Option<String>,
    pub status: Option<String>,
    pub exit_code: Option<i32>,
    pub command_label: Option<String>,
    pub source_execution_id: Option<String>,
    pub content_card: Option<ConversationContentCardDescriptor>,
    pub metadata_json: Option<String>,
    pub translated_text: Option<String>,
    pub signal: Option<String>,
    pub tool_name: Option<String>,
    pub file_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConversationSyncRun {
    pub id: String,
    pub source_id: Option<String>,
    pub adapter_id: Option<String>,
    pub status: ConversationSyncStatus,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub session_count: i64,
    pub turn_count: i64,
    pub warning_count: i64,
    pub error_message: Option<String>,
}
