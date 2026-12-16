use asset_core::domain::SourceOrigin;
use clap::{Args, Subcommand, ValueEnum};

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
pub struct SkillGroupArgs {
    #[command(subcommand)]
    pub command: SkillGroupCommands,
}

#[derive(Subcommand, Debug)]
pub enum SkillGroupCommands {
    #[command(
        about = "List skill groups with member counts and optional profile mount coverage",
        after_long_help = crate::affordance::skill::help("group list")
    )]
    List(SkillGroupListArgs),

    #[command(
        about = "Show a skill group with rules, resolved members, and name conflicts",
        after_long_help = crate::affordance::skill::help("group show")
    )]
    Show(SkillGroupShowArgs),

    #[command(
        about = "Create a skill group with dynamic rules and optional initial members",
        after_long_help = crate::affordance::skill::help("group create")
    )]
    Create(SkillGroupCreateArgs),

    #[command(
        about = "Update a skill group's fields and dynamic rules",
        after_long_help = crate::affordance::skill::help("group update")
    )]
    Update(SkillGroupUpdateArgs),

    #[command(
        about = "Preview or delete a skill group (requires --yes to delete)",
        after_long_help = crate::affordance::skill::help("group delete")
    )]
    Delete(SkillGroupDeleteArgs),

    #[command(
        about = "Overlay-mount one or more skill groups to one or more target profiles",
        after_long_help = crate::affordance::skill::help("group mount")
    )]
    Mount(SkillGroupMountArgs),

    #[command(
        about = "Unmount one or more skill groups from one or more target profiles",
        after_long_help = crate::affordance::skill::help("group unmount")
    )]
    Unmount(SkillGroupUnmountArgs),

    #[command(
        about = "Switch a target profile's exclusive mount scene to the union of skill groups",
        after_long_help = crate::affordance::skill::help("group switch")
    )]
    Switch(SkillGroupSwitchArgs),

    #[command(
        about = "Manage manual members of a skill group",
        after_long_help = crate::affordance::skill::help("group member")
    )]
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
    #[command(
        about = "List resolved members of a skill group",
        after_long_help = crate::affordance::skill::help("group member list")
    )]
    List(SkillGroupShowArgs),

    #[command(
        about = "Add manual members to a skill group (idempotent)",
        after_long_help = crate::affordance::skill::help("group member add")
    )]
    Add(SkillGroupMemberAddArgs),

    #[command(
        about = "Remove manual members from a skill group",
        after_long_help = crate::affordance::skill::help("group member remove")
    )]
    Remove(SkillGroupMemberRemoveArgs),

    #[command(
        about = "Declaratively replace all manual members of a skill group",
        after_long_help = crate::affordance::skill::help("group member set")
    )]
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
    #[arg(
        required = true,
        value_name = "GROUP_REF",
        help = "Skill group ID or unique case-insensitive group name"
    )]
    pub group_refs: Vec<String>,

    #[arg(
        long,
        value_name = "PROFILE_REF",
        required = true,
        num_args = 1..,
        help = "Target profile ID, app kind, or unique name (repeatable)"
    )]
    pub profile: Vec<String>,

    #[arg(long, help = "Preview union mount plan without creating symlinks")]
    pub dry_run: bool,
}

#[derive(Args, Debug)]
pub struct SkillGroupUnmountArgs {
    #[arg(
        required = true,
        value_name = "GROUP_REF",
        help = "Skill group ID or unique case-insensitive group name"
    )]
    pub group_refs: Vec<String>,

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
        help = "Confirm unmounting group members (required for destructive writes)"
    )]
    pub yes: bool,

    #[arg(long, help = "Preview union unmount plan without removing symlinks")]
    pub dry_run: bool,
}

#[derive(Args, Debug)]
pub struct SkillGroupSwitchArgs {
    #[arg(
        required = true,
        value_name = "GROUP_REF",
        help = "Skill group ID or unique case-insensitive group name"
    )]
    pub group_refs: Vec<String>,

    #[arg(
        long,
        value_name = "PROFILE_REF",
        required = true,
        help = "Target profile ID, app kind, or unique name"
    )]
    pub profile: String,

    #[arg(
        long,
        help = "Preview the exclusive mount switch plan (keep/mount/unmount/skipped) without side effects"
    )]
    pub dry_run: bool,

    #[arg(long, help = "Confirm and apply the exclusive mount switch")]
    pub yes: bool,
}
