#![allow(clippy::disallowed_methods)]
//! Aggregated `asset_service` integration test suite (#445 / T14).
//!
//! Consolidated cross-slice integration tests once hosted by `asset_core`
//! (which is now a pure kernel and no longer depends on slices or the
//! composition root). `providers_live_verify` remains a separate target for
//! `pnpm providers:verify-live`.

#[path = "integration_tests/conversation_adapter_builtin_source_seeding.rs"]
mod conversation_adapter_builtin_source_seeding;

#[path = "integration_tests/conversation_adapter_cli_trust.rs"]
mod conversation_adapter_cli_trust;

#[path = "integration_tests/conversation_adapter_dev_override_retirement.rs"]
mod conversation_adapter_dev_override_retirement;

#[path = "integration_tests/conversation_adapter_local_promotion.rs"]
mod conversation_adapter_local_promotion;

#[path = "integration_tests/conversation_adapter_local_update_detection.rs"]
mod conversation_adapter_local_update_detection;

#[path = "integration_tests/conversation_adapter_unregister_enablement.rs"]
mod conversation_adapter_unregister_enablement;

#[path = "integration_tests/conversation_adapter_workspace_preflight.rs"]
mod conversation_adapter_workspace_preflight;

#[path = "integration_tests/conversation_hash_driven_reparse.rs"]
mod conversation_hash_driven_reparse;

#[path = "integration_tests/conversation_last_sync.rs"]
mod conversation_last_sync;

#[path = "integration_tests/conversation_plugins_truth.rs"]
mod conversation_plugins_truth;

#[path = "integration_tests/conversation_runtime_scripts_common.rs"]
mod conversation_runtime_scripts_common;

#[path = "integration_tests/conversation_sync_outcome.rs"]
mod conversation_sync_outcome;

#[path = "integration_tests/local_web_bridge.rs"]
mod local_web_bridge;

#[path = "integration_tests/storage_reclaim_acceptance.rs"]
mod storage_reclaim_acceptance;

#[path = "integration_tests/agent_error_contracts.rs"]
mod agent_error_contracts;

#[path = "integration_tests/runtime_bootstrap.rs"]
mod runtime_bootstrap;

#[path = "integration_tests/conversation_path_normalization.rs"]
mod conversation_path_normalization;

#[path = "integration_tests/conversation_skill_invocations.rs"]
mod conversation_skill_invocations;

#[path = "integration_tests/conversation_skill_invocations_query.rs"]
mod conversation_skill_invocations_query;

#[path = "integration_tests/conversation_skill_resolution.rs"]
mod conversation_skill_resolution;

#[path = "integration_tests/skill_invocation_stats_consistency.rs"]
mod skill_invocation_stats_consistency;

#[path = "integration_tests/skill_local_path_remapping.rs"]
mod skill_local_path_remapping;

#[path = "integration_tests/conversation_skill_backfill_and_merge.rs"]
mod conversation_skill_backfill_and_merge;

#[path = "integration_tests/generation_skill_lifecycle.rs"]
mod generation_skill_lifecycle;

#[path = "integration_tests/adversarial_memory_m1.rs"]
mod adversarial_memory_m1;

#[path = "integration_tests/adversarial_memory_m2.rs"]
mod adversarial_memory_m2;

#[path = "integration_tests/adversarial_memory_m2_challenger2.rs"]
mod adversarial_memory_m2_challenger2;
