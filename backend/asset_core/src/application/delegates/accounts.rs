use crate::backend::application::accounts::{
    AccountCreateParams, AccountDeleteParams, AccountDeleteResult, AccountHealthUpdateParams,
    AccountListParams, AccountSetEnabledParams, AccountUpdateParams, AccountVerifyParams,
    AccountVerifyResult, AccountView,
};
use crate::backend::application::{AppResult, AppService};
use crate::backend::domain::agents::account::AgentAccount;
use crate::backend::infrastructure::account_credentials::AccountCredentialStore;

impl AppService {
    pub fn account_credential_store(&self) -> AccountCredentialStore {
        self.accounts.account_credential_store()
    }

    pub async fn list_accounts(&self, params: AccountListParams) -> AppResult<Vec<AccountView>> {
        self.accounts.list_accounts(params).await
    }

    pub async fn get_account(&self, account_id: &str) -> AppResult<AccountView> {
        self.accounts.get_account(account_id).await
    }

    pub async fn create_account(&self, params: AccountCreateParams) -> AppResult<AccountView> {
        self.accounts.create_account(params).await
    }

    pub async fn update_account(&self, params: AccountUpdateParams) -> AppResult<AccountView> {
        self.accounts.update_account(params).await
    }

    pub async fn set_account_enabled(
        &self,
        params: AccountSetEnabledParams,
    ) -> AppResult<AccountView> {
        self.accounts.set_account_enabled(params).await
    }

    pub async fn update_account_health(
        &self,
        params: AccountHealthUpdateParams,
    ) -> AppResult<AccountView> {
        self.accounts.update_account_health(params).await
    }

    pub async fn verify_account(
        &self,
        params: AccountVerifyParams,
    ) -> AppResult<AccountVerifyResult> {
        self.accounts.verify_account(params).await
    }

    pub async fn delete_account(
        &self,
        params: AccountDeleteParams,
    ) -> AppResult<AccountDeleteResult> {
        self.accounts.delete_account(params).await
    }

    pub async fn project_account_as_agent(
        &self,
        account_id: &str,
    ) -> AppResult<Option<AgentAccount>> {
        self.accounts.project_account_as_agent(account_id).await
    }

    #[cfg(test)]
    pub(crate) fn remove_web_profile_directory(&self, account_id: &str, stored_path: &str) -> bool {
        self.accounts
            .remove_web_profile_directory(account_id, stored_path)
    }
}
