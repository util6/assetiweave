#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Conversations vertical slice (ADR-0029 / T11).
//!
//! Default-private capability modules (`adapters`, `maintenance`, `model`, `pricing`,
//! `records`, `search`, `storage`, `sync`, `translation`) with curated re-exports only;
//! no root-level wildcard re-export is allowed.

mod adapters;
mod maintenance;
mod model;
mod params;
mod pricing;
mod records;
mod runtime;
mod search;
mod service;
mod storage;
mod sync;
mod translation;

#[cfg(test)]
mod test_harness;

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

// Core service, runtime, migration hook, event consumer & managed stream port
pub use adapters::adapter_bootstrap::normalize_conversation_paths;
pub use adapters::adapter_bootstrap::{
    initialize_plugin_enablements_once_on_startup, migrate_legacy_adapter_hashes,
    migrate_legacy_dev_override_packages_on_startup, reconcile_app_conversation_adapters,
    seed_discovered_conversation_adapters,
};
pub use adapters::conversation_adapter_catalog_v2::ConversationAdapterPackageUpdateStatus;
pub use adapters::conversation_adapter_installer::install_conversation_adapter_package_from_spec;
pub use adapters::conversation_adapters::conversation_storage_error;
pub use adapters::conversation_plugin_enablement::{
    ConversationAdapterEnablement, PluginEnablement,
};
pub use adapters::conversation_script_catalog::{
    discover_local_conversation_adapter_packages, ConversationAdapterPackageCatalogEntry,
    ConversationAdapterPackageChangePreflight, ConversationAdapterPackageInspection,
    ConversationScriptCatalogEntry,
};
pub use adapters::legacy_plugin_ids::{migrate_legacy_plugin_ids_on_startup, PACKAGES_DIR_NAME};
pub use maintenance::conversation_cleanup::{
    ConversationCleanupDeleted, ConversationCleanupMode, ConversationCleanupPostCheck,
    ConversationCleanupReport, ConversationCleanupRequest, ConversationCleanupSkipped,
    ConversationCleanupTarget, CONVERSATION_CLEANUP_SCHEMA_VERSION,
};
pub use maintenance::conversation_cleanup_candidates::{
    ConversationCleanupCandidate, ConversationCleanupCandidateCategory,
    ConversationCleanupCandidateReport, ConversationCleanupCandidateSummary,
    ConversationCleanupCategoryCounts, CONVERSATION_CLEANUP_CANDIDATE_SCHEMA_VERSION,
    DEFAULT_LOW_VALUE_KEYWORDS, DEFAULT_LOW_VALUE_MAX_CHARS, DEFAULT_LOW_VALUE_MAX_TURNS,
    DEFAULT_STALE_GRACE_DAYS, FIRST_PROMPT_SUMMARY_CHARS,
};
pub use maintenance::conversation_merge::{
    ConversationDatabaseMergeReport, CONVERSATION_MERGE_SCHEMA_VERSION,
};
pub use params::{
    ConversationAdapterCatalogRefreshParams, ConversationAdapterLocalRegisterParams,
    ConversationAdapterPackageCatalogParams, ConversationAdapterPackageChangeParams,
    ConversationAdapterPackageInspectParams, ConversationAdapterPackageInstallParams,
    ConversationAdapterPackageReleaseListParams, ConversationAdapterPackageUninstallParams,
    ConversationAdapterPackageUpdateCheckParams, ConversationAdapterPackageUpdatePolicyParams,
    ConversationAdapterPackageVersionChangeParams, ConversationAdapterToggleParams,
    ConversationAdapterUnregisterParams, ConversationAdapterWorkspaceUpgradeParams,
    ConversationBlockGetParams, ConversationBlockListParams, ConversationCardGetParams,
    ConversationCleanupCandidateParams, ConversationCleanupParams, ConversationDataAuditParams,
    ConversationDataRepairParams, ConversationDataRollbackParams, ConversationDatabaseMergeParams,
    ConversationIncrementalSearchParams, ConversationNoisePolicyParams, ConversationOutlineParams,
    ConversationPartTranslationUpdateParams, ConversationScriptCatalogParams,
    ConversationScriptInstallParams, ConversationSearchParams, ConversationSearchResult,
    ConversationSearchTaskResultGetParams, ConversationSearchTaskSummary,
    ConversationSessionExportParams, ConversationSessionGetParams, ConversationSessionListParams,
    ConversationSessionOutlineParams, ConversationSkillInvocationOverviewParams,
    ConversationSkillInvocationSessionsParams, ConversationSyncMode, ConversationSyncParams,
    ConversationTurnGetParams, ConversationTurnListParams,
};
pub use pricing::conversation_pricing_calibration::ensure_pricing_ledger_calibrated_sqlx;
pub use pricing::usage_dto::{
    BaseModelEntryDto, CurrencyCostDto, FillCustomPricesResultDto, ModelPriceEntryDto,
    ModelPricingCatalogDto, ModelPricingSourceDto, ModelPricingStatusDto,
    ModelPricingSyncResultDto, ModelTagDefinitionDto, ModelTagTone, ModelTagUpsertInputDto,
    RawModelBindingEntryDto, SessionModelTagSummaryDto, UsageDailyTrendBucketDto,
    UsageDashboardDto, UsageDashboardFilter, UsageDateBreakdownDto, UsageHeroOverviewDto,
    UsageModelBreakdownDto, UsageProjectBreakdownDto, UsageSourceBreakdownDto,
};
pub use records::skill_invocations_query::{
    ConversationSkillInvocationOverview, ConversationSkillInvocationSessionHit,
    ConversationSkillInvocationSessionsPage, ConversationSkillInvocationSummary,
    ConversationSkillInvocationTurnHit, ConversationSkillNeedsRemappingItem,
    ConversationsSkillInvocationStats,
};
pub use records::{resolve_time_window_bounds, resolve_unified_time};
pub use runtime::ConversationsRuntime;
pub use search::documents::{
    load_all_conversation_search_session_ids_sqlx,
    load_conversation_search_index_documents_for_sessions_sqlx, search_session_ids_by_corpus_sqlx,
    ConversationSearchIndexDocumentRow,
};
pub use search::state_repo::{
    complete_conversation_search_index_advance_sqlx,
    complete_conversation_search_index_rebuild_with_offset_sqlx,
    fail_conversation_search_index_rebuild_sqlx, load_conversation_search_index_state_sqlx,
    load_or_create_conversation_search_index_state_sqlx,
    mark_conversation_search_index_unusable_sqlx,
    try_acquire_conversation_search_writer_lease_sqlx,
    update_conversation_search_index_disk_metrics_sqlx, ConversationSearchIndexHealth,
    ConversationSearchIndexState,
};
pub use search::types::{
    is_answer_card_kind, normalize_conversation_semantic_key, ConversationSearchMatch,
    ConversationSearchMatches, ANSWER_SEMANTIC_ROLE,
};
pub use service::ConversationsService;
pub use sync::birth_certificates::{
    disposition_for_origin, driver_to_adapter_id, get_birth_certificate_tx,
    load_birth_certificates_batch_conn, record_birth_certificate_and_reconcile_sqlx,
    upsert_birth_certificate_sqlx_tx, ConversationBirthCertificate, MainDbSessionBirthSink,
    BIRTH_DISPOSITION_DROP, BIRTH_DISPOSITION_HIDE,
};
pub use sync::conversation_storage::{list_adapters, load_adapter};
pub use sync::conversation_streams::load_source;
pub use sync::conversation_sync_support::is_web_record_adapter;
pub use sync::managed_stream_port::{
    managed_stream_id, MainDbManagedStreamPort, MANAGED_STREAM_ADAPTER_ID, MANAGED_STREAM_ID_PREFIX,
};
pub use translation::{
    validate_translation_prompt, ActionAvailability, ConversationTranslationModelsResult,
    ConversationTranslationProvider, ConversationTranslationRequest, ConversationTranslationResult,
    PromptOptimizationRequest, PromptOptimizationResult,
};

// Curated adapter runner exports
pub use adapters::runner::{
    adapter_runtime_content_hash, cleaning_core_content_digest, cleaning_runtime_dir,
    discover_active_wrappers_for_driver, discover_managed_conversation_adapters_at,
    ensure_cleaning_runtime_scripts, ensure_not_wrapper_stream_id,
    materialize_cleaning_runtime_scripts_at, project_external_adapter_command_parts_with_settings,
    read_source_sessions_with_adapter_with_settings, run_embedded_clean_sessions_at,
    run_embedded_command_projection, run_embedded_command_projection_at, run_embedded_js_driver,
    run_embedded_js_self_test, run_embedded_reproject, run_embedded_reproject_at,
    run_wrapped_embedded_js, scaffold_external_adapter, validate_conversation_adapter_package_dir,
    ActiveWrapperPackage, AdapterSelfTestDiagnostic, AdapterSelfTestParams, AdapterSelfTestReport,
    AttributedSession, ConversationAdapterManifest, ConversationAdapterPackageInstallSource,
    ConversationAdapterPackageInstallSourceKind, ConversationAdapterPackageInstallSpec,
    ConversationAdapterPluginKind, ConversationAdapterRuntimeKind,
    ConversationAdapterRuntimeStatus, ConversationCommandProjection,
    ConversationCommandProjectionParams, ConversationCommandProjectionPart, EmbeddedJsRequest,
    ExternalAdapterProgressListener, ExternalAdapterRegisterParams, ExternalAdapterRunResult,
    ExternalAdapterScaffoldParams, ExternalAdapterScaffoldResult, ExternalAdapterTryRunParams,
    ExternalAdapterValidateParams, ExternalAdapterValidationResult, WrappedDriverRequest,
    WrappedRunResult, ALLOWED_ICON_HINTS, CLEANING_RUNTIME_DIR_NAME,
};

// Curated model & domain type exports
pub use adapters::adapter_path::{
    validate_conversation_adapter_entry_path, ConversationAdapterEntryPathError,
};
pub use model::grouping::{
    conversation_card_id_fragment, conversation_id_fragment, conversation_id_fragment_len,
    conversation_id_hex_digest, conversation_id_search_fragment, conversation_id_search_term,
    fold_legacy_pseudo_turns, fold_legacy_pseudo_turns_with_meta, FoldedTurnGroup,
    CARD_SHORT_ID_BASE_LEN, MIN_ID_PREFIX_LEN, SESSION_SHORT_ID_BASE_LEN, TURN_SHORT_ID_BASE_LEN,
};
pub use model::id::{
    derive_conversation_part_id, derive_conversation_turn_id, derive_part_id, derive_part_id_key,
    derive_session_id_parts, derive_turn_id, derive_turn_id_key, format_canonical_session_id,
    parse_canonical_session_id_parts, parse_session_id_prefix, split_session_id_for_storage,
    stable_id, IdPrefixEntityKind, SessionIdBytes, SessionIdKeyLookup, SessionIdTail,
};
pub use model::outline::{ConversationOutline, ConversationOutlineDetailLevel, SessionTurnRow};
pub use model::outline_layers::{available_layer_ids, find_layer};
pub use model::triad::{TriadPart, TurnProcess};
pub use model::{
    parse_conversation_timestamp, validate_portable_stream_id,
    validate_portable_stream_id_with_os_usernames, ConversationAdapter,
    ConversationAdapterCatalogRelease, ConversationAdapterKind, ConversationAdapterPackage,
    ConversationAdapterPackageChangeAction, ConversationAdapterPackageChangeRisk,
    ConversationAdapterPackageOrigin, ConversationAdapterPackageRecordKind,
    ConversationAdapterPackageVersion, ConversationAdapterReleaseChannel,
    ConversationAdapterRuntimeGateStatus, ConversationAdapterTrustState, ConversationBlockDetail,
    ConversationBlockLocator, ConversationCardDetail, ConversationCardKindDefinition,
    ConversationCardKindLabels, ConversationCardRenderer, ConversationContentCardDescriptor,
    ConversationContentNode, ConversationExportContentFilter, ConversationPackageUpdatePolicy,
    ConversationPart, ConversationPartKind, ConversationPartRole, ConversationRecordKind,
    ConversationSearchCardType, ConversationSearchHit, ConversationSearchIndexRebuildReport,
    ConversationSearchIndexStatus, ConversationSearchPage, ConversationSearchScope,
    ConversationSession, ConversationSessionDetail, ConversationSessionListItem,
    ConversationSourceKind, ConversationStream, ConversationSyncRun, ConversationSyncStatus,
    ConversationTurn, ConversationTurnDetail, ConversationTurnOutline, InstallSourceKind,
    NormalizedConversationPart, NormalizedConversationSession, NormalizedConversationTurn,
    NormalizedSkillMention, SearchRetrievalMode, SessionSyncFailure, SessionSyncWarning,
};
pub use pricing::usage::TurnUsage;

// Curated storage, adapter & ADR-0025 *_tx primitives
pub use adapters::adapters::{
    list_conversation_adapters_sqlx, load_conversation_adapter_sqlx,
    upsert_conversation_adapter_sqlx,
};
pub use adapters::package_releases::list_conversation_adapter_catalog_releases_sqlx;
pub use adapters::packages::{
    activate_conversation_adapter_package_sqlx, activate_conversation_adapter_workspace_sqlx,
    deactivate_conversation_adapter_package_sqlx, delete_conversation_adapter_package_version_sqlx,
    list_conversation_adapter_package_versions_sqlx, list_conversation_adapter_packages_sqlx,
    load_conversation_adapter_package_sqlx,
    update_conversation_adapter_package_version_install_dir_sqlx,
    upsert_conversation_adapter_catalog_release_sqlx, upsert_conversation_adapter_package_sqlx,
};
pub use pricing::session_model_tag_repo::load_session_model_turn_counts_sqlx;
pub use search::state_repo::bump_conversation_search_source_revision_sqlx_tx;
pub use storage::conversation_repo::prefixes::query_sessions_by_binary_lookup;
pub use storage::conversation_repo::{
    delete_conversation_stream_tx, import_conversation_sessions_advanced_sqlx,
    import_conversation_sessions_sqlx, list_conversation_block_locators_sqlx,
    list_conversation_sessions_filtered_sqlx, list_conversation_streams_sqlx,
    list_recent_conversation_sessions_sqlx, load_conversation_block_detail_sqlx,
    load_conversation_session_detail_sqlx, load_conversation_stream_sqlx,
    resolve_conversation_session_id_prefix_sqlx, resolve_conversation_turn_id_prefix_sqlx,
    resolve_outline_target_sqlx, upsert_conversation_stream_sqlx, upsert_conversation_stream_tx,
    ConversationImportResult, ConversationSessionListFilter,
};

pub use maintenance::conversation_skill_backfill::ConversationSkillBackfillSummary;
pub use maintenance::migration_hook::ConversationsMigrationHook;
pub use maintenance::reproject::{LegacyReprojectionReport, ReprojectStoredSessionPayload};
pub use storage::skill_invocations::ConversationSkillInvocation;
pub use storage::stream_id_os::host_os_usernames;
pub use storage::three_tier::{
    decode_turn_doc_row, decode_turn_qa_row, load_session_outline_qa_sqlx,
    resolve_turn_id_by_key_sqlx, resolve_turn_prompt_sqlx, ThreeTierTables,
};
pub use storage::web_record_repo::{
    clear_legacy_conversation_records_for_source_tx, count_web_record_sessions_by_source_sqlx,
    import_web_record_sessions_sqlx, import_web_record_sessions_tx,
    purge_web_records_for_source_tx,
};
