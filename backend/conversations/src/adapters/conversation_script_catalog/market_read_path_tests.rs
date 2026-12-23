//! #339：市场读路径（列表 / 刷新目录 / 检查更新 / 版本历史）的端到端验收。
//!
//! 每个用例都跑在**隔离实例**上：临时数据库 + 由数据库同级目录派生的 home
//! （`AppService::open_with_db_path` 不会读取 `~/.assetiweave`），目录来源一律是
//! 本地目录或回环 mock，绝不出网。

#[cfg(test)]
use crate::test_harness::AppService;

use crate::params::{
    ConversationAdapterCatalogRefreshParams, ConversationAdapterLocalRegisterParams,
    ConversationAdapterPackageCatalogParams, ConversationAdapterPackageReleaseListParams,
    ConversationAdapterPackageUpdateCheckParams,
};
use chrono::Utc;
use serde_json::Value;

use crate::adapters::conversation_adapter_catalog_v2_registry::mock;
use crate::model::InstallSourceKind;
use plugin_manager::UpdateStatus;
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

// ---------------------------------------------------------------- fixtures

fn temp_root(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("aiw-339-{label}-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create temp root");
    root
}

async fn open_service(root: &Path) -> AppService {
    AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open isolated service")
}

/// 写一个可注册的适配器包目录。
fn write_package_dir(dir: &Path, package_id: &str, adapter_id: &str, version: &str) {
    use std::os::unix::fs::PermissionsExt;

    fs::create_dir_all(dir).expect("create package dir");
    fs::write(
        dir.join("conversation-adapter-package.json"),
        format!(
            r#"{{
  "schema_version": 1,
  "package_id": "{package_id}",
  "name": "Market Read Path Fixture",
  "version": "{version}",
  "min_core_version": "0.1.0",
  "record_kind": "session",
  "adapter_manifest": "conversation-adapter.json",
  "capabilities": ["probe", "read_session"],
  "runtime": {{ "protocol": "stdio-ndjson-v1" }},
  "changelog": []
}}"#
        ),
    )
    .expect("write package manifest");
    fs::write(
        dir.join("conversation-adapter.json"),
        format!(
            r#"{{
  "schema_version": 1,
  "id": "{adapter_id}",
  "name": "Market Read Path Fixture",
  "version": "{version}",
  "protocol_version": 1,
  "command": ["adapter.sh"],
  "capabilities": ["probe", "read_session"],
  "input_kinds": ["directory"]
}}"#
        ),
    )
    .expect("write adapter manifest");
    let executable = dir.join("adapter.sh");
    fs::write(
        &executable,
        "#!/bin/sh\ncat >/dev/null\nprintf '%s\\n' '{\"type\":\"complete\",\"item\":{\"revision\":1}}'\n",
    )
    .expect("write adapter script");
    let mut permissions = fs::metadata(&executable)
        .expect("adapter metadata")
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&executable, permissions).expect("make adapter executable");
}

async fn register_local(service: &AppService, dir: &Path) {
    service
        .register_conversation_adapter_local(ConversationAdapterLocalRegisterParams {
            package_dir: dir.to_string_lossy().to_string(),
            origin: crate::model::ConversationAdapterPackageOrigin::LocalDirectory,
            source_url: None,
            git_ref: None,
            git_commit: None,
            dry_run: false,
            yes: true,
        })
        .await
        .expect("register local package");
}

/// 写一份 Catalog v1 文件，只含一个 GitHub 来源条目。
fn write_legacy_catalog(path: &Path, package_id: &str, adapter_id: &str, version: &str) {
    let catalog = serde_json::json!({
        "schema_version": 1,
        "items": [{
            "id": package_id,
            "name": "Market Read Path Fixture",
            "version": version,
            "record_kind": "session",
            "provider": "fixture",
            "adapter_id": adapter_id,
            "manifest_file": "conversation-adapter.json",
            "source": {
                "type": "github",
                "url": format!("https://github.com/util6/assetiweave/tree/main/builtin-assets/adapters/{adapter_id}")
            }
        }]
    });
    fs::write(path, catalog.to_string()).expect("write legacy catalog");
}

/// 写一份 Catalog v2 本地目录源（index + 单包 history）。
fn write_source_dir(root: &Path, package_id: &str, adapter_id: &str, version: &str) -> PathBuf {
    let source_dir = root.join(format!("plugins-{package_id}"));
    fs::create_dir_all(source_dir.join("history")).expect("create source dir");
    fs::write(
        source_dir.join("index.json"),
        mock::sample_index(&[(package_id, adapter_id, version)]),
    )
    .expect("write index");
    fs::write(
        source_dir
            .join("history")
            .join(format!("{package_id}.json")),
        mock::sample_history(package_id, adapter_id, version),
    )
    .expect("write history");
    source_dir
}

async fn list_entry(service: &AppService, catalog_url: Option<&str>, package_id: &str) -> Value {
    let entries = service
        .list_conversation_adapter_packages(ConversationAdapterPackageCatalogParams {
            catalog_url: catalog_url.map(str::to_string),
        })
        .await
        .expect("list conversation adapter packages");
    let entry = entries
        .into_iter()
        .find(|entry| entry.item.package_id() == package_id)
        .unwrap_or_else(|| panic!("catalog entry missing for {package_id}"));
    serde_json::to_value(&entry).expect("serialize catalog entry")
}

// ------------------------------------------------------------------- tests

#[tokio::test(flavor = "multi_thread")]
async fn market_list_developer_package_at_the_published_version_shows_no_update() {
    let root = temp_root("list-up-to-date");
    let package_id = "com.assetiweave.market-fixture";
    let workspace = root.join("workspace");
    write_package_dir(&workspace, package_id, "market-fixture", "1.2.3");
    let service = open_service(&root).await;
    register_local(&service, &workspace).await;

    let catalog = root.join("catalog.json");
    write_legacy_catalog(&catalog, package_id, "market-fixture", "1.2.3");

    let entry = list_entry(&service, Some(&catalog.to_string_lossy()), package_id).await;
    assert_eq!(entry["install_source"], "developer");
    assert_eq!(entry["update_status"]["state"], "upToDate");
    assert_eq!(
        entry["update_available"], false,
        "a developer package already at the published version is not an update"
    );
    assert_eq!(entry["ahead_of_release"], false);
    assert_eq!(entry["status"], "local_registered");

    drop(service);
    let _ = fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn market_list_developer_build_metadata_never_fakes_an_update() {
    // `1.2.3+dev.abc` 与 `1.2.3` 是同一个 SemVer 优先级。老实现按字符串比较，
    // 于是每个带构建元数据的开发包都永远「可更新」——#339 的回归点。
    let root = temp_root("list-build-metadata");
    let package_id = "com.assetiweave.market-fixture";
    let workspace = root.join("workspace");
    write_package_dir(&workspace, package_id, "market-fixture", "1.2.3+dev.abc");
    let service = open_service(&root).await;
    register_local(&service, &workspace).await;

    let catalog = root.join("catalog.json");
    write_legacy_catalog(&catalog, package_id, "market-fixture", "1.2.3");

    let entry = list_entry(&service, Some(&catalog.to_string_lossy()), package_id).await;
    assert_eq!(entry["update_status"]["state"], "upToDate");
    assert_eq!(
        entry["update_available"], false,
        "build metadata must not be mistaken for a newer version"
    );

    drop(service);
    let _ = fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn market_list_developer_package_ahead_of_the_published_version_is_ahead_of_remote() {
    let root = temp_root("list-ahead");
    let package_id = "com.assetiweave.market-fixture";
    let workspace = root.join("workspace");
    write_package_dir(&workspace, package_id, "market-fixture", "2.0.0");
    let service = open_service(&root).await;
    register_local(&service, &workspace).await;

    let catalog = root.join("catalog.json");
    write_legacy_catalog(&catalog, package_id, "market-fixture", "1.5.0");

    let entry = list_entry(&service, Some(&catalog.to_string_lossy()), package_id).await;
    assert_eq!(entry["update_status"]["state"], "aheadOfRemote");
    assert_eq!(
        entry["update_status"]["local"], "2.0.0",
        "the ahead-of-remote state carries the locally installed version"
    );
    assert_eq!(
        entry["item"]["version"], "1.5.0",
        "and the same element still carries the published version"
    );
    assert_eq!(
        entry["update_available"], false,
        "being ahead of the market is never an update"
    );
    assert_eq!(entry["ahead_of_release"], true);

    drop(service);
    let _ = fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn market_list_uninstalled_catalog_entry_reports_registry_source() {
    let root = temp_root("list-registry-source");
    let service = open_service(&root).await;

    let catalog = root.join("catalog.json");
    write_legacy_catalog(
        &catalog,
        "com.assetiweave.market-fixture",
        "market-fixture",
        "1.0.0",
    );

    let entry = list_entry(
        &service,
        Some(&catalog.to_string_lossy()),
        "com.assetiweave.market-fixture",
    )
    .await;
    assert_eq!(entry["installed"], false);
    assert_eq!(
        entry["install_source"], "registry",
        "a catalog package installs from the market, not from a workspace"
    );
    assert_eq!(entry["update_status"]["state"], "upToDate");

    drop(service);
    let _ = fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn market_check_updates_reports_install_source_and_four_state() {
    let root = temp_root("check-updates");
    let package_id = "com.assetiweave.market-fixture";
    let workspace = root.join("workspace");
    write_package_dir(&workspace, package_id, "market-fixture", "1.2.3");
    let service = open_service(&root).await;
    register_local(&service, &workspace).await;
    let source_dir = write_source_dir(&root, package_id, "market-fixture", "1.2.3");

    let statuses = service
        .check_conversation_adapter_package_updates(ConversationAdapterPackageUpdateCheckParams {
            catalog_url: None,
            source_dir: Some(source_dir.to_string_lossy().to_string()),
            force: true,
        })
        .await
        .expect("check conversation adapter package updates");
    let status = statuses
        .into_iter()
        .find(|status| status.package_id == package_id)
        .expect("update status for the registered package");
    assert_eq!(status.install_source, InstallSourceKind::Developer);
    assert_eq!(status.update_status, UpdateStatus::UpToDate);
    assert!(
        !status.update_available,
        "the update check must not advertise an update for a package that is already current"
    );

    drop(service);
    let _ = fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn market_releases_carry_install_source_and_four_state() {
    let root = temp_root("releases");
    let package_id = "com.assetiweave.market-fixture";
    let workspace = root.join("workspace");
    write_package_dir(&workspace, package_id, "market-fixture", "2.0.0");
    let service = open_service(&root).await;
    register_local(&service, &workspace).await;
    let source_dir = write_source_dir(&root, package_id, "market-fixture", "1.5.0");

    let releases = service
        .list_conversation_adapter_package_releases(ConversationAdapterPackageReleaseListParams {
            catalog_url: None,
            source_dir: Some(source_dir.to_string_lossy().to_string()),
            package_id: package_id.to_string(),
            refresh: true,
        })
        .await
        .expect("list releases");
    assert_eq!(releases.len(), 1, "one published release in the fixture");
    let release = &releases[0];
    assert_eq!(release.install_source, Some(InstallSourceKind::Developer));
    assert_eq!(
        release.update_status,
        Some(UpdateStatus::AheadOfRemote {
            local: plugin_manager::Version::parse("2.0.0").expect("semver")
        }),
        "the version dialog must see the same four states as the list"
    );

    drop(service);
    let _ = fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn market_refresh_reports_offline_with_cache_age() {
    let root = temp_root("refresh-offline");
    let service = open_service(&root).await;
    let package_id = "com.assetiweave.market-fixture";
    let index = mock::sample_index(&[(package_id, "market-fixture", "1.5.0")]);
    let history = mock::sample_history(package_id, "market-fixture", "1.5.0");
    let host = format!("history/{package_id}.json");
    let mut server =
        mock::MockRegistry::start(&[("index.json", index.as_str()), (&host, history.as_str())]);
    let catalog_url = server.url("index.json");

    service
        .refresh_conversation_adapter_catalogs(ConversationAdapterCatalogRefreshParams {
            catalog_url: Some(catalog_url.clone()),
            source_dir: None,
            force: true,
        })
        .await
        .expect("prime the registry cache");

    server.shutdown();
    let offline = service
        .refresh_conversation_adapter_catalogs(ConversationAdapterCatalogRefreshParams {
            catalog_url: Some(catalog_url),
            source_dir: None,
            force: true,
        })
        .await
        .expect("an offline refresh must fall back to the cached catalog");
    assert_eq!(offline.len(), 1);
    match offline[0].update_status.as_ref() {
        Some(UpdateStatus::Offline { cached_at }) => {
            assert!(*cached_at <= Utc::now(), "the cache age must be real");
        }
        other => panic!("offline + cache must report Offline {{ cached_at }}, got {other:?}"),
    }

    drop(service);
    let _ = fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn market_list_without_catalog_url_surfaces_cached_v2_releases_after_refresh() {
    let root = temp_root("list-cached-v2");
    let service = open_service(&root).await;
    let package_id = "com.assetiweave.market-fixture";
    let index = mock::sample_index(&[(package_id, "market-fixture", "1.5.0")]);
    let history = mock::sample_history(package_id, "market-fixture", "1.5.0");
    let host = format!("history/{package_id}.json");
    let server =
        mock::MockRegistry::start(&[("index.json", index.as_str()), (&host, history.as_str())]);
    let catalog_url = server.url("index.json");

    service
        .refresh_conversation_adapter_catalogs(ConversationAdapterCatalogRefreshParams {
            catalog_url: Some(catalog_url),
            source_dir: None,
            force: true,
        })
        .await
        .expect("prime the registry cache");

    let entry = list_entry(&service, None, package_id).await;
    assert_eq!(entry["item"]["id"], package_id);
    assert_eq!(entry["item"]["version"], "1.5.0");
    assert_eq!(entry["status"], "not_installed");

    drop(service);
    let _ = fs::remove_dir_all(root);
}
