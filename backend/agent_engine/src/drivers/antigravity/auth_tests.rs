use std::fs;

use agent_contracts::{ProviderInstanceId, StorageLayout};
use chrono::TimeZone as _;

use super::{
    super::{
        auth_url::AntigravityRedirectKind,
        profile::{prepare_profile, AntigravityProfile},
        storage::resolve_instance_directories,
    },
    *,
};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 26, 12, 0, 0)
        .single()
        .expect("time")
}

fn loopback_url(state: &str) -> String {
    format!(
        "https://accounts.google.com/o/oauth2/v2/auth?response_type=code&state={state}&redirect_uri=http%3A%2F%2F127.0.0.1%3A53000%2F"
    )
}

#[test]
fn sign_in_flow_walks_from_start_to_success() {
    let controller = AntigravityAuthController::new();
    let started = controller.start("client-a", now(), true).expect("start");
    assert_eq!(started.phase, AntigravityAuthPhase::Starting);
    let flow_id = started.flow_id.clone().expect("flow id");
    assert_eq!(started.expires_at, Some(now() + ANTIGRAVITY_AUTH_FLOW_TTL));

    let waiting = controller
        .accept_authorization_url(&loopback_url("state-1"), AntigravityRedirectKind::Loopback)
        .expect("url");
    assert_eq!(waiting.phase, AntigravityAuthPhase::Waiting);
    assert_eq!(
        waiting.authorization_url.as_deref(),
        Some(loopback_url("state-1").as_str())
    );
    assert!(!waiting.code_login);

    let callback = controller
        .complete_callback(
            "client-a",
            &flow_id,
            "http://127.0.0.1:53000/?state=state-1&code=abc",
            now(),
        )
        .expect("callback");
    assert_eq!(
        callback.as_str(),
        "http://127.0.0.1:53000/?state=state-1&code=abc"
    );
    assert_eq!(
        controller.state_for("client-a").phase,
        AntigravityAuthPhase::Verifying
    );

    let success = controller.finish_success();
    assert!(success.is_succeeded());
    assert_eq!(success.authorization_url, None);
    assert_eq!(
        controller.state_for("client-a").message.as_deref(),
        Some("Signed in with Google.")
    );
}

#[test]
fn another_client_only_sees_a_busy_hint() {
    let controller = AntigravityAuthController::new();
    let started = controller.start("client-a", now(), true).expect("start");
    let flow_id = started.flow_id.clone().expect("flow id");
    controller
        .accept_authorization_url(&loopback_url("state-1"), AntigravityRedirectKind::Loopback)
        .expect("url");

    let visible = controller.state_for("client-b");
    assert_eq!(visible.phase, AntigravityAuthPhase::Waiting);
    assert_eq!(visible.authorization_url, None);
    assert_eq!(visible.flow_id, None);
    assert_eq!(
        visible.message.as_deref(),
        Some("Sign-in is in progress in another client.")
    );

    controller
        .complete_callback(
            "client-b",
            &flow_id,
            "http://127.0.0.1:53000/?state=state-1&code=abc",
            now(),
        )
        .expect_err("other client cannot complete");
}

#[test]
fn concurrent_start_from_another_client_is_rejected() {
    let controller = AntigravityAuthController::new();
    let first = controller.start("client-a", now(), true).expect("start");
    let same = controller
        .start("client-a", now(), true)
        .expect("same owner");
    assert_eq!(first, same);
    let error = controller.start("client-b", now(), true).expect_err("busy");
    assert!(format!("{error}").contains("already in progress"));
}

#[test]
fn expired_flow_rejects_completion_and_reports_failure() {
    let controller = AntigravityAuthController::new();
    let started = controller.start("client-a", now(), true).expect("start");
    let flow_id = started.flow_id.expect("flow id");
    let later = now() + ANTIGRAVITY_AUTH_FLOW_TTL + Duration::seconds(1);
    let error = controller
        .complete_callback(
            "client-a",
            &flow_id,
            "http://127.0.0.1:53000/?state=state-1&code=abc",
            later,
        )
        .expect_err("expired");
    assert!(format!("{error}").contains("expired"));
    assert_eq!(
        controller.state_for("client-a").phase,
        AntigravityAuthPhase::Failed
    );
}

#[test]
fn code_login_accepts_the_pasted_code() {
    let controller = AntigravityAuthController::new();
    let started = controller.start("client-a", now(), true).expect("start");
    let flow_id = started.flow_id.expect("flow id");
    let code_url = "https://accounts.google.com/o/oauth2/auth?response_type=code&state=state-2&redirect_uri=https%3A%2F%2Fantigravity.google%2Foauth-callback";
    controller
        .accept_authorization_url(code_url, AntigravityRedirectKind::Code)
        .expect("code url");
    let value = controller
        .respond_code("client-a", &flow_id, "4/abc-DEF", now())
        .expect("code");
    assert_eq!(value, "4/abc-DEF");
    assert_eq!(
        controller.state_for("client-a").phase,
        AntigravityAuthPhase::Verifying
    );

    let second = AntigravityAuthController::new();
    let started = second.start("client-a", now(), true).expect("start");
    let flow_id = started.flow_id.expect("flow id");
    second
        .accept_authorization_url(&loopback_url("state-3"), AntigravityRedirectKind::Loopback)
        .expect("url");
    second
        .respond_code("client-a", &flow_id, "4/abc", now())
        .expect_err("loopback flow needs a redirect URL");
}

#[test]
fn cancel_clears_the_flow_and_records_the_reason() {
    let controller = AntigravityAuthController::new();
    let started = controller.start("client-a", now(), true).expect("start");
    let flow_id = started.flow_id.expect("flow id");
    let cancelled = controller
        .cancel("client-a", &flow_id, now())
        .expect("cancel");
    assert_eq!(cancelled.phase, AntigravityAuthPhase::Cancelled);
    assert_eq!(
        cancelled.message.as_deref(),
        Some("Google sign-in was cancelled.")
    );
    controller.start("client-a", now(), true).expect("restart");
}

#[test]
fn non_human_logout_is_rejected() {
    assert!(authorize_sign_out(AntigravityCommandOrigin::Human).is_ok());
    for origin in [
        AntigravityCommandOrigin::Agent,
        AntigravityCommandOrigin::BackgroundTask,
    ] {
        let error = authorize_sign_out(origin).expect_err("rejected");
        assert!(format!("{error}").contains("user-initiated"));
    }
}

#[test]
fn native_logout_prompt_is_only_the_exact_bare_command() {
    assert!(is_native_logout_prompt("/logout", false));
    assert!(is_native_logout_prompt("  /logout\n", false));
    assert!(!is_native_logout_prompt("/logout", true));
    assert!(!is_native_logout_prompt("please run /logout", false));
    assert!(guard_native_prompt(AntigravityCommandOrigin::Human, "/logout", false).is_ok());
    assert!(guard_native_prompt(AntigravityCommandOrigin::Agent, "/logout", false).is_err());
    assert!(guard_native_prompt(AntigravityCommandOrigin::Agent, "explain /logout", false).is_ok());
    assert!(guard_native_prompt(AntigravityCommandOrigin::Human, "/logout", true).is_ok());
}

fn profile(root: &std::path::Path) -> AntigravityProfile {
    let dirs = resolve_instance_directories(
        root,
        &root.join("accounts"),
        &root.join("native"),
        &ProviderInstanceId::parse("lifecycle").expect("id"),
        StorageLayout::AuthOverlay,
    )
    .expect("dirs");
    prepare_profile(
        &dirs,
        &super::super::config::AntigravityAuthConfig::personal(),
        super::super::platform::AntigravityPlatform::MacOs,
    )
    .expect("profile")
}

#[test]
fn disable_keeps_the_saved_sign_in() {
    let root = tempfile::tempdir().expect("tempdir");
    let profile = profile(root.path());
    fs::write(&profile.token_path, "token").expect("token");
    let outcome = disable_instance(|| 2);
    assert_eq!(outcome.stopped_sessions, 2);
    assert!(outcome.credentials_retained);
    assert!(outcome.removed_sign_in_files.is_empty());
    assert!(profile.token_path.exists());
}

#[test]
fn sign_out_stops_sessions_and_removes_only_sign_in_files() {
    let root = tempfile::tempdir().expect("tempdir");
    let profile = profile(root.path());
    fs::write(&profile.token_path, "token").expect("token");
    fs::write(&profile.cli_token_path, "token").expect("cli token");
    let conversations = profile.acp_directory.join("conversations");
    fs::create_dir_all(&conversations).expect("conversations");
    fs::write(conversations.join("thread.db"), "history").expect("history");

    let outcome = sign_out_instance(&profile, || 3).expect("sign out");
    assert_eq!(outcome.stopped_sessions, 3);
    assert!(!outcome.credentials_retained);
    assert_eq!(outcome.removed_sign_in_files.len(), 2);
    assert!(!profile.token_path.exists());
    assert!(conversations.join("thread.db").exists());
}
