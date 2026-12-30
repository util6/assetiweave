use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::serde_utils::deserialize_optional_metadata_json;
use super::{ConversationContentCardDescriptor, ConversationPartKind, ConversationPartRole};
use crate::pricing::usage::TurnUsage;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct NormalizedConversationSession {
    pub external_id: String,
    pub title: Option<String>,
    pub project_path: Option<String>,
    pub started_at: Option<String>,
    pub updated_at: Option<String>,
    pub source_locator: Option<String>,
    pub source_fingerprint: Option<String>,
    pub turns: Vec<NormalizedConversationTurn>,
    #[serde(default)]
    pub execution_origin: Option<String>,
    #[serde(default)]
    pub execution_purpose: Option<String>,
    #[serde(default)]
    pub user_visible: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct NormalizedSkillMention {
    pub slug: String,
    pub syntax_kind: String,
    #[serde(default)]
    pub raw_token: Option<String>,
    #[serde(default)]
    pub char_start: Option<i64>,
    #[serde(default)]
    pub char_end: Option<i64>,
    #[serde(default)]
    pub explicit_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct NormalizedConversationTurn {
    /// 宿主侧的临时轮次源键。
    ///
    /// 仅在单次会话导入期间用于在内存里把子代理轮次的 `parent_external_id`
    /// 解析成父轮次主键，不落库；宿主没有天然消息 ID 时留空即可。
    #[serde(default)]
    pub external_id: Option<String>,
    pub turn_index: i64,
    /// 本轮 Prompt 原文；适配器仍以 `user_text` 发包，靠别名保持向后兼容。
    #[serde(alias = "user_text")]
    pub prompt: String,
    pub title: Option<String>,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    pub parts: Vec<NormalizedConversationPart>,
    #[serde(default, alias = "execution_origin")]
    pub turn_kind: Option<String>,
    #[serde(default, alias = "subagent_name")]
    pub agent_role: Option<String>,
    #[serde(default, alias = "parent_turn_id", alias = "parent_external_id")]
    pub parent_external_id: Option<String>,
    /// 适配器在 `read_session` 里带出的当轮 Token 用量；缺省表示该轮没有权威用量。
    #[serde(default)]
    pub usage: Option<TurnUsage>,
    /// 轮次起始输入的种类标记；当前唯一合法非空值为 `"system"`。
    ///
    /// 普通用户轮与子代理会话委派轮必须保持缺省（`None`），由 Adapter 按严格
    /// XML 白名单判定后稀疏下发；后端只做合法性归一。
    #[serde(default, deserialize_with = "deserialize_prompt_kind")]
    pub prompt_kind: Option<String>,
    /// 系统触发的根标签名（如 `"task-notification"`）；仅在 `prompt_kind == "system"` 时附带。
    #[serde(default, deserialize_with = "deserialize_prompt_tag")]
    pub prompt_tag: Option<String>,
    /// 适配器公共策略层提取的确定性 Prompt Skill 提及（可选，默认空）。
    #[serde(default)]
    pub skill_mentions: Vec<NormalizedSkillMention>,
}

/// 把适配器下发的原始 `prompt_kind` 归一为唯一合法值：大小写不敏感地接受 `"system"`，
/// 空串、未知值与 `None` 一律归一为 `None`，避免脏值污染稀疏 `process` JSON。
pub fn normalize_prompt_kind(raw: Option<&str>) -> Option<String> {
    let normalized = raw?.trim().to_ascii_lowercase();
    (normalized == "system").then_some(normalized)
}

/// 把适配器下发的 `prompt_tag` 去掉前后空白与 XML 尖括号，并限制在上限 64 字符内。
pub fn normalize_prompt_tag(raw: Option<&str>) -> Option<String> {
    let cleaned: String = raw?
        .trim()
        .chars()
        .filter(|ch| *ch != '<' && *ch != '>')
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        return None;
    }
    Some(cleaned.chars().take(64).collect())
}

fn deserialize_prompt_kind<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = Option::<String>::deserialize(deserializer)?;
    Ok(normalize_prompt_kind(raw.as_deref()))
}

fn deserialize_prompt_tag<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = Option::<String>::deserialize(deserializer)?;
    Ok(normalize_prompt_tag(raw.as_deref()))
}

impl NormalizedConversationTurn {
    pub fn new(external_id: impl Into<String>, turn_index: i64, prompt: impl Into<String>) -> Self {
        Self {
            external_id: Some(external_id.into()),
            turn_index,
            prompt: prompt.into(),
            ..Default::default()
        }
    }

    /// 供没有天然轮次源键的宿主构造输入。
    pub fn positional(turn_index: i64, prompt: impl Into<String>) -> Self {
        Self {
            turn_index,
            prompt: prompt.into(),
            ..Default::default()
        }
    }

    /// 归一后的临时源键：空白字符串视同没有源键。
    pub fn source_key(&self) -> Option<&str> {
        self.external_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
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

/// 把纯数字 Unix 秒（<=10 位）/ 毫秒（11..=13 位）/ 微秒（14..=16 位）时间戳转为 UTC RFC3339。
/// 非纯数字或越界值原样返回，避免破坏已有 RFC3339 字符串。
pub fn normalize_turn_timestamp(raw: &str) -> String {
    let trimmed = raw.trim();
    if (9..=16).contains(&trimmed.len()) && trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
        if let Ok(value) = trimmed.parse::<i64>() {
            let parsed = if trimmed.len() <= 10 {
                chrono::DateTime::from_timestamp(value, 0)
            } else if trimmed.len() <= 13 {
                chrono::DateTime::from_timestamp_millis(value)
            } else {
                chrono::DateTime::from_timestamp_micros(value)
            };
            if let Some(dt) = parsed {
                return dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            }
        }
    }
    trimmed.to_string()
}

/// 轮次开始时间的兜底链。
///
/// 轮次原生时间 → 会话更新时间 → 会话开始时间 → 本次导入时间，确保落库值恒为非空，
/// 并把纯数字 Unix 时间戳统一规范化为 UTC RFC3339：
/// 消费方（如 Memory 与用量看板 `julianday()` 过滤）依赖统一时间格式。
pub fn resolve_turn_started_at(
    turn_started_at: Option<&str>,
    session_updated_at: Option<&str>,
    session_started_at: Option<&str>,
    imported_at: &str,
) -> String {
    let chosen = [
        turn_started_at,
        session_updated_at,
        session_started_at,
        Some(imported_at),
    ]
    .into_iter()
    .flatten()
    .map(str::trim)
    .find(|value| !value.is_empty())
    .unwrap_or(imported_at);
    normalize_turn_timestamp(chosen)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NormalizedConversationPart {
    pub role: ConversationPartRole,
    pub kind: ConversationPartKind,
    pub text: Option<String>,
    pub language: Option<String>,
    pub command: Option<String>,
    pub cwd: Option<String>,
    pub status: Option<String>,
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub command_label: Option<String>,
    #[serde(default)]
    pub source_execution_id: Option<String>,
    #[serde(default, alias = "contentCard")]
    pub content_card: Option<ConversationContentCardDescriptor>,
    #[serde(default, deserialize_with = "deserialize_optional_metadata_json")]
    pub metadata_json: Option<String>,
}

#[cfg(test)]
#[path = "normalized_tests.rs"]
mod tests;
