pub mod batch_apply;
pub mod doctor;
pub mod drivers;
pub mod groups;
pub mod groups_exclusive_preview;
pub mod model;
pub mod mount_ops;
pub mod mount_repo;
pub mod mount_snapshot_repo;
pub mod mount_symlinks;
pub mod mounts;
pub mod name_conflicts;
pub mod params;
pub mod pipelines;
pub mod profile_ops;
pub mod profile_repo;
pub mod profiles;
pub mod read_models;
pub mod reconcile;
pub mod shortcut_repo;
pub mod shortcuts;
pub mod skill_batch;
pub mod target_catalog;
pub mod targeting;
pub mod types;

pub use model::{
    AppKind, AssetGroup, AssetGroupDetail, AssetGroupIconPath, AssetGroupIconSvg,
    AssetGroupMemberOrigin, AssetGroupResolvedMember, AssetGroupRules, AssetMount,
    DeploymentStrategy, PhysicalMountState, ProfileSafety, RuleSet, TargetPathRule, TargetProfile,
    TargetProfileDescriptor, TargetScope,
};
pub use read_models::{
    ApplyAssetGroupMountResult, ApplySkillGroupExclusiveMountResult, AssetGroupMountError,
    AssetMountStatus, AssetMountUpdateResult, AssetNameConflict, AssetNameConflictMember,
    MigrateTargetToManifestResult, PhysicalMountStateDto, SkillBatchMountOutcome,
    SkillBatchProfileOutcome, SkillDoctorIssue, SkillDoctorReport, SkillGroupExclusiveMountError,
    SkillGroupExclusiveMountItem, SkillGroupExclusiveMountPreview,
    SkillGroupExclusiveMountSkippedItem, SkillGroupUnionMountOutcome, SkillGroupUnionSummary,
    SkillMountOperationError, TargetReconcileResult,
};
pub use shortcuts::AppShortcut;
#[allow(unused_imports)]
pub use types::{
    AssetGroupInput, ExecutionResult, SkillGroupExclusiveMountInput, SourceInput,
    TargetProfileInput,
};

#[cfg(test)]
#[path = "mounts_test_support.rs"]
mod test_support;
