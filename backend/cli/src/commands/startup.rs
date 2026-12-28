//! Exhaustive CLI startup access routing (#487 / absorbs #219).
//!
//! Every CLI command leaf maps statically via exhaustive `match` (no wildcard
//! fallbacks on command enums) to a [`StartupIntent`]. Pure read-only queries
//! open SQLite strictly read-only and skip bootstrapping `control_plane.sqlite`.
//! Commands carrying `--dry-run` stay conservatively [`DbAccess::Writable`].

use crate::args::account::AccountCommand;
use crate::args::ai::{
    AiAutomationCommand, AiCapabilityCommand, AiCommand, AiGateCommand, AiRunsCommand,
};
use crate::args::api::ApiCommand;
use crate::args::asset::AssetCommands;
use crate::args::config::{ConfigCommand, ConfigPluginsCommand};
use crate::args::conversation::{
    ConversationAdapterCommands, ConversationCardCommands, ConversationCommands,
    ConversationDataCommands,
};
use crate::args::memory::{
    MemoryCommand, MemoryProjectCommand, MemoryRecentCommand, MemoryStateCommand,
    MemoryWatermarkCommand,
};
use crate::args::profile::ProfileCommands;
use crate::args::provider::{ProviderCommands, ProviderMarketCommands};
use crate::args::settings::SettingsCommand;
use crate::args::skill::{
    SkillBuiltinCommands, SkillCommands, SkillGroupCommands, SkillGroupMemberCommands,
    SkillRemoteCommands,
};
use crate::args::source::SourceCommands;
use crate::args::Commands;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbAccess {
    /// Static command: touches neither the main database nor the control plane.
    None,
    /// Pure query: opens the already-initialized main DB strictly read-only.
    ReadOnly,
    /// May migrate, sync, persist, or run `--dry-run` preview on a writable DB.
    Writable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlPlaneMode {
    /// Never opens or creates `control_plane.sqlite`.
    Skip,
    /// Opens `control_plane.sqlite` during bootstrap before dispatch.
    Eager,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartupIntent {
    pub db: DbAccess,
    pub control_plane: ControlPlaneMode,
}

impl StartupIntent {
    pub const STATIC: Self = Self {
        db: DbAccess::None,
        control_plane: ControlPlaneMode::Skip,
    };

    pub const READ_ONLY: Self = Self {
        db: DbAccess::ReadOnly,
        control_plane: ControlPlaneMode::Skip,
    };

    pub const WRITABLE: Self = Self {
        db: DbAccess::Writable,
        control_plane: ControlPlaneMode::Skip,
    };

    pub const WRITABLE_WITH_CONTROL_PLANE: Self = Self {
        db: DbAccess::Writable,
        control_plane: ControlPlaneMode::Eager,
    };
}

pub fn classify_command(command: Option<&Commands>) -> StartupIntent {
    let Some(command) = command else {
        return StartupIntent::READ_ONLY;
    };
    match command {
        Commands::Version(args) => {
            if args.check_updates {
                StartupIntent::WRITABLE
            } else {
                StartupIntent::STATIC
            }
        }
        Commands::Overview => StartupIntent::READ_ONLY,
        Commands::Skill(args) => classify_skill(&args.command),
        Commands::Asset(args) => classify_asset(&args.command),
        Commands::Source(args) => classify_source(&args.command),
        Commands::Profile(args) => classify_profile(&args.command),
        Commands::Conversation(args) => classify_conversation(&args.command),
        Commands::Memory(args) => classify_memory(&args.command),
        Commands::Account(args) => classify_account(&args.command),
        Commands::Ai(args) => classify_ai(&args.command),
        Commands::Provider(args) => classify_provider(&args.command),
        Commands::Settings(args) => classify_settings(&args.command),
        Commands::Doctor(_) => StartupIntent::WRITABLE,
        Commands::Config(args) => classify_config(&args.command),
        Commands::Update(_) => StartupIntent::WRITABLE,
        Commands::Completion(_) => StartupIntent::STATIC,
        Commands::Schema(_) => StartupIntent::STATIC,
        Commands::Api(args) => classify_api(&args.command),
    }
}

fn classify_skill(cmd: &SkillCommands) -> StartupIntent {
    match cmd {
        SkillCommands::Builtin(b) => match &b.command {
            SkillBuiltinCommands::List | SkillBuiltinCommands::Read(_) => StartupIntent::STATIC,
        },
        SkillCommands::Read(_) => StartupIntent::STATIC,
        SkillCommands::List(_) | SkillCommands::Doctor => StartupIntent::READ_ONLY,
        SkillCommands::Mounts(m) => {
            if m.refresh {
                StartupIntent::WRITABLE
            } else {
                StartupIntent::READ_ONLY
            }
        }
        SkillCommands::Remote(r) => match &r.command {
            SkillRemoteCommands::List => StartupIntent::READ_ONLY,
            SkillRemoteCommands::Check => StartupIntent::WRITABLE,
        },
        SkillCommands::Group(g) => classify_skill_group(&g.command),
        SkillCommands::Search(_)
        | SkillCommands::Mount(_)
        | SkillCommands::Unmount(_)
        | SkillCommands::Import(_)
        | SkillCommands::Backup(_)
        | SkillCommands::Delete(_)
        | SkillCommands::Acquire(_)
        | SkillCommands::Reconcile(_)
        | SkillCommands::Rehydrate(_) => StartupIntent::WRITABLE,
    }
}

fn classify_skill_group(cmd: &SkillGroupCommands) -> StartupIntent {
    match cmd {
        SkillGroupCommands::List(_) | SkillGroupCommands::Show(_) => StartupIntent::READ_ONLY,
        SkillGroupCommands::Member(m) => match &m.command {
            SkillGroupMemberCommands::List(_) => StartupIntent::READ_ONLY,
            SkillGroupMemberCommands::Add(_)
            | SkillGroupMemberCommands::Remove(_)
            | SkillGroupMemberCommands::Set(_) => StartupIntent::WRITABLE,
        },
        SkillGroupCommands::Create(_)
        | SkillGroupCommands::Update(_)
        | SkillGroupCommands::Delete(_)
        | SkillGroupCommands::Mount(_)
        | SkillGroupCommands::Unmount(_)
        | SkillGroupCommands::Switch(_) => StartupIntent::WRITABLE,
    }
}

fn classify_asset(cmd: &AssetCommands) -> StartupIntent {
    match cmd {
        AssetCommands::List(_) => StartupIntent::READ_ONLY,
    }
}

fn classify_source(cmd: &SourceCommands) -> StartupIntent {
    match cmd {
        SourceCommands::List => StartupIntent::READ_ONLY,
        SourceCommands::Add(_) | SourceCommands::Remove(_) | SourceCommands::Scan(_) => {
            StartupIntent::WRITABLE
        }
    }
}

fn classify_profile(cmd: &ProfileCommands) -> StartupIntent {
    match cmd {
        ProfileCommands::List => StartupIntent::READ_ONLY,
    }
}

fn classify_conversation(cmd: &ConversationCommands) -> StartupIntent {
    match cmd {
        ConversationCommands::Search(_) | ConversationCommands::Outline(_) => {
            StartupIntent::READ_ONLY
        }
        ConversationCommands::List(args) => {
            if args.no_sync {
                StartupIntent::READ_ONLY
            } else {
                StartupIntent::WRITABLE
            }
        }
        ConversationCommands::Card(c) => match &c.command {
            ConversationCardCommands::Get(_) => StartupIntent::READ_ONLY,
        },
        ConversationCommands::Adapter(a) => match &a.command {
            ConversationAdapterCommands::List | ConversationAdapterCommands::Inspect(_) => {
                StartupIntent::READ_ONLY
            }
            ConversationAdapterCommands::Scaffold(_) | ConversationAdapterCommands::Test(_) => {
                StartupIntent::STATIC
            }
            ConversationAdapterCommands::Upgrade(_)
            | ConversationAdapterCommands::Unregister(_)
            | ConversationAdapterCommands::Enable(_)
            | ConversationAdapterCommands::Disable(_) => StartupIntent::WRITABLE,
        },
        ConversationCommands::Data(d) => match &d.command {
            ConversationDataCommands::Candidates(_) => StartupIntent::READ_ONLY,
            ConversationDataCommands::Audit(_)
            | ConversationDataCommands::Repair(_)
            | ConversationDataCommands::Rollback(_)
            | ConversationDataCommands::Compact(_)
            | ConversationDataCommands::Cleanup(_)
            | ConversationDataCommands::Merge(_) => StartupIntent::WRITABLE,
        },
        ConversationCommands::Sync(_) => StartupIntent::WRITABLE,
    }
}

fn classify_ai(cmd: &AiCommand) -> StartupIntent {
    match cmd {
        AiCommand::Run(_) => StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        AiCommand::Capability(cap) => match &cap.command {
            AiCapabilityCommand::List | AiCapabilityCommand::Schema { .. } => StartupIntent::STATIC,
            AiCapabilityCommand::Run { .. } => StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        },
        AiCommand::Runs(runs) => match &runs.command {
            AiRunsCommand::List { .. } | AiRunsCommand::Show { .. } => StartupIntent::READ_ONLY,
            AiRunsCommand::Cancel { .. } => StartupIntent::WRITABLE,
        },
        AiCommand::Gate(gate) => match &gate.command {
            AiGateCommand::List { .. } => StartupIntent::READ_ONLY,
            AiGateCommand::Approve { .. } | AiGateCommand::Reject { .. } => StartupIntent::WRITABLE,
        },
        AiCommand::Automation(auto) => match &auto.command {
            AiAutomationCommand::List { .. } => StartupIntent::READ_ONLY,
            AiAutomationCommand::Enable { .. } | AiAutomationCommand::Disable { .. } => {
                StartupIntent::WRITABLE
            }
            AiAutomationCommand::Trigger { .. } => StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        },
    }
}

fn classify_memory(cmd: &MemoryCommand) -> StartupIntent {
    match cmd {
        MemoryCommand::Recent(r) => match &r.command {
            MemoryRecentCommand::Get(_) => StartupIntent::READ_ONLY,
        },
        MemoryCommand::Project(p) => match &p.command {
            MemoryProjectCommand::Get(_) => StartupIntent::READ_ONLY,
        },
        MemoryCommand::State(s) => match &s.command {
            MemoryStateCommand::Get(_) => StartupIntent::READ_ONLY,
        },
        MemoryCommand::Watermark(w) => match &w.command {
            MemoryWatermarkCommand::Check(_) => StartupIntent::READ_ONLY,
            MemoryWatermarkCommand::Advance(_) | MemoryWatermarkCommand::Reset(_) => {
                StartupIntent::WRITABLE
            }
        },
        MemoryCommand::Generate(_) => StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        MemoryCommand::Commit(_) | MemoryCommand::Status(_) => StartupIntent::WRITABLE,
    }
}

fn classify_account(cmd: &AccountCommand) -> StartupIntent {
    match cmd {
        AccountCommand::List(args) => {
            if args.scope.is_agent() {
                // `ProviderService::open` opens `control_plane.sqlite` RW and runs
                // `ensure_builtin_provider_instances()`, so keep this conservatively writable.
                StartupIntent::WRITABLE_WITH_CONTROL_PLANE
            } else {
                StartupIntent::READ_ONLY
            }
        }
        AccountCommand::Show(_) => StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        AccountCommand::Verify(_)
        | AccountCommand::Probe(_)
        | AccountCommand::Quota(_)
        | AccountCommand::Import(_) => StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
    }
}

fn classify_provider(cmd: &ProviderCommands) -> StartupIntent {
    match cmd {
        ProviderCommands::Market(m) => match &m.command {
            ProviderMarketCommands::List(_)
            | ProviderMarketCommands::Inspect(_)
            | ProviderMarketCommands::Refresh(_) => StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        },
        ProviderCommands::List(_)
        | ProviderCommands::Inspect(_)
        | ProviderCommands::Install(_)
        | ProviderCommands::Upgrade(_)
        | ProviderCommands::Uninstall(_)
        | ProviderCommands::Enable(_)
        | ProviderCommands::Disable(_)
        | ProviderCommands::Check(_)
        | ProviderCommands::Models(_) => StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
    }
}

fn classify_settings(cmd: &SettingsCommand) -> StartupIntent {
    match cmd {
        SettingsCommand::Show => StartupIntent::READ_ONLY,
        SettingsCommand::Save(_) => StartupIntent::WRITABLE,
    }
}

fn classify_config(cmd: &ConfigCommand) -> StartupIntent {
    match cmd {
        ConfigCommand::Plugins(p) => match &p.command {
            ConfigPluginsCommand::Show => StartupIntent::READ_ONLY,
        },
    }
}

fn classify_api(cmd: &ApiCommand) -> StartupIntent {
    match cmd {
        ApiCommand::Call(_) => StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
    }
}

#[cfg(test)]
#[path = "startup_tests.rs"]
mod tests;
