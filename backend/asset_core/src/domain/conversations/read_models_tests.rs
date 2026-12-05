use super::*;

fn filter(value: serde_json::Value) -> ConversationExportContentFilter {
    serde_json::from_value(value).expect("deserialize export content filter")
}

#[test]
fn export_content_filter_defaults_to_empty_mapping_with_every_node_visible() {
    let default_filter = ConversationExportContentFilter::default();

    // 缺省不预填任何固定骨架键：未显式置 `false` 即视为可见。
    assert_eq!(
        serde_json::to_value(&default_filter).expect("serialize default filter"),
        serde_json::json!({})
    );
    for (node_type, semantic_role) in [
        ("prompt", None),
        ("antigravity.answer", Some("answer")),
        ("antigravity.plan", Some("plan")),
        ("codex.mcp", Some("mcp")),
        ("opencode.file-change", Some("file-change")),
        ("legacy-unknown-card", None),
    ] {
        assert!(
            default_filter.is_visible_node(node_type, semantic_role),
            "default filter must keep {node_type} visible"
        );
    }
}

#[test]
fn export_content_filter_prefers_node_type_over_normalized_semantic_role() {
    // node_type 精确键优先：即使聚合角色被隐藏，显式可见的 node_type 仍然可见。
    let node_type_wins = filter(serde_json::json!({
        "opencode.file-change": true,
        "file-change": false
    }));
    assert!(node_type_wins.is_visible_node("opencode.file-change", Some("file-change")));

    // 聚合角色键其次：未命中 node_type 时按语义角色隐藏。
    let role_hides = filter(serde_json::json!({ "file-change": false }));
    assert!(!role_hides.is_visible_node("antigravity.edit", Some("file-change")));
    assert!(!role_hides.is_visible_node("antigravity.edit", Some("File_Change")));

    // 归一化只做小写与 `_`→`-`，不做其它猜测。
    let underscore_role = filter(serde_json::json!({ "subagent": false }));
    assert!(!underscore_role.is_visible_node("codex.subagent-step", Some("subagent")));
    assert!(underscore_role.is_visible_node("codex.subagent-step", Some("sub-agent")));
}

#[test]
fn export_content_filter_falls_back_to_visible_without_any_matching_key() {
    let filter = filter(serde_json::json!({ "plan": false }));

    // 既无 node_type 精确键、也无归一化角色命中时默认可见。
    assert!(filter.is_visible_node("codex.plan", None));
    assert!(filter.is_visible_node("codex.mcp", Some("mcp")));
    assert!(filter.is_visible_node("codex.plan", Some("   ")));
}

#[test]
fn export_content_filter_hides_legacy_answer_only_when_explicitly_disabled() {
    let filter = filter(serde_json::json!({ "answer": false }));

    assert!(!filter.is_visible_node("chatgpt-web.answer", Some("answer")));
    assert!(!filter.is_visible_node("answer", None));
    assert!(filter.is_visible_node("chatgpt-web.answer", Some("ambient")));
}
