use super::*;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "assetiweave-web-plugin-manifest-{tag}-{}",
        uuid::Uuid::new_v4()
    ));
    fs::create_dir_all(&dir).expect("create manifest fixture dir");
    dir
}

fn adapter_with_manifest(id: &str, manifest_path: &Path) -> ConversationAdapter {
    ConversationAdapter {
        id: id.to_string(),
        name: id.to_string(),
        kind: ConversationAdapterKind::External,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: Some(manifest_path.to_string_lossy().to_string()),
        executable_path: None,
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec!["web_records".to_string(), "read_session".to_string()],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: "2026-11-25T00:00:00Z".to_string(),
        updated_at: "2026-11-25T00:00:00Z".to_string(),
    }
}

#[test]
fn resolves_v2_manifest_from_conversation_adapter_json_and_validates_shape() {
    let dir = temp_dir("adapter-json");
    fs::create_dir_all(dir.join("scripts")).unwrap();
    fs::write(dir.join("adapter.js"), "// v1\n").unwrap();
    fs::write(dir.join("scripts").join("plugin.cjs"), "// v2\n").unwrap();
    let manifest_path = dir.join("conversation-adapter.json");
    fs::write(
        &manifest_path,
        serde_json::json!({
            "schema_version": 1,
            "id": "demo-web",
            "name": "Demo Web",
            "version": "1.0.0",
            "protocol_version": 1,
            "command": ["adapter.js"],
            "capabilities": ["probe", "read_session", "web_records", "login", "whoami", "sync"],
            "input_kinds": ["directory"],
            "web_plugin_protocol": 2,
            "site_url": "https://demo.example.com/",
            "target_domains": ["demo.example.com", "auth.demo.example.com"],
            "web_plugin": {
                "protocol": 2,
                "entry": "scripts/plugin.cjs",
                "modes": ["http", "interactive"],
                "capabilities": ["whoami", "sync"]
            }
        })
        .to_string(),
    )
    .unwrap();

    let validated = super::super::super::external_manifest::validate_external_adapter_manifest(
        &manifest_path.to_string_lossy(),
    )
    .expect("v2 manifest should pass validate_external_adapter_manifest");
    assert_eq!(validated.manifest.web_plugin_protocol, Some(2));

    let adapter = adapter_with_manifest("demo-web", &manifest_path);
    let resolved = resolve_web_plugin_v2_manifest(Some(&adapter), None)
        .expect("resolve v2 manifest")
        .expect("v2 manifest should be detected");

    assert_eq!(resolved.plugin_id, "demo-web");
    assert_eq!(resolved.protocol_version, 2);
    assert_eq!(
        resolved.site_url.as_deref(),
        Some("https://demo.example.com/")
    );
    assert_eq!(
        resolved.target_domains,
        vec!["auth.demo.example.com", "demo.example.com"]
    );
    assert!(resolved.supports_capability(WebPluginCapability::Whoami));
    assert!(resolved.supports_capability(WebPluginCapability::Sync));
    assert!(!resolved.supports_capability(WebPluginCapability::Login));
    assert!(resolved.supports_mode(WebPluginMode::Http));
    assert!(!resolved.supports_mode(WebPluginMode::Headless));
    assert!(resolved.supports_mode(WebPluginMode::Interactive));
    assert_eq!(
        resolved.runtime.as_ref().map(|r| r.entry.as_str()),
        Some("scripts/plugin.cjs")
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn legacy_harvester_manifest_without_v2_protocol_returns_none() {
    let dir = temp_dir("legacy");
    fs::write(
        dir.join("harvester.json"),
        serde_json::json!({
            "schema_version": 1,
            "id": "legacy-web",
            "entrypoint": ["scripts/harvest.js"]
        })
        .to_string(),
    )
    .unwrap();

    let resolved = resolve_web_plugin_v2_manifest(None, Some(&dir)).expect("resolve");
    assert!(
        resolved.is_none(),
        "legacy harvester.json without web_plugin_protocol=2 must fall back to harvester.rs"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rejects_parent_traversal_in_web_plugin_entry() {
    let dir = temp_dir("traversal");
    fs::write(dir.join("adapter.js"), "// v1\n").unwrap();
    let manifest_path = dir.join("conversation-adapter.json");
    fs::write(
        &manifest_path,
        serde_json::json!({
            "schema_version": 1,
            "id": "bad-web",
            "name": "Bad Web",
            "version": "1.0.0",
            "protocol_version": 1,
            "command": ["adapter.js"],
            "capabilities": ["web_records"],
            "input_kinds": ["directory"],
            "web_plugin_protocol": 2,
            "web_entry": "../escape.cjs"
        })
        .to_string(),
    )
    .unwrap();

    let adapter = adapter_with_manifest("bad-web", &manifest_path);
    let err = resolve_web_plugin_v2_manifest(Some(&adapter), None)
        .expect_err("path traversal must be rejected");
    assert!(err.to_string().contains("escape"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn resolves_official_chatgpt_web_plugin_manifest() {
    let manifest_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../builtin-assets/adapters/chatgpt-web/conversation-adapter.json");
    let adapter = adapter_with_manifest("chatgpt-web", &manifest_path);
    let resolved = resolve_web_plugin_v2_manifest(Some(&adapter), None)
        .expect("resolve chatgpt-web v2 manifest")
        .expect("chatgpt-web must declare web_plugin_protocol = 2");

    assert_eq!(resolved.site_url.as_deref(), Some("https://chatgpt.com/"));
    assert!(resolved.target_domains.contains(&"chatgpt.com".to_string()));
    assert!(resolved
        .target_domains
        .contains(&"auth.openai.com".to_string()));
    assert!(resolved.supports_capability(WebPluginCapability::Login));
    assert!(resolved.supports_capability(WebPluginCapability::Whoami));
    assert!(resolved.supports_capability(WebPluginCapability::Sync));
    assert!(resolved.supports_mode(WebPluginMode::Http));
    assert!(resolved.supports_mode(WebPluginMode::Headless));
    assert!(resolved.supports_mode(WebPluginMode::Interactive));
    assert_eq!(
        resolved
            .runtime
            .as_ref()
            .map(|runtime| runtime.entry.as_str()),
        Some("web-plugin.cjs")
    );
}

#[test]
fn resolves_official_gemini_and_qwen_web_plugin_manifests() {
    for (adapter_id, expected_site_url, expected_domain, expected_entry) in [
        (
            "gemini-web",
            "https://gemini.google.com/app",
            "gemini.google.com",
            "web-plugin.cjs",
        ),
        (
            "qwen-web",
            "https://www.qianwen.com/",
            "qianwen.com",
            "plugin.js",
        ),
    ] {
        let manifest_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../builtin-assets/adapters/{adapter_id}/conversation-adapter.json"
        ));
        let adapter = adapter_with_manifest(adapter_id, &manifest_path);
        let resolved = resolve_web_plugin_v2_manifest(Some(&adapter), None)
            .expect("resolve official v2 manifest")
            .expect("official web adapter must declare web_plugin_protocol = 2");

        assert_eq!(resolved.site_url.as_deref(), Some(expected_site_url));
        assert!(resolved
            .target_domains
            .contains(&expected_domain.to_string()));
        assert!(resolved.supports_capability(WebPluginCapability::Login));
        assert!(resolved.supports_capability(WebPluginCapability::Whoami));
        assert!(resolved.supports_capability(WebPluginCapability::Sync));
        assert!(resolved.supports_mode(WebPluginMode::Http));
        assert!(resolved.supports_mode(WebPluginMode::Headless));
        assert!(resolved.supports_mode(WebPluginMode::Interactive));
        assert_eq!(
            resolved
                .runtime
                .as_ref()
                .map(|runtime| runtime.entry.as_str()),
            Some(expected_entry)
        );
    }
}
