#[cfg(test)]
use crate::test_harness::AppService;

use crate::model::{ConversationAdapter, ConversationAdapterPackage, ConversationStream};
use crate::params::{
    ConversationAdapterPackageCatalogParams, ConversationAdapterPackageChangeParams,
    ConversationAdapterUnregisterParams,
};
use asset_core::contracts::{AppError, AppResult};

use super::*;
use crate::adapters::runner::*;
use crate::model::*;
#[allow(unused_imports)]
use asset_core::contracts::StateDomain;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use uuid::Uuid;

async fn extract_install_artifact_bytes(
    spec: &ConversationAdapterPackageInstallSpec,
    bytes: Vec<u8>,
    staging_dir: &Path,
) -> AppResult<PathBuf> {
    // #340：解压安全边界已收敛到 `plugin_manager::ArtifactInstaller`，这些用例
    // 通过它验证 zip-slip / Windows 设备名 / 大小写碰撞仍被拒绝。
    use sha2::{Digest, Sha256};

    let _ = spec;
    fs::create_dir_all(staging_dir).expect("create staging");
    let artifact = staging_dir.join("artifact.zip");
    fs::write(&artifact, &bytes).expect("write artifact");
    let sha = format!("{:x}", Sha256::digest(&bytes));
    let target = staging_dir.join("extracted");
    let artifact_spec = plugin_manager::ArtifactSpec::new(
        plugin_manager::ArtifactSource::local(artifact),
        plugin_manager::ArtifactFormat::Zip,
        sha,
    );
    let installer =
        plugin_manager::ArtifactInstaller::with_defaults().map_err(AppError::external)?;
    installer
        .install(
            &artifact_spec,
            &target,
            plugin_manager::ProgressReporter::none(),
        )
        .await
        .map_err(AppError::external)?;
    Ok(target)
}

fn catalog_item(id: &str, adapter_id: Option<&str>) -> ConversationScriptCatalogItem {
    ConversationScriptCatalogItem {
        id: id.to_string(),
        name: "Codex Session Parser".to_string(),
        version: "1.0.0".to_string(),
        record_kind: ConversationScriptRecordKind::Session,
        provider: Some("codex".to_string()),
        adapter_id: adapter_id.map(str::to_string),
        description: None,
        homepage_url: None,
        repository_url: None,
        tags: Vec::new(),
        manifest_file: None,
        package_manifest_file: None,
        expected_content_hash: None,
        expected_package_hash: None,
        expected_artifact_hash: None,
        artifact_size: None,
        source: ConversationScriptCatalogSource {
            kind: ConversationScriptCatalogSourceKind::Github,
            url: "https://github.com/util6/assetiweave/tree/main/builtin-assets/adapters/codex"
                .to_string(),
            branch: None,
            path: None,
        },
    }
}

#[test]
fn legacy_catalog_item_reverse_maps_to_native_install_spec() {
    let mut item = catalog_item("com.assetiweave.codex-session", Some("codex"));
    item.expected_package_hash = Some("package-hash".to_string());
    item.expected_artifact_hash = Some("artifact-hash".to_string());
    item.artifact_size = Some(42);

    let spec = item.to_install_spec();

    assert_eq!(spec.id, item.id);
    assert_eq!(spec.adapter_id, item.adapter_id);
    assert_eq!(
        spec.record_kind,
        ConversationAdapterPackageRecordKind::Session
    );
    assert_eq!(spec.expected_package_hash, item.expected_package_hash);
    assert_eq!(spec.expected_artifact_hash, item.expected_artifact_hash);
    assert_eq!(spec.artifact_size, item.artifact_size);
    assert_eq!(
        spec.source.kind,
        ConversationAdapterPackageInstallSourceKind::Github
    );
    assert_eq!(spec.source.url, item.source.url);
}

#[test]
fn native_install_spec_github_source_preserves_tree_location() {
    let item = catalog_item("com.assetiweave.codex-session", Some("codex"));
    let spec = item.to_install_spec();

    let location =
        crate::adapters::conversation_adapter_installer::parse_github_install_source(&spec.source)
            .expect("parse install spec");

    assert_eq!(
        location.repo_url,
        "https://github.com/util6/assetiweave.git"
    );
    assert_eq!(location.branch.as_deref(), Some("main"));
    assert_eq!(
        location.path.as_deref(),
        Some("builtin-assets/adapters/codex")
    );
}

fn adapter(id: &str, version: &str) -> ConversationAdapter {
    ConversationAdapter {
        id: id.to_string(),
        name: "Codex".to_string(),
        kind: crate::model::ConversationAdapterKind::External,
        version: version.to_string(),
        enabled: true,
        manifest_path: Some("/tmp/codex/conversation-adapter.json".to_string()),
        executable_path: Some("/tmp/codex/adapter.mjs".to_string()),
        content_hash: Some("hash".to_string()),
        trusted_hash: Some("hash".to_string()),
        trust_state: crate::model::ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec!["read_session".to_string()],
        input_kinds: Vec::new(),
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    }
}

fn package(id: &str, adapter_id: &str, version: &str) -> ConversationAdapterPackage {
    ConversationAdapterPackage {
        package_id: id.to_string(),
        adapter_id: adapter_id.to_string(),
        name: "Codex Session Parser".to_string(),
        version: version.to_string(),
        record_kind: ConversationAdapterPackageRecordKind::Session,
        install_dir: format!("/tmp/{id}/current"),
        manifest_path: format!("/tmp/{id}/current/conversation-adapter-package.json"),
        adapter_manifest_path: format!("/tmp/{id}/current/conversation-adapter.json"),
        runtime_protocol: "embedded-js".to_string(),
        runtime_ready: true,
        origin: ConversationAdapterPackageOrigin::ManagedRelease,
        source_url: None,
        git_ref: None,
        git_commit: None,
        catalog_url: None,
        update_policy: ConversationPackageUpdatePolicy::Manual,
        latest_version: Some(version.to_string()),
        last_checked_at: None,
        runtime_gate_status: ConversationAdapterRuntimeGateStatus::Ready,
        runtime_validated_at: None,
        installed_content_hash: Some("package-hash".to_string()),
        trusted_package_hash: Some("package-hash".to_string()),
        error_message: None,
        created_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    }
}

#[test]
fn resolves_installed_state_from_declared_adapter_id() {
    let entries = resolve_conversation_adapter_package_catalog_entries(
        vec![catalog_item("codex-session", Some("codex"))],
        &[adapter("codex", "1.0.0")],
        &[],
    );

    assert!(entries[0].installed);
    assert_eq!(entries[0].status, "legacy_installed");
    assert!(!entries[0].update_available);
    assert_eq!(entries[0].installed_adapter.as_ref().unwrap().id, "codex");
}

#[test]
fn marks_installed_package_with_different_version_as_update_available() {
    let entries = resolve_conversation_adapter_package_catalog_entries(
        vec![catalog_item("codex-session", Some("codex"))],
        &[adapter("codex", "0.9.0")],
        &[package("codex-session", "codex", "0.9.0")],
    );

    assert!(entries[0].installed);
    assert!(entries[0].update_available);
    assert!(!entries[0].ahead_of_release);
    assert_eq!(entries[0].status, "update_available");
}

#[test]
fn marks_installed_package_newer_than_catalog_as_ahead_of_release() {
    let entries = resolve_conversation_adapter_package_catalog_entries(
        vec![catalog_item("codex-session", Some("codex"))],
        &[adapter("codex", "1.1.0")],
        &[package("codex-session", "codex", "1.1.0")],
    );

    assert!(entries[0].installed);
    assert!(!entries[0].update_available);
    assert!(entries[0].ahead_of_release);
    assert_eq!(entries[0].status, "ahead_of_release");
}

#[test]
fn managed_package_without_registered_runtime_is_reported_as_uninstalled() {
    let mut package = package("codex-session", "codex", "1.0.0");
    package.runtime_ready = false;
    package.runtime_gate_status = ConversationAdapterRuntimeGateStatus::RuntimeMissing;

    let entries = resolve_conversation_adapter_package_catalog_entries(
        vec![catalog_item("codex-session", Some("codex"))],
        &[],
        &[package],
    );

    assert!(entries[0].installed);
    assert_eq!(entries[0].status, "uninstalled");
    assert!(!entries[0].runtime_ready);
}

#[test]
#[cfg(unix)]
fn uninstalled_replacement_uses_content_hash_and_rebases_manifest_paths() {
    let package = package("codex-session", "codex", "2.0.0");
    let replacement = crate::model::ConversationAdapterPackageVersion {
        package_id: package.package_id.clone(),
        version: "1.0.0".to_string(),
        install_dir: "/tmp/codex-session/versions/1.0.0".to_string(),
        artifact_hash: Some("artifact-zip-hash".to_string()),
        content_hash: "unpacked-content-hash".to_string(),
        runtime_gate_status: ConversationAdapterRuntimeGateStatus::Ready,
        installed_at: "2026-07-17T00:00:00Z".to_string(),
    };

    let replaced = package_for_uninstalled_replacement(&package, &replacement);

    assert_eq!(replaced.version, "1.0.0");
    assert_eq!(
        replaced.trusted_package_hash.as_deref(),
        Some("unpacked-content-hash")
    );
    assert_eq!(
        replaced.manifest_path,
        "/tmp/codex-session/versions/1.0.0/conversation-adapter-package.json"
    );
    assert_eq!(
        replaced.adapter_manifest_path,
        "/tmp/codex-session/versions/1.0.0/conversation-adapter.json"
    );
}

#[test]
fn parses_github_tree_url_into_repo_branch_and_path() {
    let source = ConversationScriptCatalogSource {
        kind: ConversationScriptCatalogSourceKind::Github,
        url: "https://github.com/util6/assetiweave/tree/main/builtin-assets/adapters/codex"
            .to_string(),
        branch: None,
        path: None,
    };

    let location = parse_github_catalog_location(&source).expect("parse GitHub tree URL");

    assert_eq!(
        location.repo_url,
        "https://github.com/util6/assetiweave.git"
    );
    assert_eq!(location.branch.as_deref(), Some("main"));
    assert_eq!(
        location.path.as_deref(),
        Some("builtin-assets/adapters/codex"),
    );
}

#[test]
fn rejects_unsafe_manifest_file_names() {
    let mut item = catalog_item("codex-session", Some("codex"));
    item.manifest_file = Some("../conversation-adapter.json".to_string());

    assert!(validate_conversation_script_catalog_item(&item).is_err());

    let mut item = catalog_item("codex-session", Some("codex"));
    item.package_manifest_file = Some("../conversation-adapter-package.json".to_string());

    assert!(validate_conversation_script_catalog_item(&item).is_err());
}

#[test]
fn package_versions_require_semver_before_becoming_path_segments() {
    assert_eq!(
        validated_package_version("1.2.3-beta.1").unwrap(),
        "1.2.3-beta.1"
    );
    assert!(validated_package_version("latest").is_err());
    assert!(validated_package_version("1/../../external").is_err());
}

#[test]
fn rollback_selects_the_most_recently_installed_inactive_version() {
    let versions = vec![
        package_version("1.2.0", "2026-07-16T02:00:00Z"),
        package_version("1.1.0", "2026-07-16T01:00:00Z"),
        package_version("1.0.0", "2026-07-16T00:00:00Z"),
    ];

    assert_eq!(
        select_rollback_version(&versions, "1.2.0").map(|version| version.version.as_str()),
        Some("1.1.0")
    );
}

fn package_version(
    version: &str,
    installed_at: &str,
) -> crate::model::ConversationAdapterPackageVersion {
    crate::model::ConversationAdapterPackageVersion {
        package_id: "com.assetiweave.test".to_string(),
        version: version.to_string(),
        install_dir: format!("/tmp/versions/{version}"),
        artifact_hash: None,
        content_hash: format!("hash-{version}"),
        runtime_gate_status: ConversationAdapterRuntimeGateStatus::Ready,
        installed_at: installed_at.to_string(),
    }
}

#[tokio::test]
async fn artifact_zip_rejects_path_traversal() {
    use std::io::Write;

    let root =
        std::env::temp_dir().join(format!("assetiweave-artifact-traversal-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create artifact test root");
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file("../escape.txt", zip::write::SimpleFileOptions::default())
        .expect("start unsafe zip entry");
    writer.write_all(b"escape").expect("write unsafe zip entry");
    let bytes = writer.finish().expect("finish zip").into_inner();
    let mut item = catalog_item("com.assetiweave.escape-test", Some("escape-test"));
    item.source.kind = ConversationScriptCatalogSourceKind::ArtifactZip;

    let spec = item.to_install_spec();
    let result = extract_install_artifact_bytes(&spec, bytes, &root.join("staging")).await;

    assert!(result.is_err());
    assert!(!root.join("escape.txt").exists());
    let _ = fs::remove_dir_all(root);
}

#[tokio::test]
async fn artifact_zip_rejects_windows_reserved_file_names() {
    use std::io::Write;

    let root = std::env::temp_dir().join(format!(
        "assetiweave-artifact-reserved-name-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create artifact test root");
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file("package/CON.txt", zip::write::SimpleFileOptions::default())
        .expect("start reserved zip entry");
    writer.write_all(b"reserved").expect("write zip entry");
    let bytes = writer.finish().expect("finish zip").into_inner();
    let mut item = catalog_item("com.assetiweave.reserved-test", Some("reserved-test"));
    item.source.kind = ConversationScriptCatalogSourceKind::ArtifactZip;

    let spec = item.to_install_spec();
    let error = extract_install_artifact_bytes(&spec, bytes, &root.join("staging"))
        .await
        .expect_err("reserved Windows name must be rejected");

    assert!(error.to_string().contains("reserved on Windows"));
    let _ = fs::remove_dir_all(root);
}

#[tokio::test]
async fn artifact_zip_rejects_case_insensitive_path_collisions() {
    use std::io::Write;

    let root = std::env::temp_dir().join(format!(
        "assetiweave-artifact-case-collision-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create artifact test root");
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for entry_name in ["Package/Adapter.js", "package/adapter.js"] {
        writer
            .start_file(entry_name, zip::write::SimpleFileOptions::default())
            .expect("start colliding zip entry");
        writer.write_all(b"entry").expect("write zip entry");
    }
    let bytes = writer.finish().expect("finish zip").into_inner();
    let mut item = catalog_item("com.assetiweave.collision-test", Some("collision-test"));
    item.source.kind = ConversationScriptCatalogSourceKind::ArtifactZip;

    let spec = item.to_install_spec();
    let error = extract_install_artifact_bytes(&spec, bytes, &root.join("staging"))
        .await
        .expect_err("case-insensitive collision must be rejected");

    assert!(error.to_string().contains("colliding paths"));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn managed_package_delete_target_rejects_external_install_dir() {
    let root = std::env::temp_dir().join(format!("assetiweave-package-delete-{}", Uuid::new_v4()));
    let managed_root = root.join("conversation-adapters");
    let external_dir = root.join("external").join("current");
    fs::create_dir_all(managed_root.join("packages").join("publisher.package"))
        .expect("create managed package root");
    fs::create_dir_all(&external_dir).expect("create external package");

    let result =
        validate_managed_package_delete_target(&managed_root, "publisher.package", &external_dir);

    assert!(result.is_err());
    assert!(external_dir.exists());
    let _ = fs::remove_dir_all(root);
}

#[cfg(unix)]
#[test]
fn managed_package_delete_target_rejects_symlink_escape() {
    use std::os::unix::fs::symlink;

    let root = std::env::temp_dir().join(format!("assetiweave-package-symlink-{}", Uuid::new_v4()));
    let managed_root = root.join("conversation-adapters");
    let package_root = managed_root.join("packages").join("publisher.package");
    let external_dir = root.join("external");
    fs::create_dir_all(&package_root).expect("create managed package root");
    fs::create_dir_all(&external_dir).expect("create external package");
    symlink(&external_dir, package_root.join("current")).expect("create current symlink");

    let result = validate_managed_package_delete_target(
        &managed_root,
        "publisher.package",
        &package_root.join("current"),
    );

    assert!(result.is_err());
    assert!(external_dir.exists());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn runtime_gate_errors_have_distinct_repair_states() {
    assert_eq!(
        classify_runtime_gate_error(
            Path::new("/missing/package"),
            "conversation adapter package root is not a directory"
        ),
        ConversationAdapterRuntimeGateStatus::RuntimeMissing
    );
    assert_eq!(
        classify_runtime_gate_error(
            Path::new("/existing/package"),
            "conversation adapter package content hash mismatch"
        ),
        ConversationAdapterRuntimeGateStatus::HashMismatch
    );
    assert_eq!(
        classify_runtime_gate_error(
            Path::new("/existing/package"),
            "conversation adapter package requires AssetIWeave core >= 9.0.0"
        ),
        ConversationAdapterRuntimeGateStatus::CoreIncompatible
    );
    assert_eq!(
        classify_runtime_gate_error(
            Path::new("/existing/package"),
            "conversation adapter package was not valid JSON"
        ),
        ConversationAdapterRuntimeGateStatus::ManifestInvalid
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn unregister_preflight_lists_affected_sources_and_running_sync_conflicts() {
    let root =
        std::env::temp_dir().join(format!("assetiweave-package-preflight-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create preflight test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    let adapter = adapter("external-preflight", "1.0.0");
    let source = ConversationStream {
        id: "external-preflight-source".to_string(),
        adapter_id: adapter.id.clone(),
        name: "External preflight source".to_string(),
        kind: crate::model::ConversationSourceKind::Directory,
        location: root.join("sessions").to_string_lossy().to_string(),
        config_json: None,
        created_at: "2026-07-15T00:00:00Z".to_string(),
        updated_at: "2026-07-15T00:00:00Z".to_string(),
    };
    let tenant_id = "default".to_string();
    crate::adapters::adapters::upsert_conversation_adapter_sqlx(service.db.pool(), &adapter)
        .await
        .map_err(AppError::external)
        .expect("seed adapter");
    crate::storage::upsert_conversation_stream_sqlx(service.db.pool(), &source)
        .await
        .map_err(AppError::external)
        .expect("seed source");
    let spec =
        asset_core::tasks::TaskSpec::new(asset_core::tasks::TaskKind::ConversationSync, None)
            .with_tenant_id(tenant_id.clone());
    let _ = service
        .runtime
        .task_runtime()
        .register_external(spec)
        .expect("seed preflight records");
    // Enablement is read from plugin_enablements per call; no catalog refresh needed.

    let preflight = service
        .prepare_conversation_adapter_package_change(ConversationAdapterPackageChangeParams {
            action: ConversationAdapterPackageChangeAction::Unregister,
            package_id: None,
            adapter_id: Some("external-preflight".to_string()),
        })
        .await
        .expect("prepare unregister");

    assert_eq!(
        preflight.origin,
        ConversationAdapterPackageOrigin::LegacyExternal
    );
    assert_eq!(preflight.affected_sources.len(), 1);
    assert_eq!(preflight.task_conflicts, vec!["conversation_sync"]);
    assert!(preflight.preserves_conversation_records);
    assert!(preflight.confirmation_required);

    drop(service);
    let _ = fs::remove_dir_all(root);
}
#[tokio::test(flavor = "multi_thread")]
async fn package_preflight_detects_running_sync_in_another_tenant() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-cross-tenant-package-preflight-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create preflight test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    let _current_tenant_id = "default".to_string();
    let adapter = adapter("cross-tenant-preflight", "1.0.0");
    let source = ConversationStream {
        id: "cross-tenant-preflight-source".to_string(),
        adapter_id: adapter.id.clone(),
        name: "Cross-tenant preflight source".to_string(),
        kind: crate::model::ConversationSourceKind::Directory,
        location: root.join("sessions").to_string_lossy().to_string(),
        config_json: None,
        created_at: "2026-07-15T00:00:00Z".to_string(),
        updated_at: "2026-07-15T00:00:00Z".to_string(),
    };
    let pool = service.db.pool();
    crate::adapters::adapters::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .expect("seed adapter");
    crate::storage::upsert_conversation_stream_sqlx(pool, &source)
        .await
        .expect("seed source");
    let spec =
        asset_core::tasks::TaskSpec::new(asset_core::tasks::TaskKind::ConversationSync, None);
    let _ = service
        .runtime
        .task_runtime()
        .register_external(spec)
        .expect("seed sync run");
    // Enablement is read from plugin_enablements per call; no catalog refresh needed.

    let preflight = service
        .prepare_conversation_adapter_package_change(ConversationAdapterPackageChangeParams {
            action: ConversationAdapterPackageChangeAction::Unregister,
            package_id: None,
            adapter_id: Some("cross-tenant-preflight".to_string()),
        })
        .await
        .expect("prepare unregister");

    assert_eq!(preflight.task_conflicts, vec!["conversation_sync"]);

    drop(service);
    let _ = fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn builtin_unregister_preflight_allows_disable_and_retains_registration() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-builtin-disable-preflight-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    let mut builtin = adapter("builtin-preflight", "1.0.0");
    builtin.trust_state = crate::model::ConversationAdapterTrustState::BuiltIn;
    let _tenant_id = "default".to_string();
    crate::adapters::adapters::upsert_conversation_adapter_sqlx(service.db.pool(), &builtin)
        .await
        .expect("seed built-in adapter");
    // Enablement is read from plugin_enablements per call; no catalog refresh needed.

    let preflight = service
        .prepare_conversation_adapter_package_change(ConversationAdapterPackageChangeParams {
            action: ConversationAdapterPackageChangeAction::Unregister,
            package_id: None,
            adapter_id: Some("builtin-preflight".to_string()),
        })
        .await
        .expect("built-in disable preflight");
    assert_eq!(preflight.origin, ConversationAdapterPackageOrigin::BuiltIn);

    service
        .unregister_conversation_adapter(ConversationAdapterUnregisterParams {
            adapter_id: "builtin-preflight".to_string(),
            dry_run: false,
            yes: true,
        })
        .await
        .expect("disable built-in adapter");
    let retained = service
        .list_conversation_adapters()
        .await
        .expect("list adapters")
        .into_iter()
        .find(|adapter| adapter.id == "builtin-preflight")
        .expect("built-in registration retained");
    assert!(!retained.enabled);

    drop(service);
    let _ = fs::remove_dir_all(root);
}

/// 列出一个受管包当前的不可变快照目录名（排序后），用于断言「零写盘」。
fn workspace_snapshot_dirs(package_root: &Path) -> Vec<String> {
    let versions = package_root.join("versions");
    let Ok(entries) = fs::read_dir(&versions) else {
        return Vec::new();
    };
    let mut names = entries
        .flatten()
        .filter(|entry| entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false))
        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
        .collect::<Vec<_>>();
    names.sort();
    names
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn workspace_upgrade_promotes_only_a_probed_immutable_runtime_copy() {
    let root =
        std::env::temp_dir().join(format!("assetiweave-workspace-upgrade-{}", Uuid::new_v4()));
    let package_dir = root.join("workspace").join("external-test");
    let managed_root = root.join("managed");
    fs::create_dir_all(&package_dir).expect("create workspace package");
    fs::write(
        package_dir.join("conversation-adapter-package.json"),
        r#"{
  "schema_version": 1,
  "package_id": "com.util6.external-test",
  "name": "External Test",
  "version": "1.0.0",
  "min_core_version": "0.1.0",
  "record_kind": "session",
  "adapter_manifest": "conversation-adapter.json",
  "capabilities": ["probe", "read_session"],
  "runtime": { "protocol": "embedded-js" },
  "changelog": []
}"#,
    )
    .expect("write package manifest");
    fs::write(
        package_dir.join("conversation-adapter.json"),
        r#"{
  "schema_version": 1,
  "id": "external-test",
  "name": "External Test",
  "version": "1.0.0",
  "protocol_version": 1,
  "runtime": { "type": "embedded_js", "entry": "driver.mjs" },
  "capabilities": ["probe", "read_session"],
  "input_kinds": ["directory"]
}"#,
    )
    .expect("write adapter manifest");
    let executable = package_dir.join("driver.mjs");
    let write_executable = |body: &str| {
        fs::write(&executable, body).expect("write adapter driver");
    };
    // #322：内容变化必须同步递增两份清单的 `version`，因此每个新修订都要先升版本。
    let set_version = |version: &str| {
        for name in [
            "conversation-adapter-package.json",
            "conversation-adapter.json",
        ] {
            let path = package_dir.join(name);
            let mut value: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(&path).expect("read manifest"))
                    .expect("parse manifest");
            value["version"] = serde_json::Value::String(version.to_string());
            fs::write(
                &path,
                serde_json::to_string_pretty(&value).expect("serialize manifest"),
            )
            .expect("write manifest");
        }
    };
    write_executable("export function probe() { return { revision: 1 }; }\n");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    let first = promote_conversation_adapter_workspace_package(
        service.conversations(),
        &package_dir,
        &managed_root,
        false,
    )
    .await
    .expect("promote first workspace revision");
    let first_install = PathBuf::from(
        first["package"]["install_dir"]
            .as_str()
            .expect("first install dir"),
    );
    assert_ne!(first_install, package_dir);
    assert!(first_install.join("driver.mjs").is_file());

    set_version("1.0.1");
    write_executable("export function probe() { return { revision: 2 }; }\n");
    let second = promote_conversation_adapter_workspace_package(
        service.conversations(),
        &package_dir,
        &managed_root,
        false,
    )
    .await
    .expect("promote second workspace revision");
    let second_install = PathBuf::from(
        second["package"]["install_dir"]
            .as_str()
            .expect("second install dir"),
    );
    assert_ne!(second_install, first_install);
    assert!(!first_install.exists());
    assert!(second_install.is_dir());

    let package_before_failure = service
        .load_conversation_adapter_package("com.util6.external-test")
        .await
        .expect("load package before failed revision")
        .expect("active package before failed revision");
    let adapter_before_failure =
        crate::adapters::adapters::load_conversation_adapter_sqlx(service.pool(), "external-test")
            .await
            .expect("load adapter before failed revision")
            .expect("active adapter before failed revision");

    set_version("1.0.2");
    write_executable("#!/bin/sh\ncat >/dev/null\nprintf 'invalid\\n'\n");
    let error = promote_conversation_adapter_workspace_package(
        service.conversations(),
        &package_dir,
        &managed_root,
        false,
    )
    .await
    .expect_err("reject invalid workspace revision");
    assert!(error.to_string().contains("probe failed"));
    let retained = service
        .load_conversation_adapter_package("com.util6.external-test")
        .await
        .expect("load retained package")
        .expect("retained package");
    assert_eq!(PathBuf::from(&retained.install_dir), second_install);
    assert!(second_install.is_dir());

    // #195：失败晋升不得留下任何半写入的受信任记录，DB 行必须与晋升前逐字段一致。
    assert_eq!(
        retained, package_before_failure,
        "a failed promotion must not mutate the package row"
    );
    let adapter_after_failure =
        crate::adapters::adapters::load_conversation_adapter_sqlx(service.pool(), "external-test")
            .await
            .expect("load adapter after failed revision")
            .expect("active adapter after failed revision");
    assert_eq!(
        adapter_after_failure, adapter_before_failure,
        "a failed promotion must not mutate the adapter row"
    );
    let prepared_root = managed_root
        .join("packages")
        .join("com.util6.external-test")
        .join("prepared");
    let prepared_leftovers = fs::read_dir(&prepared_root)
        .map(|entries| entries.count())
        .unwrap_or(0);
    assert_eq!(
        prepared_leftovers, 0,
        "a failed promotion must not leave staging directories behind"
    );

    let snapshot_dirs_after_failure = workspace_snapshot_dirs(
        &managed_root
            .join("packages")
            .join("com.util6.external-test"),
    );

    // #322：同版本改内容必须被阻断，并把变更文件与字节差一并报出。
    set_version("1.0.1");
    write_executable(
            "#!/bin/sh\ncat >/dev/null\nprintf '%s\\n' '{\"type\":\"complete\",\"item\":{\"revision\":3}}'\n",
        );
    let not_incremented = promote_conversation_adapter_workspace_package(
        service.conversations(),
        &package_dir,
        &managed_root,
        false,
    )
    .await
    .expect_err("a changed package that keeps its version must be rejected");
    assert_eq!(
        not_incremented.code(),
        "conversation_adapter_version_not_incremented"
    );
    let message = not_incremented.to_string();
    assert!(message.contains("driver.mjs"), "{message}");
    assert!(message.contains("increment `version`"), "{message}");
    assert_eq!(
        workspace_snapshot_dirs(
            &managed_root
                .join("packages")
                .join("com.util6.external-test")
        ),
        snapshot_dirs_after_failure,
        "a rejected version must not add a runtime snapshot"
    );

    // #322：版本倒退必须报错，而不是静默跳过。
    set_version("0.9.0");
    let downgrade = promote_conversation_adapter_workspace_package(
        service.conversations(),
        &package_dir,
        &managed_root,
        false,
    )
    .await
    .expect_err("a downgrade must be rejected");
    assert_eq!(downgrade.code(), "conversation_adapter_version_downgrade");
    assert!(
        downgrade.to_string().contains("lower than"),
        "unexpected downgrade error: {downgrade}"
    );
    let retained_after_rejection = service
        .load_conversation_adapter_package("com.util6.external-test")
        .await
        .expect("load package after rejected downgrade")
        .expect("retained package after rejected downgrade");
    assert_eq!(
        PathBuf::from(retained_after_rejection.install_dir),
        second_install
    );

    drop(service);
    let _ = fs::remove_dir_all(root);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn local_registration_and_unregistration_never_modify_external_package_files() {
    let root = std::env::temp_dir().join(format!("assetiweave-local-package-{}", Uuid::new_v4()));
    let package_dir = root.join("external-package");
    fs::create_dir_all(&package_dir).expect("create local package");
    fs::write(
        package_dir.join("conversation-adapter-package.json"),
        r#"{
  "schema_version": 1,
  "package_id": "com.util6.external-test",
  "name": "External Test",
  "version": "1.0.0",
  "min_core_version": "0.1.0",
  "record_kind": "session",
  "adapter_manifest": "conversation-adapter.json",
  "capabilities": ["probe", "read_session"],
  "runtime": { "protocol": "embedded-js" },
  "changelog": []
}"#,
    )
    .expect("write package manifest");
    fs::write(
        package_dir.join("conversation-adapter.json"),
        r#"{
  "schema_version": 1,
  "id": "external-test",
  "name": "External Test",
  "version": "1.0.0",
  "protocol_version": 1,
  "runtime": { "type": "embedded_js", "entry": "driver.mjs" },
  "capabilities": ["probe", "read_session"],
  "input_kinds": ["directory"]
}"#,
    )
    .expect("write adapter manifest");
    let executable = package_dir.join("driver.mjs");
    fs::write(
        &executable,
        "export function probe() { return { ok: true }; }\n",
    )
    .expect("write adapter driver");
    let discovered =
        discover_local_conversation_adapter_packages(&root).expect("discover local package");
    assert_eq!(discovered.len(), 1);
    assert_eq!(discovered[0].id, "com.util6.external-test");
    assert_eq!(discovered[0].adapter_id.as_deref(), Some("external-test"));
    assert_eq!(
        discovered[0].source.kind,
        ConversationScriptCatalogSourceKind::LocalDirectory
    );
    assert_eq!(discovered[0].source.url, package_dir.to_string_lossy());
    let content_before =
        crate::adapters::runner::validate_conversation_adapter_package_dir(&package_dir)
            .expect("validate external package")
            .content_hash;

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    // Registration promotes into the managed runtime directory. Pin the managed root
    // inside the test tree so the unit suite never writes to the real user home.
    let managed_root = root.join("managed-adapters");
    promote_conversation_adapter_workspace_package_with_options(
        service.conversations(),
        &package_dir,
        &managed_root,
        false,
        &WorkspacePromotionOptions {
            enforce_directory_name: false,
            ..WorkspacePromotionOptions::default()
        },
    )
    .await
    .expect("register local package");
    let registered = service
        .load_conversation_adapter_package("com.util6.external-test")
        .await
        .expect("load package")
        .expect("registered package");
    assert_eq!(
        registered.origin,
        ConversationAdapterPackageOrigin::LocalDirectory
    );

    service
        .unregister_conversation_adapter(ConversationAdapterUnregisterParams {
            adapter_id: "external-test".to_string(),
            dry_run: false,
            yes: true,
        })
        .await
        .expect("unregister local package");

    assert!(package_dir.is_dir());
    assert_eq!(
        crate::adapters::runner::validate_conversation_adapter_package_dir(&package_dir)
            .expect("revalidate external package")
            .content_hash,
        content_before
    );
    assert!(service
        .load_conversation_adapter_package("com.util6.external-test")
        .await
        .expect("load unregistered package")
        .is_none());

    drop(service);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn conversation_script_catalog_uses_reqwest_not_ureq() {
    let source = include_str!("conversation_script_catalog/local_catalog.rs");
    assert!(!source.contains(concat!("ur", "eq::")));
}

#[tokio::test]
async fn list_conversation_adapter_packages_is_resilient_to_individual_package_refresh_failure() {
    let root =
        std::env::temp_dir().join(format!("assetiweave-test-pkg-1-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");

    // Save a package with an invalid install_dir that cannot be refreshed
    let mut broken_package = package("io.broken.adapter", "broken-adapter", "1.0.0");
    broken_package.install_dir = root.join("non_existent_dir").to_string_lossy().to_string();
    service
        .save_conversation_adapter_package(&broken_package)
        .await
        .expect("save broken package");

    // list_conversation_adapter_packages must succeed gracefully without failing whole list query
    let entries = service
        .list_conversation_adapter_packages(ConversationAdapterPackageCatalogParams {
            catalog_url: None,
        })
        .await
        .expect("list conversation adapter packages must be resilient to refresh failures");

    assert!(!entries.is_empty());
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test]
async fn refresh_conversation_adapter_package_runtime_skips_write_when_state_unchanged() {
    let root =
        std::env::temp_dir().join(format!("assetiweave-test-pkg-2-{}", uuid::Uuid::new_v4()));
    let package_dir = root.join("test_pkg");
    fs::create_dir_all(&package_dir).expect("create package dir");

    fs::write(
        package_dir.join("conversation-adapter-package.json"),
        r#"{
  "schema_version": 1,
  "package_id": "com.util6.dirty-test",
  "name": "Dirty Test",
  "version": "1.0.0",
  "min_core_version": "0.1.0",
  "record_kind": "session",
  "adapter_manifest": "conversation-adapter.json",
  "capabilities": ["read_session"],
  "runtime": { "protocol": "embedded-js" },
  "changelog": []
}"#,
    )
    .expect("write package manifest");

    fs::write(
        package_dir.join("conversation-adapter.json"),
        r#"{
  "schema_version": 1,
  "id": "dirty-adapter",
  "name": "Dirty Adapter",
  "version": "1.0.0",
  "protocol_version": 1,
  "runtime": { "type": "embedded_js", "entry": "driver.mjs" },
  "capabilities": ["probe", "read_session"],
  "input_kinds": ["directory"]
}"#,
    )
    .expect("write adapter manifest");

    let executable = package_dir.join("driver.mjs");
    fs::write(
        &executable,
        "export function probe() { return { ok: true }; }\n",
    )
    .expect("write driver");

    let validation =
        crate::adapters::runner::validate_conversation_adapter_package_dir(&package_dir)
            .expect("validate package dir");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");

    let mut pkg = package("com.util6.dirty-test", "dirty-adapter", "1.0.0");
    pkg.install_dir = package_dir.to_string_lossy().to_string();
    pkg.manifest_path = package_dir
        .join("conversation-adapter-package.json")
        .to_string_lossy()
        .to_string();
    pkg.adapter_manifest_path = package_dir
        .join("conversation-adapter.json")
        .to_string_lossy()
        .to_string();
    pkg.installed_content_hash = Some(validation.content_hash.clone());
    pkg.trusted_package_hash = Some(validation.content_hash.clone());
    pkg.runtime_ready = true;
    pkg.runtime_gate_status = ConversationAdapterRuntimeGateStatus::Ready;
    pkg.updated_at = "2026-01-01T00:00:00Z".to_string();

    service
        .save_conversation_adapter_package(&pkg)
        .await
        .expect("save package");

    let mut adp = adapter("dirty-adapter", "1.0.0");
    adp.manifest_path = Some(pkg.adapter_manifest_path.clone());
    adp.executable_path = Some(executable.to_string_lossy().to_string());

    // First refresh: state unchanged, pkg.updated_at should remain unchanged in database
    service
        .refresh_conversation_adapter_package_runtime(&mut pkg, Some(&adp))
        .await
        .expect("refresh runtime");

    let loaded = service
        .load_conversation_adapter_package("com.util6.dirty-test")
        .await
        .expect("load package")
        .expect("package exists");

    assert_eq!(
        loaded.updated_at, "2026-01-01T00:00:00Z",
        "DB write must be skipped when state is unchanged"
    );
    let _ = fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn workspace_promotion_freezes_the_effective_common_scripts_into_the_snapshot() {
    let root =
        std::env::temp_dir().join(format!("assetiweave-workspace-common-{}", Uuid::new_v4()));
    let package_dir = root.join("workspace").join("common-policy");
    let managed_root = root.join("managed");
    fs::create_dir_all(&package_dir).expect("create workspace package");
    fs::write(
        package_dir.join("conversation-adapter-package.json"),
        r#"{
  "schema_version": 1,
  "package_id": "com.util6.common-policy",
  "name": "Common Policy",
  "version": "1.0.0",
  "min_core_version": "0.1.0",
  "record_kind": "session",
  "adapter_manifest": "conversation-adapter.json",
  "capabilities": ["probe", "read_session"],
  "runtime": { "protocol": "embedded-js" },
  "changelog": []
}"#,
    )
    .expect("write package manifest");
    fs::write(
        package_dir.join("conversation-adapter.json"),
        r#"{
  "schema_version": 1,
  "id": "common-policy",
  "name": "Common Policy",
  "version": "1.0.0",
  "protocol_version": 1,
  "runtime": { "type": "embedded_js", "entry": "driver.mjs" },
  "capabilities": ["probe", "read_session"],
  "input_kinds": ["directory"]
}"#,
    )
    .expect("write adapter manifest");
    let executable = package_dir.join("driver.mjs");
    fs::write(
        &executable,
        "export function probe() { return { revision: 1 }; }\n",
    )
    .expect("write driver");
    fs::write(package_dir.join("payload-policy.mjs"), "bundled policy\n")
        .expect("write bundled policy");
    fs::write(
        package_dir.join("shell-projector.cjs"),
        "bundled projector\n",
    )
    .expect("write bundled projector");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    let common_dir = managed_root.join("common");
    fs::create_dir_all(&common_dir).expect("create managed common dir");
    fs::write(common_dir.join("payload-policy.mjs"), "legacy common\n")
        .expect("write legacy policy");
    fs::write(
        common_dir.join("shell-projector.cjs"),
        "// legacy common projector\n",
    )
    .expect("write legacy projector");

    let promoted = promote_conversation_adapter_workspace_package(
        service.conversations(),
        &package_dir,
        &managed_root,
        false,
    )
    .await
    .expect("promote workspace");
    let install_dir = PathBuf::from(
        promoted["package"]["install_dir"]
            .as_str()
            .expect("install dir"),
    );

    assert_eq!(
        fs::read_to_string(install_dir.join("payload-policy.mjs")).expect("read snapshot policy"),
        "bundled policy\n",
        "ADR-0030 promotion must never overlay legacy common/ scripts into plugin snapshots"
    );
    assert_eq!(
        fs::read_to_string(install_dir.join("shell-projector.cjs"))
            .expect("read snapshot projector"),
        "bundled projector\n",
        "ADR-0030 promotion must never overlay legacy common/ scripts into plugin snapshots"
    );
    assert!(
        !common_dir.join("reproject-runner.mjs").exists(),
        "promotion must no longer materialize legacy common/ reproject-runner.mjs"
    );

    drop(service);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn discover_workspace_dirs_skips_reserved_managed_entries() {
    let root = std::env::temp_dir().join(format!("aiw-202-discover-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create managed root");
    for name in [
        "packages",
        "staging",
        "common",
        "runtime",
        ".dev-sync-temp",
        "codex",
    ] {
        let dir = root.join(name);
        fs::create_dir_all(&dir).expect("create candidate dir");
        fs::write(dir.join("conversation-adapter-package.json"), "{}")
            .expect("write package marker");
    }

    let discovered = discover_conversation_adapter_workspace_dirs(&root)
        .expect("discover workspace directories");
    assert_eq!(
        discovered,
        vec![root.join("codex")],
        "reserved infrastructure directories and hidden transfer dirs must never be promoted as workspaces"
    );

    let _ = fs::remove_dir_all(root);
}

#[tokio::test]
async fn developer_upgrade_probes_with_repo_wrappers_and_leaves_managed_clean_on_failure() {
    let root = std::env::temp_dir().join(format!("aiw-dev-upgrade-order-{}", Uuid::new_v4()));
    let repo_adapters = root.join("repo/builtin-assets/adapters");
    let cleaning_dir = repo_adapters.join("cleaning");
    let wrapper_dir = repo_adapters.join("wrappers/shared-lib");
    let ok_driver = repo_adapters.join("drivers/demo-ok");
    let fail_driver = repo_adapters.join("drivers/demo-fail");
    let db_path = root.join("app.db");

    fs::create_dir_all(&cleaning_dir).unwrap();
    fs::create_dir_all(&wrapper_dir).unwrap();
    fs::create_dir_all(&ok_driver).unwrap();
    fs::create_dir_all(&fail_driver).unwrap();

    // Minimal cleaning core
    crate::adapters::runner::embedded_js::cleaning_runtime::materialize_cleaning_runtime_scripts_at(
        &cleaning_dir,
    )
    .unwrap();

    // Minimal wrapper lib imported via `../../wrappers/shared-lib/wrapper.mjs`
    fs::write(
        wrapper_dir.join("conversation-adapter.json"),
        r#"{
  "schema_version": 1,
  "id": "shared-lib",
  "name": "Shared Lib",
  "version": "0.1.0",
  "protocol_version": 1,
  "kind": "wrapper",
  "wraps": ["demo-ok", "demo-fail"],
  "runtime": { "type": "embedded_js", "entry": "wrapper.mjs" },
  "capabilities": ["probe"],
  "input_kinds": ["directory"]
}"#,
    )
    .unwrap();
    fs::write(
        wrapper_dir.join("wrapper.mjs"),
        "export function helper() { return { ok: true }; }\n",
    )
    .unwrap();

    let pkg_json = |id: &str| {
        format!(
            r#"{{
  "schema_version": 1,
  "package_id": "com.example.{id}",
  "adapter_id": "{id}",
  "name": "{id}",
  "version": "1.0.0",
  "min_core_version": "0.1.0",
  "record_kind": "session",
  "adapter_manifest": "conversation-adapter.json",
  "capabilities": ["probe", "read_session"],
  "runtime": {{ "protocol": "embedded-js" }},
  "changelog": []
}}"#
        )
    };
    let manifest_json = |id: &str| {
        format!(
            r#"{{
  "schema_version": 1,
  "id": "{id}",
  "name": "{id}",
  "version": "1.0.0",
  "protocol_version": 1,
  "kind": "driver",
  "runtime": {{ "type": "embedded_js", "entry": "driver.mjs" }},
  "capabilities": ["probe", "read_session"],
  "input_kinds": ["directory"]
}}"#
        )
    };
    fs::write(
        ok_driver.join("conversation-adapter-package.json"),
        pkg_json("demo-ok"),
    )
    .unwrap();
    fs::write(
        ok_driver.join("conversation-adapter.json"),
        manifest_json("demo-ok"),
    )
    .unwrap();
    fs::write(
        ok_driver.join("driver.mjs"),
        "import { helper } from '../../wrappers/shared-lib/wrapper.mjs';\nexport function probe() { return helper(); }\nexport function readSession() { return { sessions: [] }; }\n",
    )
    .unwrap();

    let service = AppService::open_with_db_path(db_path).await.unwrap();
    let managed_root = service.kernel.config().conversation_adapter_dir();
    assert!(!managed_root.join("wrappers").exists());

    // 1. Add a failing sibling package; stage A must abort before syncing `cleaning/` or `wrappers/`.
    fs::write(
        fail_driver.join("conversation-adapter-package.json"),
        pkg_json("demo-fail"),
    )
    .unwrap();
    fs::write(
        fail_driver.join("conversation-adapter.json"),
        manifest_json("demo-fail"),
    )
    .unwrap();
    fs::write(
        fail_driver.join("driver.mjs"),
        "export function probe() { throw new Error('intentional probe boom'); }\nexport function readSession() { return { sessions: [] }; }\n",
    )
    .unwrap();

    let err = service
        .conversations()
        .upgrade_conversation_adapter_workspace(
            crate::params::ConversationAdapterWorkspaceUpgradeParams {
                developer: true,
                source_dir: Some(root.join("repo").to_string_lossy().to_string()),
                package_dir: None,
                dry_run: false,
                yes: true,
            },
        )
        .await
        .expect_err("failing package must abort upgrade");
    assert!(err.to_string().contains("intentional probe boom"), "{err}");
    assert!(!managed_root.join("wrappers/shared-lib").exists());
    assert!(!managed_root.join("cleaning/pipeline.mjs").exists());

    // 2. Remove failing package; empty managed home must succeed probing via repo `wrappers/`.
    fs::remove_dir_all(&fail_driver).unwrap();
    let ok = service
        .conversations()
        .upgrade_conversation_adapter_workspace(
            crate::params::ConversationAdapterWorkspaceUpgradeParams {
                developer: true,
                source_dir: Some(root.join("repo").to_string_lossy().to_string()),
                package_dir: None,
                dry_run: false,
                yes: true,
            },
        )
        .await
        .expect("developer upgrade must pass on empty home");
    assert_eq!(ok["developer_synced"], true);
    assert!(managed_root
        .join("wrappers/shared-lib/wrapper.mjs")
        .is_file());
    assert!(managed_root.join("cleaning/pipeline.mjs").is_file());

    drop(service);
    let _ = fs::remove_dir_all(root);
}
