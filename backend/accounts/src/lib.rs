#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Unified accounts vertical slice (ADR-0029 / T10).
//!
//! Default-private flat modules with curated re-exports. All SQL for the
//! `accounts` and `web_sync_account_configs` tables lives in [`store`], and the
//! exported `*_tx` transaction primitives never bump `state_revisions`
//! themselves: application orchestration bumps `StateDomain::Accounts` exactly
//! once per committed write.

mod acp_projection;
mod credentials;
mod domain;
pub mod dto;
pub mod legacy_cleanup;
mod migration_rebind;
pub mod params;
mod service;
pub mod store;
mod web_sync;

#[cfg(test)]
mod test_support;

pub use acp_projection::project_acp_account;
pub use asset_core::application::account_ports::{
    AccountConversationBindingPort, AccountConversationStreamSpec, ResolvedWebBindingContext,
};
pub use credentials::{AccountCredentialStore, ACCOUNT_CREDENTIALS_DIR_NAME};
pub use domain::{
    provider_for_site_id, Account, AccountAuthType, AccountCredentialSnapshot, AccountDomain,
    AccountListFilter, AccountStatus, CredentialCookie, CredentialCookieJar, OAuthCredential,
    WebBrowserEngine, WebSyncAccountConfig, ACCOUNT_CREDENTIAL_SCHEMA_VERSION,
    DEFAULT_KEEP_ALIVE_INTERVAL_HOURS,
};
pub use dto::{AccountDeleteResult, AccountVerifyResult, AccountView};
pub use legacy_cleanup::{
    cleanup_legacy_web_capture_artifacts_once, cleanup_legacy_web_capture_artifacts_once_on_startup,
};
pub use migration_rebind::WebSyncSourceRebindHook;
pub use params::{
    AccountCreateParams, AccountDeleteParams, AccountHealthUpdateParams, AccountListParams,
    AccountSetEnabledParams, AccountUpdateParams, AccountVerifyParams, WebAccountCreateParams,
};
pub use service::AccountsService;
