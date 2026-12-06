//! `aiwc provider` 独立子命令树（#381）。
//!
//! 与 `aiwc conversation adapter` 完全独立：后者管理对话解析适配器，本树管理
//! ACP 运行时（`control_plane.sqlite`）、独立 ACP 市场与 provider 实例健康。
//! 两者共享的只有双模式输出契约，命令面互不复用。
//!
//! 命名与语义见 `builtin-assets/affordance/provider.md`：默认模式只预览/只读，
//! 任何写库或下载动作都必须显式 `--yes`。

use clap::{Args, Subcommand, ValueEnum};

/// `provider list --kind` 的取值：内置驱动家族 / 长尾 ACP 运行时。
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderKindFilter {
    /// First-class built-in drivers (Claude / Codex / Antigravity / Generic ACP).
    Builtin,
    /// Manually installed long-tail ACP agents (one `Custom(<id>)` runtime each).
    Acp,
}

impl ProviderKindFilter {
    /// Stable machine code used in JSON output and runtime checks.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Builtin => "builtin",
            Self::Acp => "acp",
        }
    }
}

/// ACP 市场的分发形态过滤（`provider market list --distribution`）。
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarketDistributionFilter {
    Binary,
    Npx,
    Uvx,
}

impl MarketDistributionFilter {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Binary => "binary",
            Self::Npx => "npx",
            Self::Uvx => "uvx",
        }
    }
}

/// 受管运行时安装/升级时选择的分发形态；`auto` 表示按主机可用性自动择优。
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RuntimeDistribution {
    /// Prefer a host-matched binary archive, then npx, then uvx.
    #[default]
    Auto,
    Binary,
    Npx,
    Uvx,
}

#[derive(Args, Debug)]
#[command(
    about = "Manage ACP provider runtimes, the ACP marketplace and instance health",
    after_long_help = crate::affordance::provider::help("provider")
)]
pub struct ProviderArgs {
    #[command(subcommand)]
    pub command: ProviderCommands,
}

#[derive(Subcommand, Debug)]
pub enum ProviderCommands {
    #[command(
        alias = "ls",
        about = "List installed runtimes with their default instance health",
        after_long_help = crate::affordance::provider::help("list")
    )]
    List(ProviderListArgs),

    #[command(
        about = "Inspect one provider instance or installed runtime",
        after_long_help = crate::affordance::provider::help("inspect")
    )]
    Inspect(ProviderIdArgs),

    #[command(
        about = "Browse, inspect or refresh the independent ACP marketplace",
        after_long_help = crate::affordance::provider::help("market")
    )]
    Market(ProviderMarketArgs),

    #[command(
        about = "Preview, then install an ACP runtime from the marketplace",
        // `--version` is a real plan argument here, so the auto version flag must go.
        disable_version_flag = true,
        after_long_help = crate::affordance::provider::help("install")
    )]
    Install(ProviderInstallArgs),

    #[command(
        alias = "up",
        about = "Preview, then upgrade an app-managed ACP runtime",
        // `--version` is a real plan argument here, so the auto version flag must go.
        disable_version_flag = true,
        after_long_help = crate::affordance::provider::help("upgrade")
    )]
    Upgrade(ProviderInstallArgs),

    #[command(
        alias = "rm",
        about = "Preview, then remove an app-managed ACP runtime",
        after_long_help = crate::affordance::provider::help("uninstall")
    )]
    Uninstall(ProviderUninstallArgs),

    #[command(
        about = "Enable one provider instance",
        after_long_help = crate::affordance::provider::help("enable")
    )]
    Enable(ProviderIdArgs),

    #[command(
        about = "Disable one provider instance",
        after_long_help = crate::affordance::provider::help("disable")
    )]
    Disable(ProviderIdArgs),

    #[command(
        about = "Actively handshake-probe provider health",
        after_long_help = crate::affordance::provider::help("check")
    )]
    Check(ProviderCheckArgs),

    #[command(
        about = "List the model catalog of one provider instance",
        after_long_help = crate::affordance::provider::help("models")
    )]
    Models(ProviderModelsArgs),
}

#[derive(Args, Debug)]
pub struct ProviderListArgs {
    #[arg(
        long,
        value_enum,
        value_name = "KIND",
        help = "Filter by driver family: 'builtin' (first-class drivers) or 'acp' (long-tail ACP runtimes)"
    )]
    pub kind: Option<ProviderKindFilter>,

    #[arg(
        long,
        help = "Only rows whose default instance is enabled (uninstalled rows are dropped)"
    )]
    pub enabled: bool,
}

#[derive(Args, Debug)]
pub struct ProviderIdArgs {
    #[arg(help = "provider instance ID (e.g. 'claude') or installed runtime driver ID")]
    pub id: String,
}

#[derive(Args, Debug)]
pub struct ProviderMarketArgs {
    #[command(subcommand)]
    pub command: ProviderMarketCommands,
}

#[derive(Subcommand, Debug)]
pub enum ProviderMarketCommands {
    #[command(
        about = "List ACP marketplace entries from the registry snapshot",
        after_long_help = crate::affordance::provider::help("market list")
    )]
    List(ProviderMarketListArgs),

    #[command(
        about = "Inspect one ACP marketplace entry and its distribution forms",
        after_long_help = crate::affordance::provider::help("market inspect")
    )]
    Inspect(ProviderIdArgs),

    #[command(
        about = "Re-fetch the ACP registry snapshot and rewrite the on-disk cache",
        after_long_help = crate::affordance::provider::help("market refresh")
    )]
    Refresh(ProviderMarketRefreshArgs),
}

#[derive(Args, Debug)]
pub struct ProviderMarketListArgs {
    #[arg(
        long,
        help = "Case-insensitive substring filter over id, name and description"
    )]
    pub query: Option<String>,

    #[arg(
        long,
        value_enum,
        value_name = "FORM",
        help = "Only entries that ship this distribution form for the current host: binary, npx or uvx"
    )]
    pub distribution: Option<MarketDistributionFilter>,

    #[arg(
        long,
        help = "Serve the last cached registry snapshot only; never touch the network (fails when no cache exists)"
    )]
    pub offline: bool,
}

#[derive(Args, Debug)]
pub struct ProviderMarketRefreshArgs {
    #[arg(
        long,
        help = "Confirm the registry network request and the on-disk cache rewrite"
    )]
    pub yes: bool,
}

#[derive(Args, Debug)]
pub struct ProviderInstallArgs {
    #[arg(help = "ACP marketplace entry ID (e.g. 'mock-acp')")]
    pub id: String,

    #[arg(
        long,
        value_enum,
        default_value_t = RuntimeDistribution::Auto,
        value_name = "FORM",
        help = "Distribution form to install: auto (default), binary, npx or uvx"
    )]
    pub distribution: RuntimeDistribution,

    #[arg(
        long,
        value_name = "VERSION",
        help = "Pin a specific published version (defaults to the marketplace version)"
    )]
    pub version: Option<String>,

    #[arg(
        long,
        help = "Preview the plan without downloading or writing anything"
    )]
    pub dry_run: bool,

    #[arg(
        long,
        help = "Confirm the download and the control-plane write (without it the command only previews)"
    )]
    pub yes: bool,

    #[arg(
        long,
        value_name = "TOKEN",
        help = "Only apply if the freshly resolved plan still matches this preview token"
    )]
    pub preview_token: Option<String>,
}

#[derive(Args, Debug)]
pub struct ProviderUninstallArgs {
    #[arg(help = "ACP marketplace entry ID or installed runtime driver ID")]
    pub id: String,

    #[arg(long, help = "Preview the removal scope without deleting anything")]
    pub dry_run: bool,

    #[arg(
        long,
        help = "Confirm deleting the app-managed runtime directory (without it the command only previews)"
    )]
    pub yes: bool,

    #[arg(
        long,
        value_name = "TOKEN",
        help = "Only apply if the freshly resolved plan still matches this preview token"
    )]
    pub preview_token: Option<String>,
}

#[derive(Args, Debug)]
pub struct ProviderCheckArgs {
    #[arg(help = "optional provider instance ID; omit to probe every enabled instance")]
    pub id: Option<String>,

    #[arg(
        long,
        help = "Re-discover the full model catalog and usage limits after probing (default runs an active handshake probe)"
    )]
    pub deep: bool,
}

#[derive(Args, Debug)]
pub struct ProviderModelsArgs {
    #[arg(help = "provider instance ID (e.g. 'claude')")]
    pub id: String,

    #[arg(
        long,
        help = "Re-probe the provider instead of serving the cached catalog"
    )]
    pub refresh: bool,
}

#[cfg(test)]
#[path = "provider_tests.rs"]
mod tests;
