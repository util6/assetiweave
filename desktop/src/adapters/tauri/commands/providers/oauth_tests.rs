//! Unit tests for the official OAuth isolated-login command surface (#418).
//!
//! The desktop command handlers need a live `AppState`, so this file targets the pure ADR-0017
//! stage wiring and the two pieces of vendor-facing logic this module owns: which native
//! authorization entry points are evidenced in this repository, and how an authorization URL is
//! recognized in a vendor's output.

use super::*;
use asset_core::tasks::{stages, PipelineDescriptor};

#[test]
fn the_oauth_pipeline_declares_three_distinct_compile_time_stages() {
    assert_ne!(
        stages::ACCOUNT_OAUTH_ISOLATE,
        stages::ACCOUNT_OAUTH_AUTHORIZE
    );
    assert_ne!(stages::ACCOUNT_OAUTH_AUTHORIZE, stages::ACCOUNT_OAUTH_PROBE);

    let pipeline = PipelineDescriptor::builder()
        .stage(
            stages::ACCOUNT_OAUTH_ISOLATE,
            "物化隔离目录并剥离父进程认证变量",
        )
        .stage(
            stages::ACCOUNT_OAUTH_AUTHORIZE,
            "引导原厂官方授权并等待隔离凭证落盘",
        )
        .stage(stages::ACCOUNT_OAUTH_PROBE, "零污染探活回填身份与协议能力")
        .build();
    let ids: Vec<String> = pipeline
        .to_initial_stages()
        .into_iter()
        .map(|stage| stage.id)
        .collect();
    assert_eq!(
        ids,
        vec![
            stages::ACCOUNT_OAUTH_ISOLATE.to_string(),
            stages::ACCOUNT_OAUTH_AUTHORIZE.to_string(),
            stages::ACCOUNT_OAUTH_PROBE.to_string(),
        ]
    );
}

#[test]
fn only_engines_with_an_evidenced_native_login_entry_point_are_launchable() {
    assert_eq!(
        native_login_arguments(&DriverKind::Codex),
        Some(&["login"][..])
    );
    assert_eq!(
        native_login_arguments(&DriverKind::Claude),
        Some(&["login"][..])
    );
    assert_eq!(
        native_login_arguments(&DriverKind::Antigravity),
        Some(&["acp", "--login"][..])
    );
    // No in-repo evidence of a CodeBuddy authorization command: refused rather than guessed.
    assert_eq!(native_login_arguments(&DriverKind::CodeBuddy), None);
    assert_eq!(native_login_arguments(&DriverKind::OpenCode), None);
}

#[test]
fn login_command_arguments_scope_antigravity_to_overlay_and_leave_others_unchanged() {
    let plan_for = |driver: DriverKind| OAuthLoginPlan {
        instance_id: ProviderInstanceId::parse("acct-1").expect("id"),
        config: ProviderInstanceConfig::new(
            ProviderInstanceId::parse("acct-1").expect("id"),
            driver.clone(),
        ),
        driver,
        overlay_dir: PathBuf::from("/tmp/overlay/acct-1"),
        native_home: PathBuf::from("/tmp/native"),
        environment: std::collections::BTreeMap::new(),
    };
    assert_eq!(
        login_command_arguments(&plan_for(DriverKind::Antigravity)),
        Some(vec![
            "acp".to_string(),
            "--login".to_string(),
            "--gemini-dir".to_string(),
            "/tmp/overlay/acct-1".to_string(),
            "--app-data-dir".to_string(),
            "antigravity-acp".to_string(),
        ])
    );
    assert_eq!(
        login_command_arguments(&plan_for(DriverKind::Codex)),
        Some(vec!["login".to_string()])
    );
    assert_eq!(
        login_command_arguments(&plan_for(DriverKind::Claude)),
        Some(vec!["login".to_string()])
    );
    assert_eq!(
        login_command_arguments(&plan_for(DriverKind::OpenCode)),
        None
    );
}

#[test]
fn an_authorization_url_is_read_out_of_a_vendor_line() {
    assert_eq!(
        authorization_url("Open this URL to sign in: https://vendor.example/auth?state=abc"),
        Some("https://vendor.example/auth?state=abc".to_string())
    );
    assert_eq!(
        authorization_url("  https://vendor.example/auth\"trailing"),
        Some("https://vendor.example/auth".to_string())
    );
    assert_eq!(authorization_url("waiting for browser..."), None);
    assert_eq!(authorization_url("http://insecure.example/auth"), None);
    let oversized = format!(
        "https://vendor.example/{}",
        "a".repeat(MAX_AUTHORIZATION_URL_LENGTH)
    );
    assert_eq!(authorization_url(&oversized), None);
}

#[test]
fn the_summary_never_carries_a_credential() {
    let instance_id = ProviderInstanceId::parse("claude-work").expect("id");
    let outcome = agent_providers::OAuthLoginOutcome {
        instance_id: instance_id.clone(),
        authorization_url: Some("https://vendor.example/auth".to_string()),
        credential_path: PathBuf::from("/overlay/.credentials.json"),
        account_identifier: Some("work@example.com".to_string()),
        plan_label: None,
        capabilities_confirmed: true,
    };
    let summary = oauth_summary(&instance_id, outcome.authorization_url.as_deref(), &outcome);
    let rendered = summary.to_string();
    assert!(rendered.contains("work@example.com"));
    assert!(!rendered.contains("accessToken"));
}
