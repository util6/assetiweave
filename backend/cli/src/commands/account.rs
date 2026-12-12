use crate::args::account::{AccountArgs, AccountCommand};
use crate::args::OutputFormat;
use crate::error::CliError;
use crate::render::core::CommandOutput;
use crate::render::{self, OutputRenderer};
use crate::service::CliService;
use anyhow::Result;
use asset_core::domain::{AccountAuthType, AccountStatus};

pub async fn handle_account(args: AccountArgs, renderer: &OutputRenderer) -> Result<()> {
    let format = renderer.format();
    match args.command {
        AccountCommand::List(list_args) if !list_args.scope.is_agent() => {
            // 历史默认面：主库统一账号（网页同步 + ACP）。任何字节都不得变化。
            if list_args.engine.is_some() || list_args.state.is_some() {
                return Err(CliError::new_with_hint(
                    "INVALID_PARAMETER",
                    format!(
                        "--engine and --state only filter the control-plane Agent account assets (got --scope {})",
                        list_args.scope.as_str()
                    ),
                    "add '--scope agent' to read Agent account assets, or drop the Agent-only filters",
                )
                .into());
            }
            let service = CliService::bootstrap().await?;
            let accounts = service.account().list_accounts(&list_args).await?;
            render::render_accounts(&accounts, format);
            Ok(())
        }
        AccountCommand::List(list_args) => {
            let service = CliService::bootstrap().await?;
            let view = service
                .agent_account()
                .list(list_args.engine.as_deref(), list_args.state)
                .await?;
            renderer.emit(CommandOutput::structured(view))?;
            Ok(())
        }
        AccountCommand::Verify(verify_args) => {
            let service = CliService::bootstrap().await?;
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
                AccountStatus::NeedsReauth
                    if summary.auth_type == AccountAuthType::CompanionBridge =>
                {
                    (
                        "ACCOUNT_NEEDS_REAUTH",
                        "pair or re-sync the browser companion extension in AssetIWeave and run 'aiwc account verify <ACCOUNT_ID>' again",
                    )
                }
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
        AccountCommand::Show(show_args) => {
            let service = CliService::bootstrap().await?;
            let view = service.agent_account().show(&show_args.instance_id).await?;
            renderer.emit(CommandOutput::structured(view))?;
            Ok(())
        }
        AccountCommand::Probe(probe_args) => {
            let service = CliService::bootstrap().await?;
            let view = service
                .agent_account()
                .probe(&probe_args.instance_id)
                .await?;
            renderer.emit(CommandOutput::structured(view))?;
            Ok(())
        }
        AccountCommand::Quota(quota_args) => {
            let service = CliService::bootstrap().await?;
            let view = service
                .agent_account()
                .quota(&quota_args.instance_id, quota_args.refresh)
                .await?;
            renderer.emit(CommandOutput::structured(view))?;
            Ok(())
        }
        AccountCommand::Import(import_args) => {
            if import_args.preview == import_args.apply {
                return Err(CliError::new_with_hint(
                    "INVALID_PARAMETER",
                    "exactly one of --preview or --apply must be given",
                    "run 'aiwc account import --preview' first, then 'aiwc account import --apply --yes'",
                )
                .into());
            }
            if import_args.apply && !import_args.yes {
                return Err(CliError::new_with_hint(
                    "CONFIRMATION_REQUIRED",
                    "import --apply writes to the control plane and needs an explicit confirmation",
                    "run 'aiwc account import --apply --yes'",
                )
                .into());
            }
            let service = CliService::bootstrap().await?;
            let ops = service.agent_account();
            if import_args.preview {
                let view = ops.import_preview(import_args.source.as_deref()).await?;
                renderer.emit(CommandOutput::structured(view))?;
            } else {
                let view = ops.import_apply(import_args.source.as_deref()).await?;
                renderer.emit(CommandOutput::structured(view))?;
            }
            Ok(())
        }
    }
}
