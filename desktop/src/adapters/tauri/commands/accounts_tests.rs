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
