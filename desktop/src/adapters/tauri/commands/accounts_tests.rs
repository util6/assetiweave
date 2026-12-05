use super::*;
use crate::backend::domain::AccountDomain;

#[test]
fn accounts_module_exports_expected_commands() {
    let _ = list_accounts;
    let _ = get_account;
    let _ = create_account;
    let _ = update_account;
    let _ = set_account_enabled;
    let _ = verify_account;
    let _ = delete_account;
    let _ = list_system_browser_profiles;
    let _ = import_web_account_from_browser_profile;
    let _ = start_web_account_browser_import_task;
    let _ = import_web_account_from_manual_input;
    let _ = start_web_accounts_sync_task;
    let _ = start_web_account_login;
    let _ = set_web_account_keepalive;
    let _ = start_web_account_verify_task;
}

#[test]
fn browser_import_params_support_engine_alias_and_single_site_id() {
    let params: WebAccountBrowserImportParams = serde_json::from_str(
        r#"{"engine":"edge","profile_id":"Profile 1","site_id":"chatgpt-web"}"#,
    )
    .expect("deserialize WebAccountBrowserImportParams");
    assert_eq!(
        params.browser_engine,
        crate::backend::domain::WebBrowserEngine::Edge
    );
    assert_eq!(params.profile_id, "Profile 1");
    assert_eq!(params.site_id.as_deref(), Some("chatgpt-web"));
    assert!(!params.keep_alive_enabled);
}

#[test]
fn manual_import_params_allow_optional_format_and_display_name() {
    let params: WebAccountManualImportParams =
        serde_json::from_str(r#"{"site_id":"qwen-web","input":"sid=v","format":"cookie"}"#)
            .expect("deserialize WebAccountManualImportParams");
    assert_eq!(params.site_id, "qwen-web");
    assert_eq!(
        params.format,
        Some(ManualCredentialFormatKind::CookieHeader)
    );
    assert!(!params.keep_alive_enabled);
}

#[test]
fn delete_account_params_defaults_purge_history_to_false() {
    let params: AccountDeleteParams =
        serde_json::from_str(r#"{"account_id":"acc-1"}"#).expect("deserialize AccountDeleteParams");
    assert_eq!(params.account_id, "acc-1");
    assert!(!params.purge_history);
}

#[test]
fn list_accounts_params_preserves_domain_filter() {
    let params: AccountListParams =
        serde_json::from_str(r#"{"domain":"web","site_id":"chatgpt-web"}"#)
            .expect("deserialize AccountListParams");
    assert_eq!(params.domain, Some(AccountDomain::Web));
    assert_eq!(params.site_id.as_deref(), Some("chatgpt-web"));
}

#[test]
fn web_accounts_sync_params_defaults_and_parses_fields() {
    let empty: WebAccountsSyncParams =
        serde_json::from_str("{}").expect("deserialize empty WebAccountsSyncParams");
    assert!(empty.account_ids.is_empty());
    assert!(empty.site_id.is_none());
    assert_eq!(
        empty.mode,
        crate::backend::application::ConversationSyncMode::Incremental
    );
    assert_eq!(empty.allow_interactive, None);

    let full: WebAccountsSyncParams = serde_json::from_str(
        r#"{"account_ids":["acc-1","acc-2"],"site_id":"chatgpt-web","mode":"full","allow_interactive":false}"#,
    )
    .expect("deserialize full WebAccountsSyncParams");
    assert_eq!(full.account_ids, vec!["acc-1", "acc-2"]);
    assert_eq!(full.site_id.as_deref(), Some("chatgpt-web"));
    assert_eq!(
        full.mode,
        crate::backend::application::ConversationSyncMode::Full
    );
    assert_eq!(full.allow_interactive, Some(false));
}

#[test]
fn web_account_login_params_defaults_optional_fields() {
    let params: WebAccountLoginParams = serde_json::from_str(r#"{"site_id":"gemini-web"}"#)
        .expect("deserialize minimal WebAccountLoginParams");
    assert_eq!(params.site_id, "gemini-web");
    assert!(params.account_id.is_none());
    assert!(params.target_url.is_none());
    assert!(params.display_name.is_none());
    assert!(!params.keep_alive_enabled);
}

#[test]
fn web_account_keepalive_params_accepts_optional_interval_hours() {
    let params: WebAccountKeepaliveParams =
        serde_json::from_str(r#"{"account_id":"acc-1","enabled":true,"interval_hours":24}"#)
            .expect("deserialize WebAccountKeepaliveParams");
    assert_eq!(params.account_id, "acc-1");
    assert!(params.enabled);
    assert_eq!(params.interval_hours, Some(24));
}

#[test]
fn account_verify_params_requires_account_id() {
    let params: AccountVerifyParams = serde_json::from_str(r#"{"account_id":"acc-verify-1"}"#)
        .expect("deserialize AccountVerifyParams");
    assert_eq!(params.account_id, "acc-verify-1");
}
