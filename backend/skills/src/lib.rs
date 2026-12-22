#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Skills vertical slice (ADR-0029 / T09).
//!
//! Default-private four sublayers (`domain`, `store`, `infra`, `service`) with
//! curated re-exports only. All `skill_*` tables are owned here.

mod domain;
mod infra;
mod service;
mod store;

#[cfg(test)]
mod test_support;

pub use domain::catalog::{
    compute_skill_metadata, detect_format_from_extension, extract_description_from_text,
    normalize_markdown_text, normalize_skill_slug, parse_skill_frontmatter, stable_asset_id,
    AppOverview, Asset, AssetFormat, AssetKind, CatalogAsset, GitRepositoryInfo, GitSyncStatus,
    ParsedSkillFrontmatter, RehydrateMode, RehydrateParams, RehydrateResult,
    RehydrateSourceOutcome, RehydrateUpstreamOutcome, SkillBackupAssetStatus, SkillBackupSettings,
    SkillBackupState, SkillInvocationMode, SkillMetadata, SkillRemoteSource, Source, SourceKind,
    SourceOrigin, SourceProbeCandidate, SourceProbeResult, SourceScannerKind,
    SKILL_BYTE_BUDGET_LIMIT, SKILL_LINE_BUDGET_LIMIT, SKILL_PRELOAD_BYTE_BUDGET_LIMIT,
    SYSTEM_SKILL_SOURCE_ID,
};
pub use domain::mounting::{
    AppKind, AppShortcut, ApplyAssetGroupMountResult, ApplySkillGroupExclusiveMountResult,
    AssetGroup, AssetGroupDetail, AssetGroupIconPath, AssetGroupIconSvg, AssetGroupMemberOrigin,
    AssetGroupMountError, AssetGroupResolvedMember, AssetGroupRules, AssetMount, AssetMountStatus,
    AssetMountUpdateResult, AssetNameConflict, AssetNameConflictMember, DeploymentStrategy,
    MigrateTargetToManifestResult, PhysicalMountState, PhysicalMountStateDto, ProfileSafety,
    RuleSet, SkillBatchMountOutcome, SkillBatchProfileOutcome, SkillDoctorIssue, SkillDoctorReport,
    SkillGroupExclusiveMountError, SkillGroupExclusiveMountItem, SkillGroupExclusiveMountPreview,
    SkillGroupExclusiveMountSkippedItem, SkillGroupUnionMountOutcome, SkillGroupUnionSummary,
    SkillMountOperationError, TargetPathRule, TargetProfile, TargetProfileDescriptor,
    TargetReconcileResult, TargetScope,
};
pub use infra::target_catalog::{detect_target_provider, TargetCatalog};
pub use service::catalog::builtin_skills::{
    get_builtin_skill_markdown, install_builtin_skills, list_builtin_skills,
    BuiltinSkillInstallResult, BuiltinSkillMetadata,
};
pub use service::catalog::catalog_ops::skill_backup_root_with_home_sqlx;
pub use service::catalog::params::SkillSearchCandidate;
pub use service::catalog::params::{
    AssetIdParams, AssetRefParams, CreateSourceParams, DeleteAssetParams, ImportSkillParams,
    ListAssetsParams, ProbeSourcePathParams, RequiredAssetIdParams, SkillAcquireParams,
    SkillBackupTaskParams, SkillRemoteCheckParams, SkillSearchParams, SkillSearchResult,
    SourceAddParams, SourceRemoveParams, SourceScanParams, SplitContainerSourceParams,
    UpdateAssetDescriptionParams, UpdateSkillBackupSettingsParams, UpdateSourceParams,
};
pub use service::catalog::service::SkillsService;
pub use service::catalog::sources::{GitSourcePullItemOutcome, SourceScanSummary};
pub use service::defaults::{seed_skill_defaults_sqlx, seed_skill_defaults_with_catalog};
pub use service::generation_skill::{MAX_SKILL_FILE_SIZE_BYTES, MEMORY_GENERATION_SKILL_ID};
pub use service::mounting::mounts::{
    BatchMountItemError, BatchMountWorkflowInput, BatchMountWorkflowOutput,
    BatchMountWorkflowResult,
};
pub use service::mounting::name_conflicts::{
    asset_name_conflict_error, detect_asset_name_conflicts, ensure_no_asset_name_conflicts,
    ASSET_NAME_CONFLICT_CODE,
};
pub use service::mounting::params::{
    ApplySkillGroupMountParams, AssetProfileParams, CreateProfileParams, CreateSkillGroupParams,
    GroupIdParams, IdParams, SetAssetMountParams, SetSkillGroupManualMembersParams,
    SkillGroupExclusiveMountParams, SkillGroupMountParams, UpdateAppShortcutsParams,
    UpdateProfileParams, UpdateSkillGroupParams,
};
pub use service::mounting::pipelines::{
    BatchMountPipelineSummary, MigrateTargetPipelineSummary, RehydratePipelineSummary,
};
pub use service::mounting::types::{
    AssetGroupInput, ExecutionResult, SkillGroupExclusiveMountInput, SourceInput,
    TargetProfileInput,
};
pub use service::ports::{SkillsGenerationLibrary, SkillsSourceRootLookup};
pub use service::runtime::SkillsRuntime;
pub use store::mounting::shortcut_repo::{
    load_app_shortcut_settings_sqlx, save_app_shortcuts_sqlx,
};
pub use store::query_helpers::{
    count_rows as count_rows_sqlx, latest_scan_status as latest_scan_status_sqlx,
};
