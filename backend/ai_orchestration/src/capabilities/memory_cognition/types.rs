use agent_contracts::AiBusinessSlot;
use memory::LastSyncReceipt;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::presync::MemoryPresyncOutcome;
use crate::capabilities::read_only_memory_tools;
use crate::engine::{CapabilityContract, ExplorationChannel, OutputContract};
use crate::runs::RunTriggerKind;
use crate::types::{CapabilityId, ExecutionShape};

pub const MEMORY_COGNITION_CAPABILITY_ID: &str = "memory.cognition";
pub const MEMORY_COGNITION_GUIDANCE_VERSION: &str = "memory.cognition.v2";

#[derive(Clone, Debug, Default, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryCognitionInput {
    #[serde(default, alias = "project_slug")]
    pub project_slug: Option<String>,
    #[serde(default, alias = "max_sessions_per_batch")]
    pub max_sessions_per_batch: Option<usize>,
    #[serde(default, alias = "dry_run")]
    pub dry_run: bool,
    #[serde(default, alias = "trigger_kind")]
    pub trigger_kind: Option<RunTriggerKind>,
    #[serde(default, alias = "no_sync")]
    pub no_sync: bool,
    #[serde(default, alias = "session_ids")]
    pub session_ids: Option<Vec<String>>,
    #[serde(default, alias = "retry_run_id")]
    pub retry_run_id: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryCognitionBatchPreview {
    pub batch_key: String,
    pub project_slug: String,
    pub session_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_start_turn: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_end_turn: Option<u32>,
}

#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryCognitionOutput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    pub dry_run: bool,
    pub projects_scanned: usize,
    pub sessions_discovered: usize,
    pub batches_planned: usize,
    pub batches_succeeded: usize,
    pub batches_failed: usize,
    pub batches_cancelled: usize,
    pub commits_applied: usize,
    #[serde(default)]
    pub node_updates_applied: usize,
    pub watermarks_advanced: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presync: Option<MemoryPresyncOutcome>,
    pub previews: Vec<MemoryCognitionBatchPreview>,
}

pub(crate) type BatchProgressCallback<'a> = dyn Fn(usize, usize, &str) + Send + Sync + 'a;

pub(super) fn channel_str(channel: ExplorationChannel) -> &'static str {
    match channel {
        ExplorationChannel::ControlledAcpSandbox => "controlled_acp_sandbox",
        ExplorationChannel::InProcessProxyFallback => "in_process_proxy_fallback",
    }
}

pub(super) fn memory_cognition_contract() -> CapabilityContract {
    CapabilityContract {
        id: CapabilityId::parse(MEMORY_COGNITION_CAPABILITY_ID)
            .expect("valid memory.cognition capability id"),
        display_name: "Memory Cognition".to_string(),
        description: "Incrementally distills unprocessed conversations into plain-language project topic trees with L1 push-pull preloading, permanent Todo blocks, skill-gap reminders, and atomic batch commits".to_string(),
        shape: ExecutionShape::BoundedAgentic,
        default_slot: AiBusinessSlot::MemoryCognition,
        tools: read_only_memory_tools(),
        requires_run_ledger: true,
        output_contract: OutputContract::json_schema(
            "memory_cognition_output",
            serde_json::to_value(schemars::schema_for!(MemoryCognitionOutput))
                .unwrap_or_else(|_| serde_json::json!({ "type": "object" })),
        ),
        guidance_version: MEMORY_COGNITION_GUIDANCE_VERSION.to_string(),
        max_repair_attempts: 1,
    }
}

pub(super) async fn persist_last_sync_receipt(
    ctx: &crate::engine::CapabilityExecContext,
    processed_count: usize,
    change_count: usize,
    entries: Vec<memory::LastSyncNodeEntry>,
) {
    let storage = ctx.memory().memory_storage();
    let receipt = LastSyncReceipt::new(
        chrono::Utc::now().to_rfc3339(),
        processed_count,
        change_count,
        entries,
    );
    let _ = ctx
        .memory()
        .record_memory_last_sync_in(&receipt, &storage)
        .await;
}
