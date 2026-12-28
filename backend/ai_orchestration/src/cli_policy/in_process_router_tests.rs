use asset_core::contracts::{CliCommandRule, CliPolicyScope, DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES};

use super::*;
use crate::test_support::{test_ctx, FakePort};

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn truncate_utf8_safe_never_splits_multibyte_chinese_chars() {
    let sample = "你好世界测试内容".to_string(); // each char is 3 bytes
    let res = truncate_utf8_safe(sample.clone(), 5);
    assert!(res.truncated);
    assert_eq!(res.total_bytes, sample.len());
    assert_eq!(res.output, "你");
    assert_eq!(res.output.len(), 3);

    let untruncated = truncate_utf8_safe(sample.clone(), sample.len());
    assert!(!untruncated.truncated);
    assert_eq!(untruncated.output, sample);
}

#[tokio::test]
async fn allowlisted_read_commands_succeed_and_disallowed_or_expired_fail_closed() {
    let port = FakePort::with_ok_responses(Vec::new());
    let (_dir, ctx) = test_ctx(port, serde_json::json!({})).await;

    let scope = CliPolicyScope {
        capability_id: "memory.cognition".to_string(),
        allowed_commands: vec![
            CliCommandRule::read(&["conversation", "list"]),
            CliCommandRule::read(&["skill", "list"]),
            CliCommandRule::read(&["memory", "recent", "get"]),
        ],
        max_output_bytes: DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES,
        expires_at_unix_secs: Some(1_000),
    };

    let convs = execute_in_process_cli_at(&ctx, &scope, &args(&["conversation", "list"]), 900)
        .await
        .expect("conversation list allowed");
    assert_eq!(convs.output, "[]");
    assert!(!convs.truncated);

    let skills = execute_in_process_cli_at(&ctx, &scope, &args(&["skill", "list"]), 900)
        .await
        .expect("skill list allowed");
    assert_eq!(skills.output, "[]");

    let denied_write = execute_in_process_cli_at(&ctx, &scope, &args(&["memory", "commit"]), 900)
        .await
        .expect_err("write must be denied");
    assert_eq!(denied_write.code(), "POLICY_DENIED");

    let denied_unlisted =
        execute_in_process_cli_at(&ctx, &scope, &args(&["conversation", "outline", "s1"]), 900)
            .await
            .expect_err("unlisted command must be denied");
    assert_eq!(denied_unlisted.code(), "POLICY_DENIED");

    let expired = execute_in_process_cli_at(&ctx, &scope, &args(&["conversation", "list"]), 1_001)
        .await
        .expect_err("expired scope must be denied");
    assert_eq!(expired.code(), "POLICY_DENIED");
}
