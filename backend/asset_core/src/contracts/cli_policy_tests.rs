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
            CliCommandRule::read(&["conversation", "list"]),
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
        &args(&["conversation", "list", "--no-sync"])
    ));
    assert!(!is_command_allowed(
        &scope,
        &args(&["conversation", "list"])
    ));
    assert!(!is_command_allowed(
        &scope,
        &args(&["conversation", "list", "--limit", "5"])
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

#[test]
fn sealed_policy_token_roundtrip_and_tamper_rejection() {
    let scope = CliPolicyScope {
        capability_id: "memory.cognition".to_string(),
        allowed_commands: vec![CliCommandRule::read(&["conversation", "outline"])],
        max_output_bytes: 65_536,
        expires_at_unix_secs: Some(1_000),
    };
    let key = [0x42u8; 32];
    let token = seal_policy_token(&scope, &key).expect("seal token");
    assert!(is_sealed_policy_token(&token));

    let verified = verify_sealed_policy_token(&token, &key, 999).expect("verify ok");
    assert_eq!(verified, scope);

    // Expired
    assert!(verify_sealed_policy_token(&token, &key, 1_001).is_err());
    // Wrong key
    assert!(verify_sealed_policy_token(&token, &[0x24u8; 32], 999).is_err());
    // Tampered MAC
    let mut bad_mac = token.clone();
    let replacement = if bad_mac.ends_with('0') { '1' } else { '0' };
    bad_mac.pop();
    bad_mac.push(replacement);
    assert!(verify_sealed_policy_token(&bad_mac, &key, 999).is_err());
    // Tampered payload
    let parts: Vec<&str> = token.split('.').collect();
    assert_eq!(parts.len(), 3);
    let tampered_payload = format!("{}.{}A.{}", parts[0], parts[1], parts[2]);
    assert!(verify_sealed_policy_token(&tampered_payload, &key, 999).is_err());
    // Extra segment
    assert!(verify_sealed_policy_token(&format!("{token}.extra"), &key, 999).is_err());
}

#[test]
fn shell_command_parser_accepts_safe_aiwc_and_blocks_red_team_payloads() {
    assert_eq!(
        parse_and_validate_aiwc_shell_command("aiwc --format json conversation outline 'sess 1'")
            .expect("valid quoted"),
        args(&["conversation", "outline", "sess 1"])
    );
    assert_eq!(
        parse_and_validate_aiwc_shell_command("\"$AIWC_BIN\" conversation list --no-sync --json")
            .expect("valid $AIWC_BIN"),
        args(&["conversation", "list", "--no-sync"])
    );
    let injected_bin = Path::new("/opt/bin/aiwc");
    assert_eq!(
        parse_and_validate_aiwc_shell_command_with_bin(
            "/opt/bin/aiwc -f json conversation search --query \"hello world\"",
            Some(injected_bin),
        )
        .expect("valid exact injected path"),
        args(&["conversation", "search", "--query", "hello world"])
    );
    assert!(parse_and_validate_aiwc_shell_command_with_bin(
        "/tmp/evil/aiwc conversation outline s1",
        Some(injected_bin),
    )
    .is_err());
    assert!(parse_and_validate_aiwc_shell_command("./aiwc conversation outline s1").is_err());

    for bad in [
        "",
        "aiwc conversation list && rm -rf /",
        "aiwc conversation list || id",
        "aiwc conversation list; cat /etc/passwd",
        "aiwc conversation list | head",
        "aiwc conversation list > out.txt",
        "aiwc conversation list < in.txt",
        "aiwc conversation search $(whoami)",
        "aiwc conversation search \"$(whoami)\"",
        "aiwc conversation search `id`",
        "aiwc conversation search \"`id`\"",
        "sh -c \"aiwc conversation list\"",
        "bash -c 'aiwc conversation list'",
        "env aiwc conversation list",
        "sudo aiwc conversation list",
        "aiwc --db /tmp/evil.db conversation list",
        "aiwc --db-path=/tmp/evil.db conversation list",
        "aiwc --home /tmp/evil conversation list",
        "aiwc --config /tmp/evil conversation list",
        "../aiwc conversation list",
        "aiwc conversation list ../secret",
        "aiwc conversation list\nwhoami",
        "aiwc conversation 'unclosed",
        "echo $AIWC_BIN",
        "aiwc",
    ] {
        assert!(
            parse_and_validate_aiwc_shell_command(bad).is_err(),
            "expected shell parser to reject: {bad:?}"
        );
    }
}

#[test]
fn build_path_with_binary_dir_prepends_and_deduplicates() {
    let bin = Path::new("/tmp/test-bin/aiwc");
    let existing = std::env::join_paths(["/usr/bin", "/tmp/test-bin", "/bin"]).expect("join");
    let updated = build_path_with_binary_dir(bin, Some(existing.as_os_str())).expect("updated");
    let parts: Vec<PathBuf> = std::env::split_paths(&updated).collect();
    assert_eq!(
        parts,
        vec![
            PathBuf::from("/tmp/test-bin"),
            PathBuf::from("/usr/bin"),
            PathBuf::from("/bin"),
        ]
    );
}
