use super::*;
use asset_service::accounts::AccountDomain;

#[test]
fn accounts_module_exports_expected_commands() {
    let _ = list_accounts;
    let _ = get_account;
    let _ = create_account;
    let _ = update_account;
    let _ = set_account_enabled;
    let _ = verify_account;
    let _ = delete_account;
    let _ = get_local_web_bridge_status;
    let _ = set_local_web_bridge_port;
    let _ = generate_local_web_bridge_pairing_code;
    let _ = list_web_companion_instances;
    let _ = revoke_web_companion_instance;
    let _ = start_web_companion_sync_task;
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
fn account_verify_params_requires_account_id() {
    let params: AccountVerifyParams = serde_json::from_str(r#"{"account_id":"acc-verify-1"}"#)
        .expect("deserialize AccountVerifyParams");
    assert_eq!(params.account_id, "acc-verify-1");
}
