use super::*;

#[test]
fn release_meta_deserializes_nested_json_objects_for_legacy_rows() {
    let raw = serde_json::json!({
        "core_compatibility": ">=0.5.2, <1.0.0",
        "changelog_markdown": "## 1.5.13",
        "breaking_change": 0,
        "runtime_protocol": "stdio-ndjson-v1",
        "record_kind": "session",
        "package_manifest_file": "conversation-adapter-package.json",
        "adapter_manifest_file": "conversation-adapter.json",
        "adapter_manifest_json": { "id": "codex", "version": "1.5.13" },
        "source_json": {
            "type": "github",
            "url": "https://github.com/util6/assetiweave/tree/main/builtin-assets/adapters/codex",
            "branch": null,
            "path": null
        },
        "etag": "W/\"abc\""
    })
    .to_string();

    let meta: ConversationAdapterReleaseMeta =
        serde_json::from_str(&raw).expect("nested JSON objects must deserialize");

    assert!(!meta.breaking_change);
    let manifest: serde_json::Value = serde_json::from_str(
        meta.adapter_manifest_json
            .as_deref()
            .expect("adapter_manifest_json must be preserved"),
    )
    .expect("adapter_manifest_json must be valid JSON string");
    assert_eq!(manifest["id"], "codex");

    let source: serde_json::Value = serde_json::from_str(
        meta.source_json
            .as_deref()
            .expect("source_json must be preserved"),
    )
    .expect("source_json must be valid JSON string");
    assert_eq!(source["type"], "github");
    assert_eq!(meta.etag.as_deref(), Some("W/\"abc\""));
}

#[test]
fn release_meta_deserializes_stringified_json_fields() {
    let raw = serde_json::json!({
        "core_compatibility": ">=0.7.0, <1.0.0",
        "changelog_markdown": "## 2.0.0",
        "breaking_change": true,
        "runtime_protocol": "embedded-js",
        "record_kind": "session",
        "package_manifest_file": "conversation-adapter-package.json",
        "adapter_manifest_file": "conversation-adapter.json",
        "adapter_manifest_json": "{\"id\":\"codex\"}",
        "source_json": "{\"type\":\"github\",\"url\":\"https://example.com\"}"
    })
    .to_string();

    let meta: ConversationAdapterReleaseMeta =
        serde_json::from_str(&raw).expect("stringified JSON fields must deserialize");

    assert!(meta.breaking_change);
    assert_eq!(
        meta.adapter_manifest_json.as_deref(),
        Some("{\"id\":\"codex\"}")
    );
    assert_eq!(
        meta.source_json.as_deref(),
        Some("{\"type\":\"github\",\"url\":\"https://example.com\"}")
    );
}

#[test]
fn release_meta_deserializes_null_and_omitted_optional_json_fields() {
    let with_nulls = serde_json::json!({
        "core_compatibility": ">=0.7.0, <1.0.0",
        "changelog_markdown": "",
        "breaking_change": false,
        "runtime_protocol": "embedded-js",
        "record_kind": "session",
        "package_manifest_file": "conversation-adapter-package.json",
        "adapter_manifest_file": "conversation-adapter.json",
        "adapter_manifest_json": null,
        "source_json": null
    })
    .to_string();
    let meta_nulls: ConversationAdapterReleaseMeta =
        serde_json::from_str(&with_nulls).expect("explicit nulls must deserialize");
    assert_eq!(meta_nulls.adapter_manifest_json, None);
    assert_eq!(meta_nulls.source_json, None);

    let omitted = serde_json::json!({
        "core_compatibility": ">=0.7.0, <1.0.0",
        "changelog_markdown": "",
        "breaking_change": 0,
        "runtime_protocol": "embedded-js",
        "record_kind": "session",
        "package_manifest_file": "conversation-adapter-package.json",
        "adapter_manifest_file": "conversation-adapter.json"
    })
    .to_string();
    let meta_omitted: ConversationAdapterReleaseMeta =
        serde_json::from_str(&omitted).expect("omitted fields must deserialize");
    assert_eq!(meta_omitted.adapter_manifest_json, None);
    assert_eq!(meta_omitted.source_json, None);
}
