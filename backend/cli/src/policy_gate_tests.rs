use asset_core::contracts::{
    seal_policy_token, CliCommandRule, CliPolicyScope, DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES,
};
use asset_core::host::{cli_policy_key_path, load_or_create_cli_policy_key};

use super::*;

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

fn scope(expires_at: Option<i64>) -> CliPolicyScope {
    CliPolicyScope {
        capability_id: "memory.cognition".to_string(),
        allowed_commands: vec![
            CliCommandRule::read(&["conversation", "outline"]),
            CliCommandRule::read(&["conversation", "list"]),
        ],
        max_output_bytes: DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES,
        expires_at_unix_secs: expires_at,
    }
}

#[test]
fn unset_token_allows_normal_cli_invocation_without_touching_key_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert!(enforce_policy_token(None, &args(&["memory", "commit"]), dir.path(), 100).is_ok());
    assert!(!cli_policy_key_path(dir.path()).exists());
}

#[test]
fn valid_sealed_token_allows_normalized_allowlisted_commands_only() {
    let dir = tempfile::tempdir().expect("tempdir");
    let key = load_or_create_cli_policy_key(dir.path()).expect("key");
    let token = seal_policy_token(&scope(Some(1_000)), &key).expect("seal");

    assert!(enforce_policy_token(
        Some(&token),
        &args(&["conversation", "outline", "--session", "s1"]),
        dir.path(),
        900
    )
    .is_ok());
    assert!(enforce_policy_token(
        Some(&token),
        &args(&["--format", "json", "conversation", "outline", "s1"]),
        dir.path(),
        900
    )
    .is_ok());

    let denied = enforce_policy_token(
        Some(&token),
        &args(&["memory", "commit", "--project", "p"]),
        dir.path(),
        900,
    )
    .expect_err("disallowed command");
    assert_eq!(denied.code, "POLICY_DENIED");

    let db_override = enforce_policy_token(
        Some(&token),
        &args(&["--db", "/tmp/evil.db", "conversation", "list", "--no-sync"]),
        dir.path(),
        900,
    )
    .expect_err("db override");
    assert_eq!(db_override.code, "POLICY_DENIED");

    let sync_denied = enforce_policy_token(
        Some(&token),
        &args(&["conversation", "list"]),
        dir.path(),
        900,
    )
    .expect_err("list without --no-sync denied");
    assert_eq!(sync_denied.code, "POLICY_DENIED");

    let expired = enforce_policy_token(
        Some(&token),
        &args(&["conversation", "list", "--no-sync"]),
        dir.path(),
        1_001,
    )
    .expect_err("expired");
    assert_eq!(expired.code, "POLICY_DENIED");
}

#[test]
fn missing_key_empty_and_tampered_tokens_fail_closed_without_creating_key() {
    let empty_dir = tempfile::tempdir().expect("empty dir");
    let missing = enforce_policy_token(
        Some("aiwc_v1.e30.00"),
        &args(&["conversation", "list"]),
        empty_dir.path(),
        100,
    )
    .expect_err("missing key");
    assert_eq!(missing.code, "POLICY_DENIED");
    assert!(!cli_policy_key_path(empty_dir.path()).exists());

    let key_dir = tempfile::tempdir().expect("key dir");
    let key = load_or_create_cli_policy_key(key_dir.path()).expect("key");
    let token = seal_policy_token(&scope(Some(1_000)), &key).expect("seal");
    let tampered = format!("{token}0");

    assert_eq!(
        enforce_policy_token(
            Some(""),
            &args(&["conversation", "list"]),
            key_dir.path(),
            100
        )
        .expect_err("empty")
        .code,
        "POLICY_DENIED"
    );
    assert_eq!(
        enforce_policy_token(
            Some(&tampered),
            &args(&["conversation", "list"]),
            key_dir.path(),
            100
        )
        .expect_err("tampered")
        .code,
        "POLICY_DENIED"
    );
}
