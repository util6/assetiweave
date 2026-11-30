//! Session 级模型标签的读取侧辅助：列表聚合、详情字典与列表筛选反推。
//!
//! 三个入口共享同一份身份归并底座（`LocalPricingResolver`）与同一套系统轮口径：
//! 筛选反推得到的规范化原始模型集合，正是聚合时会命中标签的模型集合，因此
//! 「筛选命中 ⇔ 列表卡片出现该标签」在任何轮次结构下都成立。

use crate::backend::application::prelude::*;
use crate::backend::domain::conversations::local_pricing::{
    normalize_raw_model, LocalPricingResolver,
};
use crate::backend::domain::conversations::model_tags::{
    aggregate_session_model_tags, resolve_ordered_tags, SessionModelCountInput,
};
use crate::backend::domain::conversations::pricing::{
    normalize_model_name, DEFAULT_USD_TO_CNY_RATE,
};
use crate::backend::domain::conversations::{
    ConversationRecordKind, ConversationSessionDetail, ConversationSessionListItem,
};
use crate::backend::store::conversations::local_model_binding_repo::load_local_model_bindings_sqlx;
use crate::backend::store::conversations::local_pricing_repo::{
    load_local_model_pricing_sqlx, load_local_pricing_resolver_sqlx,
};
use crate::backend::store::conversations::model_tag_repo::load_model_tags_sqlx;
use crate::backend::store::conversations::pricing_repo::load_usd_to_cny_rate_sqlx;
use crate::backend::store::conversations::usage_turn_repo::load_distinct_observed_provider_models_sqlx;
use crate::backend::store::load_session_model_turn_counts_sqlx;
use sqlx::SqlitePool;
use std::collections::{BTreeMap, HashSet};

async fn load_resolver(pool: &SqlitePool, tenant_id: &str) -> AppResult<LocalPricingResolver> {
    let rate = load_usd_to_cny_rate_sqlx(pool, tenant_id)
        .await
        .unwrap_or(DEFAULT_USD_TO_CNY_RATE);
    Ok(load_local_pricing_resolver_sqlx(pool, tenant_id, rate).await?)
}

fn clean_requested_tag_ids(requested: Option<&[String]>) -> Vec<String> {
    let Some(requested) = requested else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut cleaned = Vec::with_capacity(requested.len());
    for raw in requested {
        let trimmed = raw.trim();
        if trimmed.is_empty() || !seen.insert(trimmed.to_string()) {
            continue;
        }
        cleaned.push(trimmed.to_string());
    }
    cleaned
}

/// 把一组标签 ID 反推为「会命中这些标签」的规范化原始模型名集合。
///
/// 返回 `None` 表示没有请求过滤；返回 `Some(空)` 表示请求了过滤但当前没有任何
/// 模型能命中（调用方应直接短路为空列表）。
pub(crate) async fn resolve_matching_raw_models_for_tags(
    pool: &SqlitePool,
    tenant_id: &str,
    requested_tag_ids: Option<&[String]>,
) -> AppResult<Option<Vec<String>>> {
    let requested = clean_requested_tag_ids(requested_tag_ids);
    if requested.is_empty() {
        return Ok(None);
    }

    let catalog = load_model_tags_sqlx(pool, tenant_id).await?;
    if catalog.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let known_ids: HashSet<&str> = catalog.iter().map(|tag| tag.id.as_str()).collect();
    let requested: HashSet<&str> = requested
        .iter()
        .map(String::as_str)
        .filter(|id| known_ids.contains(id))
        .collect();
    if requested.is_empty() {
        return Ok(Some(Vec::new()));
    }

    let pricing_rows = load_local_model_pricing_sqlx(pool, tenant_id).await?;
    let matched_bases: HashSet<String> = pricing_rows
        .iter()
        .filter(|row| {
            row.tag_ids
                .iter()
                .any(|tag_id| requested.contains(tag_id.trim()))
        })
        .map(|row| normalize_model_name(&row.base_model_id))
        .filter(|base| !base.is_empty())
        .collect();
    if matched_bases.is_empty() {
        return Ok(Some(Vec::new()));
    }

    let resolver = load_resolver(pool, tenant_id).await?;
    let observed = load_distinct_observed_provider_models_sqlx(pool, tenant_id)
        .await
        .unwrap_or_default();
    let bindings = load_local_model_bindings_sqlx(pool, tenant_id).await?;

    let mut matched: HashSet<String> = HashSet::new();
    for raw_model in observed
        .iter()
        .map(|info| info.model.as_str())
        .chain(bindings.iter().map(|binding| binding.raw_model.as_str()))
    {
        let Some(base) = resolver.resolve_base_model_id(raw_model) else {
            continue;
        };
        if matched_bases.contains(&normalize_model_name(&base)) {
            matched.insert(normalize_raw_model(raw_model));
        }
    }

    let mut models: Vec<String> = matched
        .into_iter()
        .filter(|model| !model.is_empty())
        .collect();
    models.sort();
    Ok(Some(models))
}

/// 为列表条目回填 `model_tags`。无标签词典或无条目时零额外聚合开销。
pub(crate) async fn hydrate_session_list_model_tags(
    pool: &SqlitePool,
    tenant_id: &str,
    record_kind: ConversationRecordKind,
    items: &mut [ConversationSessionListItem],
) -> AppResult<()> {
    if items.is_empty() {
        return Ok(());
    }
    let catalog = load_model_tags_sqlx(pool, tenant_id).await?;
    if catalog.is_empty() {
        return Ok(());
    }
    let resolver = load_resolver(pool, tenant_id).await?;
    let session_ids: Vec<String> = items.iter().map(|item| item.session.id.clone()).collect();
    let counts_by_session =
        load_session_model_turn_counts_sqlx(pool, tenant_id, record_kind, &session_ids).await?;

    for item in items.iter_mut() {
        let counts = counts_by_session.get(&item.session.id);
        let inputs: Vec<SessionModelCountInput> = counts
            .map(|counts| {
                counts
                    .iter()
                    .map(|count| SessionModelCountInput {
                        raw_model: count.raw_model.clone(),
                        non_system_count: count.non_system_count,
                        total_count: count.total_count,
                    })
                    .collect()
            })
            .unwrap_or_default();
        item.model_tags = aggregate_session_model_tags(&inputs, &resolver, &catalog);
    }
    Ok(())
}

/// 为会话详情回填去重后的「原始模型名 → 标签定义」字典。
pub(crate) async fn hydrate_session_detail_model_tags(
    pool: &SqlitePool,
    tenant_id: &str,
    detail: &mut ConversationSessionDetail,
) -> AppResult<()> {
    let mut seen = HashSet::new();
    let mut raw_models: Vec<String> = Vec::new();
    for turn in &detail.turns {
        let Some(model) = turn.turn.model.as_deref() else {
            continue;
        };
        let trimmed = model.trim();
        if trimmed.is_empty() || !seen.insert(trimmed.to_string()) {
            continue;
        }
        raw_models.push(trimmed.to_string());
    }
    if raw_models.is_empty() {
        return Ok(());
    }

    let catalog = load_model_tags_sqlx(pool, tenant_id).await?;
    if catalog.is_empty() {
        return Ok(());
    }
    let resolver = load_resolver(pool, tenant_id).await?;

    let mut resolved: BTreeMap<String, Vec<_>> = BTreeMap::new();
    for raw_model in raw_models {
        let ordered = resolve_ordered_tags(resolver.resolve_tag_ids(&raw_model), &catalog);
        if !ordered.is_empty() {
            resolved.insert(raw_model, ordered);
        }
    }
    detail.resolved_model_tags = resolved;
    Ok(())
}

#[cfg(test)]
#[path = "session_model_tags_tests.rs"]
mod tests;
