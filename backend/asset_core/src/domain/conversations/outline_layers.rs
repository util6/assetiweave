use std::collections::HashMap;
use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::subagent::SubagentDispatchAnchor;

/// 对话卡片的语义角色分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CardRole {
    FileChange,
    Plan,
    Command,
    Subagent,
    Ambient,
    Result,
    DefaultFallback,
}

impl CardRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::FileChange => "file_change",
            Self::Plan => "plan",
            Self::Command => "command",
            Self::Subagent => "subagent",
            Self::Ambient => "ambient",
            Self::Result => "result",
            Self::DefaultFallback => "default",
        }
    }

    pub fn from_semantic_role(role: &str) -> Self {
        match role {
            "file_change" | "file-change" => Self::FileChange,
            "plan" => Self::Plan,
            "command" => Self::Command,
            "subagent" | "agent" => Self::Subagent,
            "ambient" => Self::Ambient,
            "result" => Self::Result,
            _ => Self::DefaultFallback,
        }
    }

    pub fn from_card(card_kind: &str, semantic_role: Option<&str>, has_anchor: bool) -> Self {
        if let Some(role) = semantic_role {
            let parsed = Self::from_semantic_role(role);
            if parsed != Self::DefaultFallback {
                return parsed;
            }
        }
        if has_anchor || card_kind == "subagent" || card_kind.ends_with(".subagent") {
            return Self::Subagent;
        }
        if card_kind == "file_change" || card_kind.ends_with(".file_change") {
            return Self::FileChange;
        }
        if card_kind == "plan" || card_kind.ends_with(".plan") {
            return Self::Plan;
        }
        if card_kind == "command" || card_kind.ends_with(".command") {
            return Self::Command;
        }
        if card_kind == "ambient" || card_kind.ends_with(".ambient") {
            return Self::Ambient;
        }
        if card_kind == "result" || card_kind.ends_with(".result") {
            return Self::Result;
        }
        Self::DefaultFallback
    }
}

/// 卡片在当前层级的提取模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CardMode {
    Brief,
    Full,
}

/// 当前层级的答案输出模式（摘要或完整）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum AnswerMode {
    #[default]
    None,
    Digest,
    Full,
}

/// 供卡片提取器消费的标准输入视图。
#[derive(Debug, Clone, Default)]
pub struct CardInput<'a> {
    pub card_kind: &'a str,
    pub semantic_role: Option<&'a str>,
    pub command_label: Option<&'a str>,
    pub status: Option<&'a str>,
    pub file_path: Option<&'a str>,
    pub content: &'a str,
    pub anchor: Option<&'a SubagentDispatchAnchor>,
    pub title: Option<&'a str>,
}

/// 卡片提取策略：只提供纯提取方法，完全不感知系统层数。
pub trait CardExtractor: Send + Sync {
    /// 提取精炼过程字段
    fn brief(&self, card: &CardInput<'_>) -> Option<String>;
    /// 提取完整正文内容
    fn full(&self, card: &CardInput<'_>) -> String;
}

#[derive(Debug, Default)]
pub struct FileChangeExtractor;

impl CardExtractor for FileChangeExtractor {
    fn brief(&self, card: &CardInput<'_>) -> Option<String> {
        if let Some(path) = card.file_path.filter(|s| !s.trim().is_empty()) {
            Some(path.trim().to_string())
        } else if let Some(label) = card.command_label.filter(|s| !s.trim().is_empty()) {
            Some(label.trim().to_string())
        } else if !card.content.trim().is_empty() {
            let first_line = card.content.lines().next().unwrap_or("").trim();
            if !first_line.is_empty() {
                Some(first_line.to_string())
            } else {
                None
            }
        } else {
            None
        }
    }

    fn full(&self, card: &CardInput<'_>) -> String {
        if !card.content.is_empty() {
            card.content.to_string()
        } else if let Some(path) = card.file_path {
            path.to_string()
        } else {
            card.command_label.unwrap_or_default().to_string()
        }
    }
}

#[derive(Debug, Default)]
pub struct CommandExtractor;

impl CardExtractor for CommandExtractor {
    fn brief(&self, card: &CardInput<'_>) -> Option<String> {
        let label = card.command_label?.trim();
        if label.is_empty() {
            return None;
        }
        if let Some(status) = card.status.map(str::trim).filter(|s| !s.is_empty()) {
            if status != "success" && status != "completed" {
                Some(format!("{label} [{status}]"))
            } else {
                Some(label.to_string())
            }
        } else {
            Some(label.to_string())
        }
    }

    fn full(&self, card: &CardInput<'_>) -> String {
        if !card.content.is_empty() {
            card.content.to_string()
        } else {
            card.command_label.unwrap_or_default().to_string()
        }
    }
}

#[derive(Debug, Default)]
pub struct PlanExtractor;

impl CardExtractor for PlanExtractor {
    fn brief(&self, card: &CardInput<'_>) -> Option<String> {
        if let Some(title) = card.title.filter(|s| !s.trim().is_empty()) {
            Some(title.trim().to_string())
        } else if let Some(label) = card.command_label.filter(|s| !s.trim().is_empty()) {
            Some(label.trim().to_string())
        } else if !card.content.trim().is_empty() {
            let first_line = card.content.lines().next().unwrap_or("").trim();
            if !first_line.is_empty() {
                Some(first_line.to_string())
            } else {
                None
            }
        } else {
            None
        }
    }

    fn full(&self, card: &CardInput<'_>) -> String {
        if !card.content.is_empty() {
            card.content.to_string()
        } else {
            card.title
                .or(card.command_label)
                .unwrap_or_default()
                .to_string()
        }
    }
}

#[derive(Debug, Default)]
pub struct SubagentExtractor;

impl CardExtractor for SubagentExtractor {
    fn brief(&self, card: &CardInput<'_>) -> Option<String> {
        if let Some(anchor) = card.anchor {
            let short_id = anchor.short_child_session_id().unwrap_or_default();
            let role = anchor.agent_role.as_deref().unwrap_or("");
            if !short_id.is_empty() {
                if !role.is_empty() {
                    Some(format!("Subagent({role} -> {short_id})"))
                } else {
                    Some(format!("Subagent(-> {short_id})"))
                }
            } else if let Some(title) = anchor.title.as_deref().filter(|s| !s.trim().is_empty()) {
                Some(format!("Subagent({title})"))
            } else {
                Some("Subagent".to_string())
            }
        } else {
            card.command_label
                .filter(|s| !s.trim().is_empty())
                .map(|label| format!("Subagent({label})"))
        }
    }

    fn full(&self, card: &CardInput<'_>) -> String {
        if !card.content.is_empty() {
            card.content.to_string()
        } else if let Some(anchor) = card.anchor {
            let role = anchor.agent_role.as_deref().unwrap_or("subagent");
            let child = anchor.child_session_id.as_deref().unwrap_or("unknown");
            format!("Subagent dispatch: {role} ({child})")
        } else {
            card.command_label.unwrap_or_default().to_string()
        }
    }
}

#[derive(Debug, Default)]
pub struct AmbientExtractor;

impl CardExtractor for AmbientExtractor {
    fn brief(&self, card: &CardInput<'_>) -> Option<String> {
        if let Some(label) = card.command_label.filter(|s| !s.trim().is_empty()) {
            Some(label.trim().to_string())
        } else if let Some(path) = card.file_path.filter(|s| !s.trim().is_empty()) {
            Some(format!("inspect: {path}"))
        } else if !card.content.trim().is_empty() {
            let first_line = card.content.lines().next().unwrap_or("").trim();
            if !first_line.is_empty() {
                Some(first_line.to_string())
            } else {
                None
            }
        } else {
            None
        }
    }

    fn full(&self, card: &CardInput<'_>) -> String {
        card.content.to_string()
    }
}

#[derive(Debug, Default)]
pub struct ResultExtractor;

impl CardExtractor for ResultExtractor {
    fn brief(&self, _card: &CardInput<'_>) -> Option<String> {
        None
    }

    fn full(&self, card: &CardInput<'_>) -> String {
        card.content.to_string()
    }
}

#[derive(Debug, Default)]
pub struct DefaultExtractor;

impl CardExtractor for DefaultExtractor {
    fn brief(&self, card: &CardInput<'_>) -> Option<String> {
        card.command_label
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    }

    fn full(&self, card: &CardInput<'_>) -> String {
        card.content.to_string()
    }
}

/// 卡片提取策略注册表。
///
/// 解析优先级：exact card_kind → semantic_role → DefaultFallback。
#[derive(Clone)]
pub struct CardExtractorRegistry {
    by_kind: HashMap<String, Arc<dyn CardExtractor>>,
    by_role: HashMap<CardRole, Arc<dyn CardExtractor>>,
    default_extractor: Arc<dyn CardExtractor>,
}

impl Default for CardExtractorRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl CardExtractorRegistry {
    pub fn new() -> Self {
        let mut reg = Self {
            by_kind: HashMap::new(),
            by_role: HashMap::new(),
            default_extractor: Arc::new(DefaultExtractor),
        };
        reg.register_role(CardRole::FileChange, Arc::new(FileChangeExtractor));
        reg.register_role(CardRole::Plan, Arc::new(PlanExtractor));
        reg.register_role(CardRole::Command, Arc::new(CommandExtractor));
        reg.register_role(CardRole::Subagent, Arc::new(SubagentExtractor));
        reg.register_role(CardRole::Ambient, Arc::new(AmbientExtractor));
        reg.register_role(CardRole::Result, Arc::new(ResultExtractor));
        reg
    }

    pub fn register_kind(&mut self, kind: impl Into<String>, extractor: Arc<dyn CardExtractor>) {
        self.by_kind.insert(kind.into(), extractor);
    }

    pub fn register_role(&mut self, role: CardRole, extractor: Arc<dyn CardExtractor>) {
        self.by_role.insert(role, extractor);
    }

    pub fn resolve(&self, card_kind: &str, semantic_role: Option<&str>) -> Arc<dyn CardExtractor> {
        // 1. exact card_kind
        if let Some(ext) = self.by_kind.get(card_kind) {
            return Arc::clone(ext);
        }
        // 2. semantic_role
        if let Some(role_str) = semantic_role {
            let role = CardRole::from_semantic_role(role_str);
            if role != CardRole::DefaultFallback {
                if let Some(ext) = self.by_role.get(&role) {
                    return Arc::clone(ext);
                }
            }
        }
        // 检查 card_kind 本身是否映射到标准角色
        let fallback_role = CardRole::from_card(card_kind, semantic_role, false);
        if fallback_role != CardRole::DefaultFallback {
            if let Some(ext) = self.by_role.get(&fallback_role) {
                return Arc::clone(ext);
            }
        }
        // 3. DefaultFallback
        Arc::clone(&self.default_extractor)
    }
}

/// 声明式层级白名单配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LayerSpec {
    pub id: &'static str,
    pub answer_mode: AnswerMode,
    pub roles: &'static [(CardRole, CardMode)],
    pub default_mode: Option<CardMode>,
}

impl LayerSpec {
    pub const fn new(
        id: &'static str,
        answer_mode: AnswerMode,
        roles: &'static [(CardRole, CardMode)],
        default_mode: Option<CardMode>,
    ) -> Self {
        Self {
            id,
            answer_mode,
            roles,
            default_mode,
        }
    }

    pub fn role_mode(&self, role: CardRole) -> Option<CardMode> {
        for &(r, mode) in self.roles {
            if r == role {
                return Some(mode);
            }
        }
        self.default_mode
    }

    pub fn carries_process(&self) -> bool {
        !self.roles.is_empty() || self.default_mode.is_some()
    }

    pub fn carries_answer(&self) -> bool {
        matches!(self.answer_mode, AnswerMode::Digest | AnswerMode::Full)
    }

    pub fn columns(&self) -> Vec<String> {
        let mut columns = vec![
            "index".to_string(),
            "turn_id".to_string(),
            "prompt".to_string(),
        ];
        if self.carries_process() {
            columns.push("activities".to_string());
            columns.push("cards".to_string());
        }
        if self.carries_answer() {
            columns.push("answer".to_string());
        }
        columns.extend(
            crate::backend::domain::conversations::outline_semantics::TURN_ROW_TRAILING_COLUMNS
                .iter()
                .map(|&s| s.to_string()),
        );
        columns
    }
}

/// 默认内置三档配置：
/// • outline (L1): 仅 QA 骨架（短 ID、时间、问题与回答摘要），不输出过程卡片
pub const LAYER_OUTLINE: LayerSpec = LayerSpec::new("outline", AnswerMode::Digest, &[], None);

/// • process (L2): 仅输出 file_change、plan、command、subagent 的 Brief 精炼字段，不包含 ambient 与 result
pub const LAYER_PROCESS: LayerSpec = LayerSpec::new(
    "process",
    AnswerMode::None,
    &[
        (CardRole::FileChange, CardMode::Brief),
        (CardRole::Plan, CardMode::Brief),
        (CardRole::Command, CardMode::Brief),
        (CardRole::Subagent, CardMode::Brief),
    ],
    None,
);

/// • detail (L3): default_mode = Full，按需展开包含 result、subagent 详情、完整 diff 与 ambient 在内的完整卡片
pub const LAYER_DETAIL: LayerSpec =
    LayerSpec::new("detail", AnswerMode::None, &[], Some(CardMode::Full));

pub const LAYERS: &[LayerSpec] = &[LAYER_OUTLINE, LAYER_PROCESS, LAYER_DETAIL];

pub fn find_layer(id: &str) -> Option<&'static LayerSpec> {
    LAYERS.iter().find(|l| l.id.eq_ignore_ascii_case(id.trim()))
}

pub fn available_layer_ids() -> Vec<&'static str> {
    LAYERS.iter().map(|l| l.id).collect()
}

/// 根据卡片、层级与策略注册表提取单条卡片过程描述。
pub fn extract_card_activity(
    card: &CardInput<'_>,
    layer: &LayerSpec,
    registry: &CardExtractorRegistry,
) -> Option<String> {
    let role = CardRole::from_card(card.card_kind, card.semantic_role, card.anchor.is_some());
    let mode = layer.role_mode(role)?;
    let extractor = registry.resolve(card.card_kind, card.semantic_role);
    match mode {
        CardMode::Brief => extractor.brief(card),
        CardMode::Full => {
            let full_str = extractor.full(card);
            if !full_str.is_empty() {
                Some(full_str)
            } else {
                extractor.brief(card)
            }
        }
    }
}

/// 装配单轮 activities 过程清单：去重相邻重复项。
pub fn assemble_turn_activities<'a, I>(
    cards: I,
    layer: &LayerSpec,
    registry: &CardExtractorRegistry,
) -> Vec<String>
where
    I: IntoIterator<Item = CardInput<'a>>,
{
    let mut acts = Vec::new();
    for card in cards {
        if let Some(act) = extract_card_activity(&card, layer, registry) {
            let trimmed = act.trim();
            if !trimmed.is_empty() && acts.last().map(|s: &String| s.as_str()) != Some(trimmed) {
                acts.push(trimmed.to_string());
            }
        }
    }
    acts
}

#[cfg(test)]
#[path = "outline_layers_tests.rs"]
mod tests;
