#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Top-level in-process composition root (ADR-0029 / T07).
//!
//! `asset_service` owns the single `AppService` / `AppHost` orchestration
//! boundary and workbench navigation tables. Domain slices remain exposed
//! through namespace submodules; no root-level wildcard re-export is allowed.

mod bootstrap;
mod database_space;
mod delegates;
#[path = "delegates/skills_catalog.rs"]
mod skills_catalog_delegate;
#[path = "delegates/skills_mounting.rs"]
mod skills_mounting_delegate;
mod host;
mod service;
mod settings;
mod shutdown;
mod state_revisions;
mod system;
mod task_retry;
mod tasks_public;
pub mod web_bridge;
pub mod workbench;

pub use asset_core::application::{AppError, AppResult};
pub use host::{current_process_runtime, install_process_runtime, AppHost, AppRuntime, RuntimeRole};
pub use service::AppService;

/// 内核运行时视界（零业务 `KernelRuntime` 及运行时配置）。
pub mod kernel {
    pub use asset_core::infrastructure::runtime::{
        KernelRuntime, RuntimeConfig, ShutdownReport, ShutdownState,
    };
    pub use asset_core::store::Database;
}

/// 品牌图标纵切能力（T08 前暂由 `asset_core` 承载）。
pub mod brand_icons {
    pub use ::brand_icons::{
        AcpMarketIconCandidate, BrandIconCatalogEntry, BrandIconEntry, BrandIconOverride,
        BrandIconRegistryView, BrandIconSource, BrandIconsService, IconRegistrySourceView,
        LegacyShortcutIconRow, ResetBrandIconOverrideParams, SetBrandIconOverrideParams,
        SetIconRegistrySourceParams, migrate_legacy_shortcut_icons_once,
        seed_builtin_brand_icons_on_startup,
    };
}

pub mod skills {
    pub use ::skills::{
        compute_skill_metadata, detect_format_from_extension, extract_description_from_text,
        normalize_markdown_text, normalize_skill_slug, parse_skill_frontmatter, stable_asset_id,
        AppOverview, Asset, AssetFormat, AssetKind, CatalogAsset, GitRepositoryInfo,
        GitSyncStatus, ParsedSkillFrontmatter, RehydrateMode, RehydrateParams, RehydrateResult,
        RehydrateSourceOutcome, RehydrateUpstreamOutcome, skill_backup_root_with_home_sqlx, SkillBackupAssetStatus,
        SkillBackupSettings, SkillBackupState, SkillInvocationMode, SkillMetadata,
        SkillRemoteSource, Source, SourceKind, SourceOrigin, SourceProbeCandidate,
        SourceProbeResult, SourceScannerKind, SYSTEM_SKILL_SOURCE_ID, SKILL_BYTE_BUDGET_LIMIT,
        SKILL_LINE_BUDGET_LIMIT, SKILL_PRELOAD_BYTE_BUDGET_LIMIT, AppKind, AppShortcut,
        ApplyAssetGroupMountResult, ApplySkillGroupExclusiveMountResult, AssetGroup,
        AssetGroupDetail, AssetGroupIconPath, AssetGroupIconSvg, AssetGroupMemberOrigin,
        AssetGroupMountError, AssetGroupResolvedMember, AssetGroupRules, AssetMount,
        AssetMountStatus, AssetMountUpdateResult, AssetNameConflict, AssetNameConflictMember,
        DeploymentStrategy, MigrateTargetToManifestResult, PhysicalMountState,
        PhysicalMountStateDto, ProfileSafety, RuleSet, SkillBatchMountOutcome,
        SkillBatchProfileOutcome, SkillDoctorIssue, SkillDoctorReport,
        SkillGroupExclusiveMountError, SkillGroupExclusiveMountItem,
        SkillGroupExclusiveMountPreview, SkillGroupExclusiveMountSkippedItem,
        SkillGroupUnionMountOutcome, SkillGroupUnionSummary, SkillMountOperationError,
        TargetPathRule, TargetProfile, TargetProfileDescriptor, TargetReconcileResult,
        TargetScope, detect_target_provider, TargetCatalog, get_builtin_skill_markdown,
        install_builtin_skills, list_builtin_skills, BuiltinSkillInstallResult,
        BuiltinSkillMetadata, AssetIdParams, AssetRefParams, CreateSourceParams,
        DeleteAssetParams, ImportSkillParams, ListAssetsParams, ProbeSourcePathParams,
        RequiredAssetIdParams, SkillAcquireParams, SkillBackupTaskParams, SkillRemoteCheckParams,
        SkillSearchParams, SkillSearchResult, SourceAddParams, SourceRemoveParams,
        SourceScanParams, SplitContainerSourceParams, UpdateAssetDescriptionParams,
        UpdateSkillBackupSettingsParams, UpdateSourceParams, SkillsService, SkillSearchCandidate,
        GitSourcePullItemOutcome, SourceScanSummary, seed_skill_defaults_sqlx,
        seed_skill_defaults_with_catalog, MAX_SKILL_FILE_SIZE_BYTES, MEMORY_GENERATION_SKILL_ID,
        BatchMountItemError, BatchMountWorkflowInput, BatchMountWorkflowOutput,
        BatchMountWorkflowResult, asset_name_conflict_error, detect_asset_name_conflicts,
        ensure_no_asset_name_conflicts, ASSET_NAME_CONFLICT_CODE, ApplySkillGroupMountParams,
        AssetProfileParams, CreateProfileParams, CreateSkillGroupParams, GroupIdParams, IdParams,
        SetAssetMountParams, SetSkillGroupManualMembersParams, SkillGroupExclusiveMountParams,
        SkillGroupMountParams, UpdateAppShortcutsParams, UpdateProfileParams,
        UpdateSkillGroupParams, BatchMountPipelineSummary, MigrateTargetPipelineSummary,
        RehydratePipelineSummary, AssetGroupInput, ExecutionResult,
        SkillGroupExclusiveMountInput, SourceInput, TargetProfileInput, SkillsGenerationLibrary,
        SkillsSourceRootLookup, SkillsRuntime, count_rows_sqlx, latest_scan_status_sqlx,
        load_app_shortcut_settings_sqlx, save_app_shortcuts_sqlx,
    };
}

/// Accounts 纵切能力（ADR-0029 / T10）。
pub mod accounts {
    pub use ::accounts::{
        cleanup_legacy_web_capture_artifacts_once,
        cleanup_legacy_web_capture_artifacts_once_on_startup, dto, legacy_cleanup, params,
        project_acp_account, provider_for_site_id, store, Account, AccountAuthType,
        AccountConversationBindingPort, AccountConversationStreamSpec, AccountCreateParams,
        AccountCredentialSnapshot, AccountCredentialStore, AccountDeleteParams,
        AccountDeleteResult, AccountDomain, AccountHealthUpdateParams, AccountListFilter,
        AccountListParams, AccountSetEnabledParams, AccountStatus, AccountUpdateParams,
        AccountVerifyParams, AccountVerifyResult, AccountView, AccountsService, CredentialCookie,
        CredentialCookieJar, OAuthCredential, ResolvedWebBindingContext, WebAccountCreateParams,
        WebSyncSourceRebindHook,
        WebBrowserEngine, WebSyncAccountConfig, ACCOUNT_CREDENTIALS_DIR_NAME,
        ACCOUNT_CREDENTIAL_SCHEMA_VERSION, DEFAULT_KEEP_ALIVE_INTERVAL_HOURS,
    };
}

/// Conversations 纵切能力（T11 前暂由 `asset_core` 承载）。
pub mod conversations {
    pub use asset_core::application::conversations;
}

/// Memory 纵切能力（T12 前暂由 `asset_core` 承载）。
pub mod memory {
    pub use asset_core::application::memory;
}

/// Agents 编排胶水（T14 前暂由 `asset_core` 承载）。
pub mod agents {
    pub use asset_core::application::agents;
}
