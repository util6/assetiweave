use super::*;
use crate::backend::domain::AccountAuthType;

#[test]
fn parses_all_v2_ndjson_events_and_redacts_credential_debug_output() {
    let id_line = r#"{"type":"identity","account_identifier":"alice@example.com","display_name":"Alice","avatar_url":"https://example.com/a.png","expires_at":"2026-12-31T00:00:00Z"}"#;
    let creds_line = r#"{"type":"credentials_updated","cookies":[{"name":"sid","value":"super-secret-token-value","domain":"example.com","path":"/","http_only":true,"secure":true,"same_site":"None"}],"user_agent":"Mozilla/5.0","extra":{"accessToken":"secret-jwt"}}"#;
    let interactive_line = r#"{"type":"need_interactive","reason":"challenge","target_url":"https://example.com/chat","message":"Cloudflare Turnstile"}"#;
    let progress_line =
        r#"{"type":"progress","stage":"harvest","message":"Fetching","current":3,"total":10}"#;
    let result_line = r#"{"type":"result","status":"ok","sessions":[],"cursor":{"since":"2026-11-25T00:00:00Z"}}"#;

    assert!(matches!(
        parse_web_plugin_v2_event_line(id_line).unwrap(),
        WebPluginV2Event::Identity(WebPluginIdentityEvent {
            account_identifier: Some(ref email),
            ..
        }) if email == "alice@example.com"
    ));

    let creds_event = parse_web_plugin_v2_event_line(creds_line).unwrap();
    let debug_str = format!("{creds_event:?}");
    assert!(!debug_str.contains("super-secret-token-value"));
    assert!(!debug_str.contains("secret-jwt"));
    assert!(debug_str.contains("cookie_count: 1"));
    assert!(matches!(
        &creds_event,
        WebPluginV2Event::CredentialsUpdated(c) if c.cookies[0].same_site.as_deref() == Some("None")
    ));

    assert!(matches!(
        parse_web_plugin_v2_event_line(interactive_line).unwrap(),
        WebPluginV2Event::NeedInteractive(WebPluginNeedInteractiveEvent {
            reason: WebPluginInteractiveReason::Challenge,
            ..
        })
    ));
    assert!(matches!(
        parse_web_plugin_v2_event_line(progress_line).unwrap(),
        WebPluginV2Event::Progress(WebPluginProgressEvent {
            current: Some(3),
            total: Some(10),
            ..
        })
    ));
    assert!(matches!(
        parse_web_plugin_v2_event_line(result_line).unwrap(),
        WebPluginV2Event::Result(WebPluginResultEvent {
            status: WebPluginResultStatus::Ok,
            ..
        })
    ));
}

#[test]
fn credentials_input_debug_redacts_secrets() {
    let mut snapshot = AccountCredentialSnapshot::new(AccountAuthType::CookieJar);
    snapshot.cookie_jar = Some(crate::backend::domain::CredentialCookieJar {
        cookies: vec![CredentialCookie {
            name: "session".to_string(),
            value: "raw-cookie-secret-999".to_string(),
            domain: "chatgpt.com".to_string(),
            path: Some("/".to_string()),
            expires_at: None,
            http_only: true,
            secure: true,
            same_site: Some("Strict".to_string()),
        }],
    });
    let input = WebPluginCredentialsInput::from_snapshot(&snapshot);
    let rendered = format!("{input:?}");
    assert!(!rendered.contains("raw-cookie-secret-999"));
    assert!(rendered.contains("cookie_count: 1"));
}
