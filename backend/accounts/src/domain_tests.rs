use super::*;

#[test]
fn account_auth_type_serializes_to_the_same_wire_value_as_storage() {
    // 守卫：serde 线上取值必须与 `as_str()`（数据库落盘 + 前端 TS 约定）逐字一致。
    // 之前 `OAuthToken` 因 `rename_all = "snake_case"` 序列化为 `o_auth_token`，
    // 而落盘/TS 是 `oauth_token`，这里逐 variant 卡死，防止再次分叉。
    for auth_type in AccountAuthType::ALL {
        let wire = serde_json::to_value(auth_type).unwrap();
        assert_eq!(
            wire,
            serde_json::json!(auth_type.as_str()),
            "serde wire value for {auth_type:?} must equal as_str()"
        );
        let round_tripped: AccountAuthType = serde_json::from_value(wire).unwrap();
        assert_eq!(round_tripped, *auth_type);
        assert_eq!(AccountAuthType::parse(auth_type.as_str()), Some(*auth_type));
    }
}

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
    assert_eq!(provider_for_site_id("doubao-web"), "doubao");
    assert_eq!(provider_for_site_id("claude-web"), "claude");
    assert_eq!(provider_for_site_id("my-custom-site"), "my-custom-site");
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
            same_site: None,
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

#[test]
fn credential_cookie_preserves_same_site_and_stays_backwards_compatible() {
    let legacy_json = r#"{"name":"sid","value":"v1","domain":"chatgpt.com","path":"/","http_only":true,"secure":true}"#;
    let legacy: CredentialCookie = serde_json::from_str(legacy_json).unwrap();
    assert_eq!(legacy.same_site, None);
    let legacy_serialized = serde_json::to_string(&legacy).unwrap();
    assert!(!legacy_serialized.contains("same_site"));

    let with_same_site_json = r#"{"name":"sid","value":"v1","domain":"chatgpt.com","same_site":"Lax","http_only":true,"secure":true}"#;
    let parsed: CredentialCookie = serde_json::from_str(with_same_site_json).unwrap();
    assert_eq!(parsed.same_site.as_deref(), Some("Lax"));

    let camel_json = r#"{"name":"sid","value":"v1","domain":"chatgpt.com","sameSite":"None","http_only":true,"secure":true}"#;
    let camel: CredentialCookie = serde_json::from_str(camel_json).unwrap();
    assert_eq!(camel.same_site.as_deref(), Some("None"));
}
