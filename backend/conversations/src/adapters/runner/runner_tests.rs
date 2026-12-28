use crate::adapters::runner::external::validate_external_adapter_manifest;
use crate::adapters::runner::types::{
    ConversationAdapterManifest, ConversationAdapterPluginKind, ConversationAdapterRuntime,
    ConversationAdapterRuntimeKind, ExternalAdapterRegisterParams, ExternalAdapterScaffoldParams,
    ExternalAdapterTryRunParams, EXTERNAL_ADAPTER_PROTOCOL_VERSION,
};
use crate::model::ConversationSourceKind;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

use super::external::resolve_source_location_for_adapter;
use super::{
    register_external_adapter, scaffold_external_adapter, try_run_external_adapter,
    validate_conversation_adapter_package_dir,
};

struct TempFixture {
    path: PathBuf,
}

impl TempFixture {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn write_embedded_driver_fixture(
    dir: &Path,
    id: &str,
    script: &str,
    app_kind: Option<&str>,
) -> PathBuf {
    let entry_path = dir.join("driver.mjs");
    fs::write(&entry_path, script).unwrap();
    let manifest = ConversationAdapterManifest {
        schema_version: 1,
        id: id.to_string(),
        name: format!("{id} Fixture"),
        version: "0.1.0".to_string(),
        protocol_version: EXTERNAL_ADAPTER_PROTOCOL_VERSION,
        command: Vec::new(),
        runtime: Some(ConversationAdapterRuntime {
            kind: ConversationAdapterRuntimeKind::EmbeddedJs,
            entry: "driver.mjs".to_string(),
            args: Vec::new(),
            version: None,
        }),
        capabilities: vec![
            "probe".to_string(),
            "list_sessions".to_string(),
            "read_session".to_string(),
        ],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: Some(1),
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: app_kind.map(str::to_string),
        target_domains: Vec::new(),
        site_url: None,
        kind: Some(ConversationAdapterPluginKind::Driver),
        wraps: Vec::new(),
        raw_session_schema: Some(1),
        read_roots: Vec::new(),
    };
    let manifest_path = dir.join("conversation-adapter.json");
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    manifest_path
}

#[test]
fn external_adapter_source_locations_resolve_portable_paths_for_io() {
    let source = crate::model::ConversationStream {
        id: "src-portable".to_string(),
        adapter_id: "codex".to_string(),
        name: "Codex".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "~/.codex/sessions".to_string(),
        config_json: None,
        created_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    };
    let resolved = resolve_source_location_for_adapter(&source).expect("resolve portable path");
    assert!(
        !resolved.starts_with('~'),
        "expected expanded path, got {resolved}"
    );
}

#[test]
fn external_adapter_validation_accepts_embedded_js_runtime() {
    let fixture = TempFixture::new("assetiweave-adapter-runtime-fixture");
    let manifest_path = write_embedded_driver_fixture(
        fixture.path(),
        "fixture-runtime",
        "export function probe() { return { ok: true }; }\n",
        None,
    );

    let validation =
        validate_external_adapter_manifest(manifest_path.to_string_lossy().as_ref()).unwrap();

    assert_eq!(
        validation.executable_path,
        fixture.path().join("driver.mjs").to_string_lossy()
    );
    assert!(validation.executable_hash.is_some());
    assert!(validation.manifest.command.is_empty());
    assert_eq!(
        validation
            .manifest
            .runtime
            .as_ref()
            .map(|runtime| runtime.entry.as_str()),
        Some("driver.mjs")
    );
}

#[test]
fn external_adapter_validation_rejects_retired_runtimes_and_legacy_command() {
    for runtime_type in ["node", "python", "bash", "executable"] {
        let fixture = TempFixture::new("assetiweave-retired-runtime");
        let manifest_path = fixture.path().join("conversation-adapter.json");
        fs::write(
            &manifest_path,
            serde_json::to_string_pretty(&json!({
                "schema_version": 1,
                "id": "legacy",
                "name": "Legacy",
                "version": "0.1.0",
                "protocol_version": EXTERNAL_ADAPTER_PROTOCOL_VERSION,
                "runtime": { "type": runtime_type, "entry": "adapter.mjs" },
                "capabilities": ["probe", "read_session"],
                "input_kinds": ["directory"]
            }))
            .unwrap(),
        )
        .unwrap();
        let err = validate_external_adapter_manifest(manifest_path.to_string_lossy().as_ref())
            .unwrap_err()
            .to_string();
        assert!(
            err.contains(runtime_type) && err.contains("embedded_js") && err.contains("upgrade"),
            "unexpected error for {runtime_type}: {err}"
        );
    }

    let fixture = TempFixture::new("assetiweave-retired-command");
    let manifest_path = fixture.path().join("conversation-adapter.json");
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&json!({
            "schema_version": 1,
            "id": "legacy-cmd",
            "name": "Legacy Cmd",
            "version": "0.1.0",
            "protocol_version": EXTERNAL_ADAPTER_PROTOCOL_VERSION,
            "command": ["adapter.mjs"],
            "capabilities": ["probe", "read_session"],
            "input_kinds": ["directory"]
        }))
        .unwrap(),
    )
    .unwrap();
    let err = validate_external_adapter_manifest(manifest_path.to_string_lossy().as_ref())
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("embedded_js") && err.contains("upgrade"),
        "unexpected error for legacy command: {err}"
    );
}

#[test]
fn external_adapter_validation_accepts_namespaced_card_contract() {
    let fixture = TempFixture::new("assetiweave-adapter-card-contract-fixture");
    fs::write(
        fixture.path().join("driver.mjs"),
        "export function probe() { return {}; }\n",
    )
    .unwrap();
    let manifest_path = fixture.path().join("conversation-adapter.json");
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&json!({
            "schema_version": 1,
            "id": "fixture-runtime",
            "name": "Fixture Runtime",
            "version": "0.1.0",
            "protocol_version": EXTERNAL_ADAPTER_PROTOCOL_VERSION,
            "runtime": { "type": "embedded_js", "entry": "driver.mjs" },
            "capabilities": ["probe", "read_session"],
            "input_kinds": ["directory"],
            "card_contract_version": 1,
            "card_kinds": [{
                "id": "fixture-runtime.tool",
                "semantic_role": "tool",
                "label": "Tool",
                "default_renderer": "plain",
                "allowed_renderers": ["plain", "json"],
                "icon_hint": "tool"
            }]
        }))
        .unwrap(),
    )
    .unwrap();
    let validation =
        validate_external_adapter_manifest(manifest_path.to_string_lossy().as_ref()).unwrap();
    assert_eq!(validation.manifest.card_kinds.len(), 1);
}

#[test]
fn external_adapter_validation_rejects_card_kind_owned_by_another_namespace() {
    let fixture = TempFixture::new("assetiweave-adapter-card-namespace-fixture");
    fs::write(
        fixture.path().join("driver.mjs"),
        "export function probe() { return {}; }\n",
    )
    .unwrap();
    let manifest_path = fixture.path().join("conversation-adapter.json");
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&json!({
            "schema_version": 1,
            "id": "fixture-runtime",
            "name": "Fixture Runtime",
            "version": "0.1.0",
            "protocol_version": EXTERNAL_ADAPTER_PROTOCOL_VERSION,
            "runtime": { "type": "embedded_js", "entry": "driver.mjs" },
            "capabilities": ["probe", "read_session"],
            "input_kinds": ["directory"],
            "card_contract_version": 1,
            "card_kinds": [{
                "id": "other.tool",
                "semantic_role": "tool",
                "label": "Tool",
                "default_renderer": "plain",
                "allowed_renderers": ["plain"],
                "icon_hint": "tool"
            }]
        }))
        .unwrap(),
    )
    .unwrap();
    assert!(validate_external_adapter_manifest(manifest_path.to_string_lossy().as_ref()).is_err());
}

#[test]
fn external_adapter_validation_rejects_runtime_mixed_with_legacy_command() {
    let fixture = TempFixture::new("assetiweave-adapter-mixed-runtime-fixture");
    let manifest_path = fixture.path().join("conversation-adapter.json");
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&json!({
            "schema_version": 1,
            "id": "fixture-mixed",
            "name": "Fixture Mixed",
            "version": "0.1.0",
            "protocol_version": EXTERNAL_ADAPTER_PROTOCOL_VERSION,
            "command": ["driver.mjs"],
            "runtime": { "type": "embedded_js", "entry": "driver.mjs" },
            "capabilities": ["probe"],
            "input_kinds": ["directory"]
        }))
        .unwrap(),
    )
    .unwrap();
    let err = validate_external_adapter_manifest(manifest_path.to_string_lossy().as_ref())
        .unwrap_err()
        .to_string();
    assert!(err.contains("both runtime and command"), "got: {err}");
}

#[test]
fn external_adapter_validation_rejects_runtime_entry_outside_adapter_directory() {
    let fixture = TempFixture::new("assetiweave-adapter-entry-escape-fixture");
    let manifest_path = fixture.path().join("conversation-adapter.json");
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&json!({
            "schema_version": 1,
            "id": "fixture-escape",
            "name": "Fixture Escape",
            "version": "0.1.0",
            "protocol_version": EXTERNAL_ADAPTER_PROTOCOL_VERSION,
            "runtime": { "type": "embedded_js", "entry": "../escape.mjs" },
            "capabilities": ["probe"],
            "input_kinds": ["directory"]
        }))
        .unwrap(),
    )
    .unwrap();
    assert!(validate_external_adapter_manifest(manifest_path.to_string_lossy().as_ref()).is_err());
}

#[test]
fn external_adapter_scaffold_generates_pure_js_driver_artifacts() {
    let fixture = TempFixture::new("assetiweave-adapter-scaffold-driver-fixture");
    let result = scaffold_external_adapter(ExternalAdapterScaffoldParams {
        directory: fixture.path().to_string_lossy().to_string(),
        id: "fixture-driver".to_string(),
        name: "Fixture Driver".to_string(),
        kind: None,
        wraps: Vec::new(),
        runtime_type: None,
        runtime_entry: None,
        runtime_version: None,
        dry_run: false,
    })
    .unwrap();

    validate_external_adapter_manifest(&result.manifest_path).unwrap();
    validate_conversation_adapter_package_dir(fixture.path()).unwrap();
}

#[test]
fn external_adapter_scaffold_preserves_existing_entrypoint() {
    let fixture = TempFixture::new("assetiweave-adapter-scaffold-existing-entry-fixture");
    let entry_path = fixture.path().join("driver.mjs");
    fs::write(&entry_path, "export function probe() { return {}; }\n").unwrap();

    scaffold_external_adapter(ExternalAdapterScaffoldParams {
        directory: fixture.path().to_string_lossy().to_string(),
        id: "fixture-existing-entry".to_string(),
        name: "Fixture Existing Entry".to_string(),
        kind: None,
        wraps: Vec::new(),
        runtime_type: None,
        runtime_entry: None,
        runtime_version: None,
        dry_run: false,
    })
    .unwrap();

    assert_eq!(
        fs::read_to_string(entry_path).unwrap(),
        "export function probe() { return {}; }\n"
    );
}

#[test]
fn external_adapter_scaffold_generates_wrapper_plugin() {
    let fixture = TempFixture::new("assetiweave-adapter-scaffold-wrapper-fixture");
    let result = scaffold_external_adapter(ExternalAdapterScaffoldParams {
        directory: fixture.path().to_string_lossy().to_string(),
        id: "fixture-wrapper".to_string(),
        name: "Fixture Wrapper".to_string(),
        kind: Some(ConversationAdapterPluginKind::Wrapper),
        wraps: vec!["codex".to_string()],
        runtime_type: Some(ConversationAdapterRuntimeKind::EmbeddedJs),
        runtime_entry: None,
        runtime_version: None,
        dry_run: false,
    })
    .unwrap();

    let validation = validate_external_adapter_manifest(&result.manifest_path).unwrap();
    assert_eq!(
        validation.manifest.kind,
        Some(ConversationAdapterPluginKind::Wrapper)
    );
    assert_eq!(validation.manifest.wraps, vec!["codex".to_string()]);
}

#[test]
fn external_adapter_validation_hash_changes_when_entry_or_manifest_changes() {
    let fixture = TempFixture::new("assetiweave-adapter-hash-fixture");
    let manifest_path = write_embedded_driver_fixture(
        fixture.path(),
        "fixture-hash",
        "export function probe() { return { v: 1 }; }\n",
        None,
    );
    let initial =
        validate_external_adapter_manifest(manifest_path.to_string_lossy().as_ref()).unwrap();

    fs::write(
        fixture.path().join("driver.mjs"),
        "export function probe() { return { v: 2 }; }\n",
    )
    .unwrap();
    let after_script =
        validate_external_adapter_manifest(manifest_path.to_string_lossy().as_ref()).unwrap();
    assert_ne!(initial.content_hash, after_script.content_hash);

    let updated_manifest = fs::read_to_string(&manifest_path)
        .unwrap()
        .replace("0.1.0", "0.1.1");
    fs::write(&manifest_path, updated_manifest).unwrap();
    let after_manifest =
        validate_external_adapter_manifest(manifest_path.to_string_lossy().as_ref()).unwrap();
    assert_ne!(after_script.content_hash, after_manifest.content_hash);
}

#[tokio::test]
async fn external_adapter_register_runs_probe_before_trusting() {
    let fixture = TempFixture::new("assetiweave-adapter-register-ok");
    let manifest = write_embedded_driver_fixture(
        fixture.path(),
        "fixture-ok",
        "export function probe() { return { ok: true }; }\n",
        None,
    );
    let result = register_external_adapter(ExternalAdapterRegisterParams {
        manifest_path: manifest.to_string_lossy().to_string(),
        dry_run: false,
        yes: true,
    })
    .await
    .expect("register should succeed");
    assert_eq!(result["adapter"]["trust_state"], "trusted");
}

#[tokio::test]
async fn external_adapter_register_rejects_failed_probe_before_trusting() {
    let fixture = TempFixture::new("assetiweave-adapter-register-fail");
    let manifest = write_embedded_driver_fixture(
        fixture.path(),
        "fixture-fail",
        "export function probe() { throw new Error('boom'); }\n",
        None,
    );
    let err = register_external_adapter(ExternalAdapterRegisterParams {
        manifest_path: manifest.to_string_lossy().to_string(),
        dry_run: false,
        yes: true,
    })
    .await
    .unwrap_err()
    .to_string();
    assert!(err.contains("probe failed"), "got: {err}");
}

#[tokio::test]
async fn external_adapter_try_run_requires_explicit_confirmation() {
    let fixture = TempFixture::new("assetiweave-adapter-try-run-confirm");
    let manifest = write_embedded_driver_fixture(
        fixture.path(),
        "fixture-try",
        "export function probe() { return { ok: true }; }\n",
        None,
    );
    let err = try_run_external_adapter(ExternalAdapterTryRunParams {
        manifest_path: manifest.to_string_lossy().to_string(),
        method: "probe".to_string(),
        location: None,
        session_id: None,
        yes: false,
    })
    .await
    .unwrap_err();
    assert!(err.to_string().contains("--yes"));
}

#[test]
fn official_adapter_manifests_use_embedded_js_runtime_without_legacy_command() {
    for manifest_relative_path in [
        "../../builtin-assets/adapters/drivers/antigravity/conversation-adapter.json",
        "../../builtin-assets/adapters/drivers/codex/conversation-adapter.json",
        "../../builtin-assets/adapters/drivers/opencode/conversation-adapter.json",
        "../../builtin-assets/adapters/drivers/claude-code/conversation-adapter.json",
        "../../builtin-assets/adapters/drivers/codebuddy/conversation-adapter.json",
        "../../builtin-assets/adapters/drivers/zcode/conversation-adapter.json",
        "../../builtin-assets/adapters/drivers/chatgpt-web/conversation-adapter.json",
        "../../builtin-assets/adapters/drivers/doubao-web/conversation-adapter.json",
        "../../builtin-assets/adapters/drivers/gemini-web/conversation-adapter.json",
        "../../builtin-assets/adapters/drivers/qwen-web/conversation-adapter.json",
    ] {
        let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join(manifest_relative_path);
        let manifest: Value =
            serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();

        assert_eq!(
            manifest["runtime"]["type"].as_str(),
            Some("embedded_js"),
            "{manifest_relative_path} must use embedded_js"
        );
        assert!(
            manifest.get("command").is_none(),
            "{manifest_relative_path} still declares legacy command"
        );
    }
}

#[test]
fn first_party_adapter_manifests_declare_namespaced_card_contracts() {
    for manifest_relative_path in [
        "../../builtin-assets/adapters/drivers/antigravity/conversation-adapter.json",
        "../../builtin-assets/adapters/drivers/codex/conversation-adapter.json",
        "../../builtin-assets/adapters/drivers/opencode/conversation-adapter.json",
        "../../builtin-assets/adapters/drivers/claude-code/conversation-adapter.json",
        "../../builtin-assets/adapters/drivers/codebuddy/conversation-adapter.json",
        "../../builtin-assets/adapters/drivers/chatgpt-web/conversation-adapter.json",
        "../../builtin-assets/adapters/drivers/doubao-web/conversation-adapter.json",
        "../../builtin-assets/adapters/drivers/gemini-web/conversation-adapter.json",
        "../../builtin-assets/adapters/drivers/qwen-web/conversation-adapter.json",
        "../../builtin-assets/adapters/drivers/zcode/conversation-adapter.json",
    ] {
        let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join(manifest_relative_path);
        let validation =
            validate_external_adapter_manifest(manifest_path.to_string_lossy().as_ref())
                .unwrap_or_else(|error| panic!("{manifest_relative_path}: {error}"));
        let manifest = validation.manifest;
        assert_eq!(
            manifest.card_contract_version,
            Some(1),
            "{manifest_relative_path}"
        );
        assert!(!manifest.card_kinds.is_empty(), "{manifest_relative_path}");
        assert!(
            manifest
                .card_kinds
                .iter()
                .all(|kind| kind.id.starts_with(&format!("{}.", manifest.id))),
            "{manifest_relative_path}"
        );
    }
}

fn minimal_manifest_value() -> Value {
    json!({
        "schema_version": 1,
        "id": "fixture-external",
        "name": "Fixture External",
        "version": "0.1.0",
        "protocol_version": EXTERNAL_ADAPTER_PROTOCOL_VERSION,
        "capabilities": ["read_session"],
        "input_kinds": ["directory"]
    })
}

#[test]
fn manifest_app_kind_is_optional_and_reads_both_spellings() {
    let mut snake_case = minimal_manifest_value();
    snake_case["app_kind"] = json!("claude");
    let manifest: ConversationAdapterManifest =
        serde_json::from_value(snake_case).expect("snake_case app_kind is accepted");
    assert_eq!(manifest.app_kind.as_deref(), Some("claude"));

    let mut camel_case = minimal_manifest_value();
    camel_case["appKind"] = json!("chatgpt");
    let manifest: ConversationAdapterManifest =
        serde_json::from_value(camel_case).expect("camelCase appKind is accepted");
    assert_eq!(manifest.app_kind.as_deref(), Some("chatgpt"));

    let manifest: ConversationAdapterManifest =
        serde_json::from_value(minimal_manifest_value()).expect("app_kind stays optional");
    assert_eq!(manifest.app_kind, None);
}

#[tokio::test]
async fn external_adapter_register_surfaces_declared_app_kind() {
    let fixture = TempFixture::new("assetiweave-adapter-register-app-kind-fixture");
    let manifest = write_embedded_driver_fixture(
        fixture.path(),
        "fixture-external",
        "export function probe() { return { ok: true }; }\n",
        Some("gemini"),
    );

    let result = register_external_adapter(ExternalAdapterRegisterParams {
        manifest_path: manifest.to_string_lossy().to_string(),
        dry_run: false,
        yes: true,
    })
    .await
    .expect("register should probe and trust adapter");

    assert_eq!(result["adapter"]["app_kind"], "gemini");
    assert_eq!(
        result["adapter"]["trust_state"], "trusted",
        "declaring app_kind must not disturb trust semantics"
    );
}
