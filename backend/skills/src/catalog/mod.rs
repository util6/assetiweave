pub mod asset_repo;
pub mod assets;
pub mod builtin_skills;
pub mod catalog_ops;
pub mod catalog_ports;
pub mod classifier_rules;
pub mod group_repo;
pub mod model;
pub mod params;
pub mod read_models;
pub mod rehydrate;
pub mod remapping_repo;
pub mod skill_frontmatter;
pub mod skill_remote;
pub mod skill_remote_client;
pub mod skill_remote_repo;
pub mod skill_remote_search;
pub mod skills;
pub mod skills_groups;
pub mod source_probe;
pub mod source_repo;
pub mod source_scanner;
pub mod sources;

pub use classifier_rules::{
    detect_format_from_extension, extract_description_from_text, normalize_markdown_text,
};
pub use model::{
    stable_asset_id, system_skill_source, Asset, AssetFormat, AssetKind, GitSyncStatus, Source,
    SourceKind, SourceOrigin, SourceProbeCandidate, SourceProbeResult, SourceScannerKind,
    SYSTEM_SKILL_SOURCE_ID,
};
pub use read_models::{
    AppOverview, CatalogAsset, GitRepositoryInfo, RehydrateMode, RehydrateParams, RehydrateResult,
    RehydrateSourceOutcome, RehydrateUpstreamOutcome, SkillBackupAssetStatus, SkillBackupSettings,
    SkillBackupState, SkillRemoteSource,
};
pub use skill_frontmatter::{
    compute_skill_metadata, normalize_skill_slug, parse_skill_frontmatter, ParsedSkillFrontmatter,
    SkillInvocationMode, SkillMetadata, SKILL_BYTE_BUDGET_LIMIT, SKILL_LINE_BUDGET_LIMIT,
    SKILL_PRELOAD_BYTE_BUDGET_LIMIT,
};
