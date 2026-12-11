use super::*;

fn adapter(id: &str, enabled: bool, capabilities: &[&str]) -> ConversationAdapter {
    ConversationAdapter {
        id: id.to_string(),
        name: id.to_string(),
        kind: crate::backend::domain::ConversationAdapterKind::External,
        version: "0.1.0".to_string(),
        enabled,
        manifest_path: None,
        executable_path: None,
        content_hash: None,
        trusted_hash: None,
        trust_state: crate::backend::domain::ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: capabilities.iter().map(|value| value.to_string()).collect(),
        input_kinds: vec![crate::backend::domain::ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: "2026-06-23T00:00:00Z".to_string(),
        updated_at: "2026-06-23T00:00:00Z".to_string(),
    }
}

#[test]
fn eligible_scope_excludes_disabled_and_web_record_adapters() {
    let adapters = vec![
        adapter("codex", true, &["read_session"]),
        adapter("claude-code", false, &["read_session"]),
        adapter("qwen-web", true, &["read_session", "web_records"]),
        adapter("chatgpt-web", true, &["read_session"]),
    ];

    assert_eq!(
        eligible_last_sync_adapters(&adapters, None),
        vec!["codex".to_string()],
        "只聚合已启用且非 web 记录的本地 session 适配器"
    );
}

#[test]
fn eligible_scope_narrows_to_the_requested_adapter() {
    let adapters = vec![
        adapter("codex", true, &["read_session"]),
        adapter("claude-code", true, &["read_session"]),
    ];

    assert_eq!(
        eligible_last_sync_adapters(&adapters, Some("claude-code")),
        vec!["claude-code".to_string()]
    );
    assert!(
        eligible_last_sync_adapters(&adapters, Some("qwen-web")).is_empty(),
        "作用域外的适配器（含 web 记录）不参与聚合"
    );
}

#[test]
fn empty_scope_never_reads_the_cursor_table() {
    assert!(eligible_last_sync_adapters(&[], None).is_empty());
    assert!(eligible_last_sync_adapters(&[adapter("qwen-web", true, &[])], None).is_empty());
}
