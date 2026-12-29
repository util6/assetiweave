#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Top-level in-process composition root (ADR-0029 / T07).
//!
//! `asset_service` owns the single `AppService` / `AppHost` orchestration
//! boundary and workbench navigation tables. Domain slices remain exposed
//! through namespace submodules; no root-level wildcard re-export is allowed.

pub mod agents;
mod bootstrap;
mod database_space;
mod delegates;
mod host;
mod service;
mod settings;
mod shutdown;
mod state_revisions;
mod system;
mod task_retry;
mod tasks_public;
pub mod workbench;

/// Unified internal AI orchestration vertical slice (ADR-0031).
pub mod ai_orchestration {
    pub use ::ai_orchestration::{
        builtin_capability_contracts, create_automation, evaluate_automation_precheck,
        execute_exploration, execute_in_process_cli, execute_single_shot, get_automation,
        get_builtin_capability_schema, is_repair_forbidden_error, is_repair_forbidden_response,
        list_automations, list_builtin_capabilities, parse_json_payload, protect_markdown,
        record_automation_check, resolve_capability_binding, resolve_compatible_aiwc_bin,
        resolve_slot_binding, select_exploration_channel, set_automation_enabled,
        trigger_automation, verify_and_restore, AiOrchestrationRuntime, AiOrchestrationService,
        AiwcBinaryProbe, AiwcBinaryResolution, ApprovalHandler, AutomationListParams,
        AutomationToggleParams, AutomationTriggerOutcome, AutomationTriggerParams,
        CapabilityAutomationRecord, CapabilityContract, CapabilityExecContext, CapabilityId,
        CapabilityRegistry, CapabilityRunAttemptRecord, CapabilityRunDetail,
        CapabilityRunGateRecord, CapabilityRunParams, CapabilityRunRecord, CapabilityRunTaskRecord,
        CapabilitySchemaParams, CapabilitySchemaView, CapabilitySummaryView,
        CardTranslationCapability, CardTranslationInput, CardTranslationOutput, CliPolicyRegistry,
        ContextHandoffCapability, ContextHandoffInput, ContextHandoffOutput,
        CreateAutomationParams, DefaultFollowAccountPolicy, DenyAllApprovalHandler, ExecutionShape,
        ExplorationChannel, ExplorationResult, ExplorationSpec, GateDecideParams, GateDecision,
        GateDecisionOutcome, GateListParams, GateStatus, HostAiwcBinaryProbe, InProcessCliResult,
        MarkdownChunk, MemoryCognitionBatchPreview, MemoryCognitionCapability,
        MemoryCognitionInput, MemoryCognitionOutput, MemoryPresyncOutcome, MemoryRecallCapability,
        MemoryRecallInput, MemoryRecallOutput, OrchestrationExecutionMeta, OutputContract,
        PermissionPolicy, PermissionVerdict, PolicyCliApprovalHook, PreparedDispatch,
        PromptOptimizationCapability, PromptOptimizationInput, PromptOptimizationOutput,
        ProtectedMarkdown, RegisteredCapability, ReturnedSegment, RunIdParams, RunListParams,
        RunStatus, RunTaskStatus, RunTriggerKind, SessionTitleCapability, SessionTitleInput,
        SessionTitleOutput, SingleShotCapability, TopicGroupProposal, TopicGroupingCapability,
        TopicGroupingInput, TopicGroupingOutput, TranslatableSegment, VerificationOutcome,
        AI_BINDING_NEEDS_REPAIR_CODE, CARD_TRANSLATION_CAPABILITY_ID,
        CONTEXT_HANDOFF_CAPABILITY_ID, CONVERSATION_TOPIC_GROUPING_CAPABILITY_ID,
        CONVERSATION_TOPIC_GROUPING_GUIDANCE_VERSION, IN_PROCESS_DEFAULT_MAX_OUTPUT_BYTES,
        MEMORY_COGNITION_CAPABILITY_ID, MEMORY_COGNITION_GUIDANCE_VERSION,
        MEMORY_RECALL_CAPABILITY_ID, MEMORY_RECALL_GUIDANCE_VERSION,
        PROMPT_OPTIMIZATION_CAPABILITY_ID, SESSION_TITLE_CAPABILITY_ID, TOPIC_GROUPING_GATE_KIND,
    };
}

/// Local web bridge vertical slice (ADR-0029 / T13).
#[cfg(feature = "desktop-slices")]
pub mod web_bridge {
    pub use ::web_bridge::{
        build_router, configured_bridge_port, is_valid_extension_origin, start_local_web_bridge,
        start_local_web_bridge_on_port, BridgeAuthError, BridgeListenerStatus, CompanionSiteReport,
        CompanionSyncTask, CompanionTaskSettlement, CompanionTaskSettlementStatus, CursorRef,
        DisabledAccountRef, DiscoveredAccount, HelloRequest, HelloResponse, IngestAccount,
        IngestRequest, IngestResponse, PairRequest, PairResponse, PairingCodeError,
        PairingCodeSlot, PollRequest, PollResponse, SyncConfig, TaskResultRequest,
        TaskResultResponse, WebBridgePairingCodeView, WebBridgeRuntime, WebBridgeService,
        WebBridgeState, WebBridgeStatusView, WebCompanionInstanceView, WebCompanionPairing,
        WebCompanionSyncOutcome, WebCompanionSyncParams, WebCompanionSyncResult,
        DEFAULT_BRIDGE_PORT, PAIRING_CODE_TTL, POLL_WAIT_TIMEOUT,
    };
}

pub use asset_core::contracts::{AppError, AppResult};
pub use host::{current_process_runtime, install_process_runtime, AppHost, RuntimeRole};
pub use service::AppService;

/// 内核运行时视界（零业务 `KernelRuntime` 及运行时配置）。
pub mod kernel {
    pub use asset_core::db::Database;
    pub use asset_core::runtime::{KernelRuntime, RuntimeConfig, ShutdownReport, ShutdownState};
}

/// 记忆纵切能力（ADR-0029 / T12）。
pub mod memory {
    pub use crate::agents::memory_session::{
        ActiveMemoryAgentSession, MemoryAgentSessionParams, MemoryTurnProgressSink,
    };
    pub use ::memory::{
        archive_legacy_memory_once, bullet_lines, compute_global_consolidation_fingerprint,
        compute_project_consolidation_fingerprint, context_revision,
        convert_recent_memory_state_to_file, convert_recent_state_file_to_view,
        estimate_context_tokens, filter_valid_recall_sessions_sqlx, fit_context_section,
        is_internal_memory_or_runtime_path, is_node_ablated, is_worktree_like_path,
        legacy_project_slug_prefix, list_memory_recall_turn_refs_sqlx,
        load_recall_parts_for_turns_sqlx, lookup_watermark_in_index,
        normalize_legacy_recall_block_id, normalize_legacy_recall_turn_id, project_path_to_slug,
        project_state_to_markdown, rank_documents, recent_state_to_markdown, redact_memory_text,
        remove_session_watermark_keys, resolve_canonical_project_path,
        resolve_canonical_project_slug, run_with_activity_watchdog, session_short_id,
        sync_project_markdown, ActivityWatchdogConfig, BatchMemoryCommitItem,
        BatchMemoryCommitOutcome, BatchMemoryCommitPlan, BoundedMemoryBudgetPolicy,
        CandidateSession, CandidateSessionCoverage, CandidateSessionSummary,
        ContinuableMemoryItemView, GlobalConsolidationInput, GlobalConsolidationOperation,
        GlobalConsolidationResult, GlobalMemory, GlobalMemoryJob, GlobalMemoryJobStatus,
        GlobalMemorySource, GlobalMemoryVersion, GlobalMemoryVersionStatus,
        L2CandidateReferenceView, L2MemoryItemView, L2ProjectMemoryView, L2PromotionCandidate,
        L2SourceAvailabilityItem, L2SourceReferenceView, L2SupersededIndexItem,
        L3CandidateReferenceView, L3GlobalMemoryView, L3MemoryItemView, L3PromotionCandidate,
        L3SourceReferenceView, L3SupersededIndexItem, LastSyncNodeAction, LastSyncNodeEntry,
        LastSyncReceipt, MemoryBacklogProjectSummary, MemoryBacklogSessionPreview,
        MemoryCognitionBacklogView, MemoryCommitResult, MemoryContextReference,
        MemoryContextResolveParams, MemoryContextResult, MemoryConversationQueryPort,
        MemoryExecutionWorkOrder, MemoryGenerationCoverage, MemoryGenerationItem,
        MemoryGenerationProject, MemoryGenerationResult, MemoryItemCategory, MemoryItemStatus,
        MemoryJobPurpose, MemoryMaintenanceWorkOrderPayload, MemoryMarkdownFileView,
        MemoryNodeKind, MemoryNodeStatusPatch, MemoryNodeStatusUpdateParams, MemoryNodeTodo,
        MemoryPipelineParams, MemoryProjectGetParams, MemoryProjectStateGetParams,
        MemoryProjectStateView, MemoryProjectView, MemoryPromotionNomination, MemoryRebuildReason,
        MemoryRebuildResult, MemoryRebuildTarget, MemoryRecallContentReference,
        MemoryRecallSearchHit, MemoryRecallSearchParams, MemoryRecallSearchResult,
        MemoryRecallSession, MemoryRecallSessionCreateParams, MemoryRecallSessionGetParams,
        MemoryRecallSessionReference, MemoryRecallSessionStatus, MemoryRecallStructuredOutput,
        MemoryRecallTurn, MemoryRecallTurnCancelParams, MemoryRecallTurnRef,
        MemoryRecallTurnSendParams, MemoryRecallTurnStatus, MemoryRecentQueryParams,
        MemoryRecentRefreshParams, MemoryRecipe, MemoryRecipeSnapshot, MemoryRecordKind,
        MemoryRedactionResult, MemoryReferenceRepairParams, MemoryReferenceStore,
        MemoryReprojectReport, MemoryRuntime, MemoryScope, MemoryScopeRebuildParams, MemoryService,
        MemorySkillBinding, MemoryStorage, MemoryTaskGetParams, MemoryTaskListParams,
        MemoryTaskRetryParams, MemoryTaskView, MemoryTreeNode, MemoryWindow, MemoryWorkOrder,
        MemoryWorkOrderScope, NodeStatus, ProjectConsolidationInput, ProjectConsolidationOperation,
        ProjectConsolidationResult, ProjectMemory, ProjectMemoryJob, ProjectMemoryJobStatus,
        ProjectMemorySource, ProjectMemoryState, ProjectMemoryVersion, ProjectMemoryVersionStatus,
        QuarantineReason, RecallPartFacts, RecentConversationSession,
        RecentConversationSessionListParams, RecentConversationView, RecentMemoryErrorView,
        RecentMemoryEvent, RecentMemoryEventCategory, RecentMemoryEventTarget,
        RecentMemoryItemView, RecentMemorySnapshotView, RecentMemoryState, RecentMemoryStateView,
        RecentMemoryStatus, RecentNodeStatus, RecentNodeTodoView, RecentProjectView,
        RecentSessionReferenceView, RecentSnapshotPublicationKind, RecentSnapshotSessionEvidence,
        RecentSnapshotWorkOrderEvidencePack, RecentSnapshotWorkOrderPayload, RecentStateFile,
        RecentStateProject, RecentTopicView, RecentTreeNodeView, ResolvedEvidenceRef,
        SemanticDocument, SemanticMatch, SessionCoverageProjection, SessionCoverageState,
        SessionJobEvaluationContext, SessionMemory, SessionMemoryConsumer, SessionMemoryJob,
        SessionMemoryJobStatus, SessionMemorySourceReference, SessionMemoryStatus,
        SessionWatermarkRecord, SkippedSessionWatermark, SourceAvailability, TodoVerdict,
        TopicEvolutionCommitPayload, TopicTree, UnprocessedMemoryCandidate,
        UnprocessedSessionScanParams, WatchdogTimeoutKind, WatermarksLedger,
        ALLOWED_MEMORY_GENERATION_TOOLS, DEFAULT_BUDGET_POLICY_V1, DEFAULT_BUDGET_POLICY_VERSION,
        DEFAULT_MEMORY_CONTRACT_VERSION, DEFAULT_PROJECTION_POLICY,
        DEFAULT_PROJECTION_POLICY_VERSION, DEFAULT_SNAPSHOT_MEMORY_CONTRACT,
        MAX_RECALL_ANSWER_CHARS, MAX_RECALL_QUERY_CHARS, MAX_RECALL_REFERENCES, RECALL_ADAPTER_ID,
        RECALL_SOURCE_ID,
    };
}

/// 品牌图标纵切能力（ADR-0029 / T08）。
#[cfg(feature = "desktop-slices")]
pub mod brand_icons {
    pub use ::brand_icons::{
        migrate_legacy_shortcut_icons_once, seed_builtin_brand_icons_on_startup,
        AcpMarketIconCandidate, BrandIconCatalogEntry, BrandIconEntry, BrandIconOverride,
        BrandIconRegistryView, BrandIconSource, BrandIconsService, IconRegistrySourceView,
        LegacyShortcutIconRow, ResetBrandIconOverrideParams, SetBrandIconOverrideParams,
        SetIconRegistrySourceParams,
    };
}

pub mod skills {
    pub use ::skills::{
        asset_name_conflict_error, compute_skill_metadata, count_rows_sqlx,
        detect_asset_name_conflicts, detect_format_from_extension, detect_target_provider,
        ensure_no_asset_name_conflicts, extract_description_from_text, get_builtin_skill_markdown,
        install_builtin_skills, latest_scan_status_sqlx, list_builtin_skills,
        load_app_shortcut_settings_sqlx, normalize_markdown_text, normalize_skill_slug,
        parse_skill_frontmatter, save_app_shortcuts_sqlx, seed_skill_defaults_sqlx,
        seed_skill_defaults_with_catalog, skill_backup_root_with_home_sqlx, stable_asset_id,
        AppKind, AppOverview, AppShortcut, ApplyAssetGroupMountResult,
        ApplySkillGroupExclusiveMountResult, ApplySkillGroupMountParams, Asset, AssetFormat,
        AssetGroup, AssetGroupDetail, AssetGroupIconPath, AssetGroupIconSvg, AssetGroupInput,
        AssetGroupMemberOrigin, AssetGroupMountError, AssetGroupResolvedMember, AssetGroupRules,
        AssetIdParams, AssetKind, AssetMount, AssetMountStatus, AssetMountUpdateResult,
        AssetNameConflict, AssetNameConflictMember, AssetProfileParams, AssetRefParams,
        BatchMountItemError, BatchMountPipelineSummary, BatchMountWorkflowInput,
        BatchMountWorkflowOutput, BatchMountWorkflowResult, BuiltinSkillInstallResult,
        BuiltinSkillMetadata, CatalogAsset, CreateProfileParams, CreateSkillGroupParams,
        CreateSourceParams, DeleteAssetParams, DeploymentStrategy, ExecutionResult,
        GitRepositoryInfo, GitSourcePullItemOutcome, GitSyncStatus, GroupIdParams, IdParams,
        ImportSkillParams, ListAssetsParams, MigrateTargetPipelineSummary,
        MigrateTargetToManifestResult, ParsedSkillFrontmatter, PhysicalMountState,
        PhysicalMountStateDto, ProbeSourcePathParams, ProfileSafety, RehydrateMode,
        RehydrateParams, RehydratePipelineSummary, RehydrateResult, RehydrateSourceOutcome,
        RehydrateUpstreamOutcome, RequiredAssetIdParams, RuleSet, SetAssetMountParams,
        SetSkillGroupManualMembersParams, SkillAcquireParams, SkillBackupAssetStatus,
        SkillBackupSettings, SkillBackupState, SkillBackupTaskParams, SkillBatchMountOutcome,
        SkillBatchProfileOutcome, SkillDoctorIssue, SkillDoctorReport,
        SkillGroupExclusiveMountError, SkillGroupExclusiveMountInput, SkillGroupExclusiveMountItem,
        SkillGroupExclusiveMountParams, SkillGroupExclusiveMountPreview,
        SkillGroupExclusiveMountSkippedItem, SkillGroupMountParams, SkillGroupUnionMountOutcome,
        SkillGroupUnionSummary, SkillInvocationMode, SkillMetadata, SkillMountOperationError,
        SkillRemoteCheckParams, SkillRemoteSource, SkillSearchCandidate, SkillSearchParams,
        SkillSearchResult, SkillsGenerationLibrary, SkillsRuntime, SkillsService,
        SkillsSourceRootLookup, SkillsTrackedCatalog, Source, SourceAddParams, SourceInput,
        SourceKind, SourceOrigin, SourceProbeCandidate, SourceProbeResult, SourceRemoveParams,
        SourceScanParams, SourceScanSummary, SourceScannerKind, SplitContainerSourceParams,
        TargetCatalog, TargetPathRule, TargetProfile, TargetProfileDescriptor, TargetProfileInput,
        TargetReconcileResult, TargetScope, UpdateAppShortcutsParams, UpdateAssetDescriptionParams,
        UpdateProfileParams, UpdateSkillBackupSettingsParams, UpdateSkillGroupParams,
        UpdateSourceParams, ASSET_NAME_CONFLICT_CODE, MAX_SKILL_FILE_SIZE_BYTES,
        MEMORY_GENERATION_SKILL_ID, SKILL_BYTE_BUDGET_LIMIT, SKILL_LINE_BUDGET_LIMIT,
        SKILL_PRELOAD_BYTE_BUDGET_LIMIT, SYSTEM_SKILL_SOURCE_ID,
    };
}

/// Accounts 纵切能力（ADR-0029 / T10）。
pub mod accounts {
    pub use ::accounts::{
        cleanup_legacy_web_capture_artifacts_once,
        cleanup_legacy_web_capture_artifacts_once_on_startup, project_acp_account,
        provider_for_site_id, Account, AccountAuthType, AccountConversationBindingPort,
        AccountConversationStreamSpec, AccountCreateParams, AccountCredentialSnapshot,
        AccountCredentialStore, AccountDeleteParams, AccountDeleteResult, AccountDomain,
        AccountHealthUpdateParams, AccountListFilter, AccountListParams, AccountSetEnabledParams,
        AccountStatus, AccountUpdateParams, AccountVerifyParams, AccountVerifyResult, AccountView,
        AccountsService, CredentialCookie, CredentialCookieJar, OAuthCredential,
        ResolvedWebBindingContext, WebAccountCreateParams, WebBrowserEngine, WebSyncAccountConfig,
        WebSyncSourceRebindHook, ACCOUNT_CREDENTIALS_DIR_NAME, ACCOUNT_CREDENTIAL_SCHEMA_VERSION,
        DEFAULT_KEEP_ALIVE_INTERVAL_HOURS,
    };
}

/// Conversation full-text search vertical slice (ADR-0029 / #520).
pub mod conversation_search {
    pub use ::conversation_search::{
        cleanup_old_generations, cleanup_old_generations_at, cleanup_orphan_temporary_generations,
        conversation_search_index_hash, conversation_search_index_root, measure_index_disk_usage,
        migrate_legacy_default_search_index_dir_if_needed, reclaim_orphan_index_roots,
        reclaim_orphan_index_roots_at, search_generation_index, search_generation_session_ids,
        write_index_owner_marker, ConversationCardQuery, ConversationCardSearchRequest,
        ConversationSearchIndexRebuildReport, ConversationSearchIndexStatus,
        ConversationSearchMatch, ConversationSearchMatches, ConversationSearchPort,
        ConversationSearchService, ConversationSessionQuery, ConversationSessionSearchRequest,
        NoopConversationSearchPort, SearchIndexAdvanceConsumer, SearchRetrievalMode,
        ORPHAN_INDEX_ROOT_QUIET_TTL, ORPHAN_TMP_TTL,
    };
}

/// Conversations 纵切能力（ADR-0029 / T11）。
pub mod conversations {
    #[cfg(any(test, feature = "test-support"))]
    pub use ::conversations::test_support;
    #[cfg(any(test, feature = "test-support"))]
    pub use ::conversations::test_support::{ConversationSyncOptions, TieredFetchOutcome};

    // #520 compatibility forwarding for callers still using asset_service::conversations::*
    pub use ::conversation_search::{
        cleanup_old_generations, cleanup_old_generations_at, cleanup_orphan_temporary_generations,
        conversation_search_index_hash, conversation_search_index_root, measure_index_disk_usage,
        migrate_legacy_default_search_index_dir_if_needed, reclaim_orphan_index_roots,
        reclaim_orphan_index_roots_at, search_generation_index, search_generation_session_ids,
        write_index_owner_marker, ConversationCardQuery, ConversationSessionQuery,
        SearchIndexAdvanceConsumer, ORPHAN_INDEX_ROOT_QUIET_TTL, ORPHAN_TMP_TTL,
    };
    pub use ::conversations::{
        activate_conversation_adapter_package_sqlx, activate_conversation_adapter_workspace_sqlx,
        adapter_runtime_content_hash, available_layer_ids,
        bump_conversation_search_source_revision_sqlx_tx,
        clear_legacy_conversation_records_for_source_tx, conversation_card_id_fragment,
        conversation_id_fragment, conversation_id_fragment_len, conversation_id_hex_digest,
        conversation_id_search_fragment, conversation_id_search_term, conversation_storage_error,
        count_web_record_sessions_by_source_sqlx, deactivate_conversation_adapter_package_sqlx,
        decode_turn_doc_row, decode_turn_qa_row, delete_conversation_adapter_package_version_sqlx,
        delete_conversation_stream_tx, derive_conversation_part_id, derive_conversation_turn_id,
        derive_part_id, derive_part_id_key, derive_session_id_parts, derive_turn_id,
        derive_turn_id_key, discover_local_conversation_adapter_packages,
        discover_managed_conversation_adapters_at, disposition_for_origin, driver_to_adapter_id,
        ensure_pricing_ledger_calibrated_sqlx, find_layer, fold_legacy_pseudo_turns,
        fold_legacy_pseudo_turns_with_meta, format_canonical_session_id, get_birth_certificate_tx,
        host_os_usernames, import_conversation_sessions_advanced_sqlx,
        import_conversation_sessions_sqlx, import_web_record_sessions_sqlx,
        import_web_record_sessions_tx, initialize_plugin_enablements_once_on_startup,
        install_conversation_adapter_package_from_spec, is_web_record_adapter, list_adapters,
        list_conversation_adapter_catalog_releases_sqlx,
        list_conversation_adapter_package_versions_sqlx, list_conversation_adapter_packages_sqlx,
        list_conversation_adapters_sqlx, list_conversation_block_locators_sqlx,
        list_conversation_sessions_filtered_sqlx, list_conversation_streams_sqlx,
        list_recent_conversation_sessions_sqlx, load_adapter, load_birth_certificates_batch_conn,
        load_conversation_adapter_package_sqlx, load_conversation_adapter_sqlx,
        load_conversation_block_detail_sqlx, load_conversation_session_detail_sqlx,
        load_conversation_stream_sqlx, load_session_model_turn_counts_sqlx,
        load_session_outline_qa_sqlx, load_source, managed_stream_id,
        migrate_legacy_adapter_hashes, migrate_legacy_dev_override_packages_on_startup,
        migrate_legacy_dev_override_packages_on_startup_at, migrate_legacy_plugin_ids_on_startup,
        normalize_conversation_paths, parse_canonical_session_id_parts,
        parse_conversation_timestamp, parse_session_id_prefix,
        project_external_adapter_command_parts_with_settings, purge_web_records_for_source_tx,
        query_sessions_by_binary_lookup, read_source_sessions_with_adapter_with_settings,
        reconcile_app_conversation_adapters, record_birth_certificate_and_reconcile_sqlx,
        resolve_conversation_session_id_prefix_sqlx, resolve_conversation_turn_id_prefix_sqlx,
        resolve_outline_target_sqlx, resolve_time_window_bounds, resolve_turn_id_by_key_sqlx,
        resolve_turn_prompt_sqlx, resolve_unified_time, run_embedded_js_self_test,
        scaffold_external_adapter, seed_discovered_conversation_adapters,
        split_session_id_for_storage, stable_id,
        update_conversation_adapter_package_version_install_dir_sqlx,
        upsert_birth_certificate_sqlx_tx, upsert_conversation_adapter_catalog_release_sqlx,
        upsert_conversation_adapter_package_sqlx, upsert_conversation_adapter_sqlx,
        upsert_conversation_stream_sqlx, upsert_conversation_stream_tx,
        validate_conversation_adapter_entry_path, validate_conversation_adapter_package_dir,
        validate_portable_stream_id, validate_portable_stream_id_with_os_usernames,
        ActionAvailability, AdapterSelfTestDiagnostic, AdapterSelfTestParams,
        AdapterSelfTestReport, BaseModelEntryDto, ConversationAdapter,
        ConversationAdapterCatalogRefreshParams, ConversationAdapterCatalogRelease,
        ConversationAdapterEnablement, ConversationAdapterEntryPathError, ConversationAdapterKind,
        ConversationAdapterLocalRegisterParams, ConversationAdapterPackage,
        ConversationAdapterPackageCatalogEntry, ConversationAdapterPackageCatalogParams,
        ConversationAdapterPackageChangeAction, ConversationAdapterPackageChangeParams,
        ConversationAdapterPackageChangePreflight, ConversationAdapterPackageChangeRisk,
        ConversationAdapterPackageInspectParams, ConversationAdapterPackageInspection,
        ConversationAdapterPackageInstallParams, ConversationAdapterPackageInstallSource,
        ConversationAdapterPackageInstallSourceKind, ConversationAdapterPackageInstallSpec,
        ConversationAdapterPackageOrigin, ConversationAdapterPackageRecordKind,
        ConversationAdapterPackageReleaseListParams, ConversationAdapterPackageUninstallParams,
        ConversationAdapterPackageUpdateCheckParams, ConversationAdapterPackageUpdatePolicyParams,
        ConversationAdapterPackageUpdateStatus, ConversationAdapterPackageVersion,
        ConversationAdapterPackageVersionChangeParams, ConversationAdapterPluginKind,
        ConversationAdapterReleaseChannel, ConversationAdapterRuntimeGateStatus,
        ConversationAdapterRuntimeKind, ConversationAdapterRuntimeStatus,
        ConversationAdapterToggleParams, ConversationAdapterTrustState,
        ConversationAdapterUnregisterParams, ConversationAdapterWorkspaceUpgradeParams,
        ConversationBirthCertificate, ConversationBlockDetail, ConversationBlockGetParams,
        ConversationBlockListParams, ConversationBlockLocator, ConversationCardDetail,
        ConversationCardGetParams, ConversationCardKindDefinition, ConversationCardKindLabels,
        ConversationCardRenderer, ConversationCleanupCandidate,
        ConversationCleanupCandidateCategory, ConversationCleanupCandidateParams,
        ConversationCleanupCandidateReport, ConversationCleanupCandidateSummary,
        ConversationCleanupCategoryCounts, ConversationCleanupDeleted, ConversationCleanupMode,
        ConversationCleanupParams, ConversationCleanupPostCheck, ConversationCleanupReport,
        ConversationCleanupRequest, ConversationCleanupSkipped, ConversationCleanupTarget,
        ConversationCommandProjection, ConversationCommandProjectionParams,
        ConversationCommandProjectionPart, ConversationContentCardDescriptor,
        ConversationContentNode, ConversationDataAuditParams, ConversationDataRepairParams,
        ConversationDataRollbackParams, ConversationDatabaseMergeParams,
        ConversationDatabaseMergeReport, ConversationExportContentFilter, ConversationImportResult,
        ConversationIncrementalSearchParams, ConversationNoisePolicyParams, ConversationOutline,
        ConversationOutlineDetailLevel, ConversationOutlineParams, ConversationPackageUpdatePolicy,
        ConversationPart, ConversationPartKind, ConversationPartRole,
        ConversationPartTranslationUpdateParams, ConversationRecordKind,
        ConversationScriptCatalogEntry, ConversationScriptCatalogParams,
        ConversationScriptInstallParams, ConversationSearchHit,
        ConversationSearchIndexRebuildReport, ConversationSearchIndexStatus,
        ConversationSearchPage, ConversationSearchParams, ConversationSearchResult,
        ConversationSearchScope, ConversationSearchTaskResultGetParams,
        ConversationSearchTaskSummary, ConversationSession, ConversationSessionDetail,
        ConversationSessionExportParams, ConversationSessionGetParams,
        ConversationSessionListFilter, ConversationSessionListItem, ConversationSessionListParams,
        ConversationSessionOutlineParams, ConversationSkillInvocation,
        ConversationSkillInvocationOverview, ConversationSkillInvocationOverviewParams,
        ConversationSkillInvocationSessionHit, ConversationSkillInvocationSessionsPage,
        ConversationSkillInvocationSessionsParams, ConversationSkillInvocationSummary,
        ConversationSkillInvocationTurnHit, ConversationSkillNeedsRemappingItem,
        ConversationSourceKind, ConversationStream, ConversationSyncMode, ConversationSyncParams,
        ConversationSyncRun, ConversationSyncStatus, ConversationTranslationModelsResult,
        ConversationTurn, ConversationTurnDetail, ConversationTurnGetParams,
        ConversationTurnListParams, ConversationTurnOutline, ConversationsMigrationHook,
        ConversationsRuntime, ConversationsService, ConversationsSkillInvocationStats,
        CurrencyCostDto, ExternalAdapterProgressListener, ExternalAdapterRegisterParams,
        ExternalAdapterRunResult, ExternalAdapterScaffoldParams, ExternalAdapterScaffoldResult,
        ExternalAdapterTryRunParams, ExternalAdapterValidateParams,
        ExternalAdapterValidationResult, FillCustomPricesResultDto, FoldedTurnGroup,
        IdPrefixEntityKind, InstallSourceKind, LegacyReprojectionReport, MainDbManagedStreamPort,
        MainDbSessionBirthSink, ModelPriceEntryDto, ModelPricingCatalogDto, ModelPricingSourceDto,
        ModelPricingStatusDto, ModelPricingSyncResultDto, ModelTagDefinitionDto, ModelTagTone,
        ModelTagUpsertInputDto, NormalizedConversationPart, NormalizedConversationSession,
        NormalizedConversationTurn, NormalizedSkillMention, PluginEnablement,
        RawModelBindingEntryDto, SessionIdBytes, SessionIdKeyLookup, SessionIdTail,
        SessionModelTagSummaryDto, SessionSyncFailure, SessionSyncWarning, SessionTurnRow,
        ThreeTierTables, TriadPart, TurnProcess, TurnUsage, UsageDailyTrendBucketDto,
        UsageDashboardDto, UsageDashboardFilter, UsageDateBreakdownDto, UsageHeroOverviewDto,
        UsageModelBreakdownDto, UsageProjectBreakdownDto, UsageSourceBreakdownDto,
        ALLOWED_ICON_HINTS, BIRTH_DISPOSITION_DROP, BIRTH_DISPOSITION_HIDE, CARD_SHORT_ID_BASE_LEN,
        CONVERSATION_CLEANUP_CANDIDATE_SCHEMA_VERSION, CONVERSATION_CLEANUP_SCHEMA_VERSION,
        CONVERSATION_MERGE_SCHEMA_VERSION, MANAGED_STREAM_ADAPTER_ID, MANAGED_STREAM_ID_PREFIX,
        MIN_ID_PREFIX_LEN, PACKAGES_DIR_NAME, SESSION_SHORT_ID_BASE_LEN, TURN_SHORT_ID_BASE_LEN,
    };

    pub mod card_translation {
        pub use ::conversations::{ActionAvailability, ConversationTranslationModelsResult};
    }

    pub mod managed_stream_port {
        pub use ::conversations::{
            managed_stream_id, MainDbManagedStreamPort, MANAGED_STREAM_ADAPTER_ID,
            MANAGED_STREAM_ID_PREFIX,
        };
    }

    pub mod conversation_sync_support {
        pub use ::conversations::is_web_record_adapter;
    }

    pub mod conversation_storage {
        pub use ::conversations::{list_adapters, load_adapter};
    }

    pub mod conversation_streams {
        pub use ::conversations::load_source;
    }

    pub mod conversation_adapters {
        pub use ::conversations::conversation_storage_error;
    }

    pub mod conversation_adapter_installer {
        pub use ::conversations::install_conversation_adapter_package_from_spec;
    }
}

#[cfg(test)]
mod bootstrap_tests;
#[cfg(test)]
mod system_tests;
