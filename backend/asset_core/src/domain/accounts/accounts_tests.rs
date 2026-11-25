use super::*;

#[test]
fn account_enums_round_trip_through_storage_strings() {
    for domain in [AccountDomain::Web, AccountDomain::Acp] {
        assert_eq!(AccountDomain::parse(domain.as_str()), Some(domain));
    }
    for auth_type in [
        AccountAuthType::BrowserProfile,
        AccountAuthType::CookieJar,
        AccountAuthType::OAuthToken,
        AccountAuthType::ApiKey,
        AccountAuthType::ConfigDirectory,
        AccountAuthType::None,
    ] {
        assert_eq!(AccountAuthType::parse(auth_type.as_str()), Some(auth_type));
    }
    for status in [
        AccountStatus::Active,
        AccountStatus::Expiring,
        AccountStatus::NeedsReauth,
        AccountStatus::Disabled,
        AccountStatus::Error,
    ] {
        assert_eq!(AccountStatus::parse(status.as_str()), Some(status));
    }
    for engine in [WebBrowserEngine::Chrome, WebBrowserEngine::Edge] {
        assert_eq!(WebBrowserEngine::parse(engine.as_str()), Some(engine));
    }
    assert_eq!(AccountDomain::parse("unknown"), None);
    assert_eq!(AccountStatus::parse(""), None);
}

#[test]
fn account_domain_and_status_serialize_as_snake_case() {
    assert_eq!(
        serde_json::to_value(AccountDomain::Web).unwrap(),
        serde_json::json!("web")
    );
    assert_eq!(
        serde_json::to_value(AccountStatus::NeedsReauth).unwrap(),
        serde_json::json!("needs_reauth")
    );
    let parsed: AccountAuthType = serde_json::from_value(serde_json::json!("cookie_jar")).unwrap();
    assert_eq!(parsed, AccountAuthType::CookieJar);
}

#[test]
fn provider_inference_maps_known_web_sites() {
    assert_eq!(provider_for_site_id("chatgpt-web"), "openai");
    assert_eq!(provider_for_site_id("gemini-web"), "google");
    assert_eq!(provider_for_site_id("qwen-web"), "qwen");
    assert_eq!(provider_for_site_id("claude-web"), "claude");
    assert_eq!(provider_for_site_id("my-custom-site"), "my-custom-site");
}

#[test]
fn list_filter_applies_domain_provider_status_and_site() {
    let account = Account {
        id: "acc-1".into(),
        domain: AccountDomain::Web,
        provider: "openai".into(),
        auth_type: AccountAuthType::CookieJar,
        display_name: "Work".into(),
        account_identifier: None,
        avatar_url: None,
        status: AccountStatus::Active,
        last_verified_at: None,
        expires_at: None,
        last_error_code: None,
        last_error_message: None,
        metadata_json: None,
        created_at: "2026-11-25T00:00:00Z".into(),
        updated_at: "2026-11-25T00:00:00Z".into(),
    };
    let web = WebSyncAccountConfig {
        account_id: "acc-1".into(),
        site_id: "chatgpt-web".into(),
        browser_engine: None,
        browser_binary_stored_path: None,
        profile_stored_path: "~/.assetiweave/web-profiles/acc-1".into(),
        source_id: "src-1".into(),
        keep_alive_enabled: false,
        keep_alive_interval_hours: DEFAULT_KEEP_ALIVE_INTERVAL_HOURS,
        last_synced_at: None,
    };

    let matching = AccountListFilter {
        domain: Some(AccountDomain::Web),
        provider: Some("OpenAI".into()),
        site_id: Some("chatgpt-web".into()),
        status: Some(AccountStatus::Active),
    };
    assert!(matching.matches(&account, Some(&web)));

    let wrong_site = AccountListFilter {
        site_id: Some("gemini-web".into()),
        ..AccountListFilter::default()
    };
    assert!(!wrong_site.matches(&account, Some(&web)));

    let acp_only = AccountListFilter {
        domain: Some(AccountDomain::Acp),
        ..AccountListFilter::default()
    };
    assert!(!acp_only.matches(&account, Some(&web)));

    // web 专属过滤条件对没有网页配置的账号恒不命中。
    assert!(!matching.matches(&account, None));
}

#[test]
fn config_directory_comes_from_metadata_json() {
    let mut account = Account {
        id: "acc-acp".into(),
        domain: AccountDomain::Acp,
        provider: "claude".into(),
        auth_type: AccountAuthType::ConfigDirectory,
        display_name: "Claude Team".into(),
        account_identifier: None,
        avatar_url: None,
        status: AccountStatus::Active,
        last_verified_at: None,
        expires_at: None,
        last_error_code: None,
        last_error_message: None,
        metadata_json: Some(r#"{"config_directory":"~/.claude-team"}"#.into()),
        created_at: "2026-11-25T00:00:00Z".into(),
        updated_at: "2026-11-25T00:00:00Z".into(),
    };
    assert_eq!(
        account.config_directory_stored_path().as_deref(),
        Some("~/.claude-team")
    );

    account.metadata_json = Some("not json".into());
    assert_eq!(account.config_directory_stored_path(), None);

    account.metadata_json = Some(r#"{"config_dir":"@config/agent"}"#.into());
    assert_eq!(
        account.config_directory_stored_path().as_deref(),
        Some("@config/agent")
    );
}

#[test]
fn credential_completeness_follows_auth_type() {
    let mut cookie = AccountCredentialSnapshot::new(AccountAuthType::CookieJar);
    assert!(!cookie.is_complete());
    cookie.cookie_jar = Some(CredentialCookieJar {
        cookies: vec![CredentialCookie {
            name: "session".into(),
            value: "token".into(),
            domain: "chatgpt.com".into(),
            path: None,
            expires_at: None,
            http_only: true,
            secure: true,
        }],
    });
    assert!(cookie.is_complete());

    let mut api_key = AccountCredentialSnapshot::new(AccountAuthType::ApiKey);
    assert!(!api_key.is_complete());
    api_key.api_key = Some("sk-test".into());
    assert!(api_key.is_complete());

    let mut oauth = AccountCredentialSnapshot::new(AccountAuthType::OAuthToken);
    assert!(!oauth.is_complete());
    oauth.oauth = Some(OAuthCredential {
        access_token: "at".into(),
        refresh_token: None,
        expires_at: None,
        scopes: Vec::new(),
    });
    assert!(oauth.is_complete());

    assert!(AccountCredentialSnapshot::new(AccountAuthType::None).is_complete());
    assert!(!cookie.supports_auth_type(AccountAuthType::ApiKey));
}
