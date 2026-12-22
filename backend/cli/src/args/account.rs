use asset_service::accounts::{AccountDomain, AccountStatus};
use clap::{Args, Subcommand, ValueEnum};

#[derive(Args, Debug)]
#[command(about = "Inspect and verify bound unified accounts and local Agent account assets")]
pub struct AccountArgs {
    #[command(subcommand)]
    pub command: AccountCommand,
}

#[derive(Subcommand, Debug)]
pub enum AccountCommand {
    #[command(alias = "ls", about = "List bound accounts")]
    List(AccountListArgs),

    #[command(
        alias = "chk",
        about = "Verify one account status and credential integrity"
    )]
    Verify(AccountVerifyArgs),

    #[command(
        alias = "get",
        about = "Inspect one local Agent account asset (layout, capabilities, quota, role notes)"
    )]
    Show(AccountShowArgs),

    #[command(about = "Run a zero-session handshake probe on one local Agent account")]
    Probe(AccountProbeArgs),

    #[command(about = "Read one local Agent account's cached quota, or refresh it explicitly")]
    Quota(AccountQuotaArgs),

    #[command(about = "Preview (read-only) or apply an import of external account stores")]
    Import(AccountImportArgs),
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountDomainArg {
    Web,
    Acp,
}

impl From<AccountDomainArg> for AccountDomain {
    fn from(value: AccountDomainArg) -> Self {
        match value {
            AccountDomainArg::Web => Self::Web,
            AccountDomainArg::Acp => Self::Acp,
        }
    }
}

/// Which account surface `account list` reads.
///
/// `unified` is the historical main-database surface (web-sync + ACP accounts) and stays the
/// default so every existing invocation keeps its byte-identical payload. `agent` switches to
/// the independent control-plane account assets.
#[derive(ValueEnum, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AccountScopeArg {
    /// Main-database unified accounts (web-sync and ACP). Historical default.
    #[default]
    Unified,
    /// Control-plane local Agent account assets.
    Agent,
}

impl AccountScopeArg {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unified => "unified",
            Self::Agent => "agent",
        }
    }

    pub const fn is_agent(self) -> bool {
        matches!(self, Self::Agent)
    }
}

/// Enabled-state filter for the control-plane account assets.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountStateArg {
    Enabled,
    Disabled,
}

impl AccountStateArg {
    pub const fn matches(self, enabled: bool) -> bool {
        matches!(
            (self, enabled),
            (Self::Enabled, true) | (Self::Disabled, false)
        )
    }
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountStatusArg {
    Active,
    Expiring,
    #[value(alias = "needs_reauth")]
    NeedsReauth,
    Disabled,
    Error,
}

impl From<AccountStatusArg> for AccountStatus {
    fn from(value: AccountStatusArg) -> Self {
        match value {
            AccountStatusArg::Active => Self::Active,
            AccountStatusArg::Expiring => Self::Expiring,
            AccountStatusArg::NeedsReauth => Self::NeedsReauth,
            AccountStatusArg::Disabled => Self::Disabled,
            AccountStatusArg::Error => Self::Error,
        }
    }
}

#[derive(Args, Debug)]
pub struct AccountListArgs {
    #[arg(
        long,
        value_enum,
        value_name = "SCOPE",
        default_value_t = AccountScopeArg::Unified,
        help = "Account surface to read: 'unified' (main-database accounts, default) or 'agent' (control-plane Agent account assets)"
    )]
    pub scope: AccountScopeArg,

    #[arg(long, value_enum, help = "Filter by account domain (web or acp)")]
    pub domain: Option<AccountDomainArg>,

    #[arg(long, help = "Filter by provider (e.g. openai, google, claude, qwen)")]
    pub provider: Option<String>,

    #[arg(long, help = "Filter by web site/adapter ID (e.g. chatgpt-web)")]
    pub site: Option<String>,

    #[arg(long, value_enum, help = "Filter by account health status")]
    pub status: Option<AccountStatusArg>,

    #[arg(
        long,
        value_name = "ENGINE",
        help = "Agent scope only: filter by engine/driver id (e.g. codex, claude, antigravity, opencode, codebuddy)"
    )]
    pub engine: Option<String>,

    #[arg(
        long,
        value_enum,
        value_name = "STATE",
        help = "Agent scope only: filter by enabled state"
    )]
    pub state: Option<AccountStateArg>,
}

#[derive(Args, Debug)]
pub struct AccountVerifyArgs {
    #[arg(help = "Account ID to verify")]
    pub account_id: String,
}

#[derive(Args, Debug)]
pub struct AccountShowArgs {
    #[arg(help = "Agent account instance ID (e.g. 'codex-work')")]
    pub instance_id: String,
}

#[derive(Args, Debug)]
pub struct AccountProbeArgs {
    #[arg(help = "Agent account instance ID to handshake-probe")]
    pub instance_id: String,
}

#[derive(Args, Debug)]
pub struct AccountQuotaArgs {
    #[arg(help = "Agent account instance ID whose quota to read")]
    pub instance_id: String,

    #[arg(
        long,
        help = "Explicitly read the quota upstream and persist the snapshot (without it the cached snapshot is served)"
    )]
    pub refresh: bool,
}

#[derive(Args, Debug)]
pub struct AccountImportArgs {
    #[arg(
        long,
        help = "Read-only preview: scan the external account stores and classify every candidate without writing anything"
    )]
    pub preview: bool,

    #[arg(
        long,
        help = "Apply the import: create/refresh instances, materialize native credentials and run the lightweight probe (requires --yes)"
    )]
    pub apply: bool,

    #[arg(long, help = "Confirm the control-plane write that --apply performs")]
    pub yes: bool,

    #[arg(
        long,
        value_name = "DIR",
        help = "Read an explicit external data root instead of probing the environment"
    )]
    pub source: Option<String>,
}

#[cfg(test)]
#[path = "account_tests.rs"]
mod tests;
