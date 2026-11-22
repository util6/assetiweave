//! Raw usage-event input produced by conversation adapters.
//!
//! Usage is persisted per turn in `conversation_turns.usage_json`; this module only
//! keeps the legacy adapter payload shape consumed by the (soon to be removed) scan
//! pipeline. The distinct-model lookup lives in `usage_turn_repo`.

use serde::{Deserialize, Serialize};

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
