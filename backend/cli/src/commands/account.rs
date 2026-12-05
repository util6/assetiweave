use crate::args::account::{AccountArgs, AccountCommand};
use crate::args::OutputFormat;
use crate::error::CliError;
use crate::render;
use crate::service::CliService;
use anyhow::Result;
use asset_core::domain::AccountStatus;

pub async fn handle_account(args: AccountArgs, format: OutputFormat) -> Result<()> {
    let service = CliService::bootstrap().await?;
    match args.command {
        AccountCommand::List(list_args) => {
            let accounts = service.account().list_accounts(&list_args).await?;
            render::render_accounts(&accounts, format);
            Ok(())
        }
        AccountCommand::Verify(verify_args) => {
            let summary = service
                .account()
                .verify_account(&verify_args.account_id)
                .await?;
            if summary.is_healthy() {
                render::render_account_verify(&summary, format);
                return Ok(());
            }

            if format == OutputFormat::Table {
                render::render_account_verify(&summary, OutputFormat::Table);
            }

            let reason = summary.message.as_deref().unwrap_or_else(|| {
                if summary.status == AccountStatus::Disabled {
                    "account is disabled"
                } else {
                    "credentials require re-authentication"
                }
            });
            let (code, hint) = match summary.status {
                AccountStatus::Disabled if summary.error_code.is_none() => (
                    "ACCOUNT_DISABLED",
                    "enable the account before verifying or run 'aiwc account list'",
                ),
                AccountStatus::NeedsReauth => (
                    "ACCOUNT_NEEDS_REAUTH",
                    "re-authenticate this account in AssetIWeave and run 'aiwc account verify <ACCOUNT_ID>' again",
                ),
                _ => (
                    "ACCOUNT_VERIFICATION_FAILED",
                    "inspect the account credentials and run 'aiwc account list'",
                ),
            };
            let err = CliError::new_with_hint(
                code,
                format!(
                    "Account '{}' ({}) verification failed: {reason}",
                    summary.account_id, summary.display_name
                ),
                hint,
            )
            .with_details(serde_json::to_value(&summary)?);
            Err(err.into())
        }
    }
}
