pub mod adapter_bootstrap;
pub mod card_translation;
pub mod conversation_adapter_catalog_v2;
pub mod conversation_adapter_catalog_v2_fetch;
pub mod conversation_adapter_catalog_v2_registry;
pub mod conversation_adapter_install_pipeline;
pub mod conversation_adapter_installer;
pub mod conversation_adapter_installer_fetch;
pub mod conversation_adapters;
pub mod conversation_cleanup;
pub mod conversation_cleanup_candidates;
pub mod conversation_last_sync;
pub(crate) mod conversation_legacy_reprojection;
pub mod conversation_maintenance;
pub mod conversation_maintenance_ops;
pub mod conversation_merge;
pub(crate) mod conversation_plugin_enablement;
pub mod conversation_pricing;
pub(crate) mod conversation_pricing_calibration;
pub mod conversation_pricing_sync;
pub mod conversation_records;
pub mod conversation_script_catalog;
pub mod conversation_search;
mod conversation_search_storage;
pub mod conversation_storage;
pub mod conversation_streams;
pub mod conversation_sync_contract;
pub(crate) mod conversation_sync_outcome;
pub mod conversation_sync_pipeline;
pub mod conversation_sync_support;
pub mod conversation_usage;
pub mod event_handlers;
pub mod legacy_plugin_ids;
pub mod managed_stream_port;
pub mod params;
pub mod service;
pub mod usage_dto;

pub use crate::backend::infrastructure::conversations::{
    ConversationAdapterRuntimeStatus, ConversationCommandProjection,
    ConversationCommandProjectionParams, ExternalAdapterRegisterParams, ExternalAdapterRunResult,
    ExternalAdapterScaffoldParams, ExternalAdapterScaffoldResult, ExternalAdapterTryRunParams,
    ExternalAdapterValidateParams, ExternalAdapterValidationResult,
};
pub use conversation_cleanup::{
    ConversationCleanupDeleted, ConversationCleanupMode, ConversationCleanupPostCheck,
    ConversationCleanupReport, ConversationCleanupRequest, ConversationCleanupSkipped,
    ConversationCleanupTarget, CONVERSATION_CLEANUP_SCHEMA_VERSION,
};
pub use conversation_cleanup_candidates::{
    ConversationCleanupCandidate, ConversationCleanupCandidateCategory,
    ConversationCleanupCandidateReport, ConversationCleanupCandidateSummary,
    ConversationCleanupCategoryCounts, CONVERSATION_CLEANUP_CANDIDATE_SCHEMA_VERSION,
    DEFAULT_LOW_VALUE_KEYWORDS, DEFAULT_LOW_VALUE_MAX_CHARS, DEFAULT_LOW_VALUE_MAX_TURNS,
    DEFAULT_STALE_GRACE_DAYS, FIRST_PROMPT_SUMMARY_CHARS,
};
pub use conversation_merge::{ConversationDatabaseMergeReport, CONVERSATION_MERGE_SCHEMA_VERSION};
pub use conversation_plugin_enablement::ConversationAdapterEnablement;
pub use conversation_records::{resolve_time_window_bounds, resolve_unified_time};
pub use event_handlers::SearchIndexAdvanceConsumer;
pub use service::ConversationsService;
pub use usage_dto::{
    BaseModelEntryDto, CurrencyCostDto, ModelPriceEntryDto, ModelPricingCatalogDto,
    ModelPricingSourceDto, ModelPricingStatusDto, ModelPricingSyncResultDto, ModelTagDefinitionDto,
    ModelTagTone, ModelTagUpsertInputDto, RawModelBindingEntryDto, SessionModelTagSummaryDto,
    UsageDailyTrendBucketDto, UsageDashboardDto, UsageDashboardFilter, UsageDateBreakdownDto,
    UsageHeroOverviewDto, UsageModelBreakdownDto, UsageProjectBreakdownDto,
    UsageSourceBreakdownDto,
};

#[cfg(test)]
#[path = "conversation_state_revision_tests.rs"]
mod state_revision_tests;
