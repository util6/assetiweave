use asset_core::domain::{AccountDomain, AccountStatus};
use clap::{Args, Subcommand, ValueEnum};

#[derive(Args, Debug)]
#[command(about = "Inspect and verify bound unified accounts")]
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
    #[arg(long, value_enum, help = "Filter by account domain (web or acp)")]
    pub domain: Option<AccountDomainArg>,

    #[arg(long, help = "Filter by provider (e.g. openai, google, claude, qwen)")]
    pub provider: Option<String>,

    #[arg(long, help = "Filter by web site/adapter ID (e.g. chatgpt-web)")]
    pub site: Option<String>,

    #[arg(long, value_enum, help = "Filter by account health status")]
    pub status: Option<AccountStatusArg>,
}

#[derive(Args, Debug)]
pub struct AccountVerifyArgs {
    #[arg(help = "Account ID to verify")]
    pub account_id: String,
}
