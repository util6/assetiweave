use crate::model::ConversationAdapterPackage;
use crate::params::{
    ConversationAdapterPackageCatalogParams, ConversationAdapterPackageVersionChangeParams,
    ConversationScriptCatalogParams,
};
use asset_core::contracts::AppResult;

use super::*;
use crate::service::ConversationsService;

impl ConversationsService {
    pub async fn list_conversation_adapter_packages(
        &self,
        params: ConversationAdapterPackageCatalogParams,
    ) -> AppResult<Vec<ConversationAdapterPackageCatalogEntry>> {
        let mut catalog = load_conversation_script_catalog(params.catalog_url.as_deref())?;
        let adapters = self.list_conversation_adapters().await?;
        let mut packages = self.load_conversation_adapter_packages().await?;
        if params.catalog_url.is_none() {
            let catalog_v2_source =
                crate::adapters::conversation_adapter_catalog_v2::resolve_catalog_v2_source(
                    None, None,
                )?;
            let mut cached_releases = self
                .load_cached_conversation_adapter_catalog_releases(&catalog_v2_source, None)
                .await?;
            if cached_releases.is_empty() {
                cached_releases =
                    crate::adapters::package_releases::list_latest_cached_conversation_adapter_catalog_releases_sqlx(
                        self.kernel.pool(),
                    )
                    .await?;
            }
            for item in catalog_items_from_cached_releases(cached_releases, &packages) {
                if !catalog
                    .items
                    .iter()
                    .any(|existing| existing.package_id() == item.package_id())
                {
                    catalog.items.push(item);
                }
            }
        }
        for item in discover_local_conversation_adapter_packages(
            &self.kernel.config().conversation_adapter_dir(),
        )? {
            if let Some(existing) = catalog
                .items
                .iter_mut()
                .find(|existing| existing.package_id() == item.package_id())
            {
                *existing = item;
            } else {
                catalog.items.push(item);
            }
        }
        for package in &mut packages {
            let adapter = adapters
                .iter()
                .find(|adapter| adapter.id == package.adapter_id);
            if let Err(error) = self
                .refresh_conversation_adapter_package_runtime(package, adapter)
                .await
            {
                tracing::warn!(
                    package_id = %package.package_id,
                    error = %error,
                    "failed to refresh conversation adapter package runtime in catalog query, continuing with cached state"
                );
            }
        }
        let enablement = self.load_plugin_enablement().await?;
        Ok(
            resolve_conversation_adapter_package_catalog_entries_with_enablement(
                catalog.items,
                &adapters,
                &packages,
                Some(&enablement),
            ),
        )
    }

    pub async fn list_conversation_script_catalog(
        &self,
        params: ConversationScriptCatalogParams,
    ) -> AppResult<Vec<ConversationScriptCatalogEntry>> {
        let entries = self
            .list_conversation_adapter_packages(ConversationAdapterPackageCatalogParams {
                catalog_url: params.catalog_url,
            })
            .await?;
        Ok(entries
            .into_iter()
            .map(ConversationScriptCatalogEntry::from)
            .collect())
    }

    pub async fn load_conversation_adapter_packages(
        &self,
    ) -> AppResult<Vec<ConversationAdapterPackage>> {
        crate::sync::conversation_storage::list_packages(self.kernel.pool()).await
    }

    pub async fn load_conversation_adapter_package(
        &self,
        package_id: &str,
    ) -> AppResult<Option<ConversationAdapterPackage>> {
        crate::sync::conversation_storage::load_package(self.kernel.pool(), package_id).await
    }

    pub async fn load_conversation_adapter_package_versions(
        &self,
        package_id: &str,
    ) -> AppResult<Vec<crate::model::ConversationAdapterPackageVersion>> {
        crate::sync::conversation_storage::list_package_versions(self.kernel.pool(), package_id)
            .await
    }

    pub async fn list_installed_conversation_adapter_package_versions(
        &self,
        params: ConversationAdapterPackageVersionChangeParams,
    ) -> AppResult<Vec<crate::model::ConversationAdapterPackageVersion>> {
        self.load_conversation_adapter_package_versions(params.package_id.trim())
            .await
    }

    pub async fn load_conversation_adapter_package_by_adapter(
        &self,
        adapter_id: &str,
    ) -> AppResult<Option<ConversationAdapterPackage>> {
        crate::sync::conversation_storage::load_package_by_adapter(self.kernel.pool(), adapter_id)
            .await
    }

    pub async fn save_conversation_adapter_package(
        &self,
        package: &ConversationAdapterPackage,
    ) -> AppResult<()> {
        crate::sync::conversation_storage::save_package(self.kernel.pool(), package).await
    }
}

fn catalog_items_from_cached_releases(
    releases: Vec<crate::model::ConversationAdapterCatalogRelease>,
    packages: &[ConversationAdapterPackage],
) -> Vec<ConversationScriptCatalogItem> {
    use crate::adapters::conversation_adapter_catalog_v2::{
        release_is_core_compatible, sort_releases_newest_first,
    };
    use crate::model::{
        ConversationAdapterPackageRecordKind, ConversationAdapterReleaseChannel,
        ConversationPackageUpdatePolicy,
    };

    let mut by_package: std::collections::BTreeMap<
        String,
        Vec<crate::model::ConversationAdapterCatalogRelease>,
    > = std::collections::BTreeMap::new();
    for release in releases {
        if release_is_core_compatible(&release) {
            by_package
                .entry(release.package_id.clone())
                .or_default()
                .push(release);
        }
    }

    let mut items = Vec::new();
    for (package_id, mut pkg_releases) in by_package {
        let follow_beta = packages
            .iter()
            .find(|pkg| pkg.package_id == package_id)
            .is_some_and(|pkg| pkg.update_policy == ConversationPackageUpdatePolicy::FollowBeta);
        if !follow_beta {
            pkg_releases.retain(|r| r.channel == ConversationAdapterReleaseChannel::Stable);
        }
        sort_releases_newest_first(&mut pkg_releases);
        let Some(latest) = pkg_releases.into_iter().next() else {
            continue;
        };
        items.push(ConversationScriptCatalogItem {
            id: latest.package_id,
            name: latest.name,
            version: latest.version,
            record_kind: match latest.record_kind {
                ConversationAdapterPackageRecordKind::Session => {
                    ConversationScriptRecordKind::Session
                }
                ConversationAdapterPackageRecordKind::Web => ConversationScriptRecordKind::Web,
            },
            provider: Some(latest.publisher),
            adapter_id: Some(latest.adapter_id),
            description: None,
            homepage_url: None,
            repository_url: None,
            tags: Vec::new(),
            manifest_file: Some(latest.adapter_manifest_file),
            package_manifest_file: Some(latest.package_manifest_file),
            expected_content_hash: None,
            expected_package_hash: None,
            expected_artifact_hash: Some(latest.artifact_sha256),
            artifact_size: latest.artifact_size.and_then(|s| u64::try_from(s).ok()),
            source: ConversationScriptCatalogSource {
                kind: ConversationScriptCatalogSourceKind::ArtifactZip,
                url: latest.artifact_url,
                branch: None,
                path: None,
            },
        });
    }
    items
}
