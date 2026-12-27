#[cfg(test)]
use crate::test_harness::AppService;
use std::fs;
use std::path::Path;

use super::*;
use crate::adapters::conversation_script_catalog::{
    load_conversation_script_catalog, resolve_conversation_adapter_package_catalog_entries,
    ConversationScriptCatalog,
};
use crate::model::ConversationAdapterPackageRecordKind;
use uuid::Uuid;

#[test]
fn catalog_v2_rejects_mutable_or_invalid_release_identity() {
    assert!(validate_catalog_package_id("com.util6.codex-session").is_ok());
    assert!(validate_catalog_package_id("../codex").is_err());
    assert!(semver_is_newer("1.1.0", "1.0.9"));
    assert!(!semver_is_newer("1.0.0", "1.0.0"));
}

#[test]
fn catalog_source_precedence_is_explicit_url_then_source_dir_then_default() {
    let dir = std::env::temp_dir().join(format!("assetiweave-source-dir-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).expect("create source dir fixture");
    let dir_text = dir.to_string_lossy().to_string();

    // An explicit URL always wins over a source directory.
    assert_eq!(
        resolve_catalog_v2_source(Some("https://example.test/index.json"), Some(&dir_text))
            .expect("explicit url"),
        "https://example.test/index.json"
    );
    // A source directory normalizes to the index document inside it, so relative
    // history URLs resolve against the directory rather than its parent.
    assert_eq!(
        resolve_catalog_v2_source(None, Some(&dir_text)).expect("source dir"),
        dir.join("index.json").to_string_lossy().to_string()
    );
    // Nothing supplied → the published registry.
    assert_eq!(
        resolve_catalog_v2_source(None, None).expect("default"),
        DEFAULT_CATALOG_V2_URL
    );
    assert_eq!(
        normalized_catalog_v2_url(None),
        DEFAULT_CATALOG_V2_URL,
        "the default catalog must live in the plugins repository"
    );
    assert!(
        DEFAULT_CATALOG_V2_URL.contains("assetiweave-plugins"),
        "the core binary must not point at its own checked-in assets"
    );
    // A missing source directory is a user error, not a silent fallback.
    let error = resolve_catalog_v2_source(None, Some(&format!("{dir_text}/missing")))
        .expect_err("missing source dir");
    assert!(error.to_string().contains("source directory was not found"));

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn catalog_chain_embeds_no_plugin_assets_and_uses_no_blocking_http() {
    // #337 acceptance: the shipped binary contains no catalog JSON and the whole
    // catalog chain is async. A source-level guard keeps the embed from coming
    // back the next time someone "fixes" an offline test.
    let sources = [
        (
            "conversation_adapter_catalog_v2_fetch.rs",
            include_str!("conversation_adapter_catalog_v2_fetch.rs"),
        ),
        (
            "conversation_adapter_catalog_v2.rs",
            include_str!("conversation_adapter_catalog_v2.rs"),
        ),
        (
            "conversation_adapter_catalog_v2_registry.rs",
            include_str!("conversation_adapter_catalog_v2_registry.rs"),
        ),
        (
            "legacy_catalog.rs",
            include_str!("conversation_script_catalog/legacy_catalog.rs"),
        ),
    ];
    for (name, source) in sources {
        assert!(
            !source.contains(concat!("include", "_str!")),
            "{name} must not embed plugin assets"
        );
        assert!(
            !source.contains(concat!("reqwest", "::blocking")),
            "{name} must stay asynchronous"
        );
        assert!(
            !source.contains(concat!("builtin", "-assets")),
            "{name} must not read the checkout's own asset tree"
        );
    }
    assert!(
        !include_str!("conversation_adapter_catalog_v2_fetch.rs")
            .contains(concat!("bundled", "_catalog_document")),
        "the embedded catalog fallback must not return"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn local_catalog_v2_refresh_caches_history_and_changelog() {
    let root = std::env::temp_dir().join(format!("assetiweave-catalog-v2-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create Catalog v2 test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    let index_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("backend root")
        .parent()
        .expect("workspace root")
        .join("builtin-assets/index.json");

    let releases = service
        .refresh_conversation_adapter_catalogs(ConversationAdapterCatalogRefreshParams {
            catalog_url: Some(index_path.to_string_lossy().to_string()),
            source_dir: None,
            force: true,
        })
        .await
        .expect("refresh local Catalog v2");

    let index: Value = serde_json::from_str(&fs::read_to_string(&index_path).unwrap()).unwrap();
    let expected_release_count = index["packages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|package| {
            let history_path = index_path
                .parent()
                .unwrap()
                .join(package["history_url"].as_str().unwrap());
            let history: Value =
                serde_json::from_str(&fs::read_to_string(history_path).unwrap()).unwrap();
            history["releases"].as_array().unwrap().len()
        })
        .sum::<usize>();
    assert_eq!(releases.len(), expected_release_count);
    assert!(releases
        .iter()
        .all(|release| release.catalog_url == index_path.to_string_lossy()));
    assert!(releases
        .iter()
        .all(|release| !release.changelog_markdown.is_empty()));
    assert!(releases.iter().all(release_is_core_compatible));

    drop(service);
    let _ = fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn source_directory_drives_the_market_without_any_network() {
    use conversation_adapter_catalog_v2_registry::mock::{sample_history, sample_index};

    let root = std::env::temp_dir().join(format!("assetiweave-source-market-{}", Uuid::new_v4()));
    let source_dir = root.join("plugins");
    fs::create_dir_all(source_dir.join("history")).expect("create local plugin source");
    let package_id = "com.example.alpha";
    fs::write(
        source_dir.join("index.json"),
        sample_index(&[(package_id, "alpha", "1.0.0")]),
    )
    .expect("write local index");
    fs::write(
        source_dir
            .join("history")
            .join(format!("{package_id}.json")),
        sample_history(package_id, "alpha", "1.0.0"),
    )
    .expect("write local history");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    let releases = service
        .refresh_conversation_adapter_catalogs(ConversationAdapterCatalogRefreshParams {
            catalog_url: None,
            source_dir: Some(source_dir.to_string_lossy().to_string()),
            force: true,
        })
        .await
        .expect("refresh from a local source directory");

    assert_eq!(releases.len(), 1);
    assert_eq!(releases[0].package_id, package_id);
    assert_eq!(
        releases[0].catalog_url,
        source_dir.join("index.json").to_string_lossy().to_string(),
        "the catalog is keyed by the normalized local index path"
    );

    // The listing the market renders is the same document, read back from the DB.
    let listed = service
        .list_conversation_adapter_package_releases(ConversationAdapterPackageReleaseListParams {
            catalog_url: None,
            source_dir: Some(source_dir.to_string_lossy().to_string()),
            package_id: package_id.to_string(),
            refresh: false,
        })
        .await
        .expect("list releases from the local source");
    assert_eq!(listed.len(), 1);

    drop(service);
    let _ = fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn first_run_offline_reports_an_actionable_error_instead_of_a_catalog() {
    use conversation_adapter_catalog_v2_registry::mock::unreachable_url;

    let root = std::env::temp_dir().join(format!("assetiweave-offline-first-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create offline test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");

    let error = service
        .refresh_conversation_adapter_catalogs(ConversationAdapterCatalogRefreshParams {
            catalog_url: Some(unreachable_url("index.json")),
            source_dir: None,
            force: true,
        })
        .await
        .expect_err("an offline first run must fail, never show an embedded catalog");

    assert_eq!(error.code(), "plugin_registry_offline_without_cache");
    let view = error.view();
    assert!(view.retryable);
    let hint = view
        .details
        .as_deref()
        .and_then(|details| details.get("recovery_hint"))
        .and_then(|hint| hint.as_str())
        .unwrap_or_default();
    assert!(
        hint.contains("--source-dir"),
        "the offline error must point at local import: {hint}"
    );

    drop(service);
    let _ = fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_catalog_is_fetched_asynchronously_and_stays_browsable_offline() {
    use conversation_adapter_catalog_v2_registry::mock::{
        sample_history, sample_index, MockRegistry,
    };

    let root = std::env::temp_dir().join(format!("assetiweave-catalog-remote-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create remote catalog test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");

    let package_id = "com.example.alpha";
    let index = sample_index(&[(package_id, "alpha", "1.0.0")]);
    let history = sample_history(package_id, "alpha", "1.0.0");
    let host = format!("history/{package_id}.json");
    let mut server =
        MockRegistry::start(&[("index.json", index.as_str()), (&host, history.as_str())]);
    let catalog_url = server.url("index.json");

    let releases = service
        .refresh_conversation_adapter_catalogs(ConversationAdapterCatalogRefreshParams {
            catalog_url: Some(catalog_url.clone()),
            source_dir: None,
            force: true,
        })
        .await
        .expect("refresh over the registry client");
    assert_eq!(releases.len(), 1);
    assert_eq!(releases[0].package_id, package_id);
    let paths = server
        .requests()
        .into_iter()
        .map(|request| request.path)
        .collect::<Vec<_>>();
    assert!(
        paths.contains(&"index.json".to_string()),
        "the index must be fetched from the registry: {paths:?}"
    );

    server.shutdown();
    // Cached rows remain browsable without a network.
    let listed = service
        .list_conversation_adapter_package_releases(ConversationAdapterPackageReleaseListParams {
            catalog_url: Some(catalog_url.clone()),
            source_dir: None,
            package_id: package_id.to_string(),
            refresh: false,
        })
        .await
        .expect("list cached releases offline");
    assert_eq!(listed.len(), 1);
    assert!(listed[0].fetched_at.contains('T'), "cache age is reported");

    // A forced refresh degrades to the on-disk ETag cache instead of failing.
    let refreshed = service
        .refresh_conversation_adapter_catalogs(ConversationAdapterCatalogRefreshParams {
            catalog_url: Some(catalog_url),
            source_dir: None,
            force: true,
        })
        .await
        .expect("forced refresh must reuse the registry cache");
    assert_eq!(refreshed.len(), 1);

    drop(service);
    let _ = fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn exact_compatible_release_can_be_selected_for_install_preview() {
    let root = std::env::temp_dir().join(format!("assetiweave-release-select-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create release selection root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    let index_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("backend root")
        .parent()
        .expect("workspace root")
        .join("builtin-assets/index.json");

    let preview = service
        .install_conversation_adapter_package(ConversationAdapterPackageInstallParams {
            catalog_url: Some(index_path.to_string_lossy().to_string()),
            source_dir: None,
            package_id: "com.assetiweave.codex-session".to_string(),
            version: Some("1.0.1".to_string()),
            dry_run: true,
            yes: false,
        })
        .await
        .expect("preview exact release install");

    assert_eq!(preview["package_id"], "com.assetiweave.codex-session");
    assert!(preview["install_path"].as_str().is_some_and(|path| {
        let normalized = path.replace('\\', "/");
        normalized.ends_with("/versions/1.0.1")
    }));

    drop(service);
    let _ = fs::remove_dir_all(root);
}

fn builtin_assets_path(relative: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("backend root")
        .parent()
        .expect("workspace root")
        .join("builtin-assets")
        .join(relative)
}

/// The published Catalog v1 document, read from disk.
///
/// The core binary no longer embeds it (#337); these tests read the checkout's
/// copy explicitly, which is exactly the "explicit local catalog" contract the
/// loader now offers.
fn published_legacy_catalog() -> ConversationScriptCatalog {
    let path = builtin_assets_path("catalog.json");
    load_conversation_script_catalog(Some(&path.to_string_lossy()))
        .expect("load published Catalog v1 from disk")
}

fn published_catalog_v2_index() -> (CatalogV2Index, std::path::PathBuf) {
    let path = builtin_assets_path("index.json");
    let index: CatalogV2Index = serde_json::from_str(
        &fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {path:?}: {error}")),
    )
    .expect("parse published Catalog v2 index");
    (index, path)
}

fn published_history(package_id: &str) -> CatalogV2History {
    let path = builtin_assets_path(&format!("history/{package_id}.json"));
    serde_json::from_str(
        &fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {path:?}: {error}")),
    )
    .expect("parse published Catalog v2 history")
}

/// Every directory under `builtin-assets/adapters/drivers` that ships a package manifest
/// is an installable driver adapter and must therefore be discovered from this listing.
fn builtin_adapter_directories() -> Vec<(String, std::path::PathBuf)> {
    let adapters_root = builtin_assets_path("adapters/drivers");
    let mut directories = fs::read_dir(&adapters_root)
        .expect("read builtin-assets/adapters/drivers")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.join("conversation-adapter-package.json").is_file())
        .collect::<Vec<_>>();
    directories.sort();
    assert!(
        !directories.is_empty(),
        "no conversation adapter package directories found under {}",
        adapters_root.display()
    );
    directories
        .into_iter()
        .map(|path| {
            let adapter_id = path
                .file_name()
                .and_then(|name| name.to_str())
                .expect("adapter directory name is valid UTF-8")
                .to_string();
            (adapter_id, path)
        })
        .collect()
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(
        &fs::read_to_string(path)
            .unwrap_or_else(|error| panic!("read {} failed: {error}", path.display())),
    )
    .unwrap_or_else(|error| panic!("parse {} failed: {error}", path.display()))
}

#[test]
fn published_catalogs_cover_every_adapter_directory() {
    let mut problems = Vec::new();

    let legacy = published_legacy_catalog();
    let (index, _) = published_catalog_v2_index();

    for (adapter_id, directory) in builtin_adapter_directories() {
        let manifest = read_json(&directory.join("conversation-adapter-package.json"));
        let package_id = manifest["package_id"]
            .as_str()
            .expect("package_id is a string")
            .to_string();

        if !legacy.items.iter().any(|item| item.id == package_id) {
            problems.push(format!(
                "{package_id}: missing from builtin-assets/catalog.json (v1)"
            ));
        }
        if !index
            .packages
            .iter()
            .any(|package| package.package_id == package_id)
        {
            problems.push(format!(
                "{package_id}: missing from builtin-assets/index.json (v2)"
            ));
        }
        if !builtin_assets_path(&format!("history/{package_id}.json")).is_file() {
            problems.push(format!(
                "{package_id}: missing history/{package_id}.json from the published Catalog v2"
            ));
        } else {
            let history = published_history(&package_id);
            if history.adapter_id != adapter_id {
                problems.push(format!(
                    "{package_id}: history adapter_id {} does not match directory {adapter_id}",
                    history.adapter_id
                ));
            }
        }
    }

    for item in &legacy.items {
        let adapter_id = item.adapter_id.as_deref().unwrap_or(item.id.as_str());
        if !builtin_assets_path("adapters/drivers")
            .join(adapter_id)
            .is_dir()
        {
            problems.push(format!(
                "{}: Catalog v1 item has no builtin-assets/adapters/drivers/{adapter_id} directory",
                item.id
            ));
        }
    }
    for package in &index.packages {
        let history = published_history(&package.package_id);
        if !builtin_assets_path("adapters/drivers")
            .join(&history.adapter_id)
            .is_dir()
        {
            problems.push(format!(
                "{}: Catalog v2 package has no builtin-assets/adapters/drivers/{} directory",
                package.package_id, history.adapter_id
            ));
        }
    }

    assert!(
        problems.is_empty(),
        "published catalogs do not cover every builtin adapter:\n- {}",
        problems.join("\n- ")
    );
}

#[test]
fn empty_legacy_catalog_still_lists_every_installed_or_discovered_adapter() {
    // #337：没有显式 catalog_url 时 v1 目录为空，列表完全由本地发现 + 已装包 + 适配器构成。
    let empty = load_conversation_script_catalog(None).expect("empty legacy catalog");
    assert!(
        empty.items.is_empty(),
        "the retired Catalog v1 must not fabricate a built-in listing"
    );
    assert!(
        load_conversation_script_catalog(Some("https://example.test/catalog.json")).is_err(),
        "Catalog v1 must not be fetched over HTTP anymore"
    );

    let entries = resolve_conversation_adapter_package_catalog_entries(empty.items, &[], &[]);
    assert!(entries.is_empty(), "nothing installed, nothing discovered");
}

#[test]
fn legacy_catalog_lists_every_adapter_directory_package() {
    let entries = resolve_conversation_adapter_package_catalog_entries(
        published_legacy_catalog().items,
        &[],
        &[],
    );
    let mut listed = entries
        .iter()
        .map(|entry| entry.item.id.clone())
        .collect::<Vec<_>>();
    listed.sort();
    let mut expected = builtin_adapter_directories()
        .into_iter()
        .map(|(_, directory)| {
            read_json(&directory.join("conversation-adapter-package.json"))["package_id"]
                .as_str()
                .expect("package_id is a string")
                .to_string()
        })
        .collect::<Vec<_>>();
    expected.sort();
    assert_eq!(
        listed, expected,
        "the published Catalog v1 must mirror every builtin adapter directory"
    );

    for (package_id, adapter_id) in [
        ("com.assetiweave.antigravity-session", "antigravity"),
        ("com.assetiweave.codebuddy-session", "codebuddy"),
    ] {
        let entry = entries
            .iter()
            .find(|entry| entry.item.id == package_id)
            .unwrap_or_else(|| panic!("{package_id} missing from the published catalog listing"));
        assert_eq!(entry.item.adapter_key(), adapter_id);
        assert_eq!(entry.status, "not_installed");
    }
}

#[test]
fn published_catalog_entries_match_adapter_manifests() {
    let mut problems = Vec::new();
    let legacy = published_legacy_catalog();
    let (index, _) = published_catalog_v2_index();

    for (adapter_id, directory) in builtin_adapter_directories() {
        let manifest = read_json(&directory.join("conversation-adapter-package.json"));
        let package_id = manifest["package_id"].as_str().unwrap().to_string();
        let version = manifest["version"].as_str().unwrap().to_string();
        let record_kind = manifest["record_kind"].as_str().unwrap().to_string();
        let adapter_manifest_file = manifest["adapter_manifest"].as_str().unwrap().to_string();
        let adapter_manifest = read_json(&directory.join(&adapter_manifest_file));
        if adapter_manifest["id"].as_str() != Some(adapter_id.as_str()) {
            problems.push(format!(
                "{package_id}: adapter manifest id {} does not match directory {adapter_id}",
                adapter_manifest["id"]
            ));
        }
        if adapter_manifest["version"].as_str() != Some(version.as_str()) {
            problems.push(format!(
                "{package_id}: adapter manifest version {} does not match package version {version}",
                adapter_manifest["version"]
            ));
        }

        let Some(item) = legacy.items.iter().find(|item| item.id == package_id) else {
            continue;
        };
        if item.version != version {
            problems.push(format!(
                "{package_id}: Catalog v1 version {} != package manifest {version}",
                item.version
            ));
        }
        if item.adapter_id.as_deref() != Some(adapter_id.as_str()) {
            problems.push(format!(
                "{package_id}: Catalog v1 adapter_id {:?} != directory {adapter_id}",
                item.adapter_id
            ));
        }
        let v1_record_kind = item.record_kind.as_package_record_kind();
        let package_record_kind = serde_json::from_value::<ConversationAdapterPackageRecordKind>(
            Value::String(record_kind.clone()),
        )
        .expect("record_kind is a valid enum value");
        if v1_record_kind != package_record_kind {
            problems.push(format!(
                "{package_id}: Catalog v1 record_kind {v1_record_kind:?} != package manifest {package_record_kind:?}"
            ));
        }

        let Some(package) = index
            .packages
            .iter()
            .find(|package| package.package_id == package_id)
        else {
            continue;
        };
        if package.stable_version.as_deref() != Some(version.as_str()) {
            problems.push(format!(
                "{package_id}: Catalog v2 stable_version {:?} != package manifest {version}",
                package.stable_version
            ));
        }
        let history = published_history(&package_id);
        if history.record_kind != package_record_kind {
            problems.push(format!(
                "{package_id}: Catalog v2 history record_kind {:?} != package manifest {package_record_kind:?}",
                history.record_kind
            ));
        }
        if history.name != manifest["name"].as_str().unwrap() {
            problems.push(format!(
                "{package_id}: Catalog v2 history name {:?} != package manifest {:?}",
                history.name, manifest["name"]
            ));
        }
        let Some(release) = history
            .releases
            .iter()
            .find(|release| release.version == version)
        else {
            problems.push(format!(
                "{package_id}: Catalog v2 history has no {version} release"
            ));
            continue;
        };
        if release.runtime_protocol != "embedded-js" {
            problems.push(format!(
                "{package_id}: release {version} runtime_protocol {} is not embedded-js",
                release.runtime_protocol
            ));
        }
        if release.artifact_sha256.len() != 64
            || !release
                .artifact_sha256
                .chars()
                .all(|character| character.is_ascii_hexdigit())
        {
            problems.push(format!(
                "{package_id}: release {version} artifact_sha256 {:?} is not a 64 character hex digest",
                release.artifact_sha256
            ));
        }
        let expected_artifact = format!("{package_id}-{version}-universal.zip");
        if !release.artifact_url.ends_with(&expected_artifact) {
            problems.push(format!(
                "{package_id}: release {version} artifact_url {} does not end with {expected_artifact}",
                release.artifact_url
            ));
        }
        let source_url = read_json(&builtin_assets_path(&format!("history/{package_id}.json")))
            ["releases"]
            .as_array()
            .and_then(|releases| {
                releases
                    .iter()
                    .find(|release| release["version"].as_str() == Some(version.as_str()))
            })
            .and_then(|release| release["source"]["url"].as_str())
            .map(str::to_string)
            .unwrap_or_default();
        if !source_url.ends_with(&format!("/builtin-assets/adapters/drivers/{adapter_id}")) {
            problems.push(format!(
                "{package_id}: release {version} source url {source_url} does not point at builtin-assets/adapters/drivers/{adapter_id}"
            ));
        }
    }

    assert!(
        problems.is_empty(),
        "published catalog entries disagree with adapter manifests:\n- {}",
        problems.join("\n- ")
    );
}

#[test]
fn published_catalog_hashes_match_adapter_directory_contents() {
    use crate::adapters::runner::validate_conversation_adapter_package_dir;

    let mut problems = Vec::new();
    let legacy = published_legacy_catalog();

    for (_, directory) in builtin_adapter_directories() {
        let validation = validate_conversation_adapter_package_dir(&directory)
            .unwrap_or_else(|error| panic!("validate {} failed: {error}", directory.display()));
        let package_id = validation.manifest.package_id.clone();
        let Some(item) = legacy.items.iter().find(|item| item.id == package_id) else {
            continue;
        };
        if item.expected_package_hash.as_deref() != Some(validation.content_hash.as_str()) {
            problems.push(format!(
                "{package_id}: expected_package_hash {:?} != actual package directory hash {}",
                item.expected_package_hash, validation.content_hash
            ));
        }
        let adapter_hash = validation.adapter_validation.content_hash.as_str();
        if item.expected_content_hash.as_deref() != Some(adapter_hash) {
            problems.push(format!(
                "{package_id}: expected_content_hash {:?} != actual adapter content hash {adapter_hash}",
                item.expected_content_hash
            ));
        }
    }

    assert!(
        problems.is_empty(),
        "published Catalog v1 checksums are stale (recompute them from the adapter directories):\n- {}",
        problems.join("\n- ")
    );
}
