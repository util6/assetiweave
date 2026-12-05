use super::*;
use crate::backend::application::prelude::*;
use crate::backend::domain::{ConversationAdapterPackageRecordKind, InstallSourceKind};

/// Loads the **legacy** Catalog v1 document.
///
/// Catalog v1 is retired: it is no longer embedded in the binary, no longer
/// fetched over HTTP, and the plugin repository publishes only Catalog v2. What
/// remains is an explicitly supplied local file plus every adapter the caller
/// discovers itself (installed packages, managed workspace candidates, trusted
/// adapters) — see [`resolve_conversation_adapter_package_catalog_entries`].
///
/// With no `catalog_url` the legacy catalog is therefore *empty*, never a
/// fabricated built-in listing. Callers that need a marketplace use
/// `refresh_conversation_adapter_catalogs` (Catalog v2).
pub fn load_conversation_script_catalog(
    catalog_url: Option<&str>,
) -> AppResult<ConversationScriptCatalog> {
    let Some(url) = catalog_url.and_then(clean_non_empty_string) else {
        return Ok(ConversationScriptCatalog {
            schema_version: 1,
            updated_at: None,
            items: Vec::new(),
        });
    };
    if url.starts_with("https://") || url.starts_with("http://") {
        return Err(AppError::Validation(format!(
            "legacy conversation adapter Catalog v1 no longer supports remote URLs ({url}); \
             use the Catalog v2 market instead"
        )));
    }
    let path = crate::backend::infrastructure::path_utils::expand_path(&url)?;
    let text = fs::read_to_string(&path)
        .map_err(|error| format!("read conversation adapter package catalog failed: {error}"))
        .map_err(AppError::external)?;
    let catalog: ConversationScriptCatalog = serde_json::from_str(&text)
        .map_err(|error| {
            format!("conversation adapter package catalog was not valid JSON: {error}")
        })
        .map_err(AppError::external)?;
    validate_conversation_script_catalog(&catalog)?;
    Ok(catalog)
}

pub fn validate_conversation_script_catalog(catalog: &ConversationScriptCatalog) -> AppResult<()> {
    if catalog.schema_version != 1 {
        return Err(AppError::Validation(
            "conversation adapter package catalog schema_version must be 1".to_string(),
        ));
    }
    let mut seen_ids = HashSet::new();
    for item in &catalog.items {
        validate_conversation_script_catalog_item(item)?;
        if !seen_ids.insert(item.id.clone()) {
            return Err(AppError::Validation(format!(
                "duplicate conversation adapter package catalog item: {}",
                item.id
            )));
        }
    }
    Ok(())
}

pub fn validate_conversation_script_catalog_item(
    item: &ConversationScriptCatalogItem,
) -> AppResult<()> {
    if item.id.trim().is_empty() {
        return Err(AppError::Validation(
            "conversation adapter package catalog item id is required".to_string(),
        ));
    }
    let id_path = Path::new(&item.id);
    if item.id == "."
        || item.id == ".."
        || id_path.components().count() != 1
        || !item.id.chars().all(|character| {
            character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || matches!(character, '-' | '_' | '.')
        })
    {
        return Err(AppError::Validation(format!(
            "conversation adapter package catalog item id must be a safe path segment: {}",
            item.id
        )));
    }
    if item.name.trim().is_empty() {
        return Err(AppError::Validation(format!(
            "conversation adapter package catalog item name is required: {}",
            item.id
        )));
    }
    if item.version.trim().is_empty() {
        return Err(AppError::Validation(format!(
            "conversation adapter package catalog item version is required: {}",
            item.id
        )));
    }
    validated_package_version(&item.version)?;
    if let Some(adapter_id) = item.adapter_id.as_deref() {
        if adapter_id.trim().is_empty() {
            return Err(AppError::Validation(format!(
                "conversation adapter package catalog item adapter_id must not be empty: {}",
                item.id
            )));
        }
    }
    item.manifest_file_name()?;
    item.package_manifest_file_name()?;
    parse_github_catalog_location(&item.source)?;
    Ok(())
}

pub fn resolve_conversation_adapter_package_catalog_entries(
    items: Vec<ConversationScriptCatalogItem>,
    adapters: &[ConversationAdapter],
    packages: &[ConversationAdapterPackage],
) -> Vec<ConversationAdapterPackageCatalogEntry> {
    resolve_conversation_adapter_package_catalog_entries_with_enablement(
        items, adapters, packages, None,
    )
}

pub(crate) fn resolve_conversation_adapter_package_catalog_entries_with_enablement(
    items: Vec<ConversationScriptCatalogItem>,
    adapters: &[ConversationAdapter],
    packages: &[ConversationAdapterPackage],
    enablement: Option<&crate::backend::application::conversations::conversation_plugin_enablement::PluginEnablement>,
) -> Vec<ConversationAdapterPackageCatalogEntry> {
    let mut entries = items
        .into_iter()
        .map(|item| {
            let installed_package = packages
                .iter()
                .find(|package| package.package_id == item.package_id())
                .cloned();
            let installed_adapter = adapters
                .iter()
                .find(|adapter| adapter.id == item.adapter_key())
                .cloned();
            let install_path = installed_package
                .as_ref()
                .map(|package| package.install_dir.clone())
                .or_else(|| {
                    installed_adapter
                        .as_ref()
                        .and_then(|adapter| adapter.manifest_path.as_deref())
                        .and_then(|path| {
                            Path::new(path).parent().map(|parent| parent.to_path_buf())
                        })
                        .map(|path| path.to_string_lossy().to_string())
                })
                .or_else(|| {
                    (item.source.kind == ConversationScriptCatalogSourceKind::LocalDirectory)
                        .then(|| item.source.url.clone())
                });
            let installed = installed_package.is_some() || installed_adapter.is_some();
            let installed_version = installed_package
                .as_ref()
                .map(|p| &p.version)
                .or_else(|| installed_adapter.as_ref().map(|a| &a.version));

            // #339：待晋升内容变化是与版本无关的独立信号，由受管工作区候选判定。
            let pending_local_change = local_candidate_is_pending_update(
                &item,
                installed_package.as_ref(),
                installed_adapter.as_ref(),
            );
            let install_source = install_source_for_package(
                installed_package.as_ref().map(|package| package.origin),
                &item,
            );
            // 唯一判定：目录条目的版本即远端版本，比较与四态归一见 market_status。
            let market = decide_market_update(MarketUpdateInput {
                install_source,
                installed_version: installed_version.map(String::as_str),
                remote: RemoteCatalog::Latest(item.version.as_str()),
                pending_local_change,
            });
            let update_available = market.update_available;
            let ahead_of_release = market.ahead_of_remote;
            let runtime_ready = installed_package
                .as_ref()
                .map(|package| package.runtime_ready)
                .unwrap_or_else(|| {
                    // #195：没有受管包记录时，只有显式建立过信任的投影才能运行；
                    // 受管目录里刚被发现的包只是磁盘观测，不能对外宣称可运行。
                    installed_adapter.as_ref().is_some_and(|adapter| {
                        adapter.enabled && adapter_has_runtime_trust(adapter)
                    })
                });
            let error_message = installed_package
                .as_ref()
                .and_then(|package| package.error_message.clone());
            let status = conversation_adapter_package_status(
                installed,
                installed_package.as_ref(),
                update_available,
                ahead_of_release,
                runtime_ready,
                installed_adapter.as_ref(),
            );
            let display_install_path = install_path
                .as_deref()
                .map(crate::backend::infrastructure::path_utils::display_path_or_original);
            let display_manifest_path = conversation_catalog_manifest_path(
                installed_package.as_ref(),
                installed_adapter.as_ref(),
                install_path.as_deref(),
                item.manifest_file.as_deref(),
            )
            .as_deref()
            .map(crate::backend::infrastructure::path_utils::display_path_or_original);
            let enabled = if installed {
                enablement.map_or_else(
                    || {
                        installed_adapter
                            .as_ref()
                            .is_some_and(|adapter| adapter.enabled)
                    },
                    |decl| {
                        decl.is_plugin_or_adapter_enabled(
                            Some(item.package_id()),
                            Some(item.adapter_key()),
                        )
                    },
                )
            } else {
                false
            };
            ConversationAdapterPackageCatalogEntry {
                item,
                installed,
                enabled,
                update_available,
                ahead_of_release,
                runtime_ready,
                status,
                install_source,
                update_status: market.status,
                installed_package,
                installed_adapter,
                install_path,
                display_install_path,
                display_manifest_path,
                error_message,
            }
        })
        .collect::<Vec<_>>();
    let mut seen_packages = entries
        .iter()
        .filter_map(|entry| {
            entry
                .installed_package
                .as_ref()
                .map(|package| package.package_id.clone())
        })
        .collect::<HashSet<_>>();
    let mut seen_adapters = entries
        .iter()
        .filter_map(|entry| {
            entry
                .installed_adapter
                .as_ref()
                .map(|adapter| adapter.id.clone())
        })
        .collect::<HashSet<_>>();

    for package in packages {
        if !seen_packages.insert(package.package_id.clone()) {
            continue;
        }
        let adapter = adapters
            .iter()
            .find(|adapter| adapter.id == package.adapter_id)
            .cloned();
        if let Some(adapter) = adapter.as_ref() {
            seen_adapters.insert(adapter.id.clone());
        }
        let latest_version = package
            .latest_version
            .clone()
            .unwrap_or_else(|| package.version.clone());
        // #339：只有检查更新真正读到过远端版本时才做四态比较；否则不给判定，
        // 绝不用「自己的版本」冒充远端（那会让状态永远等于已最新）。
        let install_source = InstallSourceKind::from_origin(package.origin);
        let market = decide_market_update(MarketUpdateInput {
            install_source,
            installed_version: Some(package.version.as_str()),
            remote: package
                .latest_version
                .as_deref()
                .map(RemoteCatalog::Latest)
                .unwrap_or(RemoteCatalog::Unavailable),
            pending_local_change: false,
        });
        let update_available = market.update_available;
        let ahead_of_release = market.ahead_of_remote;
        let item = ConversationScriptCatalogItem {
            id: package.package_id.clone(),
            name: package.name.clone(),
            version: latest_version,
            record_kind: match package.record_kind {
                ConversationAdapterPackageRecordKind::Session => {
                    ConversationScriptRecordKind::Session
                }
                ConversationAdapterPackageRecordKind::Web => ConversationScriptRecordKind::Web,
            },
            provider: Some(package_origin_label(package.origin).to_string()),
            adapter_id: Some(package.adapter_id.clone()),
            description: None,
            homepage_url: None,
            repository_url: package.source_url.clone(),
            tags: Vec::new(),
            manifest_file: Some(
                Path::new(&package.adapter_manifest_path)
                    .file_name()
                    .and_then(|value| value.to_str())
                    .unwrap_or("conversation-adapter.json")
                    .to_string(),
            ),
            package_manifest_file: Some(
                Path::new(&package.manifest_path)
                    .file_name()
                    .and_then(|value| value.to_str())
                    .unwrap_or("conversation-adapter-package.json")
                    .to_string(),
            ),
            expected_content_hash: None,
            expected_package_hash: package.trusted_package_hash.clone(),
            expected_artifact_hash: None,
            artifact_size: None,
            source: ConversationScriptCatalogSource {
                kind: ConversationScriptCatalogSourceKind::LocalDirectory,
                url: package
                    .source_url
                    .clone()
                    .unwrap_or_else(|| package.install_dir.clone()),
                branch: package.git_ref.clone(),
                path: None,
            },
        };
        let enabled = enablement.map_or_else(
            || adapter.as_ref().is_some_and(|item| item.enabled),
            |decl| {
                decl.is_plugin_or_adapter_enabled(
                    Some(&package.package_id),
                    Some(&package.adapter_id),
                )
            },
        );
        entries.push(ConversationAdapterPackageCatalogEntry {
            status: conversation_adapter_package_status(
                true,
                Some(package),
                update_available,
                ahead_of_release,
                package.runtime_ready,
                adapter.as_ref(),
            ),
            installed: true,
            enabled,
            update_available,
            ahead_of_release,
            runtime_ready: package.runtime_ready,
            install_source,
            update_status: market.status,
            install_path: Some(package.install_dir.clone()),
            display_install_path: Some(
                crate::backend::infrastructure::path_utils::display_path_or_original(
                    &package.install_dir,
                ),
            ),
            display_manifest_path: Some(
                crate::backend::infrastructure::path_utils::display_path_or_original(
                    &package.adapter_manifest_path,
                ),
            ),
            error_message: package.error_message.clone(),
            installed_package: Some(package.clone()),
            installed_adapter: adapter,
            item,
        });
    }

    for adapter in adapters {
        if !seen_adapters.insert(adapter.id.clone()) {
            continue;
        }
        let record_kind = if adapter
            .capabilities
            .iter()
            .any(|capability| capability == "web_records")
        {
            ConversationScriptRecordKind::Web
        } else {
            ConversationScriptRecordKind::Session
        };
        let install_path = adapter
            .manifest_path
            .as_deref()
            .and_then(|path| Path::new(path).parent())
            .map(|path| path.to_string_lossy().to_string());
        let display_install_path = install_path
            .as_deref()
            .map(crate::backend::infrastructure::path_utils::display_path_or_original);
        let display_manifest_path = adapter
            .manifest_path
            .as_deref()
            .map(crate::backend::infrastructure::path_utils::display_path_or_original);
        let enabled = enablement.map_or(adapter.enabled, |decl| {
            decl.is_plugin_or_adapter_enabled(None, Some(&adapter.id))
        });
        entries.push(ConversationAdapterPackageCatalogEntry {
            item: ConversationScriptCatalogItem {
                id: adapter.id.clone(),
                name: adapter.name.clone(),
                version: adapter.version.clone(),
                record_kind,
                provider: Some(
                    if adapter.trust_state
                        == crate::backend::domain::ConversationAdapterTrustState::BuiltIn
                    {
                        "built_in".to_string()
                    } else {
                        "legacy_external".to_string()
                    },
                ),
                adapter_id: Some(adapter.id.clone()),
                description: None,
                homepage_url: None,
                repository_url: None,
                tags: Vec::new(),
                manifest_file: adapter
                    .manifest_path
                    .as_deref()
                    .and_then(|path| Path::new(path).file_name())
                    .and_then(|value| value.to_str())
                    .map(str::to_string),
                package_manifest_file: None,
                expected_content_hash: adapter.trusted_hash.clone(),
                expected_package_hash: None,
                expected_artifact_hash: None,
                artifact_size: None,
                source: ConversationScriptCatalogSource {
                    kind: ConversationScriptCatalogSourceKind::LocalDirectory,
                    url: install_path.clone().unwrap_or_default(),
                    branch: None,
                    path: None,
                },
            },
            installed: true,
            enabled,
            update_available: false,
            ahead_of_release: false,
            runtime_ready: adapter.enabled && adapter_has_runtime_trust(adapter),
            // 没有受管包记录的外部投影：来源由信任状态给出，远端不可比较。
            install_source: InstallSourceKind::from_origin(
                if adapter.trust_state
                    == crate::backend::domain::ConversationAdapterTrustState::BuiltIn
                {
                    crate::backend::domain::ConversationAdapterPackageOrigin::BuiltIn
                } else {
                    crate::backend::domain::ConversationAdapterPackageOrigin::LegacyExternal
                },
            ),
            update_status: plugin_manager::UpdateStatus::UpToDate,
            status: conversation_adapter_package_status(
                true,
                None,
                false,
                false,
                adapter.enabled && adapter_has_runtime_trust(adapter),
                Some(adapter),
            ),
            installed_package: None,
            installed_adapter: Some(adapter.clone()),
            install_path,
            display_install_path,
            display_manifest_path,
            error_message: None,
        });
    }
    entries.sort_by(|left, right| left.item.name.cmp(&right.item.name));
    entries
}
