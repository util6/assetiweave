use asset_core::domain::SourceOrigin;
use clap::{Args, Subcommand, ValueEnum};

#[derive(Args, Debug)]
pub struct SkillArgs {
    #[command(subcommand)]
    pub command: SkillCommands,
}

#[derive(Subcommand, Debug)]
pub enum SkillCommands {
    #[command(about = "List installed skills with source, group, origin and keyword filters")]
    List(SkillListArgs),

    #[command(alias = "b", about = "Inspect built-in skills")]
    Builtin(SkillBuiltinArgs),

    #[command(about = "Read raw markdown content of a built-in skill")]
    Read(SkillReadArgs),

    #[command(about = "Mount a skill to a target profile")]
    Mount(SkillMountArgs),

    #[command(about = "Unmount a skill from a target profile")]
    Unmount(SkillUnmountArgs),

    #[command(about = "Import a local skill directory into the backup library")]
    Import(SkillImportArgs),

    #[command(about = "Back up an indexed skill into the library")]
    Backup(SkillBackupArgs),

    #[command(about = "Delete a skill from the library")]
    Delete(SkillDeleteArgs),

    #[command(about = "Manage skill groups")]
    Group(SkillGroupArgs),

    #[command(about = "Search internet providers for skills")]
    Search(SkillSearchArgs),

    #[command(about = "Download and import a skill candidate")]
    Acquire(SkillAcquireArgs),

    #[command(about = "Inspect acquired skill remote sources")]
    Remote(SkillRemoteArgs),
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
    #[command(about = "List built-in skills with descriptions")]
    List,

    #[command(about = "Read raw markdown content of a built-in skill")]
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
    #[command(about = "List acquired skill remote sources")]
    List,

    #[command(about = "Check acquired skill remote sources for updates")]
    Check,
}

#[derive(Args, Debug)]
pub struct SkillMountArgs {
    #[arg(help = "Skill asset identifier or name")]
    pub asset_ref: String,

    #[arg(long, help = "Target application profile id")]
    pub profile: String,

    #[arg(long, help = "Preview mount plan without creating symlinks")]
    pub dry_run: bool,
}

#[derive(Args, Debug)]
pub struct SkillUnmountArgs {
    #[arg(help = "Skill asset identifier or name")]
    pub asset_ref: String,

    #[arg(long, help = "Target application profile id")]
    pub profile: String,

    #[arg(long, help = "Preview unmount plan without removing symlinks")]
    pub dry_run: bool,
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
    #[arg(help = "Asset identifier to back up")]
    pub asset_id: String,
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
pub struct SkillGroupArgs {
    #[command(subcommand)]
    pub command: SkillGroupCommands,
}

#[derive(Subcommand, Debug)]
pub enum SkillGroupCommands {
    #[command(about = "List skill groups with member counts and optional profile mount coverage")]
    List(SkillGroupListArgs),

    #[command(about = "Show a skill group with rules, resolved members, and name conflicts")]
    Show(SkillGroupShowArgs),

    #[command(about = "Create a skill group with dynamic rules and optional initial members")]
    Create(SkillGroupCreateArgs),

    #[command(about = "Update a skill group's fields and dynamic rules")]
    Update(SkillGroupUpdateArgs),

    #[command(about = "Preview or delete a skill group (requires --yes to delete)")]
    Delete(SkillGroupDeleteArgs),

    #[command(about = "Mount all skills in a group to a target profile")]
    Mount(SkillGroupMountArgs),

    #[command(about = "Unmount all skills in a group from a target profile")]
    Unmount(SkillGroupUnmountArgs),

    #[command(about = "Manage manual members of a skill group")]
    Member(SkillGroupMemberArgs),
}

#[derive(Args, Debug)]
pub struct SkillGroupListArgs {
    #[arg(
        long,
        value_name = "PROFILE_REF",
        help = "Target profile ID or unique app/name for mount coverage"
    )]
    pub profile: Option<String>,
}

#[derive(Args, Debug)]
pub struct SkillGroupShowArgs {
    #[arg(value_name = "GROUP_REF", help = "Skill group ID or unique group name")]
    pub group_ref: String,
}

/// 资产分组动态规则的共享选项（`--source` / `--glob` / `--name-contains`）。
#[derive(Args, Debug, Clone, Default)]
pub struct SkillGroupRuleArgs {
    #[arg(
        long = "source",
        value_name = "SOURCE_REF",
        num_args = 1..,
        help = "Rule source ID or unique case-insensitive source name (repeatable)"
    )]
    pub sources: Vec<String>,

    #[arg(
        long = "glob",
        value_name = "GLOB",
        num_args = 1..,
        help = "Rule relative-path glob matched against skill paths (repeatable)"
    )]
    pub globs: Vec<String>,

    #[arg(
        long = "name-contains",
        value_name = "TEXT",
        help = "Rule case-insensitive keyword matched against skill names"
    )]
    pub name_contains: Option<String>,
}

impl SkillGroupRuleArgs {
    pub fn is_provided(&self) -> bool {
        !self.sources.is_empty() || !self.globs.is_empty() || self.name_contains.is_some()
    }
}

#[derive(Args, Debug)]
pub struct SkillGroupCreateArgs {
    #[arg(long, value_name = "NAME", help = "Skill group display name")]
    pub name: String,

    #[arg(long, value_name = "TEXT", help = "Skill group description")]
    pub description: Option<String>,

    #[arg(
        long,
        value_name = "COLOR",
        help = "Skill group color (default #10b981)"
    )]
    pub color: Option<String>,

    #[arg(
        long,
        conflicts_with = "disabled",
        help = "Create the group enabled (default)"
    )]
    pub enabled: bool,

    #[arg(long, conflicts_with = "enabled", help = "Create the group disabled")]
    pub disabled: bool,

    #[command(flatten)]
    pub rules: SkillGroupRuleArgs,

    #[arg(
        long = "member",
        value_name = "SKILL_REF",
        num_args = 1..,
        help = "Initial manual member skill reference (repeatable)"
    )]
    pub members: Vec<String>,

    #[arg(
        long = "members-stdin",
        help = "Read additional skill references from stdin (JSON string array or one per line)"
    )]
    pub members_stdin: bool,
}

#[derive(Args, Debug)]
pub struct SkillGroupUpdateArgs {
    #[arg(value_name = "GROUP_REF", help = "Skill group ID or unique group name")]
    pub group_ref: String,

    #[arg(long, value_name = "NAME", help = "New skill group display name")]
    pub name: Option<String>,

    #[arg(long, value_name = "TEXT", help = "New skill group description")]
    pub description: Option<String>,

    #[arg(long, value_name = "COLOR", help = "New skill group color")]
    pub color: Option<String>,

    #[arg(long, conflicts_with = "disabled", help = "Enable the group")]
    pub enabled: bool,

    #[arg(long, conflicts_with = "enabled", help = "Disable the group")]
    pub disabled: bool,

    #[command(flatten)]
    pub rules: SkillGroupRuleArgs,

    #[arg(
        long = "clear-rules",
        help = "Replace dynamic rules with an empty rule set"
    )]
    pub clear_rules: bool,
}

#[derive(Args, Debug)]
pub struct SkillGroupDeleteArgs {
    #[arg(value_name = "GROUP_REF", help = "Skill group ID or unique group name")]
    pub group_ref: String,

    #[arg(long, help = "Preview deletion without modifying the database")]
    pub dry_run: bool,

    #[arg(long, help = "Confirm and permanently delete the skill group")]
    pub yes: bool,
}

#[derive(Args, Debug)]
pub struct SkillGroupMemberArgs {
    #[command(subcommand)]
    pub command: SkillGroupMemberCommands,
}

#[derive(Subcommand, Debug)]
pub enum SkillGroupMemberCommands {
    #[command(about = "List resolved members of a skill group")]
    List(SkillGroupShowArgs),

    #[command(about = "Add manual members to a skill group (idempotent)")]
    Add(SkillGroupMemberAddArgs),

    #[command(about = "Remove manual members from a skill group")]
    Remove(SkillGroupMemberRemoveArgs),

    #[command(about = "Declaratively replace all manual members of a skill group")]
    Set(SkillGroupMemberSetArgs),
}

#[derive(Args, Debug)]
pub struct SkillGroupMemberAddArgs {
    #[arg(value_name = "GROUP_REF", help = "Skill group ID or unique group name")]
    pub group_ref: String,

    #[arg(value_name = "SKILL_REF", num_args = 0.., help = "Skill reference(s) to add")]
    pub skill_refs: Vec<String>,

    #[arg(
        long = "members-stdin",
        help = "Read additional skill references from stdin (JSON string array or one per line)"
    )]
    pub members_stdin: bool,
}

#[derive(Args, Debug)]
pub struct SkillGroupMemberRemoveArgs {
    #[arg(value_name = "GROUP_REF", help = "Skill group ID or unique group name")]
    pub group_ref: String,

    #[arg(value_name = "SKILL_REF", num_args = 0.., help = "Skill reference(s) to remove")]
    pub skill_refs: Vec<String>,

    #[arg(
        long = "members-stdin",
        help = "Read additional skill references from stdin (JSON string array or one per line)"
    )]
    pub members_stdin: bool,
}

#[derive(Args, Debug)]
pub struct SkillGroupMemberSetArgs {
    #[arg(value_name = "GROUP_REF", help = "Skill group ID or unique group name")]
    pub group_ref: String,

    #[arg(
        value_name = "SKILL_REF",
        num_args = 0..,
        help = "Target manual member references (replaces existing manual members)"
    )]
    pub skill_refs: Vec<String>,

    #[arg(
        long = "members-stdin",
        help = "Read additional skill references from stdin (JSON string array or one per line)"
    )]
    pub members_stdin: bool,

    #[arg(
        long,
        help = "Allow clearing all manual members when the resolved member set is empty"
    )]
    pub clear: bool,
}

#[derive(Args, Debug)]
pub struct SkillGroupMountArgs {
    #[arg(help = "Skill group identifier")]
    pub group_id: String,

    #[arg(long, help = "Target application profile id")]
    pub profile: String,
}

#[derive(Args, Debug)]
pub struct SkillGroupUnmountArgs {
    #[arg(help = "Skill group identifier")]
    pub group_id: String,

    #[arg(long, help = "Target application profile id")]
    pub profile: String,
}
