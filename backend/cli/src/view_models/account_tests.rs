use super::*;
use asset_service::accounts::{Account, WebSyncAccountConfig};

fn sample_web_view(status: AccountStatus, last_verified_at: Option<&str>) -> AccountView {
    AccountView::new(
        Account {
            id: "acc-web-1".to_string(),
            domain: AccountDomain::Web,
            provider: "openai".to_string(),
            auth_type: AccountAuthType::CookieJar,
            display_name: "Work ChatGPT".to_string(),
            account_identifier: Some("alice@example.com".to_string()),
            avatar_url: None,
            status,
            last_verified_at: last_verified_at.map(str::to_string),
            expires_at: None,
            last_error_code: None,
            last_error_message: None,
            metadata_json: None,
            created_at: "2026-11-25T10:00:00Z".to_string(),
            updated_at: "2026-11-25T10:00:00Z".to_string(),
        },
        Some(WebSyncAccountConfig {
            account_id: "acc-web-1".to_string(),
            site_id: "chatgpt-web".to_string(),
            browser_engine: None,
            browser_binary_stored_path: None,
            profile_stored_path: "~/.assetiweave/web-profiles/acc-web-1".to_string(),
            source_id: "chatgpt-web-acc-web-1".to_string(),
            keep_alive_enabled: false,
            keep_alive_interval_hours: 24,
            last_synced_at: None,
        }),
    )
}

#[test]
fn account_list_item_formats_platform_and_identity_labels() {
    let view = sample_web_view(AccountStatus::Active, Some("2026-11-25T12:34:56Z"));
    let item = AccountListItemViewModel::from_view(&view);
    assert_eq!(item.platform_label(), "openai (chatgpt-web)");
    assert_eq!(item.identity_label(), "Work ChatGPT (alice@example.com)");
    assert_eq!(
        format_account_timestamp(item.last_verified_at.as_deref()),
        "2026-11-25 12:34:56 UTC"
    );
    assert_eq!(format_account_timestamp(None), "Never");
}

#[test]
fn account_verify_view_model_distinguishes_healthy_vs_unhealthy() {
    let view = sample_web_view(AccountStatus::Active, Some("2026-11-25T12:34:56Z"));
    let healthy = AccountVerifyViewModel::from_parts(
        &view,
        &AccountVerifyResult {
            account_id: "acc-web-1".to_string(),
            status: AccountStatus::Active,
            verified: true,
            error_code: None,
            message: None,
        },
    );
    assert!(healthy.is_healthy());

    let needs_reauth = AccountVerifyViewModel::from_parts(
        &view,
        &AccountVerifyResult {
            account_id: "acc-web-1".to_string(),
            status: AccountStatus::NeedsReauth,
            verified: false,
            error_code: Some("credentials_missing".to_string()),
            message: Some("no credential snapshot is stored for this account".to_string()),
        },
    );
    assert!(!needs_reauth.is_healthy());

    let disabled = AccountVerifyViewModel::from_parts(
        &view,
        &AccountVerifyResult {
            account_id: "acc-web-1".to_string(),
            status: AccountStatus::Disabled,
            verified: true,
            error_code: None,
            message: None,
        },
    );
    assert!(!disabled.is_healthy());
}
