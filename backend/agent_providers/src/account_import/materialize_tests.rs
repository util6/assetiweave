use agent_contracts::DriverKind;
use serde_json::json;

use super::*;

fn written(overlay: &Path, driver: DriverKind, secret: &serde_json::Value) -> Vec<PathBuf> {
    materialize_native_credential(&driver, overlay, secret, None).expect("materialize")
}

#[test]
fn codex_gets_a_native_auth_json_with_its_token_bundle() {
    let dir = tempfile::tempdir().expect("temp dir");
    let overlay = dir.path().join("codex");
    let files = written(
        &overlay,
        DriverKind::Codex,
        &json!({
            "access_token":"a","refresh_token":"r","id_token":"i","account_id":"acct"
        }),
    );
    assert_eq!(files, vec![overlay.join("auth.json")]);

    let auth: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&files[0]).expect("read")).expect("json");
    assert_eq!(auth["tokens"]["access_token"], json!("a"));
    assert_eq!(auth["tokens"]["refresh_token"], json!("r"));
    assert_eq!(auth["tokens"]["account_id"], json!("acct"));
    assert!(auth["OPENAI_API_KEY"].is_null());
}

#[test]
fn claude_gets_a_native_credentials_file_with_millisecond_expiry() {
    let dir = tempfile::tempdir().expect("temp dir");
    let overlay = dir.path().join("claude");
    let files = written(
        &overlay,
        DriverKind::Claude,
        &json!({
            "access_token":"a","refresh_token":"r","subscription_type":"max","expires_at":1_900_000_000
        }),
    );
    assert_eq!(files, vec![overlay.join(".credentials.json")]);

    let credential: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&files[0]).expect("read")).expect("json");
    let oauth = &credential["claudeAiOauth"];
    assert_eq!(oauth["accessToken"], json!("a"));
    assert_eq!(oauth["refreshToken"], json!("r"));
    assert_eq!(oauth["expiresAt"], json!(1_900_000_000_000i64));
    assert_eq!(oauth["subscriptionType"], json!("max"));
}

#[test]
fn an_api_key_claude_account_materializes_without_a_native_credential_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let overlay = dir.path().join("claude");
    let files = written(
        &overlay,
        DriverKind::Claude,
        &json!({
            "auth_mode":"api_key",
            "api_key":"sk-relay-key",
            "api_base_url":"https://relay.example.com/anthropic",
            "api_key_field":"ANTHROPIC_AUTH_TOKEN"
        }),
    );
    assert!(
        files.is_empty(),
        "an API-key Claude account authenticates through its instance env overlay, not a file"
    );
    assert!(
        !overlay.join(".credentials.json").exists(),
        "writing an OAuth credential file for an API-key account would claim a grant it lacks"
    );
}

#[test]
fn a_claude_account_with_neither_oauth_nor_api_key_is_refused() {
    let dir = tempfile::tempdir().expect("temp dir");
    let overlay = dir.path().join("claude");
    let error = materialize_native_credential(
        &DriverKind::Claude,
        &overlay,
        &json!({"email":"nobody@example.com","plan_type":"pro"}),
        None,
    )
    .expect_err("must refuse");
    assert!(error.to_string().contains("claude"));
    assert!(!overlay.join(".credentials.json").exists());
}

#[test]
fn antigravity_prefers_the_acp_oauth_client_and_writes_its_auth_mode() {
    let dir = tempfile::tempdir().expect("temp dir");
    let overlay = dir.path().join("antigravity");
    let files = written(
        &overlay,
        DriverKind::Antigravity,
        &json!({
            "client_id":"cid","client_secret":"csecret","refresh_token":"r","project_id":"p"
        }),
    );
    assert!(files.contains(&overlay.join("antigravity-acp/acp_token.json")));
    assert!(files.contains(&overlay.join("antigravity-acp/settings.json")));

    let settings: serde_json::Value = serde_json::from_slice(
        &std::fs::read(overlay.join("antigravity-acp/settings.json")).expect("read"),
    )
    .expect("json");
    assert_eq!(settings["auth"]["type"], json!("oauth-personal"));
}

#[test]
fn antigravity_without_an_oauth_client_falls_back_to_the_cli_token_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let overlay = dir.path().join("antigravity");
    let files = written(
        &overlay,
        DriverKind::Antigravity,
        &json!({
            "access_token":"a",
            "refresh_token":"r",
            "expires_at":1_900_000_000,
            "email":"dev@example.com",
            "id_token":"id-tok"
        }),
    );
    assert!(files.contains(&overlay.join("antigravity-acp/antigravity-oauth-token")));
    assert!(files.contains(&overlay.join("jetski-standalone-oauth-token")));
    assert!(files.contains(&overlay.join("oauth_creds.json")));
    let cli_token: serde_json::Value = serde_json::from_slice(
        &std::fs::read(overlay.join("antigravity-acp/antigravity-oauth-token")).expect("read"),
    )
    .expect("json");
    let token: serde_json::Value = serde_json::from_slice(
        &std::fs::read(overlay.join("jetski-standalone-oauth-token")).expect("read"),
    )
    .expect("json");
    assert_eq!(cli_token["auth_method"], json!("consumer"));
    assert_eq!(cli_token["token"]["token_type"], json!("Bearer"));
    assert_eq!(token["token"]["access_token"], json!("a"));
    assert_eq!(token["token"]["token_type"], json!("Bearer"));
    assert_eq!(token["auth_method"], json!("consumer"));
    assert_eq!(token["id_token_email"], json!("dev@example.com"));
    assert_eq!(token["id_token"], json!("id-tok"));
    assert!(token["token"]["expiry"].is_string());

    let settings: serde_json::Value = serde_json::from_slice(
        &std::fs::read(overlay.join("antigravity-acp/settings.json")).expect("read"),
    )
    .expect("json");
    assert_eq!(settings["auth"]["type"], json!("oauth-personal"));

    let creds: serde_json::Value =
        serde_json::from_slice(&std::fs::read(overlay.join("oauth_creds.json")).expect("read"))
            .expect("json");
    assert_eq!(creds["access_token"], json!("a"));
    assert_eq!(creds["token_type"], json!("Bearer"));
    assert_eq!(creds["expiry_date"], json!(1_900_000_000_000i64));
}

#[test]
fn codebuddy_keeps_its_region_metadata_next_to_the_token() {
    let dir = tempfile::tempdir().expect("temp dir");
    let overlay = dir.path().join("codebuddy");
    let files = materialize_native_credential(
        &DriverKind::CodeBuddy,
        &overlay,
        &json!({"access_token":"a","refresh_token":"r","plan":"pro"}),
        Some("china"),
    )
    .expect("materialize");
    assert_eq!(files, vec![overlay.join("auth.json")]);

    let auth: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&files[0]).expect("read")).expect("json");
    assert_eq!(auth["region"], json!("china"));
    assert_eq!(auth["plan"], json!("pro"));
}

#[test]
fn a_credential_with_no_recognized_material_is_an_error_not_a_silent_no_op() {
    let dir = tempfile::tempdir().expect("temp dir");
    let overlay = dir.path().join("codex");
    let error = materialize_native_credential(&DriverKind::Codex, &overlay, &json!({}), None)
        .expect_err("must refuse");
    assert!(error.to_string().contains("codex"));
    assert!(!overlay.join("auth.json").exists());
}

#[cfg(unix)]
#[test]
fn every_written_credential_is_private_to_the_owner() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().expect("temp dir");
    let overlay = dir.path().join("claude");
    let files = written(&overlay, DriverKind::Claude, &json!({"access_token":"a"}));
    let file_mode = std::fs::metadata(&files[0])
        .expect("meta")
        .permissions()
        .mode();
    assert_eq!(file_mode & 0o777, 0o600, "credential file must be 0600");
    let dir_mode = std::fs::metadata(&overlay)
        .expect("meta")
        .permissions()
        .mode();
    assert_eq!(dir_mode & 0o777, 0o700, "overlay directory must be 0700");
}
