use super::*;
use asset_core::contracts::{CliCommandRule, DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES};

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn issue_verify_expiry_and_revoke_lifecycle() {
    let registry = CliPolicyRegistry::new();
    let scope = CliPolicyScope {
        capability_id: "memory.cognition".to_string(),
        allowed_commands: vec![CliCommandRule::read(&["conversation", "outline"])],
        max_output_bytes: DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES,
        expires_at_unix_secs: Some(500),
    };

    let token = registry.issue(scope.clone());
    assert!(is_valid_policy_token_format(&token));
    assert_eq!(registry.scope_for(&token), Some(scope));

    assert!(registry.verify_at(&token, &args(&["conversation", "outline"]), 500));
    assert!(!registry.verify_at(&token, &args(&["conversation", "outline"]), 501));
    assert!(!registry.verify_at(&token, &args(&["memory", "generate"]), 400));
    assert!(!registry.verify_at("invalid", &args(&["conversation", "outline"]), 400));

    registry.revoke(&token);
    assert!(registry.scope_for(&token).is_none());
    assert!(!registry.verify_at(&token, &args(&["conversation", "outline"]), 400));
}
