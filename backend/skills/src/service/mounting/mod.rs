pub mod batch_apply;
pub mod doctor;
pub mod drivers;
pub mod groups;
pub mod groups_exclusive_preview;
pub mod mount_ops;
pub mod mount_symlinks;
pub mod mounts;
pub mod name_conflicts;
pub mod params;
pub mod pipelines;
pub mod profile_ops;
pub mod profiles;
pub mod reconcile;
pub mod skill_batch;
pub mod target_catalog;
pub mod targeting;
pub mod types;

#[allow(unused_imports)]
pub use types::{
    AssetGroupInput, ExecutionResult, SkillGroupExclusiveMountInput, SourceInput,
    TargetProfileInput,
};

#[cfg(test)]
#[path = "mounts_test_support.rs"]
mod test_support;
