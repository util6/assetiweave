use super::*;
use crate::adapters::adapter_path::{
    validate_conversation_adapter_entry_path, ConversationAdapterEntryPathError,
};

#[test]
fn conversation_adapter_entry_path_policy_rejects_rooted_and_parent_paths() {
    assert_eq!(
        validate_conversation_adapter_entry_path("bin/adapter.js"),
        Ok(())
    );
    assert_eq!(
        validate_conversation_adapter_entry_path(" ./bin/adapter.js "),
        Ok(())
    );
    assert_eq!(
        validate_conversation_adapter_entry_path("../adapter.js"),
        Err(ConversationAdapterEntryPathError::ParentTraversal)
    );
    assert_eq!(
        validate_conversation_adapter_entry_path("nested\\..\\adapter.js"),
        Err(ConversationAdapterEntryPathError::ParentTraversal)
    );
    for rooted_path in [
        "/adapter.js",
        "\\adapter.js",
        "C:\\adapter.js",
        "C:adapter.js",
    ] {
        assert_eq!(
            validate_conversation_adapter_entry_path(rooted_path),
            Err(ConversationAdapterEntryPathError::Rooted),
            "expected rooted path to be rejected: {rooted_path}"
        );
    }
}

#[test]
fn conversation_id_fragment_extracts_hashes_and_supports_legacy_ids() {
    assert_eq!(
        conversation_id_fragment(
            "conversation-session-ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef0123456789"
        ),
        "abcdef01"
    );
    assert_eq!(
        conversation_id_fragment(
            "conversation-part-1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef-answer"
        ),
        "12345678"
    );
    assert_eq!(conversation_id_fragment("  Legacy-Session  "), "legacy-s");
    assert_eq!(
        conversation_id_fragment("conversation-session-abcdef1234567890abcdef1234567890"),
        "abcdef12"
    );
    assert_eq!(conversation_id_fragment("   "), "");
}

#[test]
fn conversation_id_search_term_only_accepts_display_fragments_or_full_hash_ids() {
    assert_eq!(
        conversation_id_search_term("ABCDEF01"),
        Some("abcdef01".to_string())
    );
    assert_eq!(conversation_id_search_term("cafe"), None);
    assert_eq!(conversation_id_search_term("dead"), None);
    assert_eq!(conversation_id_search_term("deadbee"), None);
    assert_eq!(
        conversation_id_search_term("abcdef123456"),
        Some("abcdef123456".to_string())
    );
    assert_eq!(
        conversation_id_search_term(&"a".repeat(32)),
        Some("a".repeat(32))
    );
    assert_eq!(conversation_id_search_term(&"a".repeat(33)), None);
    assert_eq!(conversation_id_search_term("session title"), None);
    assert_eq!(
        conversation_id_search_term(
            "conversation-session-abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"
        ),
        Some(
            "conversation-session-abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"
                .to_string()
        )
    );
    assert_eq!(
        conversation_id_search_term(
            "unrelated-abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"
        ),
        None
    );
}

#[test]
fn sanitize_sync_error_message_masks_unix_user_paths() {
    let raw = "Error reading /Users/bob/project/data.json: timed out";
    let sanitized = sanitize_sync_error_message(raw, &[]);
    assert_eq!(sanitized, "Error reading ~/project/data.json: timed out");

    let raw_linux = "Error reading /home/alice/project/data.json: process exit 1";
    let sanitized_linux = sanitize_sync_error_message(raw_linux, &[]);
    assert_eq!(
        sanitized_linux,
        "Error reading ~/project/data.json: process exit 1"
    );

    // Test explicit home_paths matching
    let raw_custom = "Failed in /data/custom_home/workspace/file.rs";
    let sanitized_custom = sanitize_sync_error_message(raw_custom, &["/data/custom_home"]);
    assert_eq!(sanitized_custom, "Failed in ~/workspace/file.rs");

    // Test multiple explicit home paths
    let raw_multi = "Path1: /var/home1/a, Path2: /var/home2/b";
    let sanitized_multi = sanitize_sync_error_message(raw_multi, &["/var/home1", "/var/home2"]);
    assert_eq!(sanitized_multi, "Path1: ~/a, Path2: ~/b");

    // Test empty/whitespace home path ignored when string doesn't match
    let raw_ignored = "No change in /opt/app/dir";
    let sanitized_ignored = sanitize_sync_error_message(raw_ignored, &["", "   "]);
    assert_eq!(sanitized_ignored, "No change in /opt/app/dir");

    // Preserves legacy behavior: home paths with whitespace are matched exactly without silent trimming
    let raw_spaced = "Error reading  /data/spaced home /project/data.json";
    let sanitized_spaced = sanitize_sync_error_message(raw_spaced, &[" /data/spaced home "]);
    assert_eq!(sanitized_spaced, "Error reading ~/project/data.json");

    // An untrimmed home path does not accidentally match an unspaced path
    let raw_unspaced = "Error reading /data/spaced home/project/data.json";
    let sanitized_unspaced = sanitize_sync_error_message(raw_unspaced, &[" /data/spaced home "]);
    assert_eq!(
        sanitized_unspaced,
        "Error reading /data/spaced home/project/data.json"
    );

    // Empty home path does not replace anything
    let raw_empty = "No change in /custom/dir";
    let sanitized_empty = sanitize_sync_error_message(raw_empty, &[""]);
    assert_eq!(sanitized_empty, "No change in /custom/dir");
}

fn card_kind_definition_json(extra: serde_json::Value) -> serde_json::Value {
    let mut value = serde_json::json!({
        "id": "codex.plan",
        "semantic_role": "plan",
        "label": "Plan",
        "default_renderer": "accordion",
        "allowed_renderers": ["accordion", "markdown"]
    });
    for (key, extra) in extra.as_object().expect("object extras") {
        value[key] = extra.clone();
    }
    value
}

#[test]
fn conversation_card_kind_labels_resolve_by_locale_with_label_fallback() {
    let definition: ConversationCardKindDefinition =
        serde_json::from_value(card_kind_definition_json(serde_json::json!({
            "labels": {
                "zh": "计划",
                "en": "Plan"
            }
        })))
        .expect("card kind definition with localized labels");

    assert_eq!(definition.label_for("zh"), "计划");
    assert_eq!(definition.label_for("zh-CN"), "计划");
    assert_eq!(definition.label_for("en"), "Plan");
    assert_eq!(definition.label_for("en_US"), "Plan");
    // 未声明的语言一律回退到清单里的单一 `label`，不做任何猜测。
    assert_eq!(definition.label_for("ja"), "Plan");
}

#[test]
fn conversation_card_kind_labels_are_optional_and_keep_deny_unknown_fields() {
    let legacy: ConversationCardKindDefinition =
        serde_json::from_value(card_kind_definition_json(serde_json::json!({})))
            .expect("card kind definition without labels");
    assert!(legacy.labels.is_none());
    assert_eq!(legacy.label_for("zh"), "Plan");

    // 只补一种语言时，另一种语言仍回退到 `label`。
    let partially_localized: ConversationCardKindDefinition = serde_json::from_value(
        card_kind_definition_json(serde_json::json!({ "labels": { "zh": "环境探查" } })),
    )
    .expect("card kind definition with one locale");
    assert_eq!(partially_localized.label_for("zh"), "环境探查");
    assert_eq!(partially_localized.label_for("en"), "Plan");

    // 空白标签不等于已声明：仍回退到 `label`。
    let blank: ConversationCardKindDefinition = serde_json::from_value(card_kind_definition_json(
        serde_json::json!({ "labels": { "zh": "   " } }),
    ))
    .expect("card kind definition with blank locale");
    assert_eq!(blank.label_for("zh"), "Plan");

    // 清单根层的未知字段仍被拒绝。
    let error = serde_json::from_value::<ConversationCardKindDefinition>(
        card_kind_definition_json(serde_json::json!({ "unexpectedField": true })),
    )
    .expect_err("unknown manifest field must be rejected");
    assert!(error.to_string().contains("unknown field"), "{error}");
}
