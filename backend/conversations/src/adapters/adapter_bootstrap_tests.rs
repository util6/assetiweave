use super::*;
use crate::adapters::runner::hash_conversation_adapter_package_dir;
use crate::domain::{
    ConversationAdapterPackage, ConversationAdapterPackageOrigin,
    ConversationAdapterPackageRecordKind, ConversationAdapterRuntimeGateStatus,
    ConversationPackageUpdatePolicy,
};
use crate::test_support::create_test_pool;
use std::fs;
use std::path::Path;
use uuid::Uuid;

fn stage_legacy_package_dir(
    root: &Path,
    package_id: &str,
    adapter_id: &str,
    version: &str,
) -> String {
    use std::os::unix::fs::PermissionsExt;

    fs::create_dir_all(root).expect("create package root");
    fs::write(
        root.join("conversation-adapter-package.json"),
        format!(
            r#"{{
  "schema_version": 1,
  "package_id": "{package_id}",
  "name": "Codex Session Parser",
  "version": "{version}",
  "min_core_version": "0.1.0",
  "record_kind": "session",
  "adapter_manifest": "conversation-adapter.json",
  "capabilities": ["probe", "list_sessions", "read_session"],
  "runtime": {{ "protocol": "stdio-ndjson-v1" }},
  "changelog": []
}}"#
        ),
    )
    .expect("write package manifest");
    fs::write(
        root.join("conversation-adapter.json"),
        format!(
            r#"{{
  "schema_version": 1,
  "id": "{adapter_id}",
  "name": "Codex",
  "version": "{version}",
  "protocol_version": 1,
  "command": ["adapter.sh"],
  "capabilities": ["probe", "list_sessions", "read_session"],
  "input_kinds": ["directory"]
}}"#
        ),
    )
    .expect("write adapter manifest");
    let executable = root.join("adapter.sh");
    fs::write(&executable, "#!/bin/sh\necho '{}'\n").expect("write adapter script");
    let mut permissions = fs::metadata(&executable).expect("metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&executable, permissions).expect("chmod");

    hash_conversation_adapter_package_dir(root).expect("compute package hash")
}

fn broken_legacy_package(install_dir: &Path, trusted_hash: &str) -> ConversationAdapterPackage {
    ConversationAdapterPackage {
        package_id: "com.assetiweave.codex-session".to_string(),
        adapter_id: "codex".to_string(),
        name: "Codex Session Parser".to_string(),
        version: "1.9.4".to_string(),
        record_kind: ConversationAdapterPackageRecordKind::Session,
        install_dir: install_dir.to_string_lossy().to_string(),
        manifest_path: install_dir
            .join("conversation-adapter-package.json")
            .to_string_lossy()
            .to_string(),
        adapter_manifest_path: install_dir
            .join("conversation-adapter.json")
            .to_string_lossy()
            .to_string(),
        runtime_protocol: "stdio-ndjson-v1".to_string(),
        runtime_ready: false,
        origin: ConversationAdapterPackageOrigin::ManagedRelease,
        source_url: None,
        git_ref: None,
        git_commit: None,
        catalog_url: None,
        update_policy: ConversationPackageUpdatePolicy::Manual,
        latest_version: Some("1.9.4".to_string()),
        last_checked_at: None,
        runtime_gate_status: ConversationAdapterRuntimeGateStatus::ManifestInvalid,
        runtime_validated_at: None,
        installed_content_hash: Some(trusted_hash.to_string()),
        trusted_package_hash: Some(trusted_hash.to_string()),
        error_message: Some(
            "conversation adapter package manifest id io.github.util6.codex-session does not match registered package com.assetiweave.codex-session"
                .to_string(),
        ),
        created_at: "2026-12-04T00:00:00Z".to_string(),
        updated_at: "2026-12-04T00:00:00Z".to_string(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn reconcile_heals_legacy_brand_manifest_mismatch_when_trusted_hash_matches() {
    let root = std::env::temp_dir().join(format!("aiw-heal-legacy-{}", Uuid::new_v4()));
    let install_dir = root.join("packages/com.assetiweave.codex-session/versions/1.9.4");
    let trusted_hash = stage_legacy_package_dir(
        &install_dir,
        "io.github.util6.codex-session",
        "codex",
        "1.9.4",
    );

    let pool = create_test_pool().await;
    asset_core::runtime::settings_persistence::load_or_import_app_settings_with_home_sqlx(
        &pool,
        Some(&root),
    )
    .await
    .expect("seed app settings");

    let package = broken_legacy_package(&install_dir, &trusted_hash);
    crate::adapters::packages::upsert_conversation_adapter_package_sqlx(&pool, &package)
        .await
        .expect("insert broken legacy package");

    reconcile_app_conversation_adapters(&pool, "default")
        .await
        .expect("reconcile adapters");

    let healed = crate::adapters::packages::load_conversation_adapter_package_sqlx(
        &pool,
        &package.package_id,
    )
    .await
    .expect("load package")
    .expect("package exists");
    assert!(healed.runtime_ready);
    assert_eq!(
        healed.runtime_gate_status,
        ConversationAdapterRuntimeGateStatus::Ready
    );
    assert_eq!(healed.error_message, None);

    let adapter = crate::adapters::adapters::load_conversation_adapter_sqlx(&pool, "codex")
        .await
        .expect("load projected adapter")
        .expect("healed package must project its adapter");
    assert_eq!(adapter.id, "codex");

    pool.close().await;
    let _ = fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn reconcile_refuses_to_heal_when_package_content_hash_was_tampered() {
    let root = std::env::temp_dir().join(format!("aiw-heal-tampered-{}", Uuid::new_v4()));
    let install_dir = root.join("packages/com.assetiweave.codex-session/versions/1.9.4");
    let trusted_hash = stage_legacy_package_dir(
        &install_dir,
        "io.github.util6.codex-session",
        "codex",
        "1.9.4",
    );
    fs::write(install_dir.join("adapter.sh"), "#!/bin/sh\necho tampered\n")
        .expect("tamper adapter script");

    let pool = create_test_pool().await;
    asset_core::runtime::settings_persistence::load_or_import_app_settings_with_home_sqlx(
        &pool,
        Some(&root),
    )
    .await
    .expect("seed app settings");

    let package = broken_legacy_package(&install_dir, &trusted_hash);
    crate::adapters::packages::upsert_conversation_adapter_package_sqlx(&pool, &package)
        .await
        .expect("insert tampered legacy package");

    reconcile_app_conversation_adapters(&pool, "default")
        .await
        .expect("reconcile adapters");

    let unchanged = crate::adapters::packages::load_conversation_adapter_package_sqlx(
        &pool,
        &package.package_id,
    )
    .await
    .expect("load package")
    .expect("package exists");
    assert!(!unchanged.runtime_ready);
    assert_eq!(
        unchanged.runtime_gate_status,
        ConversationAdapterRuntimeGateStatus::ManifestInvalid
    );
    assert!(
        crate::adapters::adapters::load_conversation_adapter_sqlx(&pool, "default")
            .await
            .expect("load adapter")
            .is_none(),
        "tampered package must not project an adapter"
    );

    pool.close().await;
    let _ = fs::remove_dir_all(root);
}

fn trusted_codex_adapter(manifest_dir: &Path) -> ConversationAdapter {
    ConversationAdapter {
        id: "codex".to_string(),
        name: "Codex".to_string(),
        kind: crate::domain::ConversationAdapterKind::External,
        version: "1.9.4".to_string(),
        enabled: true,
        manifest_path: Some(
            manifest_dir
                .join("conversation-adapter.json")
                .to_string_lossy()
                .to_string(),
        ),
        executable_path: Some(
            manifest_dir
                .join("adapter.sh")
                .to_string_lossy()
                .to_string(),
        ),
        content_hash: Some("hash".to_string()),
        trusted_hash: Some("hash".to_string()),
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec!["read_session".to_string()],
        input_kinds: Vec::new(),
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: "2026-12-04T00:00:00Z".to_string(),
        updated_at: "2026-12-04T00:00:00Z".to_string(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn initialize_plugin_enablements_imports_legacy_plugins_json_once() {
    let root = std::env::temp_dir().join(format!("aiw-init-legacy-json-{}", Uuid::new_v4()));
    let home = root.join("home");
    let install_dir = root.join("packages/com.assetiweave.codex-session/versions/1.9.4");
    let hash = stage_legacy_package_dir(
        &install_dir,
        "com.assetiweave.codex-session",
        "codex",
        "1.9.4",
    );
    fs::create_dir_all(&home).expect("create home");
    fs::write(
        home.join("plugins.json"),
        r#"{"schemaVersion":1,"enabledPlugins":["io.github.util6.antigravity-session","codex"]}"#,
    )
    .expect("write legacy plugins.json");

    let pool = create_test_pool().await;
    let mut pkg = broken_legacy_package(&install_dir, &hash);
    pkg.runtime_ready = true;
    pkg.runtime_gate_status = ConversationAdapterRuntimeGateStatus::Ready;
    pkg.error_message = None;
    crate::adapters::packages::upsert_conversation_adapter_package_sqlx(&pool, &pkg)
        .await
        .expect("insert package");

    let seeded = initialize_plugin_enablements_once(&pool, &home)
        .await
        .expect("initialize enablements");
    assert_eq!(seeded, 2);
    assert_eq!(
        asset_core::db::list_enabled_plugin_ids_sqlx(&pool)
            .await
            .unwrap(),
        BTreeSet::from([
            "com.assetiweave.antigravity-session".to_string(),
            "com.assetiweave.codex-session".to_string(),
        ])
    );

    // Second pass is idempotent even after editing legacy plugins.json or disabling rows.
    asset_core::db::set_plugin_enabled_and_bump_adapters_sqlx(
        &pool,
        "com.assetiweave.codex-session",
        false,
    )
    .await
    .expect("disable codex");
    fs::write(
        home.join("plugins.json"),
        r#"{"schemaVersion":1,"enabledPlugins":["com.assetiweave.codex-session"]}"#,
    )
    .expect("mutate ignored legacy file");
    assert_eq!(
        initialize_plugin_enablements_once(&pool, &home)
            .await
            .expect("second pass"),
        0
    );
    assert!(
        !asset_core::db::list_enabled_plugin_ids_sqlx(&pool)
            .await
            .unwrap()
            .contains("com.assetiweave.codex-session"),
        "marker must prevent re-importing legacy file"
    );

    pool.close().await;
    let _ = fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn initialize_plugin_enablements_preserves_empty_legacy_plugins_json() {
    let root = std::env::temp_dir().join(format!("aiw-init-empty-json-{}", Uuid::new_v4()));
    let home = root.join("home");
    let install_dir = root.join("packages/codex");
    stage_legacy_package_dir(
        &install_dir,
        "com.assetiweave.codex-session",
        "codex",
        "1.9.4",
    );
    fs::create_dir_all(&home).expect("create home");
    fs::write(
        home.join("plugins.json"),
        r#"{"schemaVersion":1,"enabledPlugins":[]}"#,
    )
    .expect("write empty plugins.json");

    let pool = create_test_pool().await;
    crate::adapters::adapters::upsert_conversation_adapter_sqlx(
        &pool,
        &trusted_codex_adapter(&install_dir),
    )
    .await
    .expect("seed adapter");

    let seeded = initialize_plugin_enablements_once(&pool, &home)
        .await
        .expect("initialize from empty plugins.json");
    assert_eq!(seeded, 0);
    assert!(asset_core::db::list_enabled_plugin_ids_sqlx(&pool)
        .await
        .unwrap()
        .is_empty());

    pool.close().await;
    let _ = fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn initialize_plugin_enablements_falls_back_to_adapters_when_legacy_json_is_corrupt() {
    let root = std::env::temp_dir().join(format!("aiw-init-corrupt-json-{}", Uuid::new_v4()));
    let home = root.join("home");
    let install_dir = root.join("packages/codex");
    let hash = stage_legacy_package_dir(
        &install_dir,
        "com.assetiweave.codex-session",
        "codex",
        "1.9.4",
    );
    fs::create_dir_all(&home).expect("create home");
    fs::write(home.join("plugins.json"), "{ invalid json,").expect("write corrupt plugins.json");

    let pool = create_test_pool().await;
    let mut pkg = broken_legacy_package(&install_dir, &hash);
    pkg.runtime_ready = true;
    pkg.runtime_gate_status = ConversationAdapterRuntimeGateStatus::Ready;
    pkg.error_message = None;
    crate::adapters::packages::upsert_conversation_adapter_package_sqlx(&pool, &pkg)
        .await
        .expect("insert package");
    crate::adapters::adapters::upsert_conversation_adapter_sqlx(
        &pool,
        &trusted_codex_adapter(&install_dir),
    )
    .await
    .expect("seed adapter");

    let seeded = initialize_plugin_enablements_once(&pool, &home)
        .await
        .expect("initialize fallback");
    assert_eq!(seeded, 1);
    assert_eq!(
        asset_core::db::list_enabled_plugin_ids_sqlx(&pool)
            .await
            .unwrap(),
        BTreeSet::from(["com.assetiweave.codex-session".to_string()])
    );

    pool.close().await;
    let _ = fs::remove_dir_all(root);
}
