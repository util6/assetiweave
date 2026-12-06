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
fn export_content_filter_falls_back_to_leaf_key_and_visible_default() {
    let plan_filter = filter(serde_json::json!({ "plan": false, "mcp": false }));

    // 未声明 semantic_role 或空白时，回退取去前缀尾段，与前端聚合键保持一致。
    assert!(!plan_filter.is_visible_node("foo.mcp", None));
    assert!(!plan_filter.is_visible_node("codex.plan", None));
    assert!(!plan_filter.is_visible_node("codex.plan", Some("   ")));

    // 显式 semantic_role 优先于卡片名尾段，不会被尾段误关。
    let skill_filter = filter(serde_json::json!({ "skill-content": false }));
    assert!(skill_filter.is_visible_node("codex.skill-content", Some("skill")));
    assert!(!filter(serde_json::json!({ "skill": false }))
        .is_visible_node("codex.skill-content", Some("skill")));
    assert!(!filter(serde_json::json!({ "codex.skill-content": false }))
        .is_visible_node("codex.skill-content", Some("skill")));

    // 兼容历史下划线过滤键。
    let legacy_underscore = filter(serde_json::json!({ "file_change": false }));
    assert!(!legacy_underscore.is_visible_node("antigravity.edit", Some("file-change")));

    // 既无 node_type 精确键、也无聚合键命中时默认可见。
    assert!(plan_filter.is_visible_node("codex.reasoning", Some("reasoning")));
    assert!(plan_filter.is_visible_node("legacy-unknown-card", None));
}

#[test]
fn export_content_filter_hides_legacy_answer_only_when_explicitly_disabled() {
    let filter = filter(serde_json::json!({ "answer": false }));

    assert!(!filter.is_visible_node("chatgpt-web.answer", Some("answer")));
    assert!(!filter.is_visible_node("answer", None));
    assert!(filter.is_visible_node("chatgpt-web.answer", Some("ambient")));
}
