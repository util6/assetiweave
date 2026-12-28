use super::*;

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn policy_token_format_accepts_url_safe_tokens_and_rejects_malformed() {
    assert!(is_valid_policy_token_format("aiwc_tok_0123456789abcdef"));
    assert!(!is_valid_policy_token_format("short"));
    assert!(!is_valid_policy_token_format(&"a".repeat(129)));
    assert!(!is_valid_policy_token_format("invalid token with space"));
    assert!(!is_valid_policy_token_format("bad\0token_0123456789"));
}

#[test]
fn command_allowlist_matches_exact_subcommand_prefixes_and_enforces_expiry() {
    let scope = CliPolicyScope {
        capability_id: "memory.cognition".to_string(),
        allowed_commands: vec![
            CliCommandRule::read(&["conversation", "outline"]),
            CliCommandRule::write(&["memory", "state", "set"]),
        ],
        max_output_bytes: DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES,
        expires_at_unix_secs: Some(1_000),
    };

    assert!(is_command_allowed(
        &scope,
        &args(&["conversation", "outline", "--session", "abc"])
    ));
    assert!(is_command_allowed(
        &scope,
        &args(&["memory", "state", "set", "--slug", "demo"])
    ));
    assert!(!is_command_allowed(&scope, &args(&[])));
    assert!(!is_command_allowed(&scope, &args(&["conversation"])));
    assert!(!is_command_allowed(
        &scope,
        &args(&["conversation", "delete", "abc"])
    ));
    assert!(!is_command_allowed(
        &scope,
        &args(&["conversation", "outline", "a\0b"])
    ));

    assert!(is_command_allowed_at(
        &scope,
        &args(&["conversation", "outline"]),
        1_000
    ));
    assert!(!is_command_allowed_at(
        &scope,
        &args(&["conversation", "outline"]),
        1_001
    ));

    let empty_rule_scope = CliPolicyScope {
        capability_id: "bad".to_string(),
        allowed_commands: vec![CliCommandRule {
            prefix: Vec::new(),
            action: CliCommandAction::Read,
        }],
        max_output_bytes: DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES,
        expires_at_unix_secs: None,
    };
    assert!(!is_command_allowed(&empty_rule_scope, &args(&["anything"])));
}
