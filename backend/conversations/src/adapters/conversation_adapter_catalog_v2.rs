use crate::params::{
    ConversationAdapterCatalogRefreshParams, ConversationAdapterPackageInstallParams,
    ConversationAdapterPackageReleaseListParams, ConversationAdapterPackageUpdateCheckParams,
    ConversationAdapterPackageUpdatePolicyParams,
};
use asset_core::contracts::{AppError, AppResult};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;

pub use crate::adapters::conversation_adapter_catalog_v2_fetch::*;
use crate::adapters::conversation_adapter_catalog_v2_registry;
use crate::adapters::conversation_script_catalog::{
    decide_market_update, parse_remote_version, MarketUpdateInput, RemoteCatalog,
};
use crate::adapters::runner::{
    ConversationAdapterPackageInstallSource, ConversationAdapterPackageInstallSourceKind,
    ConversationAdapterPackageInstallSpec,
};
use crate::model::{
    ConversationAdapterCatalogRelease, ConversationAdapterPackage, InstallSourceKind,
};
use crate::service::ConversationsService;
use chrono::{DateTime, Utc};
use plugin_manager::{ProgressReporter, UpdateStatus, Version};
use std::collections::HashMap;

impl ConversationsService {
    pub async fn install_conversation_adapter_package_release(
        &self,
        params: ConversationAdapterPackageInstallParams,
    ) -> AppResult<Value> {
        self.install_conversation_adapter_package_release_with_progress(
            params,
            ProgressReporter::none(),
        )
        .await
    }

    pub(crate) async fn install_conversation_adapter_package_release_with_progress(
        &self,
        params: ConversationAdapterPackageInstallParams,
        progress: ProgressReporter,
    ) -> AppResult<Value> {
        let version = params
            .version
            .as_deref()
            .map(str::trim)
            .filter(|version| !version.is_empty())
            .ok_or_else(|| {
                AppError::Validation(
                    "conversation adapter package release version is required".to_string(),
                )
            })?;
        Version::parse(version).map_err(|error| {
            AppError::Validation(format!(
                "conversation adapter package release version must be SemVer: {error}"
            ))
        })?;
        let catalog_url =
            resolve_catalog_v2_source(params.catalog_url.as_deref(), params.source_dir.as_deref())?;
        let releases = self
            .list_conversation_adapter_package_releases(
                ConversationAdapterPackageReleaseListParams {
                    catalog_url: Some(catalog_url.clone()),
                    source_dir: None,
                    package_id: params.package_id.clone(),
                    refresh: false,
                },
            )
            .await?;
        let release = releases
            .into_iter()
            .find(|release| release.version == version)
            .ok_or_else(|| {
                AppError::NotFound(format!(
                    "conversation adapter package release not found: {}@{}",
                    params.package_id, version
                ))
            })?;
        if !release_is_core_compatible(&release) {
            return Err(AppError::Validation(format!(
                "conversation adapter package release is not compatible with this Core: {}@{} ({})",
                release.package_id, release.version, release.core_compatibility
            )));
        }
        let spec = ConversationAdapterPackageInstallSpec {
            id: release.package_id.clone(),
            name: release.name.clone(),
            version: release.version.clone(),
            record_kind: release.record_kind,
            provider: Some(release.publisher.clone()),
            adapter_id: Some(release.adapter_id.clone()),
            description: None,
            homepage_url: None,
            repository_url: None,
            tags: Vec::new(),
            manifest_file: Some(release.adapter_manifest_file.clone()),
            package_manifest_file: Some(release.package_manifest_file.clone()),
            expected_content_hash: None,
            expected_package_hash: None,
            expected_artifact_hash: Some(release.artifact_sha256.clone()),
            artifact_size: release.artifact_size.map(|size| size as u64),
            source: ConversationAdapterPackageInstallSource {
                kind: ConversationAdapterPackageInstallSourceKind::ArtifactZip,
                url: release.artifact_url.clone(),
                branch: None,
                path: None,
            },
        };
        crate::adapters::conversation_adapter_installer::install_conversation_adapter_package_from_spec_with_progress(
            self,
            &spec,
            params.dry_run,
            Some(&catalog_url),
            progress,
        )
        .await
    }

    pub async fn list_conversation_adapter_package_releases(
        &self,
        params: ConversationAdapterPackageReleaseListParams,
    ) -> AppResult<Vec<ConversationAdapterCatalogRelease>> {
        let catalog_url =
            resolve_catalog_v2_source(params.catalog_url.as_deref(), params.source_dir.as_deref())?;
        let package_id = params.package_id.trim();
        if package_id.is_empty() {
            return Err(AppError::Validation(
                "conversation adapter package release list requires package_id".to_string(),
            ));
        }
        let mut offline_at = None;
        let mut releases = self
            .load_cached_conversation_adapter_catalog_releases(&catalog_url, Some(package_id))
            .await?;
        if params.refresh || releases.is_empty() || catalog_cache_is_stale(&releases) {
            let (refreshed, provenance) = self
                .refresh_catalog_releases(ConversationAdapterCatalogRefreshParams {
                    catalog_url: Some(catalog_url.clone()),
                    source_dir: None,
                    force: params.refresh,
                })
                .await?;
            offline_at = provenance.cached_offline_at();
            drop(refreshed);
            releases = self
                .load_cached_conversation_adapter_catalog_releases(&catalog_url, Some(package_id))
                .await?;
        }
        sort_releases_newest_first(&mut releases);
        let packages = self.load_conversation_adapter_packages().await?;
        annotate_market_status(&packages, &mut releases, offline_at);
        Ok(releases)
    }

    pub async fn refresh_conversation_adapter_catalogs(
        &self,
        params: ConversationAdapterCatalogRefreshParams,
    ) -> AppResult<Vec<ConversationAdapterCatalogRelease>> {
        let (mut releases, provenance) = self.refresh_catalog_releases(params).await?;
        let packages = self.load_conversation_adapter_packages().await?;
        annotate_market_status(&packages, &mut releases, provenance.cached_offline_at());
        Ok(releases)
    }

    /// 目录读取本体：只负责取回并落库发布记录，同时报告这次读取的来源。
    ///
    /// 三个读入口共用本函数，四态判定统一由 [`annotate_market_status`] 完成。
    async fn refresh_catalog_releases(
        &self,
        params: ConversationAdapterCatalogRefreshParams,
    ) -> AppResult<(Vec<ConversationAdapterCatalogRelease>, CatalogProvenance)> {
        let catalog_url =
            resolve_catalog_v2_source(params.catalog_url.as_deref(), params.source_dir.as_deref())?;
        let cached = self
            .load_cached_conversation_adapter_catalog_releases(&catalog_url, None)
            .await?;
        if !params.force && !cached.is_empty() && !catalog_cache_is_stale(&cached) {
            return Ok((cached, CatalogProvenance::online()));
        }
        // #337：目录只能来自远端、磁盘缓存或显式本地目录，绝不回退到内嵌文档。
        //
        // 传输走 `plugin_manager::RegistryClient`（异步 + ETag 磁盘缓存），
        // 解析与校验仍留在 Core（schema / package_id / SemVer / Core 兼容性）。
        let client = conversation_adapter_catalog_v2_registry::registry_client(
            &self.kernel.config().home_dir,
        )?;
        let index_document = conversation_adapter_catalog_v2_registry::fetch_catalog_document(
            &client,
            &conversation_adapter_catalog_v2_registry::catalog_namespace(
                conversation_adapter_catalog_v2_registry::INDEX_NAMESPACE,
                &catalog_url,
            ),
            &catalog_url,
        )
        .await?;
        let response_etag = index_document.etag.clone();
        let fetched_at = index_document.fetched_at.to_rfc3339();
        // 远端不可读、只剩缓存时，所有条目共享同一个「离线 + 缓存年龄」事实。
        let provenance = if index_document.origin
            == plugin_manager::RegistryDocumentOrigin::CachedAfterFailure
        {
            CatalogProvenance::offline_cached_at(index_document.fetched_at)
        } else {
            CatalogProvenance::online()
        };
        let index: CatalogV2Index =
            serde_json::from_str(&index_document.text).map_err(|error| {
                AppError::Validation(format!(
                    "conversation adapter Catalog v2 index is invalid: {error}"
                ))
            })?;
        validate_catalog_v2_index(&index)?;

        let mut releases = Vec::new();
        for package in index.packages {
            let history_url = resolve_catalog_document_url(&catalog_url, &package.history_url)?;
            let history_document =
                conversation_adapter_catalog_v2_registry::fetch_catalog_document(
                    &client,
                    &conversation_adapter_catalog_v2_registry::catalog_namespace(
                        conversation_adapter_catalog_v2_registry::HISTORY_NAMESPACE,
                        &history_url,
                    ),
                    &history_url,
                )
                .await?;
            let history: CatalogV2History =
                serde_json::from_str(&history_document.text).map_err(|error| {
                    AppError::Validation(format!(
                        "conversation adapter Catalog v2 history is invalid ({}): {error}",
                        package.package_id
                    ))
                })?;
            validate_catalog_v2_history(&package, &history)?;
            for release in history.releases.clone() {
                releases.push(release.into_model(
                    &catalog_url,
                    &history,
                    response_etag.clone(),
                    &fetched_at,
                )?);
            }
        }

        let pool = self.kernel.pool().clone();
        for release in &releases {
            crate::adapters::packages::upsert_conversation_adapter_catalog_release_sqlx(
                &pool, release,
            )
            .await?;
        }
        sort_releases_newest_first(&mut releases);
        Ok((releases, provenance))
    }

    pub async fn check_conversation_adapter_package_updates(
        &self,
        params: ConversationAdapterPackageUpdateCheckParams,
    ) -> AppResult<Vec<ConversationAdapterPackageUpdateStatus>> {
        let catalog_url =
            resolve_catalog_v2_source(params.catalog_url.as_deref(), params.source_dir.as_deref())?;
        let (releases, provenance) = self
            .refresh_catalog_releases(ConversationAdapterCatalogRefreshParams {
                catalog_url: Some(catalog_url),
                source_dir: None,
                force: params.force,
            })
            .await?;
        let adapters = self.list_conversation_adapters().await?;
        let local_candidates =
            crate::adapters::conversation_script_catalog::discover_local_conversation_adapter_packages(
                &self.kernel.config().conversation_adapter_dir(),
            )?;
        let mut packages = self.load_conversation_adapter_packages().await?;
        let now = Utc::now().to_rfc3339();
        let mut statuses = Vec::new();
        for package in &mut packages {
            if package.origin == crate::model::ConversationAdapterPackageOrigin::GitRef {
                continue;
            }
            let adapter = adapters
                .iter()
                .find(|adapter| adapter.id == package.adapter_id);
            let candidate = local_candidates
                .iter()
                .find(|item| item.package_id() == package.package_id);
            // 受管目录里的同 id 候选包：本地版本更高或同版本内容变化都算待晋升更新。
            let local_update = candidate.is_some_and(|item| {
                crate::adapters::conversation_script_catalog::local_candidate_is_pending_update(
                    item,
                    Some(&*package),
                    adapter,
                )
            });
            let install_source = InstallSourceKind::from_origin(package.origin);
            // 开发者来源的上游是受管工作区，市场发布不参与比较；其余来源以发布目录
            // 为准，且只有远端严格更新时才产生更新。离线时只报告缓存年龄。
            let remote = if install_source.promotes_from_workspace() {
                candidate
                    .map(|item| RemoteCatalog::Latest(item.version.as_str()))
                    .unwrap_or(RemoteCatalog::Unavailable)
            } else {
                match provenance.cached_offline_at() {
                    Some(cached_at) => RemoteCatalog::CachedOffline(cached_at),
                    None => RemoteCatalog::Unavailable,
                }
            };
            if install_source.promotes_from_workspace()
                || package.update_policy == crate::model::ConversationPackageUpdatePolicy::PinExact
            {
                let market = decide_market_update(MarketUpdateInput {
                    install_source,
                    installed_version: Some(package.version.as_str()),
                    remote,
                    pending_local_change: local_update,
                });
                if !install_source.promotes_from_workspace() {
                    package.latest_version = None;
                }
                package.last_checked_at = Some(now.clone());
                self.save_conversation_adapter_package(package).await?;
                statuses.push(ConversationAdapterPackageUpdateStatus {
                    package_id: package.package_id.clone(),
                    current_version: package.version.clone(),
                    latest_compatible_release: None,
                    update_available: market.update_available,
                    install_source,
                    update_status: market.status,
                });
                continue;
            }
            let mut compatible = releases
                .iter()
                .filter(|release| release.package_id == package.package_id)
                .filter(|release| release_is_core_compatible(release))
                .filter(|release| {
                    package.update_policy
                        == crate::model::ConversationPackageUpdatePolicy::FollowBeta
                        || release.channel
                            == crate::model::ConversationAdapterReleaseChannel::Stable
                })
                .cloned()
                .collect::<Vec<_>>();
            sort_releases_newest_first(&mut compatible);
            let latest = compatible.first().cloned();
            let market = decide_market_update(MarketUpdateInput {
                install_source,
                installed_version: Some(package.version.as_str()),
                remote: match (provenance.cached_offline_at(), latest.as_ref()) {
                    (Some(cached_at), _) => RemoteCatalog::CachedOffline(cached_at),
                    (None, Some(release)) => RemoteCatalog::Latest(release.version.as_str()),
                    (None, None) => RemoteCatalog::Unavailable,
                },
                pending_local_change: local_update,
            });
            package.latest_version = latest.as_ref().map(|release| release.version.clone());
            package.last_checked_at = Some(now.clone());
            self.save_conversation_adapter_package(package).await?;
            statuses.push(ConversationAdapterPackageUpdateStatus {
                package_id: package.package_id.clone(),
                current_version: package.version.clone(),
                latest_compatible_release: latest,
                update_available: market.update_available,
                install_source,
                update_status: market.status,
            });
        }
        Ok(statuses)
    }

    pub async fn set_conversation_adapter_package_update_policy(
        &self,
        params: ConversationAdapterPackageUpdatePolicyParams,
    ) -> AppResult<crate::model::ConversationAdapterPackage> {
        let package_id = params.package_id.trim();
        let mut package = self
            .load_conversation_adapter_package(package_id)
            .await?
            .ok_or_else(|| {
                AppError::NotFound(format!(
                    "conversation adapter package not found: {package_id}"
                ))
            })?;
        if package.origin != crate::model::ConversationAdapterPackageOrigin::ManagedRelease
            && params.update_policy != crate::model::ConversationPackageUpdatePolicy::PinExact
        {
            return Err(AppError::Validation(
                "local, Git, dev, built-in, and legacy packages must remain pinned".to_string(),
            ));
        }
        package.update_policy = params.update_policy;
        package.updated_at = Utc::now().to_rfc3339();
        self.save_conversation_adapter_package(&package).await?;
        Ok(package)
    }

    pub(super) async fn load_cached_conversation_adapter_catalog_releases(
        &self,
        catalog_url: &str,
        package_id: Option<&str>,
    ) -> AppResult<Vec<ConversationAdapterCatalogRelease>> {
        let pool = self.kernel.pool().clone();
        let catalog_url = catalog_url.to_string();
        Ok(
            crate::adapters::package_releases::list_conversation_adapter_catalog_releases_sqlx(
                &pool,
                &catalog_url,
                package_id,
            )
            .await?,
        )
    }
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ConversationAdapterPackageUpdateStatus {
    pub package_id: String,
    pub current_version: String,
    pub latest_compatible_release: Option<ConversationAdapterCatalogRelease>,
    pub update_available: bool,
    /// #339：安装来源三态，前端不再从 origin 猜测开发者来源。
    pub install_source: InstallSourceKind,
    /// #339：四态更新判定（与列表入口共用同一实现）。
    pub update_status: UpdateStatus,
}

/// 一次目录读取的来源：远端是否可读、只剩缓存时缓存有多旧。
///
/// 离线是目录级事实，因此由 [`refresh_catalog_releases`] 报告一次，
/// 再由 [`annotate_market_status`] 分发给每个包。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CatalogProvenance {
    cached_offline_at: Option<DateTime<Utc>>,
}

impl CatalogProvenance {
    /// 目录从远端或本地目录读到，没有离线降级。
    pub fn online() -> Self {
        Self {
            cached_offline_at: None,
        }
    }

    /// 远端不可读，沿用了 `cached_at` 时刻确认过的缓存。
    pub fn offline_cached_at(cached_at: DateTime<Utc>) -> Self {
        Self {
            cached_offline_at: Some(cached_at),
        }
    }

    /// 离线兜底缓存的确认时间；在线时为 `None`。
    pub fn cached_offline_at(&self) -> Option<DateTime<Utc>> {
        self.cached_offline_at
    }
}

/// 把四态与来源写到发布记录上（三个读入口共用的收口点）。
///
/// 判定以**包**为单位：同一包的所有发布版本共享同一个四态，因为它们描述的是
/// 「本机安装的这个包相对市场最新版」的关系，而不是某个具体版本的关系。
pub(crate) fn annotate_market_status(
    packages: &[ConversationAdapterPackage],
    releases: &mut [ConversationAdapterCatalogRelease],
    offline_at: Option<DateTime<Utc>>,
) {
    let mut newest: HashMap<String, String> = HashMap::new();
    for release in releases.iter() {
        let Some(version) = parse_remote_version(&release.version) else {
            continue;
        };
        newest
            .entry(release.package_id.clone())
            .and_modify(|current| {
                let is_newer = parse_remote_version(current)
                    .is_some_and(|current| version.cmp_precedence(&current).is_gt());
                if is_newer {
                    *current = version.to_string();
                }
            })
            .or_insert_with(|| version.to_string());
    }

    for release in releases.iter_mut() {
        let installed = packages
            .iter()
            .find(|package| package.package_id == release.package_id);
        // 未安装的发布记录只可能来自市场，装下来就是 `registry` 来源。
        let install_source = installed
            .map(|package| InstallSourceKind::from_origin(package.origin))
            .unwrap_or(InstallSourceKind::Registry);
        let remote_version = newest.get(&release.package_id).map(String::as_str);
        let remote = match (offline_at, remote_version) {
            (Some(cached_at), _) => RemoteCatalog::CachedOffline(cached_at),
            (None, Some(version)) => RemoteCatalog::Latest(version),
            (None, None) => RemoteCatalog::Unavailable,
        };
        let market = decide_market_update(MarketUpdateInput {
            install_source,
            installed_version: installed.map(|package| package.version.as_str()),
            remote,
            // 目录发布不是工作区内容，待晋升判定只发生在列表与检查更新入口。
            pending_local_change: false,
        });
        release.install_source = Some(install_source);
        release.update_status = Some(market.status);
    }
}

#[cfg(test)]
#[path = "conversation_adapter_catalog_v2_tests.rs"]
mod tests;
