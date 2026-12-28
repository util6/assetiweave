use asset_core::contracts::{CliCommandRule, CliPolicyScope, DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES};
use conversations::{
    upsert_conversation_adapter_sqlx, upsert_conversation_stream_sqlx, ConversationAdapter,
    ConversationAdapterKind, ConversationAdapterTrustState, ConversationPartKind,
    ConversationPartRole, ConversationSourceKind, ConversationStream, NormalizedConversationPart,
    NormalizedConversationSession, NormalizedConversationTurn,
};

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

    let convs = execute_in_process_cli_at(
        &ctx,
        &scope,
        &args(&["--format", "json", "conversation", "list", "--no-sync"]),
        900,
    )
    .await
    .expect("conversation list --no-sync allowed");
    assert_eq!(convs.output, r#"{"ok":true,"data":[]}"#);
    assert!(!convs.truncated);

    let denied_sync_list =
        execute_in_process_cli_at(&ctx, &scope, &args(&["conversation", "list"]), 900)
            .await
            .expect_err("conversation list without --no-sync must be denied");
    assert_eq!(denied_sync_list.code(), "POLICY_DENIED");

    let skills = execute_in_process_cli_at(&ctx, &scope, &args(&["skill", "list"]), 900)
        .await
        .expect("skill list allowed");
    assert_eq!(skills.output, r#"{"ok":true,"data":[]}"#);

    let denied_write = execute_in_process_cli_at(&ctx, &scope, &args(&["memory", "commit"]), 900)
        .await
        .expect_err("write must be denied");
    assert_eq!(denied_write.code(), "POLICY_DENIED");

    let denied_block = execute_in_process_cli_at(
        &ctx,
        &scope,
        &args(&["conversation", "block", "get", "b1"]),
        900,
    )
    .await
    .expect_err("removed block get command must be denied");
    assert_eq!(denied_block.code(), "POLICY_DENIED");

    let denied_unlisted =
        execute_in_process_cli_at(&ctx, &scope, &args(&["conversation", "outline", "s1"]), 900)
            .await
            .expect_err("unlisted command must be denied");
    assert_eq!(denied_unlisted.code(), "POLICY_DENIED");

    let expired = execute_in_process_cli_at(
        &ctx,
        &scope,
        &args(&["conversation", "list", "--no-sync"]),
        1_001,
    )
    .await
    .expect_err("expired scope must be denied");
    assert_eq!(expired.code(), "POLICY_DENIED");
}

#[tokio::test]
async fn outline_parses_layer_flag_and_card_get_reads_exact_card_id() {
    let port = FakePort::with_ok_responses(Vec::new());
    let (_dir, ctx) = test_ctx(port, serde_json::json!({})).await;
    let pool = ctx.kernel().pool();
    upsert_conversation_adapter_sqlx(
        pool,
        &ConversationAdapter {
            id: "adapter-router".to_string(),
            name: "Router Adapter".to_string(),
            kind: ConversationAdapterKind::External,
            version: "1.0.0".to_string(),
            enabled: true,
            manifest_path: None,
            executable_path: None,
            content_hash: None,
            trusted_hash: None,
            trust_state: ConversationAdapterTrustState::Trusted,
            protocol_version: Some(1),
            capabilities: vec!["read_session".to_string()],
            input_kinds: vec![ConversationSourceKind::Directory],
            card_contract_version: None,
            card_kinds: Vec::new(),
            projection_version: Some(1),
            app_kind: None,
            created_at: "2026-12-01T00:00:00Z".to_string(),
            updated_at: "2026-12-01T00:00:00Z".to_string(),
        },
    )
    .await
    .expect("adapter");
    let stream = ConversationStream {
        id: "stream-router".to_string(),
        adapter_id: "adapter-router".to_string(),
        name: "Router Stream".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "/code/router".to_string(),
        config_json: None,
        created_at: "2026-12-01T00:00:00Z".to_string(),
        updated_at: "2026-12-01T00:00:00Z".to_string(),
    };
    upsert_conversation_stream_sqlx(pool, &stream)
        .await
        .expect("stream");
    conversations::import_conversation_sessions_sqlx(
        pool,
        &stream,
        &[NormalizedConversationSession {
            external_id: "router-s1".to_string(),
            title: Some("Router Session".to_string()),
            project_path: Some("/code/router".to_string()),
            started_at: Some("2026-12-01T01:00:00Z".to_string()),
            updated_at: Some("2026-12-01T01:00:00Z".to_string()),
            source_locator: None,
            source_fingerprint: None,
            turns: vec![NormalizedConversationTurn {
                external_id: Some("router-t1".to_string()),
                turn_index: 0,
                prompt: "Inspect detail layer".to_string(),
                title: None,
                started_at: Some("2026-12-01T01:00:00Z".to_string()),
                ended_at: Some("2026-12-01T01:00:00Z".to_string()),
                model: None,
                parts: vec![NormalizedConversationPart {
                    role: ConversationPartRole::Assistant,
                    kind: ConversationPartKind::Text,
                    text: Some("Exact card payload".to_string()),
                    language: None,
                    command: None,
                    cwd: None,
                    status: None,
                    exit_code: None,
                    command_label: None,
                    source_execution_id: None,
                    content_card: None,
                    metadata_json: None,
                }],
                ..Default::default()
            }],
            execution_origin: None,
            execution_purpose: None,
            user_visible: Some(true),
        }],
        false,
    )
    .await
    .expect("import");
    let sessions = ctx
        .conversations()
        .list_conversation_sessions(ConversationSessionListParams {
            adapter_id: Some("adapter-router".to_string()),
            source_id: Some("stream-router".to_string()),
            query: None,
            limit: Some(5),
            offset: None,
            project_path: None,
            since: None,
            until: None,
            window: None,
            range: None,
            parent_session_id: None,
            order_asc: false,
            model_tag_ids: None,
            skill_ids: None,
        })
        .await
        .expect("list");
    let session_id = sessions[0].session.id.clone();

    let scope = CliPolicyScope {
        capability_id: "memory.cognition".to_string(),
        allowed_commands: vec![
            CliCommandRule::read(&["conversation", "outline"]),
            CliCommandRule::read(&["conversation", "card", "get"]),
        ],
        max_output_bytes: DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES,
        expires_at_unix_secs: None,
    };
    let outline_res = execute_in_process_cli_at(
        &ctx,
        &scope,
        &args(&[
            "conversation",
            "outline",
            "--layer",
            "detail",
            &session_id,
            "--format",
            "json",
        ]),
        900,
    )
    .await
    .expect("outline detail with --layer before positional id");
    let parsed: serde_json::Value = serde_json::from_str(&outline_res.output).expect("json");
    assert_eq!(parsed["ok"], true);
    assert!(parsed["data"].is_object());

    let turns = ctx
        .conversations()
        .list_conversation_turns(conversations::ConversationTurnListParams {
            session_id,
            query: None,
            limit: Some(5),
            offset: None,
        })
        .await
        .expect("turns");
    let card_id = turns[0].parts[0].id.clone();
    let card_res = execute_in_process_cli_at(
        &ctx,
        &scope,
        &args(&["conversation", "card", "get", &card_id]),
        900,
    )
    .await
    .expect("card get by exact card_id");
    let card_json: serde_json::Value = serde_json::from_str(&card_res.output).expect("card json");
    assert_eq!(card_json["ok"], true);
    assert!(card_res.output.contains("Exact card payload"));
}
