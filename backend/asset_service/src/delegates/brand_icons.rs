use asset_core::application::system::icons::{
    ResetBrandIconOverrideParams, SetBrandIconOverrideParams,
};
use asset_core::application::system::icons_acp_cache::AcpMarketIconCandidate;
use asset_core::application::system::icons_registry::IconRegistrySourceView;
use asset_core::application::system::TaskView;
use asset_core::application::AppResult;
use crate::AppService;
use asset_core::domain::BrandIconRegistryView;
#[cfg(test)]
use asset_core::infrastructure::tasks::TaskHandle;
#[cfg(test)]
use serde_json::Value;

impl AppService {
    pub async fn list_brand_icons(&self) -> AppResult<BrandIconRegistryView> {
        self.brand_icons.list_brand_icons().await
    }

    pub async fn set_brand_icon_override(
        &self,
        params: SetBrandIconOverrideParams,
    ) -> AppResult<BrandIconRegistryView> {
        self.brand_icons.set_brand_icon_override(params).await
    }

    pub async fn reset_brand_icon_override(
        &self,
        brand_key: &str,
    ) -> AppResult<BrandIconRegistryView> {
        self.brand_icons.reset_brand_icon_override(brand_key).await
    }

    pub async fn cache_acp_market_icons(
        &self,
        candidates: &[AcpMarketIconCandidate],
        allowed_prefixes: &[String],
    ) -> AppResult<usize> {
        self.brand_icons
            .cache_acp_market_icons(candidates, allowed_prefixes)
            .await
    }

    pub async fn spawn_acp_market_icon_cache_if_needed(
        &self,
        candidates: Vec<AcpMarketIconCandidate>,
        allowed_prefixes: Vec<String>,
    ) -> AppResult<bool> {
        self.brand_icons
            .spawn_acp_market_icon_cache_if_needed(candidates, allowed_prefixes)
            .await
    }

    pub async fn get_icon_registry_settings(&self) -> AppResult<IconRegistrySourceView> {
        self.brand_icons.get_icon_registry_settings().await
    }

    #[cfg(test)]
    pub async fn get_icon_registry_settings_with_env(
        &self,
        env_source: Option<&str>,
    ) -> AppResult<IconRegistrySourceView> {
        self.brand_icons
            .get_icon_registry_settings_with_env(env_source)
            .await
    }

    pub async fn set_icon_registry_source(
        &self,
        source: &str,
    ) -> AppResult<IconRegistrySourceView> {
        self.brand_icons.set_icon_registry_source(source).await
    }

    #[cfg(test)]
    pub async fn set_icon_registry_source_with_env(
        &self,
        source: &str,
        env_source: Option<&str>,
    ) -> AppResult<IconRegistrySourceView> {
        self.brand_icons
            .set_icon_registry_source_with_env(source, env_source)
            .await
    }

    pub async fn reset_icon_registry_source(&self) -> AppResult<IconRegistrySourceView> {
        self.brand_icons.reset_icon_registry_source().await
    }

    #[cfg(test)]
    pub async fn reset_icon_registry_source_with_env(
        &self,
        env_source: Option<&str>,
    ) -> AppResult<IconRegistrySourceView> {
        self.brand_icons
            .reset_icon_registry_source_with_env(env_source)
            .await
    }

    pub async fn sync_icon_registry(&self) -> AppResult<TaskView> {
        self.brand_icons.sync_icon_registry().await
    }

    #[cfg(test)]
    pub fn spawn_sync_icon_registry_task(
        &self,
        env_source: Option<String>,
    ) -> AppResult<TaskHandle<Value>> {
        self.brand_icons.spawn_sync_icon_registry_task(env_source)
    }
}

#[allow(dead_code)]
fn _keep_reset_params_reexport(_: ResetBrandIconOverrideParams) {}
