//! 底座模型标签词典、校验与 Session 级标签汇总纯逻辑。
//!
//! 标签词典以有序数组保存在 `model_pricing_metadata`（`key = 'model_tags_v1'`），
//! 数组下标直接代表展示与聚合优先级；底座打标结果稀疏存储在
//! `local_model_pricing.tag_ids_json`。

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};

use super::local_pricing::LocalPricingResolver;

pub const MAX_MODEL_TAGS_PER_TENANT: usize = 50;
pub const MAX_MODEL_TAG_NAME_CHARS: usize = 32;

/// 严格对齐前端 `badgeRecipe` 的 6 种语义色调。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelTagTone {
    Primary,
    Update,
    Create,
    Remove,
    Conflict,
    Neutral,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ModelTagDefinitionDto {
    pub id: String,
    pub name: String,
    pub color_tone: ModelTagTone,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ModelTagUpsertInputDto {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub color_tone: ModelTagTone,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SessionModelTagSummaryDto {
    pub id: String,
    pub name: String,
    pub color_tone: ModelTagTone,
    pub turn_count: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub matched_models: Vec<String>,
}

/// Session 级模型轮次统计输入，隔离 store 聚合与纯汇总逻辑。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionModelCountInput {
    pub raw_model: String,
    pub non_system_count: usize,
    pub total_count: usize,
}

/// 归一化并校验标签名称（去首尾空白、非空、不超过 32 个 Unicode 字符）。
pub fn normalize_model_tag_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("标签名称不能为空".to_string());
    }
    if trimmed.chars().count() > MAX_MODEL_TAG_NAME_CHARS {
        return Err(format!(
            "标签名称不能超过 {MAX_MODEL_TAG_NAME_CHARS} 个字符"
        ));
    }
    Ok(trimmed.to_string())
}

/// 校验目标 `tag_ids` 并按 `valid_catalog` 顺序去重输出；遇到未知 ID 直接报错。
pub fn validate_and_dedup_tag_ids(
    raw_ids: &[String],
    valid_catalog: &[ModelTagDefinitionDto],
) -> Result<Vec<String>, String> {
    let mut requested: HashSet<String> = HashSet::new();
    for raw in raw_ids {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !valid_catalog.iter().any(|tag| tag.id == trimmed) {
            return Err(format!("未知的模型标签 ID: {trimmed}"));
        }
        requested.insert(trimmed.to_string());
    }

    Ok(valid_catalog
        .iter()
        .filter(|tag| requested.contains(&tag.id))
        .map(|tag| tag.id.clone())
        .collect())
}

/// 解析 `model_pricing_metadata['model_tags_v1']` JSON 数组，非法或空输入返回空列表。
pub fn parse_model_tags_json(raw: Option<&str>) -> Vec<ModelTagDefinitionDto> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    let Ok(parsed) = serde_json::from_str::<Vec<ModelTagDefinitionDto>>(raw) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(parsed.len());
    for mut tag in parsed {
        let id = tag.id.trim().to_string();
        let name = tag.name.trim().to_string();
        if id.is_empty() || name.is_empty() || !seen.insert(id.clone()) {
            continue;
        }
        tag.id = id;
        tag.name = name;
        out.push(tag);
    }
    out
}

pub fn encode_model_tags_json(tags: &[ModelTagDefinitionDto]) -> String {
    serde_json::to_string(tags).unwrap_or_else(|_| "[]".to_string())
}

/// 解析 `local_model_pricing.tag_ids_json`，去空白、去重并保持存储顺序。
pub fn parse_tag_ids_json(raw: Option<&str>) -> Vec<String> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    let Ok(parsed) = serde_json::from_str::<Vec<String>>(raw) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(parsed.len());
    for id in parsed {
        let trimmed = id.trim();
        if trimmed.is_empty() || !seen.insert(trimmed.to_string()) {
            continue;
        }
        out.push(trimmed.to_string());
    }
    out
}

/// 编码底座标签 ID 列表；空列表返回 `None` 以在 SQLite 中稀疏存储为 `NULL`。
pub fn encode_tag_ids_json(tag_ids: &[String]) -> Option<String> {
    let mut seen = HashSet::new();
    let cleaned: Vec<&str> = tag_ids
        .iter()
        .map(|id| id.trim())
        .filter(|id| !id.is_empty() && seen.insert(*id))
        .collect();
    if cleaned.is_empty() {
        return None;
    }
    serde_json::to_string(&cleaned).ok()
}

/// 过滤失效 ID 并严格按 `catalog` 定义顺序去重输出。
pub fn resolve_ordered_tags(
    tag_ids: &[String],
    catalog: &[ModelTagDefinitionDto],
) -> Vec<ModelTagDefinitionDto> {
    if tag_ids.is_empty() || catalog.is_empty() {
        return Vec::new();
    }
    let present: HashSet<&str> = tag_ids
        .iter()
        .map(|id| id.trim())
        .filter(|id| !id.is_empty())
        .collect();
    catalog
        .iter()
        .filter(|tag| present.contains(tag.id.as_str()))
        .cloned()
        .collect()
}

/// 汇总单个 Session 的模型标签：非系统轮优先，若全为系统轮则回退到全量轮次。
pub fn aggregate_session_model_tags(
    counts: &[SessionModelCountInput],
    resolver: &LocalPricingResolver,
    catalog: &[ModelTagDefinitionDto],
) -> Vec<SessionModelTagSummaryDto> {
    if counts.is_empty() || catalog.is_empty() {
        return Vec::new();
    }
    let use_non_system = counts.iter().any(|item| item.non_system_count > 0);
    let valid_ids: HashSet<&str> = catalog.iter().map(|tag| tag.id.as_str()).collect();
    let mut acc: HashMap<String, (usize, BTreeSet<String>)> = HashMap::new();

    for item in counts {
        let turn_count = if use_non_system {
            item.non_system_count
        } else {
            item.total_count
        };
        if turn_count == 0 {
            continue;
        }
        let Some(base_model_id) = resolver.resolve_base_model_id(&item.raw_model) else {
            continue;
        };
        let tag_ids = resolver.base_tag_ids(&base_model_id);
        if tag_ids.is_empty() {
            continue;
        }
        let mut seen_for_item = HashSet::new();
        for tag_id in tag_ids {
            let trimmed = tag_id.trim();
            if !valid_ids.contains(trimmed) || !seen_for_item.insert(trimmed) {
                continue;
            }
            let entry = acc
                .entry(trimmed.to_string())
                .or_insert_with(|| (0, BTreeSet::new()));
            entry.0 += turn_count;
            entry.1.insert(base_model_id.clone());
        }
    }

    catalog
        .iter()
        .filter_map(|tag| {
            let (turn_count, models) = acc.remove(&tag.id)?;
            Some(SessionModelTagSummaryDto {
                id: tag.id.clone(),
                name: tag.name.clone(),
                color_tone: tag.color_tone,
                turn_count,
                matched_models: models.into_iter().collect(),
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "model_tags_tests.rs"]
mod tests;
