use crate::args::account::AccountListArgs;
use crate::error::CliError;
use crate::view_models::{AccountListItemViewModel, AccountVerifyViewModel};
use anyhow::{Context, Result};
use asset_core::contracts::AppError;
use asset_service::accounts::{AccountListParams, AccountVerifyParams};
use asset_service::AppService;

pub struct AccountOperations<'a> {
    app_service: &'a AppService,
}

impl<'a> AccountOperations<'a> {
    pub fn new(app_service: &'a AppService) -> Self {
        Self { app_service }
    }

    pub async fn list_accounts(
        &self,
        args: &AccountListArgs,
    ) -> Result<Vec<AccountListItemViewModel>> {
        let params = AccountListParams {
            domain: args.domain.map(Into::into),
            provider: args.provider.clone(),
            site_id: args.site.clone(),
            status: args.status.map(Into::into),
        };
        let accounts = self
            .app_service
            .accounts()
            .list_accounts(params)
            .await
            .context("failed to list accounts")?;
        Ok(accounts
            .iter()
            .map(AccountListItemViewModel::from_view)
            .collect())
    }

    pub async fn verify_account(&self, account_id: &str) -> Result<AccountVerifyViewModel> {
        let result = match self
            .app_service
            .accounts()
            .verify_account(AccountVerifyParams {
                account_id: account_id.to_string(),
            })
            .await
        {
            Ok(result) => result,
            Err(AppError::NotFound(_)) => {
                return Err(CliError::account_not_found(account_id).into());
            }
            Err(err) => {
                return Err(err).with_context(|| format!("failed to verify account {account_id}"));
            }
        };
        let view = self
            .app_service
            .accounts()
            .get_account(account_id)
            .await
            .with_context(|| format!("failed to load account summary for {account_id}"))?;
        Ok(AccountVerifyViewModel::from_parts(&view, &result))
    }
}
