use asset_service::skills::{RehydrateMode, SourceOrigin};
use clap::{Args, Subcommand, ValueEnum};

pub use super::skill_group::*;

#[derive(Args, Debug)]
#[command(
    about = "Manage skills and mounting relationships",
    after_long_help = crate::affordance::skill::help("skill")
)]
pub struct SkillArgs {
    #[command(subcommand)]
    pub command: SkillCommands,
}

#[derive(Subcommand, Debug)]
pub enum SkillCommands {
    #[command(
        about = "List installed skills with source, group, origin and keyword filters",
        after_long_help = crate::affordance::skill::help("list")
    )]
    List(SkillListArgs),

    #[command(
        alias = "b",
        about = "Inspect built-in skills",
        after_long_help = crate::affordance::skill::help("builtin")
    )]
    Builtin(SkillBuiltinArgs),

    #[command(
        about = "Read raw markdown content of a built-in skill",
        after_long_help = crate::affordance::skill::help("read")
    )]
    Read(SkillReadArgs),

    #[command(
        about = "Mount one or more skills to one or more target profiles",
        after_long_help = crate::affordance::skill::help("mount")
    )]
    Mount(SkillMountArgs),

    #[command(
        about = "Unmount one or more skills from target profiles, or all managed mounts",
        after_long_help = crate::affordance::skill::help("unmount")
    )]
    Unmount(SkillUnmountArgs),

    #[command(
        about = "Inspect physical skill mount status across target profiles",
        after_long_help = crate::affordance::skill::help("mounts")
    )]
    Mounts(SkillMountsArgs),

    #[command(
        about = "Import a local skill directory into the backup library",
        after_long_help = crate::affordance::skill::help("import")
    )]
    Import(SkillImportArgs),

    #[command(
        about = "Back up one or more indexed skills into the library",
        after_long_help = crate::affordance::skill::help("backup")
    )]
    Backup(SkillBackupArgs),

    #[command(
        about = "Delete a skill from the library",
        after_long_help = crate::affordance::skill::help("delete")
    )]
    Delete(SkillDeleteArgs),

    #[command(
        about = "Manage skill groups",
        after_long_help = crate::affordance::skill::help("group")
    )]
    Group(SkillGroupArgs),

    #[command(
        about = "Search internet providers for skills",
        after_long_help = crate::affordance::skill::help("search")
    )]
    Search(SkillSearchArgs),

    #[command(
        about = "Download and import a skill candidate",
        after_long_help = crate::affordance::skill::help("acquire")
    )]
    Acquire(SkillAcquireArgs),

    #[command(
        about = "Inspect acquired skill remote sources",
        after_long_help = crate::affordance::skill::help("remote")
    )]
    Remote(SkillRemoteArgs),

    #[command(
        about = "Reconcile manifest projections and symlinks for target profiles",
        after_long_help = crate::affordance::skill::help("reconcile")
    )]
    Reconcile(SkillReconcileArgs),

    #[command(
        about = "Run strictly read-only health diagnosis on skill sources, manifests, and mounts",
        after_long_help = crate::affordance::skill::help("doctor")
    )]
    Doctor,

    #[command(
        about = "Rehydrate missing git_repo sources and loose remote skills and reconcile targets",
        after_long_help = crate::affordance::skill::help("rehydrate")
    )]
    Rehydrate(SkillRehydrateArgs),
}

#[derive(Args, Debug)]
pub struct SkillListArgs {
    #[arg(
        long = "source",
        value_name = "SOURCE_REF",
        num_args = 1..,
        help = "Filter by source ID or unique case-insensitive source name (repeatable; multiple sources are OR-ed)"
    )]
    pub source: Vec<String>,

    #[arg(
        long = "group",
        value_name = "GROUP_REF",
        help = "Filter by asset group ID or unique case-insensitive group name"
    )]
    pub group: Option<String>,

    #[arg(
        long = "origin",
        value_enum,
        ignore_case = true,
        value_name = "KIND",
        help = "Filter by source origin kind: git_repo, local_folder, app_target, app_local, assetiweave_library, assetiweave_system, custom"
    )]
    pub origin: Option<SkillOriginFilter>,

    #[arg(
        long = "query",
        value_name = "TEXT",
        help = "Case-insensitive keyword matched against skill name and description"
    )]
    pub query: Option<String>,
}

/// `skill list --origin` 的来源类型过滤取值（对应 `SourceOrigin`）。
///
/// 该枚举有意在 CLI 参数层镜像领域枚举，避免把 clap 派生耦合进 `asset_core`；
/// `asset_service::skills::SourceOrigin` 新增变体时需同步这里及 [`Self::source_origin`]。
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillOriginFilter {
    #[value(name = "git_repo")]
    GitRepo,
    #[value(name = "local_folder")]
    LocalFolder,
    #[value(name = "app_target")]
    AppTarget,
    #[value(name = "app_local")]
    AppLocal,
    #[value(name = "assetiweave_library")]
    AssetiweaveLibrary,
    #[value(name = "assetiweave_system")]
    AssetiweaveSystem,
    Custom,
}

impl SkillOriginFilter {
    pub fn source_origin(self) -> SourceOrigin {
        match self {
            Self::GitRepo => SourceOrigin::GitRepo,
            Self::LocalFolder => SourceOrigin::LocalFolder,
            Self::AppTarget => SourceOrigin::AppTarget,
            Self::AppLocal => SourceOrigin::AppLocal,
            Self::AssetiweaveLibrary => SourceOrigin::AssetiweaveLibrary,
            Self::AssetiweaveSystem => SourceOrigin::AssetiweaveSystem,
            Self::Custom => SourceOrigin::Custom,
        }
    }
}

#[derive(Args, Debug)]
pub struct SkillBuiltinArgs {
    #[command(subcommand)]
    pub command: SkillBuiltinCommands,
}

#[derive(Subcommand, Debug)]
pub enum SkillBuiltinCommands {
    #[command(
        about = "List built-in skills with descriptions",
        after_long_help = crate::affordance::skill::help("builtin list")
    )]
    List,

    #[command(
        about = "Read raw markdown content of a built-in skill",
        after_long_help = crate::affordance::skill::help("builtin read")
    )]
    Read(SkillReadArgs),
}

#[derive(Args, Debug)]
pub struct SkillReadArgs {
    #[arg(help = "Built-in skill name or ID")]
    pub name: String,
}

#[derive(Args, Debug)]
pub struct SkillSearchArgs {
    #[arg(long, help = "skill search query")]
    pub query: String,

    #[arg(long, default_value = "github", help = "search provider")]
    pub provider: String,

    #[arg(long, default_value_t = 10, help = "maximum candidate count")]
    pub limit: usize,
}

#[derive(Args, Debug)]
pub struct SkillAcquireArgs {
    #[arg(long, help = "GitHub repository, tree, or blob URL")]
    pub url: String,

    #[arg(long, help = "Git branch override")]
    pub branch: Option<String>,

    #[arg(long, help = "skill directory path inside the repository")]
    pub path: Option<String>,

    #[arg(long, help = "imported skill name")]
    pub name: Option<String>,

    #[arg(long, help = "preview without cloning or importing")]
    pub dry_run: bool,

    #[arg(long, help = "confirm download and import")]
    pub yes: bool,
}

#[derive(Args, Debug)]
pub struct SkillRemoteArgs {
    #[command(subcommand)]
    pub command: SkillRemoteCommands,
}

#[derive(Subcommand, Debug)]
pub enum SkillRemoteCommands {
    #[command(
        about = "List acquired skill remote sources",
        after_long_help = crate::affordance::skill::help("remote list")
    )]
    List,

    #[command(
        about = "Check acquired skill remote sources for updates",
        after_long_help = crate::affordance::skill::help("remote check")
    )]
    Check,
}

#[derive(Args, Debug)]
pub struct SkillMountArgs {
    #[arg(
        required = true,
        value_name = "SKILL_REF",
        help = "Skill asset ID, unique ID prefix (>=6), source:name, or unique name"
    )]
    pub skill_refs: Vec<String>,

    #[arg(
        long,
        value_name = "PROFILE_REF",
        required = true,
        num_args = 1..,
        help = "Target profile ID, app kind, or unique name (repeatable; every pair is mounted)"
    )]
    pub profile: Vec<String>,

    #[arg(long, help = "Preview mount plan without creating symlinks")]
    pub dry_run: bool,
}

#[derive(Args, Debug)]
pub struct SkillUnmountArgs {
    #[arg(
        value_name = "SKILL_REF",
        required_unless_present = "all",
        conflicts_with = "all",
        help = "Skill reference to unmount (mutually exclusive with --all)"
    )]
    pub skill_refs: Vec<String>,

    #[arg(
        long,
        value_name = "PROFILE_REF",
        required = true,
        num_args = 1..,
        help = "Target profile ID, app kind, or unique name (repeatable)"
    )]
    pub profile: Vec<String>,

    #[arg(
        long,
        help = "Clear all enabled managed mount intents on the target profile(s); requires --yes to apply"
    )]
    pub all: bool,

    #[arg(long, help = "Confirm clearing all managed mounts when --all is used")]
    pub yes: bool,

    #[arg(long, help = "Preview unmount plan without removing symlinks")]
    pub dry_run: bool,
}

#[derive(Args, Debug)]
pub struct SkillMountsArgs {
    #[arg(
        long,
        value_name = "PROFILE_REF",
        num_args = 1..,
        help = "Filter by target profile ID, app kind, or unique name (repeatable)"
    )]
    pub profile: Vec<String>,

    #[arg(
        long = "skill",
        value_name = "SKILL_REF",
        num_args = 1..,
        help = "Filter by skill reference (repeatable)"
    )]
    pub skill: Vec<String>,

    #[arg(
        long = "group",
        value_name = "GROUP_REF",
        num_args = 1..,
        help = "Filter by resolved skill group members (repeatable)"
    )]
    pub group: Vec<String>,

    #[arg(
        long = "issues-only",
        help = "Show only conflict and broken physical mount states"
    )]
    pub issues_only: bool,

    #[arg(
        long,
        help = "Refresh physical mount observations and persist the snapshot before listing"
    )]
    pub refresh: bool,
}

#[derive(Args, Debug)]
pub struct SkillImportArgs {
    #[arg(long, help = "Directory path containing SKILL.md")]
    pub from: String,

    #[arg(long, help = "Optional custom name for imported skill")]
    pub name: Option<String>,

    #[arg(long, help = "Preview import without copying files")]
    pub dry_run: bool,
}

#[derive(Args, Debug)]
pub struct SkillBackupArgs {
    #[arg(
        required = true,
        value_name = "SKILL_REF",
        help = "Skill asset ID, unique ID prefix (>=6), source:name, or unique name"
    )]
    pub skill_refs: Vec<String>,
}

#[derive(Args, Debug)]
pub struct SkillDeleteArgs {
    #[arg(help = "Asset identifier or name to delete")]
    pub asset_ref: String,

    #[arg(long, help = "Optional target profile id")]
    pub profile: Option<String>,

    #[arg(long, help = "Preview deletion without removing files")]
    pub dry_run: bool,

    #[arg(long, help = "Confirm destructive deletion without prompt")]
    pub yes: bool,

    #[arg(long, help = "Unmount from profiles before deleting")]
    pub unmount: bool,
}

#[derive(Args, Debug)]
pub struct SkillReconcileArgs {
    #[arg(
        long = "target",
        alias = "profile",
        value_name = "PROFILE_REF",
        help = "Reconcile only the specified target profile ID, app kind, or unique name"
    )]
    pub target: Option<String>,

    #[arg(
        long,
        help = "Preview reconcile plan without modifying manifests or symlinks"
    )]
    pub dry_run: bool,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RehydrateModeArg {
    #[default]
    #[value(name = "branch")]
    Branch,
    #[value(name = "commit_sha")]
    CommitSha,
}

impl RehydrateModeArg {
    pub fn into_domain(self) -> RehydrateMode {
        match self {
            Self::Branch => RehydrateMode::Branch,
            Self::CommitSha => RehydrateMode::CommitSha,
        }
    }
}

#[derive(Args, Debug)]
pub struct SkillRehydrateArgs {
    #[arg(
        long = "source",
        value_name = "SOURCE_REF",
        help = "Rehydrate only the specified source ID or unique name"
    )]
    pub source: Option<String>,

    #[arg(
        long = "mode",
        value_enum,
        default_value_t = RehydrateModeArg::Branch,
        help = "Checkout mode: branch (track branch tip) or commit_sha (checkout recorded commit SHA)"
    )]
    pub mode: RehydrateModeArg,

    #[arg(
        long = "lock-sha",
        help = "Lock git_repo checkouts to their recorded commit SHA (equivalent to --mode commit_sha)"
    )]
    pub lock_sha: bool,

    #[arg(
        long = "no-reconcile",
        help = "Skip running target reconcile after rehydration and rescanning"
    )]
    pub no_reconcile: bool,

    #[arg(
        long,
        help = "Preview rehydration plan without cloning repositories or writing files"
    )]
    pub dry_run: bool,
}
