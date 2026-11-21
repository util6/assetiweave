//! Raw usage-event input produced by conversation adapters, plus the tenant-wide
//! distinct-model lookup the pricing layer needs.
//!
//! Usage is persisted as daily aggregates (`conversation_usage_daily`); the legacy
//! per-event table and its cursor are read-only migration inputs owned by a later
//! ticket, so nothing here writes them.

use crate::backend::store::StoreResult;
use serde::{Deserialize, Serialize};
use sqlx::{Row as SqlxRow, SqlitePool};

pub use super::usage_query::*;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RawUsageEventInput {
    pub external_event_id: String,
    pub session_id: Option<String>,
    pub turn_id: Option<String>,
    pub logical_request_id: Option<String>,
    pub attempt_index: Option<u32>,
    pub timestamp: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub model: String,
    pub status: Option<String>,
    #[serde(default)]
    pub input_tokens: i64,
    #[serde(default)]
    pub cache_read_tokens: i64,
    #[serde(default)]
    pub cache_write_tokens: i64,
    #[serde(default)]
    pub reasoning_tokens: i64,
    #[serde(default)]
    pub output_tokens: i64,
    #[serde(default, alias = "cost")]
    pub host_reported_cost: Option<f64>,
    pub currency: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DistinctUsageModelInfo {
    pub provider: String,
    pub model: String,
}

/// Distinct `(provider, model)` pairs the local tenant has actually used, read from
/// the daily aggregate table.
pub async fn get_distinct_usage_provider_models_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
) -> StoreResult<Vec<DistinctUsageModelInfo>> {
    let rows = sqlx::query(
        r#"
        SELECT DISTINCT provider, model
        FROM conversation_usage_daily
        WHERE tenant_id = ? AND model IS NOT NULL AND TRIM(model) != ''
        ORDER BY provider ASC, model ASC
        "#,
    )
    .bind(tenant_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| DistinctUsageModelInfo {
            provider: r.get("provider"),
            model: r.get("model"),
        })
        .filter(|m| !m.model.trim().is_empty())
        .collect())
}
