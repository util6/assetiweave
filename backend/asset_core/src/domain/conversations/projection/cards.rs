use serde_json::{Map, Value};

use super::cards_validation::{
    resolve_renderer, validate_card_kind, validate_schema_version, CardParseMode,
    CONTENT_CARD_SCHEMA_VERSION,
};
use super::error::ProjectionError;
use super::renderer::ConversationCardRenderer;
use crate::backend::domain::{
    ConversationCardKindDefinition, ConversationContentCardDescriptor, ConversationPart,
    ConversationPartRole,
};

/// Internal projection candidate. Cards are not part of the conversation read-model contract;
/// they are converted to source-addressable Content Nodes before a detail DTO is returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationCard {
    pub node_id: String,
    pub part_id: String,
    pub adapter_id: String,
    pub kind: String,
    pub semantic_role: Option<String>,
    pub renderer: ConversationCardRenderer,
    pub role: ConversationPartRole,
    pub body: String,
    pub language: Option<String>,
    pub cwd: Option<String>,
    pub status: Option<String>,
    pub exit_code: Option<i32>,
    pub source_execution_id: Option<String>,
    pub command_label: Option<String>,
    pub translated_body: Option<String>,
    pub legacy_anchor_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedConversationContentCard {
    pub kind: String,
    pub semantic_role: Option<String>,
    pub renderer: ConversationCardRenderer,
    /// 渲染器是否来自数据里的显式声明（`renderer` / `presentation.renderer` / `format`）。
    ///
    /// 只有显式值才允许压过适配器清单的 `default_renderer`；否则渲染器由声明驱动，
    /// 声明缺失时才走「shell 执行痕迹 → `Command`，其余 `Plain`」的最小回退。
    pub renderer_is_explicit: bool,
    pub legacy_suffix: Option<String>,
    pub body: String,
    pub language: Option<String>,
    pub cwd: Option<String>,
    pub status: Option<String>,
    pub exit_code: Option<i32>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ConversationCardProjectionSource<'a> {
    pub content_card: Option<&'a ConversationContentCardDescriptor>,
    pub metadata_json: Option<&'a str>,
    pub text: Option<&'a str>,
    pub language: Option<&'a str>,
    pub command: Option<&'a str>,
    pub cwd: Option<&'a str>,
    pub status: Option<&'a str>,
    pub exit_code: Option<i32>,
}

pub fn project_conversation_content_card(
    part: &ConversationPart,
    adapter_id: &str,
    card_kinds: &[ConversationCardKindDefinition],
) -> Result<Option<ConversationCard>, ProjectionError> {
    let source = ConversationCardProjectionSource {
        content_card: part.content_card.as_ref(),
        metadata_json: part.metadata_json.as_deref(),
        text: part.text.as_deref(),
        language: part.language.as_deref(),
        command: part.command.as_deref(),
        cwd: part.cwd.as_deref(),
        status: part.status.as_deref(),
        exit_code: part.exit_code,
    };
    let Some(card) = project_resolved_content_card(source, card_kinds)? else {
        return Ok(None);
    };
    let mut legacy_anchor_ids = vec![format!("{}-{}", part.id, card.kind)];
    if let Some(legacy_kind) = legacy_kind_from_metadata(part.metadata_json.as_deref()) {
        let kind_anchor = format!("{}-{legacy_kind}", part.id);
        if !legacy_anchor_ids.contains(&kind_anchor) {
            legacy_anchor_ids.push(kind_anchor);
        }
    }
    if let Some(suffix) = card.legacy_suffix.as_deref() {
        let suffix_anchor = format!("{}-{suffix}", part.id);
        if !legacy_anchor_ids.contains(&suffix_anchor) {
            legacy_anchor_ids.push(suffix_anchor);
        }
    }
    Ok(Some(ConversationCard {
        node_id: part.id.clone(),
        part_id: part.id.clone(),
        adapter_id: adapter_id.to_string(),
        kind: card.kind,
        semantic_role: card.semantic_role,
        renderer: card.renderer,
        role: part.role,
        body: card.body,
        language: card.language,
        cwd: card.cwd,
        status: card.status,
        exit_code: card.exit_code,
        source_execution_id: part.source_execution_id.clone(),
        command_label: part.command_label.clone(),
        translated_body: part.translated_text.clone(),
        legacy_anchor_ids,
    }))
}

/// Projects one persisted source Part into the compatibility Card shape.
///
/// Historical `shell_execution_projection` metadata is deliberately ignored.
/// Command splitting is a read-time concern owned by the external Adapter
/// projector and must not alter the canonical Part/Card identity here.
pub fn project_conversation_content_cards(
    part: &ConversationPart,
    adapter_id: &str,
    card_kinds: &[ConversationCardKindDefinition],
) -> Result<Vec<ConversationCard>, ProjectionError> {
    Ok(
        project_conversation_content_card(part, adapter_id, card_kinds)?
            .into_iter()
            .collect(),
    )
}

/// 投影一张内容卡片，语义角色与渲染器由所属适配器的卡片清单声明驱动。
///
/// 反查顺序：原始卡片 `id` 精确命中 → 归一化 `id`（小写、`_`→`-`）命中 →
/// 归一化语义键命中。声明补齐 `semantic_role` 与受控 `default_renderer`；
/// 数据里显式给出的渲染器永远优先。声明缺失时只保留最小安全回退，绝不按卡片名猜角色。
pub fn project_resolved_content_card(
    source: ConversationCardProjectionSource<'_>,
    card_kinds: &[ConversationCardKindDefinition],
) -> Result<Option<ResolvedConversationContentCard>, ProjectionError> {
    let Some(mut card) = resolve_historical_content_card(source)? else {
        return Ok(None);
    };
    let declaration = resolve_card_declaration(card_kinds, &card);
    if card.semantic_role.is_none() {
        card.semantic_role = declaration
            .and_then(|definition| definition.semantic_role.clone())
            .or_else(|| {
                super::cards_validation::legacy_answer_semantic_role(&card.kind)
                    .map(ToString::to_string)
            });
    }
    if !card.renderer_is_explicit {
        if let Some(renderer) = declaration.and_then(controlled_default_renderer) {
            card.renderer = renderer;
        }
    }
    Ok(Some(card))
}

/// 按适配器声明反查卡片种类；只有「恰好一张子卡片」的语义键命中才采信渲染器。
fn resolve_card_declaration<'a>(
    card_kinds: &'a [ConversationCardKindDefinition],
    card: &ResolvedConversationContentCard,
) -> Option<&'a ConversationCardKindDefinition> {
    if let Some(declaration) = card_kinds
        .iter()
        .find(|definition| definition.id == card.kind)
    {
        return Some(declaration);
    }
    let normalized_kind = normalized_semantic_key(&card.kind);
    if let Some(declaration) = card_kinds
        .iter()
        .find(|definition| normalized_semantic_key(&definition.id) == normalized_kind)
    {
        return Some(declaration);
    }
    // 语义键命中：优先数据里显式声明的 `semantic_role`，否则用卡片名末段。
    let key = card
        .semantic_role
        .as_deref()
        .map(normalized_semantic_key)
        .unwrap_or_else(|| normalized_semantic_key(semantic_key_leaf(&card.kind)));
    let candidates: Vec<&ConversationCardKindDefinition> = card_kinds
        .iter()
        .filter(|definition| {
            definition
                .semantic_role
                .as_deref()
                .map(normalized_semantic_key)
                .as_deref()
                == Some(key.as_str())
        })
        .collect();
    candidates
        .iter()
        .copied()
        .find(|definition| definition.default_renderer == card.renderer.as_str())
        .or_else(|| {
            // 同语义键多张子卡片时，渲染器各不相同，不能替数据挑一个。
            let mut iter = candidates.iter();
            let first = iter.next().copied();
            match (first, iter.next()) {
                (Some(first), None) => Some(first),
                _ => None,
            }
        })
}

/// 归一化语义键：忽略大小写，`_` 与 `-` 视同。
fn normalized_semantic_key(value: &str) -> String {
    value.trim().to_ascii_lowercase().replace('_', "-")
}

fn semantic_key_leaf(kind: &str) -> &str {
    kind.rsplit('.').next().unwrap_or(kind).trim()
}

/// 受控 `default_renderer`：必须可解析，且落在清单自声明的 `allowed_renderers` 内。
fn controlled_default_renderer(
    definition: &ConversationCardKindDefinition,
) -> Option<ConversationCardRenderer> {
    if !definition
        .allowed_renderers
        .iter()
        .any(|allowed| allowed == &definition.default_renderer)
    {
        return None;
    }
    super::cards_validation::parse_renderer(&definition.default_renderer).ok()
}

/// 声明缺失的历史遗留数据的最小安全回退。
///
/// 只认两条物理证据：旧包 `*.answer` 终态回答收敛（兼容红线）与 shell 执行痕迹
/// （`command` 字段存在）。其余一律 `Plain`，不再因名字含 `command`/`result`/`code`
/// 而被误判成命令或终端输出。
pub(super) fn legacy_renderer_fallback(
    command: Option<&str>,
    kind: &str,
) -> ConversationCardRenderer {
    if super::cards_validation::legacy_answer_semantic_role(kind).is_some() {
        ConversationCardRenderer::Markdown
    } else if command.is_some() {
        ConversationCardRenderer::Command
    } else {
        ConversationCardRenderer::Plain
    }
}

pub fn resolve_historical_content_card(
    source: ConversationCardProjectionSource<'_>,
) -> Result<Option<ResolvedConversationContentCard>, ProjectionError> {
    resolve_content_card(source, CardParseMode::HistoricalRead)
}

pub fn resolve_content_card(
    source: ConversationCardProjectionSource<'_>,
    mode: CardParseMode,
) -> Result<Option<ResolvedConversationContentCard>, ProjectionError> {
    if let Some(descriptor) = source.content_card {
        if descriptor.schema_version != CONTENT_CARD_SCHEMA_VERSION as u32 {
            return Err(ProjectionError::UnsupportedSchemaVersion {
                expected: CONTENT_CARD_SCHEMA_VERSION,
                actual: Some(descriptor.schema_version as u64),
            });
        }
        validate_card_kind(&descriptor.kind)?;
        let (renderer, renderer_is_explicit) = match descriptor.renderer.as_deref() {
            Some(renderer) => (
                super::cards_validation::parse_renderer(renderer).or_else(|error| match mode {
                    CardParseMode::AdapterBoundary => Err(error),
                    CardParseMode::HistoricalRead => Ok(ConversationCardRenderer::Plain),
                })?,
                true,
            ),
            None => (
                legacy_renderer_fallback(source.command, &descriptor.kind),
                false,
            ),
        };
        let status = source.status.and_then(owned);
        let exit_code = source.exit_code;
        let Some(body) = resolved_card_body(
            default_body(source, renderer),
            renderer,
            status.is_some(),
            exit_code,
        ) else {
            return Ok(None);
        };
        let semantic_role = descriptor.semantic_role.clone();
        return Ok(Some(ResolvedConversationContentCard {
            kind: descriptor.kind.clone(),
            semantic_role,
            renderer,
            renderer_is_explicit,
            legacy_suffix: legacy_suffix_from_metadata(source.metadata_json),
            body,
            language: source.language.and_then(owned),
            cwd: source.cwd.and_then(owned),
            status,
            exit_code,
        }));
    }
    let Some(metadata_json) = source
        .metadata_json
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Ok(None);
    };
    let metadata = serde_json::from_str::<Value>(metadata_json).map_err(|error| {
        ProjectionError::Other(format!("invalid conversation part metadata JSON: {error}"))
    })?;
    let Some(metadata) = metadata.as_object() else {
        return Err(ProjectionError::Other(
            "conversation part metadata must be a JSON object".to_string(),
        ));
    };
    let Some(card) = metadata
        .get("content_card")
        .or_else(|| metadata.get("contentCard"))
    else {
        return Ok(None);
    };
    let card = card.as_object().ok_or_else(|| {
        ProjectionError::Other("conversation content_card must be a JSON object".to_string())
    })?;

    validate_schema_version(card)?;
    let kind = resolve_card_kind(card)?;
    validate_card_kind(&kind)?;
    // 只采信遗留数据里显式给出的值；旧式 `*.answer` 仍收敛为轮次最终回答。
    let semantic_role = optional_string(card, "semantic_role")
        .or_else(|| optional_string(card, "semanticRole"))
        .or_else(|| {
            super::cards_validation::legacy_answer_semantic_role(&kind).map(ToString::to_string)
        });
    if let Some(semantic_role) = semantic_role.as_deref() {
        validate_card_kind(semantic_role)?;
    }
    let (renderer, renderer_is_explicit) = resolve_renderer(card, &kind, source.command, mode)?;
    let legacy_suffix = optional_string(card, "suffix");
    let status = optional_string(card, "status").or_else(|| source.status.and_then(owned));
    let exit_code = optional_i32(card, "exit_code")
        .or_else(|| optional_i32(card, "exitCode"))
        .or(source.exit_code);
    let Some(body) = resolved_card_body(
        optional_string(card, "text").or_else(|| default_body(source, renderer)),
        renderer,
        status.is_some(),
        exit_code,
    ) else {
        return Ok(None);
    };

    Ok(Some(ResolvedConversationContentCard {
        kind,
        semantic_role,
        renderer,
        renderer_is_explicit,
        legacy_suffix,
        body,
        language: optional_string(card, "language").or_else(|| source.language.and_then(owned)),
        cwd: optional_string(card, "cwd").or_else(|| source.cwd.and_then(owned)),
        status,
        exit_code,
    }))
}

fn resolved_card_body(
    value: Option<String>,
    renderer: ConversationCardRenderer,
    has_status: bool,
    exit_code: Option<i32>,
) -> Option<String> {
    if let Some(body) = value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
    {
        return Some(body);
    }
    // 只有状态/退出码、没有正文的卡片依然是真实的过程记录（典型是 shell 执行结果）。
    // 渲染器不再承担「这条记录是否存在」的判断：只要观察到状态或退出码就保留空正文，
    // 否则 `Plain` 形态的 status-only 卡片会被整条丢弃。
    if has_status || exit_code.is_some() {
        return Some(String::new());
    }
    None
}

fn legacy_suffix_from_metadata(metadata_json: Option<&str>) -> Option<String> {
    let metadata = serde_json::from_str::<Value>(metadata_json?).ok()?;
    metadata
        .as_object()?
        .get("content_card")
        .or_else(|| metadata.as_object()?.get("contentCard"))?
        .as_object()
        .and_then(|card| optional_string(card, "suffix"))
}

fn legacy_kind_from_metadata(metadata_json: Option<&str>) -> Option<String> {
    let metadata = serde_json::from_str::<Value>(metadata_json?).ok()?;
    let card = metadata
        .as_object()?
        .get("content_card")
        .or_else(|| metadata.as_object()?.get("contentCard"))?
        .as_object()?;
    optional_string(card, "type")
}

fn resolve_card_kind(card: &Map<String, Value>) -> Result<String, ProjectionError> {
    let kind = optional_string(card, "kind");
    let legacy_type = optional_string(card, "type");
    if let (Some(kind), Some(legacy_type)) = (&kind, &legacy_type) {
        if kind != legacy_type {
            return Err(ProjectionError::LegacyConflict {
                descriptor_kind: kind.clone(),
                legacy_kind: legacy_type.clone(),
            });
        }
    }
    kind.or(legacy_type).ok_or(ProjectionError::MissingCardKind)
}

fn default_body(
    source: ConversationCardProjectionSource<'_>,
    renderer: ConversationCardRenderer,
) -> Option<String> {
    let values = if renderer == ConversationCardRenderer::Command {
        [source.command, source.text]
    } else {
        [source.text, source.command]
    };
    values.into_iter().flatten().find_map(owned)
}

fn optional_string(card: &Map<String, Value>, key: &str) -> Option<String> {
    card.get(key).and_then(Value::as_str).and_then(owned)
}

fn optional_i32(card: &Map<String, Value>, key: &str) -> Option<i32> {
    card.get(key)
        .and_then(Value::as_i64)
        .and_then(|value| i32::try_from(value).ok())
}

fn owned(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

#[cfg(test)]
#[path = "cards_tests.rs"]
mod tests;
