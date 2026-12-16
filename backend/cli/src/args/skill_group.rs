//! `aiwc skill group` 命令树参数定义（#468）。

use clap::{Args, Subcommand};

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
