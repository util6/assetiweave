use super::*;
use crate::backend::domain::{AccountCredentialSnapshot, AccountStatus, OAuthCredential};

fn acp_account(auth_type: AccountAuthType, metadata: Option<serde_json::Value>) -> Account {
    Account {
        id: "acp-account-1".to_string(),
        domain: AccountDomain::Acp,
        provider: "claude".to_string(),
        auth_type,
        display_name: "Claude Team".to_string(),
        account_identifier: Some("team@example.com".to_string()),
        avatar_url: None,
        status: AccountStatus::Active,
        last_verified_at: None,
        expires_at: None,
        last_error_code: None,
        last_error_message: None,
        metadata_json: metadata.map(|value| value.to_string()),
        created_at: "2026-11-25T00:00:00Z".to_string(),
        updated_at: "2026-11-25T00:00:00Z".to_string(),
    }
}

#[test]
fn api_key_account_projects_with_env_overrides() {
    let account = acp_account(AccountAuthType::ApiKey, None);
    let mut credentials = AccountCredentialSnapshot::new(AccountAuthType::ApiKey);
    credentials.api_key = Some("sk-ant-fixture".to_string());
    credentials.env_overrides.insert(
        "ANTHROPIC_BASE_URL".to_string(),
        "https://proxy".to_string(),
    );

    let projected = project_acp_account(&account, Some(&credentials))
        .unwrap()
        .expect("acp account projects");
    assert_eq!(projected.id, "acp-account-1");
    assert_eq!(projected.name, "Claude Team");
    assert_eq!(projected.provider, AccountProvider::Claude);
    assert_eq!(projected.auth_type, AuthType::ApiKey);
    assert_eq!(projected.credential.as_deref(), Some("sk-ant-fixture"));
    assert_eq!(
        projected
            .env_overrides
            .get("ANTHROPIC_BASE_URL")
            .map(String::as_str),
        Some("https://proxy")
    );
    assert!(projected.custom_config_dir.is_none());
}

#[test]
fn oauth_account_projects_access_token() {
    let account = acp_account(AccountAuthType::OAuthToken, None);
    let mut credentials = AccountCredentialSnapshot::new(AccountAuthType::OAuthToken);
    credentials.oauth = Some(OAuthCredential {
        access_token: "oauth-access".to_string(),
        refresh_token: Some("refresh".to_string()),
        expires_at: None,
        scopes: vec!["chat".to_string()],
    });
    let projected = project_acp_account(&account, Some(&credentials))
        .unwrap()
        .unwrap();
    assert_eq!(projected.auth_type, AuthType::OAuthToken);
    assert_eq!(projected.credential.as_deref(), Some("oauth-access"));
}

#[test]
fn config_directory_account_expands_portable_anchor() {
    let account = acp_account(
        AccountAuthType::ConfigDirectory,
        Some(serde_json::json!({ "config_directory": "~/.claude-team" })),
    );
    let credentials = AccountCredentialSnapshot::new(AccountAuthType::ConfigDirectory);
    let projected = project_acp_account(&account, Some(&credentials))
        .unwrap()
        .unwrap();
    assert_eq!(projected.auth_type, AuthType::ConfigDirectory);
    let config_dir = projected.custom_config_dir.expect("config dir");
    assert!(
        !config_dir.starts_with('~'),
        "path must be expanded: {config_dir}"
    );
    assert!(config_dir.ends_with(".claude-team"));
}

#[test]
fn web_accounts_and_browser_credentials_never_project() {
    let mut web = acp_account(AccountAuthType::CookieJar, None);
    web.domain = AccountDomain::Web;
    assert!(project_acp_account(&web, None).unwrap().is_none());

    let browser = acp_account(AccountAuthType::BrowserProfile, None);
    assert!(project_acp_account(&browser, None).is_err());
    let cookie = acp_account(AccountAuthType::CookieJar, None);
    assert!(project_acp_account(&cookie, None).is_err());
}

#[test]
fn missing_credentials_fail_loudly_instead_of_projecting_empty_accounts() {
    let api_key = acp_account(AccountAuthType::ApiKey, None);
    assert!(project_acp_account(&api_key, None).is_err());

    let oauth = acp_account(AccountAuthType::OAuthToken, None);
    let empty = AccountCredentialSnapshot::new(AccountAuthType::OAuthToken);
    assert!(project_acp_account(&oauth, Some(&empty)).is_err());

    let config_dir = acp_account(AccountAuthType::ConfigDirectory, None);
    let credentials = AccountCredentialSnapshot::new(AccountAuthType::ConfigDirectory);
    assert!(project_acp_account(&config_dir, Some(&credentials)).is_err());
}

#[test]
fn none_auth_account_projects_as_unauthenticated() {
    let account = acp_account(AccountAuthType::None, None);
    let credentials = AccountCredentialSnapshot::new(AccountAuthType::None);
    let projected = project_acp_account(&account, Some(&credentials))
        .unwrap()
        .unwrap();
    assert_eq!(projected.auth_type, AuthType::None);
    assert!(projected.credential.is_none());
}
