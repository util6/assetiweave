use clap::{Args, Subcommand};

use super::time_filter::TimeFilterArgs;
use asset_service::conversations::ConversationNoisePolicyParams;

// `data candidates` 与 `data cleanup --category` 共享的噪声 / 宽限期参数。
//
// 两个子命令的分类判定必须完全一致，参数名、含义与默认值也保持一致。
// 注意：这里刻意用普通注释而不是 `///`，否则 clap 会把该文档当作被 flatten
// 子命令的 about，覆盖掉各子命令自己的 summary。
#[derive(Args, Debug, Default, Clone)]
pub struct ConversationNoisePolicyArgs {
    #[arg(
        long = "claimed-native-id",
        value_name = "ID",
        help = "native session id already claimed by a T3 thread (repeatable); enables missing_migrated detection"
    )]
    pub claimed_native_id: Vec<String>,

    #[arg(
        long,
        value_name = "DAYS",
        help = "grace period for missing sessions before they count as stale (default: 14)"
    )]
    pub stale_grace_days: Option<u32>,

    #[arg(
        long,
        value_name = "TURNS",
        help = "maximum turn count for low-value noise detection (default: 1)"
    )]
    pub low_value_max_turns: Option<i64>,

    #[arg(
        long,
        value_name = "CHARS",
        help = "first-prompt character threshold; shorter prompts are low-value (default: 8)"
    )]
    pub low_value_max_chars: Option<usize>,

    #[arg(
        long = "low-value-max-bytes",
        value_name = "BYTES",
        help = "estimated byte-size ceiling for low-value noise; candidates at or above it are never flagged (default: 4096)"
    )]
    pub low_value_max_bytes: Option<i64>,

    #[arg(
        long = "low-value-keyword",
        value_name = "KEYWORD",
        help = "override the built-in probe keyword list (repeatable); omit to use the conservative defaults"
    )]
    pub low_value_keyword: Vec<String>,
}

impl ConversationNoisePolicyArgs {
    /// 转成应用层参数；JSON 契约仍是扁平字段（应用层用 `#[serde(flatten)]`）。
    pub fn to_params(&self) -> ConversationNoisePolicyParams {
        ConversationNoisePolicyParams {
            claimed_native_ids: self.claimed_native_id.clone(),
            stale_grace_days: self.stale_grace_days,
            low_value_max_turns: self.low_value_max_turns,
            low_value_max_chars: self.low_value_max_chars,
            low_value_max_bytes: self.low_value_max_bytes,
            low_value_keywords: self.low_value_keyword.clone(),
        }
    }
}

#[derive(Args, Debug)]
#[command(
    about = "Manage normalized conversation records",
    after_long_help = crate::affordance::conversation::help("conversation")
)]
pub struct ConversationArgs {
    #[command(subcommand)]
    pub command: ConversationCommands,
}

#[derive(Subcommand, Debug)]
pub enum ConversationCommands {
    #[command(
        alias = "s",
        about = "Search normalized conversation cards for memory retrieval",
        after_long_help = crate::affordance::conversation::help("search")
    )]
    Search(ConversationSearchArgs),

    #[command(
        alias = "ls",
        about = "List normalized conversation sessions (syncs local sessions incrementally first; --no-sync to skip)",
        after_long_help = crate::affordance::conversation::help("list")
    )]
    List(ConversationListArgs),

    #[command(
        about = "Inspect conversation structure with compact columnar outline (accepts session, turn, or card ID)",
        after_long_help = crate::affordance::conversation::help("outline")
    )]
    Outline(ConversationOutlineArgs),

    #[command(
        about = "Inspect and read individual conversation cards",
        after_long_help = crate::affordance::conversation::help("card")
    )]
    Card(ConversationCardArgs),

    #[command(
        about = "Incrementally synchronize conversations from local adapters",
        after_long_help = crate::affordance::conversation::help("sync")
    )]
    Sync(ConversationSyncArgs),

    #[command(
        alias = "ad",
        about = "Manage conversation adapters",
        after_long_help = crate::affordance::conversation::help("adapter")
    )]
    Adapter(ConversationAdapterArgs),

    #[command(
        about = "Audit and repair normalized conversation data",
        after_long_help = crate::affordance::conversation::help("data")
    )]
    Data(ConversationDataArgs),
}

#[derive(Args, Debug)]
pub struct ConversationSearchArgs {
    #[arg(long, help = "Search keyword or natural language query")]
    pub query: Option<String>,

    #[arg(
        long,
        help = "Filter by raw card kinds (e.g. codex.file-change, antigravity.mcp)"
    )]
    pub kinds: Vec<String>,

    #[arg(
        long = "semantic-roles",
        help = "Filter by process card semantic roles (e.g. file-change, command, reasoning)"
    )]
    pub semantic_roles: Vec<String>,

    #[arg(
        long = "include-answers",
        help = "Include or exclude turn Answer skeleton hits (true or false)"
    )]
    pub include_answers: Option<bool>,

    #[arg(long, default_value_t = 20, help = "Maximum search results count")]
    pub limit: usize,

    #[arg(long, default_value_t = 0, help = "Result offset for pagination")]
    pub offset: usize,

    #[command(flatten)]
    pub time: TimeFilterArgs,

    #[arg(long, help = "Format results in timeline order")]
    pub timeline: bool,
}

#[derive(Args, Debug)]
pub struct ConversationListArgs {
    #[command(flatten)]
    pub time: TimeFilterArgs,

    #[arg(long, help = "Filter by project path or name")]
    pub project: Option<String>,

    #[arg(long, help = "Search query filter")]
    pub query: Option<String>,

    #[arg(long, default_value_t = 15, help = "Maximum sessions count")]
    pub limit: usize,

    #[arg(long, help = "Skip the implicit incremental sync before listing")]
    pub no_sync: bool,

    #[arg(
        long,
        hide = true,
        default_value_t = 0,
        help = "Result offset for pagination"
    )]
    pub offset: usize,

    #[arg(long, hide = true, help = "Filter by current project directory")]
    pub current_project: bool,

    #[arg(long, hide = true, help = "Filter by adapter id")]
    pub adapter: Option<String>,

    #[arg(
        long,
        hide = true,
        value_name = "SESSION_ID",
        help = "List the Subagent Sessions dispatched under this parent session (accepts 6–64 hex short ID)"
    )]
    pub parent: Option<String>,

    #[arg(
        long,
        hide = true,
        help = "Filter to sessions with unprocessed turns (watermark < turn_count)"
    )]
    pub unprocessed: bool,
}

#[derive(Args, Debug)]
pub struct ConversationOutlineArgs {
    #[arg(
        num_args = 1..,
        help = "Any identifier (session ID, turn ID, card ID or 6–64 hex prefix; 8-char session/turn default, 12-char card default)"
    )]
    pub ids: Vec<String>,

    #[arg(
        long,
        conflicts_with_all = ["full", "layer"],
        help = "Show prompts only: [index, turn_id, prompt, started_at]"
    )]
    pub prompts: bool,

    #[arg(
        long,
        conflicts_with_all = ["prompts", "layer"],
        help = "Show full outline including answers: [index, turn_id, prompt, activities, cards, answer, started_at]"
    )]
    pub full: bool,

    #[arg(
        long,
        conflicts_with_all = ["prompts", "full"],
        help = "Explore conversation by layer: outline (L1), process (L2), detail (L3)"
    )]
    pub layer: Option<String>,
}

impl ConversationOutlineArgs {
    pub fn detail_level(&self) -> asset_service::conversations::ConversationOutlineDetailLevel {
        if self.prompts {
            asset_service::conversations::ConversationOutlineDetailLevel::Prompts
        } else if self.full {
            asset_service::conversations::ConversationOutlineDetailLevel::Full
        } else {
            asset_service::conversations::ConversationOutlineDetailLevel::Default
        }
    }
}

#[derive(Args, Debug)]
pub struct ConversationCardArgs {
    #[command(subcommand)]
    pub command: ConversationCardCommands,
}

#[derive(Subcommand, Debug)]
pub enum ConversationCardCommands {
    #[command(
        about = "Get exact content for one conversation card",
        after_long_help = crate::affordance::conversation::help("card get")
    )]
    Get(ConversationCardGetArgs),
}

#[derive(Args, Debug)]
pub struct ConversationCardGetArgs {
    #[arg(help = "Card ID or 6–64 hex prefix (12-char card default)")]
    pub card_id: String,

    #[arg(
        long,
        help = "Output raw content directly to stdout without formatting"
    )]
    pub raw: bool,
}

#[derive(Args, Debug)]
pub struct ConversationSyncArgs {
    #[arg(long, help = "Optional adapter identifier to sync specifically")]
    pub adapter: Option<String>,

    #[arg(long, help = "Optional source directory to sync")]
    pub source: Option<String>,

    #[arg(
        long,
        alias = "force",
        conflicts_with = "incremental",
        help = "Force full re-synchronization of all discoverable sessions (alias: --force)"
    )]
    pub full: bool,

    #[arg(
        long,
        conflicts_with = "full",
        help = "Explicitly run incremental synchronization (default behavior)"
    )]
    pub incremental: bool,

    #[arg(long, help = "Dry-run preview without modifying database")]
    pub dry_run: bool,

    #[arg(
        long,
        value_parser = ["session", "web"],
        help = "Filter synchronization by record kind: 'session' or 'web'"
    )]
    pub kind: Option<String>,
}

#[derive(Args, Debug)]
pub struct ConversationAdapterArgs {
    #[command(subcommand)]
    pub command: ConversationAdapterCommands,
}

#[derive(Subcommand, Debug)]
pub enum ConversationAdapterCommands {
    #[command(
        alias = "ls",
        about = "List installed conversation adapters and their health"
    )]
    List,

    #[command(about = "Inspect one conversation adapter")]
    Inspect(ConversationAdapterInspectArgs),

    #[command(
        alias = "up",
        about = "Validate and promote editable adapter scripts to the runtime package store"
    )]
    Upgrade(ConversationAdapterUpgradeArgs),

    #[command(about = "Unregister a conversation adapter")]
    Unregister(ConversationAdapterUnregisterArgs),

    #[command(
        about = "Scaffold a zero-build pure-JS embedded adapter plugin (driver or wrapper)"
    )]
    Scaffold(ConversationAdapterScaffoldArgs),

    #[command(
        about = "Offline self-test a pure-JS adapter plugin on the embedded Rust JS engine"
    )]
    Test(ConversationAdapterTestArgs),

    #[command(
        about = "Enable a conversation adapter in SQLite plugin_enablements",
        after_long_help = crate::affordance::conversation::help("adapter enable")
    )]
    Enable(ConversationAdapterToggleArgs),

    #[command(
        about = "Disable a conversation adapter in SQLite plugin_enablements",
        after_long_help = crate::affordance::conversation::help("adapter disable")
    )]
    Disable(ConversationAdapterToggleArgs),
}

#[derive(Args, Debug)]
pub struct ConversationAdapterScaffoldArgs {
    #[arg(
        long,
        default_value = "driver",
        value_parser = ["driver", "wrapper"],
        help = "Plugin role to generate: 'driver' or 'wrapper'"
    )]
    pub kind: String,

    #[arg(long, help = "Adapter plugin ID (lowercase ASCII, digits, '-', '_', '.')")]
    pub id: String,

    #[arg(long, help = "Human-readable plugin display name")]
    pub name: String,

    #[arg(
        long,
        alias = "directory",
        value_name = "DIR",
        help = "Target directory for the generated plugin files"
    )]
    pub dir: String,

    #[arg(
        long,
        value_name = "DRIVER_ID",
        value_delimiter = ',',
        help = "Target native driver IDs wrapped by this ADE wrapper (required for --kind wrapper)"
    )]
    pub wraps: Vec<String>,

    #[arg(long, help = "Preview generated paths without writing files")]
    pub dry_run: bool,
}

#[derive(Args, Debug)]
pub struct ConversationAdapterTestArgs {
    #[arg(
        value_name = "PLUGIN_DIR",
        help = "Path to the adapter plugin directory or conversation-adapter.json"
    )]
    pub plugin_dir: String,

    #[arg(
        long,
        value_name = "PATH",
        help = "Optional local fixture file or directory passed as source.location"
    )]
    pub source: Option<String>,

    #[arg(
        long,
        value_name = "ID",
        help = "Optional specific session ID to test in readSession()"
    )]
    pub session_id: Option<String>,

    #[arg(
        long,
        help = "Emit machine-readable structured diagnostic JSON on stdout"
    )]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct ConversationAdapterToggleArgs {
    #[arg(help = "Adapter ID")]
    pub adapter_id: String,
}

#[derive(Args, Debug)]
pub struct ConversationAdapterUnregisterArgs {
    #[arg(help = "Adapter ID")]
    pub adapter_id: String,

    #[arg(long, help = "Preview without unregistering")]
    pub dry_run: bool,

    #[arg(long, help = "Confirm unregistering this adapter")]
    pub yes: bool,
}

#[derive(Args, Debug)]
pub struct ConversationAdapterInspectArgs {
    #[arg(help = "Adapter ID")]
    pub adapter_id: String,
}

#[derive(Args, Debug)]
pub struct ConversationAdapterUpgradeArgs {
    #[arg(help = "optional adapter id, package directory, or adapter manifest path")]
    pub package_dir: Option<String>,

    #[arg(
        long,
        value_name = "DIR",
        help = "Plugin source directory to promote from (repository root, builtin-assets, or the adapters directory itself). Takes precedence over probing the current working directory and implies --developer"
    )]
    pub source_dir: Option<String>,

    #[arg(
        short = 'd',
        long,
        help = "Sync repository builtin-assets/adapters packages (all or the specified target) and common scripts into the managed user directory, then validate and promote them"
    )]
    pub developer: bool,

    #[arg(long, help = "validate and preview without promoting runtime packages")]
    pub dry_run: bool,

    #[arg(
        long,
        help = "Confirm installing a brand-new adapter in user mode (first import); developer mode and --dry-run never need it"
    )]
    pub yes: bool,
}

#[derive(Args, Debug)]
pub struct ConversationDataArgs {
    #[command(subcommand)]
    pub command: ConversationDataCommands,
}

#[derive(Subcommand, Debug)]
pub enum ConversationDataCommands {
    #[command(about = "Audit conversation data and derived indexes")]
    Audit(ConversationDataAuditArgs),

    #[command(about = "Preview or apply safe conversation data repairs")]
    Repair(ConversationDataRepairArgs),

    #[command(about = "Preview or restore a conversation maintenance backup")]
    Rollback(ConversationDataRollbackArgs),

    #[command(about = "Inspect or reclaim SQLite main-database space (freelist / auto_vacuum)")]
    Compact(ConversationDataCompactArgs),

    #[command(
        about = "List read-only conversation cleanup candidates with memory protection flags",
        after_long_help = crate::affordance::conversation::help("data candidates")
    )]
    Candidates(ConversationDataCandidatesArgs),

    #[command(
        about = "Controlled cascade cleanup of conversation sessions (dry-run unless --yes)",
        after_long_help = crate::affordance::conversation::help("data cleanup")
    )]
    Cleanup(ConversationDataCleanupArgs),

    #[command(
        about = "Merge a peer AssetIWeave local SQLite database without conflicts (dry-run unless --yes)",
        after_long_help = crate::affordance::conversation::help("data merge")
    )]
    Merge(ConversationDataMergeArgs),
}

#[derive(Args, Debug)]
pub struct ConversationDataMergeArgs {
    #[arg(
        value_name = "PEER_DB_PATH",
        help = "Path to the peer AssetIWeave SQLite database to merge from (read-only)"
    )]
    pub peer_db: String,

    #[arg(
        long,
        help = "explicit dry-run synonym; without --yes nothing is ever written"
    )]
    pub dry_run: bool,

    #[arg(
        long,
        help = "confirm applying the conflict-free merge into the local database"
    )]
    pub yes: bool,
}

#[derive(Args, Debug)]
pub struct ConversationDataCleanupArgs {
    #[arg(
        long = "session",
        value_name = "ID",
        help = "session to delete (repeatable): full id or 8-char short id; mutually exclusive with --category"
    )]
    pub session: Vec<String>,

    #[arg(
        long = "category",
        value_name = "CATEGORY",
        help = "delete all sessions of a candidate category (repeatable): missing_migrated, missing_stale, low_value_noise; mutually exclusive with --session"
    )]
    pub category: Vec<String>,

    #[arg(long, help = "source id filter for the category path")]
    pub source: Option<String>,

    #[command(flatten)]
    pub noise: ConversationNoisePolicyArgs,

    #[arg(
        long,
        help = "explicit dry-run synonym; without --yes nothing is ever written"
    )]
    pub dry_run: bool,

    #[arg(
        long,
        help = "confirm the destructive cleanup (writes tombstones, deletes rows, bumps the search revision)"
    )]
    pub yes: bool,

    #[arg(
        long,
        help = "also delete sessions referenced by a project memory anchor (default: protected and skipped)"
    )]
    pub force_referenced: bool,
}

#[derive(Args, Debug)]
pub struct ConversationDataCandidatesArgs {
    #[arg(long, help = "source id filter")]
    pub source: Option<String>,

    #[arg(
        long = "category",
        value_name = "CATEGORY",
        help = "candidate category filter (repeatable): missing_migrated, missing_stale, low_value_noise"
    )]
    pub category: Vec<String>,

    #[command(flatten)]
    pub noise: ConversationNoisePolicyArgs,

    #[arg(long, default_value_t = 100, help = "maximum candidates to return")]
    pub limit: usize,

    #[arg(long, default_value_t = 0, help = "candidate offset for pagination")]
    pub offset: usize,
}

#[derive(Args, Debug)]
pub struct ConversationDataCompactArgs {
    #[arg(
        long,
        help = "only report page/freelist health, never rewrite the database"
    )]
    pub health_only: bool,
    #[arg(long, help = "confirm running the space reclaim")]
    pub yes: bool,
}

#[derive(Args, Debug)]
pub struct ConversationDataAuditArgs {
    #[arg(long, help = "source id filter")]
    pub source: Option<String>,

    #[arg(long, help = "record kind: session or web")]
    pub record_kind: Option<String>,
}

#[derive(Args, Debug)]
pub struct ConversationDataRepairArgs {
    #[arg(long, help = "source id filter")]
    pub source: Option<String>,

    #[arg(long, help = "record kind: session or web")]
    pub record_kind: Option<String>,

    #[arg(long, help = "preview repairs without writing")]
    pub dry_run: bool,

    #[arg(long, help = "resync selected sources before applying repairs")]
    pub resync: bool,

    #[arg(long, help = "confirm applying repairs")]
    pub yes: bool,
}

#[derive(Args, Debug)]
pub struct ConversationDataRollbackArgs {
    #[arg(long, help = "backup path to restore from")]
    pub backup_path: String,

    #[arg(long, help = "preview rollback without modifying database")]
    pub dry_run: bool,

    #[arg(long, help = "confirm rollback")]
    pub yes: bool,
}

#[cfg(test)]
#[path = "conversation_tests.rs"]
mod tests;
