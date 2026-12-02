pub mod account_service;
pub mod acp_projection;
pub mod dto;
pub mod legacy_adoption;
pub mod params;
pub mod web_import;
mod web_import_finalize;
pub mod web_keepalive;
pub mod web_login;
pub mod web_sync;
pub mod web_sync_batch;
pub mod web_sync_orchestrator;
pub mod web_takeover;
pub mod web_verify;

pub use acp_projection::project_acp_account;
pub use dto::{
    AccountDeleteResult, AccountVerifyResult, AccountView, SystemBrowserProfileView,
    WebAccountBrowserImportItemResult, WebAccountBrowserImportResult, WebAccountImportItemStatus,
    WebAccountLoginResult, WebAccountManualImportResult, WebAccountSyncItemResult,
    WebAccountSyncItemStatus, WebAccountsSyncResult, WebKeepaliveRunReport, WebPluginWhoamiOutcome,
};
pub use params::{
    AccountCreateParams, AccountDeleteParams, AccountHealthUpdateParams, AccountListParams,
    AccountSetEnabledParams, AccountUpdateParams, AccountVerifyParams, ManualCredentialFormatKind,
    WebAccountBrowserImportParams, WebAccountCreateParams, WebAccountKeepaliveParams,
    WebAccountLoginParams, WebAccountManualImportParams, WebAccountsSyncParams,
};
pub use web_sync_orchestrator::WebSyncTrigger;

#[cfg(test)]
pub(crate) mod test_support;

#[cfg(test)]
#[path = "web_site_matrix_tests.rs"]
mod web_site_matrix_tests;
