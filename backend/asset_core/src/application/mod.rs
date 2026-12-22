pub mod accounts;
pub mod agents;
pub mod catalog;
pub mod conversations;
pub mod memory;
pub mod mounting;
pub mod system;
pub mod web_bridge;

pub mod error;
pub mod prelude;
#[cfg(test)]
pub(crate) mod test_asset_service;
#[cfg(test)]
pub use crate::application::test_asset_service::AppService;

pub use error::{AppError, AppResult};

#[cfg(test)]
mod tests;

pub use catalog::builtin_skills::{
    get_builtin_skill_markdown, list_builtin_skills, BuiltinSkillMetadata,
};
pub use catalog::params::{
    AssetIdParams, AssetRefParams, CreateSourceParams, DeleteAssetParams, ImportSkillParams,
    ListAssetsParams, ProbeSourcePathParams, RequiredAssetIdParams, SkillAcquireParams,
    SkillBackupTaskParams, SkillRemoteCheckParams, SkillSearchParams, SkillSearchResult,
    SourceAddParams, SourceRemoveParams, SourceScanParams, SplitContainerSourceParams,
    UpdateAssetDescriptionParams, UpdateSkillBackupSettingsParams, UpdateSourceParams,
};
pub use catalog::sources::GitSourcePullItemOutcome;
pub use conversations::{
    conversation_adapter_catalog_v2::ConversationAdapterPackageUpdateStatus,
    conversation_cleanup::{
        ConversationCleanupDeleted, ConversationCleanupMode, ConversationCleanupPostCheck,
        ConversationCleanupReport, ConversationCleanupRequest, ConversationCleanupSkipped,
        ConversationCleanupTarget,
    },
    conversation_cleanup_candidates::{
        ConversationCleanupCandidate, ConversationCleanupCandidateCategory,
        ConversationCleanupCandidateReport, ConversationCleanupCandidateSummary,
        ConversationCleanupCategoryCounts,
    },
    conversation_merge::{ConversationDatabaseMergeReport, CONVERSATION_MERGE_SCHEMA_VERSION},
    conversation_plugin_enablement::ConversationAdapterEnablement,
    conversation_script_catalog::{
        ConversationAdapterPackageCatalogEntry, ConversationAdapterPackageChangePreflight,
        ConversationAdapterPackageInspection, ConversationScriptCatalogEntry,
    },
    params::{
        ConversationAdapterCatalogRefreshParams, ConversationAdapterLocalRegisterParams,
        ConversationAdapterPackageCatalogParams, ConversationAdapterPackageChangeParams,
        ConversationAdapterPackageInspectParams, ConversationAdapterPackageInstallParams,
        ConversationAdapterPackageReleaseListParams, ConversationAdapterPackageUninstallParams,
        ConversationAdapterPackageUpdateCheckParams, ConversationAdapterPackageUpdatePolicyParams,
        ConversationAdapterPackageVersionChangeParams, ConversationAdapterToggleParams,
        ConversationAdapterUnregisterParams, ConversationAdapterWorkspaceUpgradeParams,
        ConversationBlockGetParams, ConversationBlockListParams, ConversationCardGetParams,
        ConversationCleanupCandidateParams, ConversationCleanupParams, ConversationDataAuditParams,
        ConversationDataRepairParams, ConversationDataRollbackParams,
        ConversationDatabaseMergeParams, ConversationIncrementalSearchParams,
        ConversationNoisePolicyParams, ConversationOutlineParams,
        ConversationPartTranslationUpdateParams, ConversationScriptCatalogParams,
        ConversationScriptInstallParams, ConversationSearchParams, ConversationSearchResult,
        ConversationSearchTaskResultGetParams, ConversationSearchTaskSummary,
        ConversationSessionExportParams, ConversationSessionGetParams,
        ConversationSessionListParams, ConversationSessionOutlineParams, ConversationSyncMode,
        ConversationSyncParams, ConversationTurnGetParams, ConversationTurnListParams,
    },
    resolve_time_window_bounds, resolve_unified_time,
};
pub use memory::params::{
    MemoryContextResolveParams, MemoryNodeStatusUpdateParams, MemoryProjectGetParams,
    MemoryProjectStateGetParams, MemoryRebuildReason, MemoryRebuildTarget,
    MemoryRecallSearchParams, MemoryRecallSessionCreateParams, MemoryRecallSessionGetParams,
    MemoryRecallTurnCancelParams, MemoryRecallTurnSendParams, MemoryRecentQueryParams,
    MemoryRecentRefreshParams, MemoryScopeRebuildParams, MemoryTaskGetParams, MemoryTaskListParams,
    MemoryTaskRetryParams,
};
pub use mounting::{
    mounts::BatchMountWorkflowInput,
    name_conflicts::{
        asset_name_conflict_error, detect_asset_name_conflicts, ensure_no_asset_name_conflicts,
        ASSET_NAME_CONFLICT_CODE,
    },
    params::{
        ApplySkillGroupMountParams, AssetProfileParams, CreateProfileParams,
        CreateSkillGroupParams, GroupIdParams, IdParams, SetAssetMountParams,
        SetSkillGroupManualMembersParams, SkillGroupExclusiveMountParams, SkillGroupMountParams,
        UpdateProfileParams, UpdateSkillGroupParams,
    },
};
pub use system::icons::{ResetBrandIconOverrideParams, SetBrandIconOverrideParams};
pub use system::icons_acp_cache::AcpMarketIconCandidate;
pub use system::icons_registry::{IconRegistrySourceView, SetIconRegistrySourceParams};
pub use system::params::{
    BackgroundTaskGetParams, InitializeAppLocaleParams, LogsGetSnapshotParams,
    LogsWriteOperationParams, SaveAppSettingsParams, UpdateAppShortcutsParams,
    UpdateNavigationModelParams,
};
pub use system::state_revisions::StateRevisionsView;
